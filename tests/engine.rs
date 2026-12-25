use serde_json::json;
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Error, Guard, Key, Mutation, Range};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "fdb-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn log(&self) -> PathBuf {
        fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|s| s == "fdb"))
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
        title: "Fon raporu".into(),
        text: text.into(),
        fields: BTreeMap::new(),
        links: vec![],
    }
}
fn put(document: Document) -> Mutation {
    Mutation::Put {
        document,
        guard: Guard::Any,
    }
}

#[test]
fn checked_page_preserves_global_order_visibility_filters_and_fallback_pages() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    let target = Key::new("shared", "targets", "one");
    // Small unit fixture; no benchmark corpus or persistent work slot changes.
    for batch in 0..3 {
        let mut mutations = Vec::new();
        for n in 0..8 {
            let id = n * 3 + batch;
            let mut d = doc(&format!("{id:03}"), "İSTANBUL needle 東京 🦀");
            d.key.collection = if id % 2 == 0 { "a" } else { "b" }.into();
            d.fields.insert("kind".into(), json!(id % 3));
            d.fields.insert("rank".into(), json!(id));
            d.fields
                .insert("nested".into(), json!([null, {"ok": true}]));
            d.links.push(target.clone());
            mutations.push(put(d));
        }
        db.commit(mutations).unwrap();
        db.flush().unwrap();
    }
    let mut changed = db
        .get(&Key::new("shared", "a", "000"))
        .unwrap()
        .unwrap()
        .document;
    changed.text = "new needle İstanbul".into();
    db.commit(vec![
        put(changed),
        Mutation::Delete {
            key: Key::new("shared", "b", "001"),
            guard: Guard::Any,
        },
        put(doc("delta", "needle İstanbul")),
    ])
    .unwrap();
    for text in ["needle", "needle istanbul", "zzzz", "nee", ""] {
        for filtered in [false, true] {
            let mut q = substring_query("shared");
            q.text = text.into();
            if filtered {
                q.exact.insert("kind".into(), json!(2));
                q.ranges.push(Range {
                    field: "rank".into(),
                    min: 2,
                    max: 20,
                });
                q.linked_to = Some(target.clone());
            }
            for (offset, limit) in [(0, 1), (0, 5), (0, 50), (0, 51), (1, 5), (5000, 5)] {
                q.offset = offset;
                q.limit = limit;
                let actual = db.search(&exact_count(&q)).unwrap();
                let reference = db.search_direct_slots(&q).unwrap();
                assert_eq!(
                    actual.total, reference.total,
                    "{text}/{filtered}/{offset}/{limit}"
                );
                assert_eq!(actual.sequence, reference.sequence);
                assert_eq!(
                    actual.hits, reference.hits,
                    "{text}/{filtered}/{offset}/{limit}"
                );
                for stored in actual.hits {
                    assert_eq!(db.get(&stored.key).unwrap(), stored.clone().into_stored());
                }
            }
        }
    }
}

#[test]
fn durable_batch_update_delete_compaction() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    assert_eq!(
        db.commit(vec![put(doc("1", "eski")), put(doc("2", "diğer"))])
            .unwrap(),
        1
    );
    db.commit(vec![
        put(doc("1", "yeni")),
        Mutation::Delete {
            key: doc("2", "").key,
            guard: Guard::Version { version: 1 },
        },
    ])
    .unwrap();
    db.compact().unwrap();
    drop(db);
    let mut db = Database::open(&tmp.0).unwrap();
    assert_eq!(
        db.get(&doc("1", "").key).unwrap().unwrap().document.text,
        "yeni"
    );
    assert!(db.get(&doc("2", "").key).unwrap().is_none());
    assert_eq!(db.commit(vec![put(doc("3", "son"))]).unwrap(), 3);
    drop(db);
    assert_eq!(
        Database::open(&tmp.0).unwrap().stats().unwrap().documents,
        2
    );
}

#[test]
fn guard_failure_is_atomic_and_does_not_write() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    db.commit(vec![put(doc("1", "a"))]).unwrap();
    let before = db.stats().unwrap().log_bytes;
    let result = db.commit(vec![
        put(doc("2", "b")),
        Mutation::Delete {
            key: doc("1", "").key,
            guard: Guard::Version { version: 999 },
        },
    ]);
    assert!(matches!(result, Err(Error::Conflict(_))));
    assert!(db.get(&doc("2", "").key).unwrap().is_none());
    assert_eq!(db.stats().unwrap().log_bytes, before);
    assert!(
        db.commit(vec![Mutation::Put {
            document: doc("1", ""),
            guard: Guard::Missing
        }])
        .is_err()
    );
}

#[test]
fn combined_indexes_turkish_pagination_and_scope() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    let target = Key::new("shared", "funds", "ABC");
    for id in 0..5 {
        let mut d = doc(&id.to_string(), "ŞİRKETİN teknoloji yatırımları");
        d.fields.insert("fund_code".into(), json!("ABC"));
        d.fields.insert("as_of".into(), json!(20261001 + id));
        d.links.push(target.clone());
        db.commit(vec![put(d)]).unwrap();
    }
    let mut private = doc("private", "şirketin teknoloji yatırımları");
    private.key.scope = "user:42".into();
    db.commit(vec![put(private)]).unwrap();
    let mut q = substring_query("shared");
    q.collection = Some("reports".into());
    q.text = "sirketin YATIRIM".into();
    q.exact.insert("fund_code".into(), json!("ABC"));
    q.ranges.push(Range {
        field: "as_of".into(),
        min: 20261002,
        max: 20261004,
    });
    q.linked_to = Some(target);
    q.limit = 2;
    let page = db.search(&exact_count(&q)).unwrap();
    assert_eq!(page.total.count(), 3);
    assert_eq!(page.hits.len(), 2);
    assert_eq!(page.hits[0].key.id, "1");
    q.offset = 2;
    assert_eq!(db.search(&exact_count(&q)).unwrap().hits[0].key.id, "3");
    q.offset = 0;
    q.text = "不存在".into();
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
    assert_eq!(
        db.search(&exact_count(&substring_query("user:42")))
            .unwrap()
            .total
            .count(),
        1
    );
    db.compact().unwrap();
    drop(db);
    let db = Database::open(&tmp.0).unwrap();
    q.text = "sirketin YATIRIM".into();
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 3);
    assert_eq!(db.search(&exact_count(&q)).unwrap().hits[0].key.id, "1");
    assert_eq!(
        db.search(&exact_count(&substring_query("user:42")))
            .unwrap()
            .total
            .count(),
        1
    );
}

#[test]
fn stale_postings_removed_and_short_unicode_terms_work() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    let mut d = doc("1", "東京 eski");
    d.fields.insert("day".into(), json!(1));
    d.links.push(Key::new("shared", "funds", "ABC"));
    db.commit(vec![put(d)]).unwrap();
    let mut q = substring_query("shared");
    q.text = "東京".into();
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 1);
    db.commit(vec![put(doc("1", "yeni"))]).unwrap();
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
    q.text.clear();
    q.exact.insert("day".into(), json!(1));
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
    q.exact.clear();
    q.linked_to = Some(Key::new("shared", "funds", "ABC"));
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
    q.linked_to = None;
    q.ranges.push(Range {
        field: "day".into(),
        min: 0,
        max: 2,
    });
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
}

#[test]
fn exclusive_lock_released_on_drop() {
    let tmp = Temp::new();
    let db = Database::open(&tmp.0).unwrap();
    assert!(matches!(Database::open(&tmp.0), Err(Error::Locked)));
    drop(db);
    assert!(Database::open(&tmp.0).is_ok());
}

#[test]
/// A torn WAL frame, as a crash mid-append leaves it, recovers the previous
/// commit. Small commits stay in the active WAL with the WAL layer on.
fn every_partial_transaction_cut_recovers_previous_commit() {
    let tmp = Temp::new();
    let mut db = Database::open_with_options(
        &tmp.0,
        siftwake::Options {
            streamed_wal_layer: true,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    db.commit(vec![put(doc("old", "kalıcı"))]).unwrap();
    let old_end = db.stats().unwrap().log_bytes as usize;
    db.commit(vec![put(doc("new1", "bir")), put(doc("new2", "iki"))])
        .unwrap();
    drop(db);
    let log = tmp.log();
    let bytes = fs::read(&log).unwrap();
    for cut in old_end..bytes.len() {
        fs::write(&log, &bytes[..cut]).unwrap();
        let db = Database::open(&tmp.0).unwrap();
        assert_eq!(db.stats().unwrap().documents, 1, "cut={cut}");
        assert!(db.get(&doc("old", "").key).unwrap().is_some());
        assert_eq!(db.stats().unwrap().log_bytes, old_end as u64);
    }
    fs::write(&log, &bytes).unwrap();
    assert_eq!(
        Database::open(&tmp.0).unwrap().stats().unwrap().documents,
        3
    );
}

#[test]
fn every_single_byte_corruption_in_committed_frame_is_rejected() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    let start = db.stats().unwrap().log_bytes as usize;
    db.commit(vec![put(doc("1", "test"))]).unwrap();
    drop(db);
    let log = tmp.log();
    let bytes = fs::read(&log).unwrap();
    for at in start..bytes.len() {
        let mut corrupt = bytes.clone();
        corrupt[at] ^= 1;
        fs::write(&log, &corrupt).unwrap();
        assert!(
            matches!(Database::open(&tmp.0), Err(Error::Corrupt(_))),
            "byte {at}"
        );
        assert_eq!(
            fs::read(&log).unwrap(),
            corrupt,
            "corruption must not be silently truncated"
        );
    }
}

#[test]
fn corrupt_latest_checkpoint_never_falls_back_to_stale_generation() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    db.commit(vec![put(doc("1", "v1"))]).unwrap();
    db.compact().unwrap();
    db.commit(vec![put(doc("2", "v2"))]).unwrap();
    drop(db);
    let latest = tmp.log();
    let mut bytes = fs::read(&latest).unwrap();
    bytes[40] ^= 1;
    fs::write(&latest, bytes).unwrap();
    assert!(matches!(Database::open(&tmp.0), Err(Error::Corrupt(_))));
}

#[test]
fn incomplete_unpublished_generation_is_ignored() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    db.commit(vec![put(doc("1", "a"))]).unwrap();
    drop(db);
    fs::write(tmp.0.join("generation-0000000000000002.fdb"), b"incomplete").unwrap();
    fs::write(
        tmp.0.join("generation-0000000000000002.pending"),
        b"partial marker",
    )
    .unwrap();
    let mut db = Database::open(&tmp.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 1);
    assert!(db.compact().unwrap().generation > 2);
}

#[test]
fn truncated_published_checkpoint_and_missing_marker_are_errors() {
    let tmp = Temp::new();
    let db = Database::open(&tmp.0).unwrap();
    drop(db);
    fs::write(tmp.log(), b"FDBLOG01").unwrap();
    assert!(Database::open(&tmp.0).is_err());
    fs::remove_file(tmp.0.join("generation-0000000000000001.ready")).unwrap();
    assert!(Database::open(&tmp.0).is_err());
}

#[test]
fn invalid_batch_and_cross_scope_reference_do_not_write() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    let before = db.stats().unwrap().log_bytes;
    assert!(
        db.commit(vec![put(doc("1", "a")), put(doc("1", "b"))])
            .is_err()
    );
    let mut d = doc("1", "a");
    d.links.push(Key::new("user:private", "funds", "ABC"));
    assert!(db.commit(vec![put(d)]).is_err());
    assert_eq!(db.stats().unwrap().log_bytes, before);
    let mut q = substring_query("shared");
    q.ranges.push(Range {
        field: "x".into(),
        min: 2,
        max: 1,
    });
    assert!(db.search(&exact_count(&q)).is_err());
}

#[test]
fn randomized_operations_match_reference_across_reopens() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    let mut reference = BTreeMap::new();
    let mut seed = 12345u64;
    for step in 0..240 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let id = ((seed >> 32) % 32).to_string();
        if seed.is_multiple_of(4) {
            db.commit(vec![Mutation::Delete {
                key: doc(&id, "").key,
                guard: Guard::Any,
            }])
            .unwrap();
            reference.remove(&id);
        } else {
            let text = if seed.is_multiple_of(2) {
                "yeşil teknoloji"
            } else {
                "altın yatırım"
            };
            db.commit(vec![put(doc(&id, text))]).unwrap();
            reference.insert(id, text.to_string());
        }
        if step % 40 == 0 {
            db.compact().unwrap();
            drop(db);
            db = Database::open(&tmp.0).unwrap();
        }
        for term in ["teknoloji", "yatırım", "al", "y", "şil"] {
            let mut q = substring_query("shared");
            q.text = term.into();
            let actual: Vec<_> = db
                .search(&exact_count(&q))
                .unwrap()
                .hits
                .iter()
                .map(|h| h.key.id.clone())
                .collect();
            let expected: Vec<_> = reference
                .iter()
                .filter(|(_, text)| text.contains(term))
                .map(|(id, _)| id.clone())
                .collect();
            assert_eq!(actual, expected, "step={step}, term={term}");
        }
    }
}

/// Zeros after the last frame are a write whose size reached the disk before
/// its bytes; it was never acknowledged. Anything else there is damage.
#[test]
fn a_zero_tail_is_a_torn_write_and_garbage_is_not() {
    for (tail, opens) in [
        (vec![0; 24], true),
        (vec![0; 4096], true),
        (vec![7; 24], false),
        (vec![7; 4096], false),
    ] {
        let tmp = Temp::new();
        drop(Database::open(&tmp.0).unwrap());
        let before = fs::read(tmp.log()).unwrap();
        OpenOptions::new()
            .append(true)
            .open(tmp.log())
            .unwrap()
            .write_all(&tail)
            .unwrap();
        let opened = Database::open(&tmp.0);
        if opens {
            drop(opened.unwrap());
            assert_eq!(fs::read(tmp.log()).unwrap(), before);
        } else {
            assert!(matches!(opened, Err(Error::Corrupt(_))));
        }
    }
}

/// A folder where only the creation of the database was cut short opens as a
/// new one; a source file without a publication stays an error.
#[test]
fn an_unfinished_creation_opens_and_a_lost_publication_does_not() {
    let empty = {
        let tmp = Temp::new();
        drop(Database::open(&tmp.0).unwrap());
        fs::read(tmp.log()).unwrap()
    };
    let log = "generation-0000000000000001.fdb";
    for bytes in [vec![], empty[..20].to_vec(), vec![0; 45], empty.clone()] {
        let tmp = Temp::new();
        fs::create_dir_all(&tmp.0).unwrap();
        fs::write(tmp.0.join(log), bytes).unwrap();
        fs::write(tmp.0.join("generation-0000000000000001.pending"), b"FDB").unwrap();
        drop(Database::open(&tmp.0).unwrap());
        drop(Database::open(&tmp.0).unwrap());
    }
    let mut longer = empty.clone();
    longer.push(0);
    let mut other = empty;
    other[30] ^= 0x55;
    for (name, bytes) in [
        (log, longer),
        (log, other),
        ("run-0000000000000001.fdb", vec![]),
    ] {
        let tmp = Temp::new();
        fs::create_dir_all(&tmp.0).unwrap();
        fs::write(tmp.0.join(name), bytes).unwrap();
        assert!(matches!(Database::open(&tmp.0), Err(Error::Corrupt(_))));
    }
}

#[test]
fn adapters_preserve_volume_hardlinks_and_fund_identity() {
    use siftwake::adapters::*;
    let a = file_entry("shared", "C", u64::MAX, 5, "a", "C:/a", 0).unwrap();
    let b = file_entry("shared", "D", u64::MAX, 5, "a", "D:/a", 0).unwrap();
    let c = file_entry("shared", "C", u64::MAX, 6, "a", "C:/b/a", 0).unwrap();
    assert_ne!(a.key, b.key);
    assert_ne!(a.key, c.key);
    let report = fundops_record(
        "shared",
        "kap_reports",
        "1",
        BTreeMap::from([("fund_code".into(), json!("ABC"))]),
        "rapor metni",
    )
    .unwrap();
    assert_eq!(report.links, vec![Key::new("shared", "funds", "ABC")]);
}

#[test]
fn acknowledged_commit_survives_process_kill() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let tmp = Temp::new();
    let mut child = Command::new(env!("CARGO_BIN_EXE_siftwake"))
        .arg(&tmp.0)
        .arg("--stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request =
        json!({"op":"commit", "mutations":[{"op":"put", "document":doc("1", "kalıcı içerik")}]});
    let input = child.stdin.as_mut().unwrap();
    writeln!(input, "{request}").unwrap();
    input.flush().unwrap();
    let mut response = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut response)
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&response).unwrap()["ok"],
        true
    );
    child.kill().unwrap();
    child.wait().unwrap();
    let db = Database::open(&tmp.0).unwrap();
    assert_eq!(
        db.get(&doc("1", "").key).unwrap().unwrap().document.text,
        "kalıcı içerik"
    );
}

#[test]
fn multi_frame_checkpoint_preserves_versions_and_can_accept_writes() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    let text = "abc ".repeat(250_000);
    for id in 0..10 {
        db.commit(vec![put(doc(&id.to_string(), &text))]).unwrap();
    }
    db.compact().unwrap();
    drop(db);
    let mut db = Database::open(&tmp.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 10);
    assert_eq!(db.get(&doc("0", "").key).unwrap().unwrap().version, 1);
    assert_eq!(db.commit(vec![put(doc("after", "yeni"))]).unwrap(), 11);
    drop(db);
    assert_eq!(
        Database::open(&tmp.0).unwrap().stats().unwrap().documents,
        11
    );
}

#[test]
fn empty_checkpoint_after_deleting_all_documents_reopens() {
    let tmp = Temp::new();
    let mut db = Database::open(&tmp.0).unwrap();
    db.commit(vec![put(doc("1", "x"))]).unwrap();
    db.commit(vec![Mutation::Delete {
        key: doc("1", "").key,
        guard: Guard::Any,
    }])
    .unwrap();
    db.compact().unwrap();
    drop(db);
    let mut db = Database::open(&tmp.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 0);
    assert_eq!(db.commit(vec![put(doc("2", "x"))]).unwrap(), 3);
}

/// Key order with an exact count: the checked full path.
fn exact_count(q: &siftwake::Query) -> siftwake::Query {
    let mut q = q.clone();
    q.count = siftwake::Count::Exact;
    q
}

/// These tests cover substring matching: queries match inside words.
fn substring_query(scope: &str) -> siftwake::Query {
    let mut q = siftwake::Query::new(scope);
    q.matching = siftwake::Match::Substring;
    q
}

/// `--format` reports a folder's storage format without opening it: an
/// empty folder is 0, a database is at most this release's format, and the
/// folder is not changed (the probe works beside an open handle).
#[test]
fn cli_format_probe_reads_without_opening() {
    use std::process::Command;
    let probe = |dir: &std::path::Path| -> (bool, serde_json::Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_siftwake"))
            .arg(dir)
            .arg("--format")
            .output()
            .unwrap();
        let value = serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
        (out.status.success(), value)
    };
    let tmp = Temp::new();
    let (ok, empty) = probe(&tmp.0);
    assert!(ok);
    assert_eq!(empty["result"]["format"], 0);
    assert_eq!(empty["result"]["too_new"], false);
    assert_eq!(empty["result"]["supported"], siftwake::FORMAT_VERSION);
    let mut db = Database::open(&tmp.0).unwrap();
    db.commit(vec![Mutation::Put {
        document: doc("1", "biçim yoklaması"),
        guard: Guard::Any,
    }])
    .unwrap();
    // Nothing is left to remove or to build afterwards.
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    let names = || {
        let mut n: Vec<_> = fs::read_dir(&tmp.0)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        n.sort();
        n
    };
    let before = names();
    // The database is still open in this process.
    let (ok, value) = probe(&tmp.0);
    assert!(ok, "{value}");
    let format = value["result"]["format"].as_u64().unwrap();
    assert!((1..=u64::from(siftwake::FORMAT_VERSION)).contains(&format));
    assert_eq!(u64::from(siftwake::storage_format(&tmp.0).unwrap()), format);
    assert_eq!(names(), before);
    drop(db);
    let (ok, _) = probe(&tmp.0.join("missing"));
    assert!(!ok, "a missing folder exits with an error");
}

/// An open that fails releases the directory at once, even while the host
/// starts processes: each holds copies of all handles until its `exec`.
#[cfg(unix)]
#[test]
fn a_failed_open_does_not_keep_the_directory_locked() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let tmp = Temp::new();
    drop(Database::open(&tmp.0).unwrap());
    let marker = std::fs::read_dir(&tmp.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "ready"))
        .unwrap();
    std::fs::write(marker, b"damaged").unwrap();
    let stop = AtomicBool::new(false);
    let locked = std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    std::process::Command::new("true").status().unwrap();
                }
            });
        }
        let locked = (0..3000)
            .filter(|_| matches!(Database::open(&tmp.0), Err(Error::Locked)))
            .count();
        stop.store(true, Ordering::Relaxed);
        locked
    });
    assert_eq!(locked, 0);
}
