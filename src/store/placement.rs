//! Placement presence, raw assignments, and solver metadata.
use super::insert_record;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{Assignment, Placement, SolveMetadata};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS placement (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS assignment (
    section TEXT PRIMARY KEY CHECK(length(trim(section)) > 0),
    slot TEXT NOT NULL,
    room TEXT,
    placement INTEGER NOT NULL DEFAULT 1 REFERENCES placement(singleton) DEFERRABLE INITIALLY DEFERRED
        CHECK(placement = 1)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS solve_metadata (
    placement INTEGER PRIMARY KEY REFERENCES placement(singleton) DEFERRABLE INITIALLY DEFERRED
        CHECK(placement = 1),
    comment TEXT NOT NULL,
    objective_hash BLOB NOT NULL,
    assignment_hash BLOB NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS solve_optimum_count (
    placement INTEGER NOT NULL REFERENCES solve_metadata(placement) ON DELETE CASCADE,
    priority INTEGER NOT NULL CHECK(priority >= 0),
    count INTEGER NOT NULL CHECK(count BETWEEN -2147483648 AND 2147483647),
    PRIMARY KEY(placement, priority)
) STRICT, WITHOUT ROWID;
";

pub(super) fn handles(key: &[u8]) -> bool {
    matches!(key, b"placement" | b"solve_metadata") || key.starts_with(b"assignment/")
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    if db.prepare("SELECT singleton FROM placement")?.next()? == State::Row {
        insert_record(records, b"placement".to_vec(), Value::Placement(Placement {}))?;
    }
    let mut assignments = db.prepare("SELECT section, slot, room FROM assignment")?;
    while assignments.next()? == State::Row {
        let assignment =
            Assignment { section: assignments.read(0)?, slot: assignments.read(1)?, room: assignments.read(2)? };
        insert_record(
            records,
            format!("assignment/{}", assignment.section).into_bytes(),
            Value::Assignment(assignment),
        )?;
    }
    let mut metadata = db.prepare("SELECT comment, objective_hash, assignment_hash FROM solve_metadata")?;
    if metadata.next()? == State::Row {
        let mut value = SolveMetadata {
            comment: metadata.read(0)?,
            objective_hash: metadata.read(1)?,
            assignment_hash: metadata.read(2)?,
            ..Default::default()
        };
        let mut counts = db.prepare("SELECT count FROM solve_optimum_count ORDER BY priority")?;
        while counts.next()? == State::Row {
            value.optimum_score_prefix.push(counts.read::<i64, _>(0)? as i32);
        }
        insert_record(records, b"solve_metadata".to_vec(), Value::SolveMetadata(value))?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    match key {
        b"placement" => db.execute("DELETE FROM placement")?,
        b"solve_metadata" => db.execute("DELETE FROM solve_metadata")?,
        _ => {
            let section = key
                .strip_prefix(b"assignment/")
                .and_then(|name| std::str::from_utf8(name).ok())
                .ok_or_else(|| invalid("invalid assignment key"))?;
            let mut statement = db.prepare("DELETE FROM assignment WHERE section = ?1")?;
            statement.bind((1, section))?;
            statement.next()?;
        }
    }
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    match decode(encoded)? {
        Value::Placement(_) => db.execute("INSERT INTO placement VALUES (1) ON CONFLICT DO NOTHING")?,
        Value::Assignment(value) => {
            let mut statement = db.prepare(
                "INSERT INTO assignment (section, slot, room) VALUES (?1, ?2, ?3)
                 ON CONFLICT(section) DO UPDATE SET slot = excluded.slot, room = excluded.room",
            )?;
            statement.bind((1, value.section.as_str()))?;
            statement.bind((2, value.slot.as_str()))?;
            statement.bind((3, value.room.as_deref()))?;
            statement.next()?;
        }
        Value::SolveMetadata(value) => {
            let mut statement = db.prepare(
                "INSERT INTO solve_metadata VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT(placement) DO UPDATE SET comment = excluded.comment,
                 objective_hash = excluded.objective_hash, assignment_hash = excluded.assignment_hash",
            )?;
            statement.bind((1, value.comment.as_str()))?;
            statement.bind((2, value.objective_hash.as_slice()))?;
            statement.bind((3, value.assignment_hash.as_slice()))?;
            statement.next()?;
            db.execute("DELETE FROM solve_optimum_count")?;
            let mut count = db.prepare("INSERT INTO solve_optimum_count VALUES (1, ?1, ?2)")?;
            for (priority, score) in value.optimum_score_prefix.into_iter().enumerate() {
                count.reset()?;
                count.bind((1, priority as i64))?;
                count.bind((2, i64::from(score)))?;
                count.next()?;
            }
        }
        _ => return Err(invalid("invalid placement record")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Record;
    use prost::Message;

    #[test]
    fn empty_placement_and_raw_invalid_assignments_round_trip() {
        let db = Connection::open(":memory:").unwrap();
        db.execute("PRAGMA foreign_keys = ON").unwrap();
        db.execute(SCHEMA).unwrap();
        let mut records = Records::new();
        load(&db, &mut records).unwrap();
        assert!(records.is_empty());
        let encode = |value| Record { value: Some(value) }.encode_to_vec();
        let placement = encode(Value::Placement(Placement {}));
        let assignment = encode(Value::Assignment(Assignment {
            section: "Removed section".into(),
            slot: "Removed slot".into(),
            room: Some("Removed room".into()),
        }));
        assert!(save(&db, &assignment).is_err());
        save(&db, &placement).unwrap();
        load(&db, &mut records).unwrap();
        assert_eq!(records, Records::from([(b"placement".to_vec(), placement)]));
        save(&db, &assignment).unwrap();
        let metadata = encode(Value::SolveMetadata(SolveMetadata {
            comment: "reviewed".into(),
            objective_hash: vec![1; 32],
            assignment_hash: vec![2; 32],
            optimum_score_prefix: vec![0, 2, 1],
        }));
        save(&db, &metadata).unwrap();
        records.clear();
        load(&db, &mut records).unwrap();
        assert_eq!(records[b"assignment/Removed section".as_slice()], assignment);
        assert_eq!(records[b"solve_metadata".as_slice()], metadata);
        assert!(delete(&db, b"placement").is_err());
    }
}
