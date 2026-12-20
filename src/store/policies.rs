//! Relational storage for scheduling grants and restrictions.
use crate::authorization::{Action, Grant, GrantBook, GrantScope, Restriction, SCHEMA_VERSION};
use crate::wire::{
    CustomPolicy, PolicyGroup, PolicyRole, PolicyRoleAssignment, RoleConfiguration, SubmissionEvent, SubmissionHistory,
};
use sqlite::{Connection, State, Statement};
use std::collections::BTreeSet;

use super::CommitError;

pub(super) const VERSION_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS authorization_schema (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    version INTEGER NOT NULL CHECK(version > 0)
) STRICT, WITHOUT ROWID;
";

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS authorization_resource (
    name TEXT NOT NULL CHECK(length(name) > 0),
    kind TEXT NOT NULL CHECK(kind IN ('department', 'record')),
    PRIMARY KEY(kind, name)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS scheduling_grant (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    grantee TEXT NOT NULL REFERENCES account(name) ON UPDATE CASCADE ON DELETE CASCADE,
    issuer TEXT NOT NULL REFERENCES account(name) ON UPDATE CASCADE ON DELETE CASCADE,
    parent TEXT REFERENCES scheduling_grant(name) ON UPDATE CASCADE ON DELETE CASCADE,
    action TEXT NOT NULL,
    scope TEXT NOT NULL CHECK(scope IN ('term', 'department', 'record')),
    resource TEXT,
    delegable INTEGER NOT NULL CHECK(delegable IN (0, 1)),
    within_department TEXT,
    program_subject TEXT CHECK(program_subject IS NULL OR scope='record'),
    requires_membership INTEGER NOT NULL DEFAULT 0 CHECK(requires_membership IN (0, 1)),
    department_kind TEXT NOT NULL DEFAULT 'department' CHECK(department_kind = 'department'),
    root_issuer TEXT GENERATED ALWAYS AS (CASE WHEN parent IS NULL THEN issuer END) VIRTUAL
        REFERENCES college_administrator(account) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    CHECK(requires_membership = 0 OR scope = 'department' OR within_department IS NOT NULL),
    CHECK(within_department IS NULL OR scope = 'record'),
    FOREIGN KEY(department_kind, within_department) REFERENCES authorization_resource(kind, name) ON UPDATE CASCADE ON DELETE CASCADE,
    CHECK((scope = 'term') = (resource IS NULL)),
    FOREIGN KEY(scope, resource) REFERENCES authorization_resource(kind, name) ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS scheduling_grant_parent ON scheduling_grant(parent);
CREATE INDEX IF NOT EXISTS scheduling_grant_root_issuer ON scheduling_grant(root_issuer);
CREATE TABLE IF NOT EXISTS scheduling_restriction (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    actor TEXT NOT NULL REFERENCES account(name) ON UPDATE CASCADE ON DELETE CASCADE,
    action TEXT NOT NULL,
    scope TEXT NOT NULL CHECK(scope IN ('term', 'department', 'record')),
    resource TEXT,
    within_department TEXT,
    program_subject TEXT CHECK(program_subject IS NULL OR scope='record'),
    department_kind TEXT NOT NULL DEFAULT 'department' CHECK(department_kind = 'department'),
    CHECK(within_department IS NULL OR scope = 'record'),
    FOREIGN KEY(department_kind, within_department) REFERENCES authorization_resource(kind, name) ON UPDATE CASCADE ON DELETE CASCADE,
    CHECK((scope = 'term') = (resource IS NULL)),
    FOREIGN KEY(scope, resource) REFERENCES authorization_resource(kind, name) ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS submission_event (
    sequence INTEGER PRIMARY KEY,
    department TEXT NOT NULL,
    actor TEXT NOT NULL,
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    closed INTEGER NOT NULL CHECK(closed IN (0,1)),
    note TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS department_closure (
    department TEXT PRIMARY KEY,
    kind TEXT NOT NULL DEFAULT 'department' CHECK(kind = 'department'),
    FOREIGN KEY(kind, department) REFERENCES authorization_resource(kind, name) ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS score_protection (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    prefix INTEGER NOT NULL CHECK(prefix BETWEEN 0 AND 50),
    placement_only INTEGER NOT NULL CHECK(placement_only IN (0, 1))
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS term_closure (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1)
) STRICT, WITHOUT ROWID;
";

pub(super) fn validate_schema(db: &Connection) -> Result<(), CommitError> {
    let mut statement = db.prepare("SELECT version FROM authorization_schema WHERE singleton = 1")?;
    if statement.next()? == State::Row {
        let version: i64 = statement.read(0)?;
        if version != i64::from(SCHEMA_VERSION) {
            return Err(CommitError::Invalid(format!("unsupported authorization schema version {version}")));
        }
        return Ok(());
    }
    if db.prepare("SELECT 1 FROM term_calendar LIMIT 1")?.next()? == State::Row {
        return Err(CommitError::Invalid("term database is missing its authorization schema version".into()));
    }
    let mut insert = db.prepare("INSERT INTO authorization_schema VALUES (1, ?1)")?;
    insert.bind((1, i64::from(SCHEMA_VERSION)))?;
    insert.next()?;
    Ok(())
}

pub(super) const CUSTOM_POLICY_SCHEMA: &str = include_str!("migrations/018-custom-policy.sql");

pub(crate) fn install_custom_policy(db: &Connection, policy: &CustomPolicy) -> Result<(), CommitError> {
    let mut statement = db.prepare("INSERT INTO custom_policy (name,source,author) VALUES (?,?,?)")?;
    statement.bind((1, policy.name.as_str()))?;
    statement.bind((2, policy.source.as_str()))?;
    statement.bind((3, policy.author.as_str()))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn remove_custom_policy(db: &Connection, name: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("DELETE FROM custom_policy WHERE name=?")?;
    statement.bind((1, name))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn sync_targets(
    db: &Connection,
    targets: &BTreeSet<(&str, &str)>,
    renames: &[(String, String)],
) -> Result<(), CommitError> {
    let encoded_targets: BTreeSet<_> = targets.iter().map(|&(kind, name)| (kind, sql_key(name))).collect();
    let targets: BTreeSet<_> = encoded_targets.iter().map(|(kind, name)| (*kind, name.as_str())).collect();
    for (old, new) in renames {
        let mut statement =
            db.prepare("UPDATE authorization_resource SET name = ?1 WHERE kind = 'record' AND name = ?2")?;
        statement.bind((1, sql_key(new).as_str()))?;
        statement.bind((2, sql_key(old).as_str()))?;
        statement.next()?;
        if let (Some(old), Some(new)) = (old.strip_prefix("department/"), new.strip_prefix("department/")) {
            let mut statement =
                db.prepare("UPDATE authorization_resource SET name = ?1 WHERE kind = 'department' AND name = ?2")?;
            statement.bind((1, sql_key(new).as_str()))?;
            statement.bind((2, sql_key(old).as_str()))?;
            statement.next()?;
        }
    }
    let mut existing = BTreeSet::new();
    let mut statement = db.prepare("SELECT kind, name FROM authorization_resource")?;
    while statement.next()? == State::Row {
        existing.insert((statement.read::<String, _>(0)?, statement.read::<String, _>(1)?));
    }
    let existing: BTreeSet<_> = existing.iter().map(|(kind, name)| (kind.as_str(), name.as_str())).collect();
    for &(kind, name) in existing.difference(&targets) {
        let mut statement = db.prepare("DELETE FROM authorization_resource WHERE kind = ?1 AND name = ?2")?;
        statement.bind((1, kind))?;
        statement.bind((2, name))?;
        statement.next()?;
    }
    for &(kind, name) in targets.difference(&existing) {
        let mut statement = db.prepare("INSERT INTO authorization_resource(kind, name) VALUES (?1, ?2)")?;
        statement.bind((1, kind))?;
        statement.bind((2, name))?;
        statement.next()?;
    }
    Ok(())
}

pub fn load(db: &Connection, term: &str) -> Result<GrantBook, CommitError> {
    let administrators = string_set(db, "SELECT account FROM college_administrator")?;
    let password_self_service = string_set(db, "SELECT account FROM password_self_service")?;
    let mut grants = Vec::new();
    let mut statement = db.prepare(
        "SELECT name, grantee, issuer, parent, action, scope, resource, delegable, within_department, program_subject FROM scheduling_grant ORDER BY name",
    )?;
    while statement.next()? == State::Row {
        grants.push(Grant {
            name: statement.read(0)?,
            grantee: statement.read(1)?,
            issuer: statement.read(2)?,
            parent: statement.read(3)?,
            action: read_action(&statement, 4)?,
            scope: read_scope(&statement, 5, 8)?,
            delegable: statement.read::<i64, _>(7)? == 1,
        });
    }
    let mut restrictions = Vec::new();
    let mut statement = db.prepare(
        "SELECT name, actor, action, scope, resource, within_department, program_subject FROM scheduling_restriction ORDER BY name",
    )?;
    while statement.next()? == State::Row {
        restrictions.push(Restriction {
            name: statement.read(0)?,
            actor: statement.read(1)?,
            action: read_action(&statement, 2)?,
            scope: read_scope(&statement, 3, 5)?,
        });
    }
    let closed_departments =
        string_set(db, "SELECT department FROM department_closure")?.into_iter().map(|key| decode_key(&key)).collect();
    let term_closed = db.prepare("SELECT singleton FROM term_closure")?.next()? == State::Row;
    let mut statement = db.prepare("SELECT prefix, placement_only FROM score_protection")?;
    let (prefix, placement_only) = if statement.next()? == State::Row {
        (statement.read::<i64, _>(0)? as u32, statement.read::<i64, _>(1)? != 0)
    } else {
        (0, false)
    };
    let mut custom = Vec::new();
    let mut statement = db.prepare("SELECT name,source,author FROM custom_policy ORDER BY name")?;
    while statement.next()? == State::Row {
        custom.push(CustomPolicy { name: statement.read(0)?, source: statement.read(1)?, author: statement.read(2)? });
    }
    let roles = load_roles(db)?;
    GrantBook::new(term.to_owned(), administrators, grants, restrictions, closed_departments, term_closed)
        .and_then(|book| book.with_custom_policies(custom))
        .map(|book| book.with_roles(roles))
        .and_then(|book| book.with_password_grants(password_self_service).with_score_protection(prefix, placement_only))
        .map_err(CommitError::Invalid)
}

pub(crate) fn load_roles(db: &Connection) -> Result<Option<RoleConfiguration>, CommitError> {
    let read_sets = |heads: &str, members: &str| -> Result<Vec<(String, Vec<String>)>, CommitError> {
        let mut result = Vec::new();
        let mut query = db.prepare(heads)?;
        let mut values = db.prepare(members)?;
        while query.next()? == State::Row {
            let name: String = query.read(0)?;
            values.reset()?;
            values.bind((1, name.as_str()))?;
            let mut members = Vec::new();
            while values.next()? == State::Row {
                members.push(values.read(0)?);
            }
            result.push((name, members));
        }
        Ok(result)
    };
    let groups: Vec<_> = read_sets(
        "SELECT name FROM policy_group ORDER BY name",
        "SELECT account FROM policy_group_member WHERE group_name=? ORDER BY account",
    )?
    .into_iter()
    .map(|(name, accounts)| PolicyGroup { name, accounts })
    .collect();
    let roles: Vec<_> = read_sets(
        "SELECT name FROM policy_role ORDER BY name",
        "SELECT action FROM policy_role_action WHERE role=? ORDER BY action",
    )?
    .into_iter()
    .map(|(name, actions)| PolicyRole { name, actions })
    .collect();
    let mut assignments = Vec::new();
    let mut query = db.prepare(
        "SELECT name,role,account,group_name,issuer,scope,resource,within_department,program_subject
        FROM policy_role_assignment ORDER BY name",
    )?;
    while query.next()? == State::Row {
        assignments.push(PolicyRoleAssignment {
            name: query.read(0)?,
            role: query.read(1)?,
            account: query.read(2)?,
            group: query.read(3)?,
            issuer: query.read(4)?,
            scope: Some(read_scope(&query, 5, 7)?.to_wire()),
        });
    }
    Ok((!groups.is_empty() || !roles.is_empty() || !assignments.is_empty()).then_some(RoleConfiguration {
        groups,
        roles,
        assignments,
    }))
}

pub(crate) fn save_roles(db: &Connection, config: &RoleConfiguration) -> Result<(), CommitError> {
    db.execute("DELETE FROM policy_role_assignment; DELETE FROM policy_group; DELETE FROM policy_role;")?;
    let save_sets = |head: &str, member: &str, sets: Vec<(&str, &[String])>| -> Result<(), CommitError> {
        let mut insert = db.prepare(head)?;
        let mut add = db.prepare(member)?;
        for (name, recipients) in sets {
            insert.reset()?;
            insert.bind((1, name))?;
            insert.next()?;
            for value in recipients {
                add.reset()?;
                add.bind((1, name))?;
                add.bind((2, value.as_str()))?;
                add.next()?;
            }
        }
        Ok(())
    };
    save_sets(
        "INSERT INTO policy_group VALUES (?)",
        "INSERT INTO policy_group_member VALUES (?,?)",
        config.groups.iter().map(|group| (group.name.as_str(), group.accounts.as_slice())).collect(),
    )?;
    save_sets(
        "INSERT INTO policy_role VALUES (?)",
        "INSERT INTO policy_role_action VALUES (?,?)",
        config.roles.iter().map(|role| (role.name.as_str(), role.actions.as_slice())).collect(),
    )?;
    let mut insert = db.prepare(
        "INSERT INTO policy_role_assignment
        (name,role,account,group_name,issuer,scope,resource,within_department,program_subject)
        VALUES (?,?,?,?,?,?,?,?,?)",
    )?;
    for assignment in &config.assignments {
        let scope = GrantScope::from_wire(assignment.scope.clone()).map_err(CommitError::Invalid)?;
        let (kind, target) = scope_fields(&scope);
        insert.reset()?;
        insert.bind((1, assignment.name.as_str()))?;
        insert.bind((2, assignment.role.as_str()))?;
        insert.bind((3, assignment.account.as_deref()))?;
        insert.bind((4, assignment.group.as_deref()))?;
        insert.bind((5, assignment.issuer.as_str()))?;
        insert.bind((6, kind))?;
        insert.bind((7, target.as_deref()))?;
        insert.bind((8, scope_department(&scope).as_deref()))?;
        insert.bind((9, subject(&scope)))?;
        insert.next()?;
    }
    Ok(())
}

pub fn insert_grant(db: &Connection, grant: &Grant) -> Result<(), CommitError> {
    let (scope, resource) = scope_fields(&grant.scope);
    let mut statement = db.prepare("INSERT INTO scheduling_grant (name, grantee, issuer, parent, action, scope, resource, delegable, within_department,program_subject) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")?;
    statement.bind((1, grant.name.as_str()))?;
    statement.bind((2, grant.grantee.as_str()))?;
    statement.bind((3, grant.issuer.as_str()))?;
    statement.bind((4, grant.parent.as_deref()))?;
    statement.bind((5, grant.action.name()))?;
    statement.bind((6, scope))?;
    statement.bind((7, resource.as_deref()))?;
    statement.bind((8, i64::from(grant.delegable)))?;
    statement.bind((9, scope_department(&grant.scope).as_deref()))?;
    statement.bind((10, subject(&grant.scope)))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn require_membership(db: &Connection, grant: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("UPDATE scheduling_grant SET requires_membership = 1 WHERE name = ?1")?;
    statement.bind((1, grant))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn revoke_departed_faculty_grants(
    db: &Connection,
    mut is_member: impl FnMut(&str, &str) -> Result<bool, CommitError>,
) -> Result<(), CommitError> {
    let mut stale = Vec::new();
    let mut statement = db.prepare(
        "SELECT name, grantee, coalesce(within_department, resource)
         FROM scheduling_grant WHERE requires_membership = 1",
    )?;
    while statement.next()? == State::Row {
        let grantee: String = statement.read(1)?;
        if !is_member(&grantee, &read_key(&statement, 2)?)? {
            stale.push(statement.read::<String, _>(0)?);
        }
    }
    drop(statement);
    for name in stale {
        revoke_grant(db, &name)?;
    }
    Ok(())
}

pub fn revoke_grant(db: &Connection, name: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("DELETE FROM scheduling_grant WHERE name = ?1")?;
    statement.bind((1, name))?;
    statement.next()?;
    Ok(())
}

pub fn insert_restriction(db: &Connection, restriction: &Restriction) -> Result<(), CommitError> {
    let (scope, resource) = scope_fields(&restriction.scope);
    let mut statement = db.prepare(
        "INSERT INTO scheduling_restriction (name, actor, action, scope, resource, within_department,program_subject)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    statement.bind((1, restriction.name.as_str()))?;
    statement.bind((2, restriction.actor.as_str()))?;
    statement.bind((3, restriction.action.name()))?;
    statement.bind((4, scope))?;
    statement.bind((5, resource.as_deref()))?;
    statement.bind((6, scope_department(&restriction.scope).as_deref()))?;
    statement.bind((7, subject(&restriction.scope)))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn remove_restriction(db: &Connection, name: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("DELETE FROM scheduling_restriction WHERE name = ?1")?;
    statement.bind((1, name))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn submission_history(db: &Connection) -> Result<SubmissionHistory, CommitError> {
    let mut rows = db.prepare("SELECT department, actor, at, closed, note FROM submission_event ORDER BY sequence")?;
    let mut events = Vec::new();
    while rows.next()? == State::Row {
        events.push(SubmissionEvent {
            department: rows.read(0)?,
            actor: rows.read(1)?,
            at: rows.read(2)?,
            closed: rows.read::<i64, _>(3)? != 0,
            note: rows.read(4)?,
        });
    }
    Ok(SubmissionHistory { events })
}

pub(crate) fn set_closure(
    db: &Connection,
    department: Option<&str>,
    closed: bool,
    actor: &str,
    note: Option<&str>,
) -> Result<(), CommitError> {
    if let Some(department) = department {
        let mut statement = db.prepare(if closed {
            "INSERT INTO department_closure(department) VALUES (?1) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM department_closure WHERE department = ?1"
        })?;
        statement.bind((1, sql_key(department).as_str()))?;
        statement.next()?;
        if db.change_count() != 0 {
            let mut log = db.prepare("INSERT INTO submission_event(department,actor,closed,note) VALUES (?,?,?,?)")?;
            log.bind((1, department))?;
            log.bind((2, actor))?;
            log.bind((3, i64::from(closed)))?;
            log.bind((4, note))?;
            log.next()?;
        }
    } else {
        if note.is_some() {
            return Err(CommitError::Invalid("submission notes require a department".into()));
        }
        db.execute(if closed {
            "INSERT INTO term_closure VALUES (1) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM term_closure"
        })?;
    }
    Ok(())
}

pub(crate) fn set_administrator(db: &Connection, account: &str, granted: bool) -> Result<(), CommitError> {
    let mut statement = db.prepare(if granted {
        "INSERT INTO college_administrator VALUES (?1) ON CONFLICT DO NOTHING"
    } else {
        "DELETE FROM college_administrator WHERE account = ?1 AND (SELECT count(*) FROM college_administrator) > 1"
    })?;
    statement.bind((1, account))?;
    statement.next()?;
    if !granted && db.change_count() == 0 {
        return Err(CommitError::Invalid("cannot remove an absent or last college administrator".into()));
    }
    Ok(())
}

pub(crate) fn set_score_protection(db: &Connection, prefix: u32, placement_only: bool) -> Result<(), CommitError> {
    if prefix as usize > crate::score::PRIORITY_LEVELS {
        return Err(CommitError::Invalid("protected score prefix exceeds the supported priority count".into()));
    }
    let mut statement = db.prepare(
        "INSERT INTO score_protection VALUES (1, ?1, ?2) ON CONFLICT(singleton) DO UPDATE SET prefix = excluded.prefix, placement_only = excluded.placement_only",
    )?;
    statement.bind((1, i64::from(prefix)))?;
    statement.bind((2, i64::from(placement_only)))?;
    statement.next()?;
    Ok(())
}

fn read_action(row: &Statement<'_>, index: usize) -> Result<Action, CommitError> {
    let name: String = row.read(index)?;
    Action::ALL
        .iter()
        .copied()
        .find(|action| action.name() == name)
        .ok_or_else(|| CommitError::Invalid(format!("unknown authorization action {name}")))
}

fn read_scope(row: &Statement<'_>, index: usize, department_index: usize) -> Result<GrantScope, CommitError> {
    let kind: String = row.read(index)?;
    let department = row.read::<Option<String>, _>(department_index)?;
    if let Some(subject) = row.read::<Option<String>, _>(department_index + 1)? {
        let key = read_key(row, index + 1)?;
        let name = key
            .strip_prefix("program/")
            .ok_or_else(|| CommitError::Invalid("invalid program target".into()))?
            .to_owned();
        return Ok(GrantScope::Program {
            name,
            department: department.map(|d| decode_key(&d)),
            subject: (!subject.is_empty()).then_some(subject),
        });
    }
    match (kind.as_str(), department) {
        ("term", None) => Ok(GrantScope::Term),
        ("department", None) => Ok(GrantScope::Department(read_key(row, index + 1)?)),
        ("record", None) => Ok(GrantScope::Resource(read_key(row, index + 1)?)),
        ("record", Some(department)) => Ok(GrantScope::DepartmentResource {
            department: decode_key(&department),
            resource: read_key(row, index + 1)?,
        }),
        _ => Err(CommitError::Invalid(format!("invalid authorization scope {kind}"))),
    }
}

fn subject(scope: &GrantScope) -> Option<&str> {
    match scope {
        GrantScope::Program { subject, .. } => Some(subject.as_deref().unwrap_or("")),
        _ => None,
    }
}

fn scope_department(scope: &GrantScope) -> Option<String> {
    match scope {
        GrantScope::Program { department, .. } => department.as_deref().map(sql_key),
        GrantScope::DepartmentResource { department, .. } => Some(sql_key(department)),
        _ => None,
    }
}

fn scope_fields(scope: &GrantScope) -> (&'static str, Option<String>) {
    match scope {
        GrantScope::Program { name, .. } => ("record", Some(sql_key(&format!("program/{name}")))),
        GrantScope::Term => ("term", None),
        GrantScope::Department(department) => ("department", Some(sql_key(department))),
        GrantScope::Resource(resource) | GrantScope::DepartmentResource { resource, .. } => {
            ("record", Some(sql_key(resource)))
        }
    }
}

// sqlite's String reader stops at a NUL. Escape composite-key separators
// and literal percent signs before binding target names as TEXT.
fn sql_key(key: &str) -> String {
    key.replace('%', "%25").replace('\0', "%00")
}

fn decode_key(key: &str) -> String {
    key.replace("%00", "\0").replace("%25", "%")
}

fn read_key(row: &Statement<'_>, index: usize) -> Result<String, CommitError> {
    Ok(decode_key(&row.read::<String, _>(index)?))
}

fn string_set(db: &Connection, sql: &str) -> Result<BTreeSet<String>, CommitError> {
    let mut result = BTreeSet::new();
    let mut statement = db.prepare(sql)?;
    while statement.next()? == State::Row {
        result.insert(statement.read(0)?);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authorization::Resource;
    use crate::store::Store;
    use std::path::Path;
    use std::slice::from_ref;

    #[test]
    fn resource_sync_preserves_composite_keys_and_department_closures() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .private_transaction(|db| {
                db.execute(
                    "INSERT INTO account(name) VALUES ('Admin'), ('Chair');
                        INSERT INTO college_administrator VALUES ('Admin');",
                )?;
                let old = "conflict_group/Computing\0CS%00\0Core";
                let new = "conflict_group/Engineering\0CS%00\0Core";
                sync_targets(db, &[("department", "Computing"), ("record", old)].into(), &[])?;
                insert_grant(
                    db,
                    &Grant {
                        name: "core".into(),
                        grantee: "Chair".into(),
                        issuer: "Admin".into(),
                        parent: None,
                        action: Action::CurriculumRule,
                        scope: GrantScope::Resource(old.into()),
                        delegable: false,
                    },
                )?;
                db.execute("INSERT INTO department_closure(department) VALUES ('Computing')")?;
                sync_targets(
                    db,
                    &[("department", "Engineering"), ("record", new)].into(),
                    &[("department/Computing".into(), "department/Engineering".into()), (old.into(), new.into())],
                )?;
                let book = load(db, "Fall 2027")?;
                assert_eq!(book.grants().next().unwrap().scope, GrantScope::Resource(new.into()));
                let resource =
                    Resource { key: new, term: "Fall 2027", department: Some("Engineering"), ..Default::default() };
                assert!(!book.allows("Chair", false, Action::CurriculumRule, resource).unwrap());
                db.execute("DELETE FROM department_closure")?;
                assert!(load(db, "Fall 2027")?.allows("Chair", false, Action::CurriculumRule, resource).unwrap());
                sync_targets(db, &BTreeSet::new(), &[])?;
                assert_eq!(load(db, "Fall 2027")?.grants().count(), 0);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn department_bounded_restriction_survives_storage_and_wire_round_trip() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .private_transaction(|db| {
                let department = "Computing \"Research\"";
                let new_department = "Engineering";
                let target = "assignment/CS 1010-01";
                db.execute(
                    "INSERT INTO account(name) VALUES ('Admin'), ('Chair');
                        INSERT INTO college_administrator VALUES ('Admin');",
                )?;
                sync_targets(db, &[("department", department), ("record", target)].into(), &[])?;
                insert_grant(
                    db,
                    &Grant {
                        name: "placement".into(),
                        grantee: "Chair".into(),
                        issuer: "Admin".into(),
                        parent: None,
                        action: Action::Placement,
                        scope: GrantScope::Term,
                        delegable: false,
                    },
                )?;
                let mut restriction = Restriction {
                    name: "pause".into(),
                    actor: "Chair".into(),
                    action: Action::Placement,
                    scope: GrantScope::DepartmentResource { department: department.into(), resource: target.into() },
                };
                insert_restriction(db, &restriction)?;
                let check = |restriction: &Restriction, department| -> Result<(), CommitError> {
                    let book = load(db, "Fall 2027")?;
                    assert_eq!(book.restrictions(), from_ref(restriction));
                    let client = GrantBook::from_wire("Fall 2027".into(), book.to_wire()).unwrap();
                    let resource =
                        Resource { key: target, term: "Fall 2027", department: Some(department), ..Default::default() };
                    for book in [book, client] {
                        assert!(!book.allows("Chair", false, Action::Placement, resource).unwrap());
                        assert!(
                            book.allows(
                                "Chair",
                                false,
                                Action::Placement,
                                Resource { department: Some("Math"), ..resource }
                            )
                            .unwrap()
                        );
                    }
                    Ok(())
                };
                check(&restriction, department)?;
                sync_targets(
                    db,
                    &[("department", new_department), ("record", target)].into(),
                    &[(format!("department/{department}"), format!("department/{new_department}"))],
                )?;
                restriction.scope =
                    GrantScope::DepartmentResource { department: new_department.into(), resource: target.into() };
                check(&restriction, new_department)
            })
            .unwrap();
    }

    #[test]
    fn root_grants_follow_the_administrator_role_and_cannot_return_after_revocation() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let grant = Grant {
            name: "chair".into(),
            grantee: "Chair".into(),
            issuer: "Admin".into(),
            parent: None,
            action: Action::Placement,
            scope: GrantScope::Term,
            delegable: true,
        };
        store
            .private_transaction(|db| {
                db.execute(
                    "INSERT INTO account(name) VALUES ('Admin'), ('Other Admin'), ('Chair'), ('Outside');
                 INSERT INTO college_administrator VALUES ('Admin'), ('Other Admin');",
                )?;
                insert_grant(db, &grant)?;
                insert_grant(
                    db,
                    &Grant {
                        name: "outside".into(),
                        grantee: "Outside".into(),
                        issuer: "Chair".into(),
                        parent: Some("chair".into()),
                        delegable: false,
                        ..grant.clone()
                    },
                )?;
                db.execute("UPDATE account SET name = 'Renamed Admin' WHERE name = 'Admin'")?;
                assert_eq!(load(db, "Fall 2027")?.grants().next().unwrap().issuer, "Renamed Admin");
                Ok(())
            })
            .unwrap();

        store
            .private_transaction(|db| {
                set_administrator(db, "Renamed Admin", false)?;
                assert_eq!(load(db, "Fall 2027")?.grants().count(), 0);
                Ok(())
            })
            .unwrap();
        let orphan = Grant { issuer: "Renamed Admin".into(), ..grant };
        assert!(store.private_transaction(|db| {
            insert_grant(db, &orphan)?;
            assert!(matches!(load(db, "Fall 2027"), Err(CommitError::Invalid(message)) if message.contains("root grant issuer")));
            Ok(())
        }).is_err());
        store
            .private_transaction(|db| {
                set_administrator(db, "Renamed Admin", true)?;
                assert_eq!(load(db, "Fall 2027")?.grants().count(), 0);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn typed_grant_targets_follow_renames_and_revoke_descendants() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .private_transaction(|db| {
                db.execute(
                    "INSERT INTO account(name) VALUES ('Admin'), ('Chair'), ('Faculty');
                 INSERT INTO college_administrator VALUES ('Admin');
                 INSERT INTO authorization_resource VALUES ('Computing', 'department'), ('preferences/Ada', 'record');",
                )?;
                let root = Grant {
                    name: "chair".into(),
                    grantee: "Chair".into(),
                    issuer: "Admin".into(),
                    parent: None,
                    action: Action::FacultyPreferences,
                    scope: GrantScope::Department("Computing".into()),
                    delegable: true,
                };
                let child = Grant {
                    name: "faculty".into(),
                    grantee: "Faculty".into(),
                    issuer: "Chair".into(),
                    parent: Some("chair".into()),
                    action: root.action,
                    scope: GrantScope::Resource("preferences/Ada".into()),
                    delegable: false,
                };
                assert!(insert_grant(db, &child).is_err());
                insert_grant(db, &root)?;
                insert_grant(db, &child)?;
                assert!(
                    insert_grant(
                        db,
                        &Grant {
                            name: "wrong kind".into(),
                            scope: GrantScope::Department("preferences/Ada".into()),
                            ..root.clone()
                        }
                    )
                    .is_err()
                );
                db.execute(
                "UPDATE authorization_resource SET name = 'preferences/Ada Lovelace' WHERE name = 'preferences/Ada';
                 UPDATE account SET name = 'Ada' WHERE name = 'Faculty';"
            )?;
                let book = load(db, "Fall 2027")?;
                let resource = Resource {
                    key: "preferences/Ada Lovelace",
                    term: "Fall 2027",
                    department: Some("Computing"),
                    ..Default::default()
                };
                assert!(book.allows("Ada", false, root.action, resource).unwrap());
                assert!(!book.allows("Faculty", false, root.action, resource).unwrap());
                revoke_grant(db, "chair")?;
                assert_eq!(load(db, "Fall 2027")?.grants().count(), 0);
                Ok(())
            })
            .unwrap();
    }
}
