//! Relational curriculum rules with natural program and section keys.
use super::insert_record;
use crate::authorization::record_key;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{AntiConflict, ConflictGroup, StudentGroup, StudentRequirement};
use sqlite::{Connection, State, Statement};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS conflict_group (
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    program TEXT NOT NULL REFERENCES program(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL CHECK(length(trim(name)) > 0),
    priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 9),
    reduction INTEGER CHECK(reduction BETWEEN 0 AND 10),
    description TEXT,
    PRIMARY KEY(department, program, name),
    FOREIGN KEY(program, department) REFERENCES program(name, department) DEFERRABLE INITIALLY DEFERRED
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS conflict_group_course (
    department TEXT NOT NULL, program TEXT NOT NULL, name TEXT NOT NULL,
    target TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(department, program, name, target),
    FOREIGN KEY(department, program, name) REFERENCES conflict_group ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS conflict_group_section (
    department TEXT NOT NULL, program TEXT NOT NULL, name TEXT NOT NULL,
    target TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(department, program, name, target),
    FOREIGN KEY(department, program, name) REFERENCES conflict_group ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS conflict_group_include (
    department TEXT NOT NULL, program TEXT NOT NULL, name TEXT NOT NULL, target TEXT NOT NULL,
    PRIMARY KEY(department, program, name, target),
    FOREIGN KEY(department, program, name) REFERENCES conflict_group ON UPDATE CASCADE ON DELETE CASCADE,
    FOREIGN KEY(department, program, target) REFERENCES conflict_group DEFERRABLE INITIALLY DEFERRED
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS student_group (
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    program TEXT NOT NULL REFERENCES program(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL CHECK(length(trim(name)) > 0),
    priority INTEGER NOT NULL CHECK(priority BETWEEN 1 AND 9),
    description TEXT,
    headcount INTEGER CHECK(headcount BETWEEN 0 AND 4294967295),
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    PRIMARY KEY(department, program, name),
    FOREIGN KEY(program, department) REFERENCES program(name, department) DEFERRABLE INITIALLY DEFERRED
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS student_choice (
    department TEXT NOT NULL, program TEXT NOT NULL, name TEXT NOT NULL,
    position INTEGER NOT NULL CHECK(position >= 0),
    course TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(department, program, name, position, course),
    FOREIGN KEY(department, program, name) REFERENCES student_group ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS anti_conflict (
    section TEXT PRIMARY KEY REFERENCES meeting_selector(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 9)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS anti_conflict_course (
    section TEXT NOT NULL REFERENCES anti_conflict(section) ON UPDATE CASCADE ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS anti_conflict_section (
    section TEXT NOT NULL REFERENCES anti_conflict(section) ON UPDATE CASCADE ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES meeting_selector(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
";

const GROUP_TABLES: [&str; 3] = ["conflict_group_course", "conflict_group_section", "conflict_group_include"];
const ANTI_TABLES: [&str; 2] = ["anti_conflict_course", "anti_conflict_section"];

pub(super) fn handles(key: &[u8]) -> bool {
    key.starts_with(b"student_group/") || key.starts_with(b"conflict_group/") || key.starts_with(b"anti_conflict/")
}

fn bind_group(statement: &mut Statement<'_>, [department, program, name]: [&str; 3]) -> Result<(), CommitError> {
    statement.bind((1, department))?;
    statement.bind((2, program))?;
    statement.bind((3, name))?;
    Ok(())
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut groups =
        db.prepare("SELECT department, program, name, priority, reduction, description FROM conflict_group")?;
    let mut members = GROUP_TABLES
        .map(|table| {
            db.prepare(format!(
                "SELECT target FROM {table} WHERE department = ?1 AND program = ?2 AND name = ?3 ORDER BY target"
            ))
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    while groups.next()? == State::Row {
        let mut group = ConflictGroup {
            department: groups.read(0)?,
            program: groups.read(1)?,
            name: groups.read(2)?,
            description: groups.read(5)?,
            priority: groups.read::<i64, _>(3)? as u32,
            reduction: groups.read::<Option<i64>, _>(4)?.map(|value| value as u32),
            ..Default::default()
        };
        let key = [group.department.as_str(), group.program.as_str(), group.name.as_str()];
        for (statement, targets) in
            members.iter_mut().zip([&mut group.courses, &mut group.sections, &mut group.includes])
        {
            statement.reset()?;
            bind_group(statement, key)?;
            while statement.next()? == State::Row {
                targets.push(statement.read(0)?);
            }
        }
        let value = Value::ConflictGroup(group);
        insert_record(records, record_key(&value).unwrap().into_bytes(), value)?;
    }

    let mut students =
        db.prepare("SELECT department,program,name,priority,description,headcount,enabled FROM student_group")?;
    let mut choices = db.prepare("SELECT position,course FROM student_choice WHERE department=?1 AND program=?2 AND name=?3 ORDER BY position,course")?;
    while students.next()? == State::Row {
        let mut group = StudentGroup {
            department: students.read(0)?,
            program: students.read(1)?,
            name: students.read(2)?,
            priority: Some(students.read::<i64, _>(3)? as u32),
            description: students.read(4)?,
            headcount: students.read::<Option<i64>, _>(5)?.map(|n| n as u32),
            enabled: students.read::<i64, _>(6)? != 0,
            requirements: Vec::new(),
        };
        choices.reset()?;
        bind_group(&mut choices, [&group.department, &group.program, &group.name])?;
        while choices.next()? == State::Row {
            let position = choices.read::<i64, _>(0)? as usize;
            if position == group.requirements.len() {
                group.requirements.push(StudentRequirement::default());
            }
            group
                .requirements
                .get_mut(position)
                .ok_or_else(|| invalid("missing student requirement"))?
                .courses
                .push(choices.read(1)?);
        }
        let value = Value::StudentGroup(group);
        insert_record(records, record_key(&value).unwrap().into_bytes(), value)?;
    }

    let mut rules = db.prepare("SELECT section, priority FROM anti_conflict")?;
    let mut members = ANTI_TABLES
        .map(|table| db.prepare(format!("SELECT target FROM {table} WHERE section = ?1 ORDER BY target")))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    while rules.next()? == State::Row {
        let mut rule =
            AntiConflict { section: rules.read(0)?, priority: rules.read::<i64, _>(1)? as u32, ..Default::default() };
        for (statement, targets) in members.iter_mut().zip([&mut rule.courses, &mut rule.sections]) {
            statement.reset()?;
            statement.bind((1, rule.section.as_str()))?;
            while statement.next()? == State::Row {
                targets.push(statement.read(0)?);
            }
        }
        let value = Value::AntiConflict(rule);
        insert_record(records, record_key(&value).unwrap().into_bytes(), value)?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let key = std::str::from_utf8(key).map_err(|_| invalid("invalid curriculum key"))?;
    if let Some(section) = key.strip_prefix("anti_conflict/") {
        let mut statement = db.prepare("DELETE FROM anti_conflict WHERE section = ?1")?;
        statement.bind((1, section))?;
        statement.next()?;
    } else {
        let (table, identity) = key
            .split_once('/')
            .filter(|(table, _)| matches!(*table, "student_group" | "conflict_group"))
            .ok_or_else(|| invalid("invalid curriculum key"))?;
        let mut parts = identity.split('\0');
        let (Some(department), Some(program), Some(name), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(invalid("invalid conflict group key"));
        };
        let mut statement =
            db.prepare(format!("DELETE FROM {table} WHERE department = ?1 AND program = ?2 AND name = ?3"))?;
        bind_group(&mut statement, [department, program, name])?;
        statement.next()?;
    }
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    match decode(encoded)? {
        Value::StudentGroup(group) => save_students(db, group),
        Value::ConflictGroup(group) => save_group(db, group),
        Value::AntiConflict(rule) => save_anti_conflict(db, rule),
        _ => Err(invalid("invalid curriculum record")),
    }
}

fn save_students(db: &Connection, group: StudentGroup) -> Result<(), CommitError> {
    let key = [group.department.as_str(), group.program.as_str(), group.name.as_str()];
    let mut upsert = db.prepare("INSERT INTO student_group VALUES (?1,?2,?3,?4,?5,?6,?7)
        ON CONFLICT(department,program,name) DO UPDATE SET priority=excluded.priority,description=excluded.description,headcount=excluded.headcount,enabled=excluded.enabled")?;
    bind_group(&mut upsert, key)?;
    upsert.bind((4, group.priority.map(i64::from)))?;
    upsert.bind((5, group.description.as_deref()))?;
    upsert.bind((6, group.headcount.map(i64::from)))?;
    upsert.bind((7, i64::from(group.enabled)))?;
    upsert.next()?;
    let mut clear = db.prepare("DELETE FROM student_choice WHERE department=?1 AND program=?2 AND name=?3")?;
    bind_group(&mut clear, key)?;
    clear.next()?;
    let mut insert = db.prepare("INSERT INTO student_choice VALUES (?1,?2,?3,?4,?5)")?;
    for (position, requirement) in group.requirements.iter().enumerate() {
        for course in &requirement.courses {
            insert.reset()?;
            bind_group(&mut insert, key)?;
            insert.bind((4, position as i64))?;
            insert.bind((5, course.as_str()))?;
            insert.next()?;
        }
    }
    Ok(())
}

fn save_group(db: &Connection, group: ConflictGroup) -> Result<(), CommitError> {
    let key = [group.department.as_str(), group.program.as_str(), group.name.as_str()];
    let mut statement = db.prepare(
        "INSERT INTO conflict_group VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(department, program, name) DO UPDATE SET priority = excluded.priority, reduction = excluded.reduction, description = excluded.description",
    )?;
    bind_group(&mut statement, key)?;
    statement.bind((4, i64::from(group.priority)))?;
    statement.bind((5, group.reduction.map(i64::from)))?;
    statement.bind((6, group.description.as_deref()))?;
    statement.next()?;
    for (table, targets) in GROUP_TABLES.into_iter().zip([group.courses, group.sections, group.includes]) {
        let mut delete =
            db.prepare(format!("DELETE FROM {table} WHERE department = ?1 AND program = ?2 AND name = ?3"))?;
        bind_group(&mut delete, key)?;
        delete.next()?;
        let mut insert = db.prepare(format!("INSERT INTO {table} VALUES (?1, ?2, ?3, ?4)"))?;
        for target in targets {
            insert.reset()?;
            bind_group(&mut insert, key)?;
            insert.bind((4, target.as_str()))?;
            insert.next()?;
        }
    }
    Ok(())
}

fn save_anti_conflict(db: &Connection, rule: AntiConflict) -> Result<(), CommitError> {
    let mut statement = db.prepare(
        "INSERT INTO anti_conflict VALUES (?1, ?2)
         ON CONFLICT(section) DO UPDATE SET priority = excluded.priority",
    )?;
    statement.bind((1, rule.section.as_str()))?;
    statement.bind((2, i64::from(rule.priority)))?;
    statement.next()?;
    for (table, targets) in ANTI_TABLES.into_iter().zip([rule.courses, rule.sections]) {
        let mut delete = db.prepare(format!("DELETE FROM {table} WHERE section = ?1"))?;
        delete.bind((1, rule.section.as_str()))?;
        delete.next()?;
        let mut insert = db.prepare(format!("INSERT INTO {table} VALUES (?1, ?2)"))?;
        for target in targets {
            insert.reset()?;
            insert.bind((1, rule.section.as_str()))?;
            insert.bind((2, target.as_str()))?;
            insert.next()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{catalog, organization, sections};
    use crate::transactions::Rename;
    use crate::wire::Record;
    use prost::Message;

    #[test]
    fn scoped_includes_and_selectors_survive_renames() {
        let db = Connection::open(":memory:").unwrap();
        db.execute("PRAGMA foreign_keys = ON").unwrap();
        for schema in [organization::SCHEMA, catalog::SCHEMA, sections::SCHEMA, SCHEMA] {
            db.execute(schema).unwrap();
        }
        db.execute(
            "INSERT INTO department VALUES ('Computing');
             INSERT INTO program VALUES ('CS', 'Computing');
             INSERT INTO course (code, department, title) VALUES ('CS 1000', 'Computing', 'Intro');
             INSERT INTO section (code, department, course, unscheduled)
                 VALUES ('CS 1000-01', 'Computing', 'CS 1000', 0);
             BEGIN",
        )
        .unwrap();
        let group = |name: &str| ConflictGroup {
            department: "Computing".into(),
            program: "CS".into(),
            name: name.into(),
            ..Default::default()
        };
        let mut parent = ConflictGroup {
            description: Some("First year".into()),
            includes: vec!["Required".into()],
            courses: vec!["CS 1000".into()],
            sections: vec!["CS 1000-01".into()],
            reduction: Some(0),
            ..group("All")
        };
        let mut anti = AntiConflict {
            section: "CS 1000-01".into(),
            priority: 2,
            courses: vec!["CS 1000".into()],
            ..Default::default()
        };
        let encode = |value| Record { value: Some(value) }.encode_to_vec();
        for value in [
            Value::ConflictGroup(parent.clone()),
            Value::ConflictGroup(group("Required")),
            Value::AntiConflict(anti.clone()),
        ] {
            save(&db, &encode(value)).unwrap();
        }
        db.execute("COMMIT").unwrap();
        organization::rename(&db, &Rename::Department("Computing".into(), "Computer Science".into())).unwrap();
        organization::rename(&db, &Rename::Program("CS".into(), "BS CS".into())).unwrap();
        catalog::rename(&db, &Rename::Course("CS 1000".into(), "CS 1010".into())).unwrap();
        sections::rename(&db, "CS 1000-01", "CS 1010-01").unwrap();
        parent.department = "Computer Science".into();
        parent.program = "BS CS".into();
        parent.courses = vec!["CS 1010".into()];
        parent.sections = vec!["CS 1010-01".into()];
        anti.section = "CS 1010-01".into();
        anti.courses = vec!["CS 1010".into()];
        let mut records = Records::new();
        load(&db, &mut records).unwrap();
        for value in [Value::ConflictGroup(parent), Value::AntiConflict(anti)] {
            assert_eq!(records[record_key(&value).unwrap().as_bytes()], encode(value));
        }
        assert!(delete(&db, b"conflict_group/Computer Science\0BS CS\0Required").is_err());
    }
}
