//! Faculty availability headers, windows, and blocked slots.
use super::insert_record;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{AvailabilityWindow, FacultyAvailability};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS faculty_availability (
    faculty TEXT PRIMARY KEY REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS availability_window (
    faculty TEXT NOT NULL REFERENCES faculty_availability(faculty) ON UPDATE CASCADE ON DELETE CASCADE,
    days INTEGER NOT NULL CHECK(days BETWEEN 1 AND 127),
    start INTEGER NOT NULL CHECK(start >= 0),
    end INTEGER NOT NULL CHECK(end > start AND end <= 1440),
    PRIMARY KEY(faculty, days, start, end)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS availability_blocked_slot (
    faculty TEXT NOT NULL REFERENCES faculty_availability(faculty) ON UPDATE CASCADE ON DELETE CASCADE,
    slot TEXT NOT NULL REFERENCES time_slot(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(faculty, slot)
) STRICT, WITHOUT ROWID;
";

pub(super) fn handles(key: &[u8]) -> bool {
    key.starts_with(b"availability/")
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut owners = db.prepare("SELECT faculty FROM faculty_availability")?;
    let mut windows =
        db.prepare("SELECT days, start, end FROM availability_window WHERE faculty = ?1 ORDER BY days, start, end")?;
    let mut blocked = db.prepare("SELECT slot FROM availability_blocked_slot WHERE faculty = ?1 ORDER BY slot")?;
    while owners.next()? == State::Row {
        let faculty: String = owners.read(0)?;
        let key = format!("availability/{faculty}").into_bytes();
        let mut availability = FacultyAvailability { faculty, ..Default::default() };
        windows.reset()?;
        windows.bind((1, availability.faculty.as_str()))?;
        while windows.next()? == State::Row {
            availability.windows.push(AvailabilityWindow {
                days: windows.read::<i64, _>(0)? as u32,
                start: windows.read::<i64, _>(1)? as u32,
                end: windows.read::<i64, _>(2)? as u32,
            });
        }
        blocked.reset()?;
        blocked.bind((1, availability.faculty.as_str()))?;
        while blocked.next()? == State::Row {
            availability.blocked_slots.push(blocked.read(0)?);
        }
        insert_record(records, key, Value::Availability(availability))?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let faculty = key
        .strip_prefix(b"availability/")
        .and_then(|name| std::str::from_utf8(name).ok())
        .ok_or_else(|| invalid("invalid availability key"))?;
    delete_availability(db, faculty)
}

fn delete_availability(db: &Connection, faculty: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("DELETE FROM faculty_availability WHERE faculty = ?1")?;
    statement.bind((1, faculty))?;
    statement.next()?;
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    let Value::Availability(availability) = decode(encoded)? else {
        return Err(invalid("invalid availability record"));
    };
    let faculty = availability.faculty.as_str();
    delete_availability(db, faculty)?;
    let mut header = db.prepare("INSERT INTO faculty_availability VALUES (?1)")?;
    header.bind((1, faculty))?;
    header.next()?;
    let mut window = db.prepare("INSERT INTO availability_window VALUES (?1, ?2, ?3, ?4)")?;
    for item in availability.windows {
        window.reset()?;
        window.bind((1, faculty))?;
        window.bind((2, i64::from(item.days)))?;
        window.bind((3, i64::from(item.start)))?;
        window.bind((4, i64::from(item.end)))?;
        window.next()?;
    }
    let mut blocked = db.prepare("INSERT INTO availability_blocked_slot VALUES (?1, ?2)")?;
    for slot in availability.blocked_slots {
        blocked.reset()?;
        blocked.bind((1, faculty))?;
        blocked.bind((2, slot.as_str()))?;
        blocked.next()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{calendar, organization};
    use crate::transactions::Rename;

    #[test]
    fn availability_follows_faculty_and_slot_renames() {
        let db = Connection::open(":memory:").unwrap();
        db.execute("PRAGMA foreign_keys = ON").unwrap();
        for schema in [calendar::SCHEMA, organization::SCHEMA, SCHEMA] {
            db.execute(schema).unwrap();
        }
        db.execute(
            "INSERT INTO department VALUES ('Computing');
             INSERT INTO faculty (name, department) VALUES ('Ada', 'Computing');
             INSERT INTO time_slot VALUES ('M0900', 1, 540, 50);
             INSERT INTO faculty_availability VALUES ('Ada');
             INSERT INTO availability_window VALUES ('Ada', 1, 500, 620);
             INSERT INTO availability_blocked_slot VALUES ('Ada', 'M0900');",
        )
        .unwrap();
        organization::rename(&db, &Rename::Faculty("Ada".into(), "Ada Lovelace".into())).unwrap();
        calendar::rename(&db, &Rename::Slot("M0900".into(), "Monday morning".into())).unwrap();
        let mut records = Records::new();
        load(&db, &mut records).unwrap();
        assert_eq!(
            decode(&records[b"availability/Ada Lovelace".as_slice()]).unwrap(),
            Value::Availability(FacultyAvailability {
                faculty: "Ada Lovelace".into(),
                windows: vec![AvailabilityWindow { days: 1, start: 500, end: 620 }],
                blocked_slots: vec!["Monday morning".into()],
            })
        );
        assert!(db.execute("DELETE FROM time_slot WHERE name = 'Monday morning'").is_err());
        assert!(db.execute("DELETE FROM faculty WHERE name = 'Ada Lovelace'").is_err());
    }
}
