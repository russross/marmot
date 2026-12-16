//! Relational department, program, and faculty profiles.
use super::insert_record;
use crate::authorization::record_key;
use crate::transactions::{CommitError, Records, Rename, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{Department, Faculty, Program, WorkloadRelease};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS department (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS program (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    UNIQUE(name, department)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS faculty (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    employee_number TEXT,
    phone TEXT,
    minimum_workload_credits REAL CHECK(minimum_workload_credits >= 0),
    maximum_workload_credits REAL CHECK(maximum_workload_credits >= 0),
    first_name TEXT,
    middle_initial TEXT,
    last_name TEXT,
    position TEXT,
    planned INTEGER CHECK(planned IN (0,1)),
    CHECK(minimum_workload_credits <= maximum_workload_credits)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS workload_release (
    faculty TEXT NOT NULL REFERENCES faculty(name) ON UPDATE CASCADE ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    description TEXT NOT NULL CHECK(length(trim(description)) > 0),
    credits REAL NOT NULL CHECK(credits > 0),
    PRIMARY KEY(faculty, ordinal)
) STRICT, WITHOUT ROWID;
";

pub(super) fn handles(key: &[u8]) -> bool {
    [b"department/".as_slice(), b"program/", b"faculty/"].iter().any(|prefix| key.starts_with(prefix))
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut departments = db.prepare("SELECT name FROM department")?;
    while departments.next()? == State::Row {
        let value = Value::Department(Department { name: departments.read(0)? });
        insert_record(records, record_key(&value).unwrap().into_bytes(), value)?;
    }
    let mut programs = db.prepare("SELECT name, department FROM program")?;
    while programs.next()? == State::Row {
        let value = Value::Program(Program { name: programs.read(0)?, department: programs.read(1)? });
        insert_record(records, record_key(&value).unwrap().into_bytes(), value)?;
    }
    let mut faculty = db.prepare(
        "SELECT name, department, employee_number, phone, minimum_workload_credits, maximum_workload_credits, first_name, middle_initial, last_name, position, planned FROM faculty",
    )?;
    let mut items =
        db.prepare("SELECT description, credits FROM workload_release WHERE faculty = ?1 ORDER BY ordinal")?;
    while faculty.next()? == State::Row {
        let name = faculty.read::<String, _>(0)?;
        items.reset()?;
        items.bind((1, name.as_str()))?;
        let mut releases = Vec::new();
        while items.next()? == State::Row {
            releases.push(WorkloadRelease { description: items.read(0)?, credits: items.read(1)? });
        }
        let value = Value::Faculty(Faculty {
            name,
            releases,
            first_name: faculty.read(6)?,
            middle_initial: faculty.read(7)?,
            last_name: faculty.read(8)?,
            position: faculty.read(9)?,
            planned: faculty.read::<Option<i64>, _>(10)?.map(|flag| flag != 0),
            department: faculty.read(1)?,
            employee_number: faculty.read(2)?,
            phone: faculty.read(3)?,
            minimum_workload_credits: faculty.read(4)?,
            maximum_workload_credits: faculty.read(5)?,
        });
        insert_record(records, record_key(&value).unwrap().into_bytes(), value)?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let (kind, name) = std::str::from_utf8(key)
        .ok()
        .and_then(|key| key.split_once('/'))
        .ok_or_else(|| invalid("invalid organization key"))?;
    let mut statement = db.prepare(match kind {
        "department" => "DELETE FROM department WHERE name = ?1",
        "program" => "DELETE FROM program WHERE name = ?1",
        "faculty" => "DELETE FROM faculty WHERE name = ?1",
        _ => return Err(invalid("invalid organization key")),
    })?;
    statement.bind((1, name))?;
    statement.next()?;
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    match decode(encoded)? {
        Value::Department(department) => {
            let mut statement = db.prepare("INSERT INTO department VALUES (?1) ON CONFLICT DO NOTHING")?;
            statement.bind((1, department.name.as_str()))?;
            statement.next()?;
        }
        Value::Program(program) => {
            let mut statement = db.prepare(
                "INSERT INTO program VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET department = excluded.department",
            )?;
            statement.bind((1, program.name.as_str()))?;
            statement.bind((2, program.department.as_str()))?;
            statement.next()?;
        }
        Value::Faculty(faculty) => {
            let mut statement = db.prepare(
                "INSERT INTO faculty VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(name) DO UPDATE SET department = excluded.department,
                 employee_number = excluded.employee_number, phone = excluded.phone,
                 minimum_workload_credits = excluded.minimum_workload_credits,
                 maximum_workload_credits = excluded.maximum_workload_credits,
                 first_name = excluded.first_name, middle_initial = excluded.middle_initial,
                 last_name = excluded.last_name, position = excluded.position, planned = excluded.planned",
            )?;
            statement.bind((1, faculty.name.as_str()))?;
            statement.bind((2, faculty.department.as_str()))?;
            statement.bind((3, faculty.employee_number.as_deref()))?;
            statement.bind((4, faculty.phone.as_deref()))?;
            statement.bind((5, faculty.minimum_workload_credits))?;
            statement.bind((6, faculty.maximum_workload_credits))?;
            statement.bind((7, faculty.first_name.as_deref()))?;
            statement.bind((8, faculty.middle_initial.as_deref()))?;
            statement.bind((9, faculty.last_name.as_deref()))?;
            statement.bind((10, faculty.position.as_deref()))?;
            statement.bind((11, faculty.planned.map(i64::from)))?;
            statement.next()?;
            let mut clear = db.prepare("DELETE FROM workload_release WHERE faculty = ?1")?;
            clear.bind((1, faculty.name.as_str()))?;
            clear.next()?;
            if !faculty.releases.is_empty() {
                let mut item = db.prepare("INSERT INTO workload_release VALUES (?1, ?2, ?3, ?4)")?;
                for (index, release) in faculty.releases.iter().enumerate() {
                    item.reset()?;
                    item.bind((1, faculty.name.as_str()))?;
                    item.bind((2, index as i64))?;
                    item.bind((3, release.description.as_str()))?;
                    item.bind((4, release.credits))?;
                    item.next()?;
                }
            }
        }
        _ => return Err(invalid("invalid organization record")),
    }
    Ok(())
}

pub(crate) fn rename(db: &Connection, rename: &Rename) -> Result<(), CommitError> {
    let (sql, old, new) = match rename {
        Rename::Department(old, new) => ("UPDATE department SET name = ?2 WHERE name = ?1", old, new),
        Rename::Program(old, new) => ("UPDATE program SET name = ?2 WHERE name = ?1", old, new),
        Rename::Faculty(old, new) => ("UPDATE faculty SET name = ?2 WHERE name = ?1", old, new),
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

    #[test]
    fn department_rename_cascades_and_dangling_departments_are_rejected() {
        let db = Connection::open(":memory:").unwrap();
        db.execute("PRAGMA foreign_keys = ON").unwrap();
        db.execute(SCHEMA).unwrap();
        db.execute(
            "INSERT INTO department VALUES ('Computing');
             INSERT INTO program VALUES ('CS', 'Computing');
             INSERT INTO faculty(name,department,minimum_workload_credits,maximum_workload_credits) VALUES ('Ada', 'Computing', 6.5, 12.0);",
        )
        .unwrap();
        rename(&db, &Rename::Department("Computing".into(), "Computer Science".into())).unwrap();
        let mut records = Records::new();
        load(&db, &mut records).unwrap();
        assert_eq!(
            decode(&records[b"faculty/Ada".as_slice()]).unwrap(),
            Value::Faculty(Faculty {
                name: "Ada".into(),
                department: "Computer Science".into(),
                minimum_workload_credits: Some(6.5),
                maximum_workload_credits: Some(12.0),
                ..Default::default()
            })
        );
        assert_eq!(
            decode(&records[b"program/CS".as_slice()]).unwrap(),
            Value::Program(Program { name: "CS".into(), department: "Computer Science".into() })
        );
        assert!(db.execute("DELETE FROM department WHERE name = 'Computer Science'").is_err());
    }
}
