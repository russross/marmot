//! Relational facilities and room-option records.
use super::insert_record;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{Building, Room, RoomTag};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS building (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0), display_name TEXT
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS room (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    building TEXT REFERENCES building(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    capacity INTEGER NOT NULL CHECK(capacity BETWEEN 0 AND 4294967295)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS room_department (
    room TEXT NOT NULL REFERENCES room(name) ON UPDATE CASCADE ON DELETE CASCADE,
    department TEXT NOT NULL REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY(room,department)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS room_tag (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS room_tag_member (
    tag TEXT NOT NULL REFERENCES room_tag(name) ON UPDATE CASCADE ON DELETE CASCADE,
    room TEXT NOT NULL REFERENCES room(name) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY(tag, room)
) STRICT, WITHOUT ROWID;
";

pub(super) fn handles(key: &[u8]) -> bool {
    [b"building/".as_slice(), b"room/", b"room_tag/"].iter().any(|prefix| key.starts_with(prefix))
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut buildings = db.prepare("SELECT name, display_name FROM building")?;
    while buildings.next()? == State::Row {
        let name: String = buildings.read(0)?;
        insert_record(
            records,
            format!("building/{name}").into_bytes(),
            Value::Building(Building { name, display_name: buildings.read(1)? }),
        )?;
    }
    let mut rooms = db.prepare("SELECT name, building, capacity FROM room")?;
    let mut grants = db.prepare("SELECT department FROM room_department WHERE room=?1 ORDER BY department")?;
    while rooms.next()? == State::Row {
        let name: String = rooms.read(0)?;
        grants.reset()?;
        grants.bind((1, name.as_str()))?;
        let mut departments = Vec::new();
        while grants.next()? == State::Row {
            departments.push(grants.read(0)?);
        }
        let room = Room {
            departments,
            name,
            building: rooms.read::<Option<String>, _>(1)?.unwrap_or_default(),
            capacity: rooms.read::<i64, _>(2)? as u32,
        };
        insert_record(records, format!("room/{}", room.name).into_bytes(), Value::Room(room))?;
    }
    let mut tags = db.prepare("SELECT name FROM room_tag")?;
    let mut members = db.prepare("SELECT room FROM room_tag_member WHERE tag = ?1 ORDER BY room")?;
    while tags.next()? == State::Row {
        let name: String = tags.read(0)?;
        members.reset()?;
        members.bind((1, name.as_str()))?;
        let mut rooms = Vec::new();
        while members.next()? == State::Row {
            rooms.push(members.read(0)?);
        }
        insert_record(records, format!("room_tag/{name}").into_bytes(), Value::RoomTag(RoomTag { name, rooms }))?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let (kind, name) = std::str::from_utf8(key)
        .ok()
        .and_then(|key| key.split_once('/'))
        .ok_or_else(|| invalid("invalid facility key"))?;
    let mut statement = db.prepare(match kind {
        "building" => "DELETE FROM building WHERE name = ?1",
        "room" => "DELETE FROM room WHERE name = ?1",
        "room_tag" => "DELETE FROM room_tag WHERE name = ?1",
        _ => return Err(invalid("invalid facility key")),
    })?;
    statement.bind((1, name))?;
    statement.next()?;
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    match decode(encoded)? {
        Value::Building(building) => {
            let mut statement = db.prepare("INSERT INTO building VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET display_name=excluded.display_name")?;
            statement.bind((1, building.name.as_str()))?;
            statement.bind((2, building.display_name.as_deref()))?;
            statement.next()?;
        }
        Value::Room(room) => {
            let mut statement = db.prepare(
                "INSERT INTO room VALUES (?1, ?2, ?3)
                ON CONFLICT(name) DO UPDATE SET building = excluded.building, capacity = excluded.capacity",
            )?;
            statement.bind((1, room.name.as_str()))?;
            statement.bind((2, (!room.building.is_empty()).then_some(room.building.as_str())))?;
            statement.bind((3, i64::from(room.capacity)))?;
            statement.next()?;
            let mut clear = db.prepare("DELETE FROM room_department WHERE room=?1")?;
            clear.bind((1, room.name.as_str()))?;
            clear.next()?;
            let mut grant = db.prepare("INSERT INTO room_department VALUES (?1,?2)")?;
            for department in &room.departments {
                grant.reset()?;
                grant.bind((1, room.name.as_str()))?;
                grant.bind((2, department.as_str()))?;
                grant.next()?;
            }
        }
        Value::RoomTag(tag) => {
            let mut statement = db.prepare("INSERT INTO room_tag VALUES (?1) ON CONFLICT DO NOTHING")?;
            statement.bind((1, tag.name.as_str()))?;
            statement.next()?;
            let mut delete = db.prepare("DELETE FROM room_tag_member WHERE tag = ?1")?;
            delete.bind((1, tag.name.as_str()))?;
            delete.next()?;
            let mut insert = db.prepare("INSERT INTO room_tag_member VALUES (?1, ?2)")?;
            for room in &tag.rooms {
                insert.reset()?;
                insert.bind((1, tag.name.as_str()))?;
                insert.bind((2, room.as_str()))?;
                insert.next()?;
            }
        }
        _ => return Err(invalid("invalid facility record")),
    }
    Ok(())
}

pub(crate) fn rename(db: &Connection, old: &str, new: &str) -> Result<(), CommitError> {
    let Some((kind, old)) = old.split_once('/') else { return Ok(()) };
    let Some((kind_after, new)) = new.split_once('/') else { return Ok(()) };
    if kind != kind_after {
        return Ok(());
    }
    let sql = match kind {
        "building" => "UPDATE building SET name = ?2 WHERE name = ?1",
        "room" => "UPDATE room SET name = ?2 WHERE name = ?1",
        "room_tag" => "UPDATE room_tag SET name = ?2 WHERE name = ?1",
        _ => return Ok(()),
    };
    let mut statement = db.prepare(sql)?;
    statement.bind((1, old))?;
    statement.bind((2, new))?;
    statement.next()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facilities_renames_cascade_to_rooms_and_tag_memberships() {
        let db = Connection::open(":memory:").unwrap();
        db.execute("PRAGMA foreign_keys = ON").unwrap();
        db.execute("CREATE TABLE department(name TEXT PRIMARY KEY)").unwrap();
        db.execute(SCHEMA).unwrap();
        db.execute(
            "INSERT INTO building(name) VALUES ('Smith');
             INSERT INTO room VALUES ('Smith 101', 'Smith', 30);
             INSERT INTO room_tag VALUES ('Lab');
             INSERT INTO room_tag_member VALUES ('Lab', 'Smith 101');",
        )
        .unwrap();
        rename(&db, "building/Smith", "building/Smith Hall").unwrap();
        rename(&db, "room/Smith 101", "room/Smith 102").unwrap();
        rename(&db, "room_tag/Lab", "room_tag/Laboratory").unwrap();
        let mut records = Records::new();
        load(&db, &mut records).unwrap();
        assert_eq!(
            decode(&records[b"room/Smith 102".as_slice()]).unwrap(),
            Value::Room(Room {
                name: "Smith 102".into(),
                building: "Smith Hall".into(),
                capacity: 30,
                departments: vec![]
            })
        );
        assert_eq!(
            decode(&records[b"room_tag/Laboratory".as_slice()]).unwrap(),
            Value::RoomTag(RoomTag { name: "Laboratory".into(), rooms: vec!["Smith 102".into()] })
        );
    }
}
