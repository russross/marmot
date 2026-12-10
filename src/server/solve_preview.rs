//! Scoped, read-only solver runs against a verified committed root.
use super::{SchedulingService, decode, invalid, policy, status};
use crate::authorization::{Action, GrantScope, scope_resource};
use crate::options::SatOpts;
use crate::prepared_input::SolverSnapshot;
use crate::sat_solver::{CandidateFilter, PlacementPins, RestrictedRooms, generate_scoped_schedule};
use crate::solver::Schedule;
use crate::store::{CommitError, accounts, policies};
use crate::transactions::preview_commit;
use crate::wire::record::Value;
use crate::wire::{
    Assignment, Change, CommitRequest, Placement, ProposedPlacement, Record, Root, SolvePreview, SolvePreviewRequest,
};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tonic::{Request, Response, Status};

impl SchedulingService {
    pub(super) async fn scoped_preview(
        &self,
        request: Request<SolvePreviewRequest>,
    ) -> Result<Response<SolvePreview>, Status> {
        let (token, college_admin) = policy::credentials(&request).map_err(status)?;
        let request = request.into_inner();
        let base = request.base.ok_or_else(|| Status::invalid_argument("missing verified solve root"))?;
        let permit = self
            .solve_slot
            .clone()
            .try_acquire_owned()
            .map_err(|_| Status::resource_exhausted("a solver preview is already running"))?;
        let stop = CancelSolve::default();
        let flag = Arc::clone(&stop.0);
        let service = self.clone();
        let worker = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let sections: BTreeSet<_> = request.sections.iter().map(String::as_str).collect();
            if sections.len() != request.sections.len() {
                return Err(Status::invalid_argument("duplicate movable section"));
            }
            let (snapshot, movable, allowed_rooms, actor) = service
                .store
                .read(|db, records| {
                    let account = accounts::authenticate(db, &token)?;
                    if college_admin && !account.college_administrator {
                        return Err(CommitError::Forbidden);
                    }
                    let snapshot = service.publisher.borrow().snapshot().clone();
                    if snapshot.root.as_ref() != Some(&base) {
                        return Err(CommitError::Conflict(vec![b"solve base".to_vec()]));
                    }
                    let Some(bytes) = records.get(b"term".as_slice()) else {
                        return Err(invalid("missing solve term"));
                    };
                    let crate::wire::record::Value::Term(term) = decode(bytes)? else {
                        return Err(invalid("missing solve term"));
                    };
                    let book = policies::load(db, &term.name)?;
                    let mut movable = BTreeSet::new();
                    for leaf in &snapshot.leaves {
                        if !leaf
                            .path
                            .as_ref()
                            .is_some_and(|path| path.keys.first().is_some_and(|key| key == b"prepared"))
                        {
                            continue;
                        }
                        let crate::wire::record::Value::Section(section) = decode(&leaf.value)? else {
                            continue;
                        };
                        if !sections.is_empty() && !sections.contains(section.code.as_str()) {
                            continue;
                        }
                        let scope = GrantScope::Resource(format!("assignment/{}", section.code));
                        let target = scope_resource(&scope, |key| {
                            records.get(key.as_bytes()).and_then(|bytes| decode(bytes).ok())
                        })
                        .map_err(invalid)?;
                        let resource = target.in_term(&term.name);
                        let allowed = if request.restrict_to_placement {
                            book.allows(&account.name, college_admin, Action::Placement, resource).map_err(invalid)?
                                || (target.instructors.contains(&account.name)
                                    && book
                                        .allows(&account.name, college_admin, Action::PersonalPlacement, resource)
                                        .map_err(invalid)?)
                        } else {
                            book.allows(&account.name, college_admin, Action::PreviewSolve, resource)
                                .map_err(invalid)?
                        };
                        if allowed {
                            movable.insert(section.code);
                        }
                    }
                    if movable.is_empty() || (!sections.is_empty() && movable.len() != sections.len()) {
                        return Err(CommitError::Forbidden);
                    }
                    let mut rooms = BTreeSet::new();
                    if request.restrict_to_placement {
                        for key in records.keys().filter_map(|key| key.strip_prefix(b"room/")) {
                            let name = super::key_text(key)?;
                            let scope = GrantScope::Resource(format!("room/{name}"));
                            let target = scope_resource(&scope, |key| {
                                records.get(key.as_bytes()).and_then(|bytes| decode(bytes).ok())
                            })
                            .map_err(invalid)?;
                            if book
                                .allows(&account.name, college_admin, Action::PlaceInRoom, target.in_term(&term.name))
                                .map_err(invalid)?
                            {
                                rooms.insert(name.to_owned());
                            }
                        }
                    }
                    Ok((snapshot, movable, rooms, account.name))
                })
                .map_err(status)?;
            let source = SolverSnapshot::decode(snapshot.clone())
                .map_err(|error| Status::failed_precondition(error.to_string()))?;
            let review = |preview: &SolvePreview| {
                if preview.edits.is_empty() && source.placement_exists {
                    return Ok(None);
                }
                preview_commit(&snapshot, &commit_draft(&source, preview), &actor, college_admin)
            };
            let mut preview = solve(
                &source,
                base.clone(),
                movable,
                request.restrict_to_placement.then_some(&allowed_rooms),
                request.restrict_to_placement.then_some(review),
                &flag,
            )?;
            if request.restrict_to_placement
                && let Some(review) = review(&preview).map_err(status)?
            {
                preview.score_delta = review.expected_delta;
            }
            service
                .store
                .inspect(|db| {
                    accounts::authenticate(db, &token)?;
                    if service.publisher.borrow().root() != base {
                        return Err(CommitError::Conflict(vec![b"solve base".to_vec()]));
                    }
                    Ok(preview)
                })
                .map_err(status)
        });
        let preview = tokio::time::timeout(Duration::from_secs(10), worker)
            .await
            .map_err(|_| Status::deadline_exceeded("solver preview deadline exceeded"))?
            .map_err(|_| Status::internal("solver preview worker failed"))??;
        Ok(Response::new(preview))
    }
}

#[derive(Default)]
struct CancelSolve(Arc<AtomicBool>);

impl Drop for CancelSolve {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn solve(
    source: &SolverSnapshot,
    base: Root,
    mut movable: BTreeSet<String>,
    allowed_rooms: Option<&BTreeSet<String>>,
    mut review: Option<impl FnMut(&SolvePreview) -> Result<Option<crate::wire::ScoreReview>, CommitError>>,
    stop: &AtomicBool,
) -> Result<SolvePreview, Status> {
    let before = source.schedule().map_err(|error| Status::failed_precondition(error.to_string()))?;
    let mut restricted = RestrictedRooms::new();
    if let Some(allowed_rooms) = allowed_rooms {
        for (index, section) in source.input.sections.iter().enumerate() {
            if !movable.contains(&section.name) {
                continue;
            }
            let incumbent = &before.placements[index];
            let mut has_choice = section.rooms.is_empty();
            for option in &section.rooms {
                if allowed_rooms.contains(&source.input.rooms[option.room].name) {
                    has_choice = true;
                } else {
                    let incumbent_slot = incumbent.time_slot.filter(|_| incumbent.room == Some(option.room));
                    restricted.insert((index, option.room), incumbent_slot);
                }
            }
            if !has_choice {
                movable.remove(&section.name);
            }
        }
    }
    let pins: PlacementPins = source
        .input
        .sections
        .iter()
        .zip(&before.placements)
        .enumerate()
        .filter(|(_, (section, _))| !movable.contains(&section.name))
        .map(|(index, (_, placement))| (index, (placement.time_slot, placement.room)))
        .collect();
    let mut review_error = None;
    let filter = review.as_mut().map(|review| {
        let base = &base;
        let movable = &movable;
        let before = &before;
        let review_error = &mut review_error;
        move |after: &Schedule| match review(&proposal(source, base, movable, before, after)) {
            Ok(_) => Ok(true),
            Err(
                CommitError::Forbidden
                | CommitError::ProtectedScore { .. }
                | CommitError::PersonalScore(_)
                | CommitError::ActionDenied { .. },
            ) => Ok(false),
            Err(error) => {
                *review_error = Some(error);
                Err("could not review solver candidate".into())
            }
        }
    });
    let mut filter = filter;
    let result = generate_scoped_schedule(
        &SatOpts::default(),
        &source.input,
        &pins,
        &restricted,
        Some(stop),
        filter.as_mut().map(|filter| filter as &mut CandidateFilter<'_>),
        |_, _| Ok(()),
    );
    if let Some(error) = review_error {
        return Err(status(error));
    }
    let after = result.map_err(|error| Status::failed_precondition(error.to_string()))?;
    for (&index, &pin) in &pins {
        let placement = &after.placements[index];
        if pin != (placement.time_slot, placement.room) {
            return Err(Status::internal("solver changed a pinned placement"));
        }
    }
    Ok(proposal(source, &base, &movable, &before, &after))
}

fn proposal(
    source: &SolverSnapshot,
    base: &Root,
    movable: &BTreeSet<String>,
    before: &Schedule,
    after: &Schedule,
) -> SolvePreview {
    let edits = source
        .input
        .sections
        .iter()
        .zip(before.placements.iter().zip(&after.placements))
        .filter(|(section, (before, after))| {
            movable.contains(&section.name) && (before.time_slot, before.room) != (after.time_slot, after.room)
        })
        .map(|(section, (_, after))| ProposedPlacement {
            section: section.name.clone(),
            slot: after.time_slot.map(|slot| source.input.time_slots[slot].name.clone()),
            room: after.room.map(|room| source.input.rooms[room].name.clone()),
        })
        .collect();
    let score_delta = after
        .score
        .levels
        .iter()
        .zip(before.score.levels)
        .map(|(&after, before)| i32::from(after) - i32::from(before))
        .collect();
    SolvePreview {
        base: Some(base.clone()),
        movable: movable.iter().cloned().collect(),
        edits,
        score_delta,
        solve_metadata: None,
    }
}

fn commit_draft(source: &SolverSnapshot, preview: &SolvePreview) -> CommitRequest {
    let mut changes = Vec::new();
    if !source.placement_exists {
        changes.push(Change {
            before: None,
            after: Some(Record { value: Some(Value::Placement(Placement {})) }),
            rename: false,
        });
    }
    for edit in &preview.edits {
        changes.push(Change {
            before: source
                .assignments
                .get(&edit.section)
                .cloned()
                .map(|assignment| Record { value: Some(Value::Assignment(assignment)) }),
            after: edit.slot.as_ref().map(|slot| Record {
                value: Some(Value::Assignment(Assignment {
                    section: edit.section.clone(),
                    slot: slot.clone(),
                    room: edit.room.clone(),
                })),
            }),
            rename: false,
        });
    }
    CommitRequest { operation_id: vec![1], term: source.input.term_name.clone(), changes, ..Default::default() }
}
