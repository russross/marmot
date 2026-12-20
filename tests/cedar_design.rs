//! Executable design example for spec/authority.md. This exercises Cedar directly.
#![cfg(feature = "authorization")]

use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, EntityUid, PolicySet, Request, Schema, ValidationMode, Validator,
};

const SCHEMA: &str = r#"
    entity User;
    entity Term;
    entity Department in Term;
    entity Course in Department;
    entity Section in Course;
    entity Faculty in Department;
    entity TeachingAssignment in [Section, Faculty] { section: Section, faculty: Faculty };

    entity Meeting in Section { binding: MeetingJoin };
    entity MeetingJoin in Meeting { manager: Department, departments: Set<Department> };
    entity Placement in MeetingJoin { binding: MeetingJoin };
    action "Place" appliesTo { principal: User, resource: Placement, context: {} };
    action "EditOptions" appliesTo { principal: User, resource: Meeting, context: {} };
    action "Handoff" appliesTo { principal: User, resource: MeetingJoin, context: { destination: Department } };
    action "Roster";
    action "AddInstructor" in [Action::"Roster"] appliesTo {
        principal: User, resource: Section, context: { instructor: Faculty }
    };
    action "RemoveInstructor" in [Action::"Roster"] appliesTo {
        principal: User, resource: TeachingAssignment, context: {}
    };
    action "EditAllocation" appliesTo {
        principal: User, resource: TeachingAssignment, context: {}
    };
"#;

const GRAPH: &str = r#"[
    {"uid":{"type":"User","id":"Joe"},"attrs":{},"parents":[]},
    {"uid":{"type":"User","id":"Vinodh"},"attrs":{},"parents":[]},
    {"uid":{"type":"Term","id":"Fall"},"attrs":{},"parents":[]},
    {"uid":{"type":"Department","id":"Computing"},"attrs":{},"parents":[{"type":"Term","id":"Fall"}]},
    {"uid":{"type":"Department","id":"Math"},"attrs":{},"parents":[{"type":"Term","id":"Fall"}]},
    {"uid":{"type":"Course","id":"CS 2100"},"attrs":{},"parents":[{"type":"Department","id":"Computing"}]},
    {"uid":{"type":"Section","id":"CS 2100-01"},"attrs":{},"parents":[{"type":"Course","id":"CS 2100"}]},
    {"uid":{"type":"Course","id":"MATH 1"},"attrs":{},"parents":[{"type":"Department","id":"Math"}]},
    {"uid":{"type":"Section","id":"MATH 1-01"},"attrs":{},"parents":[{"type":"Course","id":"MATH 1"}]},
    {"uid":{"type":"Meeting","id":"1"},"attrs":{"binding":{"type":"MeetingJoin","id":"42"}},
     "parents":[{"type":"Section","id":"CS 2100-01"}]},
    {"uid":{"type":"Meeting","id":"2"},"attrs":{"binding":{"type":"MeetingJoin","id":"42"}},
     "parents":[{"type":"Section","id":"MATH 1-01"}]},
    {"uid":{"type":"MeetingJoin","id":"42"},
     "attrs":{"manager":{"type":"Department","id":"Computing"},
              "departments":[{"type":"Department","id":"Computing"},{"type":"Department","id":"Math"}]},
     "parents":[{"type":"Meeting","id":"1"},{"type":"Meeting","id":"2"}]},
    {"uid":{"type":"Placement","id":"42"},"attrs":{"binding":{"type":"MeetingJoin","id":"42"}},
     "parents":[{"type":"MeetingJoin","id":"42"}]},
    {"uid":{"type":"Faculty","id":"Kevin"},"attrs":{},"parents":[{"type":"Department","id":"Math"}]},
    {"uid":{"type":"TeachingAssignment","id":"CS 2100-01/Kevin"},
     "attrs":{"section":{"type":"Section","id":"CS 2100-01"},"faculty":{"type":"Faculty","id":"Kevin"}},
     "parents":[{"type":"Section","id":"CS 2100-01"},{"type":"Faculty","id":"Kevin"}]}
]"#;

fn fixture() -> (Schema, Entities, PolicySet) {
    let schema = Schema::from_cedarschema_str(SCHEMA).unwrap().0;
    let graph = Entities::from_json_str(GRAPH, Some(&schema)).unwrap();
    let mut source = String::new();
    for (chair, department) in [("Joe", "Computing"), ("Vinodh", "Math")] {
        // Only fixture constants. Real bindings must use typed, escaped UIDs.
        source.push_str(&format!(
            r#"
            permit(principal == User::"{chair}", action == Action::"Place", resource)
                when {{ resource.binding.manager == Department::"{department}" }};
            permit(principal == User::"{chair}", action == Action::"EditOptions", resource)
                when {{ resource.binding.manager == Department::"{department}" }};
            permit(principal == User::"{chair}", action == Action::"Handoff", resource)
                when {{ resource.manager == Department::"{department}" &&
                       resource.departments.contains(context.destination) &&
                       resource.manager != context.destination }};
            permit(principal == User::"{chair}", action in Action::"Roster", resource in Department::"{department}");
            permit(principal == User::"{chair}", action == Action::"EditAllocation", resource)
                when {{ resource.faculty in Department::"{department}" }};
        "#
        ));
    }
    let policies: PolicySet = source.parse().unwrap();
    let validation = Validator::new(schema.clone()).validate(&policies, ValidationMode::Strict);
    assert!(validation.validation_passed(), "{validation:?}");
    (schema, graph, policies)
}

#[test]
fn cross_department_teaching() {
    let (schema, graph, policies) = fixture();
    let authorizer = Authorizer::new();
    let section: EntityUid = r#"Section::"CS 2100-01""#.parse().unwrap();
    let assignment: EntityUid = r#"TeachingAssignment::"CS 2100-01/Kevin""#.parse().unwrap();
    let instructor =
        Context::from_json_str(r#"{"instructor":{"__entity":{"type":"Faculty","id":"Kevin"}}}"#, None).unwrap();
    for (action, target, context, joe, vinodh) in [
        ("AddInstructor", section, instructor, Decision::Allow, Decision::Deny),
        ("RemoveInstructor", assignment.clone(), Context::empty(), Decision::Allow, Decision::Allow),
        ("EditAllocation", assignment, Context::empty(), Decision::Deny, Decision::Allow),
    ] {
        for (actor, expected) in [("Joe", joe), ("Vinodh", vinodh)] {
            let request = Request::new(
                format!(r#"User::"{actor}""#).parse().unwrap(),
                format!(r#"Action::"{action}""#).parse().unwrap(),
                target.clone(),
                context.clone(),
                Some(&schema),
            )
            .unwrap();
            let response = authorizer.is_authorized(&request, &policies, &graph);
            assert_eq!(response.diagnostics().errors().count(), 0);
            assert_eq!(response.decision(), expected, "{actor} {action}");
        }
    }
}

#[test]
fn join_manager_handoff() {
    let (schema, graph, policies) = fixture();
    let authorizer = Authorizer::new();
    let join: EntityUid = r#"MeetingJoin::"42""#.parse().unwrap();
    let placement: EntityUid = r#"Placement::"42""#.parse().unwrap();
    let updated = Entity::from_json_str(
        r#"{
        "uid":{"type":"MeetingJoin","id":"42"},
        "attrs":{"manager":{"type":"Department","id":"Math"},
                 "departments":[{"type":"Department","id":"Computing"},{"type":"Department","id":"Math"}]},
        "parents":[{"type":"Meeting","id":"1"},{"type":"Meeting","id":"2"}]
    }"#,
        Some(&schema),
    )
    .unwrap();
    let after = graph.clone().upsert_entities([updated], Some(&schema)).unwrap();
    let destination =
        Context::from_json_str(r#"{"destination":{"__entity":{"type":"Department","id":"Math"}}}"#, None).unwrap();
    for (action, target, context) in [
        ("Place", placement, Context::empty()),
        ("EditOptions", r#"Meeting::"1""#.parse().unwrap(), Context::empty()),
        ("EditOptions", r#"Meeting::"2""#.parse().unwrap(), Context::empty()),
        ("Handoff", join, destination),
    ] {
        for (actor, before, later) in [
            ("Joe", Decision::Allow, Decision::Deny),
            ("Vinodh", Decision::Deny, if action == "Handoff" { Decision::Deny } else { Decision::Allow }),
        ] {
            let request = Request::new(
                format!(r#"User::"{actor}""#).parse().unwrap(),
                format!(r#"Action::"{action}""#).parse().unwrap(),
                target.clone(),
                context.clone(),
                Some(&schema),
            )
            .unwrap();
            for (snapshot, expected) in [(&graph, before), (&after, later)] {
                let response = authorizer.is_authorized(&request, &policies, snapshot);
                assert_eq!(response.diagnostics().errors().count(), 0);
                assert_eq!(response.decision(), expected, "{actor} {action}");
            }
        }
    }
}
