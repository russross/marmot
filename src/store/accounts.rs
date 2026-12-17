//! Private credentials and sessions. No values from this module enter the snapshot.
use crate::authorization::{Action, allows_password_action};
use crate::wire::{DependentInfo, DependentRequest};
use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use sha2::{Digest, Sha256};
use sqlite::{Connection, State};

use super::{CommitError, Store};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS account (
    name TEXT PRIMARY KEY CHECK(length(trim(name)) > 0),
    password_verifier TEXT
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS password_self_service (
    account TEXT PRIMARY KEY REFERENCES account(name) ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS provision_password_self_service AFTER INSERT ON account
BEGIN
    INSERT INTO password_self_service VALUES (NEW.name);
END;
CREATE TABLE IF NOT EXISTS college_administrator (
    account TEXT PRIMARY KEY REFERENCES account(name) ON UPDATE CASCADE ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS login_session (
    token_hash BLOB PRIMARY KEY CHECK(length(token_hash) = 32),
    account TEXT NOT NULL REFERENCES account(name) ON UPDATE CASCADE ON DELETE CASCADE,
    expires_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS login_session_account ON login_session(account);
";

#[derive(Debug, Eq, PartialEq)]
pub struct Account {
    pub dependent: Option<DependentInfo>,
    pub name: String,
    pub college_administrator: bool,
}

impl Store {
    pub fn login(&self, name: &str, password: &str) -> Result<[u8; 32], CommitError> {
        validate_password(password).map_err(|_| CommitError::Unauthenticated)?;
        // Argon2 is intentionally expensive. Read the verifier without holding
        // the writer during verification and compare it again before issuing.
        let verifier = password_verifier(&self.writer.lock().unwrap(), name)?.ok_or(CommitError::Unauthenticated)?;
        let hash = PasswordHash::new(&verifier).map_err(|_| CommitError::Unauthenticated)?;
        Argon2::default().verify_password(password.as_bytes(), &hash).map_err(|_| CommitError::Unauthenticated)?;
        let token = random_bytes()?;
        self.private_transaction(|db| {
            if password_verifier(db, name)?.as_deref() != Some(&verifier) {
                return Err(CommitError::Unauthenticated);
            }
            db.execute("DELETE FROM login_session WHERE expires_at <= unixepoch()")?;
            let mut statement =
                db.prepare("INSERT INTO login_session VALUES (?1, ?2, unixepoch('now', '+90 days'))")?;
            let digest = Sha256::digest(token);
            statement.bind((1, digest.as_slice()))?;
            statement.bind((2, name))?;
            statement.next()?;
            Ok(token)
        })
    }

    pub fn logout(&self, token: &[u8]) -> Result<(), CommitError> {
        if token.len() != 32 {
            return Err(CommitError::Unauthenticated);
        }
        self.private_transaction(|db| {
            let mut statement = db.prepare("DELETE FROM login_session WHERE token_hash = ?1")?;
            let digest = Sha256::digest(token);
            statement.bind((1, digest.as_slice()))?;
            statement.next()?;
            let mut child = db.prepare("DELETE FROM dependent_session WHERE token_hash=?1")?;
            child.bind((1, digest.as_slice()))?;
            child.next()?;
            Ok(())
        })
    }

    pub fn set_password(
        &self,
        token: &[u8],
        acting_as_college_admin: bool,
        target: &str,
        password: Option<&str>,
    ) -> Result<(), CommitError> {
        self.private_transaction(|db| {
            let account = authenticate(db, token)?;
            if account.dependent.is_some() {
                return Err(CommitError::Forbidden);
            }
            let self_service = account.name == target && password.is_some();
            let action = if self_service { Action::ChangeOwnPassword } else { Action::AdministerPassword };
            let mut grant = db.prepare("SELECT 1 FROM password_self_service WHERE account = ?1")?;
            grant.bind((1, account.name.as_str()))?;
            let may_change_own = grant.next()? == State::Row;
            drop(grant);
            let college_admin = acting_as_college_admin && account.college_administrator;
            if !allows_password_action(&account.name, target, action, college_admin, may_change_own)
                .map_err(CommitError::Invalid)?
            {
                return Err(CommitError::Forbidden);
            }
            let verifier = password.map(hash_password).transpose()?;
            let mut statement = db.prepare("UPDATE account SET password_verifier = ?1 WHERE name = ?2")?;
            statement.bind((1, verifier.as_deref()))?;
            statement.bind((2, target))?;
            statement.next()?;
            if db.change_count() == 0 {
                return Err(CommitError::Invalid("unknown password account".into()));
            }
            if !self_service {
                let mut statement = db.prepare("DELETE FROM login_session WHERE account = ?1")?;
                statement.bind((1, target))?;
                statement.next()?;
            }
            Ok(())
        })
    }
}

fn dependent_info(
    db: &Connection,
    id: String,
    expires_at: i64,
    administrator: bool,
    restricted: bool,
) -> Result<DependentInfo, CommitError> {
    let mut grants = Vec::new();
    if restricted {
        let mut q = db.prepare("SELECT grant_name FROM dependent_grant WHERE hex(session)=?1 ORDER BY grant_name")?;
        q.bind((1, id.as_str()))?;
        while q.next()? == State::Row {
            grants.push(q.read(0)?);
        }
    }
    Ok(DependentInfo { id, expires_at, administrator, restricted, grants })
}

impl Store {
    pub(crate) fn issue_dependent(
        &self,
        parent: &[u8],
        admin: bool,
        request: DependentRequest,
    ) -> Result<[u8; 32], CommitError> {
        if !(1..=1800).contains(&request.seconds) || request.grants.len() > 256 {
            return Err(CommitError::Invalid("Expected 1–1800 seconds and at most 256 grant names".into()));
        }
        let token = random_bytes()?;
        self.private_transaction(|db|{
            let account=authenticate(db,parent)?;
            if account.dependent.is_some() || (admin && !account.college_administrator) {return Err(CommitError::Forbidden);}
            db.execute("DELETE FROM dependent_session WHERE expires_at<=unixepoch()")?;
            let restricted=!request.grants.is_empty();
            let digest=Sha256::digest(token);
            let mut q=db.prepare("INSERT INTO dependent_session SELECT ?1,token_hash,min(expires_at,unixepoch()+?3),?4,?5 FROM login_session WHERE token_hash=?2")?;
            q.bind((1,digest.as_slice()))?;
            q.bind((2,Sha256::digest(parent).as_slice()))?;
            q.bind((3,i64::from(request.seconds)))?;
            q.bind((4,i64::from(admin && !restricted)))?;
            q.bind((5,i64::from(restricted)))?;
            q.next()?;
            for name in &request.grants {
                let mut q=db.prepare("INSERT OR IGNORE INTO dependent_grant SELECT ?1,name FROM scheduling_grant WHERE name=?2 AND grantee=?3")?;
                q.bind((1,digest.as_slice()))?;
                q.bind((2,name.as_str()))?;
                q.bind((3,account.name.as_str()))?;
                q.next()?;
                if db.change_count()!=1 {return Err(CommitError::Forbidden);}
            }
            Ok(token)
        })
    }

    pub(crate) fn dependents(&self, parent: &[u8]) -> Result<Vec<DependentInfo>, CommitError> {
        self.inspect(|db|{
            if authenticate(db,parent)?.dependent.is_some(){return Err(CommitError::Forbidden);}
            let mut q=db.prepare("SELECT hex(token_hash),expires_at,administrator,restricted FROM dependent_session WHERE parent=?1 AND expires_at>unixepoch() ORDER BY expires_at,token_hash")?;
            q.bind((1,Sha256::digest(parent).as_slice()))?;
            let mut sessions=Vec::new();
            while q.next()?==State::Row {
                sessions.push(dependent_info(db,q.read(0)?,q.read(1)?,q.read::<i64,_>(2)?!=0,q.read::<i64,_>(3)?!=0)?);
            }
            Ok(sessions)
        })
    }

    pub(crate) fn revoke_dependent(&self, parent: &[u8], id: &str) -> Result<(), CommitError> {
        self.private_transaction(|db| {
            if authenticate(db, parent)?.dependent.is_some() {
                return Err(CommitError::Forbidden);
            }
            let mut q = db.prepare("DELETE FROM dependent_session WHERE parent=?1 AND hex(token_hash)=?2")?;
            q.bind((1, Sha256::digest(parent).as_slice()))?;
            q.bind((2, id))?;
            q.next()?;
            Ok(())
        })
    }
}

pub(crate) fn authenticate(db: &Connection, token: &[u8]) -> Result<Account, CommitError> {
    if token.len() != 32 {
        return Err(CommitError::Unauthenticated);
    }
    let digest = Sha256::digest(token);
    let mut statement = db.prepare(
        "SELECT s.account, a.account IS NOT NULL
         FROM login_session s LEFT JOIN college_administrator a ON a.account = s.account
         WHERE s.token_hash = ?1 AND s.expires_at > unixepoch()",
    )?;
    statement.bind((1, digest.as_slice()))?;
    if statement.next()? != State::Row {
        let mut q=db.prepare("SELECT s.account,hex(d.token_hash),d.expires_at,d.administrator,d.restricted,a.account IS NOT NULL
          FROM dependent_session d JOIN login_session s ON d.parent=s.token_hash LEFT JOIN college_administrator a ON a.account=s.account
          WHERE d.token_hash=?1 AND min(s.expires_at,d.expires_at)>unixepoch()")?;
        q.bind((1, digest.as_slice()))?;
        if q.next()? != State::Row {
            return Err(CommitError::Unauthenticated);
        }
        let info = dependent_info(db, q.read(1)?, q.read(2)?, q.read::<i64, _>(3)? != 0, q.read::<i64, _>(4)? != 0)?;
        if info.administrator && q.read::<i64, _>(5)? == 0 {
            return Err(CommitError::Forbidden);
        }
        return Ok(Account { name: q.read(0)?, college_administrator: info.administrator, dependent: Some(info) });
    }
    Ok(Account { dependent: None, name: statement.read(0)?, college_administrator: statement.read::<i64, _>(1)? != 0 })
}

pub(crate) fn create_account(db: &Connection, name: &str, verifier: Option<&str>) -> Result<(), CommitError> {
    if name.trim().is_empty() || name.contains('\0') {
        return Err(CommitError::Invalid("invalid account name".into()));
    }
    let mut statement = db.prepare("INSERT INTO account VALUES (?1, ?2)")?;
    statement.bind((1, name))?;
    statement.bind((2, verifier))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn bootstrap_account(db: &Connection, name: &str, verifier: &str) -> Result<(), CommitError> {
    create_account(db, name, Some(verifier))?;
    let mut statement = db.prepare("INSERT INTO college_administrator VALUES (?1)")?;
    statement.bind((1, name))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn provision(db: &Connection, name: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("INSERT INTO account(name) VALUES (?1) ON CONFLICT(name) DO NOTHING")?;
    statement.bind((1, name))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn rename(db: &Connection, old: &str, new: &str) -> Result<(), CommitError> {
    let mut statement = db.prepare("UPDATE account SET name = ?1 WHERE name = ?2")?;
    statement.bind((1, new))?;
    statement.bind((2, old))?;
    statement.next()?;
    Ok(())
}

pub(crate) fn remove_faculty(db: &Connection, name: &str) -> Result<(), CommitError> {
    // Administrator accounts have an independent lifecycle.
    let mut statement =
        db.prepare("DELETE FROM account WHERE name = ?1 AND name NOT IN (SELECT account FROM college_administrator)")?;
    statement.bind((1, name))?;
    statement.next()?;
    Ok(())
}

fn password_verifier(db: &Connection, name: &str) -> Result<Option<String>, CommitError> {
    let mut statement = db.prepare("SELECT password_verifier FROM account WHERE name = ?1")?;
    statement.bind((1, name))?;
    if statement.next()? == State::Row { Ok(statement.read(0)?) } else { Ok(None) }
}

pub(crate) fn hash_password(password: &str) -> Result<String, CommitError> {
    validate_password(password)?;
    let salt = SaltString::encode_b64(&random_bytes::<16>()?).map_err(|_| CommitError::CredentialFailure)?;
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|_| CommitError::CredentialFailure)?
        .to_string())
}

fn validate_password(password: &str) -> Result<(), CommitError> {
    if !(1..=1024).contains(&password.len()) {
        return Err(CommitError::Invalid("password must contain 1–1024 bytes".into()));
    }
    Ok(())
}

fn random_bytes<const N: usize>() -> Result<[u8; N], CommitError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| CommitError::CredentialFailure)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn dependent_expiry_is_independent_of_parent() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let verifier = hash_password("initial").unwrap();
        store.private_transaction(|db| create_account(db, "Faculty", Some(&verifier))).unwrap();
        let parent = store.login("Faculty", "initial").unwrap();
        let child = store.issue_dependent(&parent, false, DependentRequest { seconds: 300, grants: vec![] }).unwrap();
        store
            .private_transaction(|db| {
                db.execute("UPDATE dependent_session SET expires_at=unixepoch()")?;
                assert!(matches!(authenticate(db, &child), Err(CommitError::Unauthenticated)));
                assert_eq!(authenticate(db, &parent)?.name, "Faculty");
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn session_expires_ninety_days_after_login() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let verifier = hash_password("initial").unwrap();
        store.private_transaction(|db| create_account(db, "Faculty", Some(&verifier))).unwrap();
        let token = store.login("Faculty", "initial").unwrap();
        store
            .private_transaction(|db| {
                let mut lifetime = db.prepare("SELECT expires_at - unixepoch() FROM login_session")?;
                assert_eq!(lifetime.next()?, State::Row);
                assert!((90 * 86400 - 5..=90 * 86400).contains(&lifetime.read::<i64, _>(0)?));
                drop(lifetime);
                db.execute("UPDATE login_session SET expires_at = expires_at - 89 * 86400")?;
                assert_eq!(authenticate(db, &token)?.name, "Faculty");
                db.execute("UPDATE login_session SET expires_at = unixepoch()")?;
                assert!(matches!(authenticate(db, &token), Err(CommitError::Unauthenticated)));
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn password_authority_and_session_revocation() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .private_transaction(|db| {
                db.execute(
                    "INSERT INTO account(name) VALUES ('Admin'), ('Faculty');
                        INSERT INTO college_administrator VALUES ('Admin');",
                )?;
                let hash = hash_password("admin initial")?;
                let mut statement = db.prepare("UPDATE account SET password_verifier = ?1 WHERE name = 'Admin'")?;
                statement.bind((1, hash.as_str()))?;
                statement.next()?;
                Ok(())
            })
            .unwrap();
        let admin = store.login("Admin", "admin initial").unwrap();
        assert!(matches!(store.login("Faculty", "initial"), Err(CommitError::Unauthenticated)));
        assert!(matches!(store.set_password(&admin, false, "Faculty", Some("initial")), Err(CommitError::Forbidden)));
        store.set_password(&admin, true, "Faculty", Some("initial")).unwrap();
        let faculty = store.login("Faculty", "initial").unwrap();
        assert!(matches!(
            store.set_password(&faculty, true, "Admin", Some("replacement")),
            Err(CommitError::Forbidden)
        ));
        store
            .private_transaction(|db| {
                db.execute("DELETE FROM password_self_service WHERE account = 'Faculty'")?;
                Ok(())
            })
            .unwrap();
        assert!(matches!(store.set_password(&faculty, false, "Faculty", Some("updated")), Err(CommitError::Forbidden)));
        store
            .private_transaction(|db| {
                db.execute("INSERT INTO password_self_service VALUES ('Faculty')")?;
                Ok(())
            })
            .unwrap();
        store.set_password(&faculty, false, "Faculty", Some("updated")).unwrap();
        assert!(matches!(store.login("Faculty", "initial"), Err(CommitError::Unauthenticated)));
        assert!(store.login("Faculty", "updated").is_ok());
        store.set_password(&admin, true, "Faculty", None).unwrap();
        assert!(matches!(store.login("Faculty", "updated"), Err(CommitError::Unauthenticated)));
        assert!(matches!(
            store.set_password(&faculty, false, "Faculty", Some("resurrected")),
            Err(CommitError::Unauthenticated)
        ));
    }
}
