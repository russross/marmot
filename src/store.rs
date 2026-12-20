//! Durable optimistic transactions for canonical logical records.
use crate::sync::Published;
use crate::wire::{Record, record::Value};
use prost::Message;
use sqlite::{Connection, ConnectionThreadSafe, State};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

pub(crate) mod accounts;
mod availability;
pub(crate) mod calendar;
pub(crate) mod catalog;
mod curriculum;
pub(crate) mod facilities;
pub(crate) mod meetings;
mod migrations;
pub(crate) mod organization;
mod placement;
pub mod policies;
mod preferences;
pub(crate) mod sections;
pub use accounts::Account;

use crate::transactions::apply_changes;
pub use crate::transactions::{Change, CommitError, Records};

pub struct ReceiptContext {
    pub account: Option<String>,
    pub identity: Vec<u8>,
}

pub struct Store {
    writer: Mutex<ConnectionThreadSafe>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, CommitError> {
        let writer = Connection::open_thread_safe(path)?;
        writer.execute(
            "PRAGMA busy_timeout = 5000;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;",
        )?;
        let store = Self { writer: Mutex::new(writer) };
        store.private_transaction(|db| {
            if db.prepare("SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'records'")?.next()?
                == State::Row
            {
                return Err(CommitError::Invalid("serialized scheduling schema is unsupported".into()));
            }
            migrations::apply(db)?;
            db.execute(
                "CREATE TABLE IF NOT EXISTS receipts (
                    operation BLOB PRIMARY KEY, request BLOB NOT NULL, root BLOB NOT NULL,
                    account TEXT REFERENCES account(name) ON UPDATE CASCADE ON DELETE SET NULL
                 ) WITHOUT ROWID;",
            )?;
            db.execute(calendar::SCHEMA)?;
            db.execute(facilities::SCHEMA)?;
            db.execute(organization::SCHEMA)?;
            db.execute(catalog::SCHEMA)?;
            db.execute(availability::SCHEMA)?;
            db.execute(sections::SCHEMA)?;
            meetings::create(db)?;
            db.execute(curriculum::SCHEMA)?;
            db.execute(placement::SCHEMA)?;
            db.execute(preferences::SCHEMA)?;
            db.execute(accounts::SCHEMA)?;
            db.execute(policies::VERSION_SCHEMA)?;
            policies::validate_schema(db)?;
            db.execute(policies::SCHEMA)?;
            db.execute(policies::CUSTOM_POLICY_SCHEMA)?;
            db.execute(include_str!("store/migrations/003-dependent.sql"))?;
            Ok(())
        })?;
        Ok(store)
    }

    fn private_transaction<T>(
        &self,
        edit: impl FnOnce(&Connection) -> Result<T, CommitError>,
    ) -> Result<T, CommitError> {
        let db = self.writer.lock().unwrap();
        db.execute("BEGIN IMMEDIATE")?;
        let transaction = Transaction(&db);
        let result = edit(&db)?;
        transaction.commit()?;
        Ok(result)
    }

    pub(crate) fn preview<T>(
        &self,
        evaluate: impl FnOnce(&Connection, &Records) -> Result<T, CommitError>,
    ) -> Result<T, CommitError> {
        let db = self.writer.lock().unwrap();
        db.execute("BEGIN IMMEDIATE")?;
        let _rollback = Transaction(&db);
        evaluate(&db, &load(&db)?)
    }

    pub fn records(&self) -> Result<Records, CommitError> {
        load(&self.writer.lock().unwrap())
    }

    pub(crate) fn inspect<T>(
        &self,
        inspect: impl FnOnce(&Connection) -> Result<T, CommitError>,
    ) -> Result<T, CommitError> {
        let db = self.writer.lock().unwrap();
        inspect(&db)
    }

    pub(crate) fn read<T>(
        &self,
        read: impl FnOnce(&Connection, &Records) -> Result<T, CommitError>,
    ) -> Result<T, CommitError> {
        self.inspect(|db| read(db, &load(db)?))
    }

    pub fn audit(
        &self,
        prepare: impl FnOnce(&Connection, &Records) -> Result<Published, CommitError>,
        save: impl FnOnce(&Published, &Published) -> Result<(), CommitError>,
        publisher: &watch::Sender<Arc<Published>>,
    ) -> Result<bool, CommitError> {
        // Share the commit lock from the durable read through publication.
        // Otherwise an audit could overwrite a newer successful commit.
        let db = self.writer.lock().unwrap();
        let rebuilt = prepare(&db, &load(&db)?)?;
        let current = Arc::clone(&publisher.borrow());
        if current.root() == rebuilt.root() {
            return Ok(false);
        }
        save(&current, &rebuilt)?;
        publisher.send_replace(Arc::new(rebuilt));
        Ok(true)
    }

    /// Prepare validates scheduling invariants and constructs one publishable
    /// snapshot. A successful commit publishes while still holding the writer.
    pub fn commit(
        &self,
        operation: &[u8],
        changes: &[Change],
        context: impl FnOnce(&Connection) -> Result<ReceiptContext, CommitError>,
        prepare: impl FnOnce(&Connection, &Records, &mut Records) -> Result<Published, CommitError>,
        publisher: &watch::Sender<Arc<Published>>,
    ) -> Result<Vec<u8>, CommitError> {
        if operation.is_empty() {
            return Err(CommitError::Invalid("operation ID is empty".into()));
        }
        let mut keys = BTreeSet::new();
        if changes.iter().any(|change| change.key.is_empty() || !keys.insert(&change.key)) {
            return Err(CommitError::Invalid("empty or duplicate change key".into()));
        }

        let db = self.writer.lock().unwrap();
        db.execute("BEGIN IMMEDIATE")?;
        let transaction = Transaction(&db);
        let context = context(&db)?;
        let mut request = (context.identity.len() as u64).to_be_bytes().to_vec();
        request.extend_from_slice(&context.identity);
        request.extend(request_bytes(changes));
        if let Some(root) = receipt(&db, operation, &request, context.account.as_deref())? {
            return Ok(root);
        }

        // Compare whole logical values against the committed database state
        // before applying any changes to the prospective scheduling state.
        let base = load(&db)?;
        let mut state = apply_changes(&base, changes)?;

        // Bind the authenticated owner before candidate writes. A rename
        // inside the candidate then cascades to the newly reserved receipt.
        let mut statement = db.prepare("INSERT INTO receipts VALUES (?1, ?2, X'', ?3)")?;
        statement.bind((1, operation))?;
        statement.bind((2, request.as_slice()))?;
        statement.bind((3, context.account.as_deref()))?;
        statement.next()?;
        drop(statement);

        // Preparation can expand cascades against the same committed state
        // used for optimistic comparison. Persist the resulting delta after
        // validation, so each rewrite is covered by the receipt transaction.
        let published = prepare(&db, &base, &mut state)?;
        for key in base.keys().filter(|key| !state.contains_key(*key)) {
            if calendar::handles(key) {
                calendar::delete(&db, key)?;
                continue;
            }
            if facilities::handles(key) {
                facilities::delete(&db, key)?;
                continue;
            }
            if organization::handles(key) {
                organization::delete(&db, key)?;
                continue;
            }
            if catalog::handles(key) {
                catalog::delete(&db, key)?;
                continue;
            }
            if availability::handles(key) {
                availability::delete(&db, key)?;
                continue;
            }
            if preferences::handles(key) {
                preferences::delete(&db, key)?;
                continue;
            }

            if meetings::handles(key) {
                meetings::delete(&db, key)?;
                continue;
            }
            if sections::handles(key) {
                sections::delete(&db, key)?;
                continue;
            }
            if placement::handles(key) {
                placement::delete(&db, key)?;
                continue;
            }
            if !curriculum::handles(key) {
                return Err(CommitError::Invalid("unknown stored record key".into()));
            }
            curriculum::delete(&db, key)?;
        }
        // Natural-key order writes rooms and slots before their tag memberships.
        for (key, value) in state.iter().filter(|(key, value)| base.get(*key) != Some(*value)) {
            if calendar::handles(key) {
                calendar::save(&db, key, value)?;
                continue;
            }
            if facilities::handles(key) {
                facilities::save(&db, value)?;
                continue;
            }
            if organization::handles(key) {
                organization::save(&db, value)?;
                continue;
            }
            if catalog::handles(key) {
                catalog::save(&db, value)?;
                continue;
            }
            if availability::handles(key) {
                availability::save(&db, value)?;
                continue;
            }
            if preferences::handles(key) {
                preferences::save(&db, value)?;
                continue;
            }

            if meetings::handles(key) {
                meetings::save(&db, value)?;
                continue;
            }
            if sections::handles(key) {
                sections::save(&db, value)?;
                continue;
            }
            if placement::handles(key) {
                placement::save(&db, value)?;
                continue;
            }
            if !curriculum::handles(key) {
                return Err(CommitError::Invalid("unknown stored record key".into()));
            }
            curriculum::save(&db, value)?;
        }
        meetings::sync_join_members(&db, &base, &state)?;
        placement::sync_targets(&db, &base, &state)?;
        let root = published.root().hash;
        let mut statement = db.prepare("UPDATE receipts SET root = ?2 WHERE operation = ?1")?;
        statement.bind((1, operation))?;
        statement.bind((2, root.as_slice()))?;
        statement.next()?;
        drop(statement);
        transaction.commit()?;
        publisher.send_if_modified(|current| {
            if current.root().hash == root {
                return false;
            }
            *current = Arc::new(published);
            true
        });
        Ok(root)
    }
}

fn load(db: &Connection) -> Result<Records, CommitError> {
    let mut result = Records::new();
    calendar::load(db, &mut result)?;
    facilities::load(db, &mut result)?;
    organization::load(db, &mut result)?;
    catalog::load(db, &mut result)?;
    availability::load(db, &mut result)?;
    preferences::load(db, &mut result)?;
    sections::load(db, &mut result)?;
    meetings::load(db, &mut result)?;
    curriculum::load(db, &mut result)?;
    placement::load(db, &mut result)?;
    Ok(result)
}

fn insert_record(records: &mut Records, key: Vec<u8>, value: Value) -> Result<(), CommitError> {
    if records.insert(key, Record { value: Some(value) }.encode_to_vec()).is_some() {
        return Err(CommitError::Invalid("duplicate stored record".into()));
    }
    Ok(())
}

fn receipt(
    db: &Connection,
    operation: &[u8],
    request: &[u8],
    account: Option<&str>,
) -> Result<Option<Vec<u8>>, CommitError> {
    let mut statement = db.prepare("SELECT request, root, account FROM receipts WHERE operation = ?1")?;
    statement.bind((1, operation))?;
    if statement.next()? == State::Done {
        return Ok(None);
    }
    if statement.read::<Option<String>, _>(2)?.as_deref() != account {
        return Err(CommitError::Forbidden);
    }
    if statement.read::<Vec<u8>, _>(0)? != request {
        return Err(CommitError::Invalid("operation ID already used for a different request".into()));
    }
    Ok(Some(statement.read(1)?))
}

fn request_bytes(changes: &[Change]) -> Vec<u8> {
    // Length framing distinguishes arbitrary keys, empty values and absence.
    fn frame(output: &mut Vec<u8>, value: &[u8]) {
        output.extend((value.len() as u64).to_be_bytes());
        output.extend_from_slice(value);
    }
    let mut output = Vec::new();
    for change in changes {
        frame(&mut output, &change.key);
        for value in [&change.before, &change.after] {
            output.push(u8::from(value.is_some()));
            if let Some(value) = value {
                frame(&mut output, value);
            }
        }
    }
    output
}

struct Transaction<'a>(&'a Connection);

impl Transaction<'_> {
    fn commit(&self) -> Result<(), sqlite::Error> {
        self.0.execute("COMMIT")
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        let _ = self.0.execute("ROLLBACK");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::{
        SyncService,
        wire::{Leaf, Path as WirePath},
    };

    fn prepare(_: &Connection, _: &Records, records: &mut Records) -> Result<Published, CommitError> {
        let leaves = records
            .iter()
            .map(|(key, value)| Leaf { path: Some(WirePath { keys: vec![key.clone()] }), value: value.clone() });
        Published::new(leaves.collect()).map_err(|error| CommitError::Invalid(error.into()))
    }

    #[test]
    fn incompatible_authorization_schema_is_rejected_on_open() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("term.db");
        let store = Store::open(&path).unwrap();
        store
            .private_transaction(|db| {
                db.execute("UPDATE authorization_schema SET version = version + 1")?;
                Ok(())
            })
            .unwrap();
        drop(store);
        assert!(matches!(
            Store::open(&path),
            Err(CommitError::Invalid(message)) if message.starts_with("unsupported authorization schema version")
        ));
    }

    #[test]
    fn receipt_ownership_follows_renames_and_prevents_name_reuse() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let (publisher, _) = SyncService::new(Published::new(vec![]).unwrap());
        store.private_transaction(|db| accounts::provision(db, "Alice")).unwrap();
        let context = |name: &str| ReceiptContext { account: Some(name.into()), identity: b"request".to_vec() };
        let root = store
            .commit(
                b"rename self",
                &[],
                |_| Ok(context("Alice")),
                |db, base, next| {
                    accounts::rename(db, "Alice", "Alice Smith")?;
                    prepare(db, base, next)
                },
                &publisher,
            )
            .unwrap();

        assert_eq!(
            store
                .commit(
                    b"rename self",
                    &[],
                    |_| Ok(context("Alice Smith")),
                    |_, _, _| panic!("receipt retry must not execute writes"),
                    &publisher,
                )
                .unwrap(),
            root
        );
        store.private_transaction(|db| accounts::provision(db, "Alice")).unwrap();
        assert!(matches!(
            store.commit(b"rename self", &[], |_| Ok(context("Alice")), prepare, &publisher,),
            Err(CommitError::Forbidden)
        ));
        store
            .private_transaction(|db| {
                accounts::remove_faculty(db, "Alice Smith")?;
                accounts::provision(db, "Alice Smith")
            })
            .unwrap();
        assert!(matches!(
            store.commit(b"rename self", &[], |_| Ok(context("Alice Smith")), prepare, &publisher,),
            Err(CommitError::Forbidden)
        ));
    }

    #[test]
    fn retries_conflicts_and_validation_preserve_committed_values() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let (publisher, _) = SyncService::new(
            prepare(&Connection::open(":memory:").unwrap(), &Records::new(), &mut Records::new()).unwrap(),
        );
        let create_building = |name: &str| {
            let (key, value) = crate::transactions::canonical(Record {
                value: Some(Value::Building(crate::wire::Building { name: name.into(), display_name: None })),
            })
            .unwrap();
            Change { key, before: None, after: Some(value) }
        };
        let create = create_building("Smith");
        let root = store
            .commit(
                b"first",
                std::slice::from_ref(&create),
                |_| Ok(ReceiptContext { account: None, identity: vec![] }),
                prepare,
                &publisher,
            )
            .unwrap();
        let retry = store
            .commit(
                b"first",
                std::slice::from_ref(&create),
                |_| Ok(ReceiptContext { account: None, identity: vec![] }),
                prepare,
                &publisher,
            )
            .unwrap();
        assert_eq!(root, retry);

        let unrelated = create_building("Jones");
        let attempts = [unrelated, create_building("Smith")];
        let result = store.commit(
            b"stale",
            &attempts,
            |_| Ok(ReceiptContext { account: None, identity: vec![] }),
            prepare,
            &publisher,
        );
        assert!(matches!(result, Err(CommitError::Conflict(keys)) if keys == [create.key.clone()]));
        let result = store.commit(
            b"invalid",
            &attempts[..1],
            |_| Ok(ReceiptContext { account: None, identity: vec![] }),
            |_, _, _| Err(CommitError::Invalid("test".into())),
            &publisher,
        );
        assert!(matches!(result, Err(CommitError::Invalid(_))));
        assert_eq!(store.records().unwrap(), Records::from([(create.key, create.after.unwrap())]));
        assert_eq!(publisher.borrow().root().hash, root);
    }
}
