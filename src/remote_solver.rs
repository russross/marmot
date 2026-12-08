//! Translate natural-key snapshots and solver results at the client boundary.
use crate::prepared_input::{Error, SolverSnapshot, index};
use crate::solver::Schedule;
use crate::sync::wire::{Assignment, Record, record::Value};
#[cfg(feature = "sat")]
use crate::sync::wire::{
    Change, CommitRequest, Placement, Root, ScoreReview, SolveMetadata, scheduling_client::SchedulingClient,
    snapshot_sync_client::SnapshotSyncClient,
};
use prost::Message;
#[cfg(feature = "sat")]
use sha2::Digest;
use std::collections::BTreeMap;
#[cfg(feature = "sat")]
use std::{fs::OpenOptions, io::Write, path::PathBuf, time::Duration as Timeout};

impl SolverSnapshot {
    #[cfg(feature = "sat")]
    fn improves_with(mut self, changes: &[Change]) -> Result<bool, Error> {
        let baseline = self.schedule()?.score;
        let slots = index(self.input.time_slots.iter().map(|slot| slot.name.as_str()));
        let rooms = index(self.input.rooms.iter().map(|room| room.name.as_str()));
        let sections = index(self.input.sections.iter().map(|section| section.name.as_str()));

        // Score the pending delta on the refreshed placement while leaving
        // its original optimistic before-values on the outgoing request.
        for change in changes {
            if let Some(Value::Assignment(assignment)) = change.after.as_ref().and_then(|record| record.value.as_ref())
            {
                let section = *sections.get(assignment.section.as_str()).ok_or("candidate section was removed")?;
                let time = slots.get(assignment.slot.as_str()).copied();
                let room = assignment.room.as_deref().and_then(|key| rooms.get(key).copied());
                let domain = &self.input.sections[section];
                if !domain.time_slots.iter().any(|option| Some(option.time_slot) == time)
                    || room.map_or(assignment.room.is_some() || !domain.rooms.is_empty(), |room| {
                        !domain.rooms.iter().any(|option| option.room == room)
                    })
                {
                    return Err(format!("candidate assignment for {} is no longer eligible", assignment.section).into());
                }
                self.invalid_assignments.remove(&assignment.section);
                self.assignments.insert(assignment.section.clone(), assignment.clone());
            } else if let Some(Value::Assignment(before)) =
                change.before.as_ref().and_then(|record| record.value.as_ref())
            {
                self.assignments.remove(&before.section);
            }
        }
        let proposed = self.schedule()?;
        for (section, placement) in self.input.sections.iter().zip(&proposed.placements) {
            if self.assignments.contains_key(&section.name)
                && !self.invalid_assignments.contains(&section.name)
                && placement.time_slot.is_none()
            {
                return Err(format!("candidate conflicts with the refreshed placement at {}", section.name).into());
            }
        }
        Ok(proposed.score < baseline)
    }

    #[cfg(feature = "sat")]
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

    #[cfg(feature = "sat")]
    fn changes(&self, candidate: &BTreeMap<String, Assignment>) -> Vec<Change> {
        let mut changes = Vec::new();
        if !self.placement_exists {
            changes.push(Change { rename: false, before: None, after: Some(record(Value::Placement(Placement {}))) });
        }
        for item in &self.input.sections {
            let after = candidate.get(&item.name);
            let before = self.assignments.get(&item.name);
            if before != after {
                changes.push(Change {
                    rename: false,
                    before: before.cloned().map(|value| record(Value::Assignment(value))),
                    after: after.cloned().map(|value| record(Value::Assignment(value))),
                });
            }
        }
        changes
    }
}

#[cfg(feature = "sat")]
fn record(value: Value) -> Record {
    Record { value: Some(value) }
}

#[cfg(feature = "sat")]
pub enum Algorithm {
    Sat(crate::options::SatOpts),
    #[cfg(feature = "cli")]
    Search(crate::search_options::GenOpts),
    #[cfg(feature = "cli")]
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

/// Solve from one snapshot and submit only changed assignments using the
/// original before-values. Return None when the existing score is as good.
#[cfg(feature = "sat")]
pub async fn solve_sat(endpoint: String, operation_id: Vec<u8>) -> Result<Option<Root>, Error> {
    solve_sat_interruptible(endpoint, operation_id, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)))
        .await
}

#[cfg(feature = "sat")]
pub async fn solve_sat_interruptible(
    endpoint: String,
    operation_id: Vec<u8>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<Option<Root>, Error> {
    solve_interruptible(endpoint, operation_id, stop, Algorithm::Sat(crate::options::SatOpts::default())).await
}

#[cfg(feature = "sat")]
pub async fn solve_interruptible(
    endpoint: String,
    operation_id: Vec<u8>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    algorithm: Algorithm,
) -> Result<Option<Root>, Error> {
    let (mut reader, mut cache, source) = load_snapshot(&endpoint).await?;
    let show_preferences = match &algorithm {
        Algorithm::Sat(config) => config.show_faculty_preference_priorities,
        #[cfg(feature = "cli")]
        Algorithm::Search(config) => config.show_faculty_preference_priorities,
        #[cfg(feature = "cli")]
        Algorithm::DepthFirst(config) => config.show_faculty_preference_priorities,
    };
    if show_preferences {
        SolverSnapshot::print_preferences(&cache.snapshot())?;
    }
    let objective = crate::solve_metadata::objective_hash(&cache.snapshot());
    let (source, candidate, comment) = tokio::task::spawn_blocking(move || -> Result<_, Error> {
        use crate::print::{print_problems, print_schedule};
        let (candidate, comment) = match algorithm {
            Algorithm::Sat(config) => {
                let mut latest = None;
                let mut comment = String::new();
                let result = crate::sat_solver::generate_schedule_interruptible(
                    &config,
                    &source.input,
                    Some(&stop),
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
            #[cfg(feature = "cli")]
            Algorithm::Search(config) => {
                let mut start = if config.starting_id == 0 {
                    source.active_schedule()?
                } else {
                    println!("running warmup for {}", crate::print::sec_to_string(config.warmup_seconds));
                    crate::search::warmup_interruptible(&source.input, config.warmup_seconds, Some(&stop))
                        .ok_or("failed to generate a schedule in the warmup stage")?
                };
                let mut comment = "warmup schedule".to_owned();
                let best = crate::search::solve_interruptible(
                    &config,
                    &source.input,
                    &mut start,
                    config.solve_seconds,
                    Some(stop),
                    |_, message| {
                        comment = message.to_owned();
                        Ok(())
                    },
                );
                print_schedule(&source.input, &best);
                print_problems(&source.input, &best);
                (best, comment)
            }
            #[cfg(feature = "cli")]
            Algorithm::DepthFirst(config) => {
                let mut candidate = source.active_schedule()?;
                let before = candidate.score;
                let mut iterations = 0;
                let start = std::time::Instant::now();
                let mut walk = crate::search::Walk::with_stop(before, Some(stop.clone()));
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
        Ok((source, candidate, comment))
    })
    .await??;
    let assignments = source.candidate_assignments(&candidate);
    let changes = source.changes(&assignments);
    let source_improves = !source.placement_exists || candidate.score < source.schedule()?.score;
    let improves = match tokio::time::timeout(Timeout::from_secs(10), cache.reconcile(&mut reader)).await {
        Ok(Ok(true)) => {
            let latest = SolverSnapshot::decode(cache.snapshot())?;
            if latest.input.term_name != source.input.term_name {
                return Err("server term changed during solve".into());
            }
            !latest.placement_exists || latest.improves_with(&changes)?
        }
        Ok(Ok(false)) => source_improves,
        // Attempt the write against the last verified snapshot. Commit
        // still checks before-values, and a transport failure is recoverable.
        Ok(Err(_)) | Err(_) => source_improves,
    };
    if !improves {
        println!("placement score did not improve");
        return Ok(None);
    }
    let metadata = SolveMetadata {
        comment,
        optimum_score_prefix: if objective.is_some() {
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
    save_candidate(endpoint, operation_id, &source, &candidate, metadata).await
}

#[cfg(feature = "sat")]
pub(crate) async fn save_candidate(
    endpoint: String,
    operation_id: Vec<u8>,
    source: &SolverSnapshot,
    candidate: &Schedule,
    metadata: SolveMetadata,
) -> Result<Option<Root>, Error> {
    let assignments = source.candidate_assignments(candidate);
    let changes = source.changes(&assignments);
    if changes.is_empty() {
        println!("placement unchanged");
        return Ok(None);
    }
    let baseline = source.schedule()?.score;
    let expected_delta = candidate
        .score
        .levels
        .iter()
        .zip(baseline.levels)
        .map(|(&after, before)| i32::from(after) - i32::from(before))
        .collect();
    let request = CommitRequest {
        operation_id,
        term: source.input.term_name.clone(),
        changes,
        solve_metadata: Some(metadata),
        score_review: Some(ScoreReview { expected_delta }),
    };

    // A declined or uncertain final write must preserve the exact request
    // and the whole candidate, including assignments unchanged by the run.
    let mut rpc = tonic::Request::new(request.clone());
    rpc.set_timeout(Timeout::from_secs(30));
    let result = match tonic::transport::Endpoint::from_shared(endpoint)
        .map(|endpoint| endpoint.connect_timeout(Timeout::from_secs(10)))
    {
        Ok(endpoint) => match endpoint.connect().await {
            Ok(channel) => SchedulingClient::new(channel).commit(rpc).await.map_err(|status| {
                let unknown = !matches!(status.code(), tonic::Code::Aborted | tonic::Code::InvalidArgument);
                (status.to_string(), unknown)
            }),
            Err(error) => Err((error.to_string(), false)),
        },
        Err(error) => Err((error.to_string(), false)),
    };
    match result {
        Ok(response) => {
            let root = response.into_inner();
            let hash: String = root.hash.iter().map(|byte| format!("{byte:02x}")).collect();
            println!("saved placement at root {hash}");
            Ok(Some(root))
        }
        Err((error, outcome_unknown)) => {
            let artifact = crate::sync::wire::SolverRecovery {
                request: Some(request),
                candidate: assignments.into_values().collect(),
                error: error.clone(),
                outcome_unknown,
            };
            match save_recovery(&artifact) {
                Ok(path) => Err(format!("{error}. Recovery candidate: {}", path.display()).into()),
                Err(write_error) => Err(format!("{error}. Could not write recovery candidate: {write_error}").into()),
            }
        }
    }
}

#[cfg(feature = "sat")]
fn save_recovery(artifact: &crate::sync::wire::SolverRecovery) -> std::io::Result<PathBuf> {
    let operation = artifact.request.as_ref().expect("recovery has a commit request");
    let filename: String =
        sha2::Sha256::digest(&operation.operation_id).iter().map(|byte| format!("{byte:02x}")).collect();
    let path = PathBuf::from(format!("marmot-recovery-{filename}.pb"));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
    file.write_all(&artifact.encode_to_vec())?;
    file.sync_all()?;
    Ok(path)
}
