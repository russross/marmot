//! Authored section listings and their named selectors.
use super::insert_record;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{FacultyOverlap, FacultyRoster, Section};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS section (
    code TEXT PRIMARY KEY CHECK(length(trim(code)) > 0),
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    course TEXT NOT NULL REFERENCES course(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    requires_room INTEGER NOT NULL CHECK(requires_room IN (0, 1)),
    primary_section TEXT REFERENCES section(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    meeting_of TEXT REFERENCES section(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    unscheduled INTEGER NOT NULL CHECK(unscheduled IN (0, 1)),
    credit_hours REAL CHECK(credit_hours >= 0),
    workload_credits REAL CHECK(workload_credits >= 0),
    seats_capacity INTEGER CHECK(seats_capacity BETWEEN 0 AND 4294967295),
    waitlist_capacity INTEGER CHECK(waitlist_capacity BETWEEN 0 AND 4294967295),
    campus TEXT,
    contact_hours REAL CHECK(contact_hours >= 0), schedule_type TEXT, enrollment_classification TEXT, delivery_method TEXT,
    shared_from TEXT REFERENCES section(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    explicit_attendance INTEGER NOT NULL DEFAULT 0 CHECK(explicit_attendance IN (0,1)),
    counts_toward_contact INTEGER CHECK(counts_toward_contact IN (0,1)),
    participates_in_curriculum INTEGER CHECK(participates_in_curriculum IN (0,1)),
    CHECK(primary_section <> code),
    CHECK(meeting_of <> code),
    CHECK(primary_section IS NULL OR meeting_of IS NULL)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS meeting_selector (
    code TEXT PRIMARY KEY
) STRICT, WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS add_meeting_selector AFTER INSERT ON section BEGIN
    INSERT INTO meeting_selector VALUES (NEW.code);
    INSERT INTO meeting_selector SELECT NEW.code || '.1' WHERE NEW.meeting_of IS NULL;
END;
CREATE TRIGGER IF NOT EXISTS rename_meeting_selector AFTER UPDATE OF code ON section BEGIN
    UPDATE meeting_selector SET code=NEW.code WHERE code=OLD.code;
    UPDATE meeting_selector SET code=NEW.code || '.1' WHERE code=OLD.code || '.1';
END;
CREATE TRIGGER IF NOT EXISTS delete_meeting_selector AFTER DELETE ON section BEGIN
    DELETE FROM meeting_selector WHERE code IN (OLD.code, OLD.code || '.1');
END;
CREATE TABLE IF NOT EXISTS meeting_attendee (
    section TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE ON DELETE CASCADE,
    faculty TEXT NOT NULL REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, faculty)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS faculty_overlap (
    ignored TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE ON DELETE CASCADE,
    faculty TEXT NOT NULL REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    other TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    reason TEXT NOT NULL CHECK(length(trim(reason)) > 0),
    PRIMARY KEY(ignored, faculty, other)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS section_room (
    section TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES room(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS section_slot (
    section TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES time_slot(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS section_faculty (
    section TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS section_room_tag (
    section TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES room_tag(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS section_slot_tag (
    section TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES slot_tag(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(section, target)
) STRICT, WITHOUT ROWID;
";

const MEMBERSHIP_TABLES: [&str; 5] =
    ["section_room", "section_slot", "section_faculty", "section_room_tag", "section_slot_tag"];

fn members(section: &mut Section) -> [&mut Vec<String>; 5] {
    [&mut section.rooms, &mut section.slots, &mut section.faculty, &mut section.room_tags, &mut section.slot_tags]
}

pub(super) fn handles(key: &[u8]) -> bool {
    key.starts_with(b"section/")
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut listings = db.prepare(
        "SELECT code, department, course, requires_room, primary_section, meeting_of, unscheduled,
         credit_hours, workload_credits, seats_capacity, waitlist_capacity, campus, contact_hours, schedule_type, enrollment_classification, delivery_method, shared_from, explicit_attendance, counts_toward_contact, participates_in_curriculum FROM section",
    )?;
    let mut memberships = MEMBERSHIP_TABLES
        .map(|table| db.prepare(format!("SELECT target FROM {table} WHERE section = ?1 ORDER BY target")))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut attendees = db.prepare("SELECT faculty FROM meeting_attendee WHERE section = ?1 ORDER BY faculty")?;
    let mut overlaps =
        db.prepare("SELECT faculty, other, reason FROM faculty_overlap WHERE ignored = ?1 ORDER BY faculty, other")?;
    while listings.next()? == State::Row {
        let mut section = Section {
            code: listings.read(0)?,
            department: listings.read(1)?,
            course: listings.read(2)?,
            requires_room: listings.read::<i64, _>(3)? != 0,
            primary_section: listings.read(4)?,
            meeting_of: listings.read(5)?,
            unscheduled: listings.read::<i64, _>(6)? != 0,
            credit_hours: listings.read(7)?,
            workload_credits: listings.read(8)?,
            seats_capacity: listings.read::<Option<i64>, _>(9)?.map(|count| count as u32),
            waitlist_capacity: listings.read::<Option<i64>, _>(10)?.map(|count| count as u32),
            campus: listings.read(11)?,
            contact_hours: listings.read(12)?,
            schedule_type: listings.read(13)?,
            enrollment_classification: listings.read(14)?,
            delivery_method: listings.read(15)?,
            shared_from: listings.read(16)?,
            counts_toward_contact: listings.read::<Option<i64>, _>(18)?.map(|v| v != 0),
            participates_in_curriculum: listings.read::<Option<i64>, _>(19)?.map(|v| v != 0),
            ..Default::default()
        };
        let code = section.code.clone();
        if listings.read::<i64, _>(17)? != 0 {
            let mut names = Vec::new();
            attendees.reset()?;
            attendees.bind((1, code.as_str()))?;
            while attendees.next()? == State::Row {
                names.push(attendees.read(0)?);
            }
            section.attending_faculty = Some(FacultyRoster { names });
        }
        overlaps.reset()?;
        overlaps.bind((1, code.as_str()))?;
        while overlaps.next()? == State::Row {
            section.overlaps.push(FacultyOverlap {
                faculty: overlaps.read(0)?,
                other: overlaps.read(1)?,
                reason: overlaps.read(2)?,
            });
        }
        for (statement, names) in memberships.iter_mut().zip(members(&mut section)) {
            statement.reset()?;
            statement.bind((1, code.as_str()))?;
            while statement.next()? == State::Row {
                names.push(statement.read(0)?);
            }
        }
        insert_record(records, format!("section/{code}").into_bytes(), Value::Section(section))?;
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
    let Value::Section(mut section) = decode(encoded)? else {
        return Err(invalid("invalid section record"));
    };
    let mut statement = db.prepare(
        "INSERT INTO section VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)
         ON CONFLICT(code) DO UPDATE SET department = excluded.department, course = excluded.course,
         requires_room = excluded.requires_room, primary_section = excluded.primary_section,
         meeting_of = excluded.meeting_of, unscheduled = excluded.unscheduled,
         credit_hours = excluded.credit_hours, workload_credits = excluded.workload_credits,
         seats_capacity = excluded.seats_capacity, waitlist_capacity = excluded.waitlist_capacity,
         campus = excluded.campus, contact_hours = excluded.contact_hours, schedule_type = excluded.schedule_type, enrollment_classification = excluded.enrollment_classification, delivery_method = excluded.delivery_method,
         shared_from = excluded.shared_from, explicit_attendance = excluded.explicit_attendance,
         counts_toward_contact = excluded.counts_toward_contact, participates_in_curriculum = excluded.participates_in_curriculum",
    )?;
    let code = section.code.clone();
    statement.bind((1, code.as_str()))?;
    statement.bind((2, section.department.as_str()))?;
    statement.bind((3, section.course.as_str()))?;
    statement.bind((4, i64::from(section.requires_room)))?;
    statement.bind((5, section.primary_section.as_deref()))?;
    statement.bind((6, section.meeting_of.as_deref()))?;
    statement.bind((7, i64::from(section.unscheduled)))?;
    statement.bind((8, section.credit_hours))?;
    statement.bind((9, section.workload_credits))?;
    statement.bind((10, section.seats_capacity.map(i64::from)))?;
    statement.bind((11, section.waitlist_capacity.map(i64::from)))?;
    statement.bind((12, section.campus.as_deref()))?;
    statement.bind((13, section.contact_hours))?;
    statement.bind((14, section.schedule_type.as_deref()))?;
    statement.bind((15, section.enrollment_classification.as_deref()))?;
    statement.bind((16, section.delivery_method.as_deref()))?;
    statement.bind((17, section.shared_from.as_deref()))?;
    statement.bind((18, i64::from(section.attending_faculty.is_some())))?;
    statement.bind((19, section.counts_toward_contact.map(i64::from)))?;
    statement.bind((20, section.participates_in_curriculum.map(i64::from)))?;
    statement.next()?;
    for query in ["DELETE FROM meeting_attendee WHERE section=?1", "DELETE FROM faculty_overlap WHERE ignored=?1"] {
        let mut clear = db.prepare(query)?;
        clear.bind((1, code.as_str()))?;
        clear.next()?;
    }
    if let Some(roster) = &section.attending_faculty {
        for name in &roster.names {
            let mut add = db.prepare("INSERT INTO meeting_attendee VALUES (?1, ?2)")?;
            add.bind((1, code.as_str()))?;
            add.bind((2, name.as_str()))?;
            add.next()?;
        }
    }
    for exception in &section.overlaps {
        let mut add = db.prepare("INSERT INTO faculty_overlap VALUES (?1, ?2, ?3, ?4)")?;
        add.bind((1, code.as_str()))?;
        add.bind((2, exception.faculty.as_str()))?;
        add.bind((3, exception.other.as_str()))?;
        add.bind((4, exception.reason.as_str()))?;
        add.next()?;
    }
    for (table, names) in MEMBERSHIP_TABLES.into_iter().zip(members(&mut section)) {
        let mut delete = db.prepare(format!("DELETE FROM {table} WHERE section = ?1"))?;
        delete.bind((1, code.as_str()))?;
        delete.next()?;
        let mut insert = db.prepare(format!("INSERT INTO {table} VALUES (?1, ?2)"))?;
        for name in names {
            insert.reset()?;
            insert.bind((1, code.as_str()))?;
            insert.bind((2, name.as_str()))?;
            insert.next()?;
        }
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
