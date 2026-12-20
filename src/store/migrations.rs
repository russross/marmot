//! Ordered upgrades run inside Store::open's immediate transaction.
use super::CommitError;
use sqlite::{Connection, State};

const UPGRADES: &[&str] = &[
    include_str!("migrations/001-planning.sql"),
    include_str!("migrations/002-program.sql"),
    include_str!("migrations/003-dependent.sql"),
    include_str!("migrations/004-teaching.sql"),
    concat!(
        include_str!("migrations/005-named.sql"),
        include_str!("anti-conflicts.sql"),
        include_str!("migrations/005-copy.sql")
    ),
    include_str!("migrations/006-section.sql"),
    include_str!("migrations/007-cross-list.sql"),
    include_str!("migrations/008-graph.sql"),
    include_str!("migrations/009-manager.sql"),
    include_str!("migrations/010-identities.sql"),
    include_str!("migrations/011-options.sql"),
    include_str!("migrations/012-components.sql"),
    include_str!("migrations/013-containment.sql"),
    include_str!("migrations/014-joins.sql"),
    include_str!("migrations/015-join-members.sql"),
    include_str!("migrations/016-placement-ids.sql"),
    include_str!("migrations/017-join-schedule-id.sql"),
    include_str!("migrations/018-custom-policy.sql"),
];

pub(super) fn apply(db: &Connection) -> Result<(), CommitError> {
    let version = {
        let mut row = db.prepare("PRAGMA user_version")?;
        row.next()?;
        row.read::<i64, _>(0)?
    };
    if !(0..=UPGRADES.len() as i64).contains(&version) {
        return Err(CommitError::Invalid(format!("unsupported database version {version}")));
    }
    if version == UPGRADES.len() as i64 {
        return Ok(());
    }
    if db.prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' LIMIT 1")?.next()?
        == State::Row
    {
        if version == 0
            && db.prepare("SELECT 1 FROM sqlite_schema WHERE name='workload_release'")?.next()? != State::Row
        {
            return Err(CommitError::Invalid("unrecognized unversioned database".into()));
        }
        for sql in &UPGRADES[version as usize..] {
            db.execute(sql)?;
        }
        if db.prepare("PRAGMA foreign_key_check")?.next()? == State::Row {
            return Err(CommitError::Invalid("migration produced invalid foreign keys".into()));
        }
    }
    // Empty databases receive the current schema in the same transaction.
    db.execute(format!("PRAGMA user_version = {}", UPGRADES.len()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planning_upgrade_preserves_values_and_rejects_newer_versions() {
        let db = Connection::open(":memory:").unwrap();
        db.execute(
            "CREATE TABLE login_session(token_hash BLOB PRIMARY KEY); CREATE TABLE scheduling_grant(name TEXT PRIMARY KEY, scope TEXT); CREATE TABLE scheduling_restriction(scope TEXT); CREATE TABLE authorization_schema(version INTEGER); INSERT INTO authorization_schema VALUES(7); CREATE TABLE workload_release (faculty TEXT);
          CREATE TABLE building(name TEXT); CREATE TABLE course(code TEXT PRIMARY KEY,department TEXT);
          CREATE TABLE conflict_group(name TEXT); CREATE TABLE faculty(name TEXT);
          CREATE TABLE term_calendar(name TEXT);
          CREATE TABLE assignment(section TEXT,slot TEXT,room TEXT); CREATE TABLE authorization_resource(kind TEXT,name TEXT);
          ALTER TABLE scheduling_grant ADD COLUMN resource TEXT; ALTER TABLE scheduling_restriction ADD COLUMN resource TEXT;
          CREATE TABLE anti_conflict(section TEXT,priority INTEGER); CREATE TABLE anti_conflict_course(section TEXT,target TEXT); CREATE TABLE anti_conflict_section(section TEXT,target TEXT);
          CREATE TABLE section_faculty(section TEXT, target TEXT); INSERT INTO course VALUES ('CS 1000','CS'); CREATE TABLE department(name TEXT PRIMARY KEY); CREATE TABLE meeting(owner TEXT,code TEXT PRIMARY KEY,number INTEGER,requires_room INTEGER,display_only INTEGER,contact_hours REAL,schedule_type TEXT,reason TEXT);
          CREATE TABLE meeting_room(code TEXT,target TEXT); CREATE TABLE meeting_slot(code TEXT,target TEXT); CREATE TABLE meeting_room_tag(code TEXT,target TEXT); CREATE TABLE meeting_slot_tag(code TEXT,target TEXT);  CREATE TABLE section_meeting(code TEXT PRIMARY KEY,listing TEXT,number INTEGER,meeting TEXT,explicit_attendance INTEGER,contact INTEGER,within_section INTEGER,curriculum INTEGER,matching INTEGER,reason TEXT); CREATE TABLE section(code TEXT,course TEXT,department TEXT,primary_section TEXT,unscheduled INTEGER,workload_credits REAL); INSERT INTO section(code,course,department,workload_credits) VALUES ('CS 1000-01','CS 1000','CS',3);
          INSERT INTO section(code,course,department,primary_section) VALUES ('CS 1000-02','CS 1000','CS','CS 1000-01');
          INSERT INTO meeting(owner,code,number,requires_room) VALUES ('CS 1000-01','CS 1000-01.1',1,1);
          INSERT INTO meeting_room VALUES ('CS 1000-01.1','Lab');
          INSERT INTO section_meeting(code,listing,number,meeting,explicit_attendance) VALUES ('CS 1000-01.1','CS 1000-01',1,'CS 1000-01.1',0);
          INSERT INTO section_faculty VALUES ('CS 1000-01','Ada')",
        )
        .unwrap();
        apply(&db).unwrap();
        apply(&db).unwrap();
        assert_eq!(
            db.prepare("SELECT 1 FROM section WHERE code='CS 1000-01' AND historical_enrollment IS NULL")
                .unwrap()
                .next()
                .unwrap(),
            State::Row
        );
        assert_eq!(
            db.prepare(
                "SELECT 1 FROM section s JOIN section_faculty f ON f.section=s.code
            JOIN section_meeting x ON x.listing=s.code JOIN meeting_join_member jm ON jm.meeting_id=x.meeting_id JOIN meeting_join_schedule m ON m.id=jm.join_id JOIN meeting scheduled ON scheduled.code=m.schedule
            WHERE s.code='CS 1000-02' AND s.workload_credits=0 AND s.unscheduled=0 AND f.target='Ada'
            AND m.schedule='CS 1000-01.1' AND m.cross_listed=1 AND f.allocation IS NULL
            AND EXISTS (SELECT 1 FROM meeting_room WHERE code=x.code AND target='Lab')
            AND (SELECT workload_credits FROM section WHERE code=scheduled.owner)=3"
            )
            .unwrap()
            .next()
            .unwrap(),
            State::Row
        );
        db.execute("PRAGMA user_version=99999").unwrap();
        assert!(matches!(apply(&db), Err(CommitError::Invalid(_))));
    }
}
