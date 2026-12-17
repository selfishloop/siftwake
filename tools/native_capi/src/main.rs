//! C ABI measurement at 50k: writes, maintenance, searches in every matching
//! mode and order, open and idle memory, all through the DLL's exports.
//!
//! `siftwake-native-capi-bench <mode> <slot> [args]`, modes: seed, verify,
//! open, idle, matrix <block> <samples>, large <i> (commit large document
//! i of 2/8/32 MiB), large-maintain (tick until idle), concurrent <readers>
//! <seconds> <stress|paced> (searches on reader threads, alone and while a
//! writer commits and ticks). Environment as the other bench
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
        atomic::{AtomicBool, Ordering},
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
type TickFn = unsafe extern "C" fn(u64, u32, *mut u32) -> i32;
type FlushFn = unsafe extern "C" fn(u64) -> i32;
type StatsFn = unsafe extern "C" fn(u64, *mut Stats) -> i32;
type ListFn = unsafe extern "C" fn(u64, *mut u64, u32, *mut u32) -> i32;
type DocStatFn = unsafe extern "C" fn(u64, u64, *mut i64, *mut u64) -> i32;
type ErrorFn = unsafe extern "C" fn(u64, *mut u8, u32, *mut u32) -> i32;
type VersionFn = unsafe extern "C" fn() -> u32;

struct Abi {
    open: OpenFn,
    close: CloseFn,
    upsert_batch: BatchFn,
    search: SearchFn,
    tick: TickFn,
    flush: FlushFn,
    stats_detailed: StatsFn,
    list: ListFn,
    doc_stat: DocStatFn,
    last_error: ErrorFn,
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

fn verify_answer(got: &Answer, all: &[u64], text: &str, flags: u32) -> Result<()> {
    if too_short(text, flags) {
        if got.status != SW_TERM_TOO_SHORT {
            return Err(format!("{text:?} flags {flags}: status {}", got.status).into());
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
    let orders = [("id", 0), ("mtime_desc", ORDER_MTIME_DESC)];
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
                        let at = Instant::now();
                        let got = search(h, text, flags);
                        let us = at.elapsed().as_micros().min(u32::MAX as u128) as u32;
                        if let Err(e) = verify_answer(&got, &oracle.ids[mode][q], text, flags) {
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
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut packets = Vec::new();
    for _ in 0..WRITE_PACKETS {
        let mut ids = BTreeSet::new();
        while ids.len() < WRITE_BATCH {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            ids.insert((x % N as u64) as usize);
        }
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
        packets.push(out);
    }
    Ok(packets)
}

#[derive(Default)]
struct Writes {
    commits_us: Vec<u32>,
    ticks_us: Vec<u32>,
    documents: usize,
    pending_ticks: usize,
}

/// Commits rewrite batches and ticks after each until `stop`: back to back
/// (`paced` false) or one batch per `PACE_MS`.
fn write_load(h: u64, packets: &[Vec<u8>], paced: bool, stop: &AtomicBool) -> Result<Writes> {
    let mut w = Writes::default();
    let started = Instant::now();
    let mut n = 0usize;
    while !stop.load(Ordering::Relaxed) {
        let bytes = &packets[n % packets.len()];
        let at = Instant::now();
        let mut applied = 0;
        let status =
            unsafe { (abi().upsert_batch)(h, bytes.as_ptr(), bytes.len() as u32, &mut applied) };
        check(h, status, "upsert_batch")?;
        w.commits_us.push(at.elapsed().as_micros() as u32);
        w.documents += applied as usize;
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
    Ok(w)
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

fn concurrent(path: &Path, readers: usize, seconds: u64, writer: &str) -> Result<()> {
    let paced = match writer {
        "stress" => false,
        "paced" => true,
        _ => return Err("writer is stress or paced".into()),
    };
    let mut corpus = corpus()?;
    let oracle = oracle(&mut corpus)?;
    let packets = rewrite_packets(&mut corpus)?;
    drop(corpus);
    start_memory_sampler();
    let h = Handle::open(path)?;
    // Warm-up: every group and query once.
    for &(_, mode, flags) in &GROUPS {
        round(h.0, &oracle, mode, flags)?;
    }
    let failure = Mutex::new(None);
    let phase = |name: &str, with_writer: bool| -> Result<()> {
        let stop = AtomicBool::new(false);
        reset_memory_sampler();
        let cpu = cpu_ms().unwrap();
        let started = Instant::now();
        let (threads, writes) = thread::scope(|scope| {
            let writes =
                with_writer.then(|| scope.spawn(|| write_load(h.0, &packets, paced, &stop)));
            let timer = scope.spawn(|| {
                while started.elapsed() < Duration::from_secs(seconds)
                    && !stop.load(Ordering::Relaxed)
                {
                    thread::sleep(Duration::from_millis(20));
                }
                stop.store(true, Ordering::Relaxed);
            });
            let threads = read_load(h.0, &oracle, readers, &stop, &failure);
            timer.join().unwrap();
            (threads, writes.map(|w| w.join().unwrap()))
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
                "commit":percentiles(w.commits_us),"tick":percentiles(w.ticks_us)});
        }
        line["stats"] = stats(h.0)?;
        emit(line);
        Ok(())
    };
    phase("idle", false)?;
    phase("writing", true)?;
    // Same runs, no writer: separates their state from contention.
    phase("dirty", false)?;
    let (maintain_ms, ticks) = tick_until_idle(h.0)?;
    emit(
        json!({"mode":"concurrent","phase":"maintain","maintain_ms":maintain_ms,"ticks":ticks,
        "stats":stats(h.0)?,"memory":memory()}),
    );
    phase("after", false)?;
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
        "large" => large(path, args.get(3).ok_or("large <i>")?.parse()?),
        "large-maintain" => large_maintain(path),
        "dirty" => dirty(path, args.get(3).ok_or("dirty <batches>")?.parse()?),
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
