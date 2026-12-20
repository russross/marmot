//! Cedar policy projection shared by the server and client.
use crate::relationships::Programs;
use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, EntityId, EntityUid, Policy, PolicyId, PolicySet, Request,
    RestrictedExpression, Schema, SlotId, Template, ValidationMode, Validator,
};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, LazyLock};
mod facets;
mod grants;
mod graph;
pub use grants::{Grant, GrantBook, GrantScope, Restriction};
mod resources;
pub use facets::changed_facets;
pub use resources::{RecordResource, authorize_record_change, record_key, record_resource, scope_resource};

pub const SCHEMA_VERSION: u32 = 10;

macro_rules! actions {
    ($($action:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Action { $($action),+ }

        impl Action {
            pub const ALL: &'static [Self] = &[$(Self::$action),+];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$action => stringify!($action)),+ }
            }
        }
    };
}

actions!(
    Calendar,
    Department,
    ProgramProfile,
    CurriculumRule,
    ProgramRequirements,
    ConflictPriority,
    Building,
    Room,
    Slot,
    RoomGroup,
    SlotGroup,
    CourseCatalog,
    CourseOwnership,
    CourseOfferingPlan,
    FacultyProfile,
    FacultyIdentity,
    FacultyAffiliation,
    FacultyWorkload,
    FacultyAvailability,
    FacultyHardExclusions,
    FacultyPreferences,
    SectionRegistration,
    SectionDelivery,
    SectionRoster,
    RemoveInstructor,
    EditAllocation,
    SectionRoomOptions,
    SpecifyRoom,
    AllocateRoom,
    OverrideRoomAllocation,
    PlaceInRoom,
    SectionTimeOptions,
    SectionListings,
    SupplementalInstruction,
    SharedMeeting,
    ManageMeetingJoin,
    HandoffMeeting,
    ConcurrentTeaching,
    ContainedMeeting,
    Placement,
    PersonalPlacement,
    Grant,
    ManageFacultyEditing,
    AppointPeerEditor,
    AppointPreferenceEditor,
    SubmitDepartment,
    ReopenDepartment,
    ChangeOwnPassword,
    AdministerPassword,
);

pub(crate) const INPUT_ACTIONS: &[Action] = &[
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

impl Action {
    pub(crate) fn physical(self) -> bool {
        matches!(
            self,
            Self::Placement
                | Self::PersonalPlacement
                | Self::SectionRoomOptions
                | Self::SectionTimeOptions
                | Self::ManageMeetingJoin
                | Self::HandoffMeeting
        )
    }
    pub(crate) fn covers(self, action: Self) -> bool {
        self == action
            || self == Self::CurriculumRule && matches!(action, Self::ConflictPriority | Self::ProgramRequirements)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|action| action.name() == name)
    }

    pub const fn password(self) -> bool {
        matches!(self, Self::ChangeOwnPassword | Self::AdministerPassword)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope<'a> {
    Program { name: &'a str, department: Option<&'a str>, subject: Option<&'a str>, term: &'a str },
    Term(&'a str),
    Department(&'a str),
    Resource(&'a str),
    DepartmentResource { department: &'a str, resource: &'a str },
}

impl Scope<'_> {
    fn includes_teaching(self, action: Action) -> bool {
        matches!(action, Action::RemoveInstructor | Action::EditAllocation)
            && matches!(self, Self::Resource(key) | Self::DepartmentResource {resource:key,..} if key.starts_with("faculty/"))
    }

    fn uid(self) -> EntityUid {
        match self {
            Self::Program { term, .. } => uid("Term", term),
            Self::Term(key) => uid("Term", key),
            Self::Department(key) => uid("Department", key),
            Self::Resource(key) | Self::DepartmentResource { resource: key, .. } => graph::target(key),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Resource<'a> {
    pub key: &'a str,
    pub term: &'a str,
    pub department: Option<&'a str>,
    pub manager: Option<&'a str>,
    pub destination: Option<&'a str>,
    pub appointment_recipient: Option<&'a str>,
    pub faculty_owner: Option<&'a str>,
    pub instructors: &'a [String],
    pub programs: &'a [String],
    pub subject: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    Permit,
    Forbid,
}

#[derive(Clone, Copy)]
pub struct Binding<'a> {
    pub id: &'a str,
    pub effect: Effect,
    pub actor: &'a str,
    pub action: Action,
    pub scope: Scope<'a>,
}

fn binding_id(effect: Effect, name: &str) -> PolicyId {
    let prefix = match effect {
        Effect::Permit => "permit",
        Effect::Forbid => "forbid",
    };
    PolicyId::new(format!("{prefix}:{name}"))
}

static SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
    let attributes = "{ join?: MeetingJoin, manager?: Department, facultyOwner?: User, instructors?: Set<User>, programs?: Set<Program>, subject?: Subject }";
    let mut source = format!(
        "entity Meeting in Section {{ section: Section, join?: MeetingJoin, options: Participation, attendance: Set<Faculty> }};
        entity MeetingJoin in Meeting {{ manager: Department, members: Set<Meeting>, departments: Set<Department>, crossListed: Bool, contained?: Meeting, schedule: ScheduleOptions, reasons: Set<String> }};
        entity SchedulingGrant in Term {{ recipient: User, issuer: User, source?: SchedulingGrant, boundedAppointment: Bool, operation: String, department?: Department, program?: Program, subject?: Subject, recordKey?: String }};
        entity TeachingAssignment in [Section,Faculty] {{ section: Section, faculty: Faculty, sectionDepartment: Department, facultyDepartment: Department, allocation?: String }}; entity Subject; entity PolicyGroup; entity User in PolicyGroup {{ administrator?: Bool }}; entity Term {{ closed?: Bool }}; entity Department in Term {{ closed?: Bool }}; entity Resource in [Term, Department] {attributes};"
    );
    for (_, kind, parent) in graph::TYPES {
        let parents = match *parent {
            "Term" => "Term".to_owned(),
            "Department" => "Department,Term".to_owned(),
            _ => format!("{parent},Department,Term"),
        };
        let authored = graph::authored_schema(kind);
        source.push_str(&format!("entity {kind} in [{parents}] {}{authored} }};", attributes.trim_end_matches('}')));
    }
    for action in Action::ALL {
        if action.password() {
            continue;
        }
        let targets = graph::targets(*action);
        source.push_str(&format!(
            "action \"{}\" appliesTo {{principal: User, resource: [{targets}], context: {{actingAdministrator: Bool, term: Term, authorityDepartment?: Department, destination?: Department, recipient?: Faculty, proposed?: {{term: Term, department?: Department, manager?: Department, programs: Set<Program>, subject?: Subject}}}}}};",
            action.name()
        ));
    }
    Schema::from_cedarschema_str(&source).expect("Marmot Cedar schema").0
});

// Account actions need only authenticated identity, current account grants
// and the verified acting role. They never load scheduling entities.
struct CredentialPolicy {
    schema: Schema,
    policies: PolicySet,
    entities: Entities,
}

static CREDENTIALS: LazyLock<CredentialPolicy> = LazyLock::new(|| {
    let schema = Schema::from_cedarschema_str(
        r#"
        entity User;
        action "ChangeOwnPassword", "AdministerPassword" appliesTo {
            principal: User, resource: User, context: { collegeAdmin: Bool, selfService: Bool }
        };
    "#,
    )
    .expect("credential schema")
    .0;
    let policies: PolicySet = r#"
        permit(principal, action == Action::"ChangeOwnPassword", resource)
            when { principal == resource && context.selfService };
        permit(principal, action == Action::"AdministerPassword", resource)
            when { context.collegeAdmin };
    "#
    .parse()
    .expect("credential policies");
    assert!(Validator::new(schema.clone()).validate(&policies, ValidationMode::Strict).validation_passed());
    CredentialPolicy { schema, policies, entities: Entities::empty() }
});

/// Evaluate one credential action using only verified account and role facts.
pub fn allows_password_action(
    actor: &str,
    target: &str,
    action: Action,
    college_admin: bool,
    may_change_own: bool,
) -> Result<bool, String> {
    if !action.password() {
        return Ok(false);
    }
    let context = Context::from_pairs([
        ("collegeAdmin".into(), RestrictedExpression::new_bool(college_admin)),
        ("selfService".into(), RestrictedExpression::new_bool(may_change_own)),
    ])
    .map_err(|e| e.to_string())?;
    let request = Request::new(
        uid("User", actor),
        uid("Action", action.name()),
        uid("User", target),
        context,
        Some(&CREDENTIALS.schema),
    )
    .map_err(|e| e.to_string())?;
    let response = Authorizer::new().is_authorized(&request, &CREDENTIALS.policies, &CREDENTIALS.entities);
    if let Some(error) = response.diagnostics().errors().next() {
        return Err(error.to_string());
    }
    Ok(response.decision() == Decision::Allow)
}

pub struct Authorization {
    policies: Arc<PolicySet>,
    ordinary_policies: Option<Arc<PolicySet>>,
    graph: Option<PreparedGraph>,
    base_entities: Entities,
}

struct PreparedGraph {
    term: String,
    resources: BTreeMap<String, RecordResource>,
    placement_aliases: BTreeMap<String, String>,
    entities: Entities,
    programs: Programs,
}

impl PreparedGraph {
    fn resource(&self, key: &str) -> Option<&RecordResource> {
        self.resources.get(self.placement_aliases.get(key).map_or(key, String::as_str))
    }
    fn matches(&self, resource: Resource<'_>) -> bool {
        self.term == resource.term
            && self.programs.for_resource(resource.key) == (resource.programs, resource.subject)
            && self.resources.get(resource.key).is_some_and(|stored| {
                stored.department.as_deref() == resource.department
                    && stored.manager.as_deref() == resource.manager
                    && stored.faculty_owner.as_deref() == resource.faculty_owner
                    && stored.instructors == resource.instructors
            })
    }
}

fn resource_entity(
    resource: Resource<'_>,
    target: EntityUid,
    parent: Option<EntityUid>,
    join: Option<EntityUid>,
    mut relations: Vec<(String, RestrictedExpression)>,
) -> Result<Entity, String> {
    let mut parents = HashSet::from([uid("Term", resource.term)]);
    if let Some(department) = resource.department {
        parents.insert(uid("Department", department));
    }
    parents.extend(parent);
    if let Some(join) = join {
        relations.push(("join".into(), RestrictedExpression::new_entity_uid(join)));
    }
    if let Some(manager) = resource.manager {
        relations.push(("manager".into(), RestrictedExpression::new_entity_uid(uid("Department", manager))));
    }
    if !resource.programs.is_empty() {
        relations.push((
            "programs".into(),
            RestrictedExpression::new_set(
                resource.programs.iter().map(|name| RestrictedExpression::new_entity_uid(uid("Program", name))),
            ),
        ));
    }
    if let Some(s) = resource.subject {
        relations.push(("subject".into(), RestrictedExpression::new_entity_uid(uid("Subject", s))));
    }
    if let Some(owner) = resource.faculty_owner {
        relations.push(("facultyOwner".into(), RestrictedExpression::new_entity_uid(uid("User", owner))));
    }
    if !resource.instructors.is_empty() {
        relations.push((
            "instructors".into(),
            RestrictedExpression::new_set(
                resource.instructors.iter().map(|name| RestrictedExpression::new_entity_uid(uid("User", name))),
            ),
        ));
    }
    Entity::new(target, relations.into_iter().collect(), parents).map_err(|error| error.to_string())
}

fn removal_path(scope: Scope<'_>, action: Action) -> String {
    if action != Action::RemoveInstructor {
        return String::new();
    }
    let department = match scope {
        Scope::Department(name) | Scope::DepartmentResource { department: name, .. } => Some(name),
        Scope::Program { department, .. } => department,
        _ => None,
    };
    let open = |entity: &str| format!("!({entity} has closed && {entity}.closed)");
    let faculty = "resource.facultyDepartment";
    let section = "resource.sectionDepartment";
    let path = if scope.includes_teaching(action) {
        open(faculty)
    } else if let Some(department) = department {
        open(&uid("Department", department).to_string())
    } else {
        format!("({} || {})", open(faculty), open(section))
    };
    format!("(if resource is TeachingAssignment then {path} else true)")
}

fn scope_condition(scope: Scope<'_>, action: Action, exact_head: bool) -> String {
    let department_test = |name: &str| {
        let d = uid("Department", name);
        if action == Action::EditAllocation {
            format!(
                "(if resource is TeachingAssignment then resource.faculty in {d}
                else if context has proposed then context.proposed has department && context.proposed.department == {d}
                else resource in {d})"
            )
        } else if action.physical() {
            format!(
                "(if context has proposed then
                        (if context.proposed has manager then context.proposed.manager == {d}
                         else context.proposed has department && context.proposed.department == {d})
                        else (if resource has join then resource.join.manager == {d}
                              else if resource has manager then resource.manager == {d}
                              else resource in {d}))"
            )
        } else {
            format!(
                "(if context has proposed then context.proposed has department && context.proposed.department == {d} else resource in {d})"
            )
        }
    };
    let term_test = |name: &str| {
        let term = uid("Term", name);
        format!("(if context has proposed then context.proposed.term == {term} else resource in {term})")
    };
    let test = match scope {
        Scope::Department(name) => department_test(name),
        Scope::Term(name) => term_test(name),
        Scope::Resource(_) => String::new(),
        Scope::DepartmentResource { department, .. } => department_test(department),
        Scope::Program { name, department, subject, term } => {
            let program = uid("Program", name);
            let mut test = format!(
                "{} && (if context has proposed then context.proposed.programs.contains({program}) else resource has programs && resource.programs.contains({program}))",
                term_test(term)
            );
            if let Some(d) = department {
                test.push_str(&format!(" && {}", department_test(d)));
            }
            if let Some(subject) = subject {
                let subject = uid("Subject", subject);
                test.push_str(&format!(" && (if context has proposed then context.proposed has subject && context.proposed.subject == {subject} else resource has subject && resource.subject == {subject})"));
            }
            test
        }
    };

    if !exact_head && matches!(scope, Scope::Resource(_) | Scope::DepartmentResource { .. }) {
        let resource = scope.uid();
        let op = if scope.includes_teaching(action) { "in" } else { "==" };
        if test.is_empty() {
            format!("resource {op} {resource}")
        } else {
            format!("resource {op} {resource} && ({test})")
        }
    } else {
        test
    }
}

impl Authorization {
    /// Only committed, verified account and policy facts may supply bindings.
    pub fn new<'a>(bindings: impl IntoIterator<Item = Binding<'a>>) -> Result<Self, String> {
        Self::compile(bindings, &BTreeMap::new())
    }

    fn compile<'a>(
        bindings: impl IntoIterator<Item = Binding<'a>>,
        constraints: &BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let mut policies = PolicySet::new();
        policies
            .add(
                Policy::parse(
                    Some(PolicyId::new("builtin:invalid-administrator-mode")),
                    "forbid(principal, action, resource) when {context.actingAdministrator}
                 unless {principal has administrator && principal.administrator};",
                )
                .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        policies
            .add(
                Policy::parse(
                    Some(PolicyId::new("builtin:college-admin")),
                    "permit(principal, action, resource) when {
                        context.actingAdministrator && principal has administrator && principal.administrator
                    };",
                )
                .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        policies
            .add(
                Policy::parse(
                    Some(PolicyId::new("builtin:closure")),
                    "forbid(principal, action, resource) when {
                    !context.actingAdministrator &&
                    ((context.term has closed && context.term.closed) ||
                     (!(action == Action::\"RemoveInstructor\" && resource is TeachingAssignment) &&
                      context has authorityDepartment && context.authorityDepartment has closed &&
                      context.authorityDepartment.closed))
                };",
                )
                .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        policies
            .add(
                Policy::parse(
                    Some(PolicyId::new("builtin:handoff")),
                    r#"forbid(principal,action == Action::"HandoffMeeting",resource)
            when {context has destination}
            unless {resource has join &&
                resource.join.departments.contains(context.destination) &&
                resource.join.manager != context.destination};"#,
                )
                .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        policies.add(Policy::parse(
            Some(PolicyId::new("builtin:appointment-recipient")),
            r#"forbid(principal, action in [Action::"AppointPeerEditor", Action::"AppointPreferenceEditor"], resource)
            when { context has recipient }
            unless { context has authorityDepartment && context.recipient in context.authorityDepartment };"#,
        ).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
        for binding in bindings {
            if binding.id.is_empty() && binding.effect == Effect::Forbid {
                return Err("restriction name is empty".into());
            }
            if binding.action.password() {
                return Err("password authority is reserved to account self-service and college administrators".into());
            }
            let (effect, condition) = match binding.effect {
                Effect::Permit => ("permit", ""),
                Effect::Forbid => ("forbid", " unless {context.actingAdministrator}"),
            };
            let mut template_name = format!("builtin:{effect}:{}", binding.action.name());
            let exact = matches!(binding.scope, Scope::Resource(_) | Scope::DepartmentResource { .. });
            let target = if binding.scope.includes_teaching(binding.action) {
                template_name.push_str(":faculty");
                "resource in ?resource"
            } else if exact {
                template_name.push_str(":exact");
                "resource == ?resource"
            } else {
                "resource"
            };
            let mut test = scope_condition(binding.scope, binding.action, true);
            if binding.effect == Effect::Permit {
                let path = removal_path(binding.scope, binding.action);
                for extra in [path.as_str(), constraints.get(binding.id).map_or("", String::as_str)] {
                    if !extra.is_empty() {
                        if !test.is_empty() {
                            test.push_str(" && ");
                        }
                        test.push_str(extra);
                    }
                }
            }
            template_name.push_str(&test);
            let within_department = if test.is_empty() { String::new() } else { format!(" when {{ {test} }}") };
            let template_id = PolicyId::new(template_name);
            if policies.template(&template_id).is_none() {
                let action_constraint = if binding.action == Action::CurriculumRule {
                    r#"action in [Action::"CurriculumRule", Action::"ProgramRequirements", Action::"ConflictPriority"]"#
                        .to_owned()
                } else if binding.effect == Effect::Forbid && binding.action == Action::Placement {
                    "action in [Action::\"Placement\", Action::\"PersonalPlacement\"]".to_owned()
                } else {
                    format!("action == Action::\"{}\"", binding.action.name())
                };
                let source = format!(
                    "
                    {effect}(principal == ?principal, {action_constraint}, {target}){within_department}{condition};"
                );
                policies
                    .add_template(
                        Template::parse(Some(template_id.clone()), source).map_err(|error| error.to_string())?,
                    )
                    .map_err(|error| error.to_string())?;
            }
            policies
                .link(
                    template_id,
                    binding_id(binding.effect, binding.id),
                    [(SlotId::principal(), uid("User", binding.actor))]
                        .into_iter()
                        .chain(exact.then(|| (SlotId::resource(), binding.scope.uid())))
                        .collect(),
                )
                .map_err(|error| error.to_string())?;
        }
        let validation = Validator::new(SCHEMA.clone()).validate(&policies, ValidationMode::Strict);
        if !validation.validation_passed() {
            return Err(validation.validation_errors().map(ToString::to_string).collect::<Vec<_>>().join("; "));
        }
        Ok(Self {
            policies: Arc::new(policies),
            ordinary_policies: None,
            graph: None,
            base_entities: Entities::empty(),
        })
    }

    /// The caller provides an acting role verified against the committed account.
    pub fn allows(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        resource: Resource<'_>,
    ) -> Result<bool, String> {
        Ok(self.evaluate(actor, college_admin, action, resource)?.decision() == Decision::Allow)
    }

    fn evaluate(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        resource: Resource<'_>,
    ) -> Result<cedar_policy::Response, String> {
        let target = graph::target(resource.key);
        let principal = uid("User", actor);
        let entities = self.graph.as_ref().map_or(&self.base_entities, |graph| &graph.entities);
        let mut facts = vec![
            ("actingAdministrator".into(), RestrictedExpression::new_bool(college_admin)),
            ("term".into(), RestrictedExpression::new_entity_uid(uid("Term", resource.term))),
        ];
        let authority = if action.physical() { resource.manager.or(resource.department) } else { resource.department };
        if let Some(department) = authority {
            facts.push((
                "authorityDepartment".into(),
                RestrictedExpression::new_entity_uid(uid("Department", department)),
            ));
        }
        // Candidate scope facts never modify the committed hierarchy.
        if !self.graph.as_ref().is_some_and(|graph| graph.matches(resource)) {
            let mut proposed = vec![
                ("term".into(), RestrictedExpression::new_entity_uid(uid("Term", resource.term))),
                (
                    "programs".into(),
                    RestrictedExpression::new_set(
                        resource.programs.iter().map(|p| RestrictedExpression::new_entity_uid(uid("Program", p))),
                    ),
                ),
            ];
            for (name, kind, value) in [
                ("department", "Department", resource.department),
                ("manager", "Department", resource.manager),
                ("subject", "Subject", resource.subject),
            ] {
                if let Some(value) = value {
                    proposed.push((name.into(), RestrictedExpression::new_entity_uid(uid(kind, value))));
                }
            }
            facts.push(("proposed".into(), RestrictedExpression::new_record(proposed).map_err(|e| e.to_string())?));
        }
        if let Some(to) = resource.destination {
            facts.push(("destination".into(), RestrictedExpression::new_entity_uid(uid("Department", to))));
        }
        if let Some(recipient) = resource.appointment_recipient {
            facts.push(("recipient".into(), RestrictedExpression::new_entity_uid(uid("Faculty", recipient))));
        }
        let context = Context::from_pairs(facts).map_err(|error| error.to_string())?;
        let request = Request::new(principal, uid("Action", action.name()), target, context, Some(&SCHEMA))
            .map_err(|error| error.to_string())?;
        let policies =
            if college_admin { &self.policies } else { self.ordinary_policies.as_ref().unwrap_or(&self.policies) };
        let decision = Authorizer::new().is_authorized(&request, policies, entities);
        #[cfg(feature = "server")]
        if *crate::server::logging::DEBUG {
            crate::server::logging::authorization(format_args!(
                "cedar actor={actor:?} action={:?} resource={:?} department={:?} college_admin={college_admin} decision={:?} policies={:?} errors={:?}",
                action.name(),
                resource.key,
                resource.department,
                decision.decision(),
                decision.diagnostics().reason().collect::<Vec<_>>(),
                decision.diagnostics().errors().collect::<Vec<_>>(),
            ));
        }
        if let Some(error) = decision.diagnostics().errors().next() {
            return Err(error.to_string());
        }
        Ok(decision)
    }
}

fn uid(kind: &str, key: &str) -> EntityUid {
    EntityUid::from_type_name_and_id(kind.parse().expect("Marmot Cedar entity type"), EntityId::new(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cedar_reads_typed_faculty_relationships() {
        let policies: PolicySet = "
            permit(principal, action == Action::\"FacultyPreferences\", resource)
                when { resource has facultyOwner && resource.facultyOwner == principal };
            permit(principal, action == Action::\"Placement\", resource)
                when { resource has instructors && resource.instructors.contains(principal) };
        "
        .parse()
        .unwrap();
        assert!(Validator::new(SCHEMA.clone()).validate(&policies, ValidationMode::Strict).validation_passed());
        let instructors = ["Alice".into(), "Bob".into()];
        let resource = Resource {
            key: "assignment/CS 1010-01",
            term: "Fall 2027",
            department: Some("Computing"),
            faculty_owner: Some("Alice"),
            instructors: &instructors,
            ..Default::default()
        };
        let record = RecordResource {
            key: resource.key.into(),
            department: Some("Computing".into()),
            faculty_owner: Some("Alice".into()),
            instructors: instructors.to_vec(),
            ..Default::default()
        };
        let entity = resource_entity(resource, graph::target(resource.key), None, None, Vec::new()).unwrap();
        let policy = Authorization {
            policies: Arc::new(policies),
            ordinary_policies: None,
            base_entities: Entities::empty(),
            graph: Some(PreparedGraph {
                term: resource.term.into(),
                resources: BTreeMap::from([(record.key.clone(), record)]),
                placement_aliases: BTreeMap::new(),
                entities: Entities::from_entities([entity], Some(&SCHEMA)).unwrap(),
                programs: Programs::default(),
            }),
        };
        assert!(policy.allows("Alice", false, Action::FacultyPreferences, resource).unwrap());
        assert!(!policy.allows("Bob", false, Action::FacultyPreferences, resource).unwrap());
        assert!(policy.allows("Bob", false, Action::Placement, resource).unwrap());
        assert!(!policy.allows("Carol", false, Action::Placement, resource).unwrap());
    }

    #[test]
    fn placement_restriction_covers_personal_placement() {
        let resource =
            Resource { key: "assignment/CS 1010-01", term: "Fall 2027", department: None, ..Default::default() };
        let permit = Binding {
            id: "personal",
            effect: Effect::Permit,
            actor: "Alice",
            action: Action::PersonalPlacement,
            scope: Scope::Resource(resource.key),
        };
        let forbid = Binding { id: "freeze", effect: Effect::Forbid, action: Action::Placement, ..permit };
        let open = Authorization::new([permit]).unwrap();
        let closed = Authorization::new([permit, forbid]).unwrap();
        assert!(open.allows("Alice", false, Action::PersonalPlacement, resource).unwrap());
        assert!(!closed.allows("Alice", false, Action::PersonalPlacement, resource).unwrap());
    }

    #[test]
    fn password_actions_cannot_be_bound_to_a_delegate() {
        for action in [Action::ChangeOwnPassword, Action::AdministerPassword] {
            for effect in [Effect::Permit, Effect::Forbid] {
                assert!(
                    Authorization::new([Binding {
                        id: "password",
                        effect,
                        actor: "Chair",
                        action,
                        scope: Scope::Term("Fall 2027")
                    }],)
                    .is_err()
                );
            }
        }
    }

    #[test]
    fn scoped_permits_forbids_and_college_role() {
        let mut policies = Authorization::new([
            Binding {
                id: "edit",
                effect: Effect::Permit,
                actor: "Alice",
                action: Action::FacultyPreferences,
                scope: Scope::Term("Fall 2027"),
            },
            Binding {
                id: "closed",
                effect: Effect::Forbid,
                actor: "Alice",
                action: Action::FacultyPreferences,
                scope: Scope::Department("Computing"),
            },
        ])
        .unwrap();
        let alice = Resource { key: "Alice", term: "Fall 2027", department: Some("Computing"), ..Default::default() };
        let bob = Resource { key: "Bob", department: Some("Math"), ..alice };
        assert!(!policies.allows("Alice", false, Action::FacultyPreferences, alice).unwrap());
        assert!(policies.allows("Alice", false, Action::FacultyPreferences, bob).unwrap());
        assert!(!policies.allows("Bob", false, Action::FacultyPreferences, bob).unwrap());
        assert!(!policies.allows("Alice", true, Action::FacultyPreferences, alice).unwrap());
        policies.base_entities =
            Entities::from_entities([grants::administrator_entity("Alice").unwrap()], Some(&SCHEMA)).unwrap();
        assert!(policies.allows("Alice", true, Action::FacultyPreferences, alice).unwrap());
        assert!(!policies.allows("Bob", true, Action::FacultyPreferences, alice).unwrap());
        assert!(allows_password_action("Alice", "Alice", Action::ChangeOwnPassword, false, true).unwrap());
        assert!(!allows_password_action("Alice", "Bob", Action::ChangeOwnPassword, true, true).unwrap());
        assert!(!allows_password_action("Alice", "Bob", Action::AdministerPassword, false, true).unwrap());
        assert!(allows_password_action("Alice", "Bob", Action::AdministerPassword, true, true).unwrap());
    }
}
