//! Experimental sealed open: same results as strict open, damage found by the
//! read that reaches it, and every seal problem falls back to strict open.
use crate::{Database, Document, Error, Guard, Key, Mutation, Query};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

thread_local! {
    /// Runs opened from a seal on this thread.
    pub(super) static SEALED_RUNS: Cell<usize> = const { Cell::new(0) };
}

fn sealed_runs() -> usize {
    SEALED_RUNS.with(|n| n.replace(0))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("siftwake-sealed-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

const WORDS: &[&str] = &["kendisine", "çıkacağını", "ışık", "orman", "ve", "zafer"];
const QUERIES: &[&str] = &["", "kendi", "kendisine çıkacağını", "ışık", "orman", "qqqq"];

type Model = BTreeMap<String, String>;
type Damage<'a> = Box<dyn Fn(&Path, &[u8]) + 'a>;

fn put(id: &str, text: &str) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", id),
            title: String::new(),
            text: text.into(),
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    }
}

fn query(text: &str) -> Query {
    let mut q = Query::new("shared");
    q.collection = Some("files".into());
    q.text = text.into();
    q.limit = 1000;
    q
}

fn ids(db: &Database, text: &str) -> crate::Result<Vec<String>> {
    Ok(db
        .search(&crate::model::exact_count(&query(text)))?
        .hits
        .into_iter()
        .map(|d| d.key.id)
        .collect())
}

fn snapshot(db: &Database, model: &Model) -> Vec<Vec<String>> {
    for (id, text) in model {
        let got = db.get(&Key::new("shared", "files", id)).unwrap().unwrap();
        assert_eq!(&got.document.text, text);
    }
    assert!(
        db.get(&Key::new("shared", "files", "deleted-0"))
            .unwrap()
            .is_none()
    );
    QUERIES.iter().map(|q| ids(db, q).unwrap()).collect()
}

/// Three runs with overwrites and deletes across runs.
fn build(dir: &Path) -> Model {
    let mut db = Database::open_with_options(
        dir,
        crate::Options {
            check: crate::Check::Strict,
            ..crate::Options::default()
        },
    )
    .unwrap();
    let mut model = Model::new();
    for round in 0..3u64 {
        let mut batch = Vec::new();
        for n in 0..60u64 {
            let id = format!("{:03}", (n * 7 + round * 11) % 90);
            let text = (0..1 + (n + round) % 4)
                .map(|i| WORDS[((n * 3 + i + round) % WORDS.len() as u64) as usize])
                .collect::<Vec<_>>()
                .join(" ");
            model.insert(id.clone(), text);
        }
        for (id, text) in &model {
            batch.push(put(id, text));
        }
        batch.push(put(&format!("deleted-{round}"), "zafer"));
        if round > 0 {
            batch.push(Mutation::Delete {
                key: Key::new("shared", "files", &format!("deleted-{}", round - 1)),
                guard: Guard::Any,
            });
        }
        db.commit(batch).unwrap();
        db.flush().unwrap();
    }
    db.commit(vec![Mutation::Delete {
        key: Key::new("shared", "files", "deleted-2"),
        guard: Guard::Any,
    }])
    .unwrap();
    db.flush().unwrap();
    model
}

fn files(dir: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("run-") && n.ends_with(suffix))
        })
        .collect();
    found.sort();
    found
}

fn flip(path: &Path, at: u64) {
    let mut bytes = fs::read(path).unwrap();
    bytes[at as usize] ^= 0x5a;
    fs::write(path, bytes).unwrap();
}

fn sealed(dir: &Path) -> Database {
    Database::open_with_options(
        dir,
        crate::Options {
            check: crate::Check::Sealed,
            ..crate::Options::default()
        },
    )
    .unwrap()
}

/// A sealed open checks MET04's root directory against the seal, not the
/// whole file against its file CRC. Root damage: that run opens strictly
/// (which rebuilds MET04 and its seal) with strict results. Damage in the
/// pages the open reads (runs sharing keys are swept key by key): every run
/// is reopened strictly, with strict results and MET04 repaired. Damage in a
/// page the open does not read (disjoint runs only read their first key): a
/// read that reaches it is `Corrupt`, and a strict open repairs it.
#[test]
fn met04_root_damage_falls_back_and_page_damage_is_found_on_read() {
    let dir = temp("met04");
    let model = build(&dir);
    drop(sealed(&dir));
    let seals = files(&dir, ".seal.idx").len();
    let strict = snapshot(
        &Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    let met04 = files(&dir, ".records04.idx")
        .into_iter()
        .max_by_key(|p| fs::metadata(p).unwrap().len())
        .unwrap();
    let original = fs::read(&met04).unwrap();
    let footer = &original[original.len() - 32..];
    let root = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    let root_len = u64::from_le_bytes(footer[16..24].try_into().unwrap());
    assert!(root > 32 + 8 && root_len > 2);

    // Root directory damage that still parses (one digit changed, never to
    // a leading zero): only the sealed root CRC finds it; that run opens
    // strictly.
    let mut damaged = original.clone();
    let digit = (root + root_len / 2) as usize
        + damaged[(root + root_len / 2) as usize..]
            .iter()
            .position(u8::is_ascii_digit)
            .unwrap();
    damaged[digit] = if damaged[digit] == b'9' {
        b'8'
    } else {
        damaged[digit] + 1
    };
    fs::write(&met04, &damaged).unwrap();
    sealed_runs();
    let db = sealed(&dir);
    assert_eq!(sealed_runs(), seals - 1, "root damage found at open");
    assert_eq!(snapshot(&db, &model), strict);
    drop(db);
    assert_eq!(fs::read(&met04).unwrap(), original, "MET04 rebuilt");
    sealed_runs();
    assert_eq!(snapshot(&sealed(&dir), &model), strict);
    assert_eq!(sealed_runs(), seals, "the rewritten seal binds again");

    // Pages the open reads: these runs share keys, so an open without saved
    // masks sweeps every key and falls back to strict runs.
    for at in [32 + 8, (32 + root) / 2] {
        for masks in files(&dir, ".masks.idx") {
            fs::remove_file(masks).unwrap();
        }
        flip(&met04, at);
        sealed_runs();
        let db = sealed(&dir);
        assert_eq!(sealed_runs(), seals, "the seals themselves bind");
        assert_eq!(snapshot(&db, &model), strict);
        drop(db);
        assert_eq!(fs::read(&met04).unwrap(), original, "MET04 repaired");
    }
    fs::remove_dir_all(&dir).unwrap();

    // Disjoint runs: the open reads only the first key of each run.
    let dir = temp("met04-disjoint");
    let mut texts = BTreeMap::new();
    {
        let mut db = sealed(&dir);
        for run in ["a", "b"] {
            let batch: Vec<_> = (0..3000)
                .map(|n| {
                    let id = format!("{run}{n:05}");
                    let text = format!("{} {n}", WORDS[n % WORDS.len()]);
                    texts.insert(id.clone(), text.clone());
                    put(&id, &text)
                })
                .collect();
            db.commit(batch).unwrap();
            db.flush().unwrap();
        }
    }
    drop(sealed(&dir));
    let met04 = files(&dir, ".records04.idx");
    assert_eq!(met04.len(), 2);
    let original = fs::read(&met04[1]).unwrap();
    let footer = &original[original.len() - 32..];
    let root = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    flip(&met04[1], (32 + root) / 2);
    sealed_runs();
    let db = sealed(&dir);
    assert_eq!(sealed_runs(), 2, "page damage is not read at open");
    let mut corrupt = 0;
    for (id, text) in &texts {
        match db.get(&Key::new("shared", "files", id)) {
            Ok(got) => assert_eq!(&got.unwrap().document.text, text),
            Err(Error::Corrupt(_)) => corrupt += 1,
            Err(e) => panic!("{e}"),
        }
    }
    assert!(corrupt > 0, "a read reached the damaged page");
    drop(db);
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    assert_eq!(
        fs::read(&met04[1]).unwrap(),
        original,
        "strict open repairs"
    );
    let db = sealed(&dir);
    for (id, text) in &texts {
        assert_eq!(
            &db.get(&Key::new("shared", "files", id))
                .unwrap()
                .unwrap()
                .document
                .text,
            text
        );
    }
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sealed_open_returns_strict_results_and_reuses_seals() {
    let dir = temp("equal");
    let model = build(&dir);
    let strict = snapshot(
        &Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    assert!(
        files(&dir, ".seal.idx").is_empty(),
        "strict open writes no seal"
    );
    sealed_runs();
    let first = snapshot(
        &Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    assert_eq!(first, strict);
    assert_eq!(sealed_runs(), 0, "first sealed open falls back");
    let seals = files(&dir, ".seal.idx").len();
    assert!(seals > 0, "fallback writes seals");
    let second = snapshot(
        &Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    assert_eq!(second, strict);
    assert_eq!(sealed_runs(), seals, "every sealed run opens from its seal");
    // Writes after a sealed open; strict and sealed reopen agree.
    {
        let mut db = Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap();
        db.commit(vec![put("new", "orman ışık")]).unwrap();
        db.flush().unwrap();
    }
    let strict = snapshot(
        &Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    sealed_runs();
    let sealed = snapshot(
        &Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    assert_eq!(sealed, strict);
    assert!(strict[4].contains(&"new".to_string()));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn source_damage_is_found_by_the_read_not_by_the_sealed_open() {
    let dir = temp("source");
    let mut model = build(&dir);
    {
        let mut db = Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap();
        db.commit(vec![put("target", "benzersizkelimeqx zafer")])
            .unwrap();
        db.flush().unwrap();
        db.compact().unwrap();
        db.wait_for_compaction().unwrap();
    }
    // Strict open reclaims the merged inputs.
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    model.insert("target".into(), "benzersizkelimeqx zafer".into());
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    assert!(!files(&dir, ".seal.idx").is_empty());
    let needle = b"benzersizkelimeqx";
    let source = files(&dir, ".fdb")
        .into_iter()
        .filter(|p| p.with_extension("seal.idx").exists())
        .find(|p| {
            let b = fs::read(p).unwrap();
            b.windows(needle.len()).any(|w| w == needle)
        })
        .expect("document text in a run source");
    let bytes = fs::read(&source).unwrap();
    let at = bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap()
        + 4;
    flip(&source, at as u64);

    sealed_runs();
    let db = Database::open_with_options(
        &dir,
        crate::Options {
            check: crate::Check::Sealed,
            ..crate::Options::default()
        },
    )
    .unwrap();
    assert!(sealed_runs() > 0, "sealed open does not read the source");
    let target = db.get(&Key::new("shared", "files", "target"));
    assert!(matches!(target, Err(Error::Damaged(_))), "{target:?}");
    let search = ids(&db, "benzersiz");
    assert!(matches!(search, Err(Error::Damaged(_))), "{search:?}");
    // Unaffected documents still read correctly.
    for (id, text) in model.iter().filter(|(id, _)| *id != "target") {
        match db.get(&Key::new("shared", "files", id)) {
            Ok(Some(d)) => assert_eq!(&d.document.text, text),
            Err(Error::Damaged(_)) => {}
            other => panic!("{id}: {other:?}"),
        }
    }
    drop(db);
    assert!(matches!(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            }
        ),
        Err(Error::Corrupt(_))
    ));
    fs::remove_dir_all(&dir).unwrap();
}

const FIELDS: usize = 200;

/// The text query with every `f…` field filter: it reads all field postings.
fn filtered_ids(db: &Database, text: &str) -> crate::Result<Vec<String>> {
    let mut q = crate::model::exact_count(&query(text));
    for f in 0..FIELDS {
        q.exact.insert(format!("f{f:03}"), serde_json::json!("v"));
    }
    Ok(db.search(&q)?.hits.into_iter().map(|d| d.key.id).collect())
}

#[test]
fn index_block_damage_is_found_on_read_and_strict_open_repairs() {
    let dir = temp("index");
    let mut model = Model::new();
    {
        // An index of several 256 KiB check blocks: even documents carry the
        // same 200 fields, and queries filter on all of them. The field lists
        // name only half the run, so a query must read them. The text term
        // comes from the word dictionary.
        let mut db = Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap();
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut batch = Vec::new();
        for n in 0..9000 {
            let text = (0..30)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    (0..6)
                        .map(|i| (b'a' + ((state >> (i * 5)) % 26) as u8) as char)
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join(" ");
            let id = format!("{n:05}");
            model.insert(id.clone(), text.clone());
            let mut doc = put(&id, &text);
            if let (true, Mutation::Put { document, .. }) = (n % 2 == 0, &mut doc) {
                for f in 0..FIELDS {
                    document
                        .fields
                        .insert(format!("f{f:03}"), serde_json::json!("v"));
                }
            }
            batch.push(doc);
        }
        for chunk in batch.chunks(1000) {
            db.commit(chunk.to_vec()).unwrap();
        }
        // Merged runs, so one index spans several check blocks.
        db.maintain_idle().unwrap();
    }
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    let seals = files(&dir, ".seal.idx").len();
    let index = files(&dir, ".idx")
        .into_iter()
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .matches('.')
                .count()
                == 1
        })
        .max_by_key(|p| fs::metadata(p).unwrap().len())
        .unwrap();
    let bytes = fs::read(&index).unwrap();
    let footer = &bytes[bytes.len() - 32..];
    let directory = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    assert!(directory > 3 * 256 * 1024, "index too small: {directory}");
    // A data block that is neither block 0 nor the directory's first block.
    let at = 256 * 1024 + 100;
    flip(&index, at);

    sealed_runs();
    let db = Database::open_with_options(
        &dir,
        crate::Options {
            check: crate::Check::Sealed,
            ..crate::Options::default()
        },
    )
    .unwrap();
    assert_eq!(sealed_runs(), seals, "block damage is not read at open");
    let mut corrupt = 0;
    for (id, text) in model.iter().step_by(14) {
        let word = text.split(' ').next().unwrap();
        match filtered_ids(&db, word) {
            Ok(hits) => assert!(hits.contains(id), "{word}"),
            Err(Error::Corrupt(_)) => corrupt += 1,
            Err(e) => panic!("{e}"),
        }
    }
    assert!(corrupt > 0, "a query reached the damaged block");
    drop(db);
    // Strict open rebuilds the derived index; the stale seal is replaced.
    let strict = Database::open_with_options(
        &dir,
        crate::Options {
            check: crate::Check::Strict,
            ..crate::Options::default()
        },
    )
    .unwrap();
    for (id, text) in model.iter().step_by(98) {
        let word = text.split(' ').next().unwrap();
        assert!(filtered_ids(&strict, word).unwrap().contains(id));
    }
    drop(strict);
    // The rebuilt index is byte-identical, so its seal still binds it.
    sealed_runs();
    let db = Database::open_with_options(
        &dir,
        crate::Options {
            check: crate::Check::Sealed,
            ..crate::Options::default()
        },
    )
    .unwrap();
    assert_eq!(sealed_runs(), seals);
    for (id, text) in model.iter().step_by(14) {
        let word = text.split(' ').next().unwrap();
        assert!(filtered_ids(&db, word).unwrap().contains(id));
    }
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn damaged_stale_or_unknown_seals_fall_back_to_strict_open() {
    let dir = temp("fallback");
    let model = build(&dir);
    let strict = snapshot(
        &Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    let seals = files(&dir, ".seal.idx");
    assert!(seals.len() >= 2);
    let original: Vec<Vec<u8>> = seals.iter().map(|p| fs::read(p).unwrap()).collect();
    let cases: Vec<(&str, Damage<'_>)> = vec![
        (
            "flipped body",
            Box::new(|p, b| {
                fs::write(p, b).unwrap();
                flip(p, b.len() as u64 / 2);
            }),
        ),
        (
            "truncated",
            Box::new(|p, b| fs::write(p, &b[..b.len() - 9]).unwrap()),
        ),
        ("empty", Box::new(|p, _| fs::write(p, b"").unwrap())),
        (
            "unknown version",
            Box::new(|p, b| {
                let mut b = b.to_vec();
                b[8] = 99;
                // A valid checksum: only the version is wrong.
                let n = b.len() - 4;
                let c = crate::format::crc(&b[..n]);
                b[n..].copy_from_slice(&c.to_le_bytes());
                fs::write(p, b).unwrap();
            }),
        ),
        (
            "other run's seal",
            Box::new(|p, _| fs::write(p, &original[1]).unwrap()),
        ),
    ];
    for (label, damage) in &cases {
        damage(&seals[0], &original[0]);
        sealed_runs();
        let db = Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap();
        assert_eq!(snapshot(&db, &model), strict, "{label}");
        assert_eq!(
            sealed_runs(),
            seals.len() - 1,
            "{label}: only that run is strict"
        );
        drop(db);
        assert_eq!(
            fs::read(&seals[0]).unwrap(),
            original[0],
            "{label}: seal rewritten"
        );
    }
    // Missing seal and missing VFY01 table.
    fs::remove_file(&seals[0]).unwrap();
    for vfy in files(&dir, ".vfy") {
        fs::remove_file(vfy).unwrap();
    }
    sealed_runs();
    assert_eq!(
        snapshot(
            &Database::open_with_options(
                &dir,
                crate::Options {
                    check: crate::Check::Sealed,
                    ..crate::Options::default()
                }
            )
            .unwrap(),
            &model
        ),
        strict
    );
    assert_eq!(sealed_runs(), 0, "no run opens sealed without VFY01");
    sealed_runs();
    assert_eq!(
        snapshot(
            &Database::open_with_options(
                &dir,
                crate::Options {
                    check: crate::Check::Sealed,
                    ..crate::Options::default()
                }
            )
            .unwrap(),
            &model
        ),
        strict
    );
    assert_eq!(sealed_runs(), seals.len());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "subprocess helper, started by process_kill_during_seal_write"]
fn seal_child() {
    let path = std::env::var_os("FDB_TEST_SEAL_ROOT").unwrap();
    let _db = Database::open_with_options(
        path,
        crate::Options {
            check: crate::Check::Sealed,
            ..crate::Options::default()
        },
    )
    .unwrap();
    unreachable!("the parent kills this process during the seal write");
}

#[test]
fn process_kill_during_seal_write_leaves_no_seal_and_a_collected_temporary() {
    let dir = temp("kill");
    let model = build(&dir);
    let marker = dir.join("stage.marker");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "engine::sealed_tests::seal_child", "--ignored"])
        .env("FDB_TEST_SEAL_ROOT", &dir)
        .env("FDB_TEST_SEAL_MARKER", &marker)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !marker.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "child did not reach stage"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    fs::remove_file(&marker).unwrap();
    let temporaries = || {
        fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_str()
                    .is_some_and(|n| n.contains(".build-") && n.ends_with("-2"))
            })
            .count()
    };
    assert_eq!(temporaries(), 1);
    assert!(
        files(&dir, ".seal.idx").is_empty(),
        "no seal before the rename"
    );
    let strict = snapshot(
        &Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    assert_eq!(temporaries(), 0, "strict open collects the temporary");
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    sealed_runs();
    assert_eq!(
        snapshot(
            &Database::open_with_options(
                &dir,
                crate::Options {
                    check: crate::Check::Sealed,
                    ..crate::Options::default()
                }
            )
            .unwrap(),
            &model
        ),
        strict
    );
    assert!(sealed_runs() > 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn seals_of_merged_runs_are_reclaimed() {
    let dir = temp("reclaim");
    let model = build(&dir);
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    let before = files(&dir, ".seal.idx");
    assert!(before.len() >= 2);
    {
        // Whether background merges ran during `build` decides what is left:
        // often one merged run plus the one-key delete run, which the size
        // rule (at most 4x apart) never merges. Rewriting the model as one
        // more run of the merged run's size gives an eligible group either
        // way; the texts are unchanged. maintain_idle merges it and reports
        // reclaim errors, unlike the best-effort cleanup after a publication.
        let mut db = Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap();
        db.commit(
            model
                .iter()
                .map(|(id, text)| put(id, text))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.flush().unwrap();
        db.wait_for_compaction().unwrap();
        db.maintain_idle().unwrap();
    }
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    assert!(
        before.iter().any(|p| !p.exists()),
        "merged inputs' seals go"
    );
    let orphans: Vec<_> = files(&dir, ".seal.idx")
        .into_iter()
        .filter(|p| !p.with_extension("").with_extension("fdb").exists())
        .collect();
    assert!(orphans.is_empty(), "{orphans:?}");
    drop(
        Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Sealed,
                ..crate::Options::default()
            },
        )
        .unwrap(),
    );
    sealed_runs();
    let db = Database::open_with_options(
        &dir,
        crate::Options {
            check: crate::Check::Sealed,
            ..crate::Options::default()
        },
    )
    .unwrap();
    snapshot(&db, &model);
    assert_eq!(sealed_runs(), files(&dir, ".seal.idx").len());
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn maintain_idle_seals_every_live_run_and_check_integrity_writes_none() {
    let dir = temp("maintain");
    let model = build(&dir);
    {
        let db = Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap();
        db.check_integrity().unwrap();
    }
    assert!(
        files(&dir, ".seal.idx").is_empty(),
        "check_integrity writes no seal"
    );
    let runs = {
        let mut db = Database::open_with_options(
            &dir,
            crate::Options {
                check: crate::Check::Strict,
                ..crate::Options::default()
            },
        )
        .unwrap();
        let stats = db.maintain_idle().unwrap();
        stats.segments
    };
    assert!(runs >= 1);
    // Every live run source has a seal; none is left for a merged input.
    let sources: Vec<_> = files(&dir, ".fdb")
        .into_iter()
        .filter(|p| p.with_extension("idx").exists())
        .collect();
    let seals = files(&dir, ".seal.idx");
    assert_eq!(seals.len(), runs, "{seals:?} for {sources:?}");
    for seal in &seals {
        assert!(seal.with_extension("").with_extension("fdb").exists());
    }
    sealed_runs();
    let db = Database::open(&dir).unwrap();
    assert_eq!(
        sealed_runs(),
        runs,
        "first open after maintenance is sealed"
    );
    let sealed = snapshot(&db, &model);
    drop(db);
    assert_eq!(
        snapshot(
            &Database::open_with_options(
                &dir,
                crate::Options {
                    check: crate::Check::Strict,
                    ..crate::Options::default()
                }
            )
            .unwrap(),
            &model
        ),
        sealed
    );
    fs::remove_dir_all(&dir).unwrap();
}
