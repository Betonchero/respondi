//! Opt-in persistence for request and response bodies.
//!
//! A record is only written when the operator enables `[request_log]`. Records
//! live in their own `redb` file, independent of the `previous_response_id`
//! store, and expire by age or by the total byte budget.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const RECORDS: TableDefinition<&str, &[u8]> = TableDefinition::new("request_records");
const EXPIRY: TableDefinition<&[u8], u64> = TableDefinition::new("request_expiry");
const AGE: TableDefinition<&[u8], ()> = TableDefinition::new("request_age");
const META: TableDefinition<&str, u64> = TableDefinition::new("request_meta");

const TOTAL_BYTES: &str = "total_bytes";
const RECORD_VERSION: u32 = 1;

/// One HTTP header captured from an upstream request.
///
/// A secret value is never stored; its `value` is `None` and `source` names the
/// `env:` variable instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceHeader {
    /// The header name.
    pub name: String,
    /// The literal value, or `None` for a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Where the value came from, such as `inline` or `env:NAME`.
    pub source: String,
    /// Whether the value is a secret.
    pub secret: bool,
    /// The effective scope, `provider` or `model`.
    pub scope: String,
}

/// One request transform applied to an upstream body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceTransform {
    /// The transform id.
    pub id: String,
    /// Where the script came from, such as `inline` or `file:path`.
    pub source: String,
    /// The jq program, so the dashboard can replay it later.
    pub script: String,
}

/// A persisted request/response exchange.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestLogRecord {
    /// The gateway request id.
    pub id: String,
    /// When the request started, in Unix milliseconds.
    pub created_at: i64,
    /// The HTTP method, or `WS` for a WebSocket turn.
    pub method: String,
    /// The request path.
    pub path: String,
    /// The requested or served model.
    #[serde(default)]
    pub model: Option<String>,
    /// The upstream that served the request.
    #[serde(default)]
    pub upstream: Option<String>,
    /// The HTTP status.
    pub status: u16,
    /// Total duration in milliseconds, or time to first byte for a stream.
    pub duration_ms: u64,
    /// Time to first byte for a streamed response.
    #[serde(default)]
    pub ttfb_ms: Option<u64>,
    /// Whether the response was streamed.
    pub stream: bool,
    /// Input tokens, when reported.
    #[serde(default)]
    pub input_tokens: Option<i64>,
    /// Output tokens, when reported.
    #[serde(default)]
    pub output_tokens: Option<i64>,
    /// Cached input tokens, when reported.
    #[serde(default)]
    pub cached_tokens: Option<i64>,
    /// Estimated cost in USD, when known.
    #[serde(default)]
    pub cost_usd: Option<f64>,
    /// The error message, when the request failed.
    #[serde(default)]
    pub error: Option<String>,
    /// The OpenResponses response id, when one was minted.
    #[serde(default)]
    pub response_id: Option<String>,
    /// The client-facing OpenResponses request body.
    #[serde(default)]
    pub request_body: Option<Value>,
    /// The terminal OpenResponses response body.
    #[serde(default)]
    pub response_body: Option<Value>,
    /// The provider-native body exactly as sent.
    #[serde(default)]
    pub upstream_request: Option<Value>,
    /// The provider-native body before request transforms ran.
    #[serde(default)]
    pub upstream_request_before: Option<Value>,
    /// The effective custom headers, with secrets redacted.
    #[serde(default)]
    pub headers: Vec<TraceHeader>,
    /// The effective request transforms, in apply order.
    #[serde(default)]
    pub transforms: Vec<TraceTransform>,
}

/// A request log could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum RequestLogError {
    /// The database file or its parent directory could not be opened.
    #[error("could not open the request log: {0}")]
    Open(String),
    /// A log operation failed.
    #[error("request log operation failed: {0}")]
    Backend(String),
    /// The record was written by an unknown version or is malformed.
    #[error("the request log record is corrupt")]
    Corrupt,
    /// The record is larger than the total log budget.
    #[error("the request record is larger than the configured log budget")]
    RecordTooLarge,
    /// The configured retention is below the storage resolution.
    #[error("request log retention must be zero or at least one second")]
    InvalidRetention,
}

impl From<redb::Error> for RequestLogError {
    fn from(error: redb::Error) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::DatabaseError> for RequestLogError {
    fn from(error: redb::DatabaseError) -> Self {
        Self::Open(error.to_string())
    }
}

impl From<redb::TransactionError> for RequestLogError {
    fn from(error: redb::TransactionError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::TableError> for RequestLogError {
    fn from(error: redb::TableError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::StorageError> for RequestLogError {
    fn from(error: redb::StorageError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::CommitError> for RequestLogError {
    fn from(error: redb::CommitError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<redb::CompactionError> for RequestLogError {
    fn from(error: redb::CompactionError) -> Self {
        Self::Backend(error.to_string())
    }
}

impl From<serde_json::Error> for RequestLogError {
    fn from(_: serde_json::Error) -> Self {
        Self::Corrupt
    }
}

/// Persistence for inspectable request and response bodies.
#[async_trait]
pub trait RequestLog: Send + Sync {
    /// Read one record, or `None` when it is missing or expired.
    async fn get(&self, id: &str) -> Result<Option<RequestLogRecord>, RequestLogError>;
    /// Write one completed exchange.
    async fn put(&self, record: RequestLogRecord) -> Result<(), RequestLogError>;
    /// The most recent records, newest first.
    async fn list(&self, limit: usize) -> Result<Vec<RequestLogRecord>, RequestLogError>;
    /// Delete every expired record.
    async fn prune(&self) -> Result<(), RequestLogError>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    version: u32,
    expires_at: u64,
    record: RequestLogRecord,
}

/// A `redb`-backed request log.
#[derive(Debug)]
pub struct RedbRequestLog {
    db: Arc<Mutex<Database>>,
    retention: Duration,
    max_bytes: u64,
    max_body_bytes: u64,
    path: PathBuf,
}

impl RedbRequestLog {
    /// Open or create a request log.
    ///
    /// `max_body_bytes` caps each captured body; `0` disables the cap.
    pub fn open(
        path: impl AsRef<Path>,
        retention: Duration,
        max_bytes: u64,
        max_body_bytes: u64,
    ) -> Result<Self, RequestLogError> {
        if !retention.is_zero() && retention.as_secs() == 0 {
            return Err(RequestLogError::InvalidRetention);
        }

        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| RequestLogError::Open(error.to_string()))?;
        }

        let db = Database::create(&path)?;
        let log = Self {
            db: Arc::new(Mutex::new(db)),
            retention,
            max_bytes: max_bytes.max(1),
            max_body_bytes,
            path,
        };
        log.initialize()?;
        Ok(log)
    }

    /// The database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn initialize(&self) -> Result<(), RequestLogError> {
        let mut db = self.lock()?;
        let txn = db.begin_write()?;
        {
            let mut meta = txn.open_table(META)?;
            if meta.get(TOTAL_BYTES)?.is_none() {
                meta.insert(TOTAL_BYTES, 0)?;
            }
            txn.open_table(RECORDS)?;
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

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Database>, RequestLogError> {
        self.db
            .lock()
            .map_err(|_| RequestLogError::Backend("the request log lock is poisoned".to_owned()))
    }

    fn get_locked(db: &Database, id: &str) -> Result<Option<RequestLogRecord>, RequestLogError> {
        let txn = db.begin_read()?;
        let records = txn.open_table(RECORDS)?;
        let Some(value) = records.get(id)? else {
            return Ok(None);
        };
        let record: Record = serde_json::from_slice(value.value())?;
        if record.version != RECORD_VERSION {
            return Err(RequestLogError::Corrupt);
        }
        if record.expires_at != 0 && record.expires_at <= now_unix() {
            return Ok(None);
        }
        Ok(Some(record.record))
    }

    fn list_locked(db: &Database, limit: usize) -> Result<Vec<RequestLogRecord>, RequestLogError> {
        let txn = db.begin_read()?;
        let records = txn.open_table(RECORDS)?;
        let now = now_unix();
        let mut entries = Vec::new();
        for entry in records.iter()? {
            let (_, value) = entry?;
            let record: Record = serde_json::from_slice(value.value())?;
            if record.version != RECORD_VERSION {
                return Err(RequestLogError::Corrupt);
            }
            if record.expires_at != 0 && record.expires_at <= now {
                continue;
            }
            entries.push(record.record);
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.created_at));
        entries.truncate(limit);
        Ok(entries)
    }

    fn put_locked(
        db: &Database,
        retention: Duration,
        max_bytes: u64,
        max_body_bytes: u64,
        mut record: RequestLogRecord,
    ) -> Result<(), RequestLogError> {
        record.request_body = cap_body(record.request_body, max_body_bytes);
        record.response_body = cap_body(record.response_body, max_body_bytes);
        record.upstream_request = cap_body(record.upstream_request, max_body_bytes);
        record.upstream_request_before = cap_body(record.upstream_request_before, max_body_bytes);

        let now = now_unix();
        let expires_at = if retention.is_zero() {
            0
        } else {
            now.saturating_add(retention.as_secs())
        };
        let envelope = Record {
            version: RECORD_VERSION,
            expires_at,
            record,
        };
        let encoded = serde_json::to_vec(&envelope)?;
        let bytes = encoded.len() as u64;
        if bytes > max_bytes {
            return Err(RequestLogError::RecordTooLarge);
        }

        let txn = db.begin_write()?;
        {
            let mut records = txn.open_table(RECORDS)?;
            let mut expiry = txn.open_table(EXPIRY)?;
            let mut age = txn.open_table(AGE)?;
            let mut meta = txn.open_table(META)?;
            let mut total = meta.get(TOTAL_BYTES)?.map_or(0, |value| value.value());

            let existing = records.get(envelope.record.id.as_str())?;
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
                records.remove(envelope.record.id.as_str())?;
                total = total.saturating_sub(old_bytes);
            }

            let expired = collect_expired(&mut expiry, now)?;
            for (key, id, old_bytes) in expired {
                if let Some(value) = records.get(id.as_str())? {
                    let record: Record = serde_json::from_slice(value.value())?;
                    drop(value);
                    age.remove(age_key(record.record.created_at, &id).as_slice())?;
                }
                records.remove(id.as_str())?;
                expiry.remove(key.as_slice())?;
                total = total.saturating_sub(old_bytes);
            }

            let expires_key = expiry_key(envelope.expires_at, &envelope.record.id);
            let age_key = age_key(envelope.record.created_at, &envelope.record.id);
            records.insert(envelope.record.id.as_str(), encoded.as_slice())?;
            if envelope.expires_at != 0 {
                expiry.insert(expires_key.as_slice(), bytes)?;
            }
            age.insert(age_key.as_slice(), ())?;
            total = total.saturating_add(bytes);

            while total > max_bytes {
                let Some((key, id, old_bytes, old_expires_at)) = oldest(&mut age, &mut records)?
                else {
                    break;
                };
                age.remove(key.as_slice())?;
                records.remove(id.as_str())?;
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

    fn prune_expired(db: &Database) -> Result<u64, RequestLogError> {
        let now = now_unix();
        let txn = db.begin_write()?;
        let mut removed = 0u64;
        {
            let mut records = txn.open_table(RECORDS)?;
            let mut expiry = txn.open_table(EXPIRY)?;
            let mut age = txn.open_table(AGE)?;
            let mut meta = txn.open_table(META)?;
            let mut total = meta.get(TOTAL_BYTES)?.map_or(0, |value| value.value());

            let expired = collect_expired(&mut expiry, now)?;
            for (key, id, bytes) in expired {
                if let Some(value) = records.get(id.as_str())? {
                    let record: Record = serde_json::from_slice(value.value())?;
                    drop(value);
                    age.remove(age_key(record.record.created_at, &id).as_slice())?;
                }
                records.remove(id.as_str())?;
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
impl RequestLog for RedbRequestLog {
    async fn get(&self, id: &str) -> Result<Option<RequestLogRecord>, RequestLogError> {
        let db = self.db.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || {
            let db = db.lock().map_err(|_| {
                RequestLogError::Backend("the request log lock is poisoned".to_owned())
            })?;
            Self::get_locked(&db, &id)
        })
        .await
        .map_err(|error| RequestLogError::Backend(error.to_string()))?
    }

    async fn put(&self, record: RequestLogRecord) -> Result<(), RequestLogError> {
        let db = self.db.clone();
        let retention = self.retention;
        let max_bytes = self.max_bytes;
        let max_body_bytes = self.max_body_bytes;
        tokio::task::spawn_blocking(move || {
            let db = db.lock().map_err(|_| {
                RequestLogError::Backend("the request log lock is poisoned".to_owned())
            })?;
            Self::put_locked(&db, retention, max_bytes, max_body_bytes, record)
        })
        .await
        .map_err(|error| RequestLogError::Backend(error.to_string()))?
    }

    async fn list(&self, limit: usize) -> Result<Vec<RequestLogRecord>, RequestLogError> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            let db = db.lock().map_err(|_| {
                RequestLogError::Backend("the request log lock is poisoned".to_owned())
            })?;
            Self::list_locked(&db, limit)
        })
        .await
        .map_err(|error| RequestLogError::Backend(error.to_string()))?
    }

    async fn prune(&self) -> Result<(), RequestLogError> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            let mut db = db.lock().map_err(|_| {
                RequestLogError::Backend("the request log lock is poisoned".to_owned())
            })?;
            if Self::prune_expired(&db)? > 0 {
                db.compact()?;
            }
            Ok(())
        })
        .await
        .map_err(|error| RequestLogError::Backend(error.to_string()))?
    }
}

fn cap_body(body: Option<Value>, max_body_bytes: u64) -> Option<Value> {
    let body = body?;
    if max_body_bytes == 0 {
        return Some(body);
    }
    match serde_json::to_vec(&body) {
        Ok(bytes) if bytes.len() as u64 > max_body_bytes => Some(serde_json::json!({
            "truncated": true,
            "bytes": bytes.len(),
        })),
        _ => Some(body),
    }
}

type ExpiredEntry = (Vec<u8>, String, u64);
type EvictedEntry = (Vec<u8>, String, u64, u64);

fn collect_expired(
    expiry: &mut redb::Table<'_, &[u8], u64>,
    now: u64,
) -> Result<Vec<ExpiredEntry>, RequestLogError> {
    let upper = (now.saturating_add(1)).to_be_bytes();
    let mut expired = Vec::new();
    {
        let entries = expiry.range(..upper.as_slice())?;
        for entry in entries {
            let (key, value) = entry?;
            let key = key.value().to_vec();
            let Some(id) = key.get(8..).and_then(|id| std::str::from_utf8(id).ok()) else {
                return Err(RequestLogError::Corrupt);
            };
            let id = id.to_owned();
            expired.push((key, id, value.value()));
        }
    }
    Ok(expired)
}

fn oldest(
    age: &mut redb::Table<'_, &[u8], ()>,
    records: &mut redb::Table<'_, &str, &[u8]>,
) -> Result<Option<EvictedEntry>, RequestLogError> {
    let Some(entry) = age.iter()?.next() else {
        return Ok(None);
    };
    let (key, _) = entry?;
    let key = key.value().to_vec();
    let Some(id) = key.get(8..).and_then(|id| std::str::from_utf8(id).ok()) else {
        return Err(RequestLogError::Corrupt);
    };
    let id = id.to_owned();
    let Some(value) = records.get(id.as_str())? else {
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
) -> Result<(), RequestLogError> {
    if record.expires_at != 0 {
        expiry.remove(expiry_key(record.expires_at, &record.record.id).as_slice())?;
    }
    age.remove(age_key(record.record.created_at, &record.record.id).as_slice())?;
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
    use serde_json::json;

    fn record(id: &str, text: &str) -> RequestLogRecord {
        RequestLogRecord {
            id: id.to_owned(),
            created_at: now_unix() as i64,
            method: "POST".to_owned(),
            path: "/v1/responses".to_owned(),
            model: Some("test/model".to_owned()),
            upstream: Some("test".to_owned()),
            status: 200,
            duration_ms: 12,
            ttfb_ms: None,
            stream: false,
            input_tokens: Some(3),
            output_tokens: Some(4),
            cached_tokens: None,
            cost_usd: None,
            error: None,
            response_id: Some("resp_1".to_owned()),
            request_body: Some(json!({"input": text})),
            response_body: Some(json!({"output": []})),
            upstream_request: Some(json!({"messages": []})),
            upstream_request_before: Some(json!({"messages": []})),
            headers: Vec::new(),
            transforms: Vec::new(),
        }
    }

    #[tokio::test]
    async fn round_trips_a_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = RedbRequestLog::open(dir.path().join("log.db"), Duration::ZERO, 1 << 20, 0)
            .expect("log");
        log.put(record("req_1", "hello")).await.expect("put");

        let stored = log.get("req_1").await.expect("get").expect("record");
        assert_eq!(stored.id, "req_1");
        assert_eq!(stored.request_body, Some(json!({"input": "hello"})));
        assert!(log.get("req_missing").await.expect("get").is_none());

        let listed = log.list(10).await.expect("list");
        assert_eq!(listed.len(), 1);
    }

    #[tokio::test]
    async fn caps_large_bodies() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = RedbRequestLog::open(dir.path().join("log.db"), Duration::ZERO, 1 << 20, 8)
            .expect("log");
        log.put(record("req_1", &"x".repeat(128)))
            .await
            .expect("put");

        let stored = log.get("req_1").await.expect("get").expect("record");
        let body = stored.request_body.expect("body");
        assert_eq!(body["truncated"], json!(true));
    }

    #[tokio::test]
    async fn expires_old_records() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = RedbRequestLog::open(
            dir.path().join("log.db"),
            Duration::from_secs(1),
            1 << 20,
            0,
        )
        .expect("log");
        log.put(record("req_1", "hello")).await.expect("put");
        assert!(log.get("req_1").await.expect("get").is_some());

        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert!(log.get("req_1").await.expect("get").is_none());
        log.prune().await.expect("prune");
    }

    #[tokio::test]
    async fn evicts_the_oldest_records_when_over_budget() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log =
            RedbRequestLog::open(dir.path().join("log.db"), Duration::ZERO, 5_000, 0).expect("log");
        let text = "x".repeat(2_000);
        log.put(record("req_1", &text)).await.expect("first");
        log.put(record("req_2", &text)).await.expect("second");
        log.put(record("req_3", &text)).await.expect("third");

        assert!(log.get("req_1").await.expect("get").is_none());
        assert!(log.get("req_3").await.expect("get").is_some());
    }

    #[tokio::test]
    async fn reopens_a_persistent_log() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("log.db");
        {
            let log = RedbRequestLog::open(&path, Duration::ZERO, 1 << 20, 0).expect("log");
            log.put(record("req_1", "hello")).await.expect("put");
        }
        let log = RedbRequestLog::open(&path, Duration::ZERO, 1 << 20, 0).expect("reopen");
        assert!(log.get("req_1").await.expect("get").is_some());
    }

    #[tokio::test]
    async fn rejects_records_larger_than_the_budget() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log =
            RedbRequestLog::open(dir.path().join("log.db"), Duration::ZERO, 8, 0).expect("log");
        let error = log
            .put(record("req_1", "hello"))
            .await
            .expect_err("too large");
        assert!(matches!(error, RequestLogError::RecordTooLarge));
    }
}
