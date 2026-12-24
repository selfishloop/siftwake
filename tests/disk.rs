use serde_json::json;
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Error, Guard, Key, Mutation, Options, Query, Range};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "fdb-disk-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn index(&self) -> PathBuf {
        fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.extension().is_some_and(|s| s == "idx")
                    && !p
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .ends_with(".records04.idx")
                    && !p
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .ends_with(".seal.idx")
                    && !p
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .ends_with(".words.idx")
            })
            .max()
            .unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn doc(id: &str, text: &str) -> Document {
    Document {
        key: Key::new("shared", "reports", id),
        title: "Rapor".into(),
        text: text.into(),
        fields: BTreeMap::from([("day".into(), json!(5)), ("category".into(), json!("tech"))]),
        links: vec![Key::new("shared", "funds", "ABC")],
    }
}
fn put(d: Document) -> Mutation {
    Mutation::Put {
        document: d,
        guard: Guard::Any,
    }
}

/// A direct commit writes a run, a light one a log frame: no committed content
/// stays resident in memory.
#[test]
fn committed_content_is_not_resident() {
    for light in [false, true] {
        content_is_not_resident(light);
    }
}
fn content_is_not_resident(light: bool) {
    let temp = Temp::new();
    let options = Options {
        streamed_wal_layer: light,
        ..Options::default()
    };
    let mut db = Database::open_with_options(&temp.0, options).unwrap();
    db.commit(vec![put(doc("a", &"teknoloji ".repeat(100_000)))])
        .unwrap();
    let stats = db.stats().unwrap();
    assert_eq!(stats.delta_keys, usize::from(light));
    assert_eq!(stats.disk_posting_entries > 0, !light);
    assert_eq!(
        db.get(&doc("a", "").key)
            .unwrap()
            .unwrap()
            .document
            .text
            .len(),
        1_000_000
    );
    drop(db);
    let db = Database::open(&temp.0).unwrap();
    let mut q = Query::new("shared");
    q.text = "TEKNOLOJİ".into();
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 1);
}

#[test]
fn disk_delta_merge_masks_stale_results_and_preserves_page_order() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![
        put(doc("a", "eski teknoloji")),
        put(doc("c", "eski teknoloji")),
        put(doc("e", "eski teknoloji")),
    ])
    .unwrap();
    db.compact().unwrap();
    db.commit(vec![
        put(doc("b", "yeni teknoloji")),
        put(doc("c", "yeni altın")),
        Mutation::Delete {
            key: doc("e", "").key,
            guard: Guard::Version { version: 1 },
        },
    ])
    .unwrap();
    let mut q = Query::new("shared");
    q.text = "teknoloji".into();
    q.limit = 1;
    let page = db.search(&exact_count(&q)).unwrap();
    assert_eq!(page.total.count(), 2);
    assert_eq!(page.hits[0].key.id, "a");
    q.offset = 1;
    assert_eq!(db.search(&exact_count(&q)).unwrap().hits[0].key.id, "b");
    q.offset = usize::MAX;
    assert!(db.search(&exact_count(&q)).unwrap().hits.is_empty());
    drop(db);
    let mut db = Database::open(&temp.0).unwrap();
    q.offset = 0;
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 2);
    db.compact().unwrap();
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 2);
    assert!(db.get(&doc("e", "").key).unwrap().is_none());
}

#[test]
fn deleted_disk_fields_and_links_never_leak_through_old_postings() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put(doc("a", "eski"))]).unwrap();
    db.compact().unwrap();
    let mut replacement = doc("a", "yeni");
    replacement.fields.clear();
    replacement.links.clear();
    db.commit(vec![put(replacement)]).unwrap();
    let mut q = Query::new("shared");
    q.exact.insert("category".into(), json!("tech"));
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
    q.exact.clear();
    q.ranges.push(Range {
        field: "day".into(),
        min: 0,
        max: 10,
    });
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
    q.ranges.clear();
    q.linked_to = Some(Key::new("shared", "funds", "ABC"));
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
}

#[test]
fn missing_corrupt_and_wrong_generation_segments_rebuild_from_log() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put(doc("a", "teknoloji"))]).unwrap();
    db.compact().unwrap();
    drop(db);
    let target = temp.index();
    let good = fs::read(&target).unwrap();
    fs::remove_file(&target).unwrap();
    let db = Database::open(&temp.0).unwrap();
    assert!(db.get(&doc("a", "").key).unwrap().is_some());
    drop(db);
    for position in [0, 8, 27, 28, good.len() / 2, good.len() - 1] {
        let mut bad = good.clone();
        bad[position] ^= 1;
        fs::write(&target, bad).unwrap();
        let db = Database::open(&temp.0).unwrap();
        assert_eq!(
            db.get(&doc("a", "").key).unwrap().unwrap().document.text,
            "teknoloji"
        );
        drop(db);
    }
    let donor = Temp::new();
    let mut other = Database::open(&donor.0).unwrap();
    other
        .commit(vec![put(doc("other", "başka kaynak"))])
        .unwrap();
    other.flush().unwrap();
    drop(other);
    let old = fs::read(donor.index()).unwrap();
    fs::write(&target, old).unwrap();
    let db = Database::open(&temp.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 1);
}

#[test]
fn automatic_maintenance_preserves_guards_and_does_not_run_for_rejected_batch() {
    let temp = Temp::new();
    let options = Options::with_delta_limits(2, 16 * 1024 * 1024);
    let mut db = Database::open_with_options(&temp.0, options).unwrap();
    db.commit(vec![put(doc("a", "a")), put(doc("b", "b"))])
        .unwrap();
    let generation = db.stats().unwrap().generation;
    assert!(matches!(
        db.commit(vec![Mutation::Delete {
            key: doc("a", "").key,
            guard: Guard::Version { version: 9 }
        }]),
        Err(Error::Conflict(_))
    ));
    assert_eq!(db.stats().unwrap().generation, generation);
    assert_eq!(
        db.commit(vec![Mutation::Put {
            document: doc("a", "updated"),
            guard: Guard::Version { version: 1 }
        }])
        .unwrap(),
        2
    );
    assert!(db.stats().unwrap().generation > generation);
    assert_eq!(db.get(&doc("b", "").key).unwrap().unwrap().version, 1);
    let before = db.stats().unwrap().log_bytes;
    assert!(matches!(
        db.commit(vec![Mutation::Put {
            document: doc("b", "bad"),
            guard: Guard::Missing
        }]),
        Err(Error::Conflict(_))
    ));
    assert_eq!(db.stats().unwrap().log_bytes, before);
}

#[test]
fn numeric_groups_unicode_and_exact_filters_work_across_collections() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let mut mutations = vec![];
    for n in 0..20 {
        let mut d = doc(&format!("{n:02}"), "東京 ŞİRKETİN 🦀 teknoloji");
        d.key.collection = if n % 2 == 0 {
            "reports".into()
        } else {
            "posts".into()
        };
        d.fields.insert("day".into(), json!(n - 10));
        mutations.push(put(d));
    }
    db.commit(mutations).unwrap();
    db.compact().unwrap();
    let mut q = Query::new("shared");
    q.text = "東京 🦀 sirketin".into();
    q.exact.insert("category".into(), json!("tech"));
    q.ranges.push(Range {
        field: "day".into(),
        min: -3,
        max: 4,
    });
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 8);
    q.collection = Some("reports".into());
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 4);
    q.ranges[0].min = i64::MIN;
    q.ranges[0].max = i64::MAX;
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 10);
}

#[test]
fn runtime_document_corruption_is_reported_before_returning_payload() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put(doc("a", "hello"))]).unwrap();
    db.compact().unwrap();
    // Keep coverage of runtime corruption in legacy index payload copies.
    // Native default payloads now live only in the checked, leased source.
    {
        db.repack_index_cache(siftwake::IndexCacheLayout::JsonPayloadCopy)
            .unwrap();
        // A writer open before the index keeps it from denying writers: the
        // checks must still find what is written later.
        let _writer = fs::OpenOptions::new()
            .write(true)
            .open(temp.index())
            .unwrap();
        db = Database::open(&temp.0).unwrap();
    }
    let target = temp.index();
    let mut bytes = fs::read(&target).unwrap();
    bytes[30] ^= 1;
    fs::write(&target, bytes).unwrap();
    let got = db.get(&doc("a", "").key);
    assert!(matches!(got, Err(Error::Damaged(_))), "{got:?}");
    let mut text_query = Query::new("shared");
    text_query.text = "hello".into();
    // Searches leave the document out, also one that reads it only for the
    // page, without text verification.
    for query in [&text_query, &Query::new("shared")] {
        let page = db.search(&exact_count(query)).unwrap();
        assert_eq!((page.total.count(), page.damaged_skipped), (0, 1));
        assert_eq!(db.search_direct_slots(query).unwrap().total.count(), 0);
        assert_eq!(db.search_grouped_slots(query).unwrap().total.count(), 0);
    }
}

#[test]
fn postings_cross_block_boundaries_without_losing_page_entries() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let batch: Vec<_> = (0..2500)
        .map(|n| put(doc(&format!("{n:05}"), "ortak teknoloji")))
        .collect();
    for chunk in batch.chunks(1000) {
        db.commit(chunk.to_vec()).unwrap();
    }
    db.compact().unwrap();
    let mut q = Query::new("shared");
    q.text = "teknoloji".into();
    q.offset = 1020;
    q.limit = 10;
    let page = db.search(&exact_count(&q)).unwrap();
    assert_eq!(page.total.count(), 2500);
    assert_eq!(page.hits[0].key.id, "01020");
    assert_eq!(page.hits[9].key.id, "01029");
    q.offset = 2499;
    assert_eq!(db.search(&exact_count(&q)).unwrap().hits.len(), 1);
}

#[test]
fn v01_checkpoint_fixture_opens_without_rewriting_authoritative_bytes() {
    let temp = Temp::new();
    let original = include_bytes!("fixtures/v1/checkpoint.fdb");
    let log = temp.0.join("generation-0000000000000002.fdb");
    fs::write(&log, original).unwrap();
    fs::write(
        temp.0.join("generation-0000000000000002.ready"),
        include_bytes!("fixtures/v1/checkpoint.ready"),
    )
    .unwrap();
    let mut db = Database::open(&temp.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 4);
    assert_eq!(fs::read(&log).unwrap(), original);
    let mut q = Query::new("shared");
    q.text = "TEKNOLOJİ yatırımları".into();
    q.linked_to = Some(Key::new("shared", "funds", "ABC"));
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 2);
    {
        assert_eq!(
            db.search(&q).unwrap().hits,
            db.search(&exact_count(&q)).unwrap().hits
        );
        q.limit = 51;
        assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 2);
        assert_eq!(fs::read(&log).unwrap(), original);
    }
    assert_eq!(
        db.commit(vec![put(doc("new-v02", "yeni sürüm"))]).unwrap(),
        2
    );
    assert!(fs::read(&log).unwrap().starts_with(original));
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    // Once a published merge contains every version, this copied legacy
    // generation is obsolete and is removed, at the latest by the close. The
    // fixture is untouched.
    drop(db);
    assert!(!log.exists());
    assert_eq!(
        fs::read("tests/fixtures/v1/checkpoint.fdb").unwrap(),
        original
    );
    let db = Database::open(&temp.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 5);
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 2);
}

/// Each large commit is flushed to its own published run.
#[test]
fn killing_compaction_before_publication_preserves_acknowledged_data() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let temp = Temp::new();
    let mut child = Command::new(env!("CARGO_BIN_EXE_siftwake"))
        .arg(&temp.0)
        .arg("--stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = child.stdin.as_mut().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    // Two large commits: each becomes its own published run, under the
    // 256 KiB per-document limit, so the merge has real work to do.
    for round in 0..2 {
        let mutations: Vec<_> = (0..8)
            .map(|n| put(doc(&(round * 8 + n).to_string(), &"x".repeat(200_000))))
            .collect();
        for request in [
            json!({"op":"commit", "mutations":mutations}),
            json!({"op":"flush"}),
        ] {
            writeln!(input, "{request}").unwrap();
            input.flush().unwrap();
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&line).unwrap()["ok"],
                true
            );
        }
    }
    let files = |suffix: &str| -> std::collections::BTreeMap<String, Vec<u8>> {
        fs::read_dir(&temp.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_str().unwrap().ends_with(suffix))
            // An obsolete file can go between the listing and the read.
            .filter_map(|p| {
                let name = p.file_name().unwrap().to_str().unwrap().to_owned();
                Some((name, fs::read(&p).ok()?))
            })
            .collect()
    };
    // Two runs and the log: what the commits made obsolete is removed beside
    // them on Windows.
    let settling = Instant::now();
    while files(".fdb").len() > 3 || files(".ready").len() > 1 {
        assert!(settling.elapsed() < Duration::from_secs(5), "files left");
        std::thread::sleep(Duration::from_millis(1));
    }
    let published = files(".fdb");
    let ready = files(".ready");
    assert_eq!(
        published.keys().filter(|n| n.starts_with("run-")).count(),
        2
    );
    writeln!(input, "{{\"op\":\"compact\"}}").unwrap();
    input.flush().unwrap();
    // Kill as soon as the merge output appears, before it is published.
    let started = Instant::now();
    while files(".fdb").keys().all(|n| published.contains_key(n)) {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "compaction did not start"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(
        files(".ready").keys().collect::<Vec<_>>(),
        ready.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &published {
        assert_eq!(
            &fs::read(temp.0.join(name)).unwrap(),
            bytes,
            "{name} changed"
        );
    }
    let db = Database::open(&temp.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 16);
    assert_eq!(db.stats().unwrap().sequence, 2);
    for id in 0..16 {
        assert_eq!(
            db.get(&doc(&id.to_string(), "").key)
                .unwrap()
                .unwrap()
                .document
                .text
                .len(),
            200_000
        );
    }
}

/// Key order with an exact count: the checked full path.
fn exact_count(q: &siftwake::Query) -> siftwake::Query {
    let mut q = q.clone();
    q.count = siftwake::Count::Exact;
    q
}
