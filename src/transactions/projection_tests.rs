use super::{CommitError, Records, canonical, decode, prepare};
use crate::input::SectionBlock;
use crate::prepared_input::SolverSnapshot;
use crate::solve_metadata::{assignment_hash, objective_hash};
use crate::wire::record::Value;
use crate::wire::{
    AntiConflict, Assignment, AvailabilityWindow, Course, Department, Faculty, FacultyAvailability, FacultyRoster,
    Meeting, Placement, Record, Room, RoomException, Section, SectionMeeting, Slot, SlotTag, SolveMetadata, Term,
    WorkloadRelease,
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

fn add_meeting(records: &mut Records, meeting: Meeting, attending_faculty: Option<FacultyRoster>) {
    put(
        records,
        Value::SectionMeeting(SectionMeeting {
            code: meeting.code.clone(),
            meeting: meeting.code.clone(),
            reason: "Reviewed attendance".into(),
            attending_faculty,
            ..Default::default()
        }),
    );
    put(records, Value::Meeting(meeting));
}

fn placed() -> Records {
    let mut records = term();
    put(&mut records, Value::Placement(Placement {}));
    for (code, slot) in [("A", "MW"), ("B", "MW"), ("C", "TR")] {
        put(&mut records, Value::Section(section(code)));
        let code = format!("{code}.1");
        add_meeting(
            &mut records,
            Meeting { code: code.clone(), slots: vec!["MW".into(), "TR".into()], ..Default::default() },
            None,
        );
        put(&mut records, Value::Assignment(Assignment { section: code, slot: slot.into(), room: None }));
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
    put(&mut records, Value::Section(Section { faculty: vec!["Ada".into(), "Ben".into()], ..section("A") }));
    for (code, attending_faculty, slots, slot_tags) in [
        ("A.1", None, vec![], vec!["all".into()]),
        ("A.2", Some(FacultyRoster { names: vec!["Ada".into()] }), vec![], vec!["all".into()]),
        ("A.3", None, vec!["MW".into()], vec!["all".into(), "TR".into()]),
    ] {
        add_meeting(
            &mut records,
            Meeting { code: code.into(), slots, slot_tags, ..Default::default() },
            attending_faculty,
        );
    }
    let published = prepare(&records, &BTreeSet::new()).unwrap();
    let snapshot = published.snapshot();
    let sections: Vec<_> = snapshot
        .leaves
        .iter()
        .filter_map(|leaf| {
            if leaf.path.as_ref()?.keys[0] != b"prepared_meeting" {
                return None;
            }
            let Value::PreparedMeeting(section) = decode(&leaf.value).unwrap() else { panic!() };
            Some(section)
        })
        .collect();
    assert_eq!(sections.len(), 3);
    assert!(sections[0].slots.is_empty());
    assert_eq!(sections[1].slots, ["MW"]);
    assert_eq!(sections[1].faculty, ["Ada"]);
    assert_eq!(sections[2].slots, ["MW", "TR"]);
    assert!(snapshot.leaves.iter().any(|leaf| matches!(decode(&leaf.value).unwrap(),
        Value::Diagnostic(issue) if issue.code == "empty_time_domain" && issue.section == "A.1")));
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
    assert_eq!(source.invalid_assignments, BTreeSet::from(["A.1".into(), "B.1".into()]));
    let schedule = source.schedule().unwrap();
    assert_eq!(schedule.score.unplaced(), 2);
    assert_eq!(schedule.placements[2].time_slot, Some(1));
    for edited in ["A.1", "B.1", "C.1"] {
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
    put(&mut records, Value::Assignment(Assignment { section: "C.1".into(), slot: "MW".into(), room: None }));
    check(&records, valid.clone(), false);
    records.remove(b"assignment/C.1".as_slice());
    let partial = SolveMetadata {
        optimum_score_prefix: vec![1],
        assignment_hash: assignment_hash(source.assignments.values().filter(|a| a.section != "C.1")),
        ..valid.clone()
    };
    check(&records, partial, false);
}

#[test]
fn numbered_meetings_allow_gaps_and_u32_max_but_reserve_the_first_selector() {
    let mut records = term();
    put(&mut records, Value::Section(section("CS 1000-01B")));
    let extra = |suffix: &str| Meeting { code: format!("CS 1000-01B.{suffix}"), ..Default::default() };
    for suffix in ["0", "02", "4294967296", "x", "+1"] {
        assert!(canonical(Record { value: Some(Value::Meeting(extra(suffix))) }).is_err());
    }
    add_meeting(&mut records, extra("1"), None);
    add_meeting(&mut records, extra("4294967295"), None);
    let mut invalid = records.clone();
    put(&mut invalid, Value::Section(section("CS 1000-01B.2")));
    assert!(prepare(&invalid, &BTreeSet::new()).is_err());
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
    for (description, credits) in
        [(" ", 3.0), ("Chair", -1.0), ("Chair", 0.0), ("Chair", f64::INFINITY), ("Chair", f64::NAN)]
    {
        assert!(
            encode(Value::Faculty(Faculty {
                name: "Ada".into(),
                releases: vec![WorkloadRelease { description: description.into(), credits }],
                ..Default::default()
            }))
            .is_err()
        );
    }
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

#[test]
fn contained_meetings_reserve_independently_and_recheck_calendar_edits() {
    let mut records = term();
    put(&mut records, Value::Placement(Placement {}));
    put(&mut records, Value::Room(Room { name: "Lab".into(), ..Default::default() }));
    put(&mut records, Value::Slot(Slot { name: "T".into(), days: 2, start: 540, duration: 30 }));
    for (listing, time) in [("A", "T"), ("B", "TR"), ("C", "T")] {
        put(&mut records, Value::Section(section(listing)));
        let code = format!("{listing}.1");
        let mut meeting = Meeting {
            code: code.clone(),
            slots: vec![time.into()],
            rooms: vec!["Lab".into()],
            requires_room: true,
            ..Default::default()
        };
        if listing == "A" {
            meeting.room_exceptions.push(RoomException {
                room: "Lab".into(),
                other: "B.1".into(),
                reason: "together".into(),
                contained: true,
            });
        }
        add_meeting(&mut records, meeting, None);
        if listing != "C" {
            put(
                &mut records,
                Value::Assignment(Assignment { section: code, slot: time.into(), room: Some("Lab".into()) }),
            );
        }
    }
    let snapshot = prepare(&records, &BTreeSet::from(["A.1", "B.1"])).unwrap();
    let source = SolverSnapshot::decode(snapshot.snapshot().clone()).unwrap();
    assert!(!source.input.room_exclusive(0, 0, 1));
    assert!(!source.input.room_exclusive(0, 1, 0));
    for removed in ["A.1", "B.1"] {
        let mut partial = records.clone();
        partial.remove(format!("assignment/{removed}").as_bytes());
        put(
            &mut partial,
            Value::Assignment(Assignment { section: "C.1".into(), slot: "T".into(), room: Some("Lab".into()) }),
        );
        assert!(prepare(&partial, &BTreeSet::from(["C.1"])).is_err());
    }
    put(&mut records, Value::Slot(Slot { name: "T".into(), days: 2, start: 550, duration: 30 }));
    assert!(
        matches!(prepare(&records,&BTreeSet::new()),Err(CommitError::Invalid(detail)) if detail.contains("contained meeting"))
    );
}

#[test]
fn matching_filters_memberships_before_deduplicating_shared_meetings() {
    let mut records = placed();
    put(&mut records, Value::Section(section("D")));
    put(
        &mut records,
        Value::SectionMeeting(SectionMeeting {
            code: "D.2".into(),
            meeting: "B.1".into(),
            reason: "Shared lecture".into(),
            ..Default::default()
        }),
    );
    let exclude = |records: &mut Records, key: &str| {
        put(
            records,
            Value::SectionMeeting(SectionMeeting {
                code: key.into(),
                meeting: key.into(),
                participates_in_matching: Some(false),
                reason: "Independent time".into(),
                ..Default::default()
            }),
        );
    };
    let omitted = |records: &Records, targets: &[&str]| {
        let mut records = records.clone();
        put(
            &mut records,
            Value::AntiConflict(AntiConflict {
                section: "A.1".into(),
                sections: targets.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            }),
        );
        let published = prepare(&records, &BTreeSet::new()).unwrap();
        SolverSnapshot::decode(published.snapshot().clone()).unwrap().invalid_assignments
    };
    exclude(&mut records, "B.1");
    assert_eq!(omitted(&records, &["B.1", "C"]), BTreeSet::from(["A.1".into()]));
    assert!(omitted(&records, &["B.1", "D.2", "C"]).is_empty());
    let mut excluded_source = records.clone();
    exclude(&mut excluded_source, "A.1");
    assert!(omitted(&excluded_source, &["C"]).is_empty());
    exclude(&mut records, "C.1");
    assert!(omitted(&records, &["C"]).is_empty());
}

#[test]
fn reported_locations_do_not_displace_reservations_in_either_order() {
    for display in ["A.1", "B.1"] {
        let mut records = placed();
        put(&mut records, Value::Room(Room { name: "Lab".into(), ..Default::default() }));
        for key in ["A.1", "B.1"] {
            put(
                &mut records,
                Value::Meeting(Meeting {
                    code: key.into(),
                    rooms: vec!["Lab".into()],
                    slots: vec!["MW".into()],
                    requires_room: true,
                    display_only: key == display,
                    reason: "Reported location".into(),
                    ..Default::default()
                }),
            );
            put(
                &mut records,
                Value::Assignment(Assignment { section: key.into(), slot: "MW".into(), room: Some("Lab".into()) }),
            );
        }
        let published = prepare(&records, &BTreeSet::from(["A.1", "B.1"])).unwrap();
        let source = SolverSnapshot::decode(published.snapshot().clone()).unwrap();
        assert_eq!(source.schedule().unwrap().score.unplaced(), 0);
        assert!(!source.input.room_exclusive(0, 0, 1));
        put(&mut records, Value::Assignment(Assignment { section: display.into(), slot: "MW".into(), room: None }));
        assert!(prepare(&records, &BTreeSet::from([display])).is_err());
    }
}
