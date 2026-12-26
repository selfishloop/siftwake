//! A process that may open few files reads a database that has many: every
//! search equals a model of the texts, also from a snapshot whose files were
//! merged away. One test: the limit is the whole process's.
#![cfg(unix)]
use siftwake::diag::DiagnosticMaintenance;
use siftwake::{Database, Document, Guard, Key, Mutation, Query, Sort};
use std::collections::BTreeMap;
use std::path::Path;

/// Each more than twice the next: commits merge none of them.
const RUNS: [usize; 11] = [4000, 1900, 900, 420, 200, 95, 45, 21, 10, 4, 1];
const AGAIN: usize = 150;
const LIMIT: u64 = 40;

fn text(id: usize, version: usize) -> String {
    format!(
        "ortak belge{} grup{} surum{version} {}",
        id,
        id % 7,
        "dolgu ".repeat(id % 30)
    )
}
fn put(id: usize, version: usize) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", &format!("{id:05}")),
            title: format!("baslik{}", id % 11),
            text: text(id, version),
            fields: BTreeMap::from([("mtime".into(), serde_json::json!(id as i64 % 13))]),
            links: vec![],
        },
        guard: Guard::Any,
    }
}
fn limit_open_files(most: u64) {
    #[repr(C)]
    struct Limit {
        now: u64,
        most: u64,
    }
    unsafe extern "C" {
        fn getrlimit(resource: i32, limit: *mut Limit) -> i32;
        fn setrlimit(resource: i32, limit: *const Limit) -> i32;
    }
    let files = if cfg!(target_os = "linux") { 7 } else { 8 };
    let mut limit = Limit { now: 0, most: 0 };
    unsafe {
        assert_eq!(getrlimit(files, &mut limit), 0);
        limit.now = most;
        assert_eq!(setrlimit(files, &limit), 0);
    }
}
fn open_files() -> Option<usize> {
    Some(std::fs::read_dir("/proc/self/fd").ok()?.count())
}
fn files(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

fn check(search: impl Fn(&Query) -> siftwake::Page, versions: &[usize]) {
    for sort in [Sort::Key, Sort::Relevance] {
        for (words, matches) in [
            ("grup3", (|id, _| id % 7 == 3) as fn(usize, usize) -> bool),
            ("rup3 ort", |id, _| id % 7 == 3),
            ("surum1", |_, version| version == 1),
            ("belge77", |id, _| id.to_string().starts_with("77")),
        ] {
            let query = Query {
                text: words.into(),
                limit: 200,
                matching: siftwake::Match::Substring,
                sort: sort.clone(),
                ..Query::new("shared")
            };
            let mut found: Vec<usize> = (search(&query).hits.iter())
                .map(|h| h.key.id.parse().unwrap())
                .collect();
            let want: Vec<usize> = (versions.iter().enumerate())
                .filter(|&(id, &version)| matches(id, version))
                .map(|(id, _)| id)
                .collect();
            if sort == Sort::Key {
                let first = &want[..want.len().min(200)];
                assert_eq!(found, first, "{words}");
            } else {
                assert_eq!(found.len(), want.len().min(200), "{words}");
                found.sort_unstable();
                found.dedup();
                assert_eq!(found.len(), want.len().min(200), "{words}");
                assert!(found.iter().all(|id| want.binary_search(id).is_ok()));
            }
        }
    }
}

#[test]
fn few_open_files_are_enough_for_many_runs() {
    let dir = std::env::temp_dir().join(format!("siftwake-open-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut versions: Vec<usize> = Vec::new();
    let mut db = Database::open(&dir).unwrap();
    for (run, size) in RUNS.into_iter().enumerate() {
        // Some of the runs before again: newer versions hide older ones.
        let again = if run > 0 { size / 10 } else { 0 };
        let mut batch = Vec::new();
        let end = versions.len();
        for id in (0..again).map(|n| end - 1 - n * 3) {
            versions[id] = 1;
            batch.push(put(id, 1));
        }
        for _ in again..size {
            batch.push(put(versions.len(), 0));
            versions.push(0);
        }
        db.commit(batch).unwrap();
        db.flush().unwrap();
    }
    drop(db);

    limit_open_files(LIMIT);
    let mut db = Database::open(&dir).unwrap();
    assert!(files(&dir) > LIMIT as usize, "{} files", files(&dir));
    let most = |when: &str| {
        if let Some(open) = open_files() {
            println!("{when}: {open} open files, {} in the folder", files(&dir));
            assert!(open <= 34, "{when}: {open} open files");
        }
    };
    most("opened");
    check(|q| db.search(q).unwrap(), &versions);
    most("searched");

    let snapshot = db.snapshot_reader().unwrap().acquire().unwrap();
    let old = versions.clone();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| check(|q| snapshot.search(q).unwrap(), &old));
        }
        // Merges, and caches for the runs they write, beside the readers.
        for version in &mut versions[..AGAIN] {
            *version = 1;
        }
        db.commit((0..AGAIN).map(|id| put(id, 1)).collect::<Vec<_>>())
            .unwrap();
        db.flush().unwrap();
        db.maintain_idle().unwrap();
        db.compact().unwrap();
        db.maintain_idle().unwrap();
    });
    check(|q| db.search(q).unwrap(), &versions);
    check(|q| snapshot.search(q).unwrap(), &old);
    most("merged");
    drop(snapshot);
    drop(db);

    let db = Database::open(&dir).unwrap();
    check(|q| db.search(q).unwrap(), &versions);
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}
