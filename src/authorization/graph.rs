//! Map verified record identities to Cedar types and immediate ownership edges.
use super::Action;
use super::{Resource, uid};
use crate::wire::record::Value;
use crate::wire::{Meeting, SectionMeeting};
use cedar_policy::{Entity, EntityUid, RestrictedExpression};
use std::collections::{BTreeMap, BTreeSet};

// The record prefix, schema type and immediate parent type are kept together.
// Records without a stable domain type (administrative controls) use Resource.
pub(super) const TYPES: &[(&str, &str, &str)] = &[
    ("course", "Course", "Department"),
    ("section", "Section", "Course"),
    ("faculty", "Faculty", "Department"),
    ("availability", "Availability", "Faculty"),
    ("preferences", "Preferences", "Faculty"),
    ("meeting", "ScheduleOptions", "Section"),
    ("section_meeting", "Participation", "Meeting"),
    ("assignment", "Placement", "Meeting,MeetingJoin"),
    ("program", "Program", "Department"),
    ("anti_conflict", "AntiConflict", "Program"),
    ("conflict_group", "ConflictGroup", "Program"),
    ("student_group", "StudentGroup", "Program"),
    ("room", "Room", "Building"),
    ("building", "Building", "Term"),
    ("room_tag", "RoomTag", "Term"),
    ("slot", "TimeSlot", "Term"),
    ("slot_tag", "TimeSlotTag", "Term"),
];

pub(super) fn identity(key: &str) -> (&'static str, &str) {
    if let Some(name) = key.strip_prefix("teaching/") {
        return ("TeachingAssignment", name);
    }
    if let Some((prefix, name)) = key.split_once('/')
        && let Some((_, kind, _)) = TYPES.iter().find(|(p, _, _)| *p == prefix)
    {
        return (kind, name);
    }
    ("Resource", key)
}

pub(super) fn target(key: &str) -> EntityUid {
    let (kind, name) = identity(key);
    uid(kind, name)
}

pub(super) fn parent(resource: Resource<'_>, values: &BTreeMap<String, Value>) -> Option<EntityUid> {
    let (prefix, name) = resource.key.split_once('/')?;
    match prefix {
        "availability" | "preferences" => Some(uid("Faculty", name)),
        "meeting" => Some(uid("Section", name.rsplit_once('.')?.0)),
        "section_meeting" => match values.get(resource.key)? {
            Value::SectionMeeting(member) => Some(member_uid(member)),
            _ => None,
        },
        _ => match values.get(resource.key)? {
            Value::Section(s) => Some(uid("Course", &s.course)),
            Value::Room(r) => Some(uid("Building", &r.building)),
            Value::AntiConflict(r) => Some(uid("Program", &r.program)),
            Value::ConflictGroup(r) => Some(uid("Program", &r.program)),
            Value::StudentGroup(r) => Some(uid("Program", &r.program)),
            _ => None,
        },
    }
}

fn member_uid(member: &SectionMeeting) -> EntityUid {
    uid("Meeting", member.meeting_id.as_deref().unwrap_or(&member.code))
}
fn join_uid(physical: &Meeting) -> EntityUid {
    uid("MeetingJoin", physical.join_id.as_deref().unwrap_or(&physical.code))
}

pub(super) fn authored_schema(kind: &str) -> &'static str {
    match kind {
        "Course" => ", prerequisites?: Set<Course>, corequisites?: Set<Course>, facultyPool?: Set<Faculty>",
        "Section" => ", course?: Course, teaching?: Set<TeachingAssignment>",
        "Placement" => ", room?: Room, slot?: TimeSlot",
        "Room" => ", building?: Building, allocatedDepartments?: Set<Department>",
        "RoomTag" => ", rooms?: Set<Room>",
        "TimeSlotTag" => ", slots?: Set<TimeSlot>",
        "Availability" => ", blockedSlots?: Set<TimeSlot>",
        "ScheduleOptions" => {
            ", rooms?: Set<Room>, slots?: Set<TimeSlot>, roomTags?: Set<RoomTag>, slotTags?: Set<TimeSlotTag>"
        }
        "Participation" => {
            ", rooms?: Set<Room>, slots?: Set<TimeSlot>, roomTags?: Set<RoomTag>, slotTags?: Set<TimeSlotTag>, curriculum?: Bool, matching?: Bool, contact?: Bool"
        }
        "AntiConflict" | "ConflictGroup" | "StudentGroup" => {
            ", program?: Program, courses?: Set<Course>, selectors?: Set<String>, sourceSelector?: String, includedGroups?: Set<ConflictGroup>"
        }
        _ => "",
    }
}

pub(super) fn authored_attributes(value: Option<&Value>) -> Vec<(String, RestrictedExpression)> {
    fn one(name: &str, kind: &str, key: &str) -> (String, RestrictedExpression) {
        (name.into(), RestrictedExpression::new_entity_uid(uid(kind, key)))
    }
    fn many<'a>(name: &str, kind: &str, keys: impl IntoIterator<Item = &'a String>) -> (String, RestrictedExpression) {
        (
            name.into(),
            RestrictedExpression::new_set(
                keys.into_iter().map(|key| RestrictedExpression::new_entity_uid(uid(kind, key))),
            ),
        )
    }
    let options = |rooms: &[String], slots: &[String], room_tags: &[String], slot_tags: &[String]| {
        vec![
            many("rooms", "Room", rooms),
            many("slots", "TimeSlot", slots),
            many("roomTags", "RoomTag", room_tags),
            many("slotTags", "TimeSlotTag", slot_tags),
        ]
    };
    match value {
        Some(Value::Course(c)) => vec![
            many("prerequisites", "Course", &c.prerequisites),
            many("corequisites", "Course", &c.corequisites),
            many("facultyPool", "Faculty", &c.faculty_pool),
        ],
        Some(Value::Section(s)) => vec![
            one("course", "Course", &s.course),
            (
                "teaching".into(),
                RestrictedExpression::new_set(s.faculty.iter().map(|name| {
                    RestrictedExpression::new_entity_uid(uid("TeachingAssignment", &format!("{}\0{name}", s.code)))
                })),
            ),
        ],
        Some(Value::Assignment(a)) => {
            let mut attrs = vec![one("slot", "TimeSlot", &a.slot)];
            if let Some(room) = &a.room {
                attrs.push(one("room", "Room", room));
            }
            attrs
        }
        Some(Value::Room(r)) => {
            vec![one("building", "Building", &r.building), many("allocatedDepartments", "Department", &r.departments)]
        }
        Some(Value::RoomTag(t)) => vec![many("rooms", "Room", &t.rooms)],
        Some(Value::SlotTag(t)) => vec![many("slots", "TimeSlot", &t.slots)],
        Some(Value::Availability(a)) => vec![many("blockedSlots", "TimeSlot", &a.blocked_slots)],
        Some(Value::Meeting(m)) => options(&m.rooms, &m.slots, &m.room_tags, &m.slot_tags),
        Some(Value::SectionMeeting(m)) => {
            let mut attrs = options(&m.rooms, &m.slots, &m.room_tags, &m.slot_tags);
            for (name, value) in [
                ("curriculum", m.participates_in_curriculum),
                ("matching", m.participates_in_matching),
                ("contact", m.counts_toward_contact),
            ] {
                attrs.push((name.into(), RestrictedExpression::new_bool(value.unwrap_or(true))));
            }
            attrs
        }
        Some(Value::AntiConflict(r)) => vec![
            one("program", "Program", &r.program),
            many("courses", "Course", &r.courses),
            ("sourceSelector".into(), RestrictedExpression::new_string(r.section.clone())),
            (
                "selectors".into(),
                RestrictedExpression::new_set(r.sections.iter().cloned().map(RestrictedExpression::new_string)),
            ),
        ],
        Some(Value::ConflictGroup(g)) => vec![
            one("program", "Program", &g.program),
            many("courses", "Course", &g.courses),
            (
                "selectors".into(),
                RestrictedExpression::new_set(g.sections.iter().cloned().map(RestrictedExpression::new_string)),
            ),
            (
                "includedGroups".into(),
                RestrictedExpression::new_set(g.includes.iter().map(|name| {
                    RestrictedExpression::new_entity_uid(uid(
                        "ConflictGroup",
                        &format!("{}\0{}\0{name}", g.department, g.program),
                    ))
                })),
            ),
        ],
        Some(Value::StudentGroup(g)) => vec![
            one("program", "Program", &g.program),
            many("courses", "Course", g.requirements.iter().flat_map(|r| &r.courses)),
        ],
        _ => Vec::new(),
    }
}

pub(super) fn activities(
    values: &BTreeMap<String, Value>,
    entities: &mut Vec<Entity>,
) -> Result<BTreeMap<String, EntityUid>, String> {
    let mut placements = BTreeMap::new();
    let mut groups = BTreeMap::<&str, Vec<&SectionMeeting>>::new();
    for value in values.values() {
        if let Value::SectionMeeting(member) = value {
            groups.entry(&member.meeting).or_default().push(member);
        }
    }
    for (code, members) in groups {
        let Some(Value::Meeting(physical)) = values.get(&format!("meeting/{code}")) else {
            return Err(format!("missing activity {code}"));
        };
        let joined = members.len() > 1;
        placements
            .insert(format!("assignment/{code}"), if joined { join_uid(physical) } else { member_uid(members[0]) });
        let mut departments = BTreeSet::new();
        for member in &members {
            let (listing, _) = member.code.rsplit_once('.').ok_or("missing meeting number")?;
            let section = uid("Section", listing);
            let Some(Value::Section(s)) = values.get(&format!("section/{listing}")) else {
                return Err("missing member section".into());
            };
            let Some(Value::Course(c)) = values.get(&format!("course/{}", s.course)) else {
                return Err("missing member course".into());
            };
            departments.insert(c.department.as_str());
            let mut attributes = BTreeMap::from([
                ("section".to_owned(), RestrictedExpression::new_entity_uid(section.clone())),
                (
                    "options".to_owned(),
                    RestrictedExpression::new_entity_uid(target(&format!("section_meeting/{}", member.code))),
                ),
                (
                    "attendance".to_owned(),
                    RestrictedExpression::new_set(
                        member
                            .attending_faculty
                            .as_ref()
                            .map_or(&s.faculty, |roster| &roster.names)
                            .iter()
                            .map(|name| RestrictedExpression::new_entity_uid(uid("Faculty", name))),
                    ),
                ),
            ]);
            if joined {
                attributes.insert("join".into(), RestrictedExpression::new_entity_uid(join_uid(physical)));
            }
            entities.push(
                Entity::new(member_uid(member), attributes.into_iter().collect(), [section].into())
                    .map_err(|e| e.to_string())?,
            );
        }
        if joined {
            let manager = physical
                .manager
                .as_deref()
                .or_else(|| (departments.len() == 1).then(|| *departments.first().unwrap()))
                .ok_or("missing join manager")?;
            let mut attributes = BTreeMap::from([
                ("manager".into(), RestrictedExpression::new_entity_uid(uid("Department", manager))),
                (
                    "members".into(),
                    RestrictedExpression::new_set(
                        members.iter().map(|m| RestrictedExpression::new_entity_uid(member_uid(m))),
                    ),
                ),
                (
                    "departments".into(),
                    RestrictedExpression::new_set(
                        departments.iter().map(|name| RestrictedExpression::new_entity_uid(uid("Department", name))),
                    ),
                ),
                ("crossListed".into(), RestrictedExpression::new_bool(physical.cross_listed)),
                (
                    "reasons".into(),
                    RestrictedExpression::new_set(
                        members
                            .iter()
                            .filter(|member| !member.reason.is_empty())
                            .map(|member| RestrictedExpression::new_string(member.reason.clone())),
                    ),
                ),
                ("schedule".into(), RestrictedExpression::new_entity_uid(target(&format!("meeting/{code}")))),
            ]);
            if let Some(member) = members.iter().find(|m| m.contained) {
                attributes.insert("contained".into(), RestrictedExpression::new_entity_uid(member_uid(member)));
            }
            entities.push(
                Entity::new(
                    join_uid(physical),
                    attributes.into_iter().collect(),
                    members.into_iter().map(member_uid).collect(),
                )
                .map_err(|e| e.to_string())?,
            );
        }
    }
    Ok(placements)
}

// Resource also covers administrative scope checks before a record exists.
pub(super) fn targets(action: Action) -> &'static str {
    match action {
        Action::Calendar
        | Action::Department
        | Action::AppointPeerEditor
        | Action::AppointPreferenceEditor
        | Action::ManageFacultyEditing
        | Action::SubmitDepartment
        | Action::ReopenDepartment
        | Action::ChangeOwnPassword
        | Action::AdministerPassword => "Resource",
        Action::ProgramProfile => "Resource,Program",
        Action::CurriculumRule | Action::ProgramRequirements | Action::ConflictPriority => {
            "Resource,Program,StudentGroup,ConflictGroup,AntiConflict"
        }
        Action::Building => "Resource,Building",
        Action::Room
        | Action::SpecifyRoom
        | Action::AllocateRoom
        | Action::OverrideRoomAllocation
        | Action::PlaceInRoom => "Resource,Room",
        Action::Slot => "Resource,TimeSlot",
        Action::RoomGroup => "Resource,RoomTag",
        Action::SlotGroup => "Resource,TimeSlotTag",
        Action::CourseCatalog | Action::CourseOwnership | Action::CourseOfferingPlan => "Resource,Course",
        Action::FacultyProfile | Action::FacultyIdentity | Action::FacultyAffiliation | Action::FacultyWorkload => {
            "Resource,Faculty"
        }
        Action::RemoveInstructor | Action::EditAllocation => "Resource,Faculty,TeachingAssignment",
        Action::FacultyAvailability | Action::FacultyHardExclusions => "Resource,Availability",
        Action::FacultyPreferences => "Resource,Preferences,Placement,Faculty",
        Action::SectionRegistration => "Resource,Section",
        Action::SectionDelivery | Action::SectionRoster | Action::SectionListings => {
            "Resource,Section,Participation,ScheduleOptions"
        }
        Action::SectionRoomOptions | Action::SectionTimeOptions => "Resource,Section,ScheduleOptions,Participation",
        Action::SupplementalInstruction
        | Action::SharedMeeting
        | Action::ConcurrentTeaching
        | Action::ContainedMeeting => "Resource,ScheduleOptions,Participation",
        Action::ManageMeetingJoin | Action::HandoffMeeting => "ScheduleOptions,Resource",
        Action::Placement => "Resource,Placement",
        Action::PersonalPlacement => "Resource,Placement,Preferences",
        Action::Grant => {
            "Resource,Course,Section,Faculty,Availability,Preferences,ScheduleOptions,Participation,Placement,Program,AntiConflict,ConflictGroup,StudentGroup,Room,Building,RoomTag,TimeSlot,TimeSlotTag"
        }
    }
}
