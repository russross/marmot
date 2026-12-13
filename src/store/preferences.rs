//! Relational authored preference lists, in the faculty's request order.
use super::insert_record;
use crate::transactions::{CommitError, Records, decode, invalid};
use crate::wire::record::Value;
use crate::wire::{FacultyPreference, FacultyPreferenceList, PreferenceKind};
use sqlite::{Connection, State};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS faculty_preference_list (
    faculty TEXT PRIMARY KEY REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    days INTEGER NOT NULL CHECK(days BETWEEN 0 AND 127)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS faculty_preference_request (
    faculty TEXT NOT NULL REFERENCES faculty_preference_list(faculty) ON UPDATE CASCADE ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK(position BETWEEN 0 AND 89),
    kind INTEGER NOT NULL CHECK(kind BETWEEN 1 AND 14),
    section TEXT REFERENCES meeting_selector(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    slot TEXT REFERENCES time_slot(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    other_faculty TEXT REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    minutes INTEGER CHECK(minutes BETWEEN 51 AND 720),
    CHECK((kind IN (8, 9)) = (section IS NOT NULL)),
    CHECK((kind = 7) = (slot IS NOT NULL)),
    CHECK((kind = 3) = (other_faculty IS NOT NULL)),
    CHECK((kind BETWEEN 11 AND 14) = (minutes IS NOT NULL)),
    CHECK(faculty <> other_faculty),
    PRIMARY KEY(faculty, position),
    UNIQUE(faculty, position, kind)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS faculty_preference_one_partner
    ON faculty_preference_request(faculty) WHERE kind = 3;
CREATE TABLE IF NOT EXISTS faculty_preference_target (
    faculty TEXT NOT NULL,
    position INTEGER NOT NULL,
    kind INTEGER NOT NULL CHECK(kind IN (8, 9, 10)),
    room_tag TEXT REFERENCES room_tag(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    slot_tag TEXT REFERENCES slot_tag(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    section TEXT REFERENCES meeting_selector(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    ordinal INTEGER NOT NULL CHECK(ordinal >= 0),
    CHECK((kind = 8) = (room_tag IS NOT NULL)),
    CHECK((kind = 9) = (slot_tag IS NOT NULL)),
    CHECK((kind = 10) = (section IS NOT NULL)),
    PRIMARY KEY(faculty, position, ordinal),
    FOREIGN KEY(faculty, position, kind) REFERENCES faculty_preference_request(faculty, position, kind)
        ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS faculty_preference_room_target
    ON faculty_preference_target(faculty, position, room_tag) WHERE room_tag IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS faculty_preference_slot_target
    ON faculty_preference_target(faculty, position, slot_tag) WHERE slot_tag IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS faculty_preference_section_target
    ON faculty_preference_target(faculty, position, section) WHERE section IS NOT NULL;
";

pub(super) fn handles(key: &[u8]) -> bool {
    key.starts_with(b"preferences/")
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut lists = db.prepare("SELECT faculty, days FROM faculty_preference_list")?;
    let mut requests = db.prepare(
        "SELECT position, kind, section, slot, other_faculty, minutes
         FROM faculty_preference_request WHERE faculty = ?1 ORDER BY position",
    )?;
    let mut targets = db.prepare(
        "SELECT coalesce(room_tag, slot_tag, section) AS target
         FROM faculty_preference_target WHERE faculty = ?1 AND position = ?2 ORDER BY target",
    )?;
    while lists.next()? == State::Row {
        let mut list = FacultyPreferenceList {
            faculty: lists.read(0)?,
            days: lists.read::<i64, _>(1)? as u32,
            requests: Vec::new(),
        };
        requests.reset()?;
        requests.bind((1, list.faculty.as_str()))?;
        while requests.next()? == State::Row {
            let mut request = FacultyPreference {
                kind: requests.read::<i64, _>(1)? as i32,
                section: requests.read(2)?,
                slot: requests.read(3)?,
                other_faculty: requests.read(4)?,
                minutes: requests.read::<Option<i64>, _>(5)?.map(|minutes| minutes as u32),
                ..Default::default()
            };
            targets.reset()?;
            targets.bind((1, list.faculty.as_str()))?;
            targets.bind((2, requests.read::<i64, _>(0)?))?;
            while targets.next()? == State::Row {
                request.targets.push(targets.read(0)?);
            }
            list.requests.push(request);
        }
        insert_record(records, format!("preferences/{}", list.faculty).into_bytes(), Value::Preferences(list))?;
    }
    Ok(())
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let faculty = key
        .strip_prefix(b"preferences/")
        .and_then(|name| std::str::from_utf8(name).ok())
        .ok_or_else(|| invalid("invalid preference list key"))?;
    delete_list(db, faculty)
}

fn delete_list(db: &Connection, faculty: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("DELETE FROM faculty_preference_list WHERE faculty = ?1")?;
    statement.bind((1, faculty))?;
    statement.next()?;
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    let Value::Preferences(list) = decode(encoded)? else {
        return Err(invalid("invalid preference list record"));
    };
    let faculty = list.faculty.as_str();
    delete_list(db, faculty)?;
    let mut header = db.prepare("INSERT INTO faculty_preference_list VALUES (?1, ?2)")?;
    header.bind((1, faculty))?;
    header.bind((2, i64::from(list.days)))?;
    header.next()?;
    let mut request = db.prepare("INSERT INTO faculty_preference_request VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
    let mut target = db.prepare("INSERT INTO faculty_preference_target VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
    for (position, item) in list.requests.into_iter().enumerate() {
        let position = position as i64;
        let kind = i64::from(item.kind);
        request.reset()?;
        request.bind((1, faculty))?;
        request.bind((2, position))?;
        request.bind((3, kind))?;
        request.bind((4, item.section.as_deref()))?;
        request.bind((5, item.slot.as_deref()))?;
        request.bind((6, item.other_faculty.as_deref()))?;
        request.bind((7, item.minutes.map(i64::from)))?;
        request.next()?;
        for (ordinal, name) in item.targets.iter().map(String::as_str).enumerate() {
            target.reset()?;
            target.bind((1, faculty))?;
            target.bind((2, position))?;
            target.bind((3, kind))?;
            target.bind((4, (item.kind == PreferenceKind::AvoidSectionInRooms as i32).then_some(name)))?;
            target.bind((5, (item.kind == PreferenceKind::AvoidSectionInTimeSlots as i32).then_some(name)))?;
            target.bind((6, (item.kind == PreferenceKind::UseSameTimePattern as i32).then_some(name)))?;
            target.bind((7, ordinal as i64))?;
            target.next()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{calendar, catalog, facilities, organization, sections};
    use crate::transactions::{Rename, canonical};
    use crate::wire::Record;

    #[test]
    fn interval_limits_and_request_count_match_storage() {
        let db = Connection::open(":memory:").unwrap();
        db.execute("PRAGMA foreign_keys = ON").unwrap();
        for schema in
            [calendar::SCHEMA, facilities::SCHEMA, organization::SCHEMA, catalog::SCHEMA, sections::SCHEMA, SCHEMA]
        {
            db.execute(schema).unwrap();
        }
        db.execute("INSERT INTO department VALUES ('CS'); INSERT INTO faculty (name, department) VALUES ('Ada', 'CS')")
            .unwrap();
        let request = |minutes| FacultyPreference {
            kind: PreferenceKind::AvoidClassClusterLongerThan as i32,
            minutes: Some(minutes),
            ..Default::default()
        };
        let mut list = FacultyPreferenceList { faculty: "Ada".into(), days: 127, requests: vec![request(51); 90] };
        list.requests[89] = request(720);
        let encode = |value| canonical(Record { value: Some(Value::Preferences(value)) });
        save(&db, &encode(list.clone()).unwrap().1).unwrap();
        let mut records = Records::new();
        load(&db, &mut records).unwrap();
        assert_eq!(decode(&records[b"preferences/Ada".as_slice()]).unwrap(), Value::Preferences(list.clone()));
        for minutes in [50, 721] {
            let mut invalid = list.clone();
            invalid.requests[0] = request(minutes);
            assert!(encode(invalid).is_err());
            assert!(db.execute(format!("UPDATE faculty_preference_request SET minutes = {minutes}")).is_err());
        }
        list.requests.push(request(60));
        assert!(encode(list).is_err());
    }

    #[test]
    fn ordered_lists_round_trip_and_follow_foreign_keys() {
        let db = Connection::open(":memory:").unwrap();
        db.execute("PRAGMA foreign_keys = ON").unwrap();
        for schema in
            [calendar::SCHEMA, facilities::SCHEMA, organization::SCHEMA, catalog::SCHEMA, sections::SCHEMA, SCHEMA]
        {
            db.execute(schema).unwrap();
        }
        db.execute(
            "INSERT INTO department VALUES ('Computing');
             INSERT INTO faculty (name, department) VALUES ('Ada', 'Computing'), ('Grace', 'Computing');
             INSERT INTO time_slot VALUES ('M0900', 1, 540, 50);
             INSERT INTO course (code, department, title) VALUES ('CS 1000', 'Computing', 'Intro');
             INSERT INTO section (code, department, course, requires_room, unscheduled)
                 VALUES ('CS 1000-01', 'Computing', 'CS 1000', 0, 0), ('CS 1000-02', 'Computing', 'CS 1000', 0, 0);
             INSERT INTO room_tag VALUES ('Lab');
             INSERT INTO slot_tag VALUES ('Morning');",
        )
        .unwrap();
        let request = |kind: PreferenceKind| FacultyPreference { kind: kind as i32, ..Default::default() };
        let mut list = FacultyPreferenceList {
            faculty: "Ada".into(),
            days: 1,
            requests: vec![
                FacultyPreference { other_faculty: Some("Grace".into()), ..request(PreferenceKind::WantSameDayOffAs) },
                FacultyPreference { slot: Some("M0900".into()), ..request(PreferenceKind::AvoidTimeSlot) },
                FacultyPreference {
                    section: Some("CS 1000-01".into()),
                    targets: vec!["Lab".into()],
                    ..request(PreferenceKind::AvoidSectionInRooms)
                },
                FacultyPreference {
                    section: Some("CS 1000-01".into()),
                    targets: vec!["Morning".into()],
                    ..request(PreferenceKind::AvoidSectionInTimeSlots)
                },
                FacultyPreference {
                    targets: vec!["CS 1000-01".into(), "CS 1000-02".into()],
                    ..request(PreferenceKind::UseSameTimePattern)
                },
            ],
        };
        let empty = FacultyPreferenceList { faculty: "Grace".into(), ..Default::default() };
        for value in [list.clone(), empty.clone()] {
            let (_, encoded) = canonical(Record { value: Some(Value::Preferences(value)) }).unwrap();
            save(&db, &encoded).unwrap();
        }
        organization::rename(&db, &Rename::Faculty("Grace".into(), "Grace Hopper".into())).unwrap();
        calendar::rename(&db, &Rename::Slot("M0900".into(), "M0930".into())).unwrap();
        db.execute("UPDATE room_tag SET name = 'Lab 2' WHERE name = 'Lab'").unwrap();
        sections::rename(&db, "CS 1000-01", "CS 1000-03").unwrap();
        list.requests[2].section = Some("CS 1000-03".into());
        list.requests[3].section = Some("CS 1000-03".into());
        list.requests[4].targets = vec!["CS 1000-02".into(), "CS 1000-03".into()];
        list.requests[0].other_faculty = Some("Grace Hopper".into());
        list.requests[1].slot = Some("M0930".into());
        list.requests[2].targets = vec!["Lab 2".into()];
        let mut records = Records::new();
        load(&db, &mut records).unwrap();
        assert_eq!(decode(&records[b"preferences/Ada".as_slice()]).unwrap(), Value::Preferences(list));
        assert_eq!(
            decode(&records[b"preferences/Grace Hopper".as_slice()]).unwrap(),
            Value::Preferences(FacultyPreferenceList { faculty: "Grace Hopper".into(), ..empty })
        );
        assert!(db.execute("DELETE FROM room_tag WHERE name = 'Lab 2'").is_err());
    }
}
