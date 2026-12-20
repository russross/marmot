//! Delegation provenance and Cedar decisions for committed scheduling grants.
use super::{
    Action, Authorization, Binding, Effect, INPUT_ACTIONS, PreparedGraph, RecordResource, Resource, SCHEMA,
    SCHEMA_VERSION, Scope, binding_id, graph, removal_path, resource_entity, scope_condition, scope_resource, uid,
};
use crate::relationships::Programs;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{
    AuthorizationState, CustomPolicy, Empty, PolicyScope, ProgramScope, RoleConfiguration, SchedulingGrant,
    SchedulingRestriction, policy_scope,
};

use cedar_policy::{
    Decision, Entities, Entity, EntityUid, Policy, PolicyId, PolicySet, PrincipalConstraint, ResourceConstraint,
    RestrictedExpression, ValidationMode, Validator,
};
use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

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

// Scheduling edits often change the entities but leave all policy inputs intact.
// Reuse only the last strictly validated policy set. No sessions, entities or
// decisions are shared by this cache.
struct Compiled {
    term: String,
    grants: BTreeMap<String, Grant>,
    restrictions: Vec<Restriction>,
    policies: Arc<PolicySet>,
}
static COMPILED: Mutex<Option<Compiled>> = Mutex::new(None);

pub struct GrantBook {
    selected: Option<BTreeSet<String>>,
    permits: BTreeMap<PolicyId, String>,
    #[cfg(feature = "server")]
    issuers_by_grant: BTreeMap<String, BTreeSet<String>>,
    term: String,
    administrators: BTreeSet<String>,
    password_self_service: BTreeSet<String>,
    grants: BTreeMap<String, Grant>,
    policy: Authorization,
    restrictions: Vec<Restriction>,
    custom: BTreeMap<String, CustomPolicy>,
    custom_references: BTreeSet<EntityUid>,
    role_configuration: Option<RoleConfiguration>,
    closed_departments: BTreeSet<String>,
    term_closed: bool,
    protected_score_prefix: usize,
    pub(crate) protect_placement_only: bool,
}

pub(super) fn administrator_entity(account: &str) -> Result<Entity, String> {
    Entity::new(
        uid("User", account),
        [("administrator".into(), RestrictedExpression::new_bool(true))].into(),
        Default::default(),
    )
    .map_err(|error| error.to_string())
}

fn closure_entity(id: EntityUid, parent: Option<EntityUid>, closed: bool) -> Result<Entity, String> {
    Entity::new(id, [("closed".into(), RestrictedExpression::new_bool(closed))].into(), parent.into_iter().collect())
        .map_err(|error| error.to_string())
}

impl GrantBook {
    /// Prepare the verified record graph once for repeated inspection at this root.
    pub fn prepare_inspection(mut self, values: &BTreeMap<String, Value>) -> Result<Self, String> {
        let programs = Programs::build(values.values());
        let term = uid("Term", &self.term);
        let mut entities = vec![closure_entity(term.clone(), None, self.term_closed)?];
        let mut accounts: BTreeSet<&str> = self.password_self_service.iter().map(String::as_str).collect();
        accounts.extend(self.administrators.iter().map(String::as_str));
        for grant in self.grants.values() {
            accounts.extend([grant.grantee.as_str(), grant.issuer.as_str()]);
            let mut attrs = vec![
                ("recipient".into(), RestrictedExpression::new_entity_uid(uid("User", &grant.grantee))),
                ("issuer".into(), RestrictedExpression::new_entity_uid(uid("User", &grant.issuer))),
                ("operation".into(), RestrictedExpression::new_string(grant.action.name().to_owned())),
                (
                    "boundedAppointment".into(),
                    RestrictedExpression::new_bool(
                        grant
                            .parent
                            .as_ref()
                            .and_then(|id| self.grants.get(id))
                            .is_some_and(|parent| appointment(parent, grant)),
                    ),
                ),
            ];
            let (department, program, subject, record) = match &grant.scope {
                GrantScope::Term => (None, None, None, None),
                GrantScope::Department(department) => (Some(department.as_str()), None, None, None),
                GrantScope::Program { name, department, subject } => {
                    (department.as_deref(), Some(name.as_str()), subject.as_deref(), None)
                }
                GrantScope::Resource(record) => (None, None, None, Some(record)),
                GrantScope::DepartmentResource { department, resource } => {
                    (Some(department.as_str()), None, None, Some(resource))
                }
            };
            for (attr, kind, target) in [
                ("department", "Department", department),
                ("program", "Program", program),
                ("subject", "Subject", subject),
                ("source", "SchedulingGrant", grant.parent.as_deref()),
            ] {
                if let Some(target) = target {
                    attrs.push((attr.into(), RestrictedExpression::new_entity_uid(uid(kind, target))));
                }
            }
            if let Some(key) = record {
                attrs.push(("recordKey".into(), RestrictedExpression::new_string(key.clone())));
            }
            entities.push(
                Entity::new(uid("SchedulingGrant", &grant.name), attrs.into_iter().collect(), [term.clone()].into())
                    .map_err(|err| err.to_string())?,
            );
        }
        accounts.extend(self.restrictions.iter().map(|restriction| restriction.actor.as_str()));
        let mut group_memberships = BTreeMap::new();
        if let Some(roles) = &self.role_configuration {
            for group in &roles.groups {
                let id = uid("PolicyGroup", &group.name);
                entities.push(Entity::new_no_attrs(id.clone(), Default::default()));
                for account in &group.accounts {
                    accounts.insert(account);
                    group_memberships.entry(account.as_str()).or_insert_with(HashSet::new).insert(id.clone());
                }
            }
        }
        for account in accounts {
            let parents = group_memberships.remove(account).unwrap_or_default();
            let attrs = if self.administrators.contains(account) {
                [("administrator".into(), RestrictedExpression::new_bool(true))].into()
            } else {
                Default::default()
            };
            entities.push(Entity::new(uid("User", account), attrs, parents).map_err(|error| error.to_string())?);
        }
        let mut resources = BTreeMap::new();
        let mut keys = BTreeSet::new();
        let mut placement_aliases = BTreeMap::new();
        let mut subjects = BTreeSet::new();
        for (key, value) in values {
            keys.insert(key.clone());
            match value {
                Value::Department(d) => entities.push(closure_entity(
                    uid("Department", &d.name),
                    Some(term.clone()),
                    self.closed_departments.contains(&d.name),
                )?),
                Value::Course(c) => {
                    subjects.extend(c.code.split_once(' ').map(|(subject, _)| subject));
                }
                Value::Faculty(f) => {
                    keys.insert(format!("preferences/{}", f.name));
                    keys.insert(format!("availability/{}", f.name));
                }
                Value::Section(section) => {
                    let owner = uid("Section", &section.code);
                    let section_department = match values.get(&format!("course/{}", section.course)) {
                        Some(Value::Course(course)) => uid("Department", &course.department),
                        _ => return Err(format!("unknown course {}", section.course)),
                    };
                    for name in &section.faculty {
                        let faculty = uid("Faculty", name);
                        let key = format!("teaching/{}\0{}", section.code, name);
                        let id = graph::target(&key);
                        let Some(Value::Faculty(f)) = values.get(&format!("faculty/{name}")) else {
                            return Err(format!("unknown instructor {name}"));
                        };
                        resources.insert(
                            key.clone(),
                            RecordResource {
                                key,
                                department: Some(f.department.clone()),
                                faculty_owner: Some(name.clone()),
                                ..Default::default()
                            },
                        );
                        let mut attributes = vec![
                            ("section".into(), RestrictedExpression::new_entity_uid(owner.clone())),
                            ("faculty".into(), RestrictedExpression::new_entity_uid(faculty.clone())),
                            (
                                "sectionDepartment".into(),
                                RestrictedExpression::new_entity_uid(section_department.clone()),
                            ),
                            (
                                "facultyDepartment".into(),
                                RestrictedExpression::new_entity_uid(uid("Department", &f.department)),
                            ),
                        ];
                        if let Some(allocation) =
                            section.allocations.iter().find(|allocation| allocation.faculty == *name)
                        {
                            attributes.push((
                                "allocation".into(),
                                RestrictedExpression::new_string(allocation.credits.to_string()),
                            ));
                        }
                        entities.push(
                            Entity::new(id, attributes.into_iter().collect(), [owner.clone(), faculty].into())
                                .map_err(|e| e.to_string())?,
                        );
                    }
                }
                Value::SectionMeeting(m) => {
                    let activity = format!("assignment/{}", m.meeting);
                    if m.code != m.meeting {
                        placement_aliases.insert(format!("assignment/{}", m.code), activity.clone());
                    }
                    keys.insert(activity);
                }
                _ => {}
            }
        }
        entities.extend(
            subjects.into_iter().map(|subject| Entity::new_no_attrs(uid("Subject", subject), Default::default())),
        );
        let mut placements = graph::activities(values, &mut entities)?;
        for key in keys {
            if placement_aliases.contains_key(&key) {
                continue;
            }
            let record = match scope_resource(&GrantScope::Resource(key.clone()), |k| values.get(k).cloned()) {
                Ok(record) => record,
                // Retained assignments can outlive their schedulable activity.
                Err(_) if key.starts_with("assignment/") => continue,
                Err(error) => return Err(error),
            };
            let (programs, subject) = programs.for_resource(&key);
            let resource = Resource { programs, subject, ..record.in_term(&self.term) };
            let parent = placements.remove(&key).or_else(|| graph::parent(resource, values));
            let join = key.split_once('/').and_then(|(kind, code)| {
                if !matches!(kind, "assignment" | "meeting" | "section_meeting") {
                    return None;
                }
                let activity = match values.get(&format!("section_meeting/{code}")) {
                    Some(Value::SectionMeeting(member)) => member.meeting.as_str(),
                    _ => code,
                };
                match values.get(&format!("meeting/{activity}")) {
                    Some(Value::Meeting(meeting)) => meeting.join_id.as_deref().map(|id| uid("MeetingJoin", id)),
                    _ => None,
                }
            });
            entities.push(resource_entity(
                resource,
                graph::target(&key),
                parent,
                join,
                graph::authored_attributes(values.get(&key)),
            )?);
            resources.insert(key, record);
        }
        let entities = Entities::from_entities(entities, Some(&SCHEMA)).map_err(|error| error.to_string())?;
        if !self.custom_references.is_empty() {
            let actions = SCHEMA.action_entities().map_err(|error| error.to_string())?;
            for reference in &self.custom_references {
                if entities.get(reference).is_none() && actions.get(reference).is_none() {
                    return Err(format!("custom Cedar policy has unavailable reference {reference}"));
                }
            }
        }
        self.policy.graph =
            Some(PreparedGraph { term: self.term.clone(), resources, placement_aliases, entities, programs });
        Ok(self)
    }

    pub(crate) fn teaching_assignment(&self, section: &str, faculty: &str) -> Option<&RecordResource> {
        self.policy.graph.as_ref()?.resource(&format!("teaching/{section}\0{faculty}"))
    }

    pub(crate) fn committed_placement<'a>(&'a self, proposed: &'a RecordResource) -> &'a RecordResource {
        if !proposed.key.starts_with("assignment/") {
            return proposed;
        }
        self.policy.graph.as_ref().and_then(|g| g.resource(&proposed.key)).unwrap_or(proposed)
    }

    pub(crate) fn handoff(
        &self,
        actor: &str,
        admin: bool,
        key: &str,
        to: &str,
        limits: Option<&[String]>,
    ) -> Result<bool, String> {
        let graph = self.policy.graph.as_ref().ok_or("missing prepared authority")?;
        let record = graph.resource(key).ok_or("unknown meeting")?;
        let (programs, subject) = graph.programs.for_resource(key);
        self.allows_limited(
            actor,
            admin,
            Action::HandoffMeeting,
            Resource { destination: Some(to), programs, subject, ..record.in_term(&self.term) },
            limits,
        )
    }

    pub fn inspect(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        key: &str,
        limits: Option<&[String]>,
    ) -> Result<bool, String> {
        if action.password() {
            let account = key.strip_prefix("account/").ok_or("expected an account resource key")?;
            return self.allows_account_action(actor, college_admin, action, account);
        }
        let graph = self.policy.graph.as_ref().ok_or("missing prepared authority")?;
        let resource = graph.resource(key).ok_or("unknown policy resource")?.in_term(&self.term);
        if !graph::targets(action).split(',').any(|kind| kind == graph::identity(key).0) {
            return Ok(false);
        }
        let (programs, subject) = graph.programs.for_resource(resource.key);
        let resource = Resource { programs, subject, ..resource };
        if self.allows_limited(actor, college_admin, action, resource, limits)? {
            return Ok(true);
        }
        if college_admin || action != Action::FacultyPreferences {
            return Ok(false);
        }
        let assignments = graph
            .resources
            .range("assignment/".to_owned()..)
            .take_while(|(key, _)| key.starts_with("assignment/"))
            .map(|(_, record)| record);
        self.allows_limited_preferences(actor, resource, assignments, limits)
    }

    pub(crate) fn is_administrator(&self, actor: &str) -> bool {
        self.administrators.contains(actor)
    }

    pub(crate) fn prepare_records(self, records: &Records) -> Result<Self, CommitError> {
        let mut values = BTreeMap::new();
        for (key, bytes) in records {
            if key == b"solve_metadata" {
                continue;
            }
            let key = String::from_utf8(key.clone()).map_err(|_| invalid("invalid authority resource key"))?;
            values.insert(key, decode(bytes)?);
        }
        self.prepare_inspection(&values).map_err(invalid)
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
        #[cfg(feature = "server")]
        let mut issuers_by_grant = BTreeMap::new();
        let mut constraints = BTreeMap::new();
        for grant in by_name.values() {
            let mut tests = BTreeSet::new();
            let mut source = grant;
            #[cfg(feature = "server")]
            let mut issuers = BTreeSet::from([grant.issuer.clone()]);
            while let Some(id) = &source.parent {
                let parent = &by_name[id];
                #[cfg(feature = "server")]
                issuers.insert(parent.issuer.clone());
                // Bounded appointments prove provenance at issue time. Only
                // legacy delegated grants inherit the issuer's exercise limits.
                if appointment(parent, source) {
                    break;
                }
                let scope = parent.scope.cedar(&term);
                tests.insert(format!("({})", scope_condition(scope, grant.action, false)));
                let removal = removal_path(scope, grant.action);
                if !removal.is_empty() {
                    tests.insert(removal);
                }
                for restriction in restrictions.iter().filter(|r| r.actor == parent.grantee) {
                    let applies = restriction.action.covers(grant.action)
                        || (restriction.action == Action::Placement && grant.action == Action::PersonalPlacement);
                    let test = scope_condition(restriction.scope.cedar(&term), restriction.action, false);
                    if applies {
                        tests.insert(format!("!({test})"));
                    } else if grant.action.covers(restriction.action) {
                        let action = uid("Action", restriction.action.name());
                        tests.insert(format!("!(action == {action} && ({test}))"));
                    }
                }
                source = parent;
            }
            #[cfg(feature = "server")]
            issuers_by_grant.insert(grant.name.clone(), issuers);
            if !tests.is_empty() {
                constraints.insert(grant.name.clone(), tests.into_iter().collect::<Vec<_>>().join(" && "));
            }
        }
        let permits = by_name.values().map(|grant| Binding {
            id: &grant.name,
            effect: Effect::Permit,
            actor: &grant.grantee,
            action: grant.action,
            scope: grant.scope.cedar(&term),
        });
        let forbids = restrictions.iter().map(|restriction| Binding {
            id: &restriction.name,
            effect: Effect::Forbid,
            actor: &restriction.actor,
            action: restriction.action,
            scope: restriction.scope.cedar(&term),
        });
        let cached = COMPILED
            .lock()
            .unwrap()
            .as_ref()
            .filter(|c| c.term == term && c.grants == by_name && c.restrictions == restrictions)
            .map(|c| Arc::clone(&c.policies));
        let mut policy = if let Some(policies) = cached {
            Authorization { policies, ordinary_policies: None, graph: None, base_entities: Entities::empty() }
        } else {
            let policy = Authorization::compile(permits.chain(forbids), &constraints)?;
            *COMPILED.lock().unwrap() = Some(Compiled {
                term: term.clone(),
                grants: by_name.clone(),
                restrictions: restrictions.clone(),
                policies: Arc::clone(&policy.policies),
            });
            policy
        };
        let term_uid = uid("Term", &term);
        let mut base_entities = vec![closure_entity(term_uid.clone(), None, term_closed)?];
        for department in &closed_departments {
            base_entities.push(closure_entity(uid("Department", department), Some(term_uid.clone()), true)?);
        }
        for account in &administrators {
            base_entities.push(administrator_entity(account)?);
        }
        policy.base_entities = Entities::from_entities(base_entities, Some(&SCHEMA)).map_err(|e| e.to_string())?;
        Ok(Self {
            selected: None,
            permits: by_name.keys().map(|name| (binding_id(Effect::Permit, name), name.clone())).collect(),
            #[cfg(feature = "server")]
            issuers_by_grant,
            term,
            administrators,
            password_self_service: BTreeSet::new(),
            grants: by_name,
            policy,
            restrictions,
            custom: BTreeMap::new(),
            custom_references: BTreeSet::new(),
            role_configuration: None,
            closed_departments,
            term_closed,
            protected_score_prefix: 0,
            protect_placement_only: false,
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
        self.allows_limited(actor, college_admin, action, resource, None)
    }

    pub(crate) fn allows_limited(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        resource: Resource<'_>,
        limits: Option<&[String]>,
    ) -> Result<bool, String> {
        if self.term != resource.term || action.password() {
            return Ok(false);
        }
        if college_admin {
            return if limits.is_none() && self.selected.is_none() {
                self.policy.allows(actor, true, action, resource)
            } else {
                Ok(false)
            };
        }
        Ok(self.determining_grant(actor, action, resource, limits, None)?.is_some())
    }

    pub fn allows_personal_preferences(
        &self,
        actor: &str,
        resource: Resource<'_>,
        sections: impl IntoIterator<Item = RecordResource>,
    ) -> Result<bool, String> {
        self.allows_limited_preferences(actor, resource, sections, None)
    }

    pub(crate) fn allows_limited_preferences<T: Borrow<RecordResource>>(
        &self,
        actor: &str,
        resource: Resource<'_>,
        sections: impl IntoIterator<Item = T>,
        limits: Option<&[String]>,
    ) -> Result<bool, String> {
        if resource.faculty_owner != Some(actor) || self.preference_forbidden(actor, resource)? {
            return Ok(false);
        }
        if self.allows_limited(actor, false, Action::PersonalPlacement, resource, limits)? {
            return Ok(true);
        }
        for section in sections {
            let section = section.borrow();
            if !section.instructors.iter().any(|name| name == actor) {
                continue;
            }
            let assignment = section.in_term(resource.term);
            if self.allows_limited(actor, false, Action::PersonalPlacement, assignment, limits)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn preference_forbidden(&self, actor: &str, resource: Resource<'_>) -> Result<bool, String> {
        for action in [Action::FacultyPreferences, Action::PersonalPlacement] {
            let decision = self.policy.evaluate(actor, false, action, resource)?;
            if decision.decision() == Decision::Deny && decision.diagnostics().reason().next().is_some() {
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
        Ok(self.determining_grant(actor, action, resource, None, None)?.map(|name| self.issuers_by_grant[name].clone()))
    }

    /// The selected permit includes the scope and restrictions inherited at publication.
    pub fn valid_chain(&self, name: &str, resource: Resource<'_>) -> Result<bool, String> {
        let Some(grant) = self.grants.get(name) else { return Ok(false) };
        self.grant_allows(name, resource, grant.action)
    }

    pub(crate) fn grant_allows(&self, name: &str, resource: Resource<'_>, action: Action) -> Result<bool, String> {
        let Some(grant) = self.grants.get(name) else { return Ok(false) };
        Ok(self.determining_grant(&grant.grantee, action, resource, None, Some(name))?.is_some())
    }

    fn determining_grant(
        &self,
        actor: &str,
        action: Action,
        resource: Resource<'_>,
        limits: Option<&[String]>,
        required: Option<&str>,
    ) -> Result<Option<&str>, String> {
        if self.term != resource.term || action.password() {
            return Ok(None);
        }
        let decision = self.evaluate_scheduling(actor, action, resource)?;
        if decision.decision() != Decision::Allow {
            return Ok(None);
        }
        Ok(decision
            .diagnostics()
            .reason()
            .filter_map(|id| self.permits.get(id))
            .filter(|name| {
                (!self.custom.contains_key(*name)
                    || (limits.is_none()
                        && self.selected.is_none()
                        && (INPUT_ACTIONS.contains(&action)
                            || matches!(action, Action::Placement | Action::PersonalPlacement | Action::PlaceInRoom))))
                    && required.is_none_or(|source| source == name.as_str())
                    && limits.is_none_or(|names| names.contains(name))
                    && self.selected.as_ref().is_none_or(|selected| selected.contains(*name))
            })
            .map(String::as_str)
            .min())
    }

    fn evaluate_scheduling(
        &self,
        actor: &str,
        action: Action,
        resource: Resource<'_>,
    ) -> Result<cedar_policy::Response, String> {
        let (programs, subject) =
            self.policy.graph.as_ref().map(|g| g.programs.for_resource(resource.key)).unwrap_or_default();
        let programs = if resource.programs.is_empty() { programs } else { resource.programs };
        let subject = resource.subject.or(subject);
        let resource = Resource { programs, subject, ..resource };
        self.policy.evaluate(actor, false, action, resource)
    }

    #[cfg(feature = "server")]
    pub(crate) fn appointment_sources(
        &self,
        actor: &str,
        action: Action,
        resource: Resource<'_>,
        scope: &GrantScope,
        source: Option<&str>,
    ) -> Result<Vec<&str>, String> {
        if self.term != resource.term || resource.appointment_recipient.is_none() {
            return Ok(Vec::new());
        }
        let response = self.evaluate_scheduling(actor, action, resource)?;
        if response.decision() != Decision::Allow {
            return Ok(Vec::new());
        }
        Ok(response
            .diagnostics()
            .reason()
            .filter_map(|permit| {
                let name = self.permits.get(permit)?;
                let grant = self.grants.get(name)?;
                (source.is_none_or(|id| id == name)
                    && self.selected.as_ref().is_none_or(|selected| selected.contains(name))
                    && grant.action == action
                    && grant.scope.contains(scope))
                .then_some(name.as_str())
            })
            .collect())
    }

    /// Expert policies share the verified scheduling schema and ordinary evaluation.
    /// Their permits do not become appointment sources or dependent-session grants.
    pub fn with_custom_policies(mut self, policies: Vec<CustomPolicy>) -> Result<Self, String> {
        if policies.is_empty() {
            return Ok(self);
        }
        let mut combined = self.policy.policies.as_ref().clone();
        for policy in policies {
            let name = format!("custom/{}", policy.name);
            let id = PolicyId::new(name.clone());
            let parsed = Policy::parse(Some(id.clone()), &policy.source).map_err(|e| e.to_string())?;
            self.custom_references.extend(parsed.entity_literals());
            match parsed.principal_constraint() {
                PrincipalConstraint::Eq(uid) | PrincipalConstraint::In(uid) | PrincipalConstraint::IsIn(_, uid) => {
                    self.custom_references.insert(uid);
                }
                _ => {}
            }
            match parsed.resource_constraint() {
                ResourceConstraint::Eq(uid) | ResourceConstraint::In(uid) | ResourceConstraint::IsIn(_, uid) => {
                    self.custom_references.insert(uid);
                }
                _ => {}
            }
            if parsed.effect() == cedar_policy::Effect::Permit {
                self.permits.insert(id, name.clone());
                #[cfg(feature = "server")]
                self.issuers_by_grant.insert(name.clone(), BTreeSet::from([policy.author.clone()]));
            }
            combined.add(parsed).map_err(|e| e.to_string())?;
            self.custom.insert(name, policy);
        }
        let report = Validator::new(SCHEMA.clone()).validate(&combined, ValidationMode::Strict);
        if let Some(error) = report.validation_errors().next() {
            return Err(error.to_string());
        }
        self.policy.ordinary_policies = Some(Arc::new(combined));
        Ok(self)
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
        book.with_custom_policies(state.custom_policies)?
            .with_roles(state.roles)
            .with_password_grants(state.password_self_service.into_iter().collect())
            .with_score_protection(state.protected_score_prefix, state.protect_placement_only)
    }

    pub fn to_wire(&self) -> AuthorizationState {
        AuthorizationState {
            schema_version: SCHEMA_VERSION,
            custom_policies: self.custom.values().cloned().collect(),
            roles: self.role_configuration.clone(),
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

    pub fn with_roles(mut self, roles: Option<RoleConfiguration>) -> Self {
        self.role_configuration = roles;
        self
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
    pub(crate) fn from_wire(value: Option<PolicyScope>) -> Result<Self, String> {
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

    pub(crate) fn to_wire(&self) -> PolicyScope {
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

// These bounded grants are emitted only by the department access command.
// Their source authorizes appointment, never the recipient's own edits.
fn appointment(parent: &Grant, child: &Grant) -> bool {
    if child.delegable || !child.name.starts_with("department-access/") {
        return false;
    }
    match (&parent.action, &child.scope) {
        (Action::AppointPeerEditor, GrantScope::Department(_)) => INPUT_ACTIONS.contains(&child.action),
        (Action::AppointPreferenceEditor, GrantScope::DepartmentResource { resource, .. }) => {
            child.action == Action::FacultyPreferences && resource == &format!("preferences/{}", child.grantee)
        }
        _ => false,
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
                || (!appointment(parent, grant) && (!parent.delegable || !parent.action.covers(grant.action)))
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
    use crate::wire::{Course, Department, Faculty, Meeting, Section, SectionMeeting};
    use cedar_policy::EvalResult;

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
    fn prepared_grants_keep_issuance_separate_from_containment() {
        let mut grants = chain();
        grants[0].action = Action::AppointPreferenceEditor;
        grants[0].delegable = false;
        grants[1].action = Action::FacultyPreferences;
        grants[1].name = "department-access/example/FacultyPreferences".into();
        grants[1].scope = GrantScope::DepartmentResource {
            department: "Computing".into(),
            resource: "preferences/Outside Faculty".into(),
        };
        let prepared = book(grants, vec![], &[], false).unwrap().prepare_inspection(&BTreeMap::new()).unwrap();
        let graph = &prepared.policy.graph.as_ref().unwrap().entities;
        let parent = uid("SchedulingGrant", "computing-chair");
        let child = uid("SchedulingGrant", "department-access/example/FacultyPreferences");
        let binding = graph.get(&child).unwrap();
        assert_eq!(binding.attr("source").unwrap().unwrap(), EvalResult::EntityUid(parent.clone()));
        assert_eq!(binding.attr("boundedAppointment").unwrap().unwrap(), EvalResult::Bool(true));
        assert_eq!(binding.attr("recipient").unwrap().unwrap(), EvalResult::EntityUid(uid("User", "Outside Faculty")));
        assert!(graph.is_ancestor_of(&uid("Term", "Fall 2027"), &child));
        assert!(!graph.is_ancestor_of(&parent, &child));
    }

    #[test]
    fn join_is_a_child_of_both_meetings_with_one_managed_placement() {
        let mut values = BTreeMap::new();
        for (department, code, id) in [("Computing", "CS", "10"), ("Math", "MATH", "12")] {
            values
                .insert(format!("department/{department}"), Value::Department(Department { name: department.into() }));
            values.insert(
                format!("course/{code}"),
                Value::Course(Course { code: code.into(), department: department.into(), ..Default::default() }),
            );
            values.insert(
                format!("section/{code}-01"),
                Value::Section(Section { course: code.into(), code: format!("{code}-01"), ..Default::default() }),
            );
            values.insert(
                format!("section_meeting/{code}-01.1"),
                Value::SectionMeeting(SectionMeeting {
                    code: format!("{code}-01.1"),
                    meeting_id: Some(id.into()),
                    meeting: "CS-01.1".into(),
                    ..Default::default()
                }),
            );
        }
        values.insert(
            "meeting/CS-01.1".into(),
            Value::Meeting(Meeting {
                code: "CS-01.1".into(),
                join_id: Some("4".into()),
                manager: Some("Math".into()),
                ..Default::default()
            }),
        );
        let mut grants = chain();
        grants.truncate(1);
        grants[0].scope = GrantScope::Department("Computing".into());
        grants[0].action = Action::Placement;
        let prepared = book(grants, vec![], &[], false).unwrap().prepare_inspection(&values).unwrap();
        let graph = prepared.policy.graph.as_ref().unwrap();
        assert!(prepared.handoff("Admin", true, "meeting/CS-01.1", "Computing", None).unwrap());
        for invalid in ["Math", "Physics"] {
            assert!(!prepared.handoff("Admin", true, "meeting/CS-01.1", invalid, None).unwrap());
        }
        let join = uid("MeetingJoin", "4");
        let placement = uid("Placement", "CS-01.1");
        assert_eq!(
            graph.entities.get(&placement).unwrap().attr("join").unwrap().unwrap(),
            EvalResult::EntityUid(join.clone()),
        );
        for id in ["10", "12"] {
            let meeting = uid("Meeting", id);
            assert!(graph.entities.is_ancestor_of(&meeting, &join));
            assert!(!graph.entities.is_ancestor_of(&join, &meeting));
            assert!(graph.entities.is_ancestor_of(&meeting, &placement));
        }
        assert_eq!(graph.resource("assignment/MATH-01.1").unwrap().key, "assignment/CS-01.1");
        assert!(graph.entities.is_ancestor_of(&uid("Department", "Computing"), &placement));
        assert!(!prepared.inspect("Chair", false, Action::Placement, "assignment/MATH-01.1", None).unwrap());
    }

    #[test]
    fn teaching_membership_is_transitive_and_exact_grants_stay_narrow() {
        let mut grants = chain();
        grants.truncate(1);
        grants[0].scope = GrantScope::Resource("course/CS 2100".into());
        grants[0].action = Action::SectionRoster;
        let values = BTreeMap::from([
            ("department/Computing".into(), Value::Department(Department { name: "Computing".into() })),
            ("department/Math".into(), Value::Department(Department { name: "Math".into() })),
            (
                "course/CS 2100".into(),
                Value::Course(Course { code: "CS 2100".into(), department: "Computing".into(), ..Default::default() }),
            ),
            (
                "faculty/Kevin".into(),
                Value::Faculty(Faculty { name: "Kevin".into(), department: "Math".into(), ..Default::default() }),
            ),
            (
                "section/CS 2100-01".into(),
                Value::Section(Section {
                    code: "CS 2100-01".into(),
                    course: "CS 2100".into(),
                    faculty: vec!["Kevin".into()],
                    ..Default::default()
                }),
            ),
        ]);
        let prepared = book(grants, vec![], &[], false).unwrap().prepare_inspection(&values).unwrap();
        let graph = &prepared.policy.graph.as_ref().unwrap().entities;
        let assignment = uid("TeachingAssignment", "CS 2100-01\0Kevin");
        let computing = uid("Department", "Computing");
        let math = uid("Department", "Math");
        assert!(graph.is_ancestor_of(&computing, &assignment));
        assert!(graph.is_ancestor_of(&math, &assignment));
        assert!(graph.is_ancestor_of(&uid("Course", "CS 2100"), &assignment));
        assert!(!graph.is_ancestor_of(&computing, &uid("Faculty", "Kevin")));
        assert!(!graph.is_ancestor_of(&math, &uid("Section", "CS 2100-01")));
        assert!(!prepared.inspect("Chair", false, Action::SectionRoster, "section/CS 2100-01", None).unwrap());
    }

    #[test]
    fn prepared_inspection_keeps_session_limits_out_of_the_snapshot() {
        let key = "section/CS 1010-01";
        let mut grants = chain();
        grants.truncate(1);
        grants[0].action = Action::SectionRoster;
        let values = BTreeMap::from([
            ("department/Computing".into(), Value::Department(Department { name: "Computing".into() })),
            (
                "course/CS 1010".into(),
                Value::Course(Course { code: "CS 1010".into(), department: "Computing".into(), ..Default::default() }),
            ),
            (
                key.into(),
                Value::Section(Section { code: "CS 1010-01".into(), course: "CS 1010".into(), ..Default::default() }),
            ),
        ]);
        let prepared = book(grants, vec![], &[], false).unwrap().prepare_inspection(&values).unwrap();
        let inspect = |limits| prepared.inspect("Chair", false, Action::SectionRoster, key, limits).unwrap();
        assert!(inspect(None));
        assert!(!inspect(Some(&[])));
        assert!(inspect(Some(&["computing-chair".into()])));
        assert!(!prepared.inspect("Chair", false, Action::FacultyProfile, key, None).unwrap());
    }

    #[test]
    fn only_the_selected_permit_can_satisfy_a_limited_session() {
        let mut grants = chain();
        grants.push(Grant { name: "other".into(), scope: GrantScope::Term, ..grants[0].clone() });
        let target =
            Resource { key: "assignment/MATH 1", term: "Fall 2027", department: Some("Math"), ..Default::default() };
        let allowed = |book: &GrantBook| book.allows("Chair", false, Action::Placement, target).unwrap();
        let all = book(grants.clone(), vec![], &[], false).unwrap();
        assert!(allowed(&all));
        assert!(!allowed(&all.select_grants(Some(&["computing-chair".into()]))));
        let restriction = Restriction {
            name: "other".into(),
            actor: "Chair".into(),
            action: Action::Placement,
            scope: GrantScope::Term,
        };
        assert!(!allowed(&book(grants, vec![restriction], &[], false).unwrap()));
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
