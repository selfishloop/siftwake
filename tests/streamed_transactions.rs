use serde_json::json;
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Error, Guard, Key, Mutation, Query, Range};
use std::{collections::BTreeMap, path::PathBuf};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "fdb-streamed-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn doc(id: usize) -> Document {
    Document {
        key: Key::new("şirket", "files", &format!("{id:05}")),
        title: "ŞİRKET 🦀".into(),
        text: format!("ortak teknoloji belge {id}"),
        fields: BTreeMap::from([("number".into(), json!(id))]),
        links: vec![Key::new("şirket", "links", "target")],
    }
}

#[test]
fn covered_grams_preserve_unicode_mixed_terms_visibility_and_numbered_pages() {
    let temp = Temp::new();
    let texts = [
        ("THE", "man 東京🦀 ababa"),
        ("İST", "man İstanbul ab"),
        ("none", "the aba xxx bab"),
        ("the", "woman 東京🦀"),
        ("th", "e man"),
        ("fields", "empty"),
    ];
    let mut expected: Vec<_> = texts
        .iter()
        .enumerate()
        .map(|(id, (title, text))| {
            let mut value = doc(id);
            value.title = (*title).into();
            value.text = (*text).into();
            value
                .fields
                .insert("unused_text".into(), json!("the 東京🦀"));
            siftwake::StoredDocument {
                document: value,
                version: 1,
            }
        })
        .collect();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(expected.iter().rev().map(|s| {
        Ok(Mutation::Put {
            document: s.document.clone(),
            guard: Guard::Missing,
        })
    }))
    .unwrap();
    fn check(db: &Database, rows: &[siftwake::StoredDocument]) {
        fn fold(text: &str) -> String {
            text.chars()
                .flat_map(|c| match c {
                    'I' | 'İ' | 'ı' => 'i'.to_lowercase(),
                    _ => c.to_lowercase(),
                })
                .collect()
        }
        for text in [
            "the",
            "MAN THE",
            "東京🦀",
            "İST",
            "the istanbul",
            "ab",
            "abab",
            "abc",
        ] {
            let terms: Vec<_> = text.split_whitespace().map(fold).collect();
            let hits: Vec<_> = rows
                .iter()
                .filter(|s| {
                    let body = fold(&format!("{}\n{}", s.document.title, s.document.text));
                    terms.iter().all(|t| body.contains(t))
                })
                .cloned()
                .collect();
            for offset in [0, 1, 3, 5000] {
                let mut query = substring_query("şirket");
                query.text = text.into();
                query.limit = 2;
                query.offset = offset;
                let page = db.search(&exact_count(&query)).unwrap();
                assert_eq!(page.total.count(), hits.len(), "{text} offset{offset}");
                assert_eq!(
                    page.hits,
                    hits.iter()
                        .skip(offset)
                        .take(2)
                        .cloned()
                        .collect::<Vec<_>>()
                );
            }
        }
    }
    check(&db, &expected);
    db.commit([Ok(Mutation::Delete {
        key: expected[0].document.key.clone(),
        guard: Guard::Version { version: 1 },
    })])
    .unwrap();
    expected.remove(0);
    expected[0].document.text = "the man 東京🦀".into();
    db.commit([Ok(Mutation::Put {
        document: expected[0].document.clone(),
        guard: Guard::Version { version: 1 },
    })])
    .unwrap();
    expected[0].version = 3;
    check(&db, &expected);
    drop(db);
    check(&Database::open(&temp.0).unwrap(), &expected);
}

#[test]
fn short_coverage_and_isolated_short_fallback_match_independent_oracle() {
    let temp = Temp::new();
    let mut rows: Vec<_> = (0..4)
        .map(|id| {
            let mut document = doc(id);
            document.title = if id == 0 { "THE 東京🦀" } else { "prefix" }.into();
            document.text = if id == 0 {
                "rare quixote"
            } else {
                "the 東京🦀 xyz"
            }
            .into();
            if id == 3 {
                document.key.collection = "other".into();
            }
            document.fields.insert("excluded".into(), json!("zx"));
            siftwake::StoredDocument {
                document,
                version: 1,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.document.key.cmp(&b.document.key));
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(rows.iter().rev().map(|row| {
        Ok(Mutation::Put {
            document: row.document.clone(),
            guard: Guard::Missing,
        })
    }))
    .unwrap();
    fn check(db: &Database, rows: &[siftwake::StoredDocument]) {
        for text in [
            "HE",
            "th",
            "京🦀",
            "he xyz",
            "he quixote",
            "zx",
            "he zx",
            "h",
            "abab",
        ] {
            let terms: Vec<_> = text.split_whitespace().map(str::to_lowercase).collect();
            for scope in ["şirket", "missing"] {
                for collection in [None, Some("files"), Some("other")] {
                    let expected: Vec<_> = rows
                        .iter()
                        .filter(|row| {
                            let d = &row.document;
                            d.key.scope == scope
                                && collection.is_none_or(|c| d.key.collection == c)
                                && terms.iter().all(|t| {
                                    d.title.to_lowercase().contains(t)
                                        || d.text.to_lowercase().contains(t)
                                })
                        })
                        .cloned()
                        .collect();
                    for offset in [0, 1, 5000] {
                        let mut q = substring_query(scope);
                        q.text = text.into();
                        q.collection = collection.map(str::to_owned);
                        q.offset = offset;
                        q.limit = 2;
                        let page = db.search(&exact_count(&q)).unwrap();
                        assert_eq!(
                            page.total.count(),
                            expected.len(),
                            "{text}/{scope}/{collection:?}"
                        );
                        assert_eq!(
                            page.hits,
                            expected
                                .iter()
                                .skip(offset)
                                .take(2)
                                .cloned()
                                .collect::<Vec<_>>()
                        );
                    }
                }
            }
        }
    }
    check(&db, &rows);
    // Isolated 'he' still matches, although no containing trigram proves it.
    rows[1].document.text = "he 東京🦀 isolated".into();
    db.commit([Ok(Mutation::Put {
        document: rows[1].document.clone(),
        guard: Guard::Version { version: 1 },
    })])
    .unwrap();
    rows[1].version = 2;
    check(&db, &rows);
    db.commit([Ok(Mutation::Delete {
        key: rows[0].document.key.clone(),
        guard: Guard::Version { version: 1 },
    })])
    .unwrap();
    rows.remove(0);
    check(&db, &rows);
    drop(db);
    check(&Database::open(&temp.0).unwrap(), &rows);
}

#[test]
fn covered_query_never_accepts_corrupt_source_with_valid_index_cache() {
    use std::io::{Read, Seek, SeekFrom, Write};
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let mut value = doc(0);
    value.text = "the man".into();
    db.commit([Ok(Mutation::Put {
        document: value,
        guard: Guard::Missing,
    })])
    .unwrap();
    db.flush().unwrap();
    drop(db);
    let mut sources: Vec<_> = std::fs::read_dir(&temp.0)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "fdb")
                && p.file_name().unwrap().to_string_lossy().starts_with("run-")
        })
        .collect();
    // Explicit flush publishes one run; generation WALs are not that source.
    assert_eq!(sources.len(), 1);
    let source = sources.pop().unwrap();
    let indexes: Vec<_> = std::fs::read_dir(&temp.0)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "idx"))
        .map(|p| {
            let bytes = std::fs::read(&p).unwrap();
            (p, bytes)
        })
        .collect();
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(source)
        .unwrap();
    file.seek(SeekFrom::Start(32)).unwrap();
    let mut byte = [0];
    file.read_exact(&mut byte).unwrap();
    byte[0] ^= 1;
    file.seek(SeekFrom::Start(32)).unwrap();
    file.write_all(&byte).unwrap();
    file.sync_all().unwrap();
    drop(file);
    let mut query = substring_query("şirket");
    query.text = "the man".into();
    assert!(Database::open(&temp.0).is_err());
    // Each reader owns the DB lock in turn; a lock error is not corruption proof.
    for check in [siftwake::Check::Sealed, siftwake::Check::Strict] {
        let opened = Database::open_with_options(
            &temp.0,
            siftwake::Options {
                check,
                ..siftwake::Options::default()
            },
        );
        match opened {
            Ok(db) => {
                for text in ["the man", "he"] {
                    query.text = text.into();
                    assert!(matches!(
                        db.search(&exact_count(&query)),
                        Err(Error::Corrupt(_))
                    ));
                    assert!(matches!(db.search(&query), Err(Error::Corrupt(_))));
                    assert!(matches!(
                        db.search_cancellable(&exact_count(&query), &siftwake::CancelToken::new()),
                        Err(Error::Corrupt(_))
                    ));
                }
            }
            Err(error) => assert!(matches!(error, Error::Corrupt(_))),
        }
    }
    for (path, bytes) in indexes {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn covered_queries_reject_source_or_index_changed_after_successful_warm_search() {
    use std::io::{Seek, SeekFrom, Write};
    for extension in ["fdb", "idx"] {
        let temp = Temp::new();
        let mut db = Database::open(&temp.0).unwrap();
        let mut value = doc(0);
        value.text = "the man".into();
        db.commit([Ok(Mutation::Put {
            document: value,
            guard: Guard::Missing,
        })])
        .unwrap();
        db.flush().unwrap();
        let mut query = substring_query("şirket");
        query.text = "the".into();
        assert_eq!(db.search(&exact_count(&query)).unwrap().total.count(), 1);
        let source = std::fs::read_dir(&temp.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|p| {
                p.extension().is_some_and(|e| e == extension)
                    && p.file_name().unwrap().to_string_lossy().starts_with("run-")
            })
            .unwrap();
        #[cfg(windows)]
        if extension == "fdb" {
            assert!(
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&source)
                    .is_err()
            );
            assert_eq!(db.search(&exact_count(&query)).unwrap().total.count(), 1);
            drop(db);
            let mut bytes = std::fs::read(&source).unwrap();
            bytes[32] ^= 0x40;
            std::fs::write(&source, bytes).unwrap();
            // A valid index/address cache must not hide offline corruption.
            assert!(matches!(Database::open(&temp.0), Err(Error::Corrupt(_))));
            continue;
        }
        #[cfg(windows)]
        assert!(
            std::fs::OpenOptions::new()
                .write(true)
                .open(&source)
                .is_err()
        );
        drop(db);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap();
        file.seek(SeekFrom::Start(32)).unwrap();
        file.write_all(&[0xff]).unwrap();
        file.sync_all().unwrap();
        drop(file);
        // A strict open checks every index block: the derived index is either
        // reported or rebuilt from the source, never trusted as it is.
        match Database::open_with_options(
            &temp.0,
            siftwake::Options {
                check: siftwake::Check::Strict,
                ..siftwake::Options::default()
            },
        ) {
            Err(Error::Corrupt(_)) => {}
            Err(e) => panic!("{extension}: {e}"),
            Ok(db) => {
                for (text, total) in [("the", 1), ("xyz", 0), ("he", 1)] {
                    query.text = text.into();
                    assert_eq!(
                        db.search(&exact_count(&query)).unwrap().total.count(),
                        total,
                        "{extension}/{text}"
                    );
                }
            }
        }
    }
}
#[cfg(windows)]
#[test]
fn immutable_source_lease_blocks_mutation_and_keeps_wal_writable() {
    let temp = Temp::new();
    let parent = temp.0.join("nested");
    let dir = parent.join("db");
    let mut db = Database::open(&dir).unwrap();
    db.commit([Ok(Mutation::Put {
        document: doc(0),
        guard: Guard::Missing,
    })])
    .unwrap();
    db.flush().unwrap();
    let source = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|p| {
            p.extension().is_some_and(|e| e == "fdb")
                && p.file_name().unwrap().to_string_lossy().starts_with("run-")
        })
        .unwrap();
    let original = std::fs::read(&source).unwrap();
    assert!(std::fs::File::open(&source).is_ok());
    assert!(
        std::fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .is_err()
    );
    assert!(
        std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&source)
            .is_err()
    );
    assert!(std::fs::remove_file(&source).is_err());
    assert!(std::fs::rename(&source, source.with_extension("moved")).is_err());
    assert!(std::fs::rename(&dir, parent.join("moved")).is_err());
    assert!(std::fs::rename(&parent, temp.0.join("moved")).is_err());
    // Active WAL remains writable while immutable runs are protected.
    db.commit(vec![Mutation::Put {
        document: doc(1),
        guard: Guard::Missing,
    }])
    .unwrap();
    assert_eq!(db.get(&doc(1).key).unwrap().unwrap().version, 2);
    assert_eq!(std::fs::read(&source).unwrap(), original);
    drop(db);
    let writer = std::fs::OpenOptions::new()
        .write(true)
        .open(&source)
        .unwrap();
    // An existing writer cannot be grandfathered into a trusted source lease.
    assert!(matches!(Database::open(&dir), Err(Error::Io(_))));
    drop(writer);
    assert_eq!(Database::open(&dir).unwrap().stats().unwrap().documents, 2);
}
#[test]
fn atomic_streamed_input_filters_delete_update_reopen_and_normal_interop() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    assert_eq!(
        db.commit((0..180).rev().map(|id| Ok(Mutation::Put {
            document: doc(id),
            guard: Guard::Missing
        })))
        .unwrap(),
        1
    );
    assert_eq!(db.stats().unwrap().delta_keys, 0);
    for id in [0, 127, 179] {
        let s = db.get(&doc(id).key).unwrap().unwrap();
        assert_eq!(s.document, doc(id));
        assert_eq!(s.version, 1);
    }
    let mut q = substring_query("şirket");
    q.text = "sirket teknoloji".into();
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 180);
    q.exact.insert("number".into(), json!(127));
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 1);
    q.exact.clear();
    q.ranges.push(Range {
        field: "number".into(),
        min: 126,
        max: 129,
    });
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 4);
    q.ranges.clear();
    q.linked_to = Some(Key::new("şirket", "links", "target"));
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 180);
    let wal_before = db.stats().unwrap().log_bytes;
    let duplicate = db.commit([
        Ok(Mutation::Put {
            document: doc(999),
            guard: Guard::Missing,
        }),
        Ok(Mutation::Put {
            document: doc(999),
            guard: Guard::Missing,
        }),
    ]);
    assert!(matches!(duplicate, Err(Error::Invalid(_))));
    let rejected = db.commit([
        Ok(Mutation::Put {
            document: doc(999),
            guard: Guard::Missing,
        }),
        Err(Error::Invalid("input failed".into())),
    ]);
    assert!(rejected.is_err());
    let conflict = db.commit([Ok(Mutation::Delete {
        key: doc(0).key,
        guard: Guard::Version { version: 77 },
    })]);
    assert!(matches!(conflict, Err(Error::Conflict(_))));
    assert_eq!(db.stats().unwrap().log_bytes, wal_before);
    assert!(db.get(&doc(999).key).unwrap().is_none());
    db.commit(vec![Mutation::Put {
        document: doc(180),
        guard: Guard::Missing,
    }])
    .unwrap();
    let mut changed = doc(1);
    changed.text = "değişmiş İstanbul".into();
    assert_eq!(
        db.commit([
            Ok(Mutation::Delete {
                key: doc(0).key,
                guard: Guard::Version { version: 1 }
            }),
            Ok(Mutation::Put {
                document: changed.clone(),
                guard: Guard::Version { version: 1 }
            })
        ])
        .unwrap(),
        3
    );
    db.wait_for_compaction().unwrap();
    db.check_integrity().unwrap();
    drop(db);
    let db = Database::open(&temp.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 180);
    assert!(db.get(&doc(0).key).unwrap().is_none());
    assert_eq!(db.get(&doc(1).key).unwrap().unwrap().document, changed);
    assert_eq!(db.get(&doc(1).key).unwrap().unwrap().version, 3);
    assert_eq!(db.get(&doc(180).key).unwrap().unwrap().version, 2);
    assert!(!std::fs::read_dir(&temp.0).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("input-")
    }));
}

#[test]
#[ignore = "subprocess helper for streamed_process_kill"]
fn streamed_child() {
    use std::io::Write;
    let Some(path) = std::env::var_os("FDB_STREAMED_CHILD_DIR") else {
        return;
    };
    let mode = std::env::var("FDB_STREAMED_CHILD_MODE").unwrap();
    let mut db = Database::open(path).unwrap();
    db.commit((0..500).map(|id| {
        if id == 499 {
            println!("INTAKE_COMPLETE");
            std::io::stdout().flush().unwrap();
            if mode == "intake" {
                loop {
                    std::thread::park();
                }
            }
        }
        let mut d = doc(id);
        d.text = "şirket teknoloji örnek ".repeat(500);
        Ok(Mutation::Put {
            document: d,
            guard: Guard::Missing,
        })
    }))
    .unwrap();
    println!("STREAMED_ACK");
    std::io::stdout().flush().unwrap();
    loop {
        std::thread::park();
    }
}

#[test]
fn streamed_process_kill_before_ack_during_publication_and_after_ack() {
    use std::{
        io::{BufRead, BufReader, Read, Seek, SeekFrom},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    for mode in ["intake", "source", "acked"] {
        let temp = Temp::new();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "streamed_child", "--nocapture"])
            .env("FDB_STREAMED_CHILD_DIR", &temp.0)
            .env("FDB_STREAMED_CHILD_MODE", mode)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = send.send(line);
            }
        });
        let wanted = if mode == "acked" {
            "STREAMED_ACK"
        } else {
            "INTAKE_COMPLETE"
        };
        loop {
            match receive.recv_timeout(Duration::from_secs(20)) {
                Ok(line) if line.contains(wanted) => break,
                Ok(_) => {}
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("child marker: {e}");
                }
            }
        }
        // The commit writes no WAL frame: killed once its run source has a
        // complete frame, the commit is in only if its manifest was published.
        let wals = || -> Vec<(std::ffi::OsString, u64)> {
            let mut wals: Vec<_> = std::fs::read_dir(&temp.0)
                .unwrap()
                .map(|e| e.unwrap())
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    name.starts_with("generation-") && name.ends_with(".fdb")
                })
                .map(|e| (e.file_name(), e.metadata().unwrap().len()))
                .collect();
            wals.sort();
            wals
        };
        let before = wals();
        assert!(!before.is_empty());
        if mode == "source" {
            let start = Instant::now();
            'wait: loop {
                for entry in std::fs::read_dir(&temp.0).unwrap() {
                    let path = entry.unwrap().path();
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    if !(name.starts_with("run-") && name.ends_with(".fdb")) {
                        continue;
                    }
                    let Ok(mut file) = std::fs::File::open(&path) else {
                        continue;
                    };
                    let mut footer = [0; 8];
                    if file.metadata().unwrap().len() > 45
                        && file.seek(SeekFrom::End(-8)).is_ok()
                        && file.read_exact(&mut footer).is_ok()
                        && &footer == b"FDBDONE1"
                    {
                        break 'wait;
                    }
                }
                assert!(start.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        child.kill().unwrap();
        child.wait().unwrap();
        reader.join().unwrap();
        if mode != "acked" {
            // A new active WAL may be created before publication; the
            // existing ones got no frame.
            let after = wals();
            assert!(
                before.iter().all(|wal| after.contains(wal)),
                "{before:?} {after:?}"
            );
        }
        let db = Database::open(&temp.0).unwrap();
        let documents = db.stats().unwrap().documents;
        match mode {
            "intake" => assert_eq!(documents, 0),
            "source" => assert!(documents == 0 || documents == 500, "{documents}"),
            _ => assert_eq!(documents, 500),
        }
        let absent = documents == 0;
        for id in [0, 249, 499] {
            let result = db.get(&doc(id).key).unwrap();
            if absent {
                assert!(result.is_none());
            } else {
                let stored = result.unwrap();
                assert_eq!(stored.version, 1);
                assert_eq!(stored.document.text, "şirket teknoloji örnek ".repeat(500));
            }
        }
        let mut q = substring_query("şirket");
        q.text = "teknoloji örnek".into();
        let exact = db.search(&exact_count(&q)).unwrap();
        assert_eq!(db.search(&q).unwrap().hits, exact.hits);
        assert_eq!(
            db.search_cancellable(&q, &siftwake::CancelToken::new())
                .unwrap()
                .hits,
            exact.hits
        );
        assert_eq!(exact.total.count(), documents);
        for e in [
            siftwake::SearchExecution::default(),
            siftwake::SearchExecution {
                verification_workers: 4,
                coalesce_gap_bytes: 8192,
                reuse_validated_source_crc: true,
            },
        ] {
            let capped = db.search_first_with_execution(&q, e).unwrap();
            assert_eq!(capped.hits, exact.hits);
            assert_eq!(capped.sequence, exact.sequence);
        }
        db.check_integrity().unwrap();
    }
}

#[test]
#[ignore = "subprocess helper for mixed_writer_workspace_admission_does_not_deadlock"]
fn concurrent_streamed_child() {
    use std::io::Write;
    let Some(root) = std::env::var_os("FDB_STREAMED_CONCURRENT_DIR") else {
        return;
    };
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
    let handles: Vec<_> = (0..3)
        .map(|worker| {
            let path = PathBuf::from(&root).join(worker.to_string());
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut db = Database::open(path).unwrap();
                barrier.wait();
                for _ in 0..3 {
                    let changes = (0..100).map(|id| Mutation::Put {
                        document: doc(id),
                        guard: Guard::Any,
                    });
                    if worker == 0 {
                        db.commit(changes.collect::<Vec<_>>()).unwrap();
                        db.flush().unwrap();
                    } else {
                        db.commit(changes.map(Ok)).unwrap();
                    }
                }
                db.wait_for_compaction().unwrap();
                db.check_integrity().unwrap();
                assert_eq!(db.stats().unwrap().documents, 100);
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    println!("CONCURRENT_DONE");
    std::io::stdout().flush().unwrap();
}

#[test]
fn mixed_writer_workspace_admission_does_not_deadlock() {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        time::Duration,
    };
    let temp = Temp::new();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "concurrent_streamed_child",
            "--nocapture",
        ])
        .env("FDB_STREAMED_CONCURRENT_DIR", &temp.0)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = send.send(line);
        }
    });
    loop {
        match receive.recv_timeout(Duration::from_secs(25)) {
            Ok(line) if line.contains("CONCURRENT_DONE") => break,
            Ok(_) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("workspace admission hung: {e}");
            }
        }
    }
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
    for worker in 0..3 {
        let db = Database::open(temp.0.join(worker.to_string())).unwrap();
        assert_eq!(db.stats().unwrap().documents, 100);
        assert_eq!(db.get(&doc(99).key).unwrap().unwrap().version, 3);
    }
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

/// 10,000 documents of 1 KB with fields, a link and words of their own are one
/// commit: the index estimate limit once stopped them near 8,000. One over the
/// limit is refused and leaves nothing behind.
#[test]
fn a_commit_takes_ten_thousand_documents_with_fields_and_links() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let put = |n: usize, field: usize| {
        let mut fields = BTreeMap::new();
        fields.insert("path".into(), format!("{n:0field$}").into());
        fields.insert("size".into(), (n as i64).into());
        Mutation::Put {
            document: Document {
                key: Key::new("shared", "files", &format!("{n:05}")),
                title: format!("title{n}"),
                text: format!("own{n} {}", "common words here ".repeat(55)),
                fields,
                links: vec![Key::new("shared", "files", &format!("{:05}", n / 2))],
            },
            guard: Guard::Any,
        }
    };
    db.commit((0..10_000).map(|n| put(n, 24)).collect::<Vec<_>>())
        .unwrap();
    let before = db.stats().unwrap();
    assert_eq!(before.documents, 10_000);
    // Field values of 4 KB are kept whole in the index: over 24 MiB.
    let error = db
        .commit((10_000..20_000).map(|n| put(n, 4096)).collect::<Vec<_>>())
        .unwrap_err();
    assert!(
        error.to_string().contains("commit index estimate"),
        "{error}"
    );
    let after = db.stats().unwrap();
    assert_eq!(
        (after.documents, after.sequence),
        (before.documents, before.sequence)
    );
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 10_000);
    for n in [0, 7_999, 9_999] {
        let found = db.search(&Query {
            text: format!("own{n}"),
            matching: siftwake::Match::Word,
            ..Query::new("shared")
        });
        assert_eq!(found.unwrap().hits.len(), 1);
    }
}

/// One commit takes the documented 10,000 mutations with ordinary keys. The
/// key allowance counts key string bytes (1 MiB), so only long keys reach it.
#[test]
fn a_commit_takes_ten_thousand_mutations_and_bounds_key_bytes() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let small = |n: usize| Document {
        key: Key::new("shared", "files", &format!("{n:05}")),
        title: String::new(),
        text: "x".into(),
        fields: BTreeMap::new(),
        links: vec![],
    };
    let puts = |range: std::ops::Range<usize>| {
        range
            .map(|n| Mutation::Put {
                document: small(n),
                guard: Guard::Any,
            })
            .collect::<Vec<_>>()
    };
    db.commit(puts(0..10_000)).unwrap();
    assert_eq!(db.stats().unwrap().documents, 10_000);
    assert!(matches!(
        db.commit(puts(10_000..20_001)),
        Err(Error::Invalid(_))
    ));
    // 1,100 keys of 1,000 id bytes are over the 1 MiB key allowance.
    let long = (0..1_100)
        .map(|n| {
            let mut d = small(n);
            d.key.id = format!("{n:04}{}", "k".repeat(996));
            Mutation::Put {
                document: d,
                guard: Guard::Any,
            }
        })
        .collect::<Vec<_>>();
    let before = db.stats().unwrap();
    assert!(matches!(db.commit(long), Err(Error::Invalid(_))));
    let after = db.stats().unwrap();
    assert_eq!(
        (after.documents, after.sequence, after.log_bytes),
        (before.documents, before.sequence, before.log_bytes)
    );
}
