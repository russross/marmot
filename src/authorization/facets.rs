//! Facet selection for canonical scheduling records.
use super::Action::{self, *};
use crate::wire::record::Value;

/// Return each facet touched by a replacement. Creates and removals cover all
/// facets of their record. Identity and linked effects are checked separately.
pub fn changed_facets(before: Option<&Value>, after: Option<&Value>) -> Vec<Action> {
    let mut actions = Vec::new();
    match (before, after) {
        (Some(a), Some(b)) if a == b => {}
        (Some(Value::Room(a)), Some(Value::Room(b))) => {
            if (&a.name, &a.building, a.capacity) != (&b.name, &b.building, b.capacity) {
                actions.push(Room);
            }
            if a.departments != b.departments {
                actions.push(AllocateRoom);
            }
        }
        (Some(Value::Faculty(a)), Some(Value::Faculty(b))) => {
            if a.phone != b.phone || a.planned != b.planned {
                actions.push(FacultyProfile);
            }
            if (&a.name, &a.employee_number, &a.first_name, &a.middle_initial, &a.last_name, &a.position)
                != (&b.name, &b.employee_number, &b.first_name, &b.middle_initial, &b.last_name, &b.position)
            {
                actions.push(FacultyIdentity);
            }
            if a.department != b.department {
                actions.push(FacultyAffiliation);
            }
            if (a.minimum_workload_credits, a.maximum_workload_credits)
                != (b.minimum_workload_credits, b.maximum_workload_credits)
                || a.releases != b.releases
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
            if a.enrollment_term != b.enrollment_term
                || a.historical_enrollment != b.historical_enrollment
                || (&a.code, &a.course, a.seats_capacity, a.waitlist_capacity, &a.campus)
                    != (&b.code, &b.course, b.seats_capacity, b.waitlist_capacity, &b.campus)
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
            if a.allocations != b.allocations {
                actions.push(EditAllocation);
            }
            if a.faculty != b.faculty {
                actions.push(SectionRoster);
            }
        }
        (Some(Value::SectionMeeting(a)), Some(Value::SectionMeeting(b))) => {
            if (&a.rooms, &a.room_tags) != (&b.rooms, &b.room_tags) {
                actions.push(SectionRoomOptions);
            }
            if (&a.slots, &a.slot_tags) != (&b.slots, &b.slot_tags) {
                actions.push(SectionTimeOptions);
            }
            if a.counts_toward_contact != b.counts_toward_contact {
                actions.push(SectionDelivery);
            }
            if a.attending_faculty != b.attending_faculty {
                actions.push(SectionRoster);
            }
            if a.contained != b.contained
                || (&a.meeting, a.within_section, a.participates_in_curriculum, a.participates_in_matching, &a.reason)
                    != (
                        &b.meeting,
                        b.within_section,
                        b.participates_in_curriculum,
                        b.participates_in_matching,
                        &b.reason,
                    )
            {
                actions.push(SectionListings);
            }
        }
        (Some(Value::Meeting(a)), Some(Value::Meeting(b))) => {
            if (a.contact_hours, &a.schedule_type) != (b.contact_hours, &b.schedule_type) {
                actions.push(SectionDelivery);
            }
            if (&a.additional_faculty, &a.effects, &a.overlaps) != (&b.additional_faculty, &b.effects, &b.overlaps) {
                actions.push(SectionRoster);
            }
            if (&a.rooms, &a.room_tags, a.requires_room, a.display_only, &a.room_exceptions)
                != (&b.rooms, &b.room_tags, b.requires_room, b.display_only, &b.room_exceptions)
            {
                actions.push(SectionRoomOptions);
            }
            if (&a.slots, &a.slot_tags) != (&b.slots, &b.slot_tags) {
                actions.push(SectionTimeOptions);
            }
            if a.manager != b.manager {
                actions.push(HandoffMeeting);
            }
            if a.cross_listed != b.cross_listed
                || (&a.overlaps, &a.room_exceptions, &a.reason) != (&b.overlaps, &b.room_exceptions, &b.reason)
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
            if a.planned != b.planned
                || a.requested_sections != b.requested_sections
                || a.faculty_pool != b.faculty_pool
                || (a.section_count_override, &a.rotations, &a.rotation_details, a.rotation_hiatus)
                    != (b.section_count_override, &b.rotations, &b.rotation_details, b.rotation_hiatus)
            {
                actions.push(CourseOfferingPlan);
            }
        }
        (Some(Value::ConflictGroup(a)), Some(Value::ConflictGroup(b))) => {
            if a.priority != b.priority {
                actions.push(ConflictPriority);
            }
            if (&a.courses, &a.sections, &a.includes) != (&b.courses, &b.sections, &b.includes) {
                actions.push(ProgramRequirements);
            }
            if (&a.name, &a.department, &a.program, &a.description, a.reduction)
                != (&b.name, &b.department, &b.program, &b.description, b.reduction)
            {
                actions.push(CurriculumRule);
            }
        }
        (Some(Value::StudentGroup(a)), Some(Value::StudentGroup(b))) => {
            if a.priority != b.priority {
                actions.push(ConflictPriority);
            }
            if a.requirements != b.requirements {
                actions.push(ProgramRequirements);
            }
            if (&a.name, &a.department, &a.program, &a.description, a.enabled, a.headcount)
                != (&b.name, &b.department, &b.program, &b.description, b.enabled, b.headcount)
            {
                actions.push(CurriculumRule);
            }
        }
        (before, after) => {
            for member in before.into_iter().chain(after) {
                if let Value::SectionMeeting(m) = member {
                    if !m.rooms.is_empty() || !m.room_tags.is_empty() {
                        actions.push(SectionRoomOptions);
                    }
                    if !m.slots.is_empty() || !m.slot_tags.is_empty() {
                        actions.push(SectionTimeOptions);
                    }
                }
            }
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
        Value::Room(room) if !room.departments.is_empty() => &[Room, AllocateRoom],
        Value::Room(_) => &[Room],
        Value::Slot(_) => &[Slot],
        Value::RoomTag(_) => &[RoomGroup],
        Value::SlotTag(_) => &[SlotGroup],
        Value::Course(_) => &[CourseCatalog, CourseOwnership, CourseOfferingPlan],
        Value::Faculty(_) => &[FacultyProfile, FacultyIdentity, FacultyAffiliation, FacultyWorkload],
        Value::Availability(_) => &[FacultyAvailability, FacultyHardExclusions],
        Value::Preferences(_) => &[FacultyPreferences],
        Value::Meeting(_) => &[SectionRoomOptions, SectionTimeOptions, SectionDelivery, SectionRoster, SectionListings],
        Value::SectionMeeting(_) => &[SectionRoster, SectionDelivery, SectionListings],
        Value::Section(_) => &[SectionRegistration, SectionDelivery, SectionRoster, SectionListings],
        Value::ConflictGroup(_) | Value::StudentGroup(_) | Value::AntiConflict(_) => &[CurriculumRule],
        Value::Assignment(_) | Value::Placement(_) => &[Placement],
        Value::PreparedMeeting(_)
        | Value::PreparedJoin(_)
        | Value::SectionConflict(_)
        | Value::Diagnostic(_)
        | Value::PlacementScore(_)
        | Value::SolveMetadata(_)
        | Value::PreferenceReport(_)
        | Value::SubmissionHistory(_)
        | Value::Authorization(_) => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::FacultyAvailability as Availability;
    use crate::wire::{
        AvailabilityWindow, Course, Faculty, FacultyOverlap, FacultyRoster, Meeting, Section, SectionMeeting,
    };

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
        let meeting = Meeting { code: "CS 1000-01.2".into(), ..Default::default() };
        let before = Value::Meeting(meeting.clone());
        let excluded = Value::Meeting(Meeting {
            overlaps: vec![FacultyOverlap {
                faculty: "Ada".into(),
                other: "CS 1000-02.1".into(),
                reason: "Exception".into(),
            }],
            ..meeting
        });
        assert_eq!(changed_facets(Some(&before), Some(&excluded)), [SectionRoster, SectionListings]);
        let before = Value::SectionMeeting(SectionMeeting::default());
        let supplemental = Value::SectionMeeting(SectionMeeting {
            attending_faculty: Some(FacultyRoster::default()),
            counts_toward_contact: Some(false),
            participates_in_curriculum: Some(true),
            ..Default::default()
        });
        assert_eq!(
            changed_facets(Some(&before), Some(&supplemental)),
            [SectionDelivery, SectionRoster, SectionListings]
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
        let updated = Section { faculty: vec!["Alice".into()], ..section.clone() };
        assert_eq!(changed_facets(Some(&Value::Section(section)), Some(&Value::Section(updated))), [SectionRoster]);
    }
}
