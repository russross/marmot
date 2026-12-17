//! Delegation provenance and Cedar decisions for committed scheduling grants.
use super::{Action, Authorization, Binding, Effect, RecordResource, Resource, SCHEMA_VERSION, Scope};
use crate::relationships::Programs;
use crate::transactions::{CommitError, Records, decode};
use crate::wire::record::Value;
use crate::wire::{
    AuthorizationState, Empty, PolicyScope, ProgramScope, SchedulingGrant, SchedulingRestriction, policy_scope,
};

use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GrantScope {
    Program { name: String, department: Option<String>, subject: Option<String> },
    Term,
    Department(String),
    Resource(String),
    DepartmentResource { department: String, resource: String },
}

impl GrantScope {
    /// Check the shape of a child scope. Cedar checks current resource
    /// membership separately when the grant is issued and exercised.
    pub(crate) fn contains(&self, child: &Self) -> bool {
        if self == child {
            return true;
        }
        match (self, child) {
            (Self::Department(d), Self::Program { department: Some(other), .. }) => d == other,
            (Self::Program { name, department, subject }, Self::Program { name: n, department: d, subject: s }) => {
                name == n && (department.is_none() || department == d) && (subject.is_none() || subject == s)
            }
            (Self::Program { .. }, Self::Resource(_) | Self::DepartmentResource { .. }) => true,
            (Self::Term, _) | (Self::Department(_), Self::Resource(_)) => true,
            (Self::Department(parent), Self::DepartmentResource { department, .. }) => parent == department,
            (Self::Resource(parent), Self::DepartmentResource { resource, .. }) => parent == resource,
            _ => false,
        }
    }

    fn cedar<'a>(&'a self, term: &'a str) -> Scope<'a> {
        match self {
            Self::Program { name, department, subject } => {
                Scope::Program { name, department: department.as_deref(), subject: subject.as_deref(), term }
            }
            Self::Term => Scope::Term(term),
            Self::Department(department) => Scope::Department(department),
            Self::Resource(resource) => Scope::Resource(resource),
            Self::DepartmentResource { department, resource } => Scope::DepartmentResource { department, resource },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grant {
    pub name: String,
    pub grantee: String,
    pub issuer: String,
    pub parent: Option<String>,
    pub action: Action,
    pub scope: GrantScope,
    pub delegable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Restriction {
    pub name: String,
    pub actor: String,
    pub action: Action,
    pub scope: GrantScope,
}

pub struct GrantBook {
    selected: Option<BTreeSet<String>>,
    programs: Programs,
    term: String,
    administrators: BTreeSet<String>,
    password_self_service: BTreeSet<String>,
    grants: BTreeMap<String, Grant>,
    policies: BTreeMap<String, Authorization>,
    restrictions: Vec<Restriction>,
    closed_departments: BTreeSet<String>,
    term_closed: bool,
    protected_score_prefix: usize,
    pub(crate) protect_placement_only: bool,
    administrator_policy: Authorization,
}

impl GrantBook {
    pub fn with_values<'a>(mut self, values: impl Iterator<Item = &'a Value>) -> Self {
        self.programs = Programs::build(values);
        self
    }

    pub(crate) fn with_records(self, records: &Records) -> Result<Self, CommitError> {
        if !self
            .grants
            .values()
            .map(|g| &g.scope)
            .chain(self.restrictions.iter().map(|g| &g.scope))
            .any(|s| matches!(s, GrantScope::Program { .. }))
        {
            return Ok(self);
        }
        let values = records
            .iter()
            .filter(|(k, _)| {
                k.starts_with(b"section/") || k.starts_with(b"conflict_group/") || k.starts_with(b"student_group/")
            })
            .map(|(_, v)| decode(v))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self.with_values(values.iter()))
    }

    pub fn new(
        term: String,
        administrators: BTreeSet<String>,
        grants: Vec<Grant>,
        restrictions: Vec<Restriction>,
        closed_departments: BTreeSet<String>,
        term_closed: bool,
    ) -> Result<Self, String> {
        let mut by_name = BTreeMap::new();
        for grant in grants {
            if grant.name.is_empty() || grant.action.password() || grant.action == Action::ReopenDepartment {
                return Err("invalid scheduling grant".into());
            }
            if by_name.insert(grant.name.clone(), grant).is_some() {
                return Err("duplicate grant name".into());
            }
        }
        validate_provenance(&by_name, &administrators)?;
        let mut policies = BTreeMap::new();
        for grant in by_name.values() {
            let bindings = restrictions.iter().map(|restriction| Binding {
                id: &restriction.name,
                effect: Effect::Forbid,
                actor: &restriction.actor,
                action: restriction.action,
                scope: restriction.scope.cedar(&term),
            });
            let permit = Binding {
                id: "",
                effect: Effect::Permit,
                actor: &grant.grantee,
                action: grant.action,
                scope: grant.scope.cedar(&term),
            };
            policies.insert(grant.name.clone(), Authorization::new([], std::iter::once(permit).chain(bindings))?);
        }
        // Validate the restrictions even when there are no grants.
        let administrator_policy = Authorization::new(
            [],
            restrictions.iter().map(|restriction| Binding {
                id: &restriction.name,
                effect: Effect::Forbid,
                actor: &restriction.actor,
                action: restriction.action,
                scope: restriction.scope.cedar(&term),
            }),
        )?;
        Ok(Self {
            selected: None,
            programs: Programs::default(),
            term,
            administrators,
            password_self_service: BTreeSet::new(),
            grants: by_name,
            policies,
            restrictions,
            closed_departments,
            term_closed,
            protected_score_prefix: 0,
            protect_placement_only: false,
            administrator_policy,
        })
    }

    pub fn select_grants(mut self, names: Option<&[String]>) -> Self {
        self.selected = names.map(|ns| ns.iter().cloned().collect());
        self
    }

    pub fn allows(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        resource: Resource<'_>,
    ) -> Result<bool, String> {
        if self.term != resource.term || action.password() {
            return Ok(false);
        }
        if college_admin {
            return if self.selected.is_none() && self.administrators.contains(actor) {
                self.administrator_policy.allows(actor, true, action, resource)
            } else {
                Ok(false)
            };
        }
        for grant in self.grants.values().filter(|grant| {
            grant.grantee == actor
                && grant.action.covers(action)
                && self.selected.as_ref().is_none_or(|s| s.contains(&grant.name))
        }) {
            if self.chain_action(&grant.name, resource, action)? {
                return Ok(true);
            }
        }
        #[cfg(feature = "server")]
        if *crate::server::logging::DEBUG {
            crate::server::logging::authorization(format_args!(
                "actor={actor:?} action={:?} resource={:?} denied=no_valid_grant",
                action.name(),
                resource.key,
            ));
        }
        Ok(false)
    }

    pub fn allows_personal_preferences(
        &self,
        actor: &str,
        resource: Resource<'_>,
        sections: impl IntoIterator<Item = RecordResource>,
    ) -> Result<bool, String> {
        if resource.faculty_owner != Some(actor) || self.preference_forbidden(actor, resource)? {
            return Ok(false);
        }
        if self.allows(actor, false, Action::PersonalPlacement, resource)? {
            return Ok(true);
        }
        for section in sections {
            if !section.instructors.iter().any(|name| name == actor) {
                continue;
            }
            let assignment = section.in_term(resource.term);
            if self.allows(actor, false, Action::PersonalPlacement, assignment)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn preference_forbidden(&self, actor: &str, resource: Resource<'_>) -> Result<bool, String> {
        let closed = self.term_closed
            || resource.department.is_some_and(|department| self.closed_departments.contains(department));
        for action in [Action::FacultyPreferences, Action::PersonalPlacement] {
            let decision = self.administrator_policy.evaluate(actor, false, action, resource, closed)?;
            if decision.diagnostics().reason().next().is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[cfg(feature = "server")]
    pub(crate) fn issuers(
        &self,
        actor: &str,
        action: Action,
        resource: Resource<'_>,
    ) -> Result<Option<BTreeSet<String>>, String> {
        for grant in self.grants.values().filter(|grant| {
            grant.grantee == actor
                && grant.action.covers(action)
                && self.selected.as_ref().is_none_or(|s| s.contains(&grant.name))
        }) {
            if self.chain_action(&grant.name, resource, action)? {
                let mut issuers = BTreeSet::new();
                let mut link = grant;
                loop {
                    issuers.insert(link.issuer.clone());
                    let Some(parent) = &link.parent else {
                        break;
                    };
                    link = &self.grants[parent];
                }
                return Ok(Some(issuers));
            }
        }
        Ok(None)
    }

    /// A child can be narrower than its parent. Both policies are evaluated
    /// on the same concrete request, so subsequent ownership changes cannot
    /// extend the authority of an existing child.
    pub fn valid_chain(&self, name: &str, resource: Resource<'_>) -> Result<bool, String> {
        let Some(grant) = self.grants.get(name) else { return Ok(false) };
        self.chain_action(name, resource, grant.action)
    }

    pub(crate) fn chain_action(&self, name: &str, resource: Resource<'_>, action: Action) -> Result<bool, String> {
        let (programs, subject) = self.programs.for_resource(resource.key);
        let programs = if resource.programs.is_empty() { programs } else { resource.programs };
        let subject = resource.subject.or(subject);
        let resource = Resource { programs, subject, ..resource };
        if self.term != resource.term {
            return Ok(false);
        }
        let Some(mut grant) = self.grants.get(name) else {
            return Ok(false);
        };
        let target_closed = self.term_closed
            || resource.department.is_some_and(|department| self.closed_departments.contains(department));
        loop {
            let closed = target_closed
                || matches!(&grant.scope, GrantScope::Department(department) if self.closed_departments.contains(department));
            let allowed =
                self.policies[&grant.name].allows_with_closure(&grant.grantee, false, action, resource, closed)?;
            #[cfg(feature = "server")]
            if *crate::server::logging::DEBUG {
                crate::server::logging::authorization(format_args!(
                    "cedar grant={:?} parent={:?} issuer={:?} grantee={:?} resource={:?} allowed={allowed}",
                    grant.name, grant.parent, grant.issuer, grant.grantee, resource.key
                ));
            }
            if !allowed {
                return Ok(false);
            }
            let Some(parent) = &grant.parent else {
                let issuer_is_admin = self.administrators.contains(&grant.issuer);
                #[cfg(feature = "server")]
                if *crate::server::logging::DEBUG {
                    crate::server::logging::authorization(format_args!(
                        "root_grant={:?} issuer={:?} issuer_is_admin={issuer_is_admin}",
                        grant.name, grant.issuer,
                    ));
                }
                return Ok(issuer_is_admin);
            };
            grant = &self.grants[parent];
        }
    }

    pub fn from_wire(term: String, state: AuthorizationState) -> Result<Self, String> {
        if state.schema_version != SCHEMA_VERSION {
            return Err("unsupported authorization schema version".into());
        }
        let book = Self::new(
            term,
            state.college_administrators.into_iter().collect(),
            state.grants.into_iter().map(Grant::try_from).collect::<Result<_, _>>()?,
            state.restrictions.into_iter().map(Restriction::try_from).collect::<Result<_, _>>()?,
            state.closed_departments.into_iter().collect(),
            state.term_closed,
        )?;
        book.with_password_grants(state.password_self_service.into_iter().collect())
            .with_score_protection(state.protected_score_prefix, state.protect_placement_only)
    }

    pub fn to_wire(&self) -> AuthorizationState {
        AuthorizationState {
            schema_version: SCHEMA_VERSION,
            college_administrators: self.administrators.iter().cloned().collect(),
            grants: self.grants.values().map(SchedulingGrant::from).collect(),
            restrictions: self.restrictions.iter().map(SchedulingRestriction::from).collect(),
            closed_departments: self.closed_departments.iter().cloned().collect(),
            term_closed: self.term_closed,
            protected_score_prefix: self.protected_score_prefix as u32,
            protect_placement_only: self.protect_placement_only,
            password_self_service: self.password_self_service.iter().cloned().collect(),
        }
    }

    pub fn with_password_grants(mut self, accounts: BTreeSet<String>) -> Self {
        self.password_self_service = accounts;
        self
    }

    pub fn allows_account_action(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        account: &str,
    ) -> Result<bool, String> {
        if !self.password_self_service.contains(account) {
            return Ok(false);
        }
        super::allows_password_action(
            actor,
            account,
            action,
            college_admin && self.administrators.contains(actor),
            self.password_self_service.contains(actor),
        )
    }

    pub fn with_score_protection(mut self, prefix: u32, placement_only: bool) -> Result<Self, String> {
        if prefix as usize > crate::score::PRIORITY_LEVELS {
            return Err("protected score prefix exceeds the supported priority count".into());
        }
        self.protected_score_prefix = prefix as usize;
        self.protect_placement_only = placement_only;
        Ok(self)
    }

    pub fn protected_score_prefix(&self) -> usize {
        self.protected_score_prefix
    }

    pub fn grants(&self) -> impl Iterator<Item = &Grant> {
        self.grants.values()
    }

    pub fn restrictions(&self) -> &[Restriction] {
        &self.restrictions
    }
}

impl TryFrom<SchedulingGrant> for Grant {
    type Error = String;

    fn try_from(value: SchedulingGrant) -> Result<Self, Self::Error> {
        Ok(Self {
            name: value.name,
            grantee: value.grantee,
            issuer: value.issuer,
            parent: value.parent,
            action: Action::from_name(&value.action).ok_or("unknown grant action")?,
            scope: GrantScope::from_wire(value.scope)?,
            delegable: value.delegable,
        })
    }
}

impl From<&Grant> for SchedulingGrant {
    fn from(value: &Grant) -> Self {
        Self {
            name: value.name.clone(),
            grantee: value.grantee.clone(),
            issuer: value.issuer.clone(),
            parent: value.parent.clone(),
            action: value.action.name().into(),
            scope: Some(value.scope.to_wire()),
            delegable: value.delegable,
        }
    }
}

impl TryFrom<SchedulingRestriction> for Restriction {
    type Error = String;

    fn try_from(value: SchedulingRestriction) -> Result<Self, Self::Error> {
        Ok(Self {
            name: value.name,
            actor: value.actor,
            action: Action::from_name(&value.action).ok_or("unknown restriction action")?,
            scope: GrantScope::from_wire(value.scope)?,
        })
    }
}

impl From<&Restriction> for SchedulingRestriction {
    fn from(value: &Restriction) -> Self {
        Self {
            name: value.name.clone(),
            actor: value.actor.clone(),
            action: value.action.name().into(),
            scope: Some(value.scope.to_wire()),
        }
    }
}

impl GrantScope {
    fn from_wire(value: Option<PolicyScope>) -> Result<Self, String> {
        let value = value.ok_or("missing policy scope")?;
        match (value.target.ok_or("missing policy target")?, value.within_department) {
            (policy_scope::Target::Program(p), department) => {
                if p.name.is_empty()
                    || p.subject
                        .as_ref()
                        .is_some_and(|s| s.is_empty() || s.contains(char::is_whitespace) || s.contains('\0'))
                {
                    return Err("invalid program predicate".into());
                }
                Ok(Self::Program { name: p.name, department, subject: p.subject })
            }
            (policy_scope::Target::Term(_), None) => Ok(Self::Term),
            (policy_scope::Target::Department(name), None) => Ok(Self::Department(name)),
            (policy_scope::Target::Record(name), None) => Ok(Self::Resource(name)),
            (policy_scope::Target::Record(resource), Some(department)) => {
                Ok(Self::DepartmentResource { department, resource })
            }
            _ => Err("invalid departmental constraint on policy scope".into()),
        }
    }

    fn to_wire(&self) -> PolicyScope {
        PolicyScope {
            target: Some(match self {
                Self::Program { name, subject, .. } => {
                    policy_scope::Target::Program(ProgramScope { name: name.clone(), subject: subject.clone() })
                }
                Self::Term => policy_scope::Target::Term(Empty {}),
                Self::Department(name) => policy_scope::Target::Department(name.clone()),
                Self::Resource(name) | Self::DepartmentResource { resource: name, .. } => {
                    policy_scope::Target::Record(name.clone())
                }
            }),
            within_department: match self {
                Self::Program { department, .. } => department.clone(),
                Self::DepartmentResource { department, .. } => Some(department.clone()),
                _ => None,
            },
        }
    }
}

fn validate_provenance(grants: &BTreeMap<String, Grant>, administrators: &BTreeSet<String>) -> Result<(), String> {
    let mut valid = BTreeSet::new();
    for grant in grants.values() {
        let mut visited = BTreeSet::new();
        let mut grant = grant;
        while !valid.contains(grant.name.as_str()) {
            if !visited.insert(grant.name.as_str()) {
                return Err("cycle in grant provenance".into());
            }
            let Some(parent) = &grant.parent else {
                if !administrators.contains(&grant.issuer) {
                    return Err("root grant issuer lacks the college administrator role".into());
                }
                break;
            };
            let parent = grants.get(parent).ok_or("missing parent grant")?;
            if parent.grantee != grant.issuer
                || !parent.delegable
                || !parent.action.covers(grant.action)
                || !parent.scope.contains(&grant.scope)
            {
                return Err("parent grant does not confer delegation authority".into());
            }
            grant = parent;
        }
        valid.extend(visited);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> Vec<Grant> {
        vec![
            Grant {
                name: "computing-chair".into(),
                grantee: "Chair".into(),
                issuer: "Admin".into(),
                parent: None,
                action: Action::Placement,
                scope: GrantScope::Department("Computing".into()),
                delegable: true,
            },
            Grant {
                name: "one-placement".into(),
                grantee: "Outside Faculty".into(),
                issuer: "Chair".into(),
                parent: Some("computing-chair".into()),
                action: Action::Placement,
                scope: GrantScope::Resource("assignment/CS 1010-01".into()),
                delegable: false,
            },
        ]
    }

    fn book(
        grants: Vec<Grant>,
        restrictions: Vec<Restriction>,
        closed: &[&str],
        term_closed: bool,
    ) -> Result<GrantBook, String> {
        GrantBook::new(
            "Fall 2027".into(),
            ["Admin".into()].into(),
            grants,
            restrictions,
            closed.iter().map(|department| (*department).into()).collect(),
            term_closed,
        )
    }

    #[test]
    fn delegates_follow_their_issuers_scope_and_current_restrictions() {
        let target = Resource {
            key: "assignment/CS 1010-01",
            term: "Fall 2027",
            department: Some("Computing"),
            ..Default::default()
        };
        let test =
            |book: &GrantBook, resource| book.allows("Outside Faculty", false, Action::Placement, resource).unwrap();
        let open = book(chain(), vec![], &[], false).unwrap();
        assert!(test(&open, target));
        assert!(!test(&open, Resource { department: Some("Math"), ..target }));
        assert!(!test(&open, Resource { key: "assignment/CS 1010-02", ..target }));
        assert!(!test(&book(chain(), vec![], &["Computing"], false).unwrap(), target));
        let closed = book(chain(), vec![], &[], true).unwrap();
        assert!(!test(&closed, target));
        assert!(closed.allows("Admin", true, Action::Placement, target).unwrap());
        assert!(!closed.allows("Outside Faculty", true, Action::Placement, target).unwrap());

        let forbid = Restriction {
            name: "chair-restriction".into(),
            actor: "Chair".into(),
            action: Action::Placement,
            scope: GrantScope::Term,
        };
        let mut grants = chain();
        assert!(!test(&book(grants.clone(), vec![forbid.clone()], &[], false).unwrap(), target));
        grants.push(Grant { name: "independent".into(), parent: None, issuer: "Admin".into(), ..grants[1].clone() });
        assert!(test(&book(grants, vec![forbid], &[], false).unwrap(), target));
        assert!(test(&open, target));
    }

    #[test]
    fn delegated_resource_cannot_drop_a_department_condition() {
        let mut grants = chain();
        let resource = "assignment/CS 1010-01";
        grants[0].scope = GrantScope::DepartmentResource { department: "Computing".into(), resource: resource.into() };
        assert!(book(grants, vec![], &[], false).err().unwrap().contains("delegation authority"));
    }

    #[test]
    fn rejects_cycles_missing_parents_and_non_delegable_chains() {
        let mut grants = chain();
        grants[0].parent = Some(grants[1].name.clone());
        grants[0].issuer = grants[1].grantee.clone();
        grants[1].delegable = true;
        grants[1].scope = grants[0].scope.clone();
        assert!(book(grants, vec![], &[], false).err().unwrap().contains("cycle"));
        let mut grants = chain();
        grants[0].delegable = false;
        assert!(book(grants, vec![], &[], false).is_err());
        assert!(book(chain().split_off(1), vec![], &[], false).is_err());
    }
}
