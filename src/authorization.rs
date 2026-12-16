//! Cedar policy projection shared by the server and client.
use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, EntityId, EntityUid, Policy, PolicyId, PolicySet, Request,
    RestrictedExpression, Schema, SlotId, Template, ValidationMode, Validator,
};
use std::collections::HashSet;
use std::sync::LazyLock;
mod facets;
mod grants;
pub use grants::{Grant, GrantBook, GrantScope, Restriction};
mod resources;
pub use facets::changed_facets;
pub use resources::{RecordResource, authorize_record_change, record_key, record_resource, scope_resource};

pub const SCHEMA_VERSION: u32 = 8;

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
    SectionRoomOptions,
    SpecifyRoom,
    AllocateRoom,
    OverrideRoomAllocation,
    PlaceInRoom,
    SectionTimeOptions,
    SectionListings,
    SupplementalInstruction,
    SharedMeeting,
    ConcurrentTeaching,
    ContainedMeeting,
    Placement,
    PersonalPlacement,
    Grant,
    ManageFacultyEditing,
    SubmitDepartment,
    ReopenDepartment,
    ChangeOwnPassword,
    AdministerPassword,
);

impl Action {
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
    fn uid(self) -> EntityUid {
        match self {
            Self::Program { term, .. } => uid("Term", term),
            Self::Term(key) => uid("Term", key),
            Self::Department(key) => uid("Department", key),
            Self::Resource(key) | Self::DepartmentResource { resource: key, .. } => uid("Resource", key),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Resource<'a> {
    pub key: &'a str,
    pub term: &'a str,
    pub department: Option<&'a str>,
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

static SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
    let mut source = String::from(
        "entity Program; entity Subject; entity User; entity Term; entity Department in Term; entity Resource in [Term, Department] { facultyOwner?: User, instructors?: Set<User>, programs?: Set<Program>, subject?: Subject };",
    );
    for action in Action::ALL {
        source.push_str(&format!(
            "action \"{}\" appliesTo {{principal: User, resource: Resource, context: {{collegeAdmin: Bool, schedulingClosed: Bool}}}};",
            action.name()
        ));
    }
    Schema::from_cedarschema_str(&source).expect("Marmot Cedar schema").0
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
    let policy = Authorization::new(may_change_own.then_some(actor), std::iter::empty())?;
    let resource = Resource { key: target, term: "accounts", ..Default::default() };
    policy.allows(actor, college_admin, action, resource)
}

pub struct Authorization {
    policies: PolicySet,
}

impl Authorization {
    /// Only committed, verified account and policy facts may supply bindings.
    pub fn new<'a>(
        self_service_accounts: impl IntoIterator<Item = &'a str>,
        bindings: impl IntoIterator<Item = Binding<'a>>,
    ) -> Result<Self, String> {
        let mut policies = PolicySet::new();
        policies
            .add(Policy::parse(
                Some(PolicyId::new("builtin:college-admin")),
                "permit(principal, action, resource) when {context.collegeAdmin && action != Action::\"ChangeOwnPassword\"};",
            ).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
        policies
            .add(
                Policy::parse(
                    Some(PolicyId::new("builtin:closure")),
                    "forbid(principal, action, resource) when {
                    context.schedulingClosed && !context.collegeAdmin
                    && action != Action::\"ChangeOwnPassword\" && action != Action::\"AdministerPassword\"
                };",
                )
                .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        policies
            .add_template(
                Template::parse(
                    Some(PolicyId::new("builtin:self-service")),
                    "permit(principal == ?principal, action == Action::\"ChangeOwnPassword\", resource in ?resource);",
                )
                .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        for account in self_service_accounts {
            policies
                .link(
                    PolicyId::new("builtin:self-service"),
                    PolicyId::new(format!("self-service:{account}")),
                    [(SlotId::principal(), uid("User", account)), (SlotId::resource(), uid("Resource", account))]
                        .into(),
                )
                .map_err(|error| error.to_string())?;
        }
        for binding in bindings {
            if binding.id.is_empty() && binding.effect == Effect::Forbid {
                return Err("restriction name is empty".into());
            }
            if binding.action.password() {
                return Err("password authority is reserved to account self-service and college administrators".into());
            }
            let (effect, condition) = match binding.effect {
                Effect::Permit => ("permit", ""),
                Effect::Forbid => ("forbid", " unless {context.collegeAdmin}"),
            };
            let mut template_name = format!("builtin:{effect}:{}", binding.action.name());
            let within_department = if let Scope::Program { name, department, subject, .. } = binding.scope {
                let program = uid("Program", name);
                let mut test = format!("resource has programs && resource.programs.contains({program})");
                if let Some(d) = department {
                    test.push_str(&format!(" && resource in {}", uid("Department", d)));
                }
                if let Some(s) = subject {
                    test.push_str(&format!(" && resource has subject && resource.subject == {}", uid("Subject", s)));
                }
                template_name.push_str(&test);
                format!(" when {{ {test} }}")
            } else if let Scope::DepartmentResource { department, .. } = binding.scope {
                let department = uid("Department", department);
                template_name.push_str(&format!(":{department}"));
                format!(" when {{resource in {department}}}")
            } else {
                String::new()
            };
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
                    {effect}(principal == ?principal, {action_constraint}, resource in ?resource){within_department}{condition};"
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
                    PolicyId::new(format!("binding:{}", binding.id)),
                    [(SlotId::principal(), uid("User", binding.actor)), (SlotId::resource(), binding.scope.uid())]
                        .into(),
                )
                .map_err(|error| error.to_string())?;
        }
        let validation = Validator::new(SCHEMA.clone()).validate(&policies, ValidationMode::Strict);
        if !validation.validation_passed() {
            return Err(validation.validation_errors().map(ToString::to_string).collect::<Vec<_>>().join("; "));
        }
        Ok(Self { policies })
    }

    /// The caller provides an acting role verified against the committed account.
    pub fn allows(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        resource: Resource<'_>,
    ) -> Result<bool, String> {
        self.allows_with_closure(actor, college_admin, action, resource, false)
    }

    fn allows_with_closure(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        resource: Resource<'_>,
        closed: bool,
    ) -> Result<bool, String> {
        Ok(self.evaluate(actor, college_admin, action, resource, closed)?.decision() == Decision::Allow)
    }

    fn evaluate(
        &self,
        actor: &str,
        college_admin: bool,
        action: Action,
        resource: Resource<'_>,
        closed: bool,
    ) -> Result<cedar_policy::Response, String> {
        let term = uid("Term", resource.term);
        let target = uid("Resource", resource.key);
        let principal = uid("User", actor);
        let mut parents = [term.clone()].into_iter().collect::<HashSet<_>>();
        let mut entities = vec![Entity::new_no_attrs(principal.clone(), Default::default())];
        if let Some(department) = resource.department {
            let department = uid("Department", department);
            parents.insert(department.clone());
            entities.push(Entity::new_no_attrs(department, [term.clone()].into()));
        }
        entities.push(Entity::new_no_attrs(term, Default::default()));
        let mut relations = Vec::new();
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
        entities.push(
            Entity::new(target.clone(), relations.into_iter().collect(), parents).map_err(|error| error.to_string())?,
        );
        let entities = Entities::from_entities(entities, Some(&SCHEMA)).map_err(|error| error.to_string())?;
        let context = Context::from_pairs([
            ("collegeAdmin".into(), RestrictedExpression::new_bool(college_admin)),
            ("schedulingClosed".into(), RestrictedExpression::new_bool(closed)),
        ])
        .map_err(|error| error.to_string())?;
        let request = Request::new(principal, uid("Action", action.name()), target, context, Some(&SCHEMA))
            .map_err(|error| error.to_string())?;
        let decision = Authorizer::new().is_authorized(&request, &self.policies, &entities);
        #[cfg(feature = "server")]
        if *crate::server::logging::DEBUG {
            crate::server::logging::authorization(format_args!(
                "cedar actor={actor:?} action={:?} resource={:?} department={:?} college_admin={college_admin} closed={closed} decision={:?} policies={:?} errors={:?}",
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
        let policy = Authorization { policies };
        let instructors = ["Alice".into(), "Bob".into()];
        let resource = Resource {
            key: "assignment/CS 1010-01",
            term: "Fall 2027",
            department: Some("Computing"),
            faculty_owner: Some("Alice"),
            instructors: &instructors,
            ..Default::default()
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
        let open = Authorization::new([], [permit]).unwrap();
        let closed = Authorization::new([], [permit, forbid]).unwrap();
        assert!(open.allows("Alice", false, Action::PersonalPlacement, resource).unwrap());
        assert!(!closed.allows("Alice", false, Action::PersonalPlacement, resource).unwrap());
    }

    #[test]
    fn password_actions_cannot_be_bound_to_a_delegate() {
        for action in [Action::ChangeOwnPassword, Action::AdministerPassword] {
            for effect in [Effect::Permit, Effect::Forbid] {
                assert!(
                    Authorization::new(
                        ["Chair"],
                        [Binding { id: "password", effect, actor: "Chair", action, scope: Scope::Term("Fall 2027") }],
                    )
                    .is_err()
                );
            }
        }
    }

    #[test]
    fn scoped_permits_forbids_and_college_role() {
        let policies = Authorization::new(
            ["Alice"],
            [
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
            ],
        )
        .unwrap();
        let alice = Resource { key: "Alice", term: "Fall 2027", department: Some("Computing"), ..Default::default() };
        let bob = Resource { key: "Bob", department: Some("Math"), ..alice };
        assert!(!policies.allows("Alice", false, Action::FacultyPreferences, alice).unwrap());
        assert!(policies.allows("Alice", false, Action::FacultyPreferences, bob).unwrap());
        assert!(!policies.allows("Bob", false, Action::FacultyPreferences, bob).unwrap());
        assert!(policies.allows("Alice", true, Action::FacultyPreferences, alice).unwrap());
        assert!(policies.allows("Alice", false, Action::ChangeOwnPassword, alice).unwrap());
        assert!(!policies.allows("Alice", true, Action::ChangeOwnPassword, bob).unwrap());
        assert!(!policies.allows("Alice", false, Action::AdministerPassword, bob).unwrap());
        assert!(policies.allows("Alice", true, Action::AdministerPassword, bob).unwrap());
    }
}
