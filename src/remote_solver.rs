//! Translate natural-key snapshots and solver results at the client boundary.
use crate::authorization::{Action, GrantBook, GrantScope, scope_resource};
use crate::prepared_input::{Error, SolverSnapshot};
use crate::sat_solver::{PlacementPins, RestrictedRooms, generate_scoped_schedule};
use crate::solver::Schedule;
use crate::sync::wire::snapshot_sync_client::SnapshotSyncClient;
use crate::sync::wire::{
    Assignment, Empty, LoginRequest, ProposedPlacement, Root, SessionIdentity, SolveMetadata, SolvePreview,
    SolvePreviewRequest, accounts_client::AccountsClient, scheduling_client::SchedulingClient,
};
use crate::transactions::{decode, snapshot_records};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration as Timeout,
};
use tonic::{
    Request,
    metadata::MetadataValue,
    transport::{Channel, Endpoint},
};

impl SolverSnapshot {
    fn candidate_assignments(&self, candidate: &Schedule) -> BTreeMap<String, Assignment> {
        self.input
            .sections
            .iter()
            .zip(&candidate.placements)
            .filter_map(|(item, placement)| {
                let time = placement.time_slot?;
                Some((
                    item.name.clone(),
                    Assignment {
                        section: item.name.clone(),
                        slot: self.input.time_slots[time].name.clone(),
                        room: placement.room.map(|room| self.input.rooms[room].name.clone()),
                    },
                ))
            })
            .collect()
    }
}

pub enum Algorithm {
    Sat(crate::options::SatOpts),
    Search(crate::search_options::GenOpts),
    DepthFirst(crate::cli::DfsOpts),
}

#[cfg(feature = "sat")]
pub(crate) async fn load_snapshot(
    endpoint: &str,
) -> Result<(SnapshotSyncClient<tonic::transport::Channel>, crate::sync_client::SnapshotCache, SolverSnapshot), Error> {
    let mut reader = SnapshotSyncClient::connect(endpoint.to_owned()).await?;
    let cache = crate::sync_client::SnapshotCache::load(&mut reader).await?;
    let source = SolverSnapshot::decode(cache.snapshot())?;
    Ok((reader, cache, source))
}

/// Request a candidate under the caller's current Cedar scope, without saving it.
pub async fn preview_scoped(
    endpoint: String,
    sections: Vec<String>,
    restrict_to_placement: bool,
) -> Result<SolvePreview, Error> {
    let channel = Endpoint::from_shared(endpoint)?.connect_timeout(Timeout::from_secs(10)).connect().await?;
    let mut reader = SnapshotSyncClient::new(channel.clone());
    let cache = crate::sync_client::SnapshotCache::load(&mut reader).await?;
    let base = cache.snapshot().root.ok_or("verified solve root is missing")?;
    let login = SolverLogin::open(channel.clone()).await?;
    let request = login.request(SolvePreviewRequest { base: Some(base.clone()), sections, restrict_to_placement });
    let preview = SchedulingClient::new(channel).preview_solve(request).await?.into_inner();
    if preview.base.as_ref() != Some(&base) {
        return Err("solve preview returned a different root".into());
    }
    Ok(preview)
}

/// Run a native algorithm on a verified snapshot and return a draft candidate.
pub async fn solve_interruptible(
    endpoint: String,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    algorithm: Algorithm,
) -> Result<SolvePreview, Error> {
    let channel = Endpoint::from_shared(endpoint)?.connect_timeout(Timeout::from_secs(10)).connect().await?;
    let login = SolverLogin::open(channel.clone()).await?;
    let mut reader = SnapshotSyncClient::new(channel.clone());
    let snapshot = crate::sync_client::SnapshotCache::load(&mut reader).await?.snapshot();
    let base = snapshot.root.clone().ok_or("verified solve root is missing")?;
    let actor = login.identity(channel.clone(), &base).await?;
    let source = SolverSnapshot::decode(snapshot.clone())?;
    let (records, state) = snapshot_records(&snapshot).map_err(|error| format!("{error:?}"))?;
    let book = GrantBook::from_wire(source.input.term_name.clone(), state.ok_or("missing authorization state")?)?;
    let mut movable = BTreeSet::new();
    let mut pinned = Vec::new();
    for (index, section) in source.input.sections.iter().enumerate() {
        let target = scope_resource(&GrantScope::Resource(format!("assignment/{}", section.name)), |key| {
            records.get(key.as_bytes()).and_then(|bytes| decode(bytes).ok())
        })?;
        if book.allows(
            &actor.account,
            login.college_admin,
            Action::PreviewSolve,
            target.in_term(&source.input.term_name),
        )? {
            movable.insert(section.name.clone());
        } else {
            pinned.push(index);
        }
    }
    if movable.is_empty() {
        return Err("no activities are authorized for solver preview".into());
    }
    let scoped = !pinned.is_empty();
    let show_preferences = match &algorithm {
        Algorithm::Sat(config) => config.show_faculty_preference_priorities,
        Algorithm::Search(config) => config.show_faculty_preference_priorities,
        Algorithm::DepthFirst(config) => config.show_faculty_preference_priorities,
    };
    if show_preferences {
        SolverSnapshot::print_preferences(&snapshot)?;
    }
    let objective = crate::solve_metadata::objective_hash(&snapshot);
    let (source, candidate, comment) = tokio::task::spawn_blocking(move || -> Result<_, Error> {
        use crate::print::{print_problems, print_schedule};
        let baseline = source.schedule()?;
        let (candidate, comment) = match algorithm {
            Algorithm::Sat(config) => {
                let mut latest = None;
                let mut comment = String::new();
                let pins: PlacementPins = pinned
                    .iter()
                    .map(|&section| {
                        let placement = &baseline.placements[section];
                        (section, (placement.time_slot, placement.room))
                    })
                    .collect();
                let result = generate_scoped_schedule(
                    &config,
                    &source.input,
                    &pins,
                    &RestrictedRooms::new(),
                    Some(&stop),
                    None,
                    |candidate, message| {
                        comment = message.to_owned();
                        latest = Some(candidate.clone());
                        Ok(())
                    },
                );
                let candidate = match result {
                    Ok(candidate) => candidate,
                    Err(error) if stop.load(std::sync::atomic::Ordering::Relaxed) => {
                        latest.ok_or_else(|| format!("interrupted before a candidate was available: {error}"))?
                    }
                    Err(error) => return Err(error.to_string().into()),
                };
                if config.schedule_output == crate::options::ScheduleOutput::All {
                    print_schedule(&source.input, &candidate);
                }
                if config.schedule_output != crate::options::ScheduleOutput::None {
                    print_problems(&source.input, &candidate);
                }
                (candidate, comment)
            }
            Algorithm::Search(config) => {
                let mut start = if config.starting_id == 0 {
                    source.active_schedule()?
                } else {
                    println!("running warmup for {}", crate::print::sec_to_string(config.warmup_seconds));
                    crate::search::warmup_scoped(
                        &source.input,
                        config.warmup_seconds,
                        Some(&stop),
                        &pinned,
                        Some(&baseline),
                    )
                    .ok_or("failed to generate a schedule in the warmup stage")?
                };
                let mut comment = "warmup schedule".to_owned();
                let best = crate::search::solve_scoped(
                    &config,
                    &source.input,
                    &mut start,
                    config.solve_seconds,
                    Some(stop),
                    &pinned,
                    |_, message| {
                        comment = message.to_owned();
                        Ok(())
                    },
                );
                print_schedule(&source.input, &best);
                print_problems(&source.input, &best);
                (best, comment)
            }
            Algorithm::DepthFirst(config) => {
                let mut candidate = source.active_schedule()?;
                let before = candidate.score;
                let mut iterations = 0;
                let start = std::time::Instant::now();
                let mut walk = crate::search::Walk::with_pins(before, Some(stop.clone()), &pinned);
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let previous = candidate.score;
                    print!("running dfs with max depth {}", config.dfs_depth);
                    walk.try_dfs(&source.input, &mut candidate, config.dfs_depth, false);
                    iterations += 1;
                    if candidate.score >= previous || !config.repeat {
                        break;
                    }
                }
                if candidate.score < before {
                    println!(
                        "score improved from {} to {} over {} iterations in {:?}",
                        before,
                        candidate.score,
                        iterations,
                        start.elapsed()
                    );
                }
                (candidate, format!("dfs at depth {}, {} iterations", config.dfs_depth, iterations))
            }
        };
        if pinned.iter().any(|&section| {
            let before = &baseline.placements[section];
            let after = &candidate.placements[section];
            (before.time_slot, before.room) != (after.time_slot, after.room)
        }) {
            return Err("native solver changed a pinned placement".into());
        }
        Ok((source, candidate, comment))
    })
    .await??;
    if login.identity(channel, &base).await?.account != actor.account {
        return Err("solver session identity changed".into());
    }
    let assignments = source.candidate_assignments(&candidate);
    let metadata = SolveMetadata {
        comment,
        optimum_score_prefix: if objective.is_some() && !scoped {
            candidate
                .optimum_score_prefix
                .iter()
                .zip(candidate.score.levels)
                .take_while(|(certified, actual)| **certified == *actual)
                .map(|(&count, _)| count.into())
                .collect()
        } else {
            Vec::new()
        },
        objective_hash: objective.map_or_else(Vec::new, |root| root.hash),
        assignment_hash: crate::solve_metadata::assignment_hash(assignments.values()),
    };
    let mut preview = candidate_preview(base, &source, &candidate, Some(metadata))?;
    preview.edits.retain(|edit| movable.contains(&edit.section));
    preview.movable = movable.into_iter().collect();
    Ok(preview)
}

pub(crate) fn candidate_preview(
    base: Root,
    source: &SolverSnapshot,
    candidate: &Schedule,
    metadata: Option<SolveMetadata>,
) -> Result<SolvePreview, Error> {
    let assignments = source.candidate_assignments(candidate);
    let baseline = source.schedule()?.score;
    let movable: Vec<_> = source.input.sections.iter().map(|section| section.name.clone()).collect();
    let edits: Vec<_> = movable
        .iter()
        .filter_map(|section| {
            let after = assignments.get(section);
            (after != source.assignments.get(section)).then(|| ProposedPlacement {
                section: section.clone(),
                slot: after.map(|assignment| assignment.slot.clone()),
                room: after.and_then(|assignment| assignment.room.clone()),
            })
        })
        .collect();
    let score_delta = candidate
        .score
        .levels
        .iter()
        .zip(baseline.levels)
        .map(|(&after, before)| i32::from(after) - i32::from(before))
        .collect();
    let solve_metadata = (!edits.is_empty() || !source.placement_exists).then_some(metadata).flatten();
    Ok(SolvePreview { base: Some(base), movable, edits, score_delta, solve_metadata })
}

struct SolverLogin {
    token: Vec<u8>,
    college_admin: bool,
}

impl SolverLogin {
    async fn open(channel: Channel) -> Result<Self, Error> {
        let account = std::env::var("MARMOT_ACCOUNT").map_err(|_| "set MARMOT_ACCOUNT to preview a solve")?;
        let path = std::env::var_os("MARMOT_PASSWORD_FILE").ok_or("set MARMOT_PASSWORD_FILE to preview a solve")?;
        let password = std::fs::read_to_string(path)?;
        let mut login =
            Request::new(LoginRequest { account, password: password.trim_end_matches(['\r', '\n']).into() });
        login.set_timeout(Timeout::from_secs(15));
        let token = AccountsClient::new(channel).login(login).await?.into_inner().token;
        let college_admin = std::env::var("MARMOT_ACTING_ROLE").as_deref() == Ok("college-admin");
        Ok(Self { token, college_admin })
    }

    fn request<T>(&self, message: T) -> Request<T> {
        let mut request = Request::new(message);
        request.set_timeout(Timeout::from_secs(15));
        request.metadata_mut().insert_bin("marmot-session-bin", MetadataValue::from_bytes(&self.token));
        if self.college_admin {
            request.metadata_mut().insert("marmot-acting-role", MetadataValue::from_static("college-admin"));
        }
        request
    }

    async fn identity(&self, channel: Channel, base: &Root) -> Result<SessionIdentity, Error> {
        let identity = AccountsClient::new(channel).who_am_i(self.request(Empty {})).await?.into_inner();
        if identity.root.as_ref() != Some(base) {
            return Err("solver snapshot is stale".into());
        }
        Ok(identity)
    }
}
