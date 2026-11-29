//! Commit and merge word dictionaries: equal to a build from the documents,
//! and a process killed while one is written loses nothing.
use super::*;
use crate::reclaim::tests::Temp;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn put(id: &str, title: &str, text: &str, mtime: i64) -> Mutation {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("mtime".into(), serde_json::json!(mtime));
    Mutation::Put {
        document: crate::Document {
            key: Key::new("shared", "files", id),
            title: title.into(),
            text: text.into(),
            fields,
            links: vec![],
        },
        guard: Guard::Any,
    }
}

/// Text from a small vocabulary with Turkish letters, digits, punctuation and
/// mixed case, so folding and word boundaries matter.
fn text(state: &mut u64, words: usize) -> String {
    const VOCAB: [&str; 16] = [
        "İstanbul'un",
        "kitaplarımızdan",
        "ŞİRKET",
        "çıkacağını",
        "rapor2024",
        "en-büyük",
        "(kartal)",
        "kartallar,",
        "ışık",
        "IŞIK",
        "東京",
        "c++",
        "3.5",
        "Ankara'nın",
        "ve",
        "z",
    ];
    (0..words)
        .map(|_| {
            *state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            VOCAB[(*state >> 33) as usize % VOCAB.len()]
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every live run's dictionary records equal those of a dictionary built
/// from the run's documents.
fn check_runs(db: &Database, dir: &Path) -> usize {
    let mut checked = 0;
    for run in &db.runs {
        if run.source.kind != Kind::Run {
            continue;
        }
        let words = run
            .index
            .word_index()
            .unwrap_or_else(|| panic!("run {} has no word dictionary", run.source.id));
        let binding = word_binding(&run.source, &run.index);
        let reference = dir.join(format!("reference-{}.words.idx", run.source.id));
        crate::segment::words_build::build(
            &run.index,
            &reference,
            binding,
            crate::segment::words_build::SORT_BUDGET,
            |_, _| {},
        )
        .unwrap();
        let expected = crate::segment::words::WordIndex::load(&reference, binding).unwrap();
        let (mut got, mut want) = (words.records(), expected.records());
        let mut n = 0;
        loop {
            let a = got.next().unwrap().map(|(w, s)| (w.to_vec(), s.to_vec()));
            let b = want.next().unwrap().map(|(w, s)| (w.to_vec(), s.to_vec()));
            assert_eq!(a, b, "run {} record {n}", run.source.id);
            if a.is_none() {
                break;
            }
            n += 1;
        }
        drop(expected);
        std::fs::remove_file(&reference).unwrap();
        checked += 1;
    }
    checked
}

#[test]
fn commit_and_merge_dictionaries_equal_a_build_from_the_documents() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let mut state = 7u64;
    for round in 0..6 {
        let mut batch = Vec::new();
        for n in 0..60 {
            let id = format!("{:03}", (n * 7 + round * 13) % 150);
            if round > 0 && n % 9 == 4 {
                batch.push(Mutation::Delete {
                    key: Key::new("shared", "files", &id),
                    guard: Guard::Any,
                });
            } else {
                let title = text(&mut state, 2);
                let body = if n == 5 {
                    String::new()
                } else {
                    text(&mut state, 3 + n % 30)
                };
                batch.push(put(&id, &title, &body, (round * 100 + n) as i64));
            }
        }
        let mut last = std::collections::BTreeMap::new();
        for m in batch {
            let id = match &m {
                Mutation::Put { document, .. } => document.key.id.clone(),
                Mutation::Delete { key, .. } => key.id.clone(),
            };
            last.insert(id, m);
        }
        db.commit(last.into_values().collect::<Vec<_>>()).unwrap();
    }
    // More pairs than the commit word budget: the sorter spills sorted runs.
    db.commit(
        (0..2500)
            .map(|n| {
                let words: Vec<String> = (0..40).map(|i| format!("w{n}x{i}")).collect();
                put(&format!("b{n:04}"), "Toplu", &words.join(" "), n)
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    // A flush of the resident delta writes its run through `flush`.
    db.set_streamed_wal_layer(true).unwrap();
    db.commit(vec![put("900", "Yeni", "kitap Ankara'nın ışığı", 5)])
        .unwrap();
    db.flush().unwrap();
    // Background merges may already have combined some commit runs.
    assert!(check_runs(&db, &temp.0) >= 2);
    // Merges write their dictionaries from the inputs'.
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    db.maintain_idle().unwrap();
    assert!(check_runs(&db, &temp.0) >= 1);
    drop(db);
    let db = Database::open(&temp.0).unwrap();
    assert!(check_runs(&db, &temp.0) >= 1);
    // Word and prefix pages from the dictionaries match a scan.
    for (term, mode) in [
        ("kitap", crate::Match::Prefix),
        ("kartal", crate::Match::Word),
        ("istanbul", crate::Match::Prefix),
        ("ışık", crate::Match::Word),
        ("rapor2024", crate::Match::Word),
    ] {
        let mut q = Query::new("shared");
        q.text = term.into();
        q.matching = mode;
        q.count = crate::Count::Exact;
        q.limit = 1000;
        let page = db.search(&q).unwrap();
        let mut expected = Vec::new();
        for id in 0..1000 {
            let key = Key::new("shared", "files", &format!("{id:03}"));
            let Some(stored) = db.get(&key).unwrap() else {
                continue;
            };
            let folded = [
                crate::index::fold(&stored.document.title),
                crate::index::fold(&stored.document.text),
            ];
            let term = crate::index::fold(term);
            let hit = folded.iter().any(|f| {
                f.split(|c: char| !c.is_alphanumeric())
                    .filter(|w| !w.is_empty())
                    .any(|w| match mode {
                        crate::Match::Word => w == term,
                        _ => w.starts_with(&term),
                    })
            });
            if hit {
                expected.push(key.id);
            }
        }
        let got: Vec<_> = page.hits.into_iter().map(|h| h.key.id).collect();
        assert_eq!(got, expected, "{term} {mode:?}");
    }
}

/// Subprocess: one commit whose dictionary write parks before its rename.
#[test]
#[ignore = "subprocess helper, started by process_kill_during_commit_dictionary"]
fn commit_dictionary_child() {
    let path = std::env::var_os("FDB_TEST_COMMIT_WORDS_ROOT").unwrap();
    let mut db = Database::open(path).unwrap();
    db.commit(
        (0..300)
            .map(|n| put(&format!("{n:03}"), "Başlık", "kitaplarımızdan ışık", n))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    unreachable!("the parent kills this process before the commit returns");
}

#[test]
fn process_kill_during_commit_dictionary_keeps_the_commit_atomic() {
    let temp = Temp::new();
    {
        let mut db = Database::open(&temp.0).unwrap();
        db.commit(vec![put("old", "eski", "kitap", 1)]).unwrap();
    }
    let marker = temp.0.join("stage.marker");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "engine::commit_words_tests::commit_dictionary_child",
            "--ignored",
        ])
        .env("FDB_TEST_COMMIT_WORDS_ROOT", &temp.0)
        .env("FDB_TEST_WORDS_MARKER", &marker)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !marker.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "child did not reach the dictionary write"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::remove_file(&marker).unwrap();
    let names = || -> Vec<String> {
        std::fs::read_dir(&temp.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    // The dictionary of the unpublished run is on disk, complete or not.
    let words = || -> Vec<String> {
        names()
            .into_iter()
            .filter(|n| n.ends_with(".words.idx"))
            .collect()
    };
    let before = words();
    assert!(before.len() >= 2, "{before:?}");
    let mut db = Database::open_with_options(
        &temp.0,
        crate::Options {
            check: crate::Check::Strict,
            ..crate::Options::default()
        },
    )
    .unwrap();
    assert!(
        !names().iter().any(|n| n.contains(".build-")),
        "open removes scratch"
    );
    let mut q = Query::new("shared");
    q.text = "kitap".into();
    q.count = crate::Count::Exact;
    q.limit = 1000;
    let hits = db.search(&q).unwrap().hits.len();
    // The commit is all or nothing: its synced WAL frame either exists or not.
    assert!(hits == 1 || hits == 301, "{hits}");
    db.flush().unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(db.search(&q).unwrap().hits.len(), hits);
    assert!(check_runs(&db, &temp.0) >= 1);
    // Maintenance collected the unpublished run's dictionary: every
    // dictionary left belongs to a live run.
    let live: Vec<String> = db
        .runs
        .iter()
        .map(|r| {
            r.source
                .path(&temp.0, crate::segment::words::SUFFIX)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    for name in words() {
        assert!(live.contains(&name), "{name} of no live run; live {live:?}");
    }
}

#[test]
fn substring_terms_from_a_dictionary_without_gram_lists_match_a_scan() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    // 5,000 distinct words containing "z": more than the token limit, so
    // that term is verified on the documents instead.
    db.commit(
        (0..5000)
            .map(|n| {
                let extra = if n % 7 == 0 { " ışıklı" } else { "" };
                put(
                    &format!("{n:04}"),
                    "",
                    &format!("q{n}z k{}{extra}", n % 13),
                    n,
                )
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    db.commit(vec![put("x", "", "İstanbul'da 2024ten", 0)])
        .unwrap();
    for term in [
        "z", "q12", "12z", "k1", "ışık", "isik", "ı", "2024", "anbul", "yok",
    ] {
        let mut q = Query::new("shared");
        q.text = term.into();
        q.matching = crate::Match::Substring;
        q.count = crate::Count::Exact;
        q.limit = 1000;
        let page = db.search(&q).unwrap();
        let folded = crate::index::fold(term);
        let mut expected = Vec::new();
        for n in 0..5000i64 {
            let extra = if n % 7 == 0 { " ışıklı" } else { "" };
            let text = crate::index::fold(&format!("q{n}z k{}{extra}", n % 13));
            if text.contains(&folded) {
                expected.push(format!("{n:04}"));
            }
        }
        if crate::index::fold("İstanbul'da 2024ten").contains(&folded) {
            expected.push("x".into());
        }
        assert_eq!(page.total.count(), expected.len(), "{term}");
        let got: Vec<_> = page.hits.into_iter().map(|h| h.key.id).collect();
        assert_eq!(got, expected[..expected.len().min(1000)], "{term}");
    }
}
