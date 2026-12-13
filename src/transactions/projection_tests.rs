use super::{CommitError, Records, canonical, decode, prepare};
use crate::input::SectionBlock;
use crate::prepared_input::SolverSnapshot;
use crate::solve_metadata::{assignment_hash, objective_hash};
use crate::wire::record::Value;
use crate::wire::{
    AntiConflict, Assignment, AvailabilityWindow, Course, Department, Faculty, FacultyAvailability, FacultyRoster,
    Placement, Record, Section, Slot, SlotTag, SolveMetadata, Term,
};
use prost::Message;
use std::collections::BTreeSet;

fn put(records: &mut Records, value: Value) {
    let (key, bytes) = canonical(Record { value: Some(value) }).unwrap();
    records.insert(key, bytes);
}

fn term() -> Records {
    let mut records = Records::new();
    for value in [
        Value::Term(Term { name: "Fall".into(), ..Default::default() }),
        Value::Department(Department { name: "CS".into() }),
        Value::Course(Course { code: "CS 1000".into(), department: "CS".into(), ..Default::default() }),
        Value::Slot(Slot { name: "MW".into(), days: 5, start: 540, duration: 50 }),
        Value::Slot(Slot { name: "TR".into(), days: 10, start: 540, duration: 50 }),
    ] {
        put(&mut records, value);
    }
    records
}

fn section(code: &str) -> Section {
    Section { code: code.into(), department: "CS".into(), course: "CS 1000".into(), ..Default::default() }
}

fn placed() -> Records {
    let mut records = term();
    put(&mut records, Value::Placement(Placement {}));
    for (code, slot) in [("A", "MW"), ("B", "MW"), ("C", "TR")] {
        put(&mut records, Value::Section(Section { slots: vec!["MW".into(), "TR".into()], ..section(code) }));
        put(&mut records, Value::Assignment(Assignment { section: code.into(), slot: slot.into(), room: None }));
    }
    records
}

#[test]
fn availability_uses_every_attendee_and_day_but_explicit_and_namesake_slots_bypass_windows() {
    let mut records = term();
    for name in ["Ada", "Ben"] {
        put(&mut records, Value::Faculty(Faculty { name: name.into(), department: "CS".into(), ..Default::default() }));
    }
    let window = |days, start, end| AvailabilityWindow { days, start, end };
    put(
        &mut records,
        Value::Availability(FacultyAvailability {
            faculty: "Ada".into(),
            windows: vec![window(5, 540, 560), window(5, 560, 590)],
            blocked_slots: vec![],
        }),
    );
    put(
        &mut records,
        Value::Availability(FacultyAvailability {
            faculty: "Ben".into(),
            windows: vec![window(1, 540, 590), window(4, 540, 560), window(4, 561, 590)],
            blocked_slots: vec![],
        }),
    );
    for (tag, slots) in [("all", vec!["TR".into(), "MW".into()]), ("TR", vec!["TR".into()])] {
        put(&mut records, Value::SlotTag(SlotTag { name: tag.into(), slots }));
    }
    put(
        &mut records,
        Value::Section(Section {
            faculty: vec!["Ada".into(), "Ben".into()],
            slot_tags: vec!["all".into()],
            ..section("A")
        }),
    );
    for (code, attending_faculty, slots, slot_tags) in [
        ("A.2", Some(FacultyRoster { names: vec!["Ada".into()] }), vec![], vec!["all".into()]),
        ("A.3", None, vec!["MW".into()], vec!["all".into(), "TR".into()]),
    ] {
        put(
            &mut records,
            Value::Section(Section {
                meeting_of: Some("A".into()),
                attending_faculty,
                slots,
                slot_tags,
                ..section(code)
            }),
        );
    }
    let published = prepare(&records, &BTreeSet::new()).unwrap();
    let snapshot = published.snapshot();
    let sections: Vec<_> = snapshot
        .leaves
        .iter()
        .filter_map(|leaf| {
            if leaf.path.as_ref()?.keys[0] != b"prepared_section" {
                return None;
            }
            let Value::Section(section) = decode(&leaf.value).unwrap() else { panic!() };
            Some(section)
        })
        .collect();
    assert_eq!(sections.len(), 3);
    assert!(sections[0].slots.is_empty());
    assert_eq!(sections[1].slots, ["MW"]);
    assert_eq!(sections[1].faculty, ["Ada"]);
    assert_eq!(sections[2].slots, ["MW", "TR"]);
    assert!(snapshot.leaves.iter().any(|leaf| matches!(decode(&leaf.value).unwrap(),
        Value::Diagnostic(issue) if issue.code == "empty_time_domain" && issue.section == "A")));
    assert!(!snapshot.leaves.iter().any(|leaf| matches!(decode(&leaf.value).unwrap(), Value::PlacementScore(_))));
}

#[test]
fn removing_a_matching_target_rechecks_earlier_sources_and_keeps_raw_assignments() {
    let mut records = placed();
    for (source, targets) in [("A", vec!["B".into(), "C".into()]), ("B", vec!["C".into()])] {
        put(
            &mut records,
            Value::AntiConflict(AntiConflict { section: source.into(), sections: targets, ..Default::default() }),
        );
    }
    let published = prepare(&records, &BTreeSet::new()).unwrap();
    let source = SolverSnapshot::decode(published.snapshot().clone()).unwrap();
    assert_eq!(source.assignments.len(), 3);
    assert_eq!(source.invalid_assignments, BTreeSet::from(["A".into(), "B".into()]));
    let schedule = source.schedule().unwrap();
    assert_eq!(schedule.score.unplaced(), 2);
    assert_eq!(schedule.placements[2].time_slot, Some(1));
    for edited in ["A", "B", "C"] {
        assert!(
            matches!(prepare(&records, &BTreeSet::from([edited])), Err(CommitError::Invalid(message)) if message.contains("hard anti-conflict"))
        );
    }
}

#[test]
fn certificates_require_matching_objective_assignments_complete_projection_and_score() {
    let mut records = placed();
    let published = prepare(&records, &BTreeSet::new()).unwrap();
    let source = SolverSnapshot::decode(published.snapshot().clone()).unwrap();
    let valid = SolveMetadata {
        comment: "proof".into(),
        optimum_score_prefix: vec![0, 0],
        assignment_hash: assignment_hash(source.assignments.values().rev()),
        objective_hash: objective_hash(published.snapshot()).unwrap().hash,
    };
    let check = |records: &Records, metadata: SolveMetadata, accepted: bool| {
        let mut records = records.clone();
        records
            .insert(b"solve_metadata".to_vec(), Record { value: Some(Value::SolveMetadata(metadata)) }.encode_to_vec());
        let published = prepare(&records, &BTreeSet::new()).unwrap();
        let result = SolverSnapshot::decode(published.snapshot().clone()).unwrap().metadata.unwrap();
        assert_eq!(result.comment, "proof");
        if accepted {
            assert_eq!(result, valid);
        } else {
            assert!(result.optimum_score_prefix.is_empty());
            assert!(result.assignment_hash.is_empty());
            assert!(result.objective_hash.is_empty());
        }
    };
    check(&records, valid.clone(), true);
    check(&records, SolveMetadata { optimum_score_prefix: vec![0, 1], ..valid.clone() }, false);
    check(&records, SolveMetadata { optimum_score_prefix: vec![], ..valid.clone() }, false);
    let mut changed = records.clone();
    put(&mut changed, Value::Slot(Slot { name: "MW".into(), days: 5, start: 600, duration: 50 }));
    check(&changed, valid.clone(), false);
    put(&mut records, Value::Assignment(Assignment { section: "C".into(), slot: "MW".into(), room: None }));
    check(&records, valid.clone(), false);
    records.remove(b"assignment/C".as_slice());
    let partial = SolveMetadata {
        optimum_score_prefix: vec![1],
        assignment_hash: assignment_hash(source.assignments.values().filter(|a| a.section != "C")),
        ..valid.clone()
    };
    check(&records, partial, false);
}

#[test]
fn numbered_meetings_allow_gaps_and_u32_max_but_reserve_the_first_selector() {
    let mut records = term();
    put(&mut records, Value::Section(section("CS 1000-01B")));
    let extra =
        |suffix: &str| Section { meeting_of: Some("CS 1000-01B".into()), ..section(&format!("CS 1000-01B.{suffix}")) };
    for suffix in ["0", "1", "02", "4294967296", "x"] {
        let mut invalid = records.clone();
        put(&mut invalid, Value::Section(extra(suffix)));
        assert!(prepare(&invalid, &BTreeSet::new()).is_err(), "{suffix}");
    }
    for child in [
        Section { credit_hours: Some(0.0), ..extra("2") },
        Section { workload_credits: Some(1.0), ..extra("2") },
        Section { campus: Some("Main".into()), ..extra("2") },
        section("CS 1000-01B.2"),
    ] {
        let mut invalid = records.clone();
        put(&mut invalid, Value::Section(child));
        assert!(prepare(&invalid, &BTreeSet::new()).is_err());
    }
    put(&mut records, Value::Section(extra("4294967295")));
    let published = prepare(&records, &BTreeSet::new()).unwrap();
    let source = SolverSnapshot::decode(published.snapshot().clone()).unwrap();
    assert_eq!(source.input.sections.len(), 2);
    assert_eq!(source.input.sections[0].hard_conflicts, [1]);
    assert_eq!(source.input.sections[1].hard_conflicts, [0]);
    assert_eq!(source.input.block(1), SectionBlock::B);
}

#[test]
fn invalid_numeric_bounds_and_nonfinite_decisions_never_reach_storage() {
    let course = Course { code: "CS 1000".into(), ..Default::default() };
    let encode = |value| canonical(Record { value: Some(value) });
    for number in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(encode(Value::Course(Course { minimum_credits: Some(number), ..course.clone() })).is_err());
        assert!(encode(Value::Section(Section { workload_credits: Some(number), ..section("A") })).is_err());
        assert!(
            encode(Value::Faculty(Faculty {
                name: "Ada".into(),
                maximum_workload_credits: Some(number),
                ..Default::default()
            }))
            .is_err()
        );
    }
    assert!(
        encode(Value::Course(Course { minimum_contact_hours: Some(2.0), maximum_contact_hours: Some(1.0), ..course }))
            .is_err()
    );
    let zero = |value| encode(Value::Section(Section { contact_hours: value, ..section("A") })).unwrap();
    assert_eq!(zero(Some(-0.0)), zero(Some(0.0)));
    assert_ne!(zero(None), zero(Some(0.0)));
}
