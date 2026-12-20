//! Authored section listings and teaching rosters.
use super::insert_record;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{Section, TeachingAllocation};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS section (
    code TEXT PRIMARY KEY CHECK(length(trim(code)) > 0),
    course TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    unscheduled INTEGER NOT NULL CHECK(unscheduled IN (0, 1)),
    credit_hours REAL CHECK(credit_hours >= 0),
    workload_credits REAL CHECK(workload_credits >= 0),
    seats_capacity INTEGER CHECK(seats_capacity BETWEEN 0 AND 4294967295),
    waitlist_capacity INTEGER CHECK(waitlist_capacity BETWEEN 0 AND 4294967295),
    campus TEXT,
    contact_hours REAL CHECK(contact_hours >= 0), schedule_type TEXT, enrollment_classification TEXT, delivery_method TEXT,
    enrollment_term TEXT, historical_enrollment INTEGER CHECK(historical_enrollment BETWEEN 0 AND 4294967295 AND (historical_enrollment IS NULL) = (enrollment_term IS NULL))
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
    allocation REAL CHECK(allocation >= 0),
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
";

pub(super) fn handles(key: &[u8]) -> bool {
    key.starts_with(b"section/")
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut listings=db.prepare("SELECT code,course,unscheduled,credit_hours,workload_credits,seats_capacity,waitlist_capacity,campus,contact_hours,schedule_type,enrollment_classification,delivery_method,enrollment_term,historical_enrollment FROM section")?;
    let mut roster = db.prepare("SELECT target,allocation FROM section_faculty WHERE section=? ORDER BY target")?;
    while listings.next()? == State::Row {
        let mut section = Section {
            code: listings.read(0)?,
            course: listings.read(1)?,
            unscheduled: listings.read::<i64, _>(2)? != 0,
            credit_hours: listings.read(3)?,
            workload_credits: listings.read(4)?,
            seats_capacity: listings.read::<Option<i64>, _>(5)?.map(|n| n as u32),
            waitlist_capacity: listings.read::<Option<i64>, _>(6)?.map(|n| n as u32),
            campus: listings.read(7)?,
            contact_hours: listings.read(8)?,
            schedule_type: listings.read(9)?,
            enrollment_classification: listings.read(10)?,
            delivery_method: listings.read(11)?,
            enrollment_term: listings.read(12)?,
            historical_enrollment: listings.read::<Option<i64>, _>(13)?.map(|n| n as u32),
            ..Default::default()
        };
        roster.reset()?;
        roster.bind((1, section.code.as_str()))?;
        while roster.next()? == State::Row {
            let faculty: String = roster.read(0)?;
            if let Some(credits) = roster.read::<Option<f64>, _>(1)? {
                section.allocations.push(TeachingAllocation { faculty: faculty.clone(), credits });
            }
            section.faculty.push(faculty);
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
    let mut row=db.prepare("INSERT INTO section (code,course,unscheduled,credit_hours,workload_credits,seats_capacity,waitlist_capacity,campus,contact_hours,schedule_type,enrollment_classification,delivery_method,enrollment_term,historical_enrollment) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)
    ON CONFLICT(code) DO UPDATE SET course=excluded.course,
    unscheduled=excluded.unscheduled,credit_hours=excluded.credit_hours,
    workload_credits=excluded.workload_credits,seats_capacity=excluded.seats_capacity,waitlist_capacity=excluded.waitlist_capacity,
    campus=excluded.campus,contact_hours=excluded.contact_hours,schedule_type=excluded.schedule_type,
    enrollment_classification=excluded.enrollment_classification,delivery_method=excluded.delivery_method,
    enrollment_term=excluded.enrollment_term,historical_enrollment=excluded.historical_enrollment")?;
    row.bind((1, s.code.as_str()))?;
    row.bind((2, s.course.as_str()))?;
    row.bind((3, i64::from(s.unscheduled)))?;
    row.bind((4, s.credit_hours))?;
    row.bind((5, s.workload_credits))?;
    row.bind((6, s.seats_capacity.map(i64::from)))?;
    row.bind((7, s.waitlist_capacity.map(i64::from)))?;
    row.bind((8, s.campus.as_deref()))?;
    row.bind((9, s.contact_hours))?;
    row.bind((10, s.schedule_type.as_deref()))?;
    row.bind((11, s.enrollment_classification.as_deref()))?;
    row.bind((12, s.delivery_method.as_deref()))?;
    row.bind((13, s.enrollment_term.as_deref()))?;
    row.bind((14, s.historical_enrollment.map(i64::from)))?;
    row.next()?;
    let mut clear = db.prepare("DELETE FROM section_faculty WHERE section=?")?;
    clear.bind((1, s.code.as_str()))?;
    clear.next()?;
    let mut insert = db.prepare("INSERT INTO section_faculty (section,target,allocation) VALUES (?,?,?)")?;
    for name in s.faculty {
        insert.reset()?;
        insert.bind((1, s.code.as_str()))?;
        insert.bind((2, name.as_str()))?;
        let allocation = s.allocations.iter().find(|a| a.faculty == name).map(|a| a.credits);
        insert.bind((3, allocation))?;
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
