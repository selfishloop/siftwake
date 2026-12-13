//! Heap peak of maintenance after large documents, measured with a counting
//! allocator in this test binary. Ignored by default; run with
//! `cargo test --release --test maintain_peak_probe -- --ignored --nocapture`.
//! With `PROBE_TRACE=1`, allocations of 4 MiB or more print a backtrace.
use siftwake::{Database, Document, Key, Mutation};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static TRACE: AtomicBool = AtomicBool::new(false);
/// Smallest traced allocation: `PROBE_TRACE_KIB`, 4 MiB by default. Read
/// once before tracing starts; the allocator itself must not allocate.
static TRACE_MIN: AtomicUsize = AtomicUsize::new(4 * MIB);
const MIB: usize = 1024 * 1024;
thread_local! { static IN_TRACE: Cell<bool> = const { Cell::new(false) }; }

fn note(size: usize) {
    if TRACE.load(Ordering::Relaxed) && size >= TRACE_MIN.load(Ordering::Relaxed) {
        IN_TRACE.with(|t| {
            if !t.get() {
                t.set(true);
                let bt = std::backtrace::Backtrace::force_capture();
                let text = bt.to_string();
                let frames: Vec<&str> = text
                    .lines()
                    .filter(|l| {
                        (l.contains("siftwake::") || l.contains("src\\") || l.contains("src/"))
                            && !l.contains("maintain_peak_probe")
                            && !l.contains("rustc")
                    })
                    .take(16)
                    .collect();
                eprintln!("ALLOC {} MiB\n{}", size / MIB, frames.join("\n"));
                t.set(false);
            }
        });
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
            note(layout.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, layout, new) };
        if !q.is_null() {
            if new > layout.size() {
                let live =
                    LIVE.fetch_add(new - layout.size(), Ordering::Relaxed) + new - layout.size();
                PEAK.fetch_max(live, Ordering::Relaxed);
                note(new);
            } else {
                LIVE.fetch_sub(layout.size() - new, Ordering::Relaxed);
            }
        }
        q
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Peak live heap above the live heap at the start, in MiB.
fn phase<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let base = LIVE.load(Ordering::Relaxed);
    PEAK.store(base, Ordering::Relaxed);
    let out = f();
    let peak = PEAK.load(Ordering::Relaxed);
    println!(
        "PHASE {name}: peak +{:.1} MiB (live after {:.1} MiB)",
        (peak - base) as f64 / MIB as f64,
        LIVE.load(Ordering::Relaxed) as f64 / MIB as f64
    );
    out
}

/// Text of `bytes` from five stems and `PROBE_WORDS` numeric suffixes (5000 by
/// default; real text has far more distinct words).
fn text(bytes: usize, seed: u64) -> String {
    let words: u64 = std::env::var("PROBE_WORDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5000);
    let mut s = String::with_capacity(bytes);
    let mut n = seed;
    while s.len() + 24 < bytes {
        n = n
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        s.push_str(["kartal", "zeytin", "limon", "pusula", "deniz"][(n >> 60) as usize % 5]);
        s.push_str(&format!("{} ", (n >> 24) % words));
    }
    while s.len() < bytes {
        s.push(' ');
    }
    s
}

fn put(id: String, text: String, mtime: u64) -> Mutation {
    let mut fields = BTreeMap::new();
    fields.insert("mtime".into(), serde_json::json!(mtime));
    Mutation::Put {
        document: Document {
            key: Key::new("frunner", "files", &id),
            title: String::new(),
            text,
            fields,
            links: Default::default(),
        },
        guard: siftwake::Guard::Any,
    }
}

#[test]
#[ignore]
fn maintain_peak_after_large_documents() {
    let dir = std::env::temp_dir().join(format!("siftwake-peak-probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut db = Database::open(&dir).unwrap();
    // `PROBE_BATCHES` x 500 small documents before the large ones (4 by default).
    let batches = std::env::var("PROBE_BATCHES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4u64);
    for batch in 0..batches {
        let docs: Vec<_> = (0..500)
            .map(|i| put(format!("s{batch}-{i}"), text(2000, batch * 1000 + i), i))
            .collect();
        db.commit(docs).unwrap();
    }
    if let Some(k) = std::env::var("PROBE_TRACE_KIB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        TRACE_MIN.store(k * 1024, Ordering::Relaxed);
    }
    TRACE.store(std::env::var_os("PROBE_TRACE").is_some(), Ordering::Relaxed);
    for (i, mib) in [2usize, 8, 32].into_iter().enumerate() {
        // The text stays alive through the commit, as a C ABI packet does:
        // the phase peak is the engine's whole cost, not net of a moved document.
        let body = text(mib * MIB - 4096, 77 + i as u64);
        let doc = siftwake::MutationRef::Put {
            document: siftwake::DocumentRef {
                key: Key::new("frunner", "files", &format!("large{i}")),
                title: "",
                text: &body,
                fields: [("mtime".to_string(), serde_json::json!(9))].into(),
                links: Vec::new(),
            },
            guard: siftwake::Guard::Any,
        };
        phase(&format!("commit {mib} MiB"), || {
            db.commit_borrowed([Ok(doc)]).unwrap()
        });
        drop(body);
    }
    phase("maintain_idle", || db.maintain_idle().unwrap());
    phase("wait_for_derived_indexes", || {
        db.wait_for_derived_indexes().unwrap()
    });
    phase("close", || drop(db));
    let db = phase("reopen", || Database::open(&dir).unwrap());
    drop(db);
    TRACE.store(false, Ordering::Relaxed);
    std::fs::remove_dir_all(&dir).unwrap();
}
