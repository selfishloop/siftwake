//! C ABI measurement at 50k: writes, maintenance, searches in every matching
//! mode and order, open and idle memory, all through the DLL's exports.
//!
//! `siftwake-native-capi-bench <mode> <slot> [args]`, modes: seed, verify,
//! open, idle, matrix <block> <samples>, filter <samples> (mtime and size
//! ranges, ABI version 11), large <i> (commit large document
//! i of 2/8/32 MiB), large-maintain (tick until idle), concurrent <readers>
//! <seconds> <stress|paced|mixed|mixed-paced> (searches on reader threads,
//! alone and while a writer commits and ticks; the mixed writers also delete
//! and insert documents), delete-kill <rounds> <journal> (a writer process
//! that deletes is killed at random moments; the folder must hold every
//! acknowledged call and the one in flight whole or not at all). Environment as the other bench
//! tools (`FDB_BENCH_CORPUS_PATH`, `FDB_BENCH_CORPUS_INDEX`,
//! `FDB_SCALE_DOCUMENTS=50000`, `FDB_BENCH_ORIGINAL_BODIES=1`), plus
//! `BENCH_CAPI_DLL` (the DLL) and `BENCH_ORACLE` (oracle cache file).
#[allow(dead_code)]
#[path = "../../bench_support/churn.rs"]
mod churn;

use churn::{
    Corpus, Result, Row, cpu_ms, emit, memory, reset_memory_sampler, start_memory_sampler,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeSet,
    env,
    ffi::c_void,
    fs,
    path::Path,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const N: usize = 50_000;
const BATCH: usize = 500;
const LIMIT: u32 = 50;
const MAX_SLOT_BYTES: u64 = 1_500 * 1024 * 1024;
/// Large documents as in the engine bench: corpus bodies joined to these sizes.
const LARGE_TARGETS: [usize; 3] = [2 << 20, 8 << 20, (32 << 20) - (64 << 10)];

// Flags of `sw_content_search` (siftwake_capi.h).
const MATCH_PREFIX: u32 = 1 << 1;
const MATCH_WORD: u32 = 1 << 2;
const ORDER_MTIME_DESC: u32 = 1 << 3;
const ORDER_RELEVANCE: u32 = 1 << 5;
const SW_OK: i32 = 0;
const SW_TERM_TOO_SHORT: i32 = -5;
const SW_EXACT: u32 = 0;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Hit {
    doc_id: u64,
    score: i32,
    position: u32,
}

#[repr(C)]
#[derive(Default)]
struct Stats {
    struct_size: u32,
    reserved0: u32,
    valid_mask: u64,
    document_count: u64,
    sequence: u64,
    generation: u64,
    run_count: u64,
    active_wal_bytes: u64,
    retained_bytes: u64,
    live_payload_bytes: u64,
    live_disk_bytes: u64,
    pinned_retired_bytes: u64,
    revision_state: u32,
    pending_revision_jobs: u32,
    cleanup_pending: u32,
    reserved1: u32,
}

type OpenFn = unsafe extern "C" fn(*const u8, u32, *mut u64) -> i32;
type CloseFn = unsafe extern "C" fn(u64) -> i32;
type BatchFn = unsafe extern "C" fn(u64, *const u8, u32, *mut u32) -> i32;
type RemoveFn = unsafe extern "C" fn(u64, *const u64, u32) -> i32;
type SearchFn = unsafe extern "C" fn(
    u64,
    *const u8,
    u32,
    u32,
    u32,
    u32,
    *mut Hit,
    u32,
    *mut u32,
    *mut u32,
    *mut u32,
) -> i32;
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SearchOptions {
    struct_size: u32,
    flags: u32,
    max: u32,
    timeout_ms: u32,
    filters: u32,
    reserved: u32,
    min_mtime: i64,
    max_mtime: i64,
    min_size: u64,
    max_size: u64,
}
type SearchWithFn = unsafe extern "C" fn(
    u64,
    *const u8,
    u32,
    *const SearchOptions,
    *mut Hit,
    u32,
    *mut u32,
    *mut u32,
    *mut u32,
) -> i32;
type TickFn = unsafe extern "C" fn(u64, u32, *mut u32) -> i32;
type FlushFn = unsafe extern "C" fn(u64) -> i32;
type StatsFn = unsafe extern "C" fn(u64, *mut Stats) -> i32;
type ListFn = unsafe extern "C" fn(u64, *mut u64, u32, *mut u32) -> i32;
type DocStatFn = unsafe extern "C" fn(u64, u64, *mut i64, *mut u64) -> i32;
type ErrorFn = unsafe extern "C" fn(u64, *mut u8, u32, *mut u32) -> i32;
type VersionFn = unsafe extern "C" fn() -> u32;
#[repr(C)]
#[derive(Default)]
struct CheckStatus {
    struct_size: u32,
    state: u32,
    checked_bytes: u64,
    total_bytes: u64,
    damaged_documents: u64,
    damaged_old_versions: u64,
    damaged_sources: u32,
    damaged_indexes: u32,
}
type CheckFn = unsafe extern "C" fn(u64, *mut CheckStatus) -> i32;
type WarningFn = unsafe extern "C" fn(u64, *mut u32, *mut u8, u32, *mut u32) -> i32;

struct Abi {
    open: OpenFn,
    close: CloseFn,
    upsert_batch: BatchFn,
    remove_batch: RemoveFn,
    search: SearchFn,
    tick: TickFn,
    flush: FlushFn,
    stats_detailed: StatsFn,
    list: ListFn,
    doc_stat: DocStatFn,
    last_error: ErrorFn,
    /// `sw_content_next_warning`, ABI version 4 on.
    next_warning: Option<WarningFn>,
    /// `sw_content_check_start` and `_status`, ABI version 5 on.
    check: Option<(FlushFn, CheckFn)>,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

fn abi() -> &'static Abi {
    static ABI: OnceLock<Abi> = OnceLock::new();
    ABI.get_or_init(|| {
        let path = env::var("BENCH_CAPI_DLL").expect("BENCH_CAPI_DLL");
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        assert!(!module.is_null(), "cannot load {path}");
        let symbol = |name: &str| {
            let c = format!("{name}\0");
            let p = unsafe { GetProcAddress(module, c.as_ptr()) };
            assert!(!p.is_null(), "missing export {name}");
            p
        };
        unsafe {
            let version: VersionFn = std::mem::transmute(symbol("sw_abi_version"));
            assert!(version() >= 2, "this bench needs C ABI version 2 or later");
            Abi {
                open: std::mem::transmute::<*mut c_void, OpenFn>(symbol("sw_content_open")),
                close: std::mem::transmute::<*mut c_void, CloseFn>(symbol("sw_content_close")),
                upsert_batch: std::mem::transmute::<*mut c_void, BatchFn>(symbol(
                    "sw_content_upsert_batch",
                )),
                remove_batch: std::mem::transmute::<*mut c_void, RemoveFn>(symbol(
                    "sw_content_remove_batch",
                )),
                search: std::mem::transmute::<*mut c_void, SearchFn>(symbol("sw_content_search")),
                tick: std::mem::transmute::<*mut c_void, TickFn>(symbol("sw_content_tick")),
                flush: std::mem::transmute::<*mut c_void, FlushFn>(symbol("sw_content_flush")),
                stats_detailed: std::mem::transmute::<*mut c_void, StatsFn>(symbol(
                    "sw_content_stats_detailed",
                )),
                list: std::mem::transmute::<*mut c_void, ListFn>(symbol("sw_content_list_doc_ids")),
                doc_stat: std::mem::transmute::<*mut c_void, DocStatFn>(symbol(
                    "sw_content_doc_stat",
                )),
                last_error: std::mem::transmute::<*mut c_void, ErrorFn>(symbol(
                    "sw_content_last_error",
                )),
                next_warning: (version() >= 4).then(|| {
                    std::mem::transmute::<*mut c_void, WarningFn>(symbol("sw_content_next_warning"))
                }),
                check: (version() >= 5).then(|| {
                    (
                        std::mem::transmute::<*mut c_void, FlushFn>(symbol(
                            "sw_content_check_start",
                        )),
                        std::mem::transmute::<*mut c_void, CheckFn>(symbol(
                            "sw_content_check_status",
                        )),
                    )
                }),
            }
        }
    })
}

fn error_text(h: u64) -> String {
    let mut buf = vec![0u8; 4096];
    let mut len = 0;
    unsafe { (abi().last_error)(h, buf.as_mut_ptr(), buf.len() as u32, &mut len) };
    buf.truncate((len as usize).min(buf.len()));
    String::from_utf8_lossy(&buf).into_owned()
}

fn check(h: u64, status: i32, what: &str) -> Result<()> {
    if status == SW_OK {
        Ok(())
    } else {
        Err(format!("{what}: status {status}: {}", error_text(h)).into())
    }
}

struct Handle(u64);
impl Handle {
    fn open(path: &Path) -> Result<Self> {
        let path = path.to_str().ok_or("slot path")?;
        let mut h = 0;
        let status = unsafe { (abi().open)(path.as_ptr(), path.len() as u32, &mut h) };
        check(0, status, "open")?;
        Ok(Self(h))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { (abi().close)(self.0) };
    }
}

/// Synthetic mtime: a fixed scramble of the ID, so mtime order differs from
/// ID order.
fn mtime(id: usize) -> i64 {
    ((id as u64).wrapping_mul(2_654_435_761) % 4_000_000_007) as i64
}

fn corpus() -> Result<Corpus> {
    let corpus = Corpus::open()?;
    assert_eq!(corpus.index.entries.len(), N);
    Ok(corpus)
}

fn original(corpus: &mut Corpus, id: usize) -> Result<siftwake::Document> {
    corpus.document(
        id,
        &Row {
            body: id,
            revision: 0,
            version: 0,
        },
    )
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn size(path: &Path) -> Result<u64> {
    let mut bytes = 0;
    for file in fs::read_dir(path)? {
        let info = file?.metadata()?;
        assert!(info.is_file(), "unexpected subdirectory");
        bytes += info.len();
    }
    assert!(bytes <= MAX_SLOT_BYTES, "benchmark slot exceeded 1500 MiB");
    Ok(bytes)
}

fn packet(corpus: &mut Corpus, ids: std::ops::Range<usize>) -> Result<Vec<u8>> {
    encode(corpus, ids)
}

/// An upsert batch of the original documents `ids`.
fn encode(corpus: &mut Corpus, ids: impl ExactSizeIterator<Item = usize>) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.extend((ids.len() as u32).to_le_bytes());
    for id in ids {
        let doc = original(corpus, id)?;
        out.extend((id as u64).to_le_bytes());
        out.extend(mtime(id).to_le_bytes());
        out.extend((doc.text.len() as u64).to_le_bytes());
        out.extend((doc.title.len() as u32).to_le_bytes());
        out.extend((doc.text.len() as u32).to_le_bytes());
        out.extend(doc.title.as_bytes());
        out.extend(doc.text.as_bytes());
    }
    Ok(out)
}

/// The three matching modes with their flag bits.
const MODES: [(&str, u32); 3] = [
    ("substring", 0),
    ("prefix", MATCH_PREFIX),
    ("word", MATCH_WORD),
];

/// Matching IDs (ascending) per mode and query, from the documents' text:
/// the ABI indexes the text only (titles are checked, not stored).
#[derive(Serialize, Deserialize)]
struct Oracle {
    queries: Vec<String>,
    /// [mode][query] -> ascending IDs.
    ids: Vec<Vec<Vec<u64>>>,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

fn queries(corpus: &Corpus) -> Vec<String> {
    let mut seen = BTreeSet::new();
    corpus
        .index
        .cases
        .iter()
        .map(|c| c.text.clone())
        .filter(|t| seen.insert(t.clone()))
        .collect()
}

fn oracle(corpus: &mut Corpus) -> Result<Oracle> {
    let cache = env::var("BENCH_ORACLE").map_err(|_| "BENCH_ORACLE is required")?;
    if let Ok(bytes) = fs::read(&cache) {
        return Ok(serde_json::from_slice(&bytes)?);
    }
    let queries = queries(corpus);
    let terms: Vec<Vec<String>> = queries
        .iter()
        .map(|q| q.split_whitespace().map(churn::fold).collect())
        .collect();
    let mut ids = vec![vec![Vec::new(); queries.len()]; MODES.len()];
    for id in 0..N {
        let doc = original(corpus, id)?;
        let folded = churn::fold(&doc.text);
        let set: BTreeSet<&str> = words(&folded).collect();
        for (q, terms) in terms.iter().enumerate() {
            let substring = terms.iter().all(|t| folded.contains(t.as_str()));
            let prefix = terms.iter().all(|t| {
                set.range(t.as_str()..)
                    .next()
                    .is_some_and(|w| w.starts_with(t.as_str()))
            });
            let word = terms.iter().all(|t| set.contains(t.as_str()));
            for (mode, hit) in [substring, prefix, word].into_iter().enumerate() {
                if hit {
                    ids[mode][q].push(id as u64);
                }
            }
        }
    }
    let oracle = Oracle { queries, ids };
    fs::write(&cache, serde_json::to_vec(&oracle)?)?;
    Ok(oracle)
}

/// Expected first page: IDs in ID order or newest mtime first (ties by ID).
fn expected(all: &[u64], by_mtime: bool) -> Vec<u64> {
    let mut ids = all.to_vec();
    if by_mtime {
        ids.sort_by_key(|&id| (std::cmp::Reverse(mtime(id as usize)), id));
    }
    ids.truncate(LIMIT as usize);
    ids
}

struct Answer {
    status: i32,
    ids: Vec<u64>,
    total: u32,
    kind: u32,
}

fn search(h: u64, text: &str, flags: u32) -> Answer {
    let mut hits = [Hit::default(); 200];
    let (mut n, mut total, mut kind) = (0, 0, 0);
    let status = unsafe {
        (abi().search)(
            h,
            text.as_ptr(),
            text.len() as u32,
            LIMIT,
            flags,
            0,
            hits.as_mut_ptr(),
            hits.len() as u32,
            &mut n,
            &mut total,
            &mut kind,
        )
    };
    Answer {
        status,
        ids: hits[..n as usize].iter().map(|h| h.doc_id).collect(),
        total,
        kind,
    }
}

/// Substring terms need three characters.
fn too_short(text: &str, flags: u32) -> bool {
    flags & (MATCH_PREFIX | MATCH_WORD) == 0
        && text.split_whitespace().any(|t| t.chars().count() < 3)
}

/// Searches with an `mtime` or `size` range that holds about every tenth,
/// hundredth or thousandth document, beside the same searches without one.
/// The expected hits come from the documents' own numbers.
fn filter(path: &Path, samples: usize) -> Result<()> {
    let oracle = oracle(&mut corpus()?)?;
    let h = Handle::open(path)?;
    let search_with: SearchWithFn =
        unsafe { std::mem::transmute(export("sw_content_search_with")) };
    let mut numbers = Vec::new();
    for id in 0..N as u64 {
        let (mut mtime, mut size) = (0, 0);
        let status = unsafe { (abi().doc_stat)(h.0, id, &mut mtime, &mut size) };
        check(h.0, status, "doc_stat")?;
        numbers.push([mtime, size as i64]);
    }
    let mut cases = vec![("none", 0, 0, i64::MIN, i64::MAX)];
    for (field, name) in ["mtime", "size"].into_iter().enumerate() {
        let mut sorted: Vec<i64> = numbers.iter().map(|n| n[field]).collect();
        sorted.sort_unstable();
        for part in [10, 100, 1000] {
            let from = N / 2;
            cases.push((name, field, part, sorted[from], sorted[from + N / part]));
        }
    }
    let mut hits = [Hit::default(); 200];
    for (order, flags) in [
        ("relevance", ORDER_RELEVANCE),
        ("mtime_desc", ORDER_MTIME_DESC),
    ] {
        for &(name, field, part, min, max) in &cases {
            let mut options = SearchOptions {
                struct_size: size_of::<SearchOptions>() as u32,
                flags: flags | MATCH_PREFIX,
                max: LIMIT,
                ..Default::default()
            };
            match name {
                "mtime" => {
                    options.filters = 1;
                    (options.min_mtime, options.max_mtime) = (min, max);
                }
                "size" => {
                    options.filters = 2;
                    (options.min_size, options.max_size) = (min as u64, max as u64);
                }
                _ => {}
            }
            let mut calls = Vec::new();
            for sample in 0..=samples {
                for (q, text) in oracle.queries.iter().enumerate() {
                    let (mut n, mut total, mut kind) = (0, 0, 0);
                    let at = Instant::now();
                    let status = unsafe {
                        search_with(
                            h.0,
                            text.as_ptr(),
                            text.len() as u32,
                            &options,
                            hits.as_mut_ptr(),
                            hits.len() as u32,
                            &mut n,
                            &mut total,
                            &mut kind,
                        )
                    };
                    let latency = ms(at);
                    let answer = Answer {
                        status,
                        ids: hits[..n as usize].iter().map(|h| h.doc_id).collect(),
                        total,
                        kind,
                    };
                    let mut all = oracle.ids[1][q].clone();
                    all.retain(|&id| (min..=max).contains(&numbers[id as usize][field]));
                    verify_answer(&answer, &all, text, options.flags)?;
                    // The first round warms up.
                    if sample > 0 {
                        calls.push(latency);
                    }
                }
            }
            calls.sort_by(f64::total_cmp);
            let at = |p: usize| calls[(calls.len() - 1) * p / 100];
            emit(
                json!({"mode":"filter","order":order,"field":name,"one_in":part,
                "searches":calls.len(),"p50_ms":at(50),"p95_ms":at(95),"max_ms":at(100)}),
            );
        }
    }
    Ok(())
}

fn verify_answer(got: &Answer, all: &[u64], text: &str, flags: u32) -> Result<()> {
    if too_short(text, flags) {
        if got.status != SW_TERM_TOO_SHORT {
            return Err(format!("{text:?} flags {flags}: status {}", got.status).into());
        }
        return Ok(());
    }
    if flags & ORDER_RELEVANCE != 0 {
        // The engine's own tests check the order; here only which documents.
        let ids: std::collections::HashSet<_> = got.ids.iter().collect();
        let all: std::collections::HashSet<_> = all.iter().collect();
        if got.status != SW_OK
            || ids.len() != got.ids.len()
            || ids.len() != all.len().min(LIMIT as usize)
            || !ids.is_subset(&all)
        {
            return Err(format!(
                "{text:?} by relevance: status {}, {} hits",
                got.status,
                ids.len()
            )
            .into());
        }
        return Ok(());
    }
    let want = expected(all, flags & ORDER_MTIME_DESC != 0);
    let total_ok = if got.kind == SW_EXACT {
        got.total as usize == all.len()
    } else {
        got.total as usize >= got.ids.len() && got.total as usize <= all.len()
    };
    if got.status != SW_OK || got.ids != want || !total_ok {
        let first = got.ids.iter().zip(&want).position(|(a, b)| a != b);
        return Err(format!(
            "{text:?} flags {flags}: status {}, total {} kind {} vs {}, hits {} vs {}, first difference {first:?}",
            got.status,
            got.total,
            got.kind,
            all.len(),
            got.ids.len(),
            want.len()
        )
        .into());
    }
    Ok(())
}

/// Each query once, in one mode: (sum of ms, checked queries).
fn round(h: u64, oracle: &Oracle, mode: usize, flags: u32) -> Result<(f64, usize)> {
    let mut sum = 0.0;
    let mut n = 0;
    for (q, text) in oracle.queries.iter().enumerate() {
        if too_short(text, flags) {
            continue;
        }
        let start = Instant::now();
        let got = search(h, text, flags);
        sum += ms(start);
        verify_answer(&got, &oracle.ids[mode][q], text, flags)?;
        n += 1;
    }
    Ok((sum, n))
}

fn tick_until_idle(h: u64) -> Result<(f64, usize)> {
    let start = Instant::now();
    let mut steps = 0;
    loop {
        let mut state = 0;
        check(h, unsafe { (abi().tick)(h, 50, &mut state) }, "tick")?;
        steps += 1;
        if state == 0 {
            return Ok((ms(start), steps));
        }
        if state == 2 {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn stats(h: u64) -> Result<serde_json::Value> {
    let mut s = Stats {
        struct_size: std::mem::size_of::<Stats>() as u32,
        ..Stats::default()
    };
    check(h, unsafe { (abi().stats_detailed)(h, &mut s) }, "stats")?;
    Ok(
        json!({"documents":s.document_count,"runs":s.run_count,"retained_bytes":s.retained_bytes,
        "live_disk_bytes":s.live_disk_bytes,"live_payload_bytes":s.live_payload_bytes,
        "active_wal_bytes":s.active_wal_bytes}),
    )
}

fn seed(path: &Path) -> Result<()> {
    assert!(
        path.is_dir() && fs::read_dir(path)?.next().is_none(),
        "seed needs an empty owned slot"
    );
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    let h = Handle::open(path)?;
    let cpu = cpu_ms().unwrap();
    let start = Instant::now();
    let mut commits = Vec::new();
    let mut packet_ms = 0.0;
    for first in (0..N).step_by(BATCH) {
        let built = Instant::now();
        let bytes = packet(&mut corpus, first..first + BATCH)?;
        packet_ms += ms(built);
        let at = Instant::now();
        let mut applied = 0;
        let status =
            unsafe { (abi().upsert_batch)(h.0, bytes.as_ptr(), bytes.len() as u32, &mut applied) };
        check(h.0, status, "upsert_batch")?;
        assert_eq!(applied as usize, BATCH);
        commits.push(ms(at));
    }
    check(h.0, unsafe { (abi().flush)(h.0) }, "flush")?;
    let write_ms = ms(start) - packet_ms;
    let memory_written = memory();
    let bytes_written = size(path)?;
    // Substring before maintenance: no gram files yet, so the runs are scanned.
    let (before_ms, checked) = round(h.0, &oracle, 0, 0)?;
    let (maintain_ms, ticks) = tick_until_idle(h.0)?;
    let (after_ms, _) = round(h.0, &oracle, 0, 0)?;
    emit(
        json!({"mode":"seed","documents":N,"write_ms":write_ms,"packet_build_ms":packet_ms,
        "commits_ms":commits,"maintain_ms":maintain_ms,"ticks":ticks,
        "cpu_ms":cpu_ms().unwrap()-cpu,"bytes_written":bytes_written,"bytes":size(path)?,
        "substring_queries":checked,"substring_before_maintenance_ms":before_ms,
        "substring_after_maintenance_ms":after_ms,"stats":stats(h.0)?,
        "memory_written":memory_written,"memory":memory()}),
    );
    Ok(())
}

fn verify(path: &Path) -> Result<()> {
    let mut corpus = corpus()?;
    let h = Handle::open(path)?;
    let mut n = 0;
    let status = unsafe { (abi().list)(h.0, std::ptr::null_mut(), 0, &mut n) };
    assert_eq!(n as usize, N, "list status {status}");
    let mut ids = vec![0u64; N];
    check(
        h.0,
        unsafe { (abi().list)(h.0, ids.as_mut_ptr(), N as u32, &mut n) },
        "list",
    )?;
    assert!(ids.iter().enumerate().all(|(i, &id)| id == i as u64));
    for id in 0..N {
        let (mut m, mut s) = (0, 0);
        check(
            h.0,
            unsafe { (abi().doc_stat)(h.0, id as u64, &mut m, &mut s) },
            "doc_stat",
        )?;
        assert_eq!(
            (m, s),
            (mtime(id), original(&mut corpus, id)?.text.len() as u64)
        );
    }
    emit(json!({"mode":"verify","documents":N,"oracle":true}));
    Ok(())
}

fn open(path: &Path) -> Result<()> {
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    let cpu = cpu_ms().unwrap();
    let start = Instant::now();
    let h = Handle::open(path)?;
    let open_ms = ms(start);
    let text = &oracle.queries[0];
    let got = search(h.0, text, MATCH_PREFIX | ORDER_MTIME_DESC);
    let first_ms = ms(start);
    let cpu_ms = cpu_ms().unwrap() - cpu;
    verify_answer(
        &got,
        &oracle.ids[1][0],
        text,
        MATCH_PREFIX | ORDER_MTIME_DESC,
    )?;
    emit(
        json!({"mode":"open","open_ms":open_ms,"first_ms":first_ms,"cpu_ms":cpu_ms,
        "query":text,"memory":memory()}),
    );
    Ok(())
}

fn idle(path: &Path) -> Result<()> {
    let _h = Handle::open(path)?;
    thread::sleep(Duration::from_secs(2));
    emit(json!({"mode":"idle","memory":memory()}));
    Ok(())
}

fn matrix(path: &Path, block: usize, samples: usize) -> Result<()> {
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    drop(corpus);
    let h = Handle::open(path)?;
    let mut orders = vec![("id", 0), ("mtime_desc", ORDER_MTIME_DESC)];
    if env::var_os("BENCH_RELEVANCE").is_some() {
        orders = vec![("relevance", ORDER_RELEVANCE)];
    }
    for (mode, &(mode_name, mode_flags)) in MODES.iter().enumerate() {
        for &(order_name, order_flags) in &orders {
            let flags = mode_flags | order_flags;
            // Warm-up and full check of every query.
            round(h.0, &oracle, mode, flags)?;
            for sample in 0..samples {
                let mut calls = Vec::new();
                let started = Instant::now();
                for n in 0..oracle.queries.len() {
                    let q = (n * 17 + sample * 13 + block * 19) % oracle.queries.len();
                    let text = &oracle.queries[q];
                    if too_short(text, flags) {
                        continue;
                    }
                    let at = Instant::now();
                    let got = search(h.0, text, flags);
                    let latency = ms(at);
                    verify_answer(&got, &oracle.ids[mode][q], text, flags)?;
                    calls.push(json!({"query":q,"text":text,"ms":latency,"total":got.total,
                        "kind":got.kind,"hits":got.ids.len()}));
                }
                emit(
                    json!({"mode":"matrix","matching":mode_name,"order":order_name,
                    "block":block,"sample":sample,"wall_ms":ms(started),"calls":calls}),
                );
            }
        }
    }
    emit(json!({"mode":"matrix-memory","block":block,"memory":memory()}));
    Ok(())
}

/// Bodies joined into large document `i`, from the catalog's text lengths.
fn large_range(corpus: &Corpus, i: usize) -> std::ops::Range<usize> {
    let mut start = 0;
    let mut out = 0..0;
    for target in &LARGE_TARGETS[..=i] {
        let mut end = start;
        let mut bytes = 0;
        while bytes + corpus.index.entries[end].text_bytes < *target {
            bytes += corpus.index.entries[end].text_bytes + 1;
            end += 1;
        }
        out = start..end;
        start = end;
    }
    out
}

/// Commit large document `i` (ID N + i) in its own process. Memory after the
/// packet is built and after the commit (OS lifetime peak). The text is
/// written into the packet directly, so building it holds one copy: the
/// commit's peak is not hidden under the build's.
fn large(path: &Path, i: usize) -> Result<()> {
    let mut corpus = corpus()?;
    let title = format!("large {i}");
    let id = (N + i) as u64;
    let mut bytes = Vec::with_capacity(LARGE_TARGETS[i] + 64);
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(id.to_le_bytes());
    bytes.extend(mtime(N + i).to_le_bytes());
    let size_at = bytes.len();
    bytes.extend(0u64.to_le_bytes());
    bytes.extend((title.len() as u32).to_le_bytes());
    let text_len_at = bytes.len();
    bytes.extend(0u32.to_le_bytes());
    bytes.extend(title.as_bytes());
    let text_at = bytes.len();
    for body in large_range(&corpus, i) {
        bytes.extend(original(&mut corpus, body)?.text.as_bytes());
        bytes.push(b'\n');
    }
    let text_bytes = bytes.len() - text_at;
    bytes[size_at..size_at + 8].copy_from_slice(&(text_bytes as u64).to_le_bytes());
    bytes[text_len_at..text_len_at + 4].copy_from_slice(&(text_bytes as u32).to_le_bytes());
    drop(corpus);
    let built = memory();
    let h = Handle::open(path)?;
    let start = Instant::now();
    let mut applied = 0;
    let status =
        unsafe { (abi().upsert_batch)(h.0, bytes.as_ptr(), bytes.len() as u32, &mut applied) };
    check(h.0, status, "upsert_batch")?;
    assert_eq!(applied, 1);
    let commit_ms = ms(start);
    let committed = memory();
    let mut stat = (0, 0);
    check(
        h.0,
        unsafe { (abi().doc_stat)(h.0, id, &mut stat.0, &mut stat.1) },
        "doc_stat",
    )?;
    assert_eq!(stat, (mtime(N + i), text_bytes as u64));
    emit(
        json!({"mode":"large","doc":i,"text_bytes":text_bytes,"commit_ms":commit_ms,
        "memory_built":built,"memory_committed":committed,"memory":memory()}),
    );
    Ok(())
}

/// Maintenance after the large documents through `sw_tick` until idle, in its
/// own process: the OS lifetime peak is the open plus maintenance.
fn large_maintain(path: &Path) -> Result<()> {
    let bytes_before = size(path)?;
    let h = Handle::open(path)?;
    let opened = memory();
    let (maintain_ms, ticks) = tick_until_idle(h.0)?;
    let s = stats(h.0)?;
    assert_eq!(s["documents"], json!(N + LARGE_TARGETS.len()));
    emit(
        json!({"mode":"large-maintain","ms":maintain_ms,"ticks":ticks,"stats":s,
        "bytes_before":bytes_before,"bytes_after":size(path)?,"memory_opened":opened,
        "memory":memory()}),
    );
    Ok(())
}

/// Search groups of the concurrent mode: matching mode x order.
const GROUPS: [(&str, usize, u32); 6] = [
    ("substring/id", 0, 0),
    ("substring/mtime_desc", 0, ORDER_MTIME_DESC),
    ("prefix/id", 1, MATCH_PREFIX),
    ("prefix/mtime_desc", 1, MATCH_PREFIX | ORDER_MTIME_DESC),
    ("word/id", 2, MATCH_WORD),
    ("word/mtime_desc", 2, MATCH_WORD | ORDER_MTIME_DESC),
];
/// Documents per write batch and batches prebuilt for the writer.
const WRITE_BATCH: usize = 100;
const WRITE_PACKETS: usize = 64;
/// Paced writer: one batch per period.
const PACE_MS: u64 = 200;

/// Latencies in microseconds per group, from one reader thread.
type Latencies = Vec<Vec<u32>>;

/// CPU time of the calling thread (kernel + user), in milliseconds.
fn thread_cpu_ms() -> f64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn GetThreadTimes(
            t: *mut std::ffi::c_void,
            c: *mut u64,
            e: *mut u64,
            k: *mut u64,
            u: *mut u64,
        ) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = (0, 0, 0, 0);
    assert_ne!(
        unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) },
        0
    );
    (k + u) as f64 / 10_000.0
}

/// Searches on `readers` threads until `stop`, each answer checked against
/// the oracle. Reader `r` walks queries and groups in its own order.
fn read_load(
    h: u64,
    oracle: &Oracle,
    readers: usize,
    churn: Option<&Churn>,
    stop: &AtomicBool,
    failure: &Mutex<Option<String>>,
) -> Vec<Latencies> {
    thread::scope(|scope| {
        let workers: Vec<_> = (0..readers)
            .map(|r| {
                scope.spawn(move || {
                    // One slot past the groups: this reader's thread CPU (µs).
                    let mut out: Latencies = vec![Vec::new(); GROUPS.len() + 1];
                    let cpu = thread_cpu_ms();
                    let mut k = r * 7919;
                    while !stop.load(Ordering::Relaxed) {
                        let group = k % GROUPS.len();
                        let q = (k / GROUPS.len() * 17 + r * 5) % oracle.queries.len();
                        k += 1;
                        let (_, mode, flags) = GROUPS[group];
                        let text = &oracle.queries[q];
                        if too_short(text, flags) {
                            continue;
                        }
                        let all = &oracle.ids[mode][q];
                        // Versions of the churned matches, read outside the timing.
                        let before: Vec<(u64, u32)> = churn.map_or_else(Vec::new, |c| {
                            all.iter()
                                .filter(|&&id| churned(id))
                                .map(|&id| (id, c.version(id)))
                                .collect()
                        });
                        let at = Instant::now();
                        let got = search(h, text, flags);
                        let us = at.elapsed().as_micros().min(u32::MAX as u128) as u32;
                        let checked = match churn {
                            None => verify_answer(&got, all, text, flags),
                            Some(c) => verify_churned(&got, all, text, flags, |id| {
                                let n = before.binary_search_by_key(&id, |&(i, _)| i).ok()?;
                                known(before[n].1, c.version(id))
                            }),
                        };
                        if let Err(e) = checked {
                            failure.lock().unwrap().get_or_insert(e.to_string());
                            stop.store(true, Ordering::Relaxed);
                            break;
                        }
                        out[group].push(us);
                    }
                    out[GROUPS.len()].push(((thread_cpu_ms() - cpu) * 1000.0) as u32);
                    out
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    })
}

fn percentiles(mut v: Vec<u32>) -> serde_json::Value {
    if v.is_empty() {
        return json!({"n":0});
    }
    v.sort_unstable();
    let at = |p: f64| f64::from(v[((v.len() - 1) as f64 * p).round() as usize]) / 1000.0;
    json!({"n":v.len(),"p50_ms":at(0.50),"p95_ms":at(0.95),"p99_ms":at(0.99),
        "max_ms":f64::from(*v.last().unwrap()) / 1000.0})
}

/// Per group and over all groups.
fn summary(threads: &[Latencies], seconds: f64) -> serde_json::Value {
    let mut groups = serde_json::Map::new();
    let mut all = Vec::new();
    for (g, &(name, _, _)) in GROUPS.iter().enumerate() {
        let v: Vec<u32> = threads.iter().flat_map(|t| t[g].iter().copied()).collect();
        all.extend_from_slice(&v);
        groups.insert(name.into(), percentiles(v));
    }
    let n = all.len();
    let reader_cpu: f64 = threads
        .iter()
        .map(|t| f64::from(t[GROUPS.len()][0]) / 1000.0)
        .sum();
    json!({"all":percentiles(all),"queries_per_s":n as f64 / seconds,"groups":groups,
        "reader_thread_cpu_ms":reader_cpu})
}

/// Rewrites of existing documents with their own text and mtime: results do
/// not change, so every answer stays checkable, while commits, WAL and
/// merges cost what an update does.
fn rewrite_packets(corpus: &mut Corpus) -> Result<Vec<Vec<u8>>> {
    rewrite_ids(false)
        .into_iter()
        .map(|ids| encode(corpus, ids.into_iter()))
        .collect()
}

/// IDs of the rewrite batches; with `skip_churned`, none the mixed writer
/// deletes (a rewrite of a deleted document would insert it).
fn rewrite_ids(skip_churned: bool) -> Vec<BTreeSet<usize>> {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut packets = Vec::new();
    for _ in 0..WRITE_PACKETS {
        let mut ids = BTreeSet::new();
        while ids.len() < WRITE_BATCH {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let id = (x % N as u64) as usize;
            if !(skip_churned && churned(id as u64)) {
                ids.insert(id);
            }
        }
        packets.push(ids);
    }
    packets
}

/// Mixed writer: documents with `id % CHURN_EVERY == CHURN_REST` (2500 of
/// 50k) are deleted and inserted again, a batch at a time; the others are
/// rewritten unchanged. Inserted documents are the originals, so the state
/// after the last insert is the oracle's.
const CHURN_EVERY: usize = 20;
const CHURN_REST: usize = 7;
fn churned(id: u64) -> bool {
    id as usize % CHURN_EVERY == CHURN_REST
}

struct Churn {
    /// Per document: changes started plus changes finished. Odd: a change
    /// is in flight. Every change toggles presence; all start present.
    versions: Vec<AtomicU32>,
    /// Churned IDs in batches of `WRITE_BATCH`.
    batches: Vec<Vec<u64>>,
    /// Step i: inserts batch i-1 again and rewrites `WRITE_BATCH` others.
    inserts: Vec<Vec<u8>>,
    /// Step 0 has nothing to insert: rewrites only.
    rewrites: Vec<Vec<u8>>,
    /// Batch i alone, for the insert that ends the load.
    restores: Vec<Vec<u8>>,
}

impl Churn {
    fn new(corpus: &mut Corpus) -> Result<Self> {
        let ids: Vec<u64> = (0..N as u64).filter(|&id| churned(id)).collect();
        let batches: Vec<Vec<u64>> = ids.chunks(WRITE_BATCH).map(<[u64]>::to_vec).collect();
        let rewrite = rewrite_ids(true);
        let (mut inserts, mut rewrites, mut restores) = (Vec::new(), Vec::new(), Vec::new());
        for (i, batch) in batches.iter().enumerate() {
            let previous = &batches[(i + batches.len() - 1) % batches.len()];
            let others = &rewrite[i % rewrite.len()];
            let mut both: Vec<usize> = previous.iter().map(|&id| id as usize).collect();
            both.extend(others.iter().copied());
            both.sort_unstable();
            inserts.push(encode(corpus, both.into_iter())?);
            rewrites.push(encode(corpus, others.iter().copied())?);
            restores.push(encode(corpus, batch.iter().map(|&id| id as usize))?);
        }
        Ok(Self {
            versions: (0..N).map(|_| AtomicU32::new(0)).collect(),
            batches,
            inserts,
            rewrites,
            restores,
        })
    }
    fn mark(&self, ids: &[u64]) {
        for &id in ids {
            self.versions[id as usize].fetch_add(1, Ordering::SeqCst);
        }
    }
    fn version(&self, id: u64) -> u32 {
        self.versions[id as usize].load(Ordering::SeqCst)
    }
}

/// What a search may return for document `id` of a query's matches, from its
/// change versions read before and after the search: `Some(present)` when
/// no change ran during it, `None` when one did.
fn known(before: u32, after: u32) -> Option<bool> {
    (before == after && before.is_multiple_of(2)).then_some((before / 2).is_multiple_of(2))
}

/// A page checked against the matches of the original documents, with the
/// churned ones present, absent or either (`state`).
fn verify_churned(
    got: &Answer,
    all: &[u64],
    text: &str,
    flags: u32,
    state: impl Fn(u64) -> Option<bool>,
) -> Result<()> {
    if too_short(text, flags) {
        return verify_answer(got, all, text, flags);
    }
    let fail = |why: String| -> Result<()> {
        Err(format!(
            "{text:?} flags {flags} (mixed writer): {why}; status {}, total {} kind {}, hits {}",
            got.status,
            got.total,
            got.kind,
            got.ids.len()
        )
        .into())
    };
    if got.status != SW_OK {
        return fail("status".into());
    }
    let mut order = all.to_vec();
    if flags & ORDER_MTIME_DESC != 0 {
        order.sort_by_key(|&id| (std::cmp::Reverse(mtime(id as usize)), id));
    }
    let (mut lowest, mut highest) = (0usize, 0usize);
    let mut hits = got.ids.iter().peekable();
    for &id in &order {
        let present = if churned(id) { state(id) } else { Some(true) };
        match present {
            Some(true) => lowest += 1,
            Some(false) => {}
            None => {}
        }
        if present != Some(false) {
            highest += 1;
        }
        match hits.peek() {
            Some(&&hit) if hit == id => {
                if present == Some(false) {
                    return fail(format!("deleted document {id} returned"));
                }
                hits.next();
            }
            Some(_) if present == Some(true) => {
                return fail(format!("present document {id} missing"));
            }
            Some(_) => {}
            None if got.ids.len() < LIMIT as usize && present == Some(true) => {
                return fail(format!("present document {id} missing after a short page"));
            }
            None => {}
        }
    }
    if let Some(hit) = hits.next() {
        return fail(format!("document {hit} out of order or not a match"));
    }
    let total = got.total as usize;
    let total_ok = if got.kind == SW_EXACT {
        (lowest..=highest).contains(&total)
    } else {
        total >= got.ids.len() && total <= highest
    };
    if !total_ok {
        return fail(format!("total outside {lowest}..={highest}"));
    }
    Ok(())
}

#[derive(Default)]
struct Writes {
    commits_us: Vec<u32>,
    /// Mixed writer: removal calls, documents removed and inserted again.
    removes_us: Vec<u32>,
    removed: usize,
    inserted: usize,
    ticks_us: Vec<u32>,
    documents: usize,
    pending_ticks: usize,
}

/// Commits rewrite batches and ticks after each until `stop`: back to back
/// (`paced` false) or one batch per `PACE_MS`.
fn write_load(
    h: u64,
    packets: &[Vec<u8>],
    churn: Option<&Churn>,
    paced: bool,
    stop: &AtomicBool,
) -> Result<Writes> {
    let mut w = Writes::default();
    let started = Instant::now();
    let mut n = 0usize;
    let no_delete = env::var_os("BENCH_MIXED_NO_DELETE").is_some();
    let upsert = |w: &mut Writes, bytes: &[u8]| -> Result<()> {
        let at = Instant::now();
        let mut applied = 0;
        let status =
            unsafe { (abi().upsert_batch)(h, bytes.as_ptr(), bytes.len() as u32, &mut applied) };
        check(h, status, "upsert_batch")?;
        w.commits_us.push(at.elapsed().as_micros() as u32);
        w.documents += applied as usize;
        Ok(())
    };
    while !stop.load(Ordering::Relaxed) {
        match churn {
            None => upsert(&mut w, &packets[n % packets.len()])?,
            // Diagnosis: the same calls and batch sizes, with the removal a
            // rewrite of the same documents (no tombstones).
            Some(c) if no_delete => {
                let k = n % c.batches.len();
                upsert(&mut w, &c.restores[k])?;
                upsert(
                    &mut w,
                    if n == 0 {
                        &c.rewrites[k]
                    } else {
                        &c.inserts[k]
                    },
                )?;
            }
            Some(c) => {
                let k = n % c.batches.len();
                let ids = &c.batches[k];
                c.mark(ids);
                let at = Instant::now();
                let status = unsafe { (abi().remove_batch)(h, ids.as_ptr(), ids.len() as u32) };
                check(h, status, "remove_batch")?;
                w.removes_us.push(at.elapsed().as_micros() as u32);
                c.mark(ids);
                w.removed += ids.len();
                if n == 0 {
                    upsert(&mut w, &c.rewrites[k])?;
                } else {
                    let previous = &c.batches[(k + c.batches.len() - 1) % c.batches.len()];
                    c.mark(previous);
                    upsert(&mut w, &c.inserts[k])?;
                    c.mark(previous);
                    w.inserted += previous.len();
                }
            }
        }
        let at = Instant::now();
        let mut state = 0;
        check(h, unsafe { (abi().tick)(h, 50, &mut state) }, "tick")?;
        w.ticks_us.push(at.elapsed().as_micros() as u32);
        w.pending_ticks += usize::from(state != 0);
        n += 1;
        if paced {
            let next = Duration::from_millis(PACE_MS * n as u64);
            if let Some(wait) = next.checked_sub(started.elapsed()) {
                thread::sleep(wait);
            }
        }
    }
    // The last deleted batch comes back: the state is the oracle's again.
    if let Some(c) = churn
        && n > 0
        && !no_delete
    {
        let k = (n - 1) % c.batches.len();
        c.mark(&c.batches[k]);
        upsert(&mut w, &c.restores[k])?;
        c.mark(&c.batches[k]);
        w.inserted += c.batches[k].len();
    }
    Ok(w)
}

/// Opens and commits of the seeded index, for comparing two DLLs: opens when
/// calm, commits of 1 document and of a batch with a tick after each, removes,
/// and opens with the runs as the last commits left them.
fn versus(path: &Path) -> Result<()> {
    let mut corpus = corpus()?;
    let single = (0..200)
        .map(|n| encode(&mut corpus, std::iter::once(n * 241 % N)))
        .collect::<Result<Vec<_>>>()?;
    let batches = rewrite_packets(&mut corpus)?;
    drop(corpus);
    let opens = |count: usize| -> Result<Vec<u32>> {
        (0..count)
            .map(|_| {
                let at = Instant::now();
                let h = Handle::open(path)?;
                let time = at.elapsed().as_micros() as u32;
                drop(h);
                Ok(time)
            })
            .collect()
    };
    let calm = opens(40)?;
    let h = Handle::open(path)?;
    let tick = || -> Result<()> {
        let mut state = 0;
        check(h.0, unsafe { (abi().tick)(h.0, 5, &mut state) }, "tick")
    };
    let commit = |bytes: &[u8]| -> Result<u32> {
        let mut applied = 0;
        let at = Instant::now();
        let status =
            unsafe { (abi().upsert_batch)(h.0, bytes.as_ptr(), bytes.len() as u32, &mut applied) };
        let time = at.elapsed().as_micros() as u32;
        check(h.0, status, "upsert_batch")?;
        tick()?;
        Ok(time)
    };
    let one = (single.iter().map(|b| commit(b))).collect::<Result<Vec<_>>>()?;
    tick_until_idle(h.0)?;
    let batch = (batches.iter().cycle().take(60))
        .map(|b| commit(b))
        .collect::<Result<Vec<_>>>()?;
    tick_until_idle(h.0)?;
    let mut remove = Vec::new();
    for n in 0..100usize {
        let id = (n * 241 % N) as u64;
        let at = Instant::now();
        let status = unsafe { (abi().remove_batch)(h.0, &id, 1) };
        remove.push(at.elapsed().as_micros() as u32);
        check(h.0, status, "remove_batch")?;
        tick()?;
    }
    for bytes in &single[..100] {
        commit(bytes)?;
    }
    drop(h);
    let busy = opens(40)?;
    emit(
        json!({"mode":"versus","open_calm":percentiles(calm),"open_busy":percentiles(busy),
        "commit_1":percentiles(one),"commit_batch":percentiles(batch),"batch":WRITE_BATCH,
        "remove_1":percentiles(remove),"memory":memory()}),
    );
    Ok(())
}

/// Commits `batches` rewrite batches with no tick and closes: the runs stay
/// as commits wrote them, for in-process diagnosis.
fn dirty(path: &Path, batches: usize) -> Result<()> {
    let mut corpus = corpus()?;
    let packets = rewrite_packets(&mut corpus)?;
    drop(corpus);
    let h = Handle::open(path)?;
    for bytes in packets.iter().cycle().take(batches) {
        let mut applied = 0;
        let status =
            unsafe { (abi().upsert_batch)(h.0, bytes.as_ptr(), bytes.len() as u32, &mut applied) };
        check(h.0, status, "upsert_batch")?;
    }
    emit(json!({"mode":"dirty","batches":batches,"stats":stats(h.0)?}));
    Ok(())
}

/// Derived caches a damager may flip a byte in: never `.swdb`, `.ready` or
/// a run's main index.
const DAMAGEABLE: [&str; 3] = [".words.idx", ".grams.idx", ".order.idx"];

#[derive(Default)]
struct Damage {
    /// Flipped bytes per kind, in `DAMAGEABLE` order.
    flipped: [usize; 3],
    /// Files gone or not writable when picked.
    skipped: usize,
}

/// Until `stop`: every `every`, inverts one byte at a random offset of a
/// random derived cache file of the database at `dir`, beside the engine.
fn damage_load(dir: &Path, every: Duration, seed: u64, stop: &AtomicBool) -> Damage {
    use std::os::windows::fs::FileExt;
    let mut out = Damage::default();
    let mut x = seed | 1;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(every);
        let files: Vec<(usize, std::path::PathBuf)> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let kind = DAMAGEABLE.iter().position(|s| name.ends_with(s))?;
                Some((kind, e.path()))
            })
            .collect();
        if files.is_empty() {
            continue;
        }
        let (kind, file) = &files[next() as usize % files.len()];
        let flipped = (|| -> std::io::Result<()> {
            let f = fs::OpenOptions::new().read(true).write(true).open(file)?;
            let len = f.metadata()?.len();
            if len == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            let at = next() % len;
            let mut b = [0u8];
            f.seek_read(&mut b, at)?;
            b[0] ^= 0xFF;
            f.seek_write(&b, at)?;
            Ok(())
        })();
        match flipped {
            Ok(()) => out.flipped[*kind] += 1,
            Err(_) => out.skipped += 1,
        }
    }
    out
}

/// Diagnosis: with the database closed, invert one byte in `files` random
/// derived caches of the kinds in `mask` (1 words, 2 grams, 4 order), then
/// open and time every query group, maintain until IDLE and time them again.
fn damage_probe(path: &Path, mask: u32, files: usize) -> Result<()> {
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    drop(corpus);
    let mut flipped = 0;
    let mut seed = 0x2545_F491_4F6C_DD1D_u64 ^ u64::from(mask) << 32 ^ files as u64;
    for _ in 0..files * 4 {
        if flipped == files {
            break;
        }
        flipped += usize::from(damage_once(path, mask, &mut seed));
    }
    let started = Instant::now();
    let h = Handle::open(path)?;
    let open_ms = ms(started);
    // BENCH_PROBE_TICK_FIRST: the host ticks until IDLE before any search,
    // so only maintenance can find the damage.
    let tick_first = env::var_os("BENCH_PROBE_TICK_FIRST")
        .map(|_| tick_until_idle(h.0))
        .transpose()?;
    let warnings = |h: u64| -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        let Some(next) = abi().next_warning else {
            return out;
        };
        loop {
            let (mut code, mut len) = (0u32, 0u32);
            let mut buf = [0u8; 512];
            let status = unsafe { next(h, &mut code, buf.as_mut_ptr(), 512, &mut len) };
            if status != 0 || code == 0 {
                return out;
            }
            out.push(json!({"code":code,"message":String::from_utf8_lossy(&buf[..len as usize])}));
        }
    };
    let early = warnings(h.0);
    let groups = |label: &str| -> Result<serde_json::Value> {
        let mut out = serde_json::Map::new();
        for &(name, mode, flags) in &GROUPS {
            let mut sum = 0.0;
            let mut worst = (0.0, String::new());
            for (q, text) in oracle.queries.iter().enumerate() {
                if too_short(text, flags) {
                    continue;
                }
                let at = Instant::now();
                let got = search(h.0, text, flags);
                let t = ms(at);
                verify_answer(&got, &oracle.ids[mode][q], text, flags)
                    .map_err(|e| format!("{label} {name}: {e}"))?;
                sum += t;
                if t > worst.0 {
                    worst = (t, text.clone());
                }
            }
            out.insert(
                name.into(),
                json!({"sum_ms":sum,"worst_ms":worst.0,"worst":worst.1}),
            );
        }
        Ok(serde_json::Value::Object(out))
    };
    let first = groups("first")?;
    let second = groups("second")?;
    let (maintain_ms, ticks) = tick_until_idle(h.0)?;
    let after = groups("after")?;
    let late = warnings(h.0);
    emit(
        json!({"mode":"damage-probe","mask":mask,"files":flipped,"open_ms":open_ms,
        "tick_first":tick_first.map(|(ms, ticks)| json!({"ms":ms,"ticks":ticks})),
        "warnings_before_search":early,"warnings_after":late,
        "first":first,"second":second,"maintain_ms":maintain_ms,"ticks":ticks,"after":after}),
    );
    Ok(())
}

/// One full check, ticked without pause: its time, the longest tick, bytes.
fn full_check(h: u64) -> Result<(f64, f64, u64)> {
    let (start, status) = abi().check.ok_or("this mode needs C ABI version 5")?;
    let begin = Instant::now();
    check(h, unsafe { start(h) }, "check_start")?;
    let mut longest = 0.0_f64;
    loop {
        let (mut state, at) = (0, Instant::now());
        check(h, unsafe { (abi().tick)(h, 50, &mut state) }, "tick")?;
        longest = longest.max(ms(at));
        let mut s = CheckStatus {
            struct_size: std::mem::size_of::<CheckStatus>() as u32,
            ..Default::default()
        };
        check(h, unsafe { status(h, &mut s) }, "check_status")?;
        if s.state == 2 {
            let damage = s.damaged_documents + s.damaged_old_versions;
            assert_eq!((damage, s.damaged_sources, s.damaged_indexes), (0, 0, 0));
            return Ok((ms(begin), longest, s.checked_bytes));
        }
    }
}

/// The full check alone, then one reader with and without checks beside it.
fn check_cost(path: &Path, seconds: u64) -> Result<()> {
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    drop(corpus);
    let h = Handle::open(path)?;
    tick_until_idle(h.0)?;
    let before = memory();
    for n in 0..5 {
        let (time, longest, bytes) = full_check(h.0)?;
        emit(json!({"mode":"check","n":n,"ms":time,"longest_tick_ms":longest,"bytes":bytes}));
    }
    emit(json!({"mode":"check-memory","before":before,"after":memory()}));
    let read = |stop: &std::sync::atomic::AtomicBool| -> Vec<u32> {
        let mut out = Vec::new();
        let mut n = 0;
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            let (_, mode, flags) = GROUPS[n % GROUPS.len()];
            let q = (n / GROUPS.len()) % oracle.queries.len();
            n += 1;
            if too_short(&oracle.queries[q], flags) {
                continue;
            }
            let at = Instant::now();
            let got = search(h.0, &oracle.queries[q], flags);
            out.push(at.elapsed().as_micros() as u32);
            verify_answer(&got, &oracle.ids[mode][q], &oracle.queries[q], flags).unwrap();
        }
        out
    };
    for block in 0..6 {
        let checking = block % 2 == 1;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (times, checks) = thread::scope(|scope| -> Result<_> {
            let reader = scope.spawn(|| read(&stop));
            let begin = Instant::now();
            let mut checks = 0;
            while begin.elapsed().as_secs() < seconds {
                if checking {
                    full_check(h.0)?;
                    checks += 1;
                } else {
                    thread::sleep(Duration::from_millis(20));
                }
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok((reader.join().unwrap(), checks))
        })?;
        emit(
            json!({"mode":"reader","checking":checking,"block":block,"checks":checks,
            "search":percentiles(times)}),
        );
    }
    Ok(())
}

#[repr(C)]
#[derive(Default)]
struct BackupReport {
    struct_size: u32,
    reserved: u32,
    documents: u64,
    sequence: u64,
    bytes: u64,
}
#[repr(C)]
#[derive(Default)]
struct RecoverReport {
    struct_size: u32,
    publication_lost: u32,
    documents: u64,
    lost_documents: u64,
    bytes: u64,
    unnamed_damage: u32,
    reserved: u32,
}
type BackupFn = unsafe extern "C" fn(u64, *const u8, u32, *mut BackupReport) -> i32;
type RecoverFn = unsafe extern "C" fn(
    *const u8,
    u32,
    *const u8,
    u32,
    *mut RecoverReport,
    *mut u64,
    u32,
    *mut u32,
) -> i32;

fn export(name: &str) -> *mut c_void {
    abi();
    let path = env::var("BENCH_CAPI_DLL").unwrap();
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let c = format!("{name}\0");
    let p = unsafe { GetProcAddress(LoadLibraryW(wide.as_ptr()), c.as_ptr()) };
    assert!(!p.is_null(), "missing export {name}");
    p
}

/// Empties a folder of plain files this run made and removes it.
fn drop_copy(path: &Path) -> Result<()> {
    for file in fs::read_dir(path)? {
        fs::remove_file(file?.path())?;
    }
    Ok(fs::remove_dir(path)?)
}

fn answers(h: u64, oracle: &Oracle) -> Result<()> {
    for &(_, mode, flags) in &GROUPS {
        round(h, oracle, mode, flags)?;
    }
    Ok(())
}

/// Backups and recoveries of the seeded index into `copy`, a folder beside the
/// slot that is removed again; then one reader with and without backups.
fn backup_cost(path: &Path, copy: &Path) -> Result<()> {
    let backup: BackupFn = unsafe { std::mem::transmute(export("sw_content_backup")) };
    let recover: RecoverFn = unsafe { std::mem::transmute(export("sw_content_recover")) };
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    drop(corpus);
    let (from, to) = (path.to_str().unwrap(), copy.to_str().unwrap());
    let run = |h: u64| -> Result<(f64, u64)> {
        let mut report = BackupReport {
            struct_size: 32,
            ..Default::default()
        };
        let at = Instant::now();
        let status = unsafe { backup(h, to.as_ptr(), to.len() as u32, &mut report) };
        check(h, status, "backup")?;
        assert_eq!(report.documents as usize, N);
        Ok((ms(at), report.bytes))
    };
    let open = |label: &str| -> Result<()> {
        for n in 0..2 {
            let at = Instant::now();
            let h = Handle::open(copy)?;
            let open_ms = ms(at);
            let (idle_ms, _) = tick_until_idle(h.0)?;
            answers(h.0, &oracle)?;
            emit(
                json!({"mode":format!("{label}-open"),"n":n,"open_ms":open_ms,"until_idle_ms":idle_ms}),
            );
        }
        drop_copy(copy)
    };
    let h = Handle::open(path)?;
    tick_until_idle(h.0)?;
    let before = memory();
    for n in 0..5 {
        let (time, bytes) = run(h.0)?;
        emit(json!({"mode":"backup","n":n,"ms":time,"bytes":bytes}));
        if n < 4 {
            drop_copy(copy)?;
        }
    }
    emit(json!({"mode":"backup-memory","before":before,"after":memory()}));
    open("backup")?;
    for block in 0..4 {
        let copying = block % 2 == 1;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (times, copies) = thread::scope(|scope| -> Result<_> {
            let reader = scope.spawn(|| {
                let (mut out, mut n) = (Vec::new(), 0);
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let (_, mode, flags) = GROUPS[n % GROUPS.len()];
                    let q = (n / GROUPS.len()) % oracle.queries.len();
                    n += 1;
                    if too_short(&oracle.queries[q], flags) {
                        continue;
                    }
                    let at = Instant::now();
                    let got = search(h.0, &oracle.queries[q], flags);
                    out.push(at.elapsed().as_micros() as u32);
                    verify_answer(&got, &oracle.ids[mode][q], &oracle.queries[q], flags).unwrap();
                }
                out
            });
            let (begin, mut copies) = (Instant::now(), 0);
            while begin.elapsed().as_secs() < 5 {
                if copying {
                    run(h.0)?;
                    drop_copy(copy)?;
                    copies += 1;
                } else {
                    thread::sleep(Duration::from_millis(20));
                }
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok((reader.join().unwrap(), copies))
        })?;
        emit(
            json!({"mode":"reader","copying":copying,"block":block,"copies":copies,"search":percentiles(times)}),
        );
    }
    drop(h);
    // Sound first, then with one inverted byte in the largest source.
    let mut sources: Vec<_> = fs::read_dir(path)?
        .map(|e| e.unwrap())
        .filter(|e| e.path().extension().is_some_and(|x| x == "fdb"))
        .map(|e| (e.metadata().unwrap().len(), e.path()))
        .collect();
    sources.sort();
    let (len, largest) = sources.pop().ok_or("no source")?;
    for damaged in [false, true] {
        if damaged {
            use std::os::windows::fs::FileExt;
            let f = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&largest)?;
            let mut b = [0u8];
            f.seek_read(&mut b, len / 2)?;
            f.seek_write(&[b[0] ^ 0xFF], len / 2)?;
        }
        let mut report = RecoverReport {
            struct_size: 40,
            ..Default::default()
        };
        let (mut ids, mut listed) = ([0u64; 16], 0);
        let at = Instant::now();
        let status = unsafe {
            recover(
                from.as_ptr(),
                from.len() as u32,
                to.as_ptr(),
                to.len() as u32,
                &mut report,
                ids.as_mut_ptr(),
                16,
                &mut listed,
            )
        };
        let time = ms(at);
        check(0, status, "recover")?;
        emit(
            json!({"mode":"recover","damaged":damaged,"ms":time,"documents":report.documents,
            "lost_documents":report.lost_documents,"listed":listed,"unnamed":report.unnamed_damage,
            "publication_lost":report.publication_lost,"bytes":report.bytes,"memory":memory()}),
        );
        assert_eq!(report.documents + report.lost_documents, N as u64);
        if damaged {
            assert_eq!((report.lost_documents, listed), (1, 1));
            let h = Handle::open(copy)?;
            let mut stat = (0, 0);
            let found = (0..N as u64)
                .filter(
                    |id| unsafe { (abi().doc_stat)(h.0, *id, &mut stat.0, &mut stat.1) } == SW_OK,
                )
                .count();
            assert_eq!(found, N - 1);
            drop(h);
            drop_copy(copy)?;
        } else {
            open("recovered")?;
        }
    }
    Ok(())
}

/// One inverted byte in a random cache of the kinds in `mask`.
fn damage_once(dir: &Path, mask: u32, seed: &mut u64) -> bool {
    use std::os::windows::fs::FileExt;
    let mut next = || {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    };
    let files: Vec<std::path::PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            DAMAGEABLE
                .iter()
                .enumerate()
                .any(|(k, s)| mask & (1 << k) != 0 && name.ends_with(s))
        })
        .map(|e| e.path())
        .collect();
    if files.is_empty() {
        return false;
    }
    let file = &files[next() as usize % files.len()];
    (|| -> std::io::Result<()> {
        let f = fs::OpenOptions::new().read(true).write(true).open(file)?;
        let at = next() % f.metadata()?.len().max(1);
        let mut b = [0u8];
        f.seek_read(&mut b, at)?;
        b[0] ^= 0xFF;
        f.seek_write(&b, at).map(drop)
    })()
    .is_ok()
}

fn concurrent(path: &Path, readers: usize, seconds: u64, writer: &str) -> Result<()> {
    // Optional: a damager flips cache bytes during idle, writing and dirty.
    let damage_every = env::var("BENCH_DAMAGE_MS")
        .ok()
        .map(|v| v.parse().map(Duration::from_millis))
        .transpose()?;
    let (paced, mixed) = match writer {
        "stress" => (false, false),
        "paced" => (true, false),
        "mixed" => (false, true),
        "mixed-paced" => (true, true),
        _ => return Err("writer is stress, paced, mixed or mixed-paced".into()),
    };
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    let packets = rewrite_packets(&mut corpus)?;
    let churn = if mixed {
        Some(Churn::new(&mut corpus)?)
    } else {
        None
    };
    drop(corpus);
    start_memory_sampler();
    let h = Handle::open(path)?;
    // Warm-up: every group and query once.
    for &(_, mode, flags) in &GROUPS {
        round(h.0, &oracle, mode, flags)?;
    }
    let failure = Mutex::new(None);
    let phase = |name: &str, with_writer: bool, damaging: bool| -> Result<()> {
        let stop = AtomicBool::new(false);
        let damage_every = damage_every.filter(|_| damaging);
        reset_memory_sampler();
        let cpu = cpu_ms().unwrap();
        let started = Instant::now();
        let churn = churn.as_ref().filter(|_| with_writer);
        let (threads, writes, damage) = thread::scope(|scope| {
            let writes =
                with_writer.then(|| scope.spawn(|| write_load(h.0, &packets, churn, paced, &stop)));
            let timer = scope.spawn(|| {
                while started.elapsed() < Duration::from_secs(seconds)
                    && !stop.load(Ordering::Relaxed)
                {
                    thread::sleep(Duration::from_millis(20));
                }
                stop.store(true, Ordering::Relaxed);
            });
            let damage = damage_every.map(|every| {
                let seed = 0x9E37_79B9_7F4A_7C15 ^ name.len() as u64 ^ (readers as u64) << 8;
                let stop = &stop;
                scope.spawn(move || damage_load(path, every, seed, stop))
            });
            let threads = read_load(h.0, &oracle, readers, churn, &stop, &failure);
            timer.join().unwrap();
            (
                threads,
                writes.map(|w| w.join().unwrap()),
                damage.map(|d| d.join().unwrap()),
            )
        });
        let wall = started.elapsed().as_secs_f64();
        if let Some(e) = failure.lock().unwrap().take() {
            return Err(format!("{name}: {e}").into());
        }
        let mut line = json!({"mode":"concurrent","phase":name,"readers":readers,"writer":writer,
            "seconds":wall,"cpu_ms":cpu_ms().unwrap()-cpu,"reads":summary(&threads, wall),
            "memory":memory()});
        if let Some(w) = writes {
            let w = w?;
            line["writes"] = json!({"batches":w.commits_us.len(),"documents":w.documents,
                "documents_per_s":w.documents as f64 / wall,"pending_ticks":w.pending_ticks,
                "commit":percentiles(w.commits_us),"tick":percentiles(w.ticks_us),
                "removed":w.removed,"inserted":w.inserted,"remove":percentiles(w.removes_us)});
        }
        if let Some(d) = damage {
            line["damage"] = json!({"words":d.flipped[0],"grams":d.flipped[1],
                "order":d.flipped[2],"skipped":d.skipped});
        }
        line["stats"] = stats(h.0)?;
        emit(line);
        Ok(())
    };
    phase("idle", false, true)?;
    phase("writing", true, true)?;
    // Same runs, no writer: separates their state from contention.
    phase("dirty", false, true)?;
    let (maintain_ms, ticks) = tick_until_idle(h.0)?;
    emit(
        json!({"mode":"concurrent","phase":"maintain","maintain_ms":maintain_ms,"ticks":ticks,
        "stats":stats(h.0)?,"memory":memory()}),
    );
    phase("after", false, false)?;
    if damage_every.is_some() {
        // Caches never read since their damage are still damaged: a new
        // handle must not trust them either.
        drop(h);
        let h = Handle::open(path)?;
        let started = Instant::now();
        for &(_, mode, flags) in &GROUPS {
            round(h.0, &oracle, mode, flags)?;
        }
        let first_ms = ms(started);
        let (maintain_ms, ticks) = tick_until_idle(h.0)?;
        for &(_, mode, flags) in &GROUPS {
            round(h.0, &oracle, mode, flags)?;
        }
        emit(
            json!({"mode":"concurrent","phase":"reopen","first_round_ms":first_ms,
            "maintain_ms":maintain_ms,"ticks":ticks,"stats":stats(h.0)?}),
        );
    }
    Ok(())
}

/// Call `n` of the killed writer in round `seed`: whether it deletes, and
/// the documents it deletes or inserts again.
fn kill_op(seed: u64, n: u64) -> (bool, Vec<u64>) {
    let mut state = (seed << 32 | n).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut random = |below: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 16) % below
    };
    let remove = random(5) < 3;
    let count = match random(4) {
        0 => 1,
        1 if remove => 10_000,
        _ => 1 + random(1000),
    };
    // Half of the calls take neighbours, the others every 7th document.
    let step = if random(2) == 0 { 1 } else { 7 };
    let first = random(N as u64);
    let ids: BTreeSet<u64> = (0..count).map(|i| (first + i * step) % N as u64).collect();
    (remove, ids.into_iter().collect())
}

fn delete_kill_child(path: &Path, seed: u64, journal: &str) -> Result<()> {
    use std::io::Write;
    let mut corpus = corpus()?;
    let h = Handle::open(path)?;
    let mut journal = fs::File::create(journal)?;
    for n in 0.. {
        let (remove, ids) = kill_op(seed, n);
        if remove {
            journal.write_all(b"R")?;
            let status = unsafe { (abi().remove_batch)(h.0, ids.as_ptr(), ids.len() as u32) };
            check(h.0, status, "remove_batch")?;
        } else {
            let bytes = encode(&mut corpus, ids.iter().map(|&id| id as usize))?;
            journal.write_all(b"B")?;
            let mut applied = 0;
            let status = unsafe {
                (abi().upsert_batch)(h.0, bytes.as_ptr(), bytes.len() as u32, &mut applied)
            };
            check(h.0, status, "upsert_batch")?;
        }
        journal.write_all(b"A")?;
        let mut state = 0;
        check(h.0, unsafe { (abi().tick)(h.0, 50, &mut state) }, "tick")?;
    }
    Ok(())
}

fn listed(h: u64) -> Result<Vec<bool>> {
    let mut ids = vec![0u64; N];
    let mut n = 0;
    let status = unsafe { (abi().list)(h, ids.as_mut_ptr(), N as u32, &mut n) };
    check(h, status, "list")?;
    let mut present = vec![false; N];
    for &id in &ids[..n as usize] {
        present[id as usize] = true;
    }
    Ok(present)
}

/// Writes the original documents `ids` in batches.
fn insert(h: u64, corpus: &mut Corpus, ids: &[usize]) -> Result<()> {
    for batch in ids.chunks(BATCH) {
        let bytes = encode(corpus, batch.iter().copied())?;
        let mut applied = 0;
        let status =
            unsafe { (abi().upsert_batch)(h, bytes.as_ptr(), bytes.len() as u32, &mut applied) };
        check(h, status, "upsert_batch")?;
    }
    Ok(())
}

/// With `BENCH_KILL_REFILL` the parent writes the missing documents back
/// before every writer it starts on a maintained folder, so the folder stays
/// near its full size; without it, deletes leave a few thousand.
fn delete_kill(path: &Path, rounds: u64, journal: &str) -> Result<()> {
    let refill = env::var_os("BENCH_KILL_REFILL").is_some();
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    let mut present = vec![true; N];
    let mut random = 0x2545_F491_4F6C_DD1Du64;
    for seed in 1..=rounds {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        let _ = fs::remove_file(journal);
        let mut child = std::process::Command::new(env::current_exe()?)
            .arg("delete-kill-child")
            .arg(path)
            .args([&seed.to_string(), journal])
            .spawn()?;
        // Kill up to 66 ms after a delete began, past a random call count.
        let calls = 2 * (random % 30) as usize;
        let delay = Duration::from_micros(random >> 20 & 0xFFFF);
        let deadline = Instant::now() + Duration::from_secs(120);
        let started = loop {
            let seen = fs::read(journal).unwrap_or_default();
            if seen.len() > calls && seen.last() == Some(&b'R') {
                break true;
            }
            if Instant::now() >= deadline || child.try_wait()?.is_some() {
                break false;
            }
        };
        let until = Instant::now() + delay;
        while Instant::now() < until {
            std::hint::spin_loop();
        }
        let _ = child.kill();
        child.wait()?;
        if !started {
            return Err(format!("round {seed}: the writer stopped by itself").into());
        }
        let entries = fs::read(journal)?;
        let acked = entries.iter().filter(|&&b| b == b'A').count() as u64;
        let apply = |present: &mut [bool], n| {
            let (remove, ids) = kill_op(seed, n);
            for id in ids {
                present[id as usize] = !remove;
            }
            remove
        };
        for n in 0..acked {
            apply(&mut present, n);
        }
        let at = Instant::now();
        let h = Handle::open(path)?;
        let open_ms = ms(at);
        let now = listed(h.0)?;
        let mut in_flight = "none";
        if entries.last() != Some(&b'A') {
            let mut next = present.clone();
            let remove = apply(&mut next, acked);
            in_flight = match (next == present, remove, now == next) {
                (true, ..) => "no change",
                (_, true, true) => "delete whole",
                (_, true, false) => "delete absent",
                (_, false, true) => "insert whole",
                (_, false, false) => "insert absent",
            };
            if now == next {
                present = next;
            }
        }
        if now != present {
            let wrong = now.iter().zip(&present).filter(|(a, b)| a != b).count();
            return Err(
                format!("round {seed}, {acked} acknowledged: {wrong} documents wrong").into(),
            );
        }
        let live = Oracle {
            queries: oracle.queries.clone(),
            ids: oracle
                .ids
                .iter()
                .map(|mode| {
                    mode.iter()
                        .map(|ids| {
                            ids.iter()
                                .copied()
                                .filter(|&id| present[id as usize])
                                .collect()
                        })
                        .collect()
                })
                .collect(),
        };
        // Sum of ms per matching mode, in ID order and by mtime.
        let parts = |h: u64| -> Result<Vec<f64>> {
            let mut sums = Vec::new();
            for (mode, (_, flags)) in MODES.iter().enumerate() {
                for order in [0, ORDER_MTIME_DESC] {
                    sums.push(round(h, &live, mode, flags | order)?.0);
                }
            }
            Ok(sums)
        };
        let searches = |h: u64| -> Result<f64> { Ok(parts(h)?.iter().sum()) };
        let documents = present.iter().filter(|&&p| p).count();
        let killed_ms = searches(h.0)?;
        // Every third round the next writer opens what the kill left.
        let idle = if seed % 3 != 0 {
            let (maintain_ms, _) = tick_until_idle(h.0)?;
            let idle_parts = parts(h.0)?;
            let idle_ms: f64 = idle_parts.iter().sum();
            let repeat_ms = searches(h.0)?;
            drop(h);
            let h = Handle::open(path)?;
            if listed(h.0)? != present {
                return Err(format!("round {seed}: changed by maintenance and reopen").into());
            }
            let reopened_ms = searches(h.0)?;
            if refill {
                let missing: Vec<usize> = (0..N).filter(|&id| !present[id]).collect();
                insert(h.0, &mut corpus, &missing)?;
                present.fill(true);
            }
            json!({"maintain_ms":maintain_ms,"searches_ms":idle_ms,"parts_ms":idle_parts,
                "repeat_ms":repeat_ms,"reopened_ms":reopened_ms,"bytes":size(path)?,
                "files":fs::read_dir(path)?.count(),"stats":stats(h.0)?})
        } else {
            drop(h);
            json!(null)
        };
        emit(
            json!({"mode":"delete-kill","round":seed,"acknowledged":acked,"in_flight":in_flight,
            "documents":documents,"open_ms":open_ms,
            "searches_ms":killed_ms,"idle":idle}),
        );
    }
    // All documents back, for `verify`.
    let h = Handle::open(path)?;
    insert(h.0, &mut corpus, &(0..N).collect::<Vec<_>>())?;
    tick_until_idle(h.0)?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let path = Path::new(args.get(2).ok_or("usage: <mode> <slot> [args]")?);
    match args[1].as_str() {
        "seed" => seed(path),
        "verify" => verify(path),
        "open" => open(path),
        "idle" => idle(path),
        "matrix" => matrix(
            path,
            args.get(3).map_or(Ok(0), |a| a.parse())?,
            args.get(4).map_or(Ok(12), |a| a.parse())?,
        ),
        "filter" => filter(path, args.get(3).map_or(Ok(20), |a| a.parse())?),
        "large" => large(path, args.get(3).ok_or("large <i>")?.parse()?),
        "large-maintain" => large_maintain(path),
        "dirty" => dirty(path, args.get(3).ok_or("dirty <batches>")?.parse()?),
        "delete-kill" => delete_kill(
            path,
            args.get(3)
                .ok_or("delete-kill <rounds> <journal>")?
                .parse()?,
            args.get(4).ok_or("delete-kill <rounds> <journal>")?,
        ),
        "delete-kill-child" => delete_kill_child(
            path,
            args.get(3).ok_or("parent only")?.parse()?,
            args.get(4).ok_or("parent only")?,
        ),
        "damage-probe" => damage_probe(
            path,
            args.get(3).ok_or("damage-probe <mask> <files>")?.parse()?,
            args.get(4).ok_or("damage-probe <mask> <files>")?.parse()?,
        ),
        "versus" => versus(path),
        "check" => check_cost(path, args.get(3).map_or(Ok(8), |a| a.parse())?),
        "backup" => backup_cost(path, Path::new(args.get(3).ok_or("backup <copy>")?)),
        "concurrent" => concurrent(
            path,
            args.get(3)
                .ok_or("concurrent <readers> <seconds> <writer>")?
                .parse()?,
            args.get(4)
                .ok_or("concurrent <readers> <seconds> <writer>")?
                .parse()?,
            args.get(5)
                .ok_or("concurrent <readers> <seconds> <writer>")?,
        ),
        other => Err(format!("unknown mode {other}").into()),
    }
}
