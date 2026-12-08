//! Durable optimistic transactions for canonical logical records.
use crate::sync::Published;
use sqlite::{Connection, ConnectionThreadSafe, State};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

pub type Records = BTreeMap<Vec<u8>, Vec<u8>>;

pub struct Change {
    pub key: Vec<u8>,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

#[derive(Debug)]
pub enum CommitError {
    Conflict(Vec<Vec<u8>>),
    Invalid(String),
    ScoreReview(String),
    Storage(sqlite::Error),
}

impl From<sqlite::Error> for CommitError {
    fn from(error: sqlite::Error) -> Self {
        Self::Storage(error)
    }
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
             CREATE TABLE IF NOT EXISTS records (key BLOB PRIMARY KEY, value BLOB NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS receipts (
                operation BLOB PRIMARY KEY, request BLOB NOT NULL, root BLOB NOT NULL
             ) WITHOUT ROWID;",
        )?;
        Ok(Self { writer: Mutex::new(writer) })
    }

    pub fn records(&self) -> Result<Records, CommitError> {
        load(&self.writer.lock().unwrap())
    }

    pub fn audit(
        &self,
        prepare: impl FnOnce(&Records) -> Result<Published, CommitError>,
        save: impl FnOnce(&Published, &Published) -> Result<(), CommitError>,
        publisher: &watch::Sender<Arc<Published>>,
    ) -> Result<bool, CommitError> {
        // Share the commit lock from the durable read through publication.
        // Otherwise an audit could overwrite a newer successful commit.
        let db = self.writer.lock().unwrap();
        let rebuilt = prepare(&load(&db)?)?;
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
        context: &[u8],
        prepare: impl FnOnce(&Records, &mut Records) -> Result<Published, CommitError>,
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
        let mut request = (context.len() as u64).to_be_bytes().to_vec();
        request.extend_from_slice(context);
        request.extend(request_bytes(changes));
        if let Some(root) = receipt(&db, operation, &request)? {
            return Ok(root);
        }

        // Compare whole logical values against the committed database state
        // before applying any changes to the prospective scheduling state.
        let base = load(&db)?;
        let conflicts: Vec<_> = changes
            .iter()
            .filter(|change| base.get(&change.key) != change.before.as_ref())
            .map(|change| change.key.clone())
            .collect();
        if !conflicts.is_empty() {
            return Err(CommitError::Conflict(conflicts));
        }
        let mut state = base.clone();
        for change in changes {
            if let Some(after) = &change.after {
                state.insert(change.key.clone(), after.clone());
            } else {
                state.remove(&change.key);
            }
        }

        // Preparation can expand cascades against the same committed state
        // used for optimistic comparison. Persist the resulting delta after
        // validation, so each rewrite is covered by the receipt transaction.
        let published = prepare(&base, &mut state)?;
        for key in base.keys().filter(|key| !state.contains_key(*key)) {
            let mut statement = db.prepare("DELETE FROM records WHERE key = ?1")?;
            statement.bind((1, key.as_slice()))?;
            statement.next()?;
        }
        for (key, value) in state.iter().filter(|(key, value)| base.get(*key) != Some(*value)) {
            let mut statement = db
                .prepare("INSERT INTO records VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value")?;
            statement.bind((1, key.as_slice()))?;
            statement.bind((2, value.as_slice()))?;
            statement.next()?;
        }
        let root = published.root().hash;
        let mut statement = db.prepare("INSERT INTO receipts VALUES (?1, ?2, ?3)")?;
        statement.bind((1, operation))?;
        statement.bind((2, request.as_slice()))?;
        statement.bind((3, root.as_slice()))?;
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
    let mut result = BTreeMap::new();
    let mut statement = db.prepare("SELECT key, value FROM records")?;
    while statement.next()? == State::Row {
        result.insert(statement.read(0)?, statement.read(1)?);
    }
    Ok(result)
}

fn receipt(db: &Connection, operation: &[u8], request: &[u8]) -> Result<Option<Vec<u8>>, CommitError> {
    let mut statement = db.prepare("SELECT request, root FROM receipts WHERE operation = ?1")?;
    statement.bind((1, operation))?;
    if statement.next()? == State::Done {
        return Ok(None);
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

    fn prepare(_: &Records, records: &mut Records) -> Result<Published, CommitError> {
        let leaves = records
            .iter()
            .map(|(key, value)| Leaf { path: Some(WirePath { keys: vec![key.clone()] }), value: value.clone() });
        Published::new(leaves.collect()).map_err(|error| CommitError::Invalid(error.into()))
    }

    #[test]
    fn retries_conflicts_and_validation_preserve_committed_values() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let (publisher, _) = SyncService::new(prepare(&Records::new(), &mut Records::new()).unwrap());
        let create = Change { key: vec![1], before: None, after: Some(vec![2]) };
        let root = store.commit(b"first", std::slice::from_ref(&create), b"", prepare, &publisher).unwrap();
        let retry = store.commit(b"first", std::slice::from_ref(&create), b"", prepare, &publisher).unwrap();
        assert_eq!(root, retry);

        let unrelated = Change { key: vec![3], before: None, after: Some(vec![4]) };
        let attempts = [unrelated, create];
        let result = store.commit(b"stale", &attempts, b"", prepare, &publisher);
        assert!(matches!(result, Err(CommitError::Conflict(keys)) if keys == [vec![1]]));
        let result =
            store.commit(b"invalid", &attempts[..1], b"", |_, _| Err(CommitError::Invalid("test".into())), &publisher);
        assert!(matches!(result, Err(CommitError::Invalid(_))));
        assert_eq!(store.records().unwrap(), BTreeMap::from([(vec![1], vec![2])]));
        assert_eq!(publisher.borrow().root().hash, root);
    }
}
