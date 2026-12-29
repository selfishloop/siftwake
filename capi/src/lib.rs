//! The pointer and buffer contract for every export is in ../include/siftwake_capi.h.
#![allow(clippy::missing_safety_doc)]
mod batch;
mod session;

#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{ContentStats, Error, Key, MatchTotal, Query};
use std::{mem, path::Path, ptr, slice, str, time::Duration};

pub mod code {
    pub const OK: i32 = 0;
    pub const INVALID_HANDLE: i32 = -1;
    pub const INVALID_ARG: i32 = -2;
    pub const INVALID_UTF8: i32 = -3;
    pub const BUFFER_TOO_SMALL: i32 = -4;
    pub const TERM_TOO_SHORT: i32 = -5;
    pub const REBUILD_REQUIRED: i32 = -6;
    pub const NOT_READY: i32 = -7;
    pub const NOT_FOUND: i32 = -8;
    pub const IO_ERROR: i32 = -9;
    pub const CANCELLED: i32 = -10;
    pub const PANIC: i32 = -11;
    pub const CLOSED: i32 = -12;
    pub const LOCKED: i32 = -13;
    pub const POISONED: i32 = -14;
    pub const LIMIT_EXCEEDED: i32 = -15;
    pub const FORMAT_TOO_NEW: i32 = -16;
    pub const DATA_DAMAGED: i32 = -17;
}
const SCOPE: &str = "frunner";
const COLLECTION: &str = "files";
const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 200;
const CONTENT_ONLY: u32 = 1;
/// Search flags: matching mode (substring when neither is set) and result
/// order (document ID when neither is set).
const MATCH_PREFIX: u32 = 1 << 1;
const MATCH_WORD: u32 = 1 << 2;
const ORDER_MTIME_DESC: u32 = 1 << 3;
const ORDER_MTIME_ASC: u32 = 1 << 4;
const ORDER_RELEVANCE: u32 = 1 << 5;
const SEARCH_FLAGS: u32 =
    CONTENT_ONLY | MATCH_PREFIX | MATCH_WORD | ORDER_MTIME_DESC | ORDER_MTIME_ASC | ORDER_RELEVANCE;

/// Options of `sw_content_open_with`.
const OPEN_DIRECT_COMMITS: u32 = 1;
const OPEN_STORE_TITLES: u32 = 1 << 1;
const OPEN_NO_LARGE_MERGES: u32 = 1 << 2;
const OPEN_FLAGS: u32 = OPEN_DIRECT_COMMITS | OPEN_STORE_TITLES | OPEN_NO_LARGE_MERGES;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct OpenOptionsV1 {
    pub struct_size: u32,
    pub flags: u32,
}

/// Filters of `sw_content_search_with`.
const FILTER_MTIME: u32 = 1;
const FILTER_SIZE: u32 = 1 << 1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SearchOptionsV1 {
    pub struct_size: u32,
    pub flags: u32,
    pub max: u32,
    pub timeout_ms: u32,
    pub filters: u32,
    pub reserved: u32,
    pub min_mtime: i64,
    pub max_mtime: i64,
    pub min_size: u64,
    pub max_size: u64,
}

impl SearchOptionsV1 {
    /// A caller's options; the defaults for a null pointer. A larger struct
    /// of a later header is accepted.
    unsafe fn read(options: *const Self) -> Result<Self> {
        if options.is_null() {
            return Ok(Self::default());
        }
        if !options.is_aligned() {
            return Err(Failure::arg("misaligned options"));
        }
        if (unsafe { options.cast::<u32>().read() } as usize) < mem::size_of::<Self>() {
            return Err(Failure::new(code::BUFFER_TOO_SMALL, "struct too small"));
        }
        Ok(unsafe { options.read() })
    }
    fn ranges(&self) -> Result<Vec<siftwake::Range>> {
        if self.filters & !(FILTER_MTIME | FILTER_SIZE) != 0 || self.reserved != 0 {
            return Err(Failure::arg("unknown search filters"));
        }
        let mut ranges = Vec::new();
        if self.filters & FILTER_MTIME != 0 {
            ranges.push(("mtime", self.min_mtime, self.max_mtime));
        }
        if self.filters & FILTER_SIZE != 0 {
            let min = i64::try_from(self.min_size)
                .map_err(|_| Failure::arg("min_size above INT64_MAX"))?;
            let max = i64::try_from(self.max_size).unwrap_or(i64::MAX);
            ranges.push(("size", min, max));
        }
        if ranges.iter().any(|(_, min, max)| min > max) {
            return Err(Failure::arg("a filter ends before it starts"));
        }
        let range = |(field, min, max): (&str, i64, i64)| siftwake::Range {
            field: field.into(),
            min,
            max,
        };
        Ok(ranges.into_iter().map(range).collect())
    }
}

/// Matching mode and sort of the search flags; two bits of a group are
/// invalid.
fn search_mode(flags: u32) -> Option<(siftwake::Match, siftwake::Sort)> {
    if flags & !SEARCH_FLAGS != 0 {
        return None;
    }
    let matching = match (flags & MATCH_PREFIX != 0, flags & MATCH_WORD != 0) {
        (false, false) => siftwake::Match::Substring,
        (true, false) => siftwake::Match::Prefix,
        (false, true) => siftwake::Match::Word,
        (true, true) => return None,
    };
    let sort = match flags & (ORDER_MTIME_DESC | ORDER_MTIME_ASC | ORDER_RELEVANCE) {
        0 => siftwake::Sort::Key,
        ORDER_MTIME_DESC => siftwake::Sort::field("mtime", siftwake::SortOrder::Desc),
        ORDER_MTIME_ASC => siftwake::Sort::field("mtime", siftwake::SortOrder::Asc),
        ORDER_RELEVANCE => siftwake::Sort::Relevance,
        _ => return None,
    };
    Some((matching, sort))
}

type Result<T> = std::result::Result<T, Failure>;
struct Failure {
    code: i32,
    message: String,
}

impl Failure {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    fn arg(message: &str) -> Self {
        Self::new(code::INVALID_ARG, message)
    }
    fn handle() -> Self {
        Self::new(code::INVALID_HANDLE, "invalid handle")
    }
    fn poisoned() -> Self {
        Self::new(code::POISONED, "session must be closed and reopened")
    }
    fn at(self, index: u32) -> Self {
        Self::new(self.code, format!("record {index}: {}", self.message))
    }
    fn poisons_session(&self) -> bool {
        matches!(
            self.code,
            code::REBUILD_REQUIRED | code::POISONED | code::PANIC
        )
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let status = match &error {
            Error::Corrupt(_) | Error::Json(_) => code::REBUILD_REQUIRED,
            Error::FormatTooNew(_) => code::FORMAT_TOO_NEW,
            Error::Damaged(_) => code::DATA_DAMAGED,
            Error::Locked => code::LOCKED,
            Error::Io(_) => code::IO_ERROR,
            Error::Cancelled => code::CANCELLED,
            Error::Poisoned => code::POISONED,
            Error::Conflict(_) => code::INVALID_ARG,
            Error::Invalid(message)
                if message.starts_with("streamed transaction") && message.contains("allowance") =>
            {
                code::LIMIT_EXCEEDED
            }
            Error::Invalid(message) if message.ends_with("worker panicked") => code::PANIC,
            Error::Invalid(_) => code::INVALID_ARG,
        };
        Self::new(status, error.to_string())
    }
}
impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::from(Error::Io(error))
    }
}

fn key(id: u64) -> Key {
    Key::new(SCOPE, COLLECTION, &format!("{id:016x}"))
}

fn parse_id(key: &Key) -> Result<u64> {
    if key.scope != SCOPE
        || key.collection != COLLECTION
        || key.id.len() != 16
        || !key
            .id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Failure::new(code::REBUILD_REQUIRED, "invalid content key"));
    }
    u64::from_str_radix(&key.id, 16)
        .map_err(|_| Failure::new(code::REBUILD_REQUIRED, "invalid content document ID"))
}

fn utf8(bytes: &[u8]) -> Result<&str> {
    str::from_utf8(bytes).map_err(|_| Failure::new(code::INVALID_UTF8, "invalid UTF-8"))
}

fn checked<T>(pointer: *const T, n: u32) -> Result<usize> {
    let len = n as usize;
    if len != 0
        && (pointer.is_null()
            || !pointer.is_aligned()
            || len > isize::MAX as usize / mem::size_of::<T>())
    {
        return Err(Failure::arg("null, unaligned or oversized pointer range"));
    }
    Ok(len)
}

unsafe fn input<'a, T>(pointer: *const T, len: u32) -> Result<&'a [T]> {
    let len = checked(pointer, len)?;
    if len == 0 {
        return Ok(&[]);
    }
    // The caller owns this initialized range for the duration of the ABI call.
    Ok(unsafe { slice::from_raw_parts(pointer, len) })
}

unsafe fn reset<T: Default>(pointer: *mut T) -> Result<()> {
    checked(pointer, 1)?;
    unsafe { pointer.write(T::default()) };
    Ok(())
}

unsafe fn copy_string(value: &str, buf: *mut u8, cap: u32, out_len: *mut u32) -> Result<()> {
    unsafe { reset(out_len)? };
    let cap = checked(buf, cap)?;
    unsafe { out_len.write(value.len() as u32) };
    if cap < value.len() {
        return Err(Failure::new(
            code::BUFFER_TOO_SMALL,
            "UTF-8 buffer too small",
        ));
    }
    if !value.is_empty() {
        unsafe { ptr::copy_nonoverlapping(value.as_ptr(), buf, value.len()) };
    }
    Ok(())
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SearchHitV1 {
    pub doc_id: u64,
    pub score: i32,
    pub position: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct ContentStatsV1 {
    pub struct_size: u32,
    pub reserved0: u32,
    pub valid_mask: u64,
    pub document_count: u64,
    pub sequence: u64,
    pub generation: u64,
    pub run_count: u64,
    pub active_wal_bytes: u64,
    pub retained_bytes: u64,
    pub live_payload_bytes: u64,
    pub live_disk_bytes: u64,
    pub pinned_retired_bytes: u64,
    pub revision_state: u32,
    pub pending_revision_jobs: u32,
    pub cleanup_pending: u32,
    /// Runs whose search index was found damaged and awaits its rebuild.
    /// ABI version 4 (was reserved).
    pub damaged_index_runs: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct CheckStatusV1 {
    pub struct_size: u32,
    /// 0: none, 1: running, 2: finished.
    pub state: u32,
    pub checked_bytes: u64,
    pub total_bytes: u64,
    pub damaged_documents: u64,
    pub damaged_old_versions: u64,
    pub damaged_sources: u32,
    pub damaged_indexes: u32,
}

impl From<Option<&siftwake::CheckReport>> for CheckStatusV1 {
    fn from(report: Option<&siftwake::CheckReport>) -> Self {
        let struct_size = mem::size_of::<Self>() as u32;
        let Some(report) = report else {
            return Self {
                struct_size,
                ..Self::default()
            };
        };
        Self {
            struct_size,
            state: 1 + u32::from(report.finished),
            checked_bytes: report.checked_bytes,
            total_bytes: report.total_bytes,
            damaged_documents: report.damaged_documents,
            damaged_old_versions: report.damaged_old_versions,
            damaged_sources: report.damaged_sources,
            damaged_indexes: report.damaged_indexes,
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct BackupReportV1 {
    pub struct_size: u32,
    pub reserved: u32,
    pub documents: u64,
    pub sequence: u64,
    pub bytes: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct RecoverReportV1 {
    pub struct_size: u32,
    pub publication_lost: u32,
    pub documents: u64,
    pub lost_documents: u64,
    pub bytes: u64,
    pub unnamed_damage: u32,
    pub reserved: u32,
}

impl From<ContentStats> for ContentStatsV1 {
    fn from(stats: ContentStats) -> Self {
        let mut valid_mask = 0x1E1F;
        for (bit, value) in [
            stats.retained_bytes,
            stats.live_payload_bytes,
            stats.live_disk_bytes,
            stats.pinned_retired_bytes,
        ]
        .into_iter()
        .enumerate()
        {
            if value.is_some() {
                valid_mask |= 1 << (bit + 5);
            }
        }
        Self {
            struct_size: mem::size_of::<Self>() as u32,
            valid_mask,
            document_count: stats.document_count as u64,
            sequence: stats.sequence,
            generation: stats.generation,
            run_count: stats.run_count as u64,
            active_wal_bytes: stats.active_wal_bytes,
            retained_bytes: stats.retained_bytes.unwrap_or_default(),
            live_payload_bytes: stats.live_payload_bytes.unwrap_or_default(),
            live_disk_bytes: stats.live_disk_bytes.unwrap_or_default(),
            pinned_retired_bytes: stats.pinned_retired_bytes.unwrap_or_default(),
            revision_state: stats.revision_state,
            pending_revision_jobs: stats.pending_revision_jobs,
            cleanup_pending: u32::from(stats.cleanup_pending),
            damaged_index_runs: stats.damaged_index_runs.min(u32::MAX as usize) as u32,
            ..Self::default()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sw_abi_version() -> u32 {
    11
}

/// Newest storage format this library writes; it reads every earlier one.
#[unsafe(no_mangle)]
pub extern "C" fn sw_format_version() -> u32 {
    siftwake::FORMAT_VERSION
}

/// Storage format of the index folder `dir` without opening or locking it:
/// 0 when it holds no index yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_probe_format(
    dir: *const u8,
    len: u32,
    out_format: *mut u32,
) -> i32 {
    session::boundary(0, || {
        unsafe { reset(out_format)? };
        let path = utf8(unsafe { input(dir, len)? })?;
        if path.is_empty() || path.contains('\0') {
            return Err(Failure::arg("invalid index path"));
        }
        let path = Path::new(path);
        let format = siftwake::storage_format(path).map_err(|error| match error {
            Error::Io(io) if io.kind() == std::io::ErrorKind::NotFound && !path.exists() => {
                Failure::new(code::NOT_FOUND, "index folder does not exist")
            }
            error => error.into(),
        })?;
        unsafe { out_format.write(format) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_engine_version(buf: *mut u8, cap: u32, out_len: *mut u32) -> i32 {
    session::boundary(0, || unsafe {
        copy_string(siftwake::VERSION, buf, cap, out_len)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_open(dir: *const u8, len: u32, out: *mut u64) -> i32 {
    unsafe { sw_content_open_with(dir, len, ptr::null(), out) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_open_with(
    dir: *const u8,
    len: u32,
    options: *const OpenOptionsV1,
    out: *mut u64,
) -> i32 {
    session::boundary(0, || {
        unsafe { reset(out)? };
        let flags = unsafe { open_flags(options)? };
        let path = unsafe { folder(dir, len)? };
        let handle = session::open(
            path,
            siftwake::Options {
                streamed_wal_layer: flags & OPEN_DIRECT_COMMITS == 0,
                large_merges: flags & OPEN_NO_LARGE_MERGES == 0,
                ..Default::default()
            },
            flags & OPEN_STORE_TITLES != 0,
        )?;
        unsafe { out.write(handle) };
        Ok(())
    })
}

/// Flags of a caller's options; none for a null pointer. A larger struct of
/// a later header is accepted, an unknown flag is not.
unsafe fn open_flags(options: *const OpenOptionsV1) -> Result<u32> {
    if options.is_null() {
        return Ok(0);
    }
    if !options.is_aligned() {
        return Err(Failure::arg("misaligned options"));
    }
    if (unsafe { options.cast::<u32>().read() } as usize) < mem::size_of::<OpenOptionsV1>() {
        return Err(Failure::new(code::BUFFER_TOO_SMALL, "struct too small"));
    }
    let flags = unsafe { (*options).flags };
    if flags & !OPEN_FLAGS != 0 {
        return Err(Failure::arg("unknown open flags"));
    }
    Ok(flags)
}

#[unsafe(no_mangle)]
pub extern "C" fn sw_content_close(handle: u64) -> i32 {
    session::boundary(handle, || session::close(handle))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_upsert_batch(
    handle: u64,
    bytes: *const u8,
    len: u32,
    applied: *mut u32,
) -> i32 {
    session::call(handle, |session, resources| {
        unsafe { reset(applied)? };
        let mut packet = batch::Packet::parse(unsafe { input(bytes, len)? }, session.titles)?;
        let mut parse_error = None;
        session.write(resources, |db| {
            let commit = db.commit_borrowed(packet.by_ref().map(|row| {
                row.map_err(|error| {
                    parse_error = Some(error);
                    Error::Invalid("invalid ABI batch".into())
                })
            }));
            if let Some(error) = parse_error {
                return Err(error);
            }
            commit.map_err(|error| Failure::from(error).at(packet.consumed.saturating_sub(1)))?;
            Ok(())
        })?;
        unsafe { applied.write(packet.count) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_upsert(
    handle: u64,
    id: u64,
    title: *const u8,
    title_len: u32,
    mtime: i64,
    size: u64,
    text: *const u8,
    text_len: u32,
) -> i32 {
    session::call(handle, |session, resources| {
        batch::check_entry(title_len as usize, text_len as usize)?;
        let title = session.title(utf8(unsafe { input(title, title_len)? })?);
        let text = utf8(unsafe { input(text, text_len)? })?;
        session.write(resources, |db| {
            db.commit_borrowed(std::iter::once(Ok(batch::put(
                id, mtime, size, title, text,
            ))))
            .map_err(|error| Failure::from(error).at(0))?;
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sw_content_remove(handle: u64, id: u64) -> i32 {
    unsafe { sw_content_remove_batch(handle, &id, 1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_remove_batch(handle: u64, ids: *const u64, count: u32) -> i32 {
    session::call(handle, |session, resources| {
        batch::count(count)?;
        let ids = unsafe { input(ids, count)? };
        session.write(resources, |db| {
            db.commit_borrowed(ids.iter().copied().map(|id| Ok(batch::delete(id))))?;
            Ok(())
        })
    })
}

/// The `mtime` and `size` every content document has.
fn metadata(mtime: Option<i64>, size: Option<u64>) -> Result<(i64, u64)> {
    mtime
        .zip(size)
        .ok_or_else(|| Failure::new(code::REBUILD_REQUIRED, "invalid content metadata"))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_doc_stat(
    handle: u64,
    id: u64,
    mtime: *mut i64,
    size: *mut u64,
) -> i32 {
    session::call(handle, |_, resources| {
        unsafe {
            reset(mtime)?;
            reset(size)?;
        }
        // Fields only: a large document's text is never read whole.
        let fields = resources
            .reader
            .acquire()?
            .get_fields(&key(id))?
            .ok_or_else(|| Failure::new(code::NOT_FOUND, "document not found"))?;
        let (ticks, bytes) = metadata(
            fields.get("mtime").and_then(|v| v.as_i64()),
            fields.get("size").and_then(|v| v.as_u64()),
        )?;
        unsafe {
            mtime.write(ticks);
            size.write(bytes);
        }
        Ok(())
    })
}

/// A document as it is stored: `buf` gets the title, then the text. Both
/// lengths are set on `SW_BUFFER_TOO_SMALL` too.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_get(
    handle: u64,
    id: u64,
    mtime: *mut i64,
    size: *mut u64,
    buf: *mut u8,
    cap: u32,
    out_title_len: *mut u32,
    out_text_len: *mut u32,
) -> i32 {
    session::call(handle, |_, resources| {
        unsafe {
            reset(mtime)?;
            reset(size)?;
            reset(out_title_len)?;
            reset(out_text_len)?;
        }
        let cap = checked(buf, cap)?;
        let document = resources
            .reader
            .acquire()?
            .get(&key(id))?
            .ok_or_else(|| Failure::new(code::NOT_FOUND, "document not found"))?
            .document;
        let (ticks, bytes) = metadata(
            document.fields.get("mtime").and_then(|v| v.as_i64()),
            document.fields.get("size").and_then(|v| v.as_u64()),
        )?;
        let (title, text) = (document.title.as_bytes(), document.text.as_bytes());
        // The engine's document limit (32 MiB) keeps both far below u32.
        unsafe {
            out_title_len.write(title.len() as u32);
            out_text_len.write(text.len() as u32);
        }
        if cap < title.len() + text.len() {
            return Err(Failure::new(
                code::BUFFER_TOO_SMALL,
                "document buffer too small",
            ));
        }
        if cap != 0 {
            unsafe {
                ptr::copy_nonoverlapping(title.as_ptr(), buf, title.len());
                ptr::copy_nonoverlapping(text.as_ptr(), buf.add(title.len()), text.len());
            }
        }
        unsafe {
            mtime.write(ticks);
            size.write(bytes);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_list_doc_ids(
    handle: u64,
    buf: *mut u64,
    cap: u32,
    out_len: *mut u32,
) -> i32 {
    session::call(handle, |session, resources| {
        unsafe { reset(out_len)? };
        let cap = checked(buf, cap)?;
        let view = resources.reader.acquire()?;
        let count = view.document_count();
        let required = u32::try_from(count)
            .map_err(|_| Failure::new(code::LIMIT_EXCEEDED, "too many document IDs"))?;
        if cap < count {
            unsafe { out_len.write(required) };
            return Err(Failure::new(
                code::BUFFER_TOO_SMALL,
                "document ID buffer too small",
            ));
        }
        let mut n = 0;
        view.visit_keys(|key| {
            if session.closing.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if n >= count {
                return Err(Error::Corrupt("document count mismatch".into()));
            }
            let id = parse_id(key).map_err(|error| Error::Corrupt(error.message))?;
            unsafe { buf.add(n).write(id) };
            n += 1;
            Ok(())
        })?;
        if n != count {
            return Err(Failure::new(
                code::REBUILD_REQUIRED,
                "document count mismatch",
            ));
        }
        unsafe { out_len.write(required) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_search(
    handle: u64,
    query: *const u8,
    query_len: u32,
    max: u32,
    flags: u32,
    timeout_ms: u32,
    buf: *mut SearchHitV1,
    cap: u32,
    out_count: *mut u32,
    out_total: *mut u32,
    out_total_kind: *mut u32,
) -> i32 {
    let options = SearchOptionsV1 {
        struct_size: mem::size_of::<SearchOptionsV1>() as u32,
        flags,
        max,
        timeout_ms,
        ..Default::default()
    };
    unsafe {
        sw_content_search_with(
            handle,
            query,
            query_len,
            &options,
            buf,
            cap,
            out_count,
            out_total,
            out_total_kind,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_search_with(
    handle: u64,
    query: *const u8,
    query_len: u32,
    options: *const SearchOptionsV1,
    buf: *mut SearchHitV1,
    cap: u32,
    out_count: *mut u32,
    out_total: *mut u32,
    out_total_kind: *mut u32,
) -> i32 {
    session::call(handle, |session, resources| {
        unsafe {
            reset(out_count)?;
            reset(out_total)?;
            reset(out_total_kind)?;
        }
        let cap = checked(buf, cap)?;
        let options = unsafe { SearchOptionsV1::read(options)? };
        let SearchOptionsV1 {
            flags,
            max,
            timeout_ms,
            ..
        } = options;
        let max = if max == 0 { DEFAULT_LIMIT } else { max };
        let Some((matching, sort)) = search_mode(flags) else {
            return Err(Failure::arg("invalid search flags"));
        };
        // Matching covers stored titles too; leaving them out is not offered.
        if session.titles && flags & CONTENT_ONLY != 0 {
            return Err(Failure::arg(
                "SW_CONTENT_ONLY needs a session without stored titles",
            ));
        }
        if max > MAX_LIMIT || query_len > 4096 {
            return Err(Failure::arg("invalid search arguments"));
        }
        let ranges = options.ranges()?;
        let text = utf8(unsafe { input(query, query_len)? })?;
        let mut terms = text.split_whitespace().peekable();
        if terms.peek().is_none() {
            return Err(Failure::arg("empty query"));
        }
        // Substring terms need three characters (the gram length); word and
        // prefix terms are found in the dictionary at any length.
        let shortest = if matching == siftwake::Match::Substring {
            3
        } else {
            1
        };
        if terms.any(|term| term.chars().take(shortest).count() < shortest) {
            return Err(Failure::new(
                code::TERM_TOO_SHORT,
                "term has fewer than 3 characters",
            ));
        }
        if cap < max as usize {
            unsafe { out_count.write(max) };
            return Err(Failure::new(
                code::BUFFER_TOO_SMALL,
                "search buffer too small",
            ));
        }
        let token = if timeout_ms == 0 {
            session.closing.clone()
        } else {
            session
                .closing
                .with_timeout(Duration::from_millis(timeout_ms.into()))
        };
        #[cfg(test)]
        tests::before_search();
        let mut q = Query::new(SCOPE);
        q.collection = Some(COLLECTION.into());
        q.text = text.into();
        q.limit = max as usize;
        // IDs only: no document is read for the page.
        q.matching = matching;
        q.sort = sort;
        q.ranges = ranges;
        q.hits = siftwake::Hits::Keys;
        let snapshot = resources.reader.acquire()?;
        let page = snapshot.search_cancellable(&q, &token)?;
        session.note_damage(snapshot.damaged_index_runs(), false);
        session.note_skipped(page.damaged_skipped);
        drop(snapshot);
        let (total, kind) = match page.total {
            MatchTotal::Exact(n) => (n as u32, 0),
            MatchTotal::AtLeast(n) => (n as u32, 1),
        };
        let mut hits = [SearchHitV1::default(); MAX_LIMIT as usize];
        for (dst, hit) in hits.iter_mut().zip(&page.hits) {
            *dst = SearchHitV1 {
                doc_id: parse_id(&hit.key)?,
                score: 0,
                position: u32::MAX,
            };
        }
        if token.is_cancelled() {
            return Err(Error::Cancelled.into());
        }
        unsafe {
            if !page.hits.is_empty() {
                ptr::copy_nonoverlapping(hits.as_ptr(), buf, page.hits.len());
            }
            out_total.write(total);
            out_total_kind.write(kind);
            out_count.write(page.hits.len() as u32);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sw_content_flush(handle: u64) -> i32 {
    session::call(handle, |session, resources| {
        session.write(resources, |db| {
            db.flush()?;
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_tick(handle: u64, budget_ms: u32, out: *mut u32) -> i32 {
    session::call(handle, |session, resources| {
        unsafe { reset(out)? };
        let (step, damaged) = session.write(resources, |db| {
            let step = db.poll_maintenance(Duration::from_millis(budget_ms.into()))?;
            if let Some(report) = db.check_report() {
                session.note_check(report);
            }
            session.note_limited(db.damaged_runs());
            Ok((step, db.damaged_index_runs()))
        })?;
        session.note_damage(damaged, true);
        unsafe { out.write(step as u32) };
        Ok(())
    })
}

/// Checks a caller's versioned struct and clears it; its size is written back
/// with the result.
unsafe fn versioned<T: Default>(out: *mut T) -> Result<u32> {
    checked(out, 1)?;
    let size = mem::size_of::<T>() as u32;
    if unsafe { out.cast::<u32>().read() } < size {
        return Err(Failure::new(code::BUFFER_TOO_SMALL, "struct too small"));
    }
    unsafe { reset(out)? };
    Ok(size)
}

unsafe fn folder<'a>(bytes: *const u8, len: u32) -> Result<&'a Path> {
    let path = utf8(unsafe { input(bytes, len)? })?;
    if path.is_empty() || path.contains('\0') {
        return Err(Failure::arg("invalid index path"));
    }
    Ok(Path::new(path))
}

/// Copy the index as it is now to a new folder. Blocks its own thread only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_backup(
    handle: u64,
    to: *const u8,
    to_len: u32,
    out: *mut BackupReportV1,
) -> i32 {
    session::call(handle, |session, resources| {
        let struct_size = unsafe { versioned(out)? };
        let to = unsafe { folder(to, to_len)? };
        let snapshot = resources.reader.acquire()?;
        let report = snapshot.backup(to, Some(&session.closing))?;
        session::mark_content(to)?;
        unsafe {
            out.write(BackupReportV1 {
                struct_size,
                reserved: 0,
                documents: report.documents,
                sequence: report.sequence,
                bytes: report.bytes,
            })
        };
        Ok(())
    })
}

/// Write the sound documents of a closed index to a new folder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_recover(
    from: *const u8,
    from_len: u32,
    to: *const u8,
    to_len: u32,
    out: *mut RecoverReportV1,
    lost: *mut u64,
    cap: u32,
    out_len: *mut u32,
) -> i32 {
    session::boundary(0, || {
        let struct_size = unsafe { versioned(out)? };
        unsafe { reset(out_len)? };
        let cap = checked(lost, cap)?;
        let (from, to) = unsafe { (folder(from, from_len)?, folder(to, to_len)?) };
        if !from.is_dir() {
            return Err(Failure::new(code::NOT_FOUND, "index folder does not exist"));
        }
        session::check_content(from)?;
        let report = siftwake::recover(from, to, None)?;
        session::mark_content(to)?;
        let ids: Vec<u64> = (report.lost.iter())
            .filter_map(|key| parse_id(key).ok())
            .collect();
        for (n, id) in ids.iter().take(cap).enumerate() {
            unsafe { lost.add(n).write(*id) };
        }
        unsafe {
            out_len.write(ids.len() as u32);
            out.write(RecoverReportV1 {
                struct_size,
                publication_lost: u32::from(report.publication_lost),
                documents: report.documents,
                lost_documents: report.lost_documents,
                bytes: report.bytes,
                unnamed_damage: report.unnamed_damage,
                reserved: 0,
            });
        }
        Ok(())
    })
}

/// Begin a full check of documents and indexes; ticks advance it.
#[unsafe(no_mangle)]
pub extern "C" fn sw_content_check_start(handle: u64) -> i32 {
    session::call(handle, |session, resources| {
        session.write(resources, |db| {
            db.start_check()?;
            session
                .check_pending
                .store(true, std::sync::atomic::Ordering::Release);
            Ok(())
        })
    })
}

/// Begin merging all runs into as few as possible; ticks carry it out.
#[unsafe(no_mangle)]
pub extern "C" fn sw_content_merge_all(handle: u64) -> i32 {
    session::call(handle, |session, resources| {
        session.write(resources, |db| Ok(db.start_merge_all()?))
    })
}

/// Stop a running check and forget its findings.
#[unsafe(no_mangle)]
pub extern "C" fn sw_content_check_cancel(handle: u64) -> i32 {
    session::call(handle, |session, resources| {
        session.write(resources, |db| {
            db.cancel_check();
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_check_status(handle: u64, out: *mut CheckStatusV1) -> i32 {
    session::call(handle, |session, resources| {
        checked(out, 1)?;
        let provided = unsafe { out.cast::<u32>().read() };
        if provided < mem::size_of::<CheckStatusV1>() as u32 {
            return Err(Failure::new(
                code::BUFFER_TOO_SMALL,
                "check status struct too small",
            ));
        }
        unsafe { reset(out)? };
        let status = session.write(resources, |db| Ok(CheckStatusV1::from(db.check_report())))?;
        unsafe { out.write(status) };
        Ok(())
    })
}

/// IDs of the damaged documents found so far, without old versions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_check_damaged(
    handle: u64,
    buf: *mut u64,
    cap: u32,
    out_len: *mut u32,
) -> i32 {
    session::call(handle, |session, resources| {
        unsafe { reset(out_len)? };
        let cap = checked(buf, cap)?;
        let ids: Vec<u64> = session.write(resources, |db| {
            Ok(db.check_report().map_or(Vec::new(), |report| {
                (report.damaged.iter())
                    .filter(|damaged| damaged.live)
                    .filter_map(|damaged| parse_id(&damaged.key).ok())
                    .collect()
            }))
        })?;
        unsafe { out_len.write(ids.len() as u32) };
        if cap < ids.len() {
            return Err(Failure::new(
                code::BUFFER_TOO_SMALL,
                "damaged document ID buffer too small",
            ));
        }
        if !ids.is_empty() {
            unsafe { ptr::copy_nonoverlapping(ids.as_ptr(), buf, ids.len()) };
        }
        Ok(())
    })
}

unsafe fn stats(handle: u64, out: *mut ContentStatsV1, detailed: bool) -> i32 {
    session::call(handle, |session, resources| {
        checked(out, 1)?;
        let provided = unsafe { out.cast::<u32>().read() };
        if provided < mem::size_of::<ContentStatsV1>() as u32 {
            return Err(Failure::new(
                code::BUFFER_TOO_SMALL,
                "content stats struct too small",
            ));
        }
        unsafe { reset(out)? };
        let stats = session.write(resources, |db| {
            Ok(if detailed {
                db.content_stats_detailed()?
            } else {
                db.content_stats()?
            })
        })?;
        unsafe { out.write(stats.into()) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_stats(handle: u64, out: *mut ContentStatsV1) -> i32 {
    unsafe { stats(handle, out, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_stats_detailed(handle: u64, out: *mut ContentStatsV1) -> i32 {
    unsafe { stats(handle, out, true) }
}

/// Oldest pending host warning: code and UTF-8 message, or code
/// `SW_WARNING_NONE` with length 0. A message longer than `cap` stays
/// queued: `SW_BUFFER_TOO_SMALL` with `out_len` its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_next_warning(
    handle: u64,
    out_code: *mut u32,
    buf: *mut u8,
    cap: u32,
    out_len: *mut u32,
) -> i32 {
    session::call(handle, |session, _| {
        unsafe {
            reset(out_code)?;
            reset(out_len)?;
        }
        let capacity = checked(buf, cap)?;
        let Some((code, message)) = session.next_warning(|m| m.len() <= capacity) else {
            unsafe { out_code.write(session::warning::NONE) };
            return Ok(());
        };
        unsafe { copy_string(&message, buf, cap, out_len)? };
        unsafe { out_code.write(code) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sw_content_last_error(
    handle: u64,
    buf: *mut u8,
    cap: u32,
    out_len: *mut u32,
) -> i32 {
    session::guarded(|| unsafe { copy_string(&session::last_error(handle), buf, cap, out_len) })
        .map_or_else(|error| error.code, |()| code::OK)
}

#[cfg(test)]
mod tests;
