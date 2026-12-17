//! Atomic policy administration and publication of validated Cedar inputs.
use super::logging::{Effects, TransactionLog};
use super::{SchedulingService, decode, invalid, prepare, status};
use crate::authorization::{Action, Grant, GrantBook, GrantScope, Restriction, scope_resource};
use crate::store::{CommitError, ReceiptContext, Records, accounts, policies};
use crate::sync::Published;
use crate::transactions::leaf;
use crate::wire::policy_administration_server::PolicyAdministration;
use crate::wire::policy_change::Change;
use crate::wire::record::Value;
use crate::wire::{AuthorizationState, DepartmentAccess, PolicyChangeRequest, Record, Root, department_access};
use prost::Message;
use sha2::{Digest, Sha256};
use sqlite::Connection;
use std::collections::BTreeSet;
use tonic::{Request, Response, Status};

pub(super) fn credentials<T>(request: &Request<T>) -> Result<(tonic::codegen::Bytes, bool), CommitError> {
    let token = request
        .metadata()
        .get_bin("marmot-session-bin")
        .ok_or(CommitError::Unauthenticated)?
        .to_bytes()
        .map_err(|_| CommitError::Unauthenticated)?;
    let college_admin = request.metadata().get("marmot-acting-role").is_some_and(|role| role == "college-admin");
    Ok((token, college_admin))
}

pub(super) fn receipt_context(account: String, college_admin: bool, operation: &[u8], body: &[u8]) -> ReceiptContext {
    let mut identity = operation.to_vec();
    identity.push(u8::from(college_admin));
    identity.extend_from_slice(body);
    ReceiptContext { account: Some(account), identity }
}

pub(super) fn published(db: &Connection, records: &Records, scheduling: Published) -> Result<Published, CommitError> {
    let Some(bytes) = records.get(b"term".as_slice()) else { return Ok(scheduling) };
    let Value::Term(term) = decode(bytes)? else { return Err(invalid("missing term")) };
    let state = policies::load(db, &term.name)?.to_wire();
    let mut leaves = scheduling.snapshot().leaves.clone();
    leaves.push(leaf(["authorization"], Record { value: Some(Value::Authorization(state)) }.encode_to_vec()));
    let history = policies::submission_history(db)?;
    if !history.events.is_empty() {
        leaves.push(leaf(
            ["submission_history"],
            Record { value: Some(Value::SubmissionHistory(history)) }.encode_to_vec(),
        ));
    }
    Published::new(leaves).map_err(invalid)
}

#[tonic::async_trait]
impl PolicyAdministration for SchedulingService {
    async fn preview(&self, request: Request<PolicyChangeRequest>) -> Result<Response<AuthorizationState>, Status> {
        let (token, college_admin) = credentials(&request).map_err(status)?;
        let request = request.into_inner();
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.store.preview(|db, records| evaluate(db, records, &request, &token, college_admin, None))
        })
        .await
        .map_err(|_| Status::internal("policy worker failed"))?
        .map(Response::new)
        .map_err(status)
    }

    async fn apply(&self, request: Request<PolicyChangeRequest>) -> Result<Response<Root>, Status> {
        let credentials = credentials(&request);
        let request = request.into_inner();
        let (token, college_admin) = match credentials {
            Ok(credentials) => credentials,
            Err(error) => {
                let result = Err(status(error));
                TransactionLog::new("policy", &request.operation_id, &request.term, false).finish(&result);
                return result.map(Response::new);
            }
        };
        let service = self.clone();
        tokio::task::spawn_blocking(move || service.apply_policy(request, &token, college_admin))
            .await
            .map_err(|_| Status::internal("policy worker failed"))?
            .map(Response::new)
    }
}

impl SchedulingService {
    pub(super) fn apply_policy(
        &self,
        request: PolicyChangeRequest,
        token: &[u8],
        college_admin: bool,
    ) -> Result<Root, Status> {
        let mut log = TransactionLog::new("policy", &request.operation_id, &request.term, college_admin);
        log.requested.insert("authorization".to_owned());
        let body = request.encode_to_vec();
        let result = log.scope(|| {
            self.store
                .commit(
                    &request.operation_id,
                    &[],
                    |db| {
                        let account = accounts::authenticate(db, token)?;
                        if account.dependent.as_ref().is_some_and(|d| d.restricted) {
                            return Err(CommitError::Forbidden);
                        }
                        log.actor.replace(Some(account.name.clone()));
                        Ok(receipt_context(account.name, college_admin, b"policy", &body))
                    },
                    |db, base, records| {
                        evaluate(db, base, &request, token, college_admin, Some(&log))?;
                        let next = published(db, records, prepare(records, &BTreeSet::new())?)?;
                        log.effects.replace(Effects::collect(base, records, &self.publisher.borrow(), &next, &[]));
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

fn evaluate(
    db: &Connection,
    base: &Records,
    request: &PolicyChangeRequest,
    token: &[u8],
    college_admin: bool,
    log: Option<&TransactionLog>,
) -> Result<AuthorizationState, CommitError> {
    let account = accounts::authenticate(db, token)?;
    if account.dependent.as_ref().is_some_and(|d| d.restricted) {
        return Err(CommitError::Forbidden);
    }
    if college_admin && !account.college_administrator {
        return Err(CommitError::Forbidden);
    }
    if !matches!(base.get(b"term".as_slice()).map(|bytes| decode(bytes)).transpose()?,
    Some(Value::Term(term)) if term.name == request.term)
    {
        return Err(invalid("term does not match the database"));
    }
    let book = policies::load(db, &request.term)?.with_records(base)?;
    if Sha256::digest(book.to_wire().encode_to_vec()).as_slice() != request.expected_policy_hash {
        return Err(CommitError::Conflict(vec![b"authorization".to_vec()]));
    }
    if let Some(log) = log {
        log.preconditions.set(true);
    }
    if request.changes.is_empty() {
        return Err(invalid("policy transaction must contain a change"));
    }
    for (index, edit) in request.changes.iter().enumerate() {
        apply_edit(
            &book,
            base,
            db,
            &account.name,
            college_admin,
            &request.term,
            edit.change.clone().ok_or_else(|| invalid("missing policy operation"))?,
        )
        .map_err(|error| match error {
            CommitError::Storage(ref sqlite) if sqlite.code.is_some_and(|code| code & 0xff == 19) => {
                invalid(format!("policy operation {} conflicts with an existing name or references an unavailable account, grant, or resource", index + 1))
            }
            error => error,
        })?;
    }
    if let Some(log) = log {
        log.authorized.set(true);
    }
    let result = policies::load(db, &request.term)?.to_wire();
    if let Some(expected) = &request.expected_result_hash
        && Sha256::digest(result.encode_to_vec()).as_slice() != expected
    {
        return Err(CommitError::Conflict(vec![b"authorization result".to_vec()]));
    }
    Ok(result)
}

fn apply_edit(
    book: &GrantBook,
    records: &Records,
    db: &Connection,
    actor: &str,
    college_admin: bool,
    term: &str,
    edit: Change,
) -> Result<(), CommitError> {
    let can = |action, scope: &GrantScope| {
        let resource = scope_resource(scope, |key| records.get(key.as_bytes()).and_then(|bytes| decode(bytes).ok()))
            .map_err(invalid)?;
        book.allows(actor, college_admin, action, resource.in_term(term))
            .map_err(invalid)?
            .then_some(resource)
            .ok_or(CommitError::Forbidden)
    };
    match edit {
        Change::IssueGrant(wire) => {
            let mut grant = Grant::try_from(wire).map_err(invalid)?;
            validate_policy_name(&grant.name)?;
            grant.issuer = actor.to_owned();
            if grant.name.starts_with("department-access/") {
                return Err(invalid("reserved department access grant name"));
            }
            let resource = can(Action::Grant, &grant.scope)?;
            issue_grant(book, db, college_admin, grant, &resource, term, false)
        }
        Change::RevokeGrant(name) => {
            let grant = book.grants().find(|grant| grant.name == name).ok_or_else(|| invalid("unknown grant"))?;
            can(Action::Grant, &grant.scope)?;
            if !college_admin && grant.issuer != actor {
                return Err(CommitError::Forbidden);
            }
            policies::revoke_grant(db, &name)
        }
        Change::ImposeRestriction(wire) if college_admin => {
            let restriction = Restriction::try_from(wire).map_err(invalid)?;
            validate_policy_name(&restriction.name)?;
            let resource = can(Action::Grant, &restriction.scope)?;
            if matches!(&restriction.scope, GrantScope::DepartmentResource { department, .. }
                if resource.department.as_deref() != Some(department))
            {
                return Err(invalid("restriction target is outside its declared department"));
            }
            policies::insert_restriction(db, &restriction)
        }
        Change::RemoveRestriction(name) if college_admin => {
            can(Action::Grant, &GrantScope::Term)?;
            policies::remove_restriction(db, &name)
        }
        Change::SetClosure(closure) => {
            let scope = closure.department.clone().map_or(GrantScope::Term, GrantScope::Department);
            if !college_admin && (!closure.closed || closure.department.is_none()) {
                return Err(CommitError::Forbidden);
            }
            let action = if closure.closed { Action::SubmitDepartment } else { Action::ReopenDepartment };
            can(action, &scope)?;
            policies::set_closure(db, closure.department.as_deref(), closure.closed, actor, closure.note.as_deref())
        }
        Change::SetCollegeRole(role) if college_admin => {
            can(Action::Grant, &GrantScope::Term)?;
            if role.create_account {
                if !role.granted {
                    return Err(invalid("account creation requires granting the college role"));
                }
                accounts::create_account(db, &role.account, None)?;
            }
            policies::set_administrator(db, &role.account, role.granted)
        }
        Change::SetDepartmentAccess(access) => {
            let scope = GrantScope::Department(access.department.clone());
            let department = can(Action::ManageFacultyEditing, &scope)?;
            DepartmentAccessContext { book, records, db, actor, college_admin, term }.apply(access, &department)
        }
        Change::SetProtectedScorePrefix(prefix) if college_admin => {
            can(Action::Grant, &GrantScope::Term)?;
            policies::set_score_protection(db, prefix, false)
        }
        Change::SetScoreProtection(protection) if college_admin => {
            can(Action::Grant, &GrantScope::Term)?;
            policies::set_score_protection(db, protection.prefix, protection.placement_only)
        }
        _ => Err(CommitError::Forbidden),
    }
}

fn validate_policy_name(name: &str) -> Result<(), CommitError> {
    if name.trim().is_empty() || name.contains('\0') {
        return Err(invalid("a policy name must be nonempty and contain no NUL characters"));
    }
    Ok(())
}

fn issue_grant(
    book: &GrantBook,
    db: &Connection,
    college_admin: bool,
    grant: Grant,
    resource: &crate::authorization::RecordResource,
    term: &str,
    requires_membership: bool,
) -> Result<(), CommitError> {
    if matches!(&grant.scope, GrantScope::DepartmentResource { department, .. }
        if resource.department.as_deref() != Some(department.as_str()))
    {
        return Err(CommitError::Forbidden);
    }
    match &grant.parent {
        Some(name) => {
            let parent = book.grants().find(|grant| &grant.name == name).ok_or(CommitError::Forbidden)?;
            let mut target = resource.in_term(term);
            if let GrantScope::Program { name, subject, .. } = &grant.scope {
                target.programs = std::slice::from_ref(name);
                target.subject = subject.as_deref();
            }
            if parent.grantee != grant.issuer
                || !parent.delegable
                || !parent.action.covers(grant.action)
                || !parent.scope.contains(&grant.scope)
                || !book.chain_action(&parent.name, target, grant.action).map_err(invalid)?
            {
                return Err(CommitError::Forbidden);
            }
        }
        None if college_admin => {}
        None => return Err(CommitError::Forbidden),
    }
    policies::insert_grant(db, &grant)?;
    if requires_membership {
        policies::require_membership(db, &grant.name)?;
    }
    Ok(())
}

const INPUT_ACTIONS: &[Action] = &[
    Action::CourseCatalog,
    Action::CourseOwnership,
    Action::CourseOfferingPlan,
    Action::CurriculumRule,
    Action::ProgramProfile,
    Action::FacultyProfile,
    Action::FacultyIdentity,
    Action::FacultyAffiliation,
    Action::FacultyWorkload,
    Action::FacultyAvailability,
    Action::FacultyHardExclusions,
    Action::FacultyPreferences,
    Action::SectionRegistration,
    Action::SectionDelivery,
    Action::SectionRoster,
    Action::SectionRoomOptions,
    Action::SectionTimeOptions,
    Action::SectionListings,
];

struct DepartmentAccessContext<'a> {
    book: &'a GrantBook,
    records: &'a Records,
    db: &'a Connection,
    actor: &'a str,
    college_admin: bool,
    term: &'a str,
}

impl DepartmentAccessContext<'_> {
    fn apply(
        &self,
        access: DepartmentAccess,
        department: &crate::authorization::RecordResource,
    ) -> Result<(), CommitError> {
        use department_access::Kind;

        let kind = Kind::try_from(access.kind).map_err(|_| invalid("unknown department access kind"))?;
        if kind == Kind::Unspecified || access.name.trim().is_empty() || access.name.contains(['/', '\0']) {
            return Err(invalid("invalid department access name or kind"));
        }
        if kind == Kind::Chair && !self.college_admin {
            return Err(CommitError::Forbidden);
        }
        let lookup = |key: &str| self.records.get(key.as_bytes()).and_then(|bytes| decode(bytes).ok());
        let prefix = format!("department-access/{}/", access.name);
        let matching = self.book.grants().filter(|grant| grant.name.starts_with(&prefix));
        if !access.enabled {
            for grant in matching {
                let same_department = match &grant.scope {
                    GrantScope::Department(scope) | GrantScope::DepartmentResource { department: scope, .. } => {
                        scope == &access.department
                    }
                    _ => false,
                };
                if !same_department
                    || grant.grantee != access.account
                    || (!self.college_admin && grant.issuer != self.actor)
                {
                    return Err(CommitError::Forbidden);
                }
                policies::revoke_grant(self.db, &grant.name)?;
            }
            return Ok(());
        }
        if matching.count() != 0 {
            return Err(invalid("department access name is already in use"));
        }
        if kind != Kind::Chair
            && !matches!(lookup(&format!("faculty/{}", access.account)),
                Some(Value::Faculty(faculty)) if faculty.department == access.department)
        {
            return Err(invalid("faculty access requires membership in the managed department"));
        }
        let mut actions = INPUT_ACTIONS.to_vec();
        let (scope, resource) = match kind {
            Kind::Chair => {
                actions.extend([Action::Grant, Action::ManageFacultyEditing, Action::SubmitDepartment]);
                (GrantScope::Department(access.department.clone()), department.clone())
            }
            Kind::FacultyPeerEdits => (GrantScope::Department(access.department.clone()), department.clone()),
            Kind::FacultyOwnPreferences => {
                actions = vec![Action::FacultyPreferences];
                let scope = GrantScope::DepartmentResource {
                    department: access.department.clone(),
                    resource: format!("preferences/{}", access.account),
                };
                let resource = scope_resource(&scope, lookup).map_err(invalid)?;
                (scope, resource)
            }
            Kind::Unspecified => unreachable!("validated department access kind"),
        };
        for action in actions {
            let mut parent = None;
            if !self.college_admin {
                for candidate in self.book.grants().filter(|grant| {
                    grant.grantee == self.actor
                        && grant.delegable
                        && grant.action == action
                        && grant.scope.contains(&scope)
                }) {
                    if self.book.valid_chain(&candidate.name, resource.in_term(self.term)).map_err(invalid)? {
                        parent = Some(candidate.name.clone());
                        break;
                    }
                }
                if parent.is_none() {
                    return Err(CommitError::Forbidden);
                }
            }
            let grant = Grant {
                name: format!("{prefix}{}", action.name()),
                grantee: access.account.clone(),
                issuer: self.actor.to_owned(),
                parent,
                action,
                scope: scope.clone(),
                delegable: kind == Kind::Chair && INPUT_ACTIONS.contains(&action),
            };
            issue_grant(self.book, self.db, self.college_admin, grant, &resource, self.term, kind != Kind::Chair)?;
        }
        Ok(())
    }
}
