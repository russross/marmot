//! Authored section listings and teaching rosters.
use super::insert_record;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::Section;
use crate::wire::record::Value;
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS section (
    code TEXT PRIMARY KEY CHECK(length(trim(code)) > 0),
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    course TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    primary_section TEXT REFERENCES section(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    unscheduled INTEGER NOT NULL CHECK(unscheduled IN (0, 1)),
    credit_hours REAL CHECK(credit_hours >= 0),
    workload_credits REAL CHECK(workload_credits >= 0),
    seats_capacity INTEGER CHECK(seats_capacity BETWEEN 0 AND 4294967295),
    waitlist_capacity INTEGER CHECK(waitlist_capacity BETWEEN 0 AND 4294967295),
    campus TEXT,
    contact_hours REAL CHECK(contact_hours >= 0), schedule_type TEXT, enrollment_classification TEXT, delivery_method TEXT,
    enrollment_term TEXT, historical_enrollment INTEGER CHECK(historical_enrollment BETWEEN 0 AND 4294967295 AND (historical_enrollment IS NULL) = (enrollment_term IS NULL)),
    CHECK(primary_section <> code)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS meeting_selector (
    code TEXT PRIMARY KEY
) STRICT, WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS add_meeting_selector AFTER INSERT ON section BEGIN
    INSERT INTO meeting_selector VALUES (NEW.code);
END;
CREATE TRIGGER IF NOT EXISTS rename_meeting_selector AFTER UPDATE OF code ON section BEGIN
    UPDATE meeting_selector SET code=NEW.code WHERE code=OLD.code;
END;
CREATE TRIGGER IF NOT EXISTS delete_meeting_selector AFTER DELETE ON section BEGIN
    DELETE FROM meeting_selector WHERE code=OLD.code;
END;
CREATE TABLE IF NOT EXISTS section_faculty (
    section TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
";

pub(super) fn handles(key: &[u8]) -> bool {
    key.starts_with(b"section/")
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut listings=db.prepare("SELECT code,department,course,primary_section,unscheduled,credit_hours,workload_credits,seats_capacity,waitlist_capacity,campus,contact_hours,schedule_type,enrollment_classification,delivery_method,enrollment_term,historical_enrollment FROM section")?;
    let mut roster = db.prepare("SELECT target FROM section_faculty WHERE section=? ORDER BY target")?;
    while listings.next()? == State::Row {
        let mut section = Section {
            code: listings.read(0)?,
            department: listings.read(1)?,
            course: listings.read(2)?,
            primary_section: listings.read(3)?,
            unscheduled: listings.read::<i64, _>(4)? != 0,
            credit_hours: listings.read(5)?,
            workload_credits: listings.read(6)?,
            seats_capacity: listings.read::<Option<i64>, _>(7)?.map(|n| n as u32),
            waitlist_capacity: listings.read::<Option<i64>, _>(8)?.map(|n| n as u32),
            campus: listings.read(9)?,
            contact_hours: listings.read(10)?,
            schedule_type: listings.read(11)?,
            enrollment_classification: listings.read(12)?,
            delivery_method: listings.read(13)?,
            enrollment_term: listings.read(14)?,
            historical_enrollment: listings.read::<Option<i64>, _>(15)?.map(|n| n as u32),
            ..Default::default()
        };
        roster.reset()?;
        roster.bind((1, section.code.as_str()))?;
        while roster.next()? == State::Row {
            section.faculty.push(roster.read(0)?);
        }
        insert_record(records, format!("section/{}", section.code).into_bytes(), Value::Section(section))?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let code = key
        .strip_prefix(b"section/")
        .and_then(|code| std::str::from_utf8(code).ok())
        .ok_or_else(|| invalid("invalid section key"))?;
    let mut statement = db.prepare("DELETE FROM section WHERE code = ?1")?;
    statement.bind((1, code))?;
    statement.next()?;
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    let Value::Section(s) = decode(encoded)? else {
        return Err(invalid("expected a registration section"));
    };
    let mut row=db.prepare("INSERT INTO section VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
    ON CONFLICT(code) DO UPDATE SET department=excluded.department,course=excluded.course,
    primary_section=excluded.primary_section,unscheduled=excluded.unscheduled,credit_hours=excluded.credit_hours,
    workload_credits=excluded.workload_credits,seats_capacity=excluded.seats_capacity,waitlist_capacity=excluded.waitlist_capacity,
    campus=excluded.campus,contact_hours=excluded.contact_hours,schedule_type=excluded.schedule_type,
    enrollment_classification=excluded.enrollment_classification,delivery_method=excluded.delivery_method,
    enrollment_term=excluded.enrollment_term,historical_enrollment=excluded.historical_enrollment")?;
    row.bind((1, s.code.as_str()))?;
    row.bind((2, s.department.as_str()))?;
    row.bind((3, s.course.as_str()))?;
    row.bind((4, s.primary_section.as_deref()))?;
    row.bind((5, i64::from(s.unscheduled)))?;
    row.bind((6, s.credit_hours))?;
    row.bind((7, s.workload_credits))?;
    row.bind((8, s.seats_capacity.map(i64::from)))?;
    row.bind((9, s.waitlist_capacity.map(i64::from)))?;
    row.bind((10, s.campus.as_deref()))?;
    row.bind((11, s.contact_hours))?;
    row.bind((12, s.schedule_type.as_deref()))?;
    row.bind((13, s.enrollment_classification.as_deref()))?;
    row.bind((14, s.delivery_method.as_deref()))?;
    row.bind((15, s.enrollment_term.as_deref()))?;
    row.bind((16, s.historical_enrollment.map(i64::from)))?;
    row.next()?;
    let mut clear = db.prepare("DELETE FROM section_faculty WHERE section=?")?;
    clear.bind((1, s.code.as_str()))?;
    clear.next()?;
    let mut insert = db.prepare("INSERT INTO section_faculty VALUES (?,?)")?;
    for name in s.faculty {
        insert.reset()?;
        insert.bind((1, s.code.as_str()))?;
        insert.bind((2, name.as_str()))?;
        insert.next()?;
    }
    Ok(())
}

pub(crate) fn rename(db: &Connection, old: &str, new: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("UPDATE section SET code = ?2 WHERE code = ?1")?;
    statement.bind((1, old))?;
    statement.bind((2, new))?;
    statement.next()?;
    Ok(())
}
