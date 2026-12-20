//! Natural-key resource identities and their owning scopes.
use super::{GrantScope, Resource};
use crate::transactions::meetings::split_key;
use crate::wire::record::Value;

pub fn record_key(value: &Value) -> Option<String> {
    let (kind, name) = match value {
        Value::Term(_) => return Some("term".into()),
        Value::Placement(_) => return Some("placement".into()),
        Value::Department(value) => ("department", &value.name),
        Value::Program(value) => ("program", &value.name),
        Value::Building(value) => ("building", &value.name),
        Value::Room(value) => ("room", &value.name),
        Value::Slot(value) => ("slot", &value.name),
        Value::RoomTag(value) => ("room_tag", &value.name),
        Value::SlotTag(value) => ("slot_tag", &value.name),
        Value::Course(value) => ("course", &value.code),
        Value::Faculty(value) => ("faculty", &value.name),
        Value::Availability(value) => ("availability", &value.faculty),
        Value::Preferences(value) => ("preferences", &value.faculty),
        Value::Section(value) => ("section", &value.code),
        Value::Meeting(value) => ("meeting", &value.code),
        Value::SectionMeeting(value) => ("section_meeting", &value.code),
        Value::Assignment(value) => ("assignment", &value.section),
        Value::AntiConflict(value) => {
            return Some(format!("anti_conflict/{}\0{}\0{}", value.department, value.program, value.name));
        }
        Value::StudentGroup(value) => {
            return Some(format!("student_group/{}\0{}\0{}", value.department, value.program, value.name));
        }
        Value::ConflictGroup(value) => {
            return Some(format!("conflict_group/{}\0{}\0{}", value.department, value.program, value.name));
        }
        Value::PreparedJoin(_)
        | Value::PreparedMeeting(_)
        | Value::SectionConflict(_)
        | Value::Diagnostic(_)
        | Value::PlacementScore(_)
        | Value::SolveMetadata(_)
        | Value::PreferenceReport(_)
        | Value::SubmissionHistory(_)
        | Value::Authorization(_) => return None,
    };
    Some(format!("{kind}/{name}"))
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RecordResource {
    pub key: String,
    pub department: Option<String>,
    pub manager: Option<String>,
    pub faculty_owner: Option<String>,
    pub instructors: Vec<String>,
}

impl RecordResource {
    pub fn in_term<'a>(&'a self, term: &'a str) -> Resource<'a> {
        Resource {
            key: &self.key,
            term,
            department: self.department.as_deref(),
            manager: self.manager.as_deref(),
            faculty_owner: self.faculty_owner.as_deref(),
            instructors: &self.instructors,
            ..Default::default()
        }
    }
}

/// Project the owner from the same input graph as the record. Resolve both the
/// committed and proposed graphs when a mutation can change ownership.
pub fn record_resource(value: &Value, lookup: impl Fn(&str) -> Option<Value>) -> Result<RecordResource, String> {
    let key = record_key(value).ok_or("prepared records have no editable resource")?;
    let mut faculty_owner = None;
    let mut instructors = Vec::new();
    let department = match value {
        Value::Department(value) => Some(value.name.clone()),
        Value::Faculty(value) => {
            faculty_owner = Some(value.name.clone());
            Some(value.department.clone())
        }
        Value::Course(value) => Some(value.department.clone()),
        Value::Program(value) => Some(value.department.clone()),
        Value::StudentGroup(value) => Some(value.department.clone()),
        Value::ConflictGroup(value) => Some(value.department.clone()),
        Value::Section(value) => {
            instructors = value.faculty.clone();
            Some(course_department(&value.course, &lookup)?)
        }
        Value::Availability(value) => {
            faculty_owner = Some(value.faculty.clone());
            Some(faculty_department(&value.faculty, &lookup)?)
        }
        Value::Preferences(value) => {
            faculty_owner = Some(value.faculty.clone());
            Some(faculty_department(&value.faculty, &lookup)?)
        }
        Value::Meeting(_) | Value::SectionMeeting(_) => {
            let code = match value {
                Value::Meeting(m) => &m.code,
                Value::SectionMeeting(link) => &link.code,
                _ => unreachable!(),
            };
            let (owner, _) = split_key(code).map_err(|_| "invalid meeting key")?;
            let section = section_reference(owner, false, &lookup)?;
            instructors = section.faculty;
            Some(course_department(&section.course, &lookup)?)
        }
        Value::Assignment(value) => {
            let section = section_reference(&value.section, true, &lookup)?;
            instructors = section.faculty;
            Some(course_department(&section.course, &lookup)?)
        }
        Value::AntiConflict(value) => Some(value.department.clone()),
        _ => None,
    };
    let manager = match value {
        Value::Meeting(m) => manager_for(&m.code, &lookup).or_else(|| m.manager.clone()),
        Value::SectionMeeting(m) => manager_for(&m.code, &lookup),
        Value::Assignment(a) => manager_for(&a.section, &lookup),
        _ => None,
    };
    Ok(RecordResource { key, department, manager, faculty_owner, instructors })
}

fn manager_for(code: &str, lookup: &impl Fn(&str) -> Option<Value>) -> Option<String> {
    let Some(Value::SectionMeeting(member)) = lookup(&format!("section_meeting/{code}")) else {
        return None;
    };
    match lookup(&format!("meeting/{}", member.meeting)) {
        Some(Value::Meeting(m)) => m.manager,
        _ => None,
    }
}

/// Resolve a policy target from a verified scheduling graph.
pub fn scope_resource(scope: &GrantScope, lookup: impl Fn(&str) -> Option<Value>) -> Result<RecordResource, String> {
    match scope {
        GrantScope::Program { name, department, .. } => {
            let key = format!("program/{name}");
            if !matches!(lookup(&key), Some(Value::Program(_))) {
                return Err("unknown program".into());
            }
            if let Some(d) = department
                && !matches!(lookup(&format!("department/{d}")), Some(Value::Department(_)))
            {
                return Err("unknown department".into());
            }
            Ok(RecordResource { key, department: department.clone(), ..Default::default() })
        }
        GrantScope::Term => Ok(RecordResource { key: "term".into(), ..Default::default() }),
        GrantScope::Department(department) => {
            let key = format!("department/{department}");
            if !matches!(lookup(&key), Some(Value::Department(_))) {
                return Err("unknown department".into());
            }
            Ok(RecordResource { key, department: Some(department.clone()), ..Default::default() })
        }
        GrantScope::Resource(key) | GrantScope::DepartmentResource { resource: key, .. } => {
            if let Some(code) = key.strip_prefix("assignment/") {
                let section = section_reference(code, true, &lookup)?;
                return Ok(RecordResource {
                    key: key.clone(),
                    department: Some(course_department(&section.course, &lookup)?),
                    manager: manager_for(code, &lookup),
                    instructors: section.faculty,
                    ..Default::default()
                });
            }
            if let Some(value) = lookup(key) {
                return record_resource(&value, lookup);
            }
            for (prefix, owner) in [("preferences/", "faculty/"), ("availability/", "faculty/")] {
                if let Some(name) = key.strip_prefix(prefix)
                    && let Some(value) = lookup(&format!("{owner}{name}"))
                {
                    let resource = record_resource(&value, lookup)?;
                    return Ok(RecordResource { key: key.clone(), ..resource });
                }
            }
            Err("unknown policy resource".into())
        }
    }
}

fn course_department(code: &str, lookup: &impl Fn(&str) -> Option<Value>) -> Result<String, String> {
    match lookup(&format!("course/{code}")) {
        Some(Value::Course(c)) => Ok(c.department),
        _ => Err(format!("unknown course {code}")),
    }
}
fn faculty_department(name: &str, lookup: &impl Fn(&str) -> Option<Value>) -> Result<String, String> {
    match lookup(&format!("faculty/{name}")) {
        Some(Value::Faculty(faculty)) => Ok(faculty.department),
        _ => Err(format!("missing faculty {name}")),
    }
}

fn section_reference(
    code: &str,
    require_activity: bool,
    lookup: &impl Fn(&str) -> Option<Value>,
) -> Result<crate::wire::Section, String> {
    let code = if let Ok((base, _)) = split_key(code) {
        if !matches!(lookup(&format!("section_meeting/{code}")), Some(Value::SectionMeeting(_))) {
            return Err(format!("missing membership {code}"));
        }
        base
    } else if require_activity {
        return Err(format!("expected a numbered meeting for {code}"));
    } else {
        code
    };
    match lookup(&format!("section/{code}")) {
        Some(Value::Section(section)) if !require_activity || !section.unscheduled => Ok(section),
        Some(Value::Section(_)) => Err(format!("section {code} does not own an activity")),
        _ => Err(format!("missing section {code}")),
    }
}

/// Authorize a replacement from committed and proposed record projections.
/// Identity renames check the old key. Ownership transfers also check the new
/// scope. The caller checks linked writes such as changes to primary listings.
pub fn authorize_record_change(
    authorization: &super::Authorization,
    actor: &str,
    college_admin: bool,
    term: &str,
    before: Option<(&Value, &RecordResource)>,
    after: Option<(&Value, &RecordResource)>,
) -> Result<bool, String> {
    let actions = super::changed_facets(before.map(|(value, _)| value), after.map(|(value, _)| value));
    let source = before.map(|(_, resource)| resource);
    let destination = after.map(|(_, resource)| resource);
    for action in actions {
        if let Some(resource) = source
            && !authorization.allows(actor, college_admin, action, resource.in_term(term))?
        {
            return Ok(false);
        }
        if let Some(resource) = destination
            && source.is_none_or(|old| old.department != resource.department)
            && !authorization.allows(actor, college_admin, action, resource.in_term(term))?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Assignment, Course, Faculty, FacultyPreferenceList, FacultyRoster, Section, SectionMeeting};

    #[test]
    fn additional_meeting_placement_authority_uses_the_listing_roster() {
        let lookup = |key: &str| match key {
            "course/CS 1000" => Some(Value::Course(Course { department: "Computing".into(), ..Default::default() })),
            "section/CS 1000-01" => Some(Value::Section(Section {
                code: "CS 1000-01".into(),
                course: "CS 1000".into(),
                faculty: vec!["Ada".into()],
                ..Default::default()
            })),
            "section_meeting/CS 1000-01.2" => Some(Value::SectionMeeting(SectionMeeting {
                code: "CS 1000-01.2".into(),
                meeting: "CS 1000-01.2".into(),
                attending_faculty: Some(FacultyRoster::default()),
                ..Default::default()
            })),
            _ => None,
        };
        let assignment = Value::Assignment(Assignment { section: "CS 1000-01.2".into(), ..Default::default() });
        let resource = record_resource(&assignment, lookup).unwrap();
        let target = scope_resource(&GrantScope::Resource(resource.key.clone()), lookup).unwrap();
        assert_eq!(resource.key, "assignment/CS 1000-01.2");
        assert_eq!(resource.department.as_deref(), Some("Computing"));
        assert_eq!(resource.instructors, ["Ada"]);
        assert_eq!(target.instructors, resource.instructors);
        assert!(record_resource(&assignment, |key| lookup(key).filter(|_| key.ends_with(".2"))).is_err());
    }

    #[test]
    fn transfer_requires_both_departments() {
        use crate::authorization::{Action, Authorization, Binding, Effect, Scope};

        let old = Value::Faculty(Faculty { name: "Alice".into(), department: "Math".into(), ..Default::default() });
        let new =
            Value::Faculty(Faculty { name: "Alice".into(), department: "Computing".into(), ..Default::default() });
        let old_resource = record_resource(&old, |_| None).unwrap();
        let new_resource = record_resource(&new, |_| None).unwrap();
        let math = Binding {
            id: "math-affiliation",
            effect: Effect::Permit,
            actor: "Chair",
            action: Action::FacultyAffiliation,
            scope: Scope::Department("Math"),
        };
        let computing = Binding { id: "computing-affiliation", scope: Scope::Department("Computing"), ..math };
        let proposals = |authorization: &Authorization| {
            authorize_record_change(
                authorization,
                "Chair",
                false,
                "Fall 2027",
                Some((&old, &old_resource)),
                Some((&new, &new_resource)),
            )
            .unwrap()
        };
        assert!(!proposals(&Authorization::new([math]).unwrap()));
        assert!(proposals(&Authorization::new([math, computing]).unwrap()));
    }

    #[test]
    fn ownership_follows_the_graph() {
        let preferences = Value::Preferences(FacultyPreferenceList { faculty: "Alice".into(), ..Default::default() });
        let department = |department: &str| {
            record_resource(&preferences, |key| {
                assert_eq!(key, "faculty/Alice");
                Some(Value::Faculty(Faculty { department: department.into(), ..Default::default() }))
            })
            .unwrap()
        };
        assert_eq!(department("Math").key, "preferences/Alice");
        assert_eq!(department("Math").faculty_owner.as_deref(), Some("Alice"));
        assert_eq!(department("Computing").department.as_deref(), Some("Computing"));
        assert_eq!(department("Math").department.as_deref(), Some("Math"));
        assert!(record_resource(&preferences, |_| None).is_err());

        let assignment = Value::Assignment(Assignment { section: "CS 1010-01.1".into(), ..Default::default() });
        let resolve = |alias: Option<String>| {
            record_resource(&assignment, |key| match key {
                "section_meeting/CS 1010-01.1" => Some(Value::SectionMeeting(SectionMeeting {
                    code: "CS 1010-01.1".into(),
                    meeting: "CS 1010-01.1".into(),
                    ..Default::default()
                })),
                "course/CS 1010" => {
                    Some(Value::Course(Course { department: "Computing".into(), ..Default::default() }))
                }
                "section/CS 1010-01" => Some(Value::Section(Section {
                    course: "CS 1010".into(),
                    faculty: vec!["Alice".into()],
                    unscheduled: alias.is_some(),
                    ..Default::default()
                })),
                _ => None,
            })
        };
        let placement = resolve(None).unwrap();
        assert_eq!(placement.key, "assignment/CS 1010-01.1");
        assert_eq!(placement.instructors, ["Alice"]);
        assert!(resolve(Some("CS 1010-02".into())).is_err());
    }
}
