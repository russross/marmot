//! Relational course catalog and course formats.
use super::insert_record;
use crate::transactions::{CommitError, Records, Rename, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{Course, CourseFormat};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS course_format (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    workload_multiplier REAL CHECK(workload_multiplier >= 0),
    meeting_time_multiplier REAL CHECK(meeting_time_multiplier >= 0),
    has_scheduled_meetings INTEGER CHECK(has_scheduled_meetings IN (0, 1)),
    default_credits REAL CHECK(default_credits >= 0),
    default_workload_credits REAL CHECK(default_workload_credits >= 0),
    weekly_minutes REAL CHECK(weekly_minutes >= 0)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS course (
    code TEXT PRIMARY KEY CHECK(length(trim(code)) > 0),
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    title TEXT NOT NULL,
    section_count_override INTEGER CHECK(section_count_override BETWEEN 0 AND 4294967295),
    minimum_credits REAL CHECK(minimum_credits >= 0),
    maximum_credits REAL CHECK(maximum_credits >= 0),
    format TEXT REFERENCES course_format(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    short_title TEXT, description TEXT, workload_credits REAL CHECK(workload_credits >= 0),
    minimum_contact_hours REAL CHECK(minimum_contact_hours >= 0), maximum_contact_hours REAL CHECK(maximum_contact_hours >= 0),
    schedule_type TEXT, enrollment_classification TEXT, delivery_method TEXT,
    required_course INTEGER CHECK(required_course IN (0, 1)), rotation_hiatus INTEGER CHECK(rotation_hiatus IN (0, 1)),
    CHECK(minimum_contact_hours <= maximum_contact_hours),
    CHECK(minimum_credits <= maximum_credits)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS course_requisite (
    course TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE ON DELETE CASCADE,
    requisite TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    is_corequisite INTEGER NOT NULL CHECK(is_corequisite IN (0, 1)),
    PRIMARY KEY(course, is_corequisite, requisite)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS course_rotation_detail (
    course TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE ON DELETE CASCADE,
    detail TEXT NOT NULL,
    PRIMARY KEY(course, detail)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS course_rotation (
    course TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE ON DELETE CASCADE,
    rotation TEXT NOT NULL,
    PRIMARY KEY(course, rotation)
) STRICT, WITHOUT ROWID;
";

pub(super) fn handles(key: &[u8]) -> bool {
    key.starts_with(b"course/") || key.starts_with(b"course_format/")
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut formats = db.prepare(
        "SELECT name, workload_multiplier, meeting_time_multiplier, has_scheduled_meetings, default_credits, default_workload_credits, weekly_minutes FROM course_format",
    )?;
    while formats.next()? == State::Row {
        let format = CourseFormat {
            name: formats.read(0)?,
            default_credits: formats.read(4)?,
            default_workload_credits: formats.read(5)?,
            weekly_minutes: formats.read(6)?,
            workload_multiplier: formats.read(1)?,
            meeting_time_multiplier: formats.read(2)?,
            has_scheduled_meetings: formats.read::<Option<i64>, _>(3)?.map(|flag| flag != 0),
        };
        insert_record(records, format!("course_format/{}", format.name).into_bytes(), Value::CourseFormat(format))?;
    }
    let mut courses = db.prepare(
        "SELECT code, department, title, section_count_override, minimum_credits, maximum_credits, format, short_title, description, workload_credits, minimum_contact_hours, maximum_contact_hours, schedule_type, enrollment_classification, delivery_method, required_course, rotation_hiatus FROM course",
    )?;
    let mut requisites = db.prepare(
        "SELECT requisite, is_corequisite FROM course_requisite WHERE course = ?1 ORDER BY is_corequisite, requisite",
    )?;
    let mut rotations = db.prepare("SELECT rotation FROM course_rotation WHERE course = ?1 ORDER BY rotation")?;
    let mut details = db.prepare("SELECT detail FROM course_rotation_detail WHERE course = ?1 ORDER BY detail")?;
    while courses.next()? == State::Row {
        let mut course = Course {
            code: courses.read(0)?,
            department: courses.read(1)?,
            title: courses.read(2)?,
            section_count_override: courses.read::<Option<i64>, _>(3)?.map(|count| count as u32),
            minimum_credits: courses.read(4)?,
            maximum_credits: courses.read(5)?,
            format: courses.read(6)?,
            short_title: courses.read(7)?,
            description: courses.read(8)?,
            workload_credits: courses.read(9)?,
            minimum_contact_hours: courses.read(10)?,
            maximum_contact_hours: courses.read(11)?,
            schedule_type: courses.read(12)?,
            enrollment_classification: courses.read(13)?,
            delivery_method: courses.read(14)?,
            required_course: courses.read::<Option<i64>, _>(15)?.map(|flag| flag != 0),
            rotation_hiatus: courses.read::<Option<i64>, _>(16)?.map(|flag| flag != 0),
            ..Default::default()
        };
        requisites.reset()?;
        requisites.bind((1, course.code.as_str()))?;
        while requisites.next()? == State::Row {
            let target = requisites.read(0)?;
            if requisites.read::<i64, _>(1)? == 0 {
                course.prerequisites.push(target);
            } else {
                course.corequisites.push(target);
            }
        }
        rotations.reset()?;
        rotations.bind((1, course.code.as_str()))?;
        while rotations.next()? == State::Row {
            course.rotations.push(rotations.read(0)?);
        }
        details.reset()?;
        details.bind((1, course.code.as_str()))?;
        while details.next()? == State::Row {
            course.rotation_details.push(details.read(0)?);
        }
        insert_record(records, format!("course/{}", course.code).into_bytes(), Value::Course(course))?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let (kind, name) = std::str::from_utf8(key)
        .ok()
        .and_then(|key| key.split_once('/'))
        .ok_or_else(|| invalid("invalid catalog key"))?;
    execute_key(
        db,
        match kind {
            "course" => "DELETE FROM course WHERE code = ?1",
            "course_format" => "DELETE FROM course_format WHERE name = ?1",
            _ => return Err(invalid("invalid catalog key")),
        },
        name,
    )
}

fn execute_key(db: &Connection, sql: &str, key: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare(sql)?;
    statement.bind((1, key))?;
    statement.next()?;
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    match decode(encoded)? {
        Value::CourseFormat(format) => {
            let mut statement = db.prepare(
                "INSERT INTO course_format VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(name) DO UPDATE SET workload_multiplier = excluded.workload_multiplier,
                 meeting_time_multiplier = excluded.meeting_time_multiplier,
                 has_scheduled_meetings = excluded.has_scheduled_meetings, default_credits = excluded.default_credits, default_workload_credits = excluded.default_workload_credits, weekly_minutes = excluded.weekly_minutes",
            )?;
            statement.bind((1, format.name.as_str()))?;
            statement.bind((5, format.default_credits))?;
            statement.bind((6, format.default_workload_credits))?;
            statement.bind((7, format.weekly_minutes))?;
            statement.bind((2, format.workload_multiplier))?;
            statement.bind((3, format.meeting_time_multiplier))?;
            statement.bind((4, format.has_scheduled_meetings.map(i64::from)))?;
            statement.next()?;
        }
        Value::Course(course) => save_course(db, course)?,
        _ => return Err(invalid("invalid catalog record")),
    }
    Ok(())
}

fn save_course(db: &Connection, course: Course) -> Result<(), CommitError> {
    let code = course.code.as_str();
    let mut statement = db.prepare(
        "INSERT INTO course VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         ON CONFLICT(code) DO UPDATE SET department = excluded.department, title = excluded.title,
         section_count_override = excluded.section_count_override, minimum_credits = excluded.minimum_credits,
         maximum_credits = excluded.maximum_credits, format = excluded.format,
         short_title = excluded.short_title, description = excluded.description, workload_credits = excluded.workload_credits,
         minimum_contact_hours = excluded.minimum_contact_hours, maximum_contact_hours = excluded.maximum_contact_hours,
         schedule_type = excluded.schedule_type, enrollment_classification = excluded.enrollment_classification,
         delivery_method = excluded.delivery_method, required_course = excluded.required_course, rotation_hiatus = excluded.rotation_hiatus",
    )?;
    statement.bind((1, code))?;
    statement.bind((2, course.department.as_str()))?;
    statement.bind((3, course.title.as_str()))?;
    statement.bind((4, course.section_count_override.map(i64::from)))?;
    statement.bind((5, course.minimum_credits))?;
    statement.bind((6, course.maximum_credits))?;
    statement.bind((7, course.format.as_deref()))?;
    statement.bind((8, course.short_title.as_deref()))?;
    statement.bind((9, course.description.as_deref()))?;
    statement.bind((10, course.workload_credits))?;
    statement.bind((11, course.minimum_contact_hours))?;
    statement.bind((12, course.maximum_contact_hours))?;
    statement.bind((13, course.schedule_type.as_deref()))?;
    statement.bind((14, course.enrollment_classification.as_deref()))?;
    statement.bind((15, course.delivery_method.as_deref()))?;
    statement.bind((16, course.required_course.map(i64::from)))?;
    statement.bind((17, course.rotation_hiatus.map(i64::from)))?;
    statement.next()?;
    execute_key(db, "DELETE FROM course_requisite WHERE course = ?1", code)?;
    let mut requisite = db.prepare("INSERT INTO course_requisite VALUES (?1, ?2, ?3)")?;
    for (is_corequisite, names) in [(0i64, course.prerequisites), (1, course.corequisites)] {
        for name in names {
            requisite.reset()?;
            requisite.bind((1, code))?;
            requisite.bind((2, name.as_str()))?;
            requisite.bind((3, is_corequisite))?;
            requisite.next()?;
        }
    }
    execute_key(db, "DELETE FROM course_rotation_detail WHERE course = ?1", code)?;
    let mut detail = db.prepare("INSERT INTO course_rotation_detail VALUES (?1, ?2)")?;
    for name in course.rotation_details {
        detail.reset()?;
        detail.bind((1, code))?;
        detail.bind((2, name.as_str()))?;
        detail.next()?;
    }
    execute_key(db, "DELETE FROM course_rotation WHERE course = ?1", code)?;
    let mut rotation = db.prepare("INSERT INTO course_rotation VALUES (?1, ?2)")?;
    for name in course.rotations {
        rotation.reset()?;
        rotation.bind((1, code))?;
        rotation.bind((2, name.as_str()))?;
        rotation.next()?;
    }
    Ok(())
}

pub(crate) fn rename(db: &Connection, rename: &Rename) -> Result<(), CommitError> {
    let (sql, old, new) = match rename {
        Rename::Course(old, new) => ("UPDATE course SET code = ?2 WHERE code = ?1", old, new),
        Rename::CourseFormat(old, new) => ("UPDATE course_format SET name = ?2 WHERE name = ?1", old, new),
        _ => return Ok(()),
    };
    let mut statement = db.prepare(sql)?;
    statement.bind((1, old.as_str()))?;
    statement.bind((2, new.as_str()))?;
    statement.next()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::organization;
    use crate::transactions::canonical;
    use crate::wire::Record;

    #[test]
    fn catalog_round_trips_and_requisites_follow_renames() {
        let db = Connection::open(":memory:").unwrap();
        db.execute("PRAGMA foreign_keys = ON").unwrap();
        db.execute(organization::SCHEMA).unwrap();
        db.execute(SCHEMA).unwrap();
        db.execute("INSERT INTO department VALUES ('Computing'); BEGIN").unwrap();
        let mut course = Course {
            code: "CS 2000".into(),
            department: "Computing".into(),
            title: "Systems".into(),
            prerequisites: vec!["CS 1000".into()],
            corequisites: vec!["CS 1000".into()],
            section_count_override: Some(0),
            minimum_credits: Some(-0.0),
            maximum_credits: Some(4.5),
            format: Some("Lab".into()),
            rotations: vec!["Fall".into(), "Spring".into()],
            short_title: Some("Sys".into()),
            description: Some("Course description".into()),
            workload_credits: Some(3.0),
            minimum_contact_hours: Some(2.0),
            maximum_contact_hours: Some(4.0),
            schedule_type: Some("lecture".into()),
            enrollment_classification: Some("C-1".into()),
            delivery_method: Some("online".into()),
            required_course: Some(false),
            rotation_details: vec!["fall_odd".into()],
            rotation_hiatus: Some(false),
        };
        let mut format = CourseFormat {
            name: "Lab".into(),
            workload_multiplier: Some(1.5),
            has_scheduled_meetings: Some(false),
            ..Default::default()
        };
        for value in [
            Value::Course(course.clone()),
            Value::Course(Course { code: "CS 1000".into(), department: "Computing".into(), ..Default::default() }),
            Value::CourseFormat(format.clone()),
        ] {
            let (_, bytes) = canonical(Record { value: Some(value) }).unwrap();
            save(&db, &bytes).unwrap();
        }
        db.execute("COMMIT").unwrap();
        rename(&db, &Rename::Course("CS 1000".into(), "CS 1010".into())).unwrap();
        rename(&db, &Rename::CourseFormat("Lab".into(), "Laboratory".into())).unwrap();
        let mut records = Records::new();
        load(&db, &mut records).unwrap();
        course.prerequisites = vec!["CS 1010".into()];
        course.corequisites = vec!["CS 1010".into()];
        course.format = Some("Laboratory".into());
        course.minimum_credits = Some(0.0);
        format.name = "Laboratory".into();
        for value in [Value::Course(course), Value::CourseFormat(format)] {
            let (key, bytes) = canonical(Record { value: Some(value) }).unwrap();
            assert_eq!(records[&key], bytes);
        }
        assert!(db.execute("DELETE FROM course WHERE code = 'CS 1010'").is_err());
        assert!(db.execute("DELETE FROM course_format WHERE name = 'Laboratory'").is_err());
    }
}
