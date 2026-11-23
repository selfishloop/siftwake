//! A build without `sorted-fields` meets SWSRT001 field caches written by a
//! build with it: it opens, writes, merges and reclaims without errors,
//! never reads them, and leaves the caches of live runs in place.
#![cfg(all(feature = "bounded-engine", not(feature = "sorted-fields")))]
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Guard, Key, Mutation, Query};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("siftwake-sort-compat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(id: &str, text: &str) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", id),
            title: String::new(),
            text: text.into(),
            fields: BTreeMap::from([("size".into(), serde_json::json!(id.len()))]),
            links: vec![],
        },
        guard: Guard::Any,
    }
}

fn total(db: &Database, text: &str) -> usize {
    let mut q = Query::new("shared");
    q.collection = Some("files".into());
    q.text = text.into();
    q.limit = 1000;
    db.search(&exact_count(&q)).unwrap().total.count()
}

fn runs(dir: &std::path::Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().to_str().map(str::to_owned))
        .filter(|n| n.starts_with("run-") && n.ends_with(".fdb"))
        .map(|n| n.trim_end_matches(".fdb").to_owned())
        .collect();
    found.sort();
    found
}

#[test]
fn field_caches_from_a_newer_build_are_left_alone_and_reclaimed_with_their_runs() {
    let t = Temp::new();
    {
        let mut db = Database::open(&t.0).unwrap();
        for round in 0..3 {
            db.commit(
                (0..40)
                    .map(|n| put(&format!("{round}-{n:03}"), "kartal zeytin"))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            db.flush().unwrap();
        }
    }
    // Stand-ins for caches a build with the feature wrote: not readable by
    // this build, which must never need them.
    let live = runs(&t.0);
    assert!(!live.is_empty());
    let mut caches = Vec::new();
    for stem in &live {
        let path = t.0.join(format!("{stem}.sort-0badf00d.idx"));
        fs::write(&path, b"SWSRT001 written by a newer build").unwrap();
        caches.push(path);
    }
    let mut db = Database::open(&t.0).unwrap();
    assert_eq!(total(&db, "kartal"), 120);
    db.commit(
        (0..10)
            .map(|n| put(&format!("x-{n}"), "kartal"))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    db.flush().unwrap();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    db.maintain_idle().unwrap();
    drop(db);
    let db = Database::open_with_options(
        &t.0,
        siftwake::Options {
            check: siftwake::Check::Strict,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    assert_eq!(total(&db, "kartal"), 130);
    db.check_integrity().unwrap();
    // A cache stays while its run is live and goes with the run.
    let now = runs(&t.0);
    for (stem, path) in live.iter().zip(&caches) {
        assert_eq!(path.exists(), now.contains(stem), "{stem}");
    }
}

/// Key order with an exact count: the checked full path.
fn exact_count(q: &siftwake::Query) -> siftwake::Query {
    let mut q = q.clone();
    q.count = siftwake::Count::Exact;
    q
}
