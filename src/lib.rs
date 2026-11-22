//! Siftwake engine: transactional WAL and immutable indexed segments.
//!
//! The default `bounded-engine` profile provides paged indexes, checked grouped
//! search and `Database::commit_streamed` for bounded streamed ingest. The
//! owned `Database::commit` API retains its existing limits and delta behavior;
//! caller-owned batches and query results are not a total process memory cap.
//! `--no-default-features` retains the reference implementation for comparison.
// The reference profile compiles shared helpers that only bounded paths call.
#![cfg_attr(not(feature = "bounded-engine"), allow(dead_code))]
mod access;
pub mod adapters;
pub use access::ReadWait as SnapshotReadWait;
mod binary_batch;
#[cfg(test)]
mod binary_batch_tests;
mod bounded;
#[cfg(feature = "bounded-engine")]
mod cancel;
#[cfg(feature = "bounded-engine")]
pub use cancel::CancelToken;
mod engine;
mod format;
mod index;
#[cfg(feature = "streaming-open")]
mod json_stream;
mod manifest;
#[cfg(feature = "diagnostic-memory")]
pub mod memory;
pub mod model;
mod payload;
mod query;
mod reclaim;
#[cfg(feature = "experimental-rkyv-payload")]
pub mod rkyv_payload;
mod segment;
/// Bounded volatile cache counters for the final K/A/D diagnostic experiment.
#[cfg(all(feature = "diagnostic-timing", feature = "bounded-engine"))]
pub fn term_cache_diagnostics() -> serde_json::Value {
    segment::term_cache_diagnostics()
}
#[cfg(all(
    feature = "experimental-shared-documents",
    not(feature = "experimental-wal-delta")
))]
mod shared_documents;
mod source_records;
mod spill;
#[cfg(feature = "diagnostic-timing")]
pub mod timing;
#[cfg(any(feature = "experimental-wal-delta", feature = "bounded-engine"))]
mod wal_delta;
#[cfg(feature = "write-buffer-budget")]
pub mod write_budget;
#[cfg(feature = "mtime-order")]
pub use engine::OrderIndexReport;
#[cfg(feature = "word-dictionary")]
pub use engine::WordIndexReport;
#[cfg(feature = "bounded-engine")]
pub use engine::{ChunkedCommit, ChunkedCommitError};
pub use engine::{ContentStats, MaintenanceStep};
pub use engine::{
    Database, Snapshot, SnapshotAdmission, SnapshotPublication, SnapshotReader, SnapshotRelease,
};
#[cfg(feature = "bounded-engine")]
pub use engine::{OpeningDatabase, OpeningFailure};
#[cfg(feature = "bounded-engine")]
pub use engine::{WriteFrame, WritePhase, WriteTrace};
pub use model::*;
#[cfg(feature = "word-dictionary")]
pub use segment::WordBuildStats;
pub type Result<T> = std::result::Result<T, Error>;
/// Version of the linked storage and search engine.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Explicit, reversible cache conversion. Native bounded writers use
/// BinarySourceReferences by default; readable older caches remain supported.
/// Repacking never changes the authoritative FDBLOG04/ready files.
#[cfg(feature = "bounded-engine")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexCacheLayout {
    JsonPayloadCopy,
    BinaryPayloadCopy,
    BinarySourceReferences,
}

#[derive(Debug)]
pub enum Error {
    Cancelled,
    Io(std::io::Error),
    Json(serde_json::Error),
    Invalid(String),
    Conflict(Key),
    Corrupt(String),
    Locked,
    Poisoned,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => write!(f, "query cancelled"),
            Self::Io(e) => write!(f, "I/O: {e}"),
            Self::Json(e) => write!(f, "JSON: {e}"),
            Self::Invalid(e) => write!(f, "invalid request: {e}"),
            Self::Conflict(k) => {
                write!(f, "version conflict: {}/{}/{}", k.scope, k.collection, k.id)
            }
            Self::Corrupt(e) => write!(f, "corrupt database: {e}"),
            Self::Locked => write!(f, "database is already open in another engine"),
            Self::Poisoned => write!(
                f,
                "I/O failure: close and reopen database before continuing"
            ),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

#[derive(serde::Serialize)]
pub struct Stats {
    pub documents: usize,
    pub sequence: u64,
    pub generation: u64,
    pub log_bytes: u64,
    pub disk_index_bytes: u64,
    pub disk_posting_entries: u64,
    pub resident_documents: usize,
    pub resident_text_bytes: usize,
    pub delta_keys: usize,
    pub segments: usize,
    pub compaction_running: bool,
    pub source_bytes: u64,
}

/// Immutable-segment liveness at the current published source boundary.
/// Payload bytes are exact encoded payload lengths, not an attribution of
/// dictionary/posting bytes. Newest tombstones remain necessary barriers.
#[derive(Debug, serde::Serialize)]
pub struct SegmentLiveness {
    pub source_id: u64,
    pub source_bytes: u64,
    pub index_bytes: u64,
    pub records: usize,
    pub live_records: usize,
    pub tombstones: usize,
    pub payload_bytes: u64,
    pub dead_payload_bytes: u64,
    pub dead_records: usize,
}

/// Selected index allocation capacities for diagnostics. Not RSS or a total
/// heap estimate: BTreeMap nodes, allocator overhead, delta and transient work
/// are deliberately not included. Querying this does not change cache state.
#[derive(serde::Serialize)]
pub struct IndexMemoryLayout {
    pub source_id: u64,
    pub records: usize,
    pub record_vector_capacity_bytes: usize,
    pub id_pool_capacity_bytes: usize,
    pub group_string_capacity_bytes: usize,
    #[cfg(feature = "paged-metadata")]
    pub paged_root_capacity_bytes: usize,
    #[cfg(feature = "paged-metadata")]
    pub paged_deletion_capacity_bytes: usize,
    pub terms: usize,
    pub term_string_capacity_bytes: usize,
    #[cfg(feature = "streaming-open")]
    pub term_page_root_capacity_bytes: usize,
}

/// Direction of `search_sorted`. Ties are in key order; documents without an
/// integer value for the field come last in both directions.
#[cfg(feature = "mtime-order")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Maintenance happens before the next validated write after this watermark.
    pub max_delta_keys: usize,
    /// Serialized live delta size, excluding the caller's batch and build memory.
    pub max_delta_bytes: usize,
    /// Build the mtime order cache (SWORD001, newest-first `search_recent`
    /// pages) for runs during maintenance. On by default: at 50k it is about
    /// 0.6 MB and half a second to build, and makes `search_recent` 8x
    /// faster. Off, `search_recent` returns the same pages by ranking every
    /// match. Order caches already on disk are used either way;
    /// `prepare_order_indexes` builds them on request.
    #[cfg(feature = "mtime-order")]
    pub mtime_order: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self::with_delta_limits(10_000, 16 * 1024 * 1024)
    }
}
impl Options {
    /// Default options with these delta watermarks. Unlike a struct literal,
    /// this keeps compiling when options gain fields or differ by feature.
    pub fn with_delta_limits(max_delta_keys: usize, max_delta_bytes: usize) -> Self {
        Self {
            max_delta_keys,
            max_delta_bytes,
            #[cfg(feature = "mtime-order")]
            mtime_order: true,
        }
    }
}

fn validate_key(key: &Key) -> Result<()> {
    validate_key_parts([&key.scope, &key.collection, &key.id])
}
fn validate_key_parts(parts: [&str; 3]) -> Result<()> {
    for s in parts {
        if s.is_empty() || s.len() > 1024 || s.chars().any(char::is_control) {
            return Err(Error::Invalid(
                "key components must be 1..1024 bytes without controls".into(),
            ));
        }
    }
    Ok(())
}
fn validate_doc(doc: &Document) -> Result<()> {
    validate_key(&doc.key)?;
    if doc.title.len() + doc.text.len() > 2 * 1024 * 1024
        || doc.fields.len() > 256
        || doc.links.len() > 1024
    {
        return Err(Error::Invalid(
            "document exceeds text/field/link limits".into(),
        ));
    }
    if doc.fields.keys().any(|s| s.is_empty() || s.len() > 256) {
        return Err(Error::Invalid("invalid field name".into()));
    }
    for link in &doc.links {
        validate_key(link)?;
        if link.scope != doc.key.scope {
            return Err(Error::Invalid(
                "links must stay within the same scope".into(),
            ));
        }
    }
    if payload::encoded_len(doc)? > 4 * 1024 * 1024 {
        return Err(Error::Invalid("binary document exceeds 4 MiB".into()));
    }
    Ok(())
}
