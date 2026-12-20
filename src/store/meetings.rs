//! Physical meetings and per-registration commitments.
use super::insert_record;
use crate::transactions::{CommitError, Records, decode, invalid, meetings::split_key, shared_participants};
use crate::wire::{
    FacultyEffect, FacultyOverlap, FacultyRoster, Meeting, Record, RoomException, SectionMeeting, record::Value,
};
use prost::Message;
use sqlite::{Connection, State};
use std::collections::BTreeMap;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meeting_sequence (
    kind TEXT PRIMARY KEY CHECK(kind IN ('meeting','join')),
    high INTEGER NOT NULL CHECK(high>=0)
) STRICT, WITHOUT ROWID;
INSERT OR IGNORE INTO meeting_sequence VALUES ('meeting',0),('join',0);
CREATE TABLE IF NOT EXISTS meeting (
 code TEXT PRIMARY KEY,
 owner TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 number INTEGER NOT NULL CHECK(number BETWEEN 1 AND 4294967295),
 requires_room INTEGER NOT NULL CHECK(requires_room IN (0,1)),
 display_only INTEGER NOT NULL CHECK(display_only IN (0,1)),
 contact_hours REAL CHECK(contact_hours>=0),
 schedule_type TEXT,
 reason TEXT NOT NULL,
 manager TEXT REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 UNIQUE(owner,number)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS section_meeting (
 code TEXT PRIMARY KEY,
 listing TEXT NOT NULL REFERENCES section(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 number INTEGER NOT NULL CHECK(number BETWEEN 1 AND 4294967295),
 explicit_attendance INTEGER NOT NULL CHECK(explicit_attendance IN (0,1)),
 contact INTEGER CHECK(contact IN (0,1)),
 within_section INTEGER CHECK(within_section IN (0,1)),
 curriculum INTEGER CHECK(curriculum IN (0,1)),
 matching INTEGER CHECK(matching IN (0,1)),
 reason TEXT NOT NULL,
 meeting_id INTEGER CHECK(meeting_id>0),
 UNIQUE(listing,number)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS stable_member ON section_meeting(meeting_id);
CREATE TABLE IF NOT EXISTS meeting_join (
 id INTEGER PRIMARY KEY CHECK(id>0),
 schedule_id INTEGER NOT NULL UNIQUE REFERENCES section_meeting(meeting_id) DEFERRABLE INITIALLY DEFERRED,
 manager TEXT REFERENCES department(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 cross_listed INTEGER NOT NULL CHECK(cross_listed IN (0,1))
) STRICT;
CREATE TABLE IF NOT EXISTS meeting_join_member (
 meeting_id INTEGER PRIMARY KEY REFERENCES section_meeting(meeting_id) ON DELETE CASCADE,
 join_id INTEGER NOT NULL REFERENCES meeting_join(id) ON DELETE CASCADE,
 contained INTEGER NOT NULL CHECK(contained IN (0,1))
) STRICT;
CREATE VIEW IF NOT EXISTS meeting_join_schedule AS
 SELECT j.id,m.code AS schedule,j.manager,j.cross_listed
 FROM meeting_join j JOIN section_meeting m ON m.meeting_id=j.schedule_id;
CREATE TRIGGER IF NOT EXISTS meeting_owner_rename AFTER UPDATE OF owner ON meeting BEGIN
    UPDATE meeting SET code=NEW.owner || '.' || NEW.number WHERE code=OLD.code;
END;
CREATE TRIGGER IF NOT EXISTS membership_listing_rename AFTER UPDATE OF listing ON section_meeting BEGIN
    UPDATE section_meeting SET code=NEW.listing || '.' || NEW.number WHERE code=OLD.code;
END;
CREATE TRIGGER IF NOT EXISTS add_membership_selector AFTER INSERT ON section_meeting BEGIN
    INSERT INTO meeting_selector VALUES (NEW.code);
END;
CREATE TRIGGER IF NOT EXISTS rename_membership_selector AFTER UPDATE OF code ON section_meeting BEGIN
    UPDATE meeting_selector SET code=NEW.code WHERE code=OLD.code;
END;
CREATE TRIGGER IF NOT EXISTS remove_membership_selector AFTER DELETE ON section_meeting BEGIN
    DELETE FROM meeting_selector WHERE code=OLD.code;
END;
CREATE TABLE IF NOT EXISTS meeting_effect (
 meeting TEXT NOT NULL REFERENCES meeting(code) ON UPDATE CASCADE ON DELETE CASCADE,
 faculty TEXT NOT NULL REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 skip_windows INTEGER NOT NULL CHECK(skip_windows IN (0,1)),
 skip_occupancy INTEGER NOT NULL CHECK(skip_occupancy IN (0,1)),
 skip_preferences INTEGER NOT NULL CHECK(skip_preferences IN (0,1)),
 PRIMARY KEY(meeting,faculty)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS faculty_exception (
 meeting TEXT NOT NULL REFERENCES meeting(code) ON UPDATE CASCADE ON DELETE CASCADE,
 faculty TEXT NOT NULL REFERENCES faculty(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 other TEXT NOT NULL REFERENCES meeting(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 reason TEXT NOT NULL CHECK(length(trim(reason))>0),
 PRIMARY KEY(meeting,faculty,other)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS room_exception (
 meeting TEXT NOT NULL REFERENCES meeting(code) ON UPDATE CASCADE ON DELETE CASCADE,
 room TEXT NOT NULL REFERENCES room(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 other TEXT NOT NULL REFERENCES meeting(code) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
 reason TEXT NOT NULL CHECK(length(trim(reason))>0),
 contained INTEGER NOT NULL CHECK(contained IN (0,1)),
 PRIMARY KEY(meeting,room,other)
) STRICT, WITHOUT ROWID;
";

const OPTIONS: [(&str, &str); 5] = [
    ("meeting_room", "room"),
    ("meeting_slot", "time_slot"),
    ("meeting_room_tag", "room_tag"),
    ("meeting_slot_tag", "slot_tag"),
    ("meeting_staff", "faculty"),
];
const ATTENDANCE: &str = "membership_attendee";

pub(super) fn create(db: &Connection) -> Result<(), CommitError> {
    db.execute(SCHEMA)?;
    db.execute(include_str!("migrations/011-options.sql"))?;
    for (table, target) in OPTIONS.into_iter().chain([(ATTENDANCE, "faculty")]) {
        let parent = if table == ATTENDANCE { "section_meeting" } else { "meeting" };
        db.execute(format!(
            "CREATE TABLE IF NOT EXISTS {table} (
        code TEXT NOT NULL REFERENCES {parent}(code) ON UPDATE CASCADE ON DELETE CASCADE,
        target TEXT NOT NULL REFERENCES {target}(name) ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
        PRIMARY KEY(code,target)
    ) STRICT, WITHOUT ROWID;"
        ))?;
    }
    Ok(())
}

fn options(m: &mut Meeting) -> [&mut Vec<String>; 5] {
    [&mut m.rooms, &mut m.slots, &mut m.room_tags, &mut m.slot_tags, &mut m.additional_faculty]
}

/// Allocate inside the same immediate transaction as the optimistic comparison,
/// after renames have been expanded. Drafts can only refer to new local selectors.
pub(crate) fn assign_ids(
    db: &Connection,
    base: &Records,
    records: &mut Records,
    renames: &[(String, String)],
) -> Result<bool, CommitError> {
    let old_keys: BTreeMap<_, _> = renames.iter().map(|(old, new)| (new.as_bytes(), old.as_bytes())).collect();
    let joins = shared_participants(records)?;
    let mut changed = false;
    let mut allocate = db.prepare("UPDATE meeting_sequence SET high=high+1 WHERE kind=?1 RETURNING high")?;
    for (key, bytes) in records.iter_mut().filter(|(k, _)| handles(k)) {
        if base.get(key) == Some(bytes) && key.starts_with(b"section_meeting/") {
            continue;
        }
        let previous = base
            .get(old_keys.get(key.as_slice()).copied().unwrap_or(key.as_slice()))
            .map(|old| decode(old))
            .transpose()?;
        let mut value = decode(bytes)?;
        let (kind, id, old, needed) = match (&mut value, previous) {
            (Value::SectionMeeting(m), Some(Value::SectionMeeting(old))) => {
                ("meeting", &mut m.meeting_id, old.meeting_id, true)
            }
            (Value::SectionMeeting(m), None) => ("meeting", &mut m.meeting_id, None, true),
            (Value::Meeting(m), Some(Value::Meeting(old))) => {
                ("join", &mut m.join_id, old.join_id, joins.contains_key(&m.code))
            }
            (Value::Meeting(m), None) => ("join", &mut m.join_id, None, joins.contains_key(&m.code)),
            _ => return Err(invalid("invalid meeting identity change")),
        };
        if *id != old {
            return Err(invalid("meeting and join IDs are server assigned"));
        }
        if needed == id.is_some() {
            continue;
        }
        *id = if needed {
            allocate.reset()?;
            allocate.bind((1, kind))?;
            if allocate.next()? != State::Row {
                return Err(invalid("missing meeting sequence"));
            }
            let next = allocate.read::<i64, _>(0)?;
            allocate.next()?;
            Some(next.to_string())
        } else {
            None
        };
        *bytes = Record { value: Some(value) }.encode_to_vec();
        changed = true;
    }
    Ok(changed)
}

pub(super) fn handles(key: &[u8]) -> bool {
    key.starts_with(b"meeting/") || key.starts_with(b"section_meeting/")
}

pub(super) fn delete(db: &Connection, key: &[u8]) -> Result<(), CommitError> {
    let (table, code) = std::str::from_utf8(key)
        .ok()
        .and_then(|k| k.split_once('/'))
        .filter(|(t, _)| matches!(*t, "meeting" | "section_meeting"))
        .ok_or_else(|| invalid("invalid meeting record key"))?;
    let mut stmt = db.prepare(format!("DELETE FROM {table} WHERE code=?"))?;
    stmt.bind((1, code))?;
    stmt.next()?;
    Ok(())
}

fn save_set(db: &Connection, table: &str, code: &str, names: &[String]) -> Result<(), CommitError> {
    let mut clear = db.prepare(format!("DELETE FROM {table} WHERE code=?"))?;
    clear.bind((1, code))?;
    clear.next()?;
    let mut insert = db.prepare(format!("INSERT INTO {table} VALUES (?,?)"))?;
    for name in names {
        insert.reset()?;
        insert.bind((1, code))?;
        insert.bind((2, name.as_str()))?;
        insert.next()?;
    }
    Ok(())
}

pub(super) fn save(db: &Connection, encoded: &[u8]) -> Result<(), CommitError> {
    match decode(encoded)? {
        Value::SectionMeeting(link) => {
            let (listing, number) = split_key(&link.code)?;
            let mut row=db.prepare("INSERT INTO section_meeting VALUES (?,?,?,?,?,?,?,?,?,?)
    ON CONFLICT(code) DO UPDATE SET explicit_attendance=excluded.explicit_attendance,
    contact=excluded.contact,within_section=excluded.within_section,curriculum=excluded.curriculum,matching=excluded.matching,reason=excluded.reason,meeting_id=excluded.meeting_id")?;
            row.bind((1, link.code.as_str()))?;
            row.bind((2, listing))?;
            row.bind((3, i64::from(number)))?;
            row.bind((4, i64::from(link.attending_faculty.is_some())))?;
            row.bind((5, link.counts_toward_contact.map(i64::from)))?;
            row.bind((6, link.within_section.map(i64::from)))?;
            row.bind((7, link.participates_in_curriculum.map(i64::from)))?;
            row.bind((8, link.participates_in_matching.map(i64::from)))?;
            row.bind((9, link.reason.as_str()))?;
            row.bind((10, link.meeting_id.as_deref()))?;
            row.next()?;
            save_set(db, "member_rooms", &link.code, &link.rooms)?;
            save_set(db, "member_slots", &link.code, &link.slots)?;
            save_set(db, "member_room_tags", &link.code, &link.room_tags)?;
            save_set(db, "member_slot_tags", &link.code, &link.slot_tags)?;
            save_set(db, ATTENDANCE, &link.code, &link.attending_faculty.unwrap_or_default().names)?;
        }
        Value::Meeting(mut m) => {
            let code = m.code.clone();
            let (owner, number) = split_key(&code)?;
            let mut row = db.prepare(
                "INSERT INTO meeting VALUES (?,?,?,?,?,?,?,?,?) ON CONFLICT(code) DO UPDATE SET
    requires_room=excluded.requires_room,display_only=excluded.display_only,contact_hours=excluded.contact_hours,
    schedule_type=excluded.schedule_type,reason=excluded.reason,manager=excluded.manager",
            )?;
            row.bind((1, code.as_str()))?;
            row.bind((2, owner))?;
            row.bind((3, i64::from(number)))?;
            row.bind((4, i64::from(m.requires_room)))?;
            row.bind((5, i64::from(m.display_only)))?;
            row.bind((6, m.contact_hours))?;
            row.bind((7, m.schedule_type.as_deref()))?;
            row.bind((8, m.reason.as_str()))?;
            row.bind((9, m.manager.as_deref().filter(|_| m.join_id.is_none())))?;
            row.next()?;
            for ((table, _), names) in OPTIONS.into_iter().zip(options(&mut m)) {
                save_set(db, table, &code, names)?;
            }
            for table in ["meeting_effect", "faculty_exception", "room_exception"] {
                let mut clear = db.prepare(format!("DELETE FROM {table} WHERE meeting=?"))?;
                clear.bind((1, code.as_str()))?;
                clear.next()?;
            }
            for effect in m.effects {
                let mut insert = db.prepare("INSERT INTO meeting_effect VALUES (?,?,?,?,?)")?;
                insert.bind((1, code.as_str()))?;
                insert.bind((2, effect.faculty.as_str()))?;
                insert.bind((3, i64::from(effect.skip_windows)))?;
                insert.bind((4, i64::from(effect.skip_occupancy)))?;
                insert.bind((5, i64::from(effect.skip_preferences)))?;
                insert.next()?;
            }
            for (contained, target, other, reason) in m
                .overlaps
                .into_iter()
                .map(|e| (None, e.faculty, e.other, e.reason))
                .chain(m.room_exceptions.into_iter().map(|e| (Some(e.contained), e.room, e.other, e.reason)))
            {
                let mut insert = db.prepare(if contained.is_some() {
                    "INSERT INTO room_exception VALUES (?,?,?,?,?)"
                } else {
                    "INSERT INTO faculty_exception VALUES (?,?,?,?)"
                })?;
                if let Some(flag) = contained {
                    insert.bind((5, i64::from(flag)))?;
                }
                insert.bind((1, code.as_str()))?;
                insert.bind((2, target.as_str()))?;
                insert.bind((3, other.as_str()))?;
                insert.bind((4, reason.as_str()))?;
                insert.next()?;
            }
        }
        _ => return Err(invalid("expected meeting or membership")),
    }
    Ok(())
}

fn load_set(db: &Connection, table: &str, code: &str) -> Result<Vec<String>, CommitError> {
    let mut query = db.prepare(format!("SELECT target FROM {table} WHERE code=? ORDER BY target"))?;
    query.bind((1, code))?;
    let mut names = Vec::new();
    while query.next()? == State::Row {
        names.push(query.read(0)?);
    }
    Ok(names)
}

/// Reconcile the authored join membership after meeting and component rows have been saved.
pub(super) fn sync_join_members(db: &Connection, base: &Records, records: &Records) -> Result<(), CommitError> {
    let changed =
        |left: &Records, right: &Records| left.iter().any(|(key, value)| handles(key) && right.get(key) != Some(value));
    if !changed(base, records) && !changed(records, base) {
        return Ok(());
    }
    db.execute("DELETE FROM meeting_join")?;
    let mut join = db.prepare(
        "INSERT INTO meeting_join (id,schedule_id,manager,cross_listed)
        VALUES (?1,(SELECT meeting_id FROM section_meeting WHERE code=?2),?3,?4)",
    )?;
    for (_, bytes) in records.range(b"meeting/".to_vec()..).take_while(|(key, _)| key.starts_with(b"meeting/")) {
        let Value::Meeting(meeting) = decode(bytes)? else {
            return Err(invalid("invalid meeting record"));
        };
        if let Some(id) = meeting.join_id {
            join.reset()?;
            join.bind((1, id.as_str()))?;
            join.bind((2, meeting.code.as_str()))?;
            join.bind((3, meeting.manager.as_deref()))?;
            join.bind((4, i64::from(meeting.cross_listed)))?;
            join.next()?;
        }
    }
    let mut insert = db.prepare(
        "INSERT INTO meeting_join_member
        SELECT ?1,id,?3 FROM meeting_join_schedule WHERE schedule=?2",
    )?;
    for (_, bytes) in
        records.range(b"section_meeting/".to_vec()..).take_while(|(key, _)| key.starts_with(b"section_meeting/"))
    {
        let Value::SectionMeeting(member) = decode(bytes)? else {
            return Err(invalid("invalid meeting membership"));
        };
        insert.reset()?;
        insert.bind((1, member.meeting_id.as_deref()))?;
        insert.bind((2, member.meeting.as_str()))?;
        insert.bind((3, i64::from(member.contained)))?;
        insert.next()?;
    }
    Ok(())
}

pub(super) fn load(db: &Connection, records: &mut Records) -> Result<(), CommitError> {
    let mut links = db.prepare(
        "SELECT m.code,coalesce(j.schedule,m.code),m.explicit_attendance,m.contact,m.within_section,
        m.curriculum,m.matching,m.reason,m.meeting_id,coalesce(x.contained,0) FROM section_meeting m
        LEFT JOIN meeting_join_member x ON x.meeting_id=m.meeting_id LEFT JOIN meeting_join_schedule j ON j.id=x.join_id",
    )?;
    while links.next()? == State::Row {
        let code: String = links.read(0)?;
        let attending_faculty = if links.read::<i64, _>(2)? != 0 {
            Some(FacultyRoster { names: load_set(db, ATTENDANCE, &code)? })
        } else {
            None
        };
        let link = SectionMeeting {
            contained: links.read::<i64, _>(9)? != 0,
            rooms: load_set(db, "member_rooms", &code)?,
            slots: load_set(db, "member_slots", &code)?,
            room_tags: load_set(db, "member_room_tags", &code)?,
            slot_tags: load_set(db, "member_slot_tags", &code)?,
            code,
            meeting: links.read(1)?,
            attending_faculty,
            counts_toward_contact: links.read::<Option<i64>, _>(3)?.map(|n| n != 0),
            within_section: links.read::<Option<i64>, _>(4)?.map(|n| n != 0),
            participates_in_curriculum: links.read::<Option<i64>, _>(5)?.map(|n| n != 0),
            participates_in_matching: links.read::<Option<i64>, _>(6)?.map(|n| n != 0),
            reason: links.read(7)?,
            meeting_id: links.read::<Option<i64>, _>(8)?.map(|id| id.to_string()),
        };
        insert_record(records, format!("section_meeting/{}", link.code).into_bytes(), Value::SectionMeeting(link))?;
    }
    let mut rows = db.prepare(
        "SELECT m.code,m.requires_room,m.display_only,m.contact_hours,m.schedule_type,m.reason,
                coalesce(j.cross_listed,0),coalesce(j.manager,m.manager),j.id
         FROM meeting m LEFT JOIN meeting_join_schedule j ON j.schedule=m.code",
    )?;
    let mut effects=db.prepare("SELECT faculty,skip_windows,skip_occupancy,skip_preferences FROM meeting_effect WHERE meeting=? ORDER BY faculty")?;
    let mut faculty =
        db.prepare("SELECT faculty,other,reason FROM faculty_exception WHERE meeting=? ORDER BY faculty,other")?;
    let mut rooms =
        db.prepare("SELECT room,other,reason,contained FROM room_exception WHERE meeting=? ORDER BY room,other")?;
    while rows.next()? == State::Row {
        let code: String = rows.read(0)?;
        let mut m = Meeting {
            code: code.clone(),
            requires_room: rows.read::<i64, _>(1)? != 0,
            display_only: rows.read::<i64, _>(2)? != 0,
            contact_hours: rows.read(3)?,
            schedule_type: rows.read(4)?,
            reason: rows.read(5)?,
            cross_listed: rows.read::<i64, _>(6)? != 0,
            manager: rows.read(7)?,
            join_id: rows.read::<Option<i64>, _>(8)?.map(|id| id.to_string()),
            ..Default::default()
        };
        for ((table, _), names) in OPTIONS.into_iter().zip(options(&mut m)) {
            *names = load_set(db, table, &code)?;
        }
        for query in [&mut effects, &mut faculty, &mut rooms] {
            query.reset()?;
            query.bind((1, code.as_str()))?;
        }
        while effects.next()? == State::Row {
            m.effects.push(FacultyEffect {
                faculty: effects.read(0)?,
                skip_windows: effects.read::<i64, _>(1)? != 0,
                skip_occupancy: effects.read::<i64, _>(2)? != 0,
                skip_preferences: effects.read::<i64, _>(3)? != 0,
            });
        }
        while faculty.next()? == State::Row {
            m.overlaps.push(FacultyOverlap {
                faculty: faculty.read(0)?,
                other: faculty.read(1)?,
                reason: faculty.read(2)?,
            });
        }
        while rooms.next()? == State::Row {
            m.room_exceptions.push(RoomException {
                room: rooms.read(0)?,
                other: rooms.read(1)?,
                reason: rooms.read(2)?,
                contained: rooms.read::<i64, _>(3)? != 0,
            });
        }
        insert_record(records, format!("meeting/{code}").into_bytes(), Value::Meeting(m))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, sections};
    use crate::transactions::canonical;

    use std::path::Path;

    #[test]
    fn identities_survive_renames_and_never_recycle_after_deletion() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .private_transaction(|db| {
                db.execute("UPDATE meeting_sequence SET high=9007199254740992 WHERE kind='meeting'")?;
                let member = |code: &str, id: Option<&str>| {
                    let value = Value::SectionMeeting(SectionMeeting {
                        code: code.into(),
                        meeting: code.into(),
                        meeting_id: id.map(str::to_owned),
                        ..Default::default()
                    });
                    Records::from([(
                        format!("section_meeting/{code}").into_bytes(),
                        Record { value: Some(value) }.encode_to_vec(),
                    )])
                };
                let empty = Records::new();
                let mut first = member("CS-01.1", None);
                assert!(assign_ids(db, &empty, &mut first, &[])?);
                assert_eq!(first, member("CS-01.1", Some("9007199254740993")));
                let mut renamed = member("CS-02.1", Some("9007199254740993"));
                assert!(!assign_ids(
                    db,
                    &first,
                    &mut renamed,
                    &[("section_meeting/CS-01.1".into(), "section_meeting/CS-02.1".into())]
                )?);
                assert!(assign_ids(db, &empty, &mut renamed, &[]).is_err());
                let mut recreated = member("CS-02.1", None);
                assert!(assign_ids(db, &empty, &mut recreated, &[])?);
                assert_eq!(recreated, member("CS-02.1", Some("9007199254740994")));
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn membership_round_trip_distinguishes_empty_inherited_and_explicit() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .private_transaction(|db| {
                db.execute(
                    "INSERT INTO department VALUES ('CS');
        INSERT INTO course(code,department,title) VALUES ('CS 1000','CS','Intro');
        INSERT INTO faculty(name,department) VALUES ('Ada','CS');
        INSERT INTO section(code,course,unscheduled) VALUES ('A','CS 1000',0);",
                )?;
                let mut expected = Records::new();
                for (number, attendance) in [(1, None), (3, Some(vec![])), (u32::MAX, Some(vec!["Ada".to_owned()]))] {
                    let code = format!("A.{number}");
                    let meeting = Meeting {
                        code: code.clone(),
                        additional_faculty: vec!["Ada".into()],
                        effects: vec![FacultyEffect {
                            faculty: "Ada".into(),
                            skip_preferences: true,
                            ..Default::default()
                        }],
                        reason: "supervision".into(),
                        ..Default::default()
                    };
                    let link = SectionMeeting {
                        code: code.clone(),
                        meeting: code,
                        attending_faculty: attendance.map(|names| FacultyRoster { names }),
                        within_section: Some(false),
                        participates_in_matching: Some(true),
                        ..Default::default()
                    };
                    for value in [Value::Meeting(meeting), Value::SectionMeeting(link)] {
                        let (key, bytes) = canonical(Record { value: Some(value) })?;
                        save(db, &bytes)?;
                        expected.insert(key, bytes);
                    }
                }
                let mut actual = Records::new();
                load(db, &mut actual)?;
                assert_eq!(expected, actual);
                db.execute("INSERT INTO section(code,course,unscheduled) VALUES ('B','CS 1000',0);
                    UPDATE section_meeting SET meeting_id=1 WHERE code='A.3';
                    INSERT INTO section_meeting(code,listing,number,explicit_attendance,reason,meeting_id) VALUES ('B.2','B',2,0,'',2);
                    INSERT INTO meeting_join VALUES (1,1,NULL,0);
                    INSERT INTO meeting_join_member VALUES (1,1,0),(2,1,0);
                    INSERT INTO program(name,department) VALUES ('BS','CS');
                    INSERT INTO anti_conflict VALUES ('CS','BS','Match','B.2',1);
                    INSERT INTO anti_conflict_section VALUES ('CS','BS','Match','A.3');")?;
                sections::rename(db,"A","C")?;
                sections::rename(db,"B","D")?;
                let mut renamed=Records::new();
                load(db,&mut renamed)?;
                assert!(renamed.contains_key(b"meeting/C.4294967295".as_slice()));
                assert!(matches!(decode(&renamed[b"section_meeting/D.2".as_slice()])?,Value::SectionMeeting(l) if l.meeting=="C.3"));
                let mut query=db.prepare("SELECT 1 FROM anti_conflict_section JOIN anti_conflict USING(department,program,name) WHERE section='D.2' AND target='C.3'")?;
                assert_eq!(query.next()?,State::Row);
                Ok(())
            })
            .unwrap();
    }
}
