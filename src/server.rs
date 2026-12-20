//! Scheduling transactions and publication of their natural-key snapshot.
use crate::authorization::record_key;
use crate::store::{
    Change, CommitError, ReceiptContext, Records, Store, accounts, calendar, catalog, facilities, meetings,
    organization, policies, sections,
};
use crate::sync::wire::accounts_server::Accounts;
use crate::sync::wire::record::Value;
use crate::sync::wire::scheduling_server::Scheduling;
use crate::sync::wire::{
    CommitRequest, DependentId, DependentList, DependentRequest, Empty, LoginRequest, LoginSession, Record, Root,
    SessionIdentity, SetPasswordRequest, Term,
};
use crate::sync::{Published, SyncService};
use prost::Message;
use std::collections::BTreeSet;
use std::path::Path as FilePath;
use std::sync::Arc;
use tokio::sync::watch;
use tonic::{Request, Response, Status};

pub(crate) mod logging;
mod policy;
mod proposals;
mod solver_runs;
#[cfg(test)]
use crate::transactions::cascade;
use crate::transactions::{
    CommitAuthority, Rename, SchedulingTransaction, apply_changes, canonical, decode, has_stable_meeting_refs, invalid,
    prepare, resolve_meeting_ids,
};
use logging::{Effects, TransactionLog};

#[derive(Clone)]
pub struct SchedulingService {
    store: Arc<Store>,
    publisher: watch::Sender<Arc<Published>>,
    proposals: Arc<std::sync::Mutex<proposals::Registry>>,
    solvers: Arc<std::sync::Mutex<solver_runs::Registry>>,
}

impl SchedulingService {
    pub fn open(path: &FilePath) -> Result<(Self, SyncService), CommitError> {
        let store = Store::open(path)?;
        let initial = store.read(|db, records| {
            let published = policy::published(db, records, prepare(records, &BTreeSet::new())?)?;
            logging::startup(path, records, &published);
            Ok(published)
        })?;
        let (publisher, sync) = SyncService::new(initial);
        Ok((
            Self { store: Arc::new(store), publisher, proposals: Default::default(), solvers: Default::default() },
            sync,
        ))
    }

    pub fn bootstrap(&self, term: Term, account: &str, password: &str) -> Result<(), CommitError> {
        let (key, value) = canonical(Record { value: Some(Value::Term(term)) })?;
        let verifier = accounts::hash_password(password)?;
        let mut operation = [0; 32];
        getrandom::fill(&mut operation).map_err(|_| CommitError::CredentialFailure)?;
        self.store.commit(
            &operation,
            &[Change { key, before: None, after: Some(value) }],
            |_| Ok(ReceiptContext { account: None, identity: b"local bootstrap".to_vec() }),
            |db, base, records| {
                if !base.is_empty() {
                    return Err(invalid("bootstrap requires an empty database"));
                }
                accounts::bootstrap_account(db, account, &verifier)?;
                sync_policy_targets(db, records, Vec::new())?;
                policy::published(db, records, prepare(records, &BTreeSet::new())?)
            },
            &self.publisher,
        )?;
        Ok(())
    }

    pub fn audit(&self, directory: &FilePath) -> Result<bool, CommitError> {
        self.store.audit(
            |db, records| policy::published(db, records, prepare(records, &BTreeSet::new())?),
            |published, rebuilt| save_audit(directory, published, rebuilt),
            &self.publisher,
        )
    }
}

#[tonic::async_trait]
impl Accounts for SchedulingService {
    async fn issue_dependent(&self, request: Request<DependentRequest>) -> Result<Response<LoginSession>, Status> {
        let (parent, admin) = policy::credentials(&request).map_err(status)?;
        let token = self.store.issue_dependent(&parent, admin, request.into_inner()).map_err(status)?;
        Ok(Response::new(LoginSession { token: token.to_vec() }))
    }
    async fn dependents(&self, request: Request<Empty>) -> Result<Response<DependentList>, Status> {
        let (parent, _) = policy::credentials(&request).map_err(status)?;
        Ok(Response::new(DependentList { sessions: self.store.dependents(&parent).map_err(status)? }))
    }
    async fn revoke_dependent(&self, request: Request<DependentId>) -> Result<Response<Empty>, Status> {
        let (parent, _) = policy::credentials(&request).map_err(status)?;
        self.store.revoke_dependent(&parent, &request.get_ref().id).map_err(status)?;
        Ok(Response::new(Empty {}))
    }

    async fn login(&self, request: Request<LoginRequest>) -> Result<Response<LoginSession>, Status> {
        let store = Arc::clone(&self.store);
        let request = request.into_inner();
        let token = tokio::task::spawn_blocking(move || store.login(&request.account, &request.password))
            .await
            .map_err(|_| Status::internal("credential worker failed"))?
            .map_err(status)?;
        Ok(Response::new(LoginSession { token: token.to_vec() }))
    }

    async fn logout(&self, request: Request<Empty>) -> Result<Response<Empty>, Status> {
        let (token, _) = policy::credentials(&request).map_err(status)?;
        let store = Arc::clone(&self.store);
        tokio::task::spawn_blocking(move || store.logout(&token))
            .await
            .map_err(|_| Status::internal("credential worker failed"))?
            .map_err(status)?;
        Ok(Response::new(Empty {}))
    }

    async fn who_am_i(&self, request: Request<Empty>) -> Result<Response<SessionIdentity>, Status> {
        let (token, _) = policy::credentials(&request).map_err(status)?;
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.store.inspect(|db| {
                let account = accounts::authenticate(db, &token)?;
                Ok(SessionIdentity {
                    dependent: account.dependent,
                    account: account.name,
                    root: Some(service.publisher.borrow().root()),
                })
            })
        })
        .await
        .map_err(|_| Status::internal("credential worker failed"))?
        .map(Response::new)
        .map_err(status)
    }

    async fn set_password(&self, request: Request<SetPasswordRequest>) -> Result<Response<Empty>, Status> {
        let store = Arc::clone(&self.store);
        let request = request.into_inner();
        tokio::task::spawn_blocking(move || {
            store.set_password(
                &request.token,
                request.acting_as_college_admin,
                &request.account,
                request.password.as_deref(),
            )
        })
        .await
        .map_err(|_| Status::internal("credential worker failed"))?
        .map_err(status)?;
        Ok(Response::new(Empty {}))
    }
}

#[tonic::async_trait]
impl Scheduling for SchedulingService {
    async fn commit(&self, request: Request<CommitRequest>) -> Result<Response<Root>, Status> {
        let credentials = policy::credentials(&request);
        let request = request.into_inner();
        let (token, college_admin) = match credentials {
            Ok(credentials) => credentials,
            Err(error) => {
                let result = Err(status(error));
                TransactionLog::new("scheduling", &request.operation_id, &request.term, false).finish(&result);
                return result.map(Response::new);
            }
        };
        let service = self.clone();
        tokio::task::spawn_blocking(move || service.commit_request(request, &token, college_admin))
            .await
            .map_err(|error| Status::internal(format!("scheduling worker failed: {error}")))?
            .map(Response::new)
    }
}

impl SchedulingService {
    fn commit_request(&self, request: CommitRequest, token: &[u8], college_admin: bool) -> Result<Root, Status> {
        let mut log = TransactionLog::new("scheduling", &request.operation_id, &request.term, college_admin);
        let stable = has_stable_meeting_refs(&request);
        let parsed = (!stable).then(|| SchedulingTransaction::parse(&request)).transpose();
        if let Ok(Some(transaction)) = &parsed {
            log.requested.extend(transaction.changes.iter().map(|change| logging::kind(&change.key)));
        }
        if stable {
            for change in &request.changes {
                if let Some(key) = change
                    .after
                    .as_ref()
                    .or(change.before.as_ref())
                    .and_then(|record| record.value.as_ref())
                    .and_then(record_key)
                {
                    log.requested.insert(logging::kind(key.as_bytes()));
                }
            }
        }
        if request.solve_metadata.is_some() {
            log.requested.insert("solve_metadata".to_owned());
        }
        let result = log.scope(|| {
            let request_identity = request.encode_to_vec();
            let transaction = parsed.map_err(|error| {
                if let Ok(account) = self.store.inspect(|db| accounts::authenticate(db, token)) {
                    log.actor.replace(Some(account.name));
                }
                status(error)
            })?;
            self.store
                .commit(
                    &request.operation_id,
                    transaction.as_ref().map_or(&[], |tx| tx.changes.as_slice()),
                    |db| {
                        let account = accounts::authenticate(db, token)?;
                        log.actor.replace(Some(account.name.clone()));
                        Ok(policy::receipt_context(account.name, college_admin, b"scheduling", &request_identity))
                    },
                    |db, base, records| {
                        let resolved;
                        let transaction = if stable {
                            resolved = SchedulingTransaction::parse(resolve_meeting_ids(&request, base)?.as_ref())?;
                            *records = apply_changes(base, &resolved.changes)?;
                            &resolved
                        } else {
                            transaction.as_ref().expect("non-stable transaction was parsed")
                        };
                        log.preconditions.set(true);
                        let account = accounts::authenticate(db, token)?;
                        if college_admin && !account.college_administrator {
                            return Err(CommitError::Forbidden);
                        }
                        let limits = account.dependent.as_ref().filter(|d| d.restricted).map(|d| d.grants.as_slice());
                        // Store::commit holds the writer lock through publication, including policy changes.
                        let current = Arc::clone(&self.publisher.borrow());
                        let book =
                            current.authority.as_deref().ok_or_else(|| invalid("missing published authority"))?;
                        let authority =
                            CommitAuthority { book, limits, actor: &account.name, college_admin, term: &request.term };
                        let evaluated =
                            transaction.evaluate(base, records, &authority, false, || log.authorized.set(true))?;
                        for rename in &transaction.renames {
                            organization::rename(db, rename)?;
                            calendar::rename(db, rename)?;
                            catalog::rename(db, rename)?;
                            if let Rename::Faculty(old, new) = rename {
                                accounts::rename(db, old, new)?;
                            }
                        }
                        for key in base.keys().filter(|key| !records.contains_key(*key)) {
                            if let Some(name) = faculty_key(key)? {
                                accounts::remove_faculty(db, name)?;
                            }
                        }
                        for key in records.keys().filter(|key| !base.contains_key(*key)) {
                            if let Some(name) = faculty_key(key)? {
                                accounts::provision(db, name)?;
                            }
                        }
                        for (old, new) in &evaluated.renames {
                            facilities::rename(db, old, new)?;
                            if let (Some(old), Some(new)) =
                                (old.strip_prefix("slot_tag/"), new.strip_prefix("slot_tag/"))
                            {
                                calendar::rename_tag(db, old, new)?;
                            }
                            if let (Some(old), Some(new)) = (old.strip_prefix("section/"), new.strip_prefix("section/"))
                            {
                                sections::rename(db, old, new)?;
                            }
                        }
                        sync_policy_targets(db, records, evaluated.renames.clone())?;
                        policies::revoke_departed_faculty_grants(db, |account, department| {
                            let key = format!("faculty/{account}");
                            Ok(matches!(records.get(key.as_bytes()).map(|bytes| decode(bytes)).transpose()?,
                            Some(Value::Faculty(faculty)) if faculty.department == department))
                        })?;
                        let scheduling = if meetings::assign_ids(db, base, records, &evaluated.renames)? {
                            prepare(records, &BTreeSet::new())?
                        } else {
                            evaluated.published
                        };
                        let next = policy::published(db, records, scheduling)?;
                        log.effects.replace(Effects::collect(
                            base,
                            records,
                            &self.publisher.borrow(),
                            &next,
                            &evaluated.renames,
                        ));
                        Ok(next)
                    },
                    &self.publisher,
                )
                .map(|hash| Root { hash })
                .map_err(status)
        });
        log.finish(&result);
        result
    }
}

fn key_text(key: &[u8]) -> Result<&str, CommitError> {
    std::str::from_utf8(key).map_err(|_| invalid("invalid record key"))
}

fn sync_policy_targets(
    db: &sqlite::Connection,
    records: &Records,
    mut renames: Vec<(String, String)>,
) -> Result<(), CommitError> {
    let mut virtual_keys = BTreeSet::new();
    let mut targets = BTreeSet::new();
    for key in records.keys() {
        let key = key_text(key)?;
        if key == "solve_metadata" || key.starts_with("assignment/") {
            continue;
        }
        targets.insert(("record", key));
        if let Some(department) = key.strip_prefix("department/") {
            targets.insert(("department", department));
        }
        if let Some(faculty) = key.strip_prefix("faculty/") {
            virtual_keys.insert(format!("availability/{faculty}"));
            virtual_keys.insert(format!("preferences/{faculty}"));
        }
        if let Some(selector) = key.strip_prefix("section_meeting/") {
            virtual_keys.insert(format!("assignment/{selector}"));
        }
    }
    targets.extend(virtual_keys.iter().map(|key| ("record", key.as_str())));
    let mut virtual_renames = Vec::new();
    for (old, new) in &renames {
        for (kind, derived) in
            [("faculty/", &["availability/", "preferences/"][..]), ("section_meeting/", &["assignment/"][..])]
        {
            if let (Some(old), Some(new)) = (old.strip_prefix(kind), new.strip_prefix(kind)) {
                virtual_renames
                    .extend(derived.iter().map(|prefix| (format!("{prefix}{old}"), format!("{prefix}{new}"))));
            }
        }
    }
    renames.extend(virtual_renames);
    renames.sort_unstable();
    renames.dedup();
    policies::sync_targets(db, &targets, &renames)
}

fn faculty_key(key: &[u8]) -> Result<Option<&str>, CommitError> {
    key.strip_prefix(b"faculty/")
        .map(|name| std::str::from_utf8(name).map_err(|_| invalid("invalid faculty key")))
        .transpose()
}

fn save_audit(directory: &FilePath, published: &Published, rebuilt: &Published) -> Result<(), CommitError> {
    use crate::sync::wire::SnapshotAudit;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    let artifact = SnapshotAudit {
        format_version: 1,
        published: Some(published.snapshot().clone()),
        rebuilt: Some(rebuilt.snapshot().clone()),
    };
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let path = directory.join(format!("snapshot-audit-{}-{timestamp}.pb", std::process::id()));
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(directory)?;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        file.write_all(&artifact.encode_to_vec())?;
        file.sync_all()
    };
    write().map_err(|error| invalid(format!("could not capture {}: {error}", path.display())))?;
    eprintln!("snapshot audit mismatch captured at {}", path.display());
    Ok(())
}

fn status(error: CommitError) -> Status {
    match error {
        CommitError::Unauthenticated => Status::unauthenticated("invalid or expired credentials"),
        CommitError::Forbidden => Status::permission_denied("operation is outside the acting authority"),
        CommitError::ActionDenied { action, resource } => {
            Status::permission_denied(format!("{} on {resource:?} is outside the acting authority", action.name()))
        }
        CommitError::ProtectedScore { priority, before, after } => Status::permission_denied(format!(
            "protected score at priority {priority} would worsen from {before} to {after}"
        )),
        CommitError::PersonalScore(message) => Status::permission_denied(message),
        CommitError::CredentialFailure => Status::internal("credential operation failed"),
        CommitError::Conflict(keys) => Status::aborted(format!(
            "before-values differ for {}",
            keys.iter().map(|key| String::from_utf8_lossy(key)).collect::<Vec<_>>().join(", ")
        )),
        CommitError::ScoreReview(message) => Status::aborted(message),
        CommitError::Invalid(message) => Status::invalid_argument(message),
        CommitError::Storage(error) => {
            eprintln!("scheduling storage error: {error}");
            Status::internal("scheduling storage error")
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn obsolete_assignment_does_not_preserve_a_grant_for_a_recreated_activity() {
        use crate::authorization::{Action, Grant, GrantScope};
        use crate::wire::{Assignment, SectionMeeting};

        let store = Store::open(FilePath::new(":memory:")).unwrap();
        store
            .inspect(|db| {
                db.execute(
                    "INSERT INTO account(name) VALUES ('Admin'), ('Chair');
                INSERT INTO college_administrator VALUES ('Admin');",
                )?;
                let (section_key, section) = canonical(Record {
                    value: Some(Value::SectionMeeting(SectionMeeting {
                        code: "CS 1010-01.1".into(),
                        meeting: "CS 1010-01.1".into(),
                        ..Default::default()
                    })),
                })?;
                let (assignment_key, assignment) = canonical(Record {
                    value: Some(Value::Assignment(Assignment {
                        section: "CS 1010-01.1".into(),
                        slot: "M0900".into(),
                        room: None,
                    })),
                })?;
                let mut records = Records::from([(section_key.clone(), section.clone()), (assignment_key, assignment)]);
                sync_policy_targets(db, &records, Vec::new())?;
                policies::insert_grant(
                    db,
                    &Grant {
                        name: "placement".into(),
                        grantee: "Chair".into(),
                        issuer: "Admin".into(),
                        parent: None,
                        action: Action::Placement,
                        scope: GrantScope::Resource("assignment/CS 1010-01.1".into()),
                        delegable: false,
                    },
                )?;
                records.remove(&section_key);
                sync_policy_targets(db, &records, Vec::new())?;
                assert_eq!(policies::load(db, "Fall 2027")?.grants().count(), 0);
                records.insert(section_key, section);
                sync_policy_targets(db, &records, Vec::new())?;
                assert_eq!(policies::load(db, "Fall 2027")?.grants().count(), 0);
                Ok(())
            })
            .unwrap();
    }

    #[tokio::test]
    async fn bootstrap_and_password_rpcs_preserve_account_identity_on_rename() {
        use crate::sync::wire::{Change as WireChange, Department, Faculty};

        let (service, _) = SchedulingService::open(FilePath::new(":memory:")).unwrap();
        let term = Term {
            name: "Fall 2027".into(),
            start_date: "2027-08-23".into(),
            end_date: "2027-12-10".into(),
            holidays: Vec::new(),
        };
        service.bootstrap(term.clone(), "Admin", "initial admin").unwrap();
        assert!(service.bootstrap(term, "Other", "initial other").is_err());
        let login = |account: &str, password: &str| {
            Request::new(LoginRequest { account: account.into(), password: password.into() })
        };
        let admin = service.login(login("Admin", "initial admin")).await.unwrap().into_inner();
        service
            .commit_request(
                CommitRequest {
                    operation_id: b"create department".to_vec(),
                    term: "Fall 2027".into(),
                    changes: vec![WireChange {
                        before: None,
                        after: Some(Record { value: Some(Value::Department(Department { name: "Computing".into() })) }),
                        rename: false,
                    }],
                    ..Default::default()
                },
                &admin.token,
                true,
            )
            .unwrap();
        let faculty = |name: &str| Record {
            value: Some(Value::Faculty(Faculty {
                name: name.into(),
                department: "Computing".into(),
                ..Default::default()
            })),
        };
        service
            .commit_request(
                CommitRequest {
                    operation_id: b"create faculty".to_vec(),
                    term: "Fall 2027".into(),
                    changes: vec![WireChange { before: None, after: Some(faculty("Ada")), rename: false }],
                    ..Default::default()
                },
                &admin.token,
                true,
            )
            .unwrap();
        assert_eq!(
            service.login(login("Ada", "initial faculty")).await.unwrap_err().code(),
            tonic::Code::Unauthenticated
        );
        let snapshot = service.publisher.borrow().root();
        service
            .set_password(Request::new(SetPasswordRequest {
                token: admin.token.clone(),
                acting_as_college_admin: true,
                account: "Ada".into(),
                password: Some("initial faculty".into()),
            }))
            .await
            .unwrap();
        assert_eq!(service.publisher.borrow().root(), snapshot);
        let ada = service.login(login("Ada", "initial faculty")).await.unwrap().into_inner();
        let attempted_retry = CommitRequest {
            operation_id: b"create faculty".to_vec(),
            term: "Fall 2027".into(),
            changes: vec![WireChange { before: None, after: Some(faculty("Ada")), rename: false }],
            ..Default::default()
        };
        assert_eq!(
            service.commit_request(attempted_retry.clone(), &ada.token, true).unwrap_err().code(),
            tonic::Code::PermissionDenied
        );
        assert_eq!(
            service.commit_request(attempted_retry, &admin.token, false).unwrap_err().code(),
            tonic::Code::InvalidArgument
        );
        service
            .commit_request(
                CommitRequest {
                    operation_id: b"rename faculty".to_vec(),
                    term: "Fall 2027".into(),
                    changes: vec![WireChange {
                        before: Some(faculty("Ada")),
                        after: Some(faculty("Ada Lovelace")),
                        rename: true,
                    }],
                    ..Default::default()
                },
                &admin.token,
                true,
            )
            .unwrap();
        service
            .set_password(Request::new(SetPasswordRequest {
                token: ada.token,
                acting_as_college_admin: false,
                account: "Ada Lovelace".into(),
                password: Some("updated faculty".into()),
            }))
            .await
            .unwrap();
        assert_eq!(
            service.login(login("Ada", "updated faculty")).await.unwrap_err().code(),
            tonic::Code::Unauthenticated
        );
        assert!(service.login(login("Ada Lovelace", "updated faculty")).await.is_ok());
    }

    use super::*;
    use crate::sync::wire::{Meeting, Section, SectionMeeting};

    fn membership(code: &str) -> Value {
        Value::SectionMeeting(SectionMeeting {
            code: format!("{code}.1"),
            meeting: format!("{code}.1"),
            ..Default::default()
        })
    }

    #[test]
    fn course_and_slot_renames_move_composite_and_explicit_tag_keys() {
        use crate::sync::wire::{Assignment, SlotTag};
        let values = [
            Value::Section(Section { code: "CS 1010-01".into(), course: "CS 1010".into(), ..Default::default() }),
            membership("CS 1010-01"),
            Value::Meeting(Meeting {
                code: "CS 1010-01.1".into(),
                slot_tags: vec!["M0900".into()],
                ..Default::default()
            }),
            Value::Assignment(Assignment { section: "CS 1010-01.1".into(), slot: "M0900".into(), room: None }),
            Value::SlotTag(SlotTag { name: "M0900".into(), slots: vec!["M0900".into()] }),
        ];
        let mut records = values.into_iter().map(|value| canonical(Record { value: Some(value) }).unwrap()).collect();
        cascade(
            &mut records,
            &[Rename::Course("CS 1010".into(), "CS 1020".into()), Rename::Slot("M0900".into(), "M1000".into())],
        )
        .unwrap();
        assert!(!records.contains_key(b"assignment/CS 1010-01.1".as_slice()));
        assert!(!records.contains_key(b"slot_tag/M0900".as_slice()));
        assert!(matches!(decode(&records[b"assignment/CS 1020-01.1".as_slice()]).unwrap(),
            Value::Assignment(assignment) if assignment.slot == "M1000"));
        assert!(matches!(decode(&records[b"section/CS 1020-01".as_slice()]).unwrap(),
            Value::Section(section) if section.course == "CS 1020" ));
        assert!(matches!(decode(&records[b"meeting/CS 1020-01.1".as_slice()]).unwrap(),
            Value::Meeting(meeting) if meeting.slot_tags==["M1000"]));

        let (key, value) = canonical(Record {
            value: Some(Value::Section(Section {
                code: "CS 1030-01".into(),
                course: "CS 1030".into(),
                ..Default::default()
            })),
        })
        .unwrap();
        records.insert(key, value);
        let before = records.clone();
        assert!(matches!(
            cascade(&mut records, &[Rename::Course("CS 1020".into(), "CS 1030".into())]),
            Err(CommitError::Conflict(_))
        ));
        assert_eq!(before, records);
    }

    #[test]
    fn blocked_slot_overrides_explicit_time_without_removing_overlapping_options() {
        use crate::sync::wire::{Department, Faculty, FacultyAvailability, Slot};
        let values = [
            Value::Department(Department { name: "Computing".into() }),
            Value::Course(crate::wire::Course {
                code: "CS 1010".into(),
                department: "Computing".into(),
                ..Default::default()
            }),
            Value::Faculty(Faculty { name: "Ada".into(), department: "Computing".into(), ..Default::default() }),
            Value::Availability(FacultyAvailability {
                faculty: "Ada".into(),
                blocked_slots: vec!["M0900".into()],
                ..Default::default()
            }),
            Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
            Value::Slot(Slot { name: "M0930".into(), days: 1, start: 570, duration: 50 }),
            Value::Section(Section {
                code: "CS 1010-01".into(),
                course: "CS 1010".into(),
                faculty: vec!["Ada".into()],
                ..Default::default()
            }),
            membership("CS 1010-01"),
            Value::Meeting(Meeting {
                code: "CS 1010-01.1".into(),
                slots: vec!["M0900".into(), "M0930".into()],
                ..Default::default()
            }),
        ];
        let records = values.into_iter().map(|value| canonical(Record { value: Some(value) }).unwrap()).collect();
        let published = prepare(&records, &BTreeSet::new()).unwrap();
        let prepared = published
            .snapshot()
            .leaves
            .iter()
            .find_map(|leaf| {
                if !leaf.path.as_ref()?.keys.first().is_some_and(|key| key == b"prepared_meeting") {
                    return None;
                }
                match decode(&leaf.value).unwrap() {
                    Value::PreparedMeeting(section) => Some(section),
                    _ => None,
                }
            })
            .unwrap();
        assert_eq!(prepared.slots, ["M0930"]);
    }

    #[test]
    fn block_assignments_share_room_and_faculty_only_in_opposite_halves() {
        use crate::wire::{Assignment, Department, Faculty, Placement, Room, Slot, Term};
        let mut values = vec![
            Value::Term(Term { name: "Fall 2027".into(), ..Default::default() }),
            Value::Department(Department { name: "Computing".into() }),
            Value::Course(crate::wire::Course {
                code: "CS 1010".into(),
                department: "Computing".into(),
                ..Default::default()
            }),
            Value::Faculty(Faculty { name: "Ada".into(), department: "Computing".into(), ..Default::default() }),
            Value::Room(Room { name: "Lab".into(), building: String::new(), capacity: 20, departments: vec![] }),
            Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
            Value::Placement(Placement {}),
        ];
        for code in ["CS 1010-01A", "CS 1010-01B", "CS 1010-01"] {
            values.push(Value::Section(Section {
                code: code.into(),
                course: "CS 1010".into(),
                faculty: vec!["Ada".into()],
                ..Default::default()
            }));
            values.push(membership(code));
            values.push(Value::Meeting(Meeting {
                code: format!("{code}.1"),
                slots: vec!["M0900".into()],
                requires_room: true,
                rooms: vec!["Lab".into()],
                ..Default::default()
            }));
        }
        let assignment = |code: &str| {
            canonical(Record {
                value: Some(Value::Assignment(Assignment {
                    section: code.into(),
                    slot: "M0900".into(),
                    room: Some("Lab".into()),
                })),
            })
            .unwrap()
        };
        let mut records: Records =
            values.into_iter().map(|value| canonical(Record { value: Some(value) }).unwrap()).collect();
        records.extend(["CS 1010-01A.1", "CS 1010-01B.1"].map(assignment));
        assert!(prepare(&records, &BTreeSet::from(["CS 1010-01A.1", "CS 1010-01B.1"])).is_ok());
        records.extend([assignment("CS 1010-01.1")]);
        assert!(matches!(prepare(&records, &BTreeSet::from(["CS 1010-01.1"])), Err(CommitError::Invalid(_))));
    }

    #[test]
    fn infeasible_local_timetable_defers_preferences_and_preserves_inputs() {
        use crate::sync::wire::{
            Department, Faculty, FacultyPreference, FacultyPreferenceList, PreferenceKind, Slot, Term,
        };
        let mut values = vec![
            Value::Term(Term { name: "Fall 2027".into(), ..Default::default() }),
            Value::Department(Department { name: "Computing".into() }),
            Value::Course(crate::wire::Course {
                code: "CS 1010".into(),
                department: "Computing".into(),
                ..Default::default()
            }),
            Value::Faculty(Faculty { name: "Ada".into(), department: "Computing".into(), ..Default::default() }),
            Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
            Value::Preferences(FacultyPreferenceList {
                faculty: "Ada".into(),
                days: 3,
                requests: vec![FacultyPreference { kind: PreferenceKind::WantADayOff as i32, ..Default::default() }],
            }),
        ];
        for code in ["CS 1010-01", "CS 1010-02"] {
            values.push(Value::Section(Section {
                code: code.into(),
                course: "CS 1010".into(),
                faculty: vec!["Ada".into()],
                ..Default::default()
            }));
            values.push(membership(code));
            values.push(Value::Meeting(Meeting {
                code: format!("{code}.1"),
                slots: vec!["M0900".into()],
                ..Default::default()
            }));
        }
        let records = values.into_iter().map(|value| canonical(Record { value: Some(value) }).unwrap()).collect();
        let snapshot = prepare(&records, &BTreeSet::new()).unwrap();
        assert!(snapshot.snapshot().leaves.iter().any(|leaf| matches!(
            decode(&leaf.value).unwrap(),
            Value::Diagnostic(issue) if issue.code == "preference_balancing_deferred" && issue.faculty.as_deref() == Some("Ada")
        )));
        assert!(records.contains_key(b"preferences/Ada".as_slice()));
    }

    #[test]
    fn restart_rebuilds_absent_and_partial_placements_and_retains_receipts() {
        use crate::sync::wire::{Assignment, Change, Placement, Section, Slot, Term};

        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("term.db");
        let (service, _) = SchedulingService::open(&database).unwrap();
        let submit = |operation: &[u8], values: Vec<Value>| CommitRequest {
            solve_metadata: None,
            score_review: None,
            term: "Fall 2027".into(),
            operation_id: operation.to_vec(),
            changes: values
                .into_iter()
                .map(|value| Change { before: None, after: Some(Record { value: Some(value) }), rename: false })
                .collect(),
        };
        service.bootstrap(Term { name: "Fall 2027".into(), ..Term::default() }, "Admin", "initial").unwrap();
        let token = service.store.login("Admin", "initial").unwrap();
        let mut seed = vec![Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 })];
        seed.extend([
            Value::Department(crate::wire::Department { name: "Computing".into() }),
            Value::Course(crate::wire::Course {
                code: "CS 1010".into(),
                department: "Computing".into(),
                ..Default::default()
            }),
        ]);
        for code in ["CS 1010-01", "CS 1010-02"] {
            seed.push(Value::Section(Section { code: code.into(), course: "CS 1010".into(), ..Section::default() }));
            seed.push(membership(code));
            seed.push(Value::Meeting(Meeting {
                code: format!("{code}.1"),
                slots: vec!["M0900".into()],
                ..Default::default()
            }));
        }
        let seed_root = service.commit_request(submit(b"seed", seed), &token, true).unwrap();
        drop(service);
        let (service, _) = SchedulingService::open(&database).unwrap();
        assert_eq!(service.publisher.borrow().root(), seed_root);
        assert!(
            !service
                .publisher
                .borrow()
                .snapshot()
                .leaves
                .iter()
                .any(|leaf| { matches!(decode(&leaf.value).unwrap(), Value::Placement(_) | Value::PlacementScore(_)) })
        );
        let first = submit(
            b"solve",
            vec![
                Value::Placement(Placement {}),
                Value::Assignment(Assignment { section: "CS 1010-01.1".into(), slot: "M0900".into(), room: None }),
            ],
        );
        let root = service.commit_request(first.clone(), &token, true).unwrap();
        service
            .store
            .inspect(|db| {
                let mut rows = db.prepare(
                    "SELECT a.meeting_id=m.meeting_id,a.join_id IS NULL
                FROM assignment a JOIN section_meeting m ON m.code=a.section",
                )?;
                assert_eq!(rows.next()?, sqlite::State::Row);
                assert_eq!((rows.read::<i64, _>(0)?, rows.read::<i64, _>(1)?), (1, 1));
                Ok(())
            })
            .unwrap();
        drop(service);
        let (service, _) = SchedulingService::open(&database).unwrap();
        assert_eq!(service.publisher.borrow().root(), root);
        assert_eq!(service.commit_request(first, &token, true).unwrap(), root);
        let published = service.publisher.borrow();
        let score = published
            .snapshot()
            .leaves
            .iter()
            .find_map(|leaf| match decode(&leaf.value).unwrap() {
                Value::PlacementScore(score) => Some(score),
                _ => None,
            })
            .unwrap();
        assert_eq!(score.levels[0], 1);
        assert_eq!(score.unplaced, ["CS 1010-02.1"]);
    }

    #[test]
    fn audit_captures_both_snapshots_before_repairing_publication() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("term.db");
        let (service, _) = SchedulingService::open(&path).unwrap();
        service.bootstrap(Term { name: "Fall 2027".into(), ..Default::default() }, "Admin", "initial").unwrap();
        let root = service.publisher.borrow().root();
        let audit_directory = directory.path().join("audit");
        assert!(!service.audit(&audit_directory).unwrap());
        assert!(!audit_directory.exists());
        let stale = Published::new(vec![]).unwrap();
        let stale_root = stale.root();
        service.publisher.send_replace(Arc::new(stale));
        assert!(service.audit(&audit_directory).unwrap());
        assert_eq!(service.publisher.borrow().root(), root);
        let entry = std::fs::read_dir(audit_directory).unwrap().next().unwrap().unwrap();
        let data = std::fs::read(entry.path()).unwrap();
        let artifact = crate::sync::wire::SnapshotAudit::decode(data.as_slice()).unwrap();
        assert_eq!(artifact.format_version, 1);
        assert_eq!(artifact.published.unwrap().root, Some(stale_root));
        assert_eq!(artifact.rebuilt.unwrap().root, Some(root));
    }
}
