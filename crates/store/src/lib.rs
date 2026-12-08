#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Optional persistence for stored response turns and request logs.
//!
//! When a client sends `store: true`, the server writes the resolved turn to
//! the turn store so a later request can continue with
//! `previous_response_id`. When `[request_log]` is enabled, the server also
//! writes inspectable exchanges to a separate file.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use respondi_ir::Item;
use serde::{Deserialize, Serialize};

pub mod request_log;

pub use request_log::{
    RedbRequestLog, RequestLog, RequestLogError, RequestLogRecord, TraceHeader, TraceTransform,
};

const TURNS: TableDefinition<&str, &[u8]> = TableDefinition::new("turns");
const EXPIRY: TableDefinition<&[u8], u64> = TableDefinition::new("expiry");
const AGE: TableDefinition<&[u8], ()> = TableDefinition::new("age");
const META: TableDefinition<&str, u64> = TableDefinition::new("meta");

const TOTAL_BYTES: &str = "total_bytes";
const RECORD_VERSION: u32 = 1;

/// One response turn kept for `previous_response_id` continuation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredTurn {
    /// The response ID that identifies this turn.
    pub id: String,
    /// When the turn was created, in Unix seconds.
    pub created_at: i64,
    /// The response ID this turn continued from, when known.
    pub parent_id: Option<String>,
    /// The upstream that served the turn, when known.
    #[serde(default)]
    pub upstream: Option<String>,
    /// The provider-native model that served the turn, when known.
    #[serde(default)]
    pub model: Option<String>,
    /// The resolved input sent to the upstream.
    pub input: Vec<Item>,
    /// The output items produced by the upstream.
    pub output: Vec<Item>,
}

/// A stored turn could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The database file or its parent directory could not be opened.
    #[error("could not open the response store: {0}")]
    Open(String),
    /// A store operation failed.
    #[error("response store operation failed: {0}")]
    Backend(String),
    /// The turn exceeds the configured store budget.
    #[error("the turn is larger than the configured store budget")]
    TurnTooLarge,
    /// The record was written by an unknown version or is malformed.
    #[error("the stored turn record is corrupt")]
    Corrupt,
    /// The configured retention is below the storage resolution.
    #[error("store retention must be zero or at least one second")]
    InvalidRetention,
}

impl From<redb::Error> for StoreError {
    fn from(error: redb::Error) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::DatabaseError> for StoreError {
    fn from(error: redb::DatabaseError) -> Self {
        Self::Open(error.to_string())
    }
}

impl From<redb::TransactionError> for StoreError {
    fn from(error: redb::TransactionError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::TableError> for StoreError {
    fn from(error: redb::TableError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::StorageError> for StoreError {
    fn from(error: redb::StorageError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::CommitError> for StoreError {
    fn from(error: redb::CommitError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::CompactionError> for StoreError {
    fn from(error: redb::CompactionError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(_: serde_json::Error) -> Self {
        Self::Corrupt
    }
}

/// Persistence for turns referenced by `previous_response_id`.
#[async_trait]
pub trait Store: Send + Sync {
    /// Read one turn, or `None` when it is missing or expired.
    async fn get(&self, id: &str) -> Result<Option<StoredTurn>, StoreError>;
    /// Write one completed or incomplete turn.
    async fn put(&self, turn: StoredTurn) -> Result<(), StoreError>;
    /// Delete every expired turn.
    async fn prune(&self) -> Result<(), StoreError>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    version: u32,
    expires_at: u64,
    turn: StoredTurn,
}

/// A `redb`-backed store.
#[derive(Debug)]
pub struct RedbStore {
    db: Arc<Mutex<Database>>,
    retention: Duration,
    max_bytes: u64,
    path: PathBuf,
}

impl RedbStore {
    /// Open or create a store.
    pub fn open(
        path: impl AsRef<Path>,
        retention: Duration,
        max_bytes: u64,
    ) -> Result<Self, StoreError> {
        if !retention.is_zero() && retention.as_secs() == 0 {
            return Err(StoreError::InvalidRetention);
        }

        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| StoreError::Open(error.to_string()))?;
        }

        let db = Database::create(&path)?;
        let store = Self {
            db: Arc::new(Mutex::new(db)),
            retention,
            max_bytes: max_bytes.max(1),
            path,
        };
        store.initialize()?;
        Ok(store)
    }

    /// The database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn initialize(&self) -> Result<(), StoreError> {
        let mut db = self.lock()?;
        let txn = db.begin_write()?;
        {
            let mut meta = txn.open_table(META)?;
            if meta.get(TOTAL_BYTES)?.is_none() {
                meta.insert(TOTAL_BYTES, 0)?;
            }
            txn.open_table(TURNS)?;
            txn.open_table(EXPIRY)?;
            txn.open_table(AGE)?;
        }
        txn.commit()?;

        let removed = Self::prune_expired(&db)?;
        if removed > 0 {
            db.compact()?;
        }
        Ok(())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Database>, StoreError> {
        self.db
            .lock()
            .map_err(|_| StoreError::Backend("the store lock is poisoned".to_owned()))
    }

    fn get_locked(db: &Database, id: &str) -> Result<Option<StoredTurn>, StoreError> {
        let txn = db.begin_read()?;
        let turns = txn.open_table(TURNS)?;
        let Some(value) = turns.get(id)? else {
            return Ok(None);
        };
        let record: Record = serde_json::from_slice(value.value())?;
        if record.version != RECORD_VERSION {
            return Err(StoreError::Corrupt);
        }
        if record.expires_at != 0 && record.expires_at <= now_unix() {
            return Ok(None);
        }
        Ok(Some(record.turn))
    }

    fn put_locked(
        db: &Database,
        retention: Duration,
        max_bytes: u64,
        turn: StoredTurn,
    ) -> Result<(), StoreError> {
        let now = now_unix();
        let expires_at = if retention.is_zero() {
            0
        } else {
            now.saturating_add(retention.as_secs())
        };
        let record = Record {
            version: RECORD_VERSION,
            expires_at,
            turn,
        };
        let encoded = serde_json::to_vec(&record)?;
        let bytes = encoded.len() as u64;
        if bytes > max_bytes {
            return Err(StoreError::TurnTooLarge);
        }

        let txn = db.begin_write()?;
        {
            let mut turns = txn.open_table(TURNS)?;
            let mut expiry = txn.open_table(EXPIRY)?;
            let mut age = txn.open_table(AGE)?;
            let mut meta = txn.open_table(META)?;
            let mut total = meta.get(TOTAL_BYTES)?.map_or(0, |value| value.value());

            let existing = turns.get(record.turn.id.as_str())?;
            let old_bytes = existing
                .as_ref()
                .map_or(0, |value| value.value().len() as u64);
            let old = existing
                .as_ref()
                .map(|value| serde_json::from_slice::<Record>(value.value()))
                .transpose()?;
            drop(existing);
            if let Some(old) = old {
                remove_indexes(&mut expiry, &mut age, &old)?;
                turns.remove(record.turn.id.as_str())?;
                total = total.saturating_sub(old_bytes);
            }

            let expired = collect_expired(&mut expiry, now)?;
            for (key, id, old_bytes) in expired {
                if let Some(value) = turns.get(id.as_str())? {
                    let record: Record = serde_json::from_slice(value.value())?;
                    drop(value);
                    age.remove(age_key(record.turn.created_at, &id).as_slice())?;
                }
                turns.remove(id.as_str())?;
                expiry.remove(key.as_slice())?;
                total = total.saturating_sub(old_bytes);
            }

            let expires_key = expiry_key(record.expires_at, &record.turn.id);
            let age_key = age_key(record.turn.created_at, &record.turn.id);
            turns.insert(record.turn.id.as_str(), encoded.as_slice())?;
            if record.expires_at != 0 {
                expiry.insert(expires_key.as_slice(), bytes)?;
            }
            age.insert(age_key.as_slice(), ())?;
            total = total.saturating_add(bytes);

            while total > max_bytes {
                let Some((key, id, old_bytes, old_expires_at)) = oldest(&mut age, &mut turns)?
                else {
                    break;
                };
                age.remove(key.as_slice())?;
                turns.remove(id.as_str())?;
                if old_expires_at != 0 {
                    expiry.remove(expiry_key(old_expires_at, &id).as_slice())?;
                }
                total = total.saturating_sub(old_bytes);
            }

            meta.insert(TOTAL_BYTES, total)?;
        }
        txn.commit()?;
        Ok(())
    }

    fn prune_expired(db: &Database) -> Result<u64, StoreError> {
        let now = now_unix();
        let txn = db.begin_write()?;
        let mut removed = 0u64;
        {
            let mut turns = txn.open_table(TURNS)?;
            let mut expiry = txn.open_table(EXPIRY)?;
            let mut age = txn.open_table(AGE)?;
            let mut meta = txn.open_table(META)?;
            let mut total = meta.get(TOTAL_BYTES)?.map_or(0, |value| value.value());

            let expired = collect_expired(&mut expiry, now)?;
            for (key, id, bytes) in expired {
                if let Some(value) = turns.get(id.as_str())? {
                    let record: Record = serde_json::from_slice(value.value())?;
                    drop(value);
                    age.remove(age_key(record.turn.created_at, &id).as_slice())?;
                }
                turns.remove(id.as_str())?;
                expiry.remove(key.as_slice())?;
                total = total.saturating_sub(bytes);
                removed = removed.saturating_add(bytes);
            }
            meta.insert(TOTAL_BYTES, total)?;
        }
        txn.commit()?;
        Ok(removed)
    }
}

#[async_trait]
impl Store for RedbStore {
    async fn get(&self, id: &str) -> Result<Option<StoredTurn>, StoreError> {
        let db = self.db.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || {
            let db = db
                .lock()
                .map_err(|_| StoreError::Backend("the store lock is poisoned".to_owned()))?;
            Self::get_locked(&db, &id)
        })
        .await
        .map_err(|error| StoreError::Backend(error.to_string()))?
    }

    async fn put(&self, turn: StoredTurn) -> Result<(), StoreError> {
        let db = self.db.clone();
        let retention = self.retention;
        let max_bytes = self.max_bytes;
        tokio::task::spawn_blocking(move || {
            let db = db
                .lock()
                .map_err(|_| StoreError::Backend("the store lock is poisoned".to_owned()))?;
            Self::put_locked(&db, retention, max_bytes, turn)
        })
        .await
        .map_err(|error| StoreError::Backend(error.to_string()))?
    }

    async fn prune(&self) -> Result<(), StoreError> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            let mut db = db
                .lock()
                .map_err(|_| StoreError::Backend("the store lock is poisoned".to_owned()))?;
            if Self::prune_expired(&db)? > 0 {
                db.compact()?;
            }
            Ok(())
        })
        .await
        .map_err(|error| StoreError::Backend(error.to_string()))?
    }
}

type ExpiredEntry = (Vec<u8>, String, u64);
type EvictedEntry = (Vec<u8>, String, u64, u64);

fn collect_expired(
    expiry: &mut redb::Table<'_, &[u8], u64>,
    now: u64,
) -> Result<Vec<ExpiredEntry>, StoreError> {
    let upper = (now.saturating_add(1)).to_be_bytes();
    let mut expired = Vec::new();
    {
        let entries = expiry.range(..upper.as_slice())?;
        for entry in entries {
            let (key, value) = entry?;
            let key = key.value().to_vec();
            let Some(id) = key.get(8..).and_then(|id| std::str::from_utf8(id).ok()) else {
                return Err(StoreError::Corrupt);
            };
            let id = id.to_owned();
            expired.push((key, id, value.value()));
        }
    }
    Ok(expired)
}

fn oldest(
    age: &mut redb::Table<'_, &[u8], ()>,
    turns: &mut redb::Table<'_, &str, &[u8]>,
) -> Result<Option<EvictedEntry>, StoreError> {
    let Some(entry) = age.iter()?.next() else {
        return Ok(None);
    };
    let (key, _) = entry?;
    let key = key.value().to_vec();
    let Some(id) = key.get(8..).and_then(|id| std::str::from_utf8(id).ok()) else {
        return Err(StoreError::Corrupt);
    };
    let id = id.to_owned();
    let Some(value) = turns.get(id.as_str())? else {
        return Ok(None);
    };
    let record: Record = serde_json::from_slice(value.value())?;
    let bytes = value.value().len() as u64;
    drop(value);
    Ok(Some((key, id, bytes, record.expires_at)))
}

fn remove_indexes(
    expiry: &mut redb::Table<'_, &[u8], u64>,
    age: &mut redb::Table<'_, &[u8], ()>,
    record: &Record,
) -> Result<(), StoreError> {
    if record.expires_at != 0 {
        expiry.remove(expiry_key(record.expires_at, &record.turn.id).as_slice())?;
    }
    age.remove(age_key(record.turn.created_at, &record.turn.id).as_slice())?;
    Ok(())
}

fn expiry_key(expires_at: u64, id: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(8 + id.len());
    key.extend_from_slice(&expires_at.to_be_bytes());
    key.extend_from_slice(id.as_bytes());
    key
}

fn age_key(created_at: i64, id: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(8 + id.len());
    key.extend_from_slice(&(created_at.max(0) as u64).to_be_bytes());
    key.extend_from_slice(id.as_bytes());
    key
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
#[cfg(test)]
mod tests {
    use super::*;
    use respondi_ir::{Message, Part, Role};

    fn turn(id: &str, text: &str) -> StoredTurn {
        StoredTurn {
            id: id.to_owned(),
            created_at: now_unix() as i64,
            parent_id: None,
            upstream: Some("test".to_owned()),
            model: Some("test-model".to_owned()),
            input: vec![Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text(text.to_owned())],
                phase: None,
            })],
            output: vec![Item::Message(Message {
                role: Role::Assistant,
                parts: vec![Part::Text("reply".to_owned())],
                phase: None,
            })],
        }
    }

    #[tokio::test]
    async fn round_trips_a_turn() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store =
            RedbStore::open(dir.path().join("store.db"), Duration::ZERO, 1 << 20).expect("store");
        store.put(turn("resp_1", "hello")).await.expect("put");

        let stored = store.get("resp_1").await.expect("get").expect("turn");
        assert_eq!(stored.id, "resp_1");
        assert_eq!(stored.input.len(), 1);
        assert_eq!(stored.output.len(), 1);
        assert!(store.get("resp_missing").await.expect("get").is_none());
    }

    #[tokio::test]
    async fn preserves_reasoning_provenance() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store =
            RedbStore::open(dir.path().join("store.db"), Duration::ZERO, 1 << 20).expect("store");
        let mut turn = turn("resp_1", "hello");
        turn.output = vec![Item::Reasoning(respondi_ir::Reasoning {
            summary: vec!["thinking".to_owned()],
            encrypted_content: Some("sig_1".to_owned()),
            format: Some("anthropic-claude-v1".to_owned()),
            ..Default::default()
        })];
        store.put(turn.clone()).await.expect("put");

        let stored = store.get("resp_1").await.expect("get").expect("turn");
        assert_eq!(stored, turn);
    }

    #[tokio::test]
    async fn expires_old_turns() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = RedbStore::open(dir.path().join("store.db"), Duration::from_secs(1), 1 << 20)
            .expect("store");
        store.put(turn("resp_1", "hello")).await.expect("put");
        assert!(store.get("resp_1").await.expect("get").is_some());

        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert!(store.get("resp_1").await.expect("get").is_none());
        store.prune().await.expect("prune");
    }

    #[tokio::test]
    async fn evicts_the_oldest_turns_when_over_budget() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store =
            RedbStore::open(dir.path().join("store.db"), Duration::ZERO, 5_000).expect("store");
        let text = "x".repeat(2_000);
        store.put(turn("resp_1", &text)).await.expect("first");
        store.put(turn("resp_2", &text)).await.expect("second");
        store.put(turn("resp_3", &text)).await.expect("third");

        assert!(store.get("resp_1").await.expect("get").is_none());
        assert!(store.get("resp_3").await.expect("get").is_some());
    }

    #[tokio::test]
    async fn rejects_a_turn_larger_than_the_budget() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = RedbStore::open(dir.path().join("store.db"), Duration::ZERO, 8).expect("store");
        let error = store
            .put(turn("resp_1", "hello"))
            .await
            .expect_err("too large");
        assert!(matches!(error, StoreError::TurnTooLarge));
    }

    #[tokio::test]
    async fn reopens_a_persistent_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("store.db");
        {
            let store = RedbStore::open(&path, Duration::ZERO, 1 << 20).expect("store");
            store.put(turn("resp_1", "hello")).await.expect("put");
        }
        let store = RedbStore::open(&path, Duration::ZERO, 1 << 20).expect("reopen");
        assert!(store.get("resp_1").await.expect("get").is_some());
    }

    #[tokio::test]
    async fn rejects_corrupt_records() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("store.db");
        {
            let store = RedbStore::open(&path, Duration::ZERO, 1 << 20).expect("store");
            drop(store);
        }
        let db = Database::create(&path).expect("db");
        let txn = db.begin_write().expect("write");
        {
            let mut turns = txn.open_table(TURNS).expect("table");
            turns
                .insert("resp_bad", b"not json".as_slice())
                .expect("insert");
        }
        txn.commit().expect("commit");
        drop(db);

        let store = RedbStore::open(&path, Duration::ZERO, 1 << 20).expect("store");
        assert!(matches!(
            store.get("resp_bad").await,
            Err(StoreError::Corrupt)
        ));
    }
}
