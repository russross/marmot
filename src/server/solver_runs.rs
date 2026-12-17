//! Admission and routing for externally hosted solver runs.
use super::{SchedulingService, policy, status};
use crate::authorization::{Action, GrantScope, scope_resource};
use crate::prepared_input::{SolverSnapshot, objective_kind};
use crate::store::{CommitError, accounts};
use crate::transactions::{
    CommitAuthority, Records, SchedulingTransaction, apply_changes, decode, explain_coverage, invalid, preview_commit,
    shared_participants, snapshot_records,
};
use crate::wire::record::Value;
use crate::wire::solver_runs_server::SolverRuns;
use crate::wire::worker_command::Command;
use crate::wire::worker_event::Event;
use crate::wire::{
    Assignment, Change, CommitRequest, Empty, Placement, Record, Snapshot, SolveId, SolveJob, SolvePreview,
    SolveStatus, SolverWorker, StartSolve, WorkerCommand, WorkerDirectory, WorkerEvent,
};
use prost::Message;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio_stream::{Stream, wrappers::ReceiverStream};
use tonic::{Request, Response, Status, Streaming};

type ResponseStream<T> = Pin<Box<dyn Stream<Item = Result<T, Status>> + Send>>;

const COLLEGE_SOLVE_SECONDS: u32 = 3600;
const DELEGATED_SOLVE_SECONDS: u32 = 600;
const SOLVE_MEMORY_BYTES: u64 = 96 * 1024 * 1024 * 1024;

fn solve_limits(worker: &SolverWorker, college_admin: bool) -> (u32, u64) {
    let seconds = if college_admin { COLLEGE_SOLVE_SECONDS } else { DELEGATED_SOLVE_SECONDS };
    (worker.max_seconds.min(seconds), worker.max_memory_bytes.min(SOLVE_MEMORY_BYTES))
}

#[derive(Default)]
pub(super) struct Registry {
    workers: BTreeMap<String, Worker>,
    runs: BTreeMap<String, Run>,
    generation: u64,
}

struct Worker {
    info: SolverWorker,
    generation: u64,
    commands: mpsc::Sender<Result<WorkerCommand, Status>>,
    run: Option<String>,
}

struct Run {
    owner: String,
    token: Vec<u8>,
    college_admin: bool,
    worker: String,
    request_digest: [u8; 32],
    admission: watch::Receiver<Option<Result<(), Status>>>,
    issuers: BTreeSet<String>,
    status: SolveStatus,
    started: Instant,
    review: Option<Review>,
    authority_lost: bool,
    observation_policy: Option<Arc<crate::wire::AuthorizationState>>,
}

struct Review {
    base: Snapshot,
    edited: Records,
    unavailable: BTreeMap<String, String>,
    draft: CommitRequest,
    movable: BTreeSet<String>,
    renamed_sections: BTreeMap<String, String>,
    personal: bool,
    authorization: Arc<crate::wire::AuthorizationState>,
}

impl SchedulingService {
    fn solver_account(&self, token: &[u8], college_admin: bool) -> Result<String, Status> {
        self.store
            .inspect(|db| {
                let account = accounts::authenticate(db, token)?;
                if account.dependent.as_ref().is_some_and(|d| d.restricted) {
                    return Err(CommitError::Forbidden);
                }
                if college_admin && !account.college_administrator {
                    return Err(CommitError::Forbidden);
                }
                Ok(account.name)
            })
            .map_err(status)
    }

    fn prepare_job(
        &self,
        request: &StartSolve,
        owner: &str,
        admin: bool,
        id: SolveId,
    ) -> Result<(SolveJob, Review, BTreeSet<String>), CommitError> {
        let base = self.publisher.borrow().snapshot().clone();
        if base.root != request.base {
            return Err(CommitError::Conflict(vec![b"solve base".to_vec()]));
        }
        let draft = request.draft.clone().ok_or_else(|| invalid("missing solve draft"))?;
        if draft.score_review.is_some() || draft.solve_metadata.is_some() {
            return Err(invalid("solve drafts carry scheduling edits only"));
        }
        let (records, auth) = snapshot_records(&base)?;
        let authorization = auth.ok_or_else(|| invalid("missing authorization"))?;
        let book = crate::authorization::GrantBook::from_wire(draft.term.clone(), authorization.clone())
            .map_err(invalid)?
            .with_records(&records)?;
        if admin && !authorization.college_administrators.iter().any(|actor| actor == owner) {
            return Err(CommitError::Forbidden);
        }
        let authority = CommitAuthority { book: &book, actor: owner, college_admin: admin, term: &draft.term };
        let tx = SchedulingTransaction::parse(&draft)?;
        let mut edited = apply_changes(&records, &tx.changes)?;
        let projected = tx.project_prior_placement(&records, &edited)?;
        let evaluated = tx.evaluate_with_scores(&records, &mut edited, &authority, false, false, || {})?;
        let source =
            SolverSnapshot::decode(evaluated.published.snapshot().clone()).map_err(|e| invalid(e.to_string()))?;
        if request.settings.as_ref().is_some_and(|settings| settings.engine == "dfs") && !source.placement_exists {
            return Err(invalid("DFS requires an incumbent placement"));
        }
        let previous = SolverSnapshot::decode(projected.snapshot().clone()).map_err(|e| invalid(e.to_string()))?;
        let target = |key| {
            let mut resource = scope_resource(&GrantScope::Resource(key), |key| {
                edited.get(key.as_bytes()).and_then(|bytes| decode(bytes).ok())
            })
            .map_err(invalid)?;
            if let Some((before, _)) = evaluated.renames.iter().find(|(_, after)| *after == resource.key) {
                resource.key.clone_from(before);
            }
            if let Some(department) = &mut resource.department
                && let Some((before, _)) =
                    evaluated.renames.iter().find(|(_, after)| after.strip_prefix("department/") == Some(department))
                && let Some(before) = before.strip_prefix("department/")
            {
                *department = before.to_owned();
            }
            Ok::<_, CommitError>(resource)
        };
        let participants = shared_participants(&edited)?;
        let mut general = BTreeMap::new();
        let mut personal = BTreeMap::new();
        let requested: BTreeSet<_> = request.sections.iter().collect();
        if requested.len() != request.sections.len() {
            return Err(invalid("duplicate requested activity"));
        }
        for section in &source.input.sections {
            if !requested.is_empty() && !requested.contains(&section.name) {
                continue;
            }
            let mut all = Some(BTreeSet::new());
            let mut own = Some(BTreeSet::new());
            for member in std::iter::once(&section.name).chain(participants.get(&section.name).into_iter().flatten()) {
                let assignment = target(format!("assignment/{member}"))?;
                let resource = assignment.in_term(&draft.term);
                let on_roster = assignment.instructors.iter().any(|name| name == owner);
                let chain = |action| {
                    if admin {
                        Ok(book.allows(owner, true, action, resource).map_err(invalid)?.then(BTreeSet::new))
                    } else {
                        book.issuers(owner, action, resource).map_err(invalid)
                    }
                };
                let general_chain = chain(Action::Placement)?;
                let personal_chain = if !on_roster {
                    None
                } else if general_chain.is_some() {
                    general_chain.clone()
                } else {
                    chain(Action::PersonalPlacement)?
                };
                for (result, grant) in [(&mut all, general_chain), (&mut own, personal_chain)] {
                    if let (Some(current), Some(grant)) = (result.as_mut(), grant) {
                        current.extend(grant);
                    } else {
                        *result = None;
                    }
                }
            }
            if let Some(issuers) = all {
                general.insert(section.name.clone(), issuers);
            }
            if let Some(issuers) = own {
                personal.insert(section.name.clone(), issuers);
            }
        }
        let personal_mode = request.personal
            || general.is_empty()
            || (!requested.is_empty() && general.len() != requested.len() && personal.len() == requested.len());
        let selected = if personal_mode { personal } else { general };
        if selected.is_empty() || (!requested.is_empty() && selected.len() != requested.len()) {
            return Err(CommitError::Forbidden);
        }
        let mut issuers = BTreeSet::new();
        let mut allowed_rooms = BTreeSet::new();
        for room in &source.input.rooms {
            let room_used = source.input.sections.iter().any(|section| {
                selected.contains_key(&section.name)
                    && section.rooms.iter().any(|option| source.input.rooms[option.room].name == room.name)
            });
            if !room_used {
                continue;
            }
            let resource = target(format!("room/{}", room.name))?;
            let resource = resource.in_term(&draft.term);
            let chain = if admin {
                book.allows(owner, true, Action::PlaceInRoom, resource).map_err(invalid)?.then(BTreeSet::new)
            } else {
                book.issuers(owner, Action::PlaceInRoom, resource).map_err(invalid)?
            };
            if let Some(chain) = chain {
                allowed_rooms.insert(room.name.clone());
                issuers.extend(chain);
            }
        }
        let movable: BTreeSet<_> = source
            .input
            .sections
            .iter()
            .filter(|section| {
                selected.contains_key(&section.name)
                    && !section.time_slots.is_empty()
                    && (section.rooms.is_empty()
                        || section.rooms.iter().any(|room| allowed_rooms.contains(&source.input.rooms[room.room].name)))
            })
            .map(|section| section.name.clone())
            .collect();
        if movable.is_empty() {
            return Err(CommitError::Forbidden);
        }
        for section in &movable {
            issuers.extend(selected[section].iter().cloned());
        }
        if personal_mode {
            for change in &tx.changes {
                if change.key.strip_prefix(b"preferences/") == Some(owner.as_bytes()) {
                    continue;
                }
                let section = change.key.strip_prefix(b"assignment/").and_then(|key| std::str::from_utf8(key).ok());
                if !section.is_some_and(|name| movable.contains(name)) {
                    return Err(CommitError::Forbidden);
                }
            }
        }
        let protected_score = if admin || book.protected_score_prefix() == 0 {
            Vec::new()
        } else {
            let from = if book.protect_placement_only {
                previous.schedule()
            } else {
                SolverSnapshot::decode(base.clone()).and_then(|base| base.schedule())
            };
            from.map_err(|e| invalid(e.to_string()))?.score.levels[..book.protected_score_prefix()]
                .iter()
                .map(|&count| i32::from(count))
                .collect()
        };
        let mut unavailable = BTreeMap::new();
        for leaf in &evaluated.published.snapshot().leaves {
            if leaf.path.as_ref().and_then(|p| p.keys.first()).is_some_and(|k| k == b"prepared_meeting")
                && let Value::PreparedMeeting(section) = decode(&leaf.value)?
                && selected.contains_key(&section.code)
                && !movable.contains(&section.code)
            {
                let reason = if section.requires_room && section.rooms.is_empty() {
                    "No eligible room"
                } else if section.slots.is_empty() {
                    "No eligible time"
                } else {
                    "No permitted room in this run"
                };
                unavailable.insert(section.code, reason.into());
            }
        }
        let prepared = evaluated
            .published
            .snapshot()
            .leaves
            .iter()
            .filter(|leaf| {
                let kind = leaf.path.as_ref().and_then(|path| path.keys.first()).map(Vec::as_slice);
                kind.is_some_and(objective_kind)
                    || kind == Some(b"placement")
                    || (kind == Some(b"assignment")
                        && matches!(decode(&leaf.value), Ok(Value::Assignment(assignment))
                        if !source.invalid_assignments.contains(&assignment.section)))
            })
            .cloned()
            .collect();
        let job = SolveJob {
            id: Some(id),
            prepared,
            movable: movable.iter().cloned().collect(),
            allowed_rooms: allowed_rooms.into_iter().collect(),
            settings: request.settings.clone(),
            protected_score,
            personal_faculty: personal_mode.then(|| owner.to_owned()),
            personal_baseline: if personal_mode {
                previous
                    .assignments
                    .into_iter()
                    .filter(|(code, _)| !previous.invalid_assignments.contains(code))
                    .map(|(_, assignment)| assignment)
                    .collect()
            } else {
                Vec::new()
            },
        };
        let renamed_sections = evaluated
            .renames
            .into_iter()
            .filter_map(|(old, new)| {
                Some((new.strip_prefix("meeting/")?.to_owned(), old.strip_prefix("meeting/")?.to_owned()))
            })
            .collect();
        Ok((
            job,
            Review {
                base,
                edited,
                unavailable,
                draft,
                movable,
                renamed_sections,
                personal: personal_mode,
                authorization: Arc::new(authorization),
            },
            issuers,
        ))
    }
}

fn review_candidate(review: &Review, proposal: &mut SolvePreview, owner: &str, admin: bool) -> Result<(), CommitError> {
    let mut draft = review.draft.clone();
    // Assignment edits are encoded against the original natural keys. The
    // transaction evaluator applies the draft's cascades once to their union.
    let (base, _) = snapshot_records(&review.base)?;
    let mut seen = BTreeSet::new();
    if !base.contains_key(b"placement".as_slice())
        && !draft.changes.iter().any(|change| {
            matches!(change.after.as_ref().and_then(|record| record.value.as_ref()), Some(Value::Placement(_)))
        })
    {
        draft.changes.push(Change {
            before: None,
            after: Some(Record { value: Some(Value::Placement(Placement {})) }),
            rename: false,
        });
    }
    for edit in &mut proposal.edits {
        if !review.movable.contains(&edit.section)
            || !seen.insert(edit.section.clone())
            || (edit.slot.is_none() && edit.room.is_some())
        {
            return Err(invalid("worker returned a forbidden or duplicate assignment edit"));
        }
        if let Some(original) = review.renamed_sections.get(&edit.section) {
            edit.section.clone_from(original);
        }
        let key = format!("assignment/{}", edit.section);
        let before = base
            .get(key.as_bytes())
            .map(|bytes| Record::decode(bytes.as_slice()))
            .transpose()
            .map_err(|e| invalid(e.to_string()))?;
        let after = edit.slot.as_ref().map(|slot| Record {
            value: Some(Value::Assignment(Assignment {
                section: edit.section.clone(),
                slot: slot.clone(),
                room: edit.room.clone(),
            })),
        });
        if let Some(change) = draft.changes.iter_mut().find(|change| {
            [change.before.as_ref(), change.after.as_ref()]
                .into_iter()
                .flatten()
                .any(|record| matches!(&record.value, Some(Value::Assignment(value)) if value.section == edit.section))
        }) {
            change.after = after;
        } else if before != after {
            draft.changes.push(Change { before, after, rename: false });
        }
    }
    draft.changes.retain(|change| change.before != change.after);
    let score = if review.personal {
        let book =
            crate::authorization::GrantBook::from_wire(draft.term.clone(), review.authorization.as_ref().clone())
                .map_err(invalid)?
                .with_records(&base)?;
        let authority = CommitAuthority { book: &book, actor: owner, college_admin: admin, term: &draft.term };
        let transaction = SchedulingTransaction::parse(&draft)?;
        let mut records = apply_changes(&base, &transaction.changes)?;
        let before = transaction.project_prior_placement(&base, &records)?;
        let evaluated = transaction.evaluate(&base, &mut records, &authority, true, || {})?;
        let after = SolverSnapshot::decode(evaluated.published.snapshot().clone())
            .map_err(|error| invalid(error.to_string()))?;
        let before = SolverSnapshot::decode(before.snapshot().clone()).map_err(|error| invalid(error.to_string()))?;
        let faculty =
            before.input.faculty.iter().position(|faculty| faculty.name == owner).ok_or(CommitError::Forbidden)?;
        let prior = before.schedule().map_err(|error| invalid(error.to_string()))?;
        let result = after.schedule().map_err(|error| invalid(error.to_string()))?;
        crate::score::check_personal_placement(&prior, &result, faculty).map_err(CommitError::PersonalScore)?;
        evaluated.review
    } else {
        preview_commit(&review.base, &draft, owner, admin)?
    };
    proposal.base.clone_from(&review.base.root);
    proposal.movable = review.movable.iter().cloned().collect();
    proposal.score_delta = score.map_or_else(Vec::new, |score| score.expected_delta);
    proposal.solve_metadata = None;
    Ok(())
}

impl Registry {
    fn finish(&mut self, id: &str, result: SolveStatus) {
        if let Some(run) = self.runs.get_mut(id) {
            if let Some(worker) = self.workers.get_mut(&run.worker)
                && worker.run.as_deref() == Some(id)
            {
                worker.run = None;
            }
            run.review = None;
            run.status = result;
            run.started = Instant::now();
        }
    }
}

#[tonic::async_trait]
impl SolverRuns for SchedulingService {
    type WorkersStream = ResponseStream<WorkerDirectory>;
    type WatchStream = ResponseStream<SolveStatus>;
    type AttachStream = ResponseStream<WorkerCommand>;

    async fn workers(&self, request: Request<Empty>) -> Result<Response<Self::WorkersStream>, Status> {
        let (token, admin) = policy::credentials(&request).map_err(status)?;
        self.solver_account(&token, admin)?;
        let service = self.clone();
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            let mut previous = None;
            let mut last_update = Instant::now();
            loop {
                let Ok(account) = service.solver_account(&token, admin) else {
                    let _ = tx.send(Err(Status::permission_denied("solver session expired"))).await;
                    break;
                };
                let directory = {
                    let registry = service.solvers.lock().unwrap();
                    WorkerDirectory {
                        workers: registry
                            .workers
                            .values()
                            .map(|worker| {
                                let (max_seconds, max_memory_bytes) = solve_limits(&worker.info, admin);
                                SolverWorker {
                                    max_seconds,
                                    max_memory_bytes,
                                    busy: worker.run.is_some(),
                                    active_run: worker
                                        .run
                                        .as_ref()
                                        .filter(|id| {
                                            registry.runs.get(*id).is_some_and(|run| {
                                                admin || run.owner == account || run.issuers.contains(&account)
                                            })
                                        })
                                        .map(|id| SolveId { id: id.clone() }),
                                    ..worker.info.clone()
                                }
                            })
                            .collect(),
                    }
                };
                if previous.as_ref() != Some(&directory) || last_update.elapsed() >= Duration::from_secs(15) {
                    last_update = Instant::now();
                    previous = Some(directory.clone());
                    if tx.send(Ok(directory)).await.is_err() {
                        break;
                    }
                }
                tokio::select! {
                    () = tx.closed() => break,
                    () = tokio::time::sleep(Duration::from_millis(500)) => {}
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(rx))))
    }

    async fn start(&self, request: Request<StartSolve>) -> Result<Response<SolveId>, Status> {
        let (token, college_admin) = policy::credentials(&request).map_err(status)?;
        let owner = self.solver_account(&token, college_admin)?;
        let request = request.into_inner();
        let draft = request.draft.as_ref().ok_or_else(|| Status::invalid_argument("missing draft"))?;
        if draft.operation_id.len() != 16 {
            return Err(Status::invalid_argument("solver requests require a 16-byte operation ID"));
        }
        let id = SolveId {
            id: Sha256::digest([owner.as_bytes(), &draft.operation_id].concat())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        };
        let request_digest = Sha256::digest(request.encode_to_vec()).into();
        let settings = request.settings.clone().ok_or_else(|| Status::invalid_argument("missing solver settings"))?;
        let (admission, mut ready) = watch::channel(None);
        let dispatch = {
            let mut registry = self.solvers.lock().unwrap();
            let registry = &mut *registry;
            registry.runs.retain(|_, run| !run.status.terminal || run.started.elapsed() < Duration::from_secs(900));
            if let Some(existing) = registry.runs.get(&id.id) {
                if existing.college_admin != college_admin || existing.request_digest != request_digest {
                    return Err(Status::already_exists("solve operation ID was reused"));
                }
                ready = existing.admission.clone();
                false
            } else {
                let worker = registry
                    .workers
                    .get_mut(&request.worker)
                    .ok_or_else(|| Status::unavailable("solver is disconnected"))?;
                if worker.run.is_some() {
                    return Err(Status::resource_exhausted("solver is busy"));
                }
                let (max_seconds, max_memory_bytes) = solve_limits(&worker.info, college_admin);
                if !worker.info.engines.contains(&settings.engine)
                    || settings.dfs_depth > 8
                    || (settings.engine == "dfs" && (!settings.improve || settings.dfs_depth == 0))
                    || (settings.engine != "sat"
                        && (!settings.minimum_hallpasses.is_empty() || settings.stop_after_priority.is_some()))
                    || settings.seconds == 0
                    || settings.memory_bytes == 0
                    || settings.stop_after_priority.is_some_and(|priority| priority > 49)
                    || settings
                        .minimum_hallpasses
                        .iter()
                        .any(|(&level, &count)| !(1..=49).contains(&level) || count > i16::MAX as u32)
                {
                    return Err(Status::invalid_argument("settings exceed worker capabilities"));
                }
                if settings.seconds > max_seconds || settings.memory_bytes > max_memory_bytes {
                    return Err(Status::invalid_argument(format!(
                        "solve limits are {max_seconds} seconds and {max_memory_bytes} bytes for this role and worker"
                    )));
                }
                if !college_admin && (!settings.minimum_hallpasses.is_empty() || settings.stop_after_priority.is_some())
                {
                    return Err(Status::permission_denied("advanced SAT settings require the college role"));
                }
                if registry.runs.len() >= 256 {
                    let oldest = registry
                        .runs
                        .iter()
                        .filter(|(_, run)| run.status.terminal)
                        .min_by_key(|(_, run)| run.started)
                        .map(|(id, _)| id.clone());
                    if let Some(oldest) = oldest {
                        registry.runs.remove(&oldest);
                    } else {
                        return Err(Status::resource_exhausted("too many solver runs"));
                    }
                }
                worker.run = Some(id.id.clone());
                registry.runs.insert(
                    id.id.clone(),
                    Run {
                        owner: owner.clone(),
                        token: token.to_vec(),
                        college_admin,
                        worker: request.worker.clone(),
                        request_digest,
                        admission: ready.clone(),
                        issuers: BTreeSet::new(),
                        status: SolveStatus {
                            run: Some(id.clone()),
                            phase: "preparing".to_owned(),
                            limits: Some(settings),
                            ..Default::default()
                        },
                        started: Instant::now(),
                        review: None,
                        authority_lost: false,
                        observation_policy: None,
                    },
                );
                true
            }
        };
        if dispatch {
            let service = self.clone();
            let run_id = id.clone();
            tokio::spawn(async move {
                let prepare_service = service.clone();
                let prepare_id = run_id.clone();
                let worker_name = request.worker.clone();
                let prepared = tokio::task::spawn_blocking(move || {
                    prepare_service.prepare_job(&request, &owner, college_admin, prepare_id)
                })
                .await
                .map_err(|_| Status::internal("solve preparation failed"))
                .and_then(|result| result.map_err(status));
                let mut registry = service.solvers.lock().unwrap();
                let Some(run) = registry.runs.get(&run_id.id) else {
                    admission.send_replace(Some(Err(Status::unavailable("solver reservation ended"))));
                    return;
                };
                if run.status.terminal || !run.admission.same_channel(&admission.subscribe()) {
                    admission.send_replace(Some(Err(Status::unavailable("solver reservation ended"))));
                    return;
                }
                let failure = match prepared {
                    Ok((job, review, issuers)) => {
                        let sent = registry.workers.get(&worker_name).is_some_and(|worker| {
                            worker.run.as_ref() == Some(&run_id.id)
                                && worker
                                    .commands
                                    .try_send(Ok(WorkerCommand { command: Some(Command::Run(job)) }))
                                    .is_ok()
                        });
                        if sent {
                            let run = registry.runs.get_mut(&run_id.id).unwrap();
                            run.observation_policy = Some(Arc::clone(&review.authorization));
                            run.review = Some(review);
                            run.issuers = issuers;
                            run.status.phase = "running".into();
                            admission.send_replace(Some(Ok(())));
                            return;
                        }
                        Status::unavailable("solver disconnected before dispatch")
                    }
                    Err(error) => error,
                };
                let failed = SolveStatus {
                    terminal: true,
                    phase: "rejected".into(),
                    detail: failure.message().into(),
                    ..run.status.clone()
                };
                registry.finish(&run_id.id, failed);
                admission.send_replace(Some(Err(failure)));
            });
        } else {
            drop(admission);
        }
        // A retry during preparation must observe the same admission decision.
        ready
            .wait_for(Option::is_some)
            .await
            .map_err(|_| Status::internal("solver admission stopped"))?
            .clone()
            .expect("admission resolved")?;
        Ok(Response::new(id))
    }

    async fn watch(&self, request: Request<SolveId>) -> Result<Response<Self::WatchStream>, Status> {
        let (token, admin) = policy::credentials(&request).map_err(status)?;
        let id = request.into_inner().id;
        let mut previous = Some(self.run_status(&id, &token, admin)?);
        let service = self.clone();
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            loop {
                if let Some(current) = previous.take() {
                    let terminal = current.terminal;
                    if tx.send(Ok(current.clone())).await.is_err() || terminal {
                        break;
                    }
                    previous = Some(current);
                }
                loop {
                    tokio::select! {
                        () = tx.closed() => return,
                        () = tokio::time::sleep(Duration::from_millis(250)) => {}
                    }
                    match service.run_status(&id, &token, admin) {
                        Ok(current) if previous.as_ref() == Some(&current) => {}
                        Ok(current) => {
                            previous = Some(current);
                            break;
                        }
                        Err(error) => {
                            let _ = tx.send(Err(error)).await;
                            return;
                        }
                    }
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(rx))))
    }

    async fn cancel(&self, request: Request<SolveId>) -> Result<Response<Empty>, Status> {
        let (token, admin) = policy::credentials(&request).map_err(status)?;
        let request = request.into_inner();
        self.run_status(&request.id, &token, admin)?;
        let mut registry = self.solvers.lock().unwrap();
        let run = registry.runs.get(&request.id).ok_or_else(|| Status::not_found("unknown solve"))?;
        if !run.status.terminal {
            if run.observation_policy.is_none() {
                let cancelled = SolveStatus { terminal: true, phase: "cancelled".into(), ..run.status.clone() };
                registry.finish(&request.id, cancelled);
            } else if run.review.is_some()
                && let Some(worker) = registry.workers.get(&run.worker)
            {
                worker
                    .commands
                    .try_send(Ok(WorkerCommand { command: Some(Command::Cancel(request)) }))
                    .map_err(|_| Status::unavailable("could not reach worker"))?;
            }
        }
        Ok(Response::new(Empty {}))
    }

    async fn attach(&self, request: Request<Streaming<WorkerEvent>>) -> Result<Response<Self::AttachStream>, Status> {
        let secret = request
            .metadata()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(|| Status::unauthenticated("missing worker credential"))?
            .to_owned();
        let mut inbound = request.into_inner();
        let Some(Event::Register(info)) = tokio::time::timeout(Duration::from_secs(5), inbound.message())
            .await
            .map_err(|_| Status::deadline_exceeded("worker registration timed out"))??
            .and_then(|message| message.event)
        else {
            return Err(Status::invalid_argument("expected worker registration"));
        };
        if info.name.is_empty()
            || !info.name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(Status::invalid_argument("invalid worker name"));
        }
        let credentials = std::env::var_os("MARMOT_WORKER_CREDENTIALS")
            .ok_or_else(|| Status::permission_denied("worker registration is disabled"))?;
        let expected = std::fs::read_to_string(std::path::Path::new(&credentials).join(&info.name))
            .map_err(|_| Status::permission_denied("unknown worker"))?;
        let difference = Sha256::digest(expected.trim().as_bytes())
            .iter()
            .zip(Sha256::digest(secret.as_bytes()))
            .fold(0, |difference, (&expected, supplied)| difference | (expected ^ supplied));
        if expected.trim().len() < 32 || difference != 0 {
            return Err(Status::permission_denied("invalid worker credential"));
        }
        let (commands, output) = mpsc::channel(4);
        let generation = {
            let mut registry = self.solvers.lock().unwrap();
            if registry.workers.contains_key(&info.name) {
                return Err(Status::already_exists("worker is already connected"));
            }
            registry.generation += 1;
            let generation = registry.generation;
            registry.workers.insert(
                info.name.clone(),
                Worker { info: info.clone(), generation, commands: commands.clone(), run: None },
            );
            generation
        };
        let service = self.clone();
        tokio::spawn(async move {
            let mut check = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::select! {
                    result = inbound.message() => {
                        match result.ok().flatten().and_then(|message| message.event) {
                            Some(Event::Status(report)) => service.worker_status(&info.name, generation, report).await,
                            Some(Event::Heartbeat(_)) => {
                                let _ = commands.try_send(Ok(WorkerCommand { command: Some(Command::Heartbeat(Empty {})) }));
                            }
                            _ => break,
                        }
                    }
                    () = commands.closed() => break,
                    _ = check.tick() => service.check_run_authority(&info.name, generation),
                }
            }
            let mut registry = service.solvers.lock().unwrap();
            if registry.workers.get(&info.name).is_some_and(|worker| worker.generation == generation)
                && let Some(worker) = registry.workers.remove(&info.name)
                && let Some(id) = worker.run
                && let Some(run) = registry.runs.get(&id)
            {
                let failed =
                    SolveStatus { terminal: true, phase: "disconnected".into(), candidate: None, ..run.status.clone() };
                registry.finish(&id, failed);
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(output))))
    }
}

impl SchedulingService {
    fn policy_is_current(
        &self,
        initial: &crate::wire::AuthorizationState,
        owner: &str,
        admin: bool,
        issuers: &BTreeSet<String>,
    ) -> bool {
        if admin {
            return true;
        }
        let snapshot = self.publisher.borrow();
        let current = snapshot
            .snapshot()
            .leaves
            .iter()
            .find(|leaf| {
                leaf.path.as_ref().is_some_and(|path| path.keys.len() == 1 && path.keys[0] == b"authorization")
            })
            .and_then(|leaf| decode(&leaf.value).ok());
        let Some(Value::Authorization(current)) = current else {
            return false;
        };
        let relevant = |actor: &str| actor == owner || issuers.contains(actor);
        current.term_closed == initial.term_closed
            && current.closed_departments == initial.closed_departments
            && current.protected_score_prefix == initial.protected_score_prefix
            && current.protect_placement_only == initial.protect_placement_only
            && current
                .grants
                .iter()
                .filter(|grant| relevant(&grant.grantee))
                .eq(initial.grants.iter().filter(|grant| relevant(&grant.grantee)))
            && current
                .restrictions
                .iter()
                .filter(|rule| relevant(&rule.actor))
                .eq(initial.restrictions.iter().filter(|rule| relevant(&rule.actor)))
            && issuers.iter().all(|issuer| {
                current.college_administrators.contains(issuer) == initial.college_administrators.contains(issuer)
            })
    }

    fn check_run_authority(&self, worker: &str, generation: u64) {
        let active = {
            let registry = self.solvers.lock().unwrap();
            registry
                .workers
                .get(worker)
                .filter(|worker| worker.generation == generation)
                .and_then(|worker| worker.run.as_ref())
                .and_then(|id| {
                    let run = registry.runs.get(id)?;
                    let review = run.review.as_ref()?;
                    (!run.authority_lost).then(|| {
                        (
                            id.clone(),
                            run.token.clone(),
                            run.owner.clone(),
                            run.college_admin,
                            run.issuers.clone(),
                            review.authorization.clone(),
                        )
                    })
                })
        };
        let Some((id, token, owner, admin, issuers, authorization)) = active else {
            return;
        };
        if self.solver_account(&token, admin).ok().as_deref() == Some(owner.as_str())
            && self.policy_is_current(&authorization, &owner, admin, &issuers)
        {
            return;
        }
        let mut registry = self.solvers.lock().unwrap();
        if let Some(worker) = registry
            .workers
            .get(worker)
            .filter(|worker| worker.generation == generation && worker.run.as_ref() == Some(&id))
            && worker
                .commands
                .try_send(Ok(WorkerCommand { command: Some(Command::Cancel(SolveId { id: id.clone() })) }))
                .is_ok()
            && let Some(run) = registry.runs.get_mut(&id)
        {
            run.authority_lost = true;
        }
    }

    fn run_status(&self, id: &str, token: &[u8], admin: bool) -> Result<SolveStatus, Status> {
        let account = self.solver_account(token, admin)?;
        let registry = self.solvers.lock().unwrap();
        let run = registry.runs.get(id).ok_or_else(|| Status::not_found("unknown solve"))?;
        let owns = account == run.owner && (admin || !run.college_admin);
        let current = !run.authority_lost
            && run
                .observation_policy
                .as_ref()
                .is_none_or(|policy| self.policy_is_current(policy, &run.owner, run.college_admin, &run.issuers));
        if !owns && !admin && (!run.issuers.contains(&account) || !current) {
            return Err(Status::permission_denied("solve status is outside your authority"));
        }
        let mut report = run.status.clone();
        if !owns || !current {
            report.coverage = None;
            report.candidate = None;
        }
        Ok(report)
    }

    async fn worker_status(&self, worker: &str, generation: u64, mut report: SolveStatus) {
        let Some(id) = report.run.as_ref().map(|id| id.id.clone()) else {
            return;
        };
        let review = {
            let mut registry = self.solvers.lock().unwrap();
            if !registry
                .workers
                .get(worker)
                .is_some_and(|worker| worker.generation == generation && worker.run.as_ref() == Some(&id))
            {
                return;
            }
            let Some(run) = registry.runs.get_mut(&id) else {
                return;
            };
            report.limits.clone_from(&run.status.limits);
            if !report.terminal {
                report.coverage = None;
                report.candidate = None;
                run.status = report;
                return;
            }
            run.review.take().map(|review| {
                (
                    review,
                    run.owner.clone(),
                    run.token.clone(),
                    run.college_admin,
                    run.issuers.clone(),
                    run.authority_lost,
                )
            })
        };
        if let Some((review, owner, token, admin, issuers, authority_lost)) = review {
            let service = self.clone();
            report = tokio::task::spawn_blocking(move || {
                if report.candidate.is_none() {
                    report.coverage = None;
                }
                if let Some(candidate) = &mut report.candidate {
                    let result = if authority_lost
                        || service.solver_account(&token, admin).ok().as_deref() != Some(owner.as_str())
                        || !service.policy_is_current(&review.authorization, &owner, admin, &issuers)
                    {
                        Err(CommitError::Forbidden)
                    } else {
                        review_candidate(&review, candidate, &owner, admin).and_then(|()| {
                            if let Some(coverage) = &mut report.coverage {
                                for absence in &mut coverage.fixed_absences {
                                    absence.reason = review
                                        .unavailable
                                        .get(&absence.section)
                                        .cloned()
                                        .unwrap_or_else(|| "Outside this run’s scope".into());
                                }
                                explain_coverage(&review.edited, coverage)?;
                            }
                            Ok(())
                        })
                    };
                    if let Err(error) = result {
                        report.coverage = None;
                        report.candidate = None;
                        report.phase = "rejected".into();
                        report.detail = status(error).message().into();
                    }
                }
                report
            })
            .await
            .unwrap_or_else(|_| SolveStatus {
                terminal: true,
                phase: "failed".into(),
                run: Some(SolveId { id: id.clone() }),
                ..Default::default()
            });
        } else {
            report.coverage = None;
            report.candidate = None;
        }
        self.solvers.lock().unwrap().finish(&id, report);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{
        Course, Department, Meeting, Section, SectionMeeting, Slot, SolveSettings, Term, scheduling_server::Scheduling,
    };

    #[tokio::test]
    async fn reserves_one_worker_and_checks_the_terminal_candidate() {
        let (server, _) = SchedulingService::open(std::path::Path::new(":memory:")).unwrap();
        server.bootstrap(Term { name: "Test".into(), ..Default::default() }, "Admin", "initial").unwrap();
        let token = server.store.login("Admin", "initial").unwrap();
        let authenticated = |request: Request<()>| {
            let mut request = request;
            request.metadata_mut().insert_bin("marmot-session-bin", tonic::metadata::MetadataValue::from_bytes(&token));
            request
                .metadata_mut()
                .insert("marmot-acting-role", tonic::metadata::MetadataValue::from_static("college-admin"));
            request.into_parts().0
        };
        let section = |code: &str| {
            [
                Value::Section(Section {
                    code: code.into(),
                    course: "CS 1000".into(),
                    department: "Computing".into(),
                    ..Default::default()
                }),
                Value::SectionMeeting(SectionMeeting {
                    code: format!("{code}.1"),
                    meeting: format!("{code}.1"),
                    ..Default::default()
                }),
                Value::Meeting(Meeting {
                    code: format!("{code}.1"),
                    slots: vec!["M0900".into()],
                    ..Default::default()
                }),
            ]
        };
        let seed = CommitRequest {
            operation_id: b"seed".to_vec(),
            term: "Test".into(),
            changes: [
                Value::Department(Department { name: "Computing".into() }),
                Value::Course(Course { code: "CS 1000".into(), department: "Computing".into(), ..Default::default() }),
                Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
            ]
            .into_iter()
            .chain(section("CS 1000-01"))
            .chain(section("CS 1000-02"))
            .map(|value| Change { before: None, after: Some(Record { value: Some(value) }), rename: false })
            .collect(),
            ..Default::default()
        };
        let base = server
            .commit(Request::from_parts(authenticated(Request::new(())), Default::default(), seed))
            .await
            .unwrap()
            .into_inner();
        let (commands, mut received) = mpsc::channel(4);
        server.solvers.lock().unwrap().workers.insert(
            "test".into(),
            Worker {
                info: SolverWorker {
                    name: "test".into(),
                    engines: vec!["sat".into(), "dfs".into()],
                    max_seconds: 7200,
                    max_memory_bytes: 128 * 1024 * 1024 * 1024,
                    ..Default::default()
                },
                generation: 1,
                commands,
                run: None,
            },
        );
        let request = |operation, root| {
            Request::from_parts(
                authenticated(Request::new(())),
                Default::default(),
                StartSolve {
                    base: Some(root),
                    draft: Some(CommitRequest {
                        operation_id: vec![operation; 16],
                        term: "Test".into(),
                        ..Default::default()
                    }),
                    settings: Some(SolveSettings {
                        engine: "sat".into(),
                        seconds: 3600,
                        memory_bytes: 96 * 1024 * 1024 * 1024,
                        ..Default::default()
                    }),
                    worker: "test".into(),
                    sections: vec!["CS 1000-01.1".into()],
                    personal: false,
                },
            )
        };
        let mut non_admin = request(3, base.clone());
        non_admin.metadata_mut().remove("marmot-acting-role");
        let mut directory = server
            .workers(Request::from_parts(non_admin.metadata().clone(), Default::default(), Empty {}))
            .await
            .unwrap()
            .into_inner();
        use tokio_stream::StreamExt;
        let info = directory.next().await.unwrap().unwrap().workers.remove(0);
        assert_eq!((info.max_seconds, info.max_memory_bytes), (600, 96 * 1024 * 1024 * 1024));
        non_admin.get_mut().settings.as_mut().unwrap().seconds = 601;
        assert_eq!(server.start(non_admin).await.unwrap_err().code(), tonic::Code::InvalidArgument);
        let mut over_memory = request(4, base.clone());
        over_memory.get_mut().settings.as_mut().unwrap().memory_bytes += 1;
        assert_eq!(server.start(over_memory).await.unwrap_err().code(), tonic::Code::InvalidArgument);
        let mut dfs = request(5, base.clone());
        let settings = dfs.get_mut().settings.as_mut().unwrap();
        settings.engine = "dfs".into();
        settings.improve = true;
        settings.dfs_depth = 1;
        let error = server.start(dfs).await.unwrap_err();
        assert_eq!(error.code(), tonic::Code::InvalidArgument);
        assert!(error.message().contains("incumbent"));
        assert!(received.try_recv().is_err());
        let mut advanced = request(6, base.clone());
        advanced.metadata_mut().remove("marmot-acting-role");
        let settings = advanced.get_mut().settings.as_mut().unwrap();
        settings.seconds = 600;
        settings.stop_after_priority = Some(1);
        assert_eq!(server.start(advanced).await.unwrap_err().code(), tonic::Code::PermissionDenied);
        let id = server.start(request(1, base.clone())).await.unwrap().into_inner();
        assert_eq!(server.start(request(1, base.clone())).await.unwrap().into_inner(), id);
        assert_eq!(server.start(request(2, base.clone())).await.unwrap_err().code(), tonic::Code::ResourceExhausted);
        let Some(Command::Run(job)) = received.recv().await.unwrap().unwrap().command else {
            panic!("missing solve job");
        };
        assert_eq!(job.movable, ["CS 1000-01.1"]);
        let mut reused = request(1, base.clone());
        reused.get_mut().sections.clear();
        assert_eq!(server.start(reused).await.unwrap_err().code(), tonic::Code::AlreadyExists);
        let progress = SolveStatus {
            run: Some(id.clone()),
            phase: "probing".into(),
            candidate: Some(SolvePreview::default()),
            coverage: Some(Default::default()),
            ..Default::default()
        };
        server.worker_status("test", 0, SolveStatus { terminal: true, ..progress.clone() }).await;
        assert_eq!(server.run_status(&id.id, &token, true).unwrap().phase, "running");
        server.worker_status("test", 1, progress).await;
        let visible = server.run_status(&id.id, &token, true).unwrap();
        assert!(visible.candidate.is_none() && visible.coverage.is_none());
        assert_eq!(visible.phase, "probing");
        assert_eq!(visible.limits, job.settings);
        let limits = job.settings.unwrap();
        assert_eq!((limits.seconds, limits.memory_bytes), (3600, 96 * 1024 * 1024 * 1024));
        assert!(job.prepared.iter().all(|leaf| !matches!(decode(&leaf.value), Ok(Value::Authorization(_)))));
        server
            .cancel(Request::from_parts(authenticated(Request::new(())), Default::default(), id.clone()))
            .await
            .unwrap();
        assert!(
            matches!(received.recv().await.unwrap().unwrap().command, Some(Command::Cancel(cancelled)) if cancelled == id)
        );
        let edit =
            crate::wire::ProposedPlacement { section: "CS 1000-02.1".into(), slot: Some("M0900".into()), room: None };
        server
            .worker_status(
                "test",
                1,
                SolveStatus {
                    run: Some(id.clone()),
                    terminal: true,
                    phase: "cancelled".into(),
                    candidate: Some(SolvePreview { edits: vec![edit], ..Default::default() }),
                    ..Default::default()
                },
            )
            .await;
        let terminal = server.run_status(&id.id, &token, true).unwrap();
        assert_eq!(terminal.phase, "rejected");
        assert!(terminal.candidate.is_none());
        assert_eq!(server.publisher.borrow().root(), base);
        let stale = || request(2, crate::wire::Root { hash: vec![0; 32] });
        let (first, concurrent) = tokio::join!(server.start(stale()), server.start(stale()));
        for reply in [first, concurrent, server.start(stale()).await] {
            assert_eq!(reply.unwrap_err().code(), tonic::Code::Aborted);
        }
        {
            let mut registry = server.solvers.lock().unwrap();
            assert!(registry.workers["test"].run.is_none());
            registry.runs.get_mut(&id.id).unwrap().started -= Duration::from_secs(901);
        }
        // Expiry frees the operation ID for a different request.
        let mut fresh = request(1, base);
        fresh.get_mut().settings.as_mut().unwrap().seconds = 30;
        assert_eq!(server.start(fresh).await.unwrap().into_inner(), id);
        assert_eq!(server.run_status(&id.id, &token, true).unwrap().phase, "running");
    }
}
