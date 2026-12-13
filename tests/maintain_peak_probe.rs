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
const MIB: usize = 1024 * 1024;
thread_local! { static IN_TRACE: Cell<bool> = const { Cell::new(false) }; }

fn note(size: usize) {
    if size >= 4 * MIB && TRACE.load(Ordering::Relaxed) {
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

fn text(bytes: usize, seed: u64) -> String {
    let mut s = String::with_capacity(bytes);
    let mut n = seed;
    while s.len() + 24 < bytes {
        n = n
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        s.push_str(["kartal", "zeytin", "limon", "pusula", "deniz"][(n >> 60) as usize % 5]);
        s.push_str(&format!("{} ", (n >> 40) % 5000));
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
    for batch in 0..4u64 {
        let docs: Vec<_> = (0..500)
            .map(|i| put(format!("s{batch}-{i}"), text(2000, batch * 1000 + i), i))
            .collect();
        db.commit(docs).unwrap();
    }
    for (i, mib) in [2usize, 8, 32].into_iter().enumerate() {
        let doc = put(
            format!("large{i}"),
            text(mib * MIB - 4096, 77 + i as u64),
            9,
        );
        phase(&format!("commit {mib} MiB"), || {
            db.commit(vec![doc]).unwrap()
        });
    }
    TRACE.store(std::env::var_os("PROBE_TRACE").is_some(), Ordering::Relaxed);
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
