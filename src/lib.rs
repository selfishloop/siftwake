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
pub mod diag;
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
#[cfg(feature = "word-dictionary")]
pub use engine::WordIndexReport;
#[cfg(feature = "bounded-engine")]
pub use engine::{ChunkedCommit, ChunkedCommitError};
pub use engine::{ContentStats, MaintenanceStep};
pub use engine::{
    Database, Snapshot, SnapshotAdmission, SnapshotPublication, SnapshotReader, SnapshotRelease,
};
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
    /// Word dictionaries attached to this handle (derived caches).
    pub word_index_bytes: u64,
    /// mtime order caches attached to this handle.
    pub order_index_bytes: u64,
    /// Field order caches loaded by earlier field-sorted queries.
    pub sorted_index_bytes: u64,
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

#[derive(Debug, Clone)]
pub struct Options {
    /// Maintenance happens before the next validated write after this watermark.
    pub max_delta_keys: usize,
    /// Serialized live delta size, excluding the caller's batch and build memory.
    pub max_delta_bytes: usize,
    /// Integer fields that `Sort::Field` may sort by, at most 8, each name
    /// 1..256 bytes, no duplicates; `open` rejects anything else.
    ///
    /// Maintenance builds an order cache per run for each listed field in
    /// the background (`mtime`: SWORD001, others: SWSRT001) and removes the
    /// caches of fields no longer listed. A query sorting by an unlisted
    /// field is `Invalid`. Until a run's cache is built, that run is ranked
    /// exhaustively with the same results. Default: `["mtime"]`.
    pub sorted_fields: Vec<String>,
    /// How much `open` checks before it returns; see [`Check`].
    pub check: Check,
    /// Checked source-record reads through REF01 address maps. Search,
    /// negative lookups and writes keep complete source verification;
    /// missing or stale maps fall back. Needs `Check::Deferred`.
    pub record_reads: bool,
    /// Maintenance builds the derived caches (word dictionary, order caches)
    /// of new runs in the background. Default `true`.
    pub derived_indexes: bool,
    /// Automatic stale-revision reclamation. Default `true`.
    pub revision_reclamation: bool,
    /// Small synced-WAL commits (opt-in while its visibility and concurrent
    /// search gates are open). Default `false`.
    pub streamed_wal_layer: bool,
    /// Sync every commit to disk. With `false`, acknowledged writes can be
    /// lost on system or power failure; checkpoint and manifest publication
    /// are always synced. Default `true`.
    #[cfg(feature = "experimental-wal-sync-control")]
    pub wal_sync: bool,
}

/// How much `Database::open` verifies before it returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// Runs open from their seals: source length and manifest identity are
    /// checked at open; index blocks, term pages and documents when they are
    /// read. A missing, stale or damaged seal falls back to `Strict`, which
    /// writes a fresh seal. Default with the `sealed-open` feature.
    Sealed,
    /// Full source CRC/native check, full index CRC, directory and MET04
    /// comparison for every run before `open` returns. Default without
    /// `sealed-open`.
    Strict,
    /// Indexes and the active WAL are checked at open; immutable sources
    /// before their first use. A successful open does not mean a full
    /// integrity check has completed.
    Deferred,
}
impl Default for Check {
    fn default() -> Self {
        if cfg!(feature = "sealed-open") {
            Self::Sealed
        } else {
            Self::Strict
        }
    }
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
            sorted_fields: vec!["mtime".into()],
            check: Check::default(),
            record_reads: false,
            derived_indexes: true,
            revision_reclamation: true,
            streamed_wal_layer: false,
            #[cfg(feature = "experimental-wal-sync-control")]
            wal_sync: true,
        }
    }
}

/// Fields with order caches per database.
pub(crate) const MAX_SORTED_FIELDS: usize = 8;

/// `open` rejects lists `Options::sorted_fields` does not allow.
pub(crate) fn validate_sorted_fields(fields: &[String]) -> Result<()> {
    if fields.len() > MAX_SORTED_FIELDS {
        return Err(Error::Invalid(format!(
            "sorted_fields: at most {MAX_SORTED_FIELDS} fields, got {}",
            fields.len()
        )));
    }
    for (n, f) in fields.iter().enumerate() {
        if f.is_empty() || f.len() > 256 {
            return Err(Error::Invalid(format!(
                "sorted_fields: field names must be 1..256 bytes: {f:?}"
            )));
        }
        if fields[..n].contains(f) {
            return Err(Error::Invalid(format!(
                "sorted_fields: duplicate field {f:?}"
            )));
        }
    }
    Ok(())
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
/// Largest encoded document (key, title, text, fields and links) that any
/// path writes or reads.
pub const MAX_DOCUMENT_BYTES: usize = 32 * 1024 * 1024;
/// Earlier releases read title + text up to 2 MiB and encoded documents up
/// to 4 MiB. A database that holds a document encoded above 2 MiB (which
/// covers both) is published with manifest version 4; they refuse to open
/// it instead of failing on the reads that reach the document.
pub(crate) const LEGACY_DOCUMENT_BYTES: usize = 2 * 1024 * 1024;
/// Largest source record an index may describe: one document and its
/// record header.
pub(crate) const MAX_RECORD_BYTES: usize = MAX_DOCUMENT_BYTES + 128;

pub(crate) fn document_too_large(key: &Key, bytes: usize) -> Error {
    Error::Invalid(format!(
        "document {}/{}/{} is {:.1} MiB encoded; the limit is {} MiB",
        key.scope,
        key.collection,
        key.id,
        bytes as f64 / (1024.0 * 1024.0),
        MAX_DOCUMENT_BYTES / (1024 * 1024)
    ))
}

/// Checks one document and returns its encoded length.
fn validate_doc(doc: &Document) -> Result<usize> {
    validate_key(&doc.key)?;
    if doc.title.len() + doc.text.len() > MAX_DOCUMENT_BYTES {
        return Err(document_too_large(
            &doc.key,
            doc.title.len() + doc.text.len(),
        ));
    }
    if doc.fields.len() > 256 || doc.links.len() > 1024 {
        return Err(Error::Invalid(format!(
            "document {}/{}/{} has {} fields and {} links; the limits are 256 and 1024",
            doc.key.scope,
            doc.key.collection,
            doc.key.id,
            doc.fields.len(),
            doc.links.len()
        )));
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
    let encoded = payload::encoded_len(doc)?;
    if encoded > MAX_DOCUMENT_BYTES {
        return Err(document_too_large(&doc.key, encoded));
    }
    Ok(encoded)
}
