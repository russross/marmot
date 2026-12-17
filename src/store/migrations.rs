//! Ordered upgrades run inside Store::open's immediate transaction.
use super::CommitError;
use sqlite::{Connection, State};

const UPGRADES: &[&str] = &[
    include_str!("migrations/001-planning.sql"),
    include_str!("migrations/002-program.sql"),
    include_str!("migrations/003-dependent.sql"),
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
          CREATE TABLE building(name TEXT); CREATE TABLE course(code TEXT);
          CREATE TABLE conflict_group(name TEXT); CREATE TABLE faculty(name TEXT);
          CREATE TABLE section(code TEXT); INSERT INTO section VALUES ('CS 1000-01')",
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
        db.execute("PRAGMA user_version=99999").unwrap();
        assert!(matches!(apply(&db), Err(CommitError::Invalid(_))));
    }
}
