//! Facet selection for canonical scheduling records.
use super::Action::{self, *};
use crate::wire::record::Value;

/// Return each facet touched by a replacement. Creates and removals cover all
/// facets of their record. Identity and linked effects are checked separately.
pub fn changed_facets(before: Option<&Value>, after: Option<&Value>) -> Vec<Action> {
    let mut actions = Vec::new();
    match (before, after) {
        (Some(a), Some(b)) if a == b => {}
        (Some(Value::Faculty(a)), Some(Value::Faculty(b))) => {
            if a.phone != b.phone {
                actions.push(FacultyProfile);
            }
            if (a.name.as_str(), &a.employee_number) != (b.name.as_str(), &b.employee_number) {
                actions.push(FacultyIdentity);
            }
            if a.department != b.department {
                actions.push(FacultyAffiliation);
            }
            if (a.minimum_workload_credits, a.maximum_workload_credits)
                != (b.minimum_workload_credits, b.maximum_workload_credits)
            {
                actions.push(FacultyWorkload);
            }
        }
        (Some(Value::Availability(a)), Some(Value::Availability(b))) => {
            if a.windows != b.windows {
                actions.push(FacultyAvailability);
            }
            if a.blocked_slots != b.blocked_slots {
                actions.push(FacultyHardExclusions);
            }
        }
        (Some(Value::Section(a)), Some(Value::Section(b))) => {
            if (&a.code, &a.course, &a.department, a.seats_capacity, a.waitlist_capacity, &a.campus)
                != (&b.code, &b.course, &b.department, b.seats_capacity, b.waitlist_capacity, &b.campus)
            {
                actions.push(SectionRegistration);
            }
            if (
                a.unscheduled,
                a.credit_hours,
                a.workload_credits,
                a.contact_hours,
                &a.schedule_type,
                &a.enrollment_classification,
                &a.delivery_method,
            ) != (
                b.unscheduled,
                b.credit_hours,
                b.workload_credits,
                b.contact_hours,
                &b.schedule_type,
                &b.enrollment_classification,
                &b.delivery_method,
            ) {
                actions.push(SectionDelivery);
            }
            if a.counts_toward_contact != b.counts_toward_contact && !actions.contains(&SectionDelivery) {
                actions.push(SectionDelivery);
            }
            if a.faculty != b.faculty || a.attending_faculty != b.attending_faculty || a.overlaps != b.overlaps {
                actions.push(SectionRoster);
            }
            if (&a.rooms, &a.room_tags, a.requires_room) != (&b.rooms, &b.room_tags, b.requires_room) {
                actions.push(SectionRoomOptions);
            }
            if (&a.slots, &a.slot_tags) != (&b.slots, &b.slot_tags) {
                actions.push(SectionTimeOptions);
            }
            if (&a.primary_section, &a.meeting_of, &a.shared_from, a.participates_in_curriculum, &a.overlaps)
                != (&b.primary_section, &b.meeting_of, &b.shared_from, b.participates_in_curriculum, &b.overlaps)
            {
                actions.push(SectionListings);
            }
        }
        (Some(Value::Course(a)), Some(Value::Course(b))) => {
            if (&a.code, &a.title, &a.prerequisites, &a.corequisites, a.minimum_credits, a.maximum_credits)
                != (&b.code, &b.title, &b.prerequisites, &b.corequisites, b.minimum_credits, b.maximum_credits)
                || (
                    &a.short_title,
                    &a.description,
                    a.workload_credits,
                    a.minimum_contact_hours,
                    a.maximum_contact_hours,
                    &a.schedule_type,
                    &a.enrollment_classification,
                    &a.delivery_method,
                    a.required_course,
                ) != (
                    &b.short_title,
                    &b.description,
                    b.workload_credits,
                    b.minimum_contact_hours,
                    b.maximum_contact_hours,
                    &b.schedule_type,
                    &b.enrollment_classification,
                    &b.delivery_method,
                    b.required_course,
                )
            {
                actions.push(CourseCatalog);
            }
            if a.department != b.department {
                actions.push(CourseOwnership);
            }
            if (a.section_count_override, &a.rotations, &a.rotation_details, a.rotation_hiatus)
                != (b.section_count_override, &b.rotations, &b.rotation_details, b.rotation_hiatus)
            {
                actions.push(CourseOfferingPlan);
            }
        }
        (before, after) => {
            actions.extend(before.into_iter().flat_map(facets).copied());
            for action in after.into_iter().flat_map(facets).copied() {
                if !actions.contains(&action) {
                    actions.push(action);
                }
            }
        }
    }
    actions
}

fn facets(value: &Value) -> &'static [Action] {
    match value {
        Value::Term(_) => &[Calendar],
        Value::Department(_) => &[Department],
        Value::Program(_) => &[ProgramProfile],
        Value::Building(_) => &[Building],
        Value::Room(_) => &[Room],
        Value::Slot(_) => &[Slot],
        Value::RoomTag(_) => &[RoomGroup],
        Value::SlotTag(_) => &[SlotGroup],
        Value::Course(_) => &[CourseCatalog, CourseOwnership, CourseOfferingPlan],
        Value::Faculty(_) => &[FacultyProfile, FacultyIdentity, FacultyAffiliation, FacultyWorkload],
        Value::Availability(_) => &[FacultyAvailability, FacultyHardExclusions],
        Value::Preferences(_) => &[FacultyPreferences],
        Value::Section(_) => &[
            SectionRegistration,
            SectionDelivery,
            SectionRoster,
            SectionRoomOptions,
            SectionTimeOptions,
            SectionListings,
        ],
        Value::ConflictGroup(_) | Value::AntiConflict(_) => &[CurriculumRule],
        Value::Assignment(_) | Value::Placement(_) => &[Placement],
        Value::SectionConflict(_)
        | Value::Diagnostic(_)
        | Value::PlacementScore(_)
        | Value::SolveMetadata(_)
        | Value::PreferenceReport(_)
        | Value::Authorization(_) => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::FacultyAvailability as Availability;
    use crate::wire::{AvailabilityWindow, Course, Faculty, FacultyOverlap, FacultyRoster, Section};

    #[test]
    fn catalog_and_offering_changes_request_each_facet_once() {
        let course = Course { code: "CS 1000".into(), department: "CS".into(), ..Default::default() };
        let before = Value::Course(course.clone());
        let after = Value::Course(Course {
            title: "New title".into(),
            minimum_contact_hours: Some(2.0),
            department: "Math".into(),
            rotation_hiatus: Some(true),
            ..course
        });
        assert_eq!(changed_facets(Some(&before), Some(&after)), [CourseCatalog, CourseOwnership, CourseOfferingPlan]);
        assert!(changed_facets(Some(&after), Some(&after)).is_empty());
        assert_eq!(changed_facets(Some(&after), None), facets(&after));
    }

    #[test]
    fn availability_windows_and_exclusions_are_independent() {
        let mut availability = Availability { faculty: "Ada".into(), ..Default::default() };
        let original = Value::Availability(availability.clone());
        availability.windows.push(AvailabilityWindow { days: 3, start: 540, end: 600 });
        let windows = Value::Availability(availability.clone());
        availability.blocked_slots.push("T0900".into());
        let blocked = Value::Availability(availability);
        assert_eq!(changed_facets(Some(&original), Some(&windows)), [FacultyAvailability]);
        assert_eq!(changed_facets(Some(&windows), Some(&blocked)), [FacultyHardExclusions]);
        assert_eq!(changed_facets(Some(&blocked), Some(&original)), [FacultyAvailability, FacultyHardExclusions]);
    }

    #[test]
    fn meeting_overrides_cover_roster_listings_and_contact_decisions() {
        let meeting =
            Section { code: "CS 1000-01.2".into(), meeting_of: Some("CS 1000-01".into()), ..Default::default() };
        let before = Value::Section(meeting.clone());
        let excluded = Value::Section(Section {
            overlaps: vec![FacultyOverlap {
                faculty: "Ada".into(),
                other: "CS 1000-02".into(),
                reason: "Exception".into(),
            }],
            ..meeting.clone()
        });
        assert_eq!(changed_facets(Some(&before), Some(&excluded)), [SectionRoster, SectionListings]);
        let supplemental = Value::Section(Section {
            attending_faculty: Some(FacultyRoster::default()),
            contact_hours: Some(1.0),
            counts_toward_contact: Some(false),
            participates_in_curriculum: Some(true),
            slot_tags: vec!["Core".into()],
            ..meeting
        });
        assert_eq!(
            changed_facets(Some(&before), Some(&supplemental)),
            [SectionDelivery, SectionRoster, SectionTimeOptions, SectionListings]
        );
    }

    #[test]
    fn replacements_check_every_changed_facet() {
        let faculty = Faculty { name: "Alice".into(), department: "Computing".into(), ..Default::default() };
        let updated = Faculty { phone: Some("123".into()), minimum_workload_credits: Some(8.0), ..faculty.clone() };
        let before = Value::Faculty(faculty);
        let after = Value::Faculty(updated);
        assert_eq!(changed_facets(Some(&before), Some(&after)), [FacultyProfile, FacultyWorkload]);
        assert_eq!(changed_facets(None, Some(&after)), facets(&after));

        let section = Section { code: "CS 1010-01".into(), ..Default::default() };
        let updated = Section {
            faculty: vec!["Alice".into()],
            room_tags: vec!["Labs".into()],
            primary_section: Some("CS 1010-02".into()),
            ..section.clone()
        };
        assert_eq!(
            changed_facets(Some(&Value::Section(section)), Some(&Value::Section(updated))),
            [SectionRoster, SectionRoomOptions, SectionListings]
        );
    }
}
