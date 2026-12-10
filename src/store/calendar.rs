//! Relational calendar and time-option records at the SQLite boundary.
use super::insert_record;
use crate::transactions::{CommitError, Records, Rename, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{Slot, SlotTag, Term};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS term_calendar (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    singleton INTEGER NOT NULL UNIQUE DEFAULT 1 CHECK(singleton = 1),
    start_date TEXT NOT NULL,
    end_date TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS term_holiday (
    term TEXT NOT NULL REFERENCES term_calendar(name) ON UPDATE CASCADE ON DELETE CASCADE,
    date TEXT NOT NULL,
    PRIMARY KEY(term, date)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS time_slot (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    days INTEGER NOT NULL CHECK(days BETWEEN 1 AND 127),
    start INTEGER NOT NULL CHECK(start >= 0),
    duration INTEGER NOT NULL CHECK(duration > 0 AND start + duration <= 1440)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS slot_tag (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS slot_tag_member (
    tag TEXT NOT NULL REFERENCES slot_tag(name) ON UPDATE CASCADE ON DELETE CASCADE,
    slot TEXT NOT NULL REFERENCES time_slot(name) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY(tag, slot)
) STRICT, WITHOUT ROWID;
";

enum Kind<'a> {
    Term,
    Slot(&'a str),
    Tag(&'a str),
}

fn kind(key: &[u8]) -> Option<Kind<'_>> {
    if key == b"term" {
        Some(Kind::Term)
    } else if let Some(name) = key.strip_prefix(b"slot/") {
        std::str::from_utf8(name).ok().map(Kind::Slot)
    } else if let Some(name) = key.strip_prefix(b"slot_tag/") {
        std::str::from_utf8(name).ok().map(Kind::Tag)
    } else {
        None
    }
}

pub(super) fn handles(key: &[u8]) -> bool {
    kind(key).is_some()
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut term = db.prepare("SELECT name, start_date, end_date FROM term_calendar")?;
    if term.next()? == State::Row {
        let mut holidays = db.prepare("SELECT date FROM term_holiday ORDER BY date")?;
        let mut calendar =
            Term { name: term.read(0)?, start_date: term.read(1)?, end_date: term.read(2)?, holidays: vec![] };
        while holidays.next()? == State::Row {
            calendar.holidays.push(holidays.read(0)?);
        }
        insert_record(records, b"term".to_vec(), Value::Term(calendar))?;
    }
    let mut slots = db.prepare("SELECT name, days, start, duration FROM time_slot")?;
    while slots.next()? == State::Row {
        let name: String = slots.read(0)?;
        let key = format!("slot/{name}").into_bytes();
        let slot = Slot {
            name,
            days: slots.read::<i64, _>(1)? as u32,
            start: slots.read::<i64, _>(2)? as u32,
            duration: slots.read::<i64, _>(3)? as u32,
        };
        insert_record(records, key, Value::Slot(slot))?;
    }
    let mut tags = db.prepare("SELECT name FROM slot_tag ORDER BY name")?;
    let mut members = db.prepare("SELECT slot FROM slot_tag_member WHERE tag = ?1 ORDER BY slot")?;
    while tags.next()? == State::Row {
        let name: String = tags.read(0)?;
        members.reset()?;
        members.bind((1, name.as_str()))?;
        let mut slots = Vec::new();
        while members.next()? == State::Row {
            slots.push(members.read(0)?);
        }
        insert_record(records, format!("slot_tag/{name}").into_bytes(), Value::SlotTag(SlotTag { name, slots }))?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let mut statement = match kind(key) {
        Some(Kind::Term) => db.prepare("DELETE FROM term_calendar")?,
        Some(Kind::Slot(name)) => {
            let mut statement = db.prepare("DELETE FROM time_slot WHERE name = ?1")?;
            statement.bind((1, name))?;
            statement
        }
        Some(Kind::Tag(name)) => {
            let mut statement = db.prepare("DELETE FROM slot_tag WHERE name = ?1")?;
            statement.bind((1, name))?;
            statement
        }
        None => return Err(invalid("invalid calendar key")),
    };
    statement.next()?;
    Ok(())
}

pub(super) fn save(db: &Connection, key: &[u8], encoded: &[u8]) -> Result<(), CommitError> {
    match (kind(key), decode(encoded)?) {
        (Some(Kind::Term), Value::Term(term)) => {
            let mut statement = db.prepare(
                "INSERT INTO term_calendar (name, start_date, end_date) VALUES (?1, ?2, ?3)
                ON CONFLICT(name) DO UPDATE SET start_date = excluded.start_date, end_date = excluded.end_date",
            )?;
            statement.bind((1, term.name.as_str()))?;
            statement.bind((2, term.start_date.as_str()))?;
            statement.bind((3, term.end_date.as_str()))?;
            statement.next()?;
            db.execute("DELETE FROM term_holiday")?;
            let mut insert = db.prepare("INSERT INTO term_holiday VALUES (?1, ?2)")?;
            for date in &term.holidays {
                insert.reset()?;
                insert.bind((1, term.name.as_str()))?;
                insert.bind((2, date.as_str()))?;
                insert.next()?;
            }
        }
        (Some(Kind::Slot(name)), Value::Slot(slot)) if name == slot.name => {
            let mut statement = db.prepare("INSERT INTO time_slot VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(name) DO UPDATE SET days = excluded.days, start = excluded.start, duration = excluded.duration")?;
            statement.bind((1, name))?;
            statement.bind((2, i64::from(slot.days)))?;
            statement.bind((3, i64::from(slot.start)))?;
            statement.bind((4, i64::from(slot.duration)))?;
            statement.next()?;
        }
        (Some(Kind::Tag(name)), Value::SlotTag(tag)) if name == tag.name => {
            let mut statement = db.prepare("INSERT INTO slot_tag VALUES (?1) ON CONFLICT DO NOTHING")?;
            statement.bind((1, name))?;
            statement.next()?;
            let mut delete = db.prepare("DELETE FROM slot_tag_member WHERE tag = ?1")?;
            delete.bind((1, name))?;
            delete.next()?;
            let mut insert = db.prepare("INSERT INTO slot_tag_member VALUES (?1, ?2)")?;
            for slot in &tag.slots {
                insert.reset()?;
                insert.bind((1, name))?;
                insert.bind((2, slot.as_str()))?;
                insert.next()?;
            }
        }
        _ => return Err(invalid("invalid calendar record")),
    }
    Ok(())
}

pub(crate) fn rename(db: &Connection, rename: &Rename) -> Result<(), CommitError> {
    if let Rename::Slot(old, new) = rename {
        let mut statement = db.prepare("UPDATE time_slot SET name = ?2 WHERE name = ?1")?;
        statement.bind((1, old.as_str()))?;
        statement.bind((2, new.as_str()))?;
        statement.next()?;
    }
    Ok(())
}

pub(crate) fn rename_tag(db: &Connection, old: &str, new: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("UPDATE slot_tag SET name = ?2 WHERE name = ?1")?;
    statement.bind((1, old))?;
    statement.bind((2, new))?;
    statement.next()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use std::path::Path;

    #[test]
    fn slot_memberships_follow_sql_renames_and_require_live_slots() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .private_transaction(|db| {
                db.execute(
                    "INSERT INTO time_slot VALUES ('M0900', 1, 540, 50);
                        INSERT INTO slot_tag VALUES ('Morning');",
                )?;
                assert!(db.execute("INSERT INTO slot_tag_member VALUES ('Morning', 'missing')").is_err());
                db.execute(
                    "INSERT INTO slot_tag_member VALUES ('Morning', 'M0900');
                        UPDATE time_slot SET name = 'M1000' WHERE name = 'M0900';",
                )?;
                Ok(())
            })
            .unwrap();
        let records = store.records().unwrap();
        assert!(!records.contains_key(b"slot/M0900".as_slice()));
        assert!(matches!(decode(&records[b"slot_tag/Morning".as_slice()]).unwrap(),
            Value::SlotTag(tag) if tag.slots == ["M1000"]));
    }
}
