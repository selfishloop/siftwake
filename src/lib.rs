//! Siftwake engine: transactional WAL and immutable indexed segments.
//!
//! Paged indexes, checked grouped search and streamed commits with bounded
//! engine memory; caller-owned batches and query results are not a total
//! process memory cap.
mod access;
pub mod adapters;
pub use access::ReadWait as SnapshotReadWait;
mod binary_batch;
#[cfg(test)]
mod binary_batch_tests;
mod bounded;
mod cancel;
pub use cancel::CancelToken;
pub mod diag;
mod durable;
mod engine;
mod format;
mod free_space;
mod heap;
mod helpers;
mod index;
mod json_stream;
mod manifest;
pub mod model;
mod payload;
mod query;
mod reclaim;
mod segment;
mod spill;
mod spool;
mod storage_format;
pub use storage_format::{FORMAT_VERSION, storage_format};
mod wal_delta;
pub mod write_budget;
pub use engine::WordIndexReport;
pub use engine::{BackupReport, RecoverReport, recover};
pub use engine::{CheckReport, DamagedDocument};
pub use engine::{ChunkedCommit, ChunkedCommitError};
pub use engine::{ContentStats, MaintenanceStep};
pub use engine::{
    Database, Snapshot, SnapshotAdmission, SnapshotPublication, SnapshotReader, SnapshotRelease,
};
pub use engine::{WriteFrame, WritePhase, WriteTrace};
pub use model::*;
pub use segment::WordBuildStats;
pub type Result<T> = std::result::Result<T, Error>;
/// Version of the linked storage and search engine.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Index cache layouts for
/// [`crate::diag::DiagnosticMaintenance::repack_index_cache`], a test tool
/// that produces the layouts older databases hold. Writers use
/// `BinarySourceReferences`; every layout stays readable. Repacking never
/// changes the authoritative FDBLOG04/ready files.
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
    /// A document or a source file no longer matches its checksum. Only what
    /// needs it fails: the handle stays usable. See
    /// [`Database::start_check`] and [`recover()`].
    Damaged(String),
    /// The database is in a storage format newer than this release reads
    /// (see [`FORMAT_VERSION`]). Nothing was changed; open it with a newer
    /// release.
    FormatTooNew(String),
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
            Self::Damaged(e) => write!(f, "damaged: {e} does not match its checksum"),
            Self::FormatTooNew(e) => write!(
                f,
                "database format is newer than this release (format {FORMAT_VERSION}): {e}"
            ),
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
    /// Keys in the light WAL layer.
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
    pub paged_root_capacity_bytes: usize,
    pub paged_deletion_capacity_bytes: usize,
    pub terms: usize,
    pub term_string_capacity_bytes: usize,
    pub term_page_root_capacity_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Keys of the light WAL layer before maintenance writes it as a run.
    pub max_delta_keys: usize,
    /// WAL bytes of the light WAL layer before maintenance writes it as a run.
    pub max_delta_bytes: usize,
    /// Integer fields that `Sort::Field` may sort by, at most 8, each name
    /// 1..256 bytes, no duplicates; `open` rejects anything else.
    ///
    /// Maintenance builds an order cache per run for each listed field in
    /// the background (`mtime`: SWORD001, others: SWSRT001) and removes the
    /// caches of fields no longer listed. A query sorting by an unlisted
    /// field is `Invalid`. Until a run's cache is built, that run is ranked
    /// exhaustively with the same results. `Query::ranges` over a listed field
    /// read its values from the cache too, instead of opening each document
    /// the text matched. Default: `["mtime"]`.
    pub sorted_fields: Vec<String>,
    /// How much `open` checks before it returns; see [`Check`].
    pub check: Check,
    /// Maintenance builds the derived caches (word dictionary, order caches)
    /// of new runs in the background. Default `true`.
    pub derived_indexes: bool,
    /// Automatic stale-revision reclamation. Default `true`.
    pub revision_reclamation: bool,
    /// Maintenance merges full runs (about 100,000 documents or 64 MiB each)
    /// into larger ones of up to about a million documents once eight have
    /// come together. It runs beside reads and writes, writes each document
    /// about once more, and needs free disk space for a second copy of what it
    /// merges; without that space the runs stay. Default `true`.
    pub large_merges: bool,
    /// Commits of at most 128 mutations and 8 MiB are one synced append to the
    /// log and are indexed later, by a background flush; searches read them
    /// from the log until then. `false`: every commit writes its own index
    /// files before it returns. Just as durable either way, and a database
    /// opens in either mode. Default `true`.
    pub streamed_wal_layer: bool,
}

/// How much `Database::open` verifies before it returns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Check {
    /// Runs open from their seals: source length and manifest identity are
    /// checked at open; index blocks, term pages and documents when they are
    /// read. A missing, stale or damaged seal falls back to `Strict`, which
    /// writes a fresh seal. The default.
    #[default]
    Sealed,
    /// Full source CRC/native check, full index CRC, directory and MET04
    /// comparison for every run before `open` returns.
    Strict,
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
            derived_indexes: true,
            revision_reclamation: true,
            large_merges: true,
            // Unit tests look into the run each commit wrote, or turn this
            // on; the default itself is tested from outside, in `tests/`.
            streamed_wal_layer: !cfg!(test),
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
    validate_view(doc.view())
}

fn validate_view(doc: DocView<'_>) -> Result<usize> {
    validate_key(doc.key)?;
    if doc.title.len() + doc.text.len() > MAX_DOCUMENT_BYTES {
        return Err(document_too_large(
            doc.key,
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
    for link in doc.links {
        validate_key(link)?;
        if link.scope != doc.key.scope {
            return Err(Error::Invalid(
                "links must stay within the same scope".into(),
            ));
        }
    }
    let encoded = payload::encoded_view_len(doc)?;
    if encoded > MAX_DOCUMENT_BYTES {
        return Err(document_too_large(doc.key, encoded));
    }
    Ok(encoded)
}
