//! Atomic policy administration and publication of validated Cedar inputs.
use super::logging::{Effects, TransactionLog};
use super::{SchedulingService, decode, invalid, prepare, status};
use crate::authorization::{
    Action, Grant, GrantBook, GrantScope, INPUT_ACTIONS, RecordResource, Restriction, scope_resource,
};
use crate::store::{CommitError, ReceiptContext, Records, accounts, policies};
use crate::sync::Published;
use crate::transactions::leaf;
use crate::wire::policy_administration_server::PolicyAdministration;
use crate::wire::policy_change::Change;
use crate::wire::record::Value;
use crate::wire::{
    AuthorizationState, DepartmentAccess, PolicyChangeRequest, Record, RoleConfiguration, Root, department_access::Kind,
};
use prost::Message;
use sha2::{Digest, Sha256};
use sqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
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
    let book = policies::load(db, &term.name)?;
    let state = book.to_wire();
    let authority = book.prepare_records(records)?;
    let mut leaves = scheduling.snapshot().leaves.clone();
    leaves.push(leaf(["authorization"], Record { value: Some(Value::Authorization(state)) }.encode_to_vec()));
    let history = policies::submission_history(db)?;
    if !history.events.is_empty() {
        leaves.push(leaf(
            ["submission_history"],
            Record { value: Some(Value::SubmissionHistory(history)) }.encode_to_vec(),
        ));
    }
    let mut published = Published::new(leaves).map_err(invalid)?;
    published.authority = Some(Arc::new(authority));
    Ok(published)
}

#[tonic::async_trait]
impl PolicyAdministration for SchedulingService {
    async fn preview(&self, request: Request<PolicyChangeRequest>) -> Result<Response<AuthorizationState>, Status> {
        let (token, college_admin) = credentials(&request).map_err(status)?;
        let request = request.into_inner();
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.store.preview(|db, records| {
                evaluate(db, records, &service.publisher.borrow(), &request, &token, college_admin, None)
            })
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
                        evaluate(db, base, &self.publisher.borrow(), &request, token, college_admin, Some(&log))?;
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
    published: &Published,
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
    let book = published.authority.as_deref().ok_or_else(|| invalid("missing published authority"))?;
    if Sha256::digest(book.to_wire().encode_to_vec()).as_slice() != request.expected_policy_hash {
        return Err(CommitError::Conflict(vec![b"authorization".to_vec()]));
    }
    if let Some(log) = log {
        log.preconditions.set(true);
    }
    if request.changes.is_empty() {
        return Err(invalid("policy transaction must contain a change"));
    }
    if log.is_some()
        && request.expected_result_hash.is_none()
        && request.changes.iter().any(|edit| {
            matches!(
                edit.change,
                Some(Change::InstallCustomPolicy(_) | Change::RemoveCustomPolicy(_) | Change::SetRoleConfiguration(_))
            )
        })
    {
        return Err(invalid("review policy configuration changes before committing"));
    }
    if request.changes.iter().filter(|edit| matches!(edit.change, Some(Change::SetRoleConfiguration(_)))).count() > 1 {
        return Err(invalid("include at most one complete role configuration per review"));
    }
    for (index, edit) in request.changes.iter().enumerate() {
        apply_edit(
            book,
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
    let result = policies::load(db, &request.term)?.prepare_records(base)?.to_wire();
    if log.is_some() && request.expected_result_hash.is_none() {
        let survivors: BTreeSet<_> = result.grants.iter().map(|grant| grant.name.as_str()).collect();
        if book.grants().any(|g| g.parent.as_ref().is_some_and(|source| !survivors.contains(source.as_str()))) {
            return Err(invalid("review dependent grant removals before applying this change"));
        }
    }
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
        Change::SetRoleConfiguration(config) if college_admin => {
            can(Action::Grant, &GrantScope::Term)?;
            apply_roles(book, records, db, actor, config)
        }
        Change::InstallCustomPolicy(mut policy) if college_admin => {
            can(Action::Grant, &GrantScope::Term)?;
            validate_policy_name(&policy.name)?;
            policy.author = actor.to_owned();
            policies::install_custom_policy(db, &policy)
        }
        Change::RemoveCustomPolicy(name) if college_admin => {
            can(Action::Grant, &GrantScope::Term)?;
            policies::remove_custom_policy(db, &name)
        }
        Change::IssueGrant(wire) => {
            let mut grant = Grant::try_from(wire).map_err(invalid)?;
            validate_policy_name(&grant.name)?;
            grant.issuer = actor.to_owned();
            if grant.name.starts_with("department-access/")
                || grant.name.starts_with("custom/")
                || grant.name.starts_with("role/")
            {
                return Err(invalid("reserved department access grant name"));
            }
            if book.grants().any(|existing| existing.name == grant.name) {
                return Err(invalid("grant name was already in use at the start of this review"));
            }
            let resource = can(Action::Grant, &grant.scope)?;
            issue_grant(book, db, college_admin, grant, &resource, term)
        }
        Change::RevokeGrant(name) => {
            if name.starts_with("role/") {
                return Err(invalid("change the role configuration to revoke its grants"));
            }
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
            let action = match Kind::try_from(access.kind) {
                Ok(Kind::FacultyPeerEdits) => Action::AppointPeerEditor,
                Ok(Kind::FacultyOwnPreferences) => Action::AppointPreferenceEditor,
                _ => Action::ManageFacultyEditing,
            };
            let department = can(action, &scope)?;
            DepartmentAccessContext { book, db, actor, college_admin, term }.apply(access, &department)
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

fn apply_roles(
    book: &GrantBook,
    records: &Records,
    db: &Connection,
    actor: &str,
    mut config: RoleConfiguration,
) -> Result<(), CommitError> {
    let valid_key = |name: &str| -> Result<(), CommitError> {
        validate_policy_name(name)?;
        if name.contains('/') {
            return Err(invalid("role configuration names cannot contain a slash"));
        }
        Ok(())
    };
    let mut groups = BTreeMap::new();
    for group in &mut config.groups {
        valid_key(&group.name)?;
        group.accounts.sort();
        group.accounts.dedup();
        if groups.insert(group.name.as_str(), group.accounts.as_slice()).is_some() {
            return Err(invalid("duplicate policy group"));
        }
    }
    let mut roles = BTreeMap::new();
    for role in &mut config.roles {
        valid_key(&role.name)?;
        role.actions.sort();
        role.actions.dedup();
        if role.actions.is_empty() {
            return Err(invalid("role requires at least one action"));
        }
        let actions = role
            .actions
            .iter()
            .map(|name| {
                Action::from_name(name)
                    .filter(|action| !action.password() && *action != Action::ReopenDepartment)
                    .ok_or_else(|| invalid(format!("invalid scheduling role action {name}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if roles.insert(role.name.as_str(), actions).is_some() {
            return Err(invalid("duplicate role"));
        }
    }
    let original = policies::load_roles(db)?.unwrap_or_default();
    let mut names = BTreeSet::new();
    let mut grants = BTreeMap::new();
    for assignment in &mut config.assignments {
        valid_key(&assignment.name)?;
        if !names.insert(assignment.name.as_str()) {
            return Err(invalid("duplicate role assignment"));
        }
        let actions = roles.get(assignment.role.as_str()).ok_or_else(|| invalid("unknown role"))?;
        let accounts = match (&assignment.account, &assignment.group) {
            (Some(account), None) => std::slice::from_ref(account),
            (None, Some(group)) => {
                groups.get(group.as_str()).copied().ok_or_else(|| invalid("unknown policy group"))?
            }
            _ => return Err(invalid("role assignments require one account or group")),
        };
        let scope = GrantScope::from_wire(assignment.scope.clone()).map_err(invalid)?;
        let resource = scope_resource(&scope, |key| records.get(key.as_bytes()).and_then(|bytes| decode(bytes).ok()))
            .map_err(invalid)?;
        if matches!(&scope, GrantScope::DepartmentResource { department, .. } if resource.department.as_ref() != Some(department))
        {
            return Err(invalid("role target is outside its declared department"));
        }
        assignment.scope = Some(scope.to_wire());
        assignment.issuer = original
            .assignments
            .iter()
            .find(|old| {
                old.name == assignment.name
                    && old.account == assignment.account
                    && old.group == assignment.group
                    && old.role == assignment.role
                    && old.scope == assignment.scope
            })
            .map_or_else(|| actor.to_owned(), |old| old.issuer.clone());
        for account in accounts {
            for &action in actions {
                let name = format!("role/{}/{}/{}", assignment.name, action.name(), account);
                grants.insert(
                    name.clone(),
                    Grant {
                        name,
                        grantee: account.clone(),
                        issuer: assignment.issuer.clone(),
                        parent: None,
                        action,
                        scope: scope.clone(),
                        delegable: false,
                    },
                );
            }
        }
    }
    for previous in book.grants().filter(|grant| grant.name.starts_with("role/")) {
        if grants.get(&previous.name) == Some(previous) {
            grants.remove(&previous.name);
        } else {
            policies::revoke_grant(db, &previous.name)?;
        }
    }
    policies::save_roles(db, &config)?;
    for grant in grants.values() {
        policies::insert_grant(db, grant)?;
    }
    Ok(())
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
    resource: &RecordResource,
    term: &str,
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
                || !book.grant_allows(&parent.name, target, grant.action).map_err(invalid)?
            {
                return Err(CommitError::Forbidden);
            }
        }
        None if college_admin => {}
        None => return Err(CommitError::Forbidden),
    }
    policies::insert_grant(db, &grant)?;
    Ok(())
}

struct DepartmentAccessContext<'a> {
    book: &'a GrantBook,
    db: &'a Connection,
    actor: &'a str,
    college_admin: bool,
    term: &'a str,
}

impl DepartmentAccessContext<'_> {
    fn apply(&self, access: DepartmentAccess, department: &RecordResource) -> Result<(), CommitError> {
        let kind = Kind::try_from(access.kind).map_err(|_| invalid("unknown department access kind"))?;
        if kind == Kind::Unspecified || access.name.trim().is_empty() || access.name.contains(['/', '\0']) {
            return Err(invalid("invalid department access name or kind"));
        }
        if kind == Kind::Chair && !self.college_admin {
            return Err(CommitError::Forbidden);
        }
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
                let same_kind = match kind {
                    Kind::FacultyOwnPreferences => matches!(grant.scope, GrantScope::DepartmentResource { .. }),
                    Kind::FacultyPeerEdits => matches!(grant.scope, GrantScope::Department(_)) && !grant.delegable,
                    Kind::Chair => true,
                    Kind::Unspecified => false,
                };
                if !same_kind
                    || !same_department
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
        let mut target = department.in_term(self.term);
        if kind != Kind::Chair {
            target.appointment_recipient = Some(&access.account);
            let action = if kind == Kind::FacultyPeerEdits {
                Action::AppointPeerEditor
            } else {
                Action::AppointPreferenceEditor
            };
            if self.college_admin && !self.book.allows(self.actor, true, action, target).map_err(invalid)? {
                return Err(CommitError::Forbidden);
            }
        }
        let mut actions = INPUT_ACTIONS.to_vec();
        let scope = match kind {
            Kind::Chair => {
                actions.extend([
                    Action::EditAllocation,
                    Action::RemoveInstructor,
                    Action::Grant,
                    Action::ManageFacultyEditing,
                    Action::AppointPeerEditor,
                    Action::AppointPreferenceEditor,
                    Action::ManageMeetingJoin,
                    Action::HandoffMeeting,
                    Action::SubmitDepartment,
                ]);
                GrantScope::Department(access.department.clone())
            }
            Kind::FacultyPeerEdits => GrantScope::Department(access.department.clone()),
            Kind::FacultyOwnPreferences => {
                actions = vec![Action::FacultyPreferences];
                GrantScope::DepartmentResource {
                    department: access.department.clone(),
                    resource: format!("preferences/{}", access.account),
                }
            }
            Kind::Unspecified => unreachable!("validated department access kind"),
        };
        let parent = if self.college_admin {
            if access.source.is_some() {
                return Err(invalid("administrator appointments cannot specify a parent"));
            }
            None
        } else {
            let required = match kind {
                Kind::FacultyOwnPreferences => Action::AppointPreferenceEditor,
                Kind::FacultyPeerEdits => Action::AppointPeerEditor,
                _ => return Err(CommitError::Forbidden),
            };
            let sources = self
                .book
                .appointment_sources(
                    self.actor,
                    required,
                    target,
                    &GrantScope::Department(access.department.clone()),
                    access.source.as_deref(),
                )
                .map_err(invalid)?;
            match sources.as_slice() {
                [name] => Some((*name).to_owned()),
                [] => return Err(CommitError::Forbidden),
                _ => return Err(invalid("choose one appointment source")),
            }
        };
        for action in actions {
            let grant = Grant {
                name: format!("{prefix}{}", action.name()),
                grantee: access.account.clone(),
                issuer: self.actor.to_owned(),
                parent: parent.clone(),
                action,
                scope: scope.clone(),
                delegable: kind == Kind::Chair && INPUT_ACTIONS.contains(&action),
            };
            policies::insert_grant(self.db, &grant)?;
            if kind != Kind::Chair {
                policies::require_membership(self.db, &grant.name)?;
            }
        }
        Ok(())
    }
}
