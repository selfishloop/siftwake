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
        assert_eq!(got.lengths().unwrap(), want.lengths().unwrap());
        let mut n = 0;
        loop {
            let all = |(w, s, c): (&[u8], &[u32], &[u8])| (w.to_vec(), s.to_vec(), c.to_vec());
            let a = got.next_counted().unwrap().map(all);
            let b = want.next_counted().unwrap().map(all);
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
    let _runs = super::streamed::RunCommits::new();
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
    db.commit(vec![put("900", "Yeni", "kitap Ankara'nın ışığı", 5)])
        .unwrap();
    db.flush().unwrap();
    // Background merges may already have combined some commit runs.
    assert!(check_runs(&db, &temp.0) >= 2);
    // Merges write their dictionaries from the inputs'.
    let before: Vec<u64> = db.runs.iter().map(|r| r.source.id).collect();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    // A merge output has its gram lists before any maintenance: substring
    // terms on it never scan its words.
    let merged: Vec<_> = db
        .runs
        .iter()
        .filter(|r| r.source.kind == Kind::Run && !before.contains(&r.source.id))
        .collect();
    assert!(!merged.is_empty());
    for run in merged {
        assert!(
            run.index.word_index().unwrap().has_grams(),
            "run {}",
            run.source.id
        );
        // The merge's gram file equals one built from its dictionary.
        let grams = run
            .source
            .path(&temp.0, crate::segment::words::GRAMS_SUFFIX);
        let reference = temp
            .0
            .join(format!("reference-{}.grams.idx", run.source.id));
        crate::segment::words_build::build_grams(
            run.index.word_index().unwrap(),
            &reference,
            crate::segment::words_build::SORT_BUDGET,
        )
        .unwrap();
        assert_eq!(
            std::fs::read(&grams).unwrap(),
            std::fs::read(&reference).unwrap()
        );
        std::fs::remove_file(&reference).unwrap();
    }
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
        ("tap", crate::Match::Substring),
        ("nkar", crate::Match::Substring),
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
                        crate::Match::Substring => w.contains(&term),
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
    let _runs = super::streamed::RunCommits::new();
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

/// Subprocess: a merge whose dictionary write parks before its header, with
/// its gram lists written to a temporary file beside it.
#[test]
#[ignore = "subprocess helper, started by process_kill_during_merge_dictionary"]
fn merge_dictionary_child() {
    let path = std::env::var_os("FDB_TEST_COMMIT_WORDS_ROOT").unwrap();
    let mut db = Database::open(path).unwrap();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    unreachable!("the parent kills this process before the merge finishes");
}

#[test]
fn process_kill_during_merge_dictionary_leaves_the_inputs() {
    let temp = Temp::new();
    {
        let mut db = Database::open(&temp.0).unwrap();
        let mut state = 5u64;
        for round in 0..3 {
            db.commit(
                (0..200)
                    .map(|n| {
                        let id = format!("{:04}", round * 200 + n);
                        put(&id, &text(&mut state, 2), &text(&mut state, 12), n)
                    })
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        }
    }
    let substring = |db: &Database| -> usize {
        let mut q = Query::new("shared");
        q.text = "tap".into();
        q.matching = crate::Match::Substring;
        q.count = crate::Count::Exact;
        db.search(&q).unwrap().total.count()
    };
    let expected = substring(&Database::open(&temp.0).unwrap());
    assert!(expected > 0);
    let marker = temp.0.join("stage.marker");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "engine::commit_words_tests::merge_dictionary_child",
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
            "child did not reach the merge dictionary write"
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
    // The prepared gram lists wait under a scratch name for their header.
    assert!(
        names().iter().any(|n| n.contains(".build-")),
        "{:?}",
        names()
    );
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
    assert_eq!(substring(&db), expected);
    db.maintain_idle().unwrap();
    assert_eq!(substring(&db), expected);
    assert!(check_runs(&db, &temp.0) >= 1);
    // Every dictionary and gram file left belongs to a live run.
    let live: Vec<String> = db
        .runs
        .iter()
        .map(|r| format!("run-{:016x}.", r.source.id))
        .collect();
    for name in names()
        .into_iter()
        .filter(|n| n.ends_with(".words.idx") || n.ends_with(".grams.idx"))
    {
        assert!(
            live.iter().any(|l| name.starts_with(l)),
            "{name} of no live run; live {live:?}"
        );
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

#[test]
fn maintenance_builds_gram_files_and_a_damaged_one_never_changes_results() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let mut state = 11u64;
    // One commit run and no merge: a merge writes its gram lists into its
    // dictionary, a commit leaves them to maintenance.
    db.commit(
        (0..1600)
            .map(|n| {
                let id = format!("{n:04}");
                put(&id, &text(&mut state, 2), &text(&mut state, 20), n % 400)
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    let substring = |db: &Database, term: &str| -> crate::Result<Vec<String>> {
        let mut q = Query::new("shared");
        q.text = term.into();
        q.matching = crate::Match::Substring;
        q.count = crate::Count::Exact;
        q.limit = 1000;
        let page = db.search(&q)?;
        let mut ids: Vec<String> = page.hits.into_iter().map(|h| h.key.id).collect();
        // The total, then the first page: one comparable list.
        ids.insert(0, page.total.count().to_string());
        Ok(ids)
    };
    // The best matches read the lists in their own way; the page has no
    // model here, but damage must not change it.
    let best = |db: &Database| -> Vec<Vec<String>> {
        (["ta", "ka 20", "ış", "ta an", "tap"].iter())
            .map(|text| {
                let mut q = Query::new("shared");
                q.text = (*text).into();
                q.matching = crate::Match::Substring;
                q.sort = crate::Sort::Relevance;
                q.limit = 40;
                let hits = db.search(&q).unwrap().hits;
                hits.into_iter().map(|h| h.key.id).collect()
            })
            .collect()
    };
    const TERMS: [&str; 8] = ["tap", "kartal", "rket", "2024", "ışı", "anbul", "ta", "ış"];
    let model = |db: &Database, term: &str| -> Vec<String> {
        let folded = crate::index::fold(term);
        let mut out = Vec::new();
        for n in 0..1600 {
            let key = Key::new("shared", "files", &format!("{n:04}"));
            if let Some(s) = db.get(&key).unwrap() {
                let t = crate::index::fold(&s.document.title);
                let x = crate::index::fold(&s.document.text);
                if t.contains(&folded) || x.contains(&folded) {
                    out.push(key.id);
                }
            }
        }
        let total = out.len();
        out.truncate(1000);
        out.insert(0, total.to_string());
        out
    };
    let live: Vec<_> = db
        .runs
        .iter()
        .filter(|r| r.source.kind == Kind::Run)
        .map(|r| r.source.clone())
        .collect();
    assert!(!live.is_empty());
    for run in &db.runs {
        if run.source.kind == Kind::Run {
            assert!(
                run.index.word_index().unwrap().has_grams(),
                "run {}",
                run.source.id
            );
        }
    }
    let baseline: Vec<Vec<String>> = TERMS.iter().map(|t| substring(&db, t).unwrap()).collect();
    for (t, got) in TERMS.iter().zip(&baseline) {
        assert_eq!(got, &model(&db, t), "{t}");
    }
    let baseline_best = best(&db);
    assert!(baseline_best.iter().any(|page| page.len() == 40));
    drop(db);
    let grams: Vec<_> = live
        .iter()
        .map(|s| s.path(&temp.0, crate::segment::words::GRAMS_SUFFIX))
        .collect();
    let original: Vec<Vec<u8>> = grams.iter().map(|p| std::fs::read(p).unwrap()).collect();
    // Header damage: the gram file is ignored; the word scan gives the same.
    for (p, bytes) in grams.iter().zip(&original) {
        let mut b = bytes.clone();
        b[20] ^= 1;
        std::fs::write(p, b).unwrap();
    }
    let db = Database::open(&temp.0).unwrap();
    for run in db.runs.iter().filter(|r| r.source.kind == Kind::Run) {
        assert!(!run.index.word_index().unwrap().has_grams());
    }
    for (t, want) in TERMS.iter().zip(&baseline) {
        assert_eq!(&substring(&db, t).unwrap(), want, "scan {t}");
    }
    assert_eq!(best(&db), baseline_best, "best by the scan");
    drop(db);
    // Data damage after a valid header: found on use, marked, and the query
    // answers again without the dictionary. Never a corrupt database.
    for (p, bytes) in grams.iter().zip(&original) {
        let mut b = bytes.clone();
        b[200] ^= 1;
        std::fs::write(p, b).unwrap();
    }
    let db = Database::open(&temp.0).unwrap();
    for (t, want) in TERMS.iter().zip(&baseline) {
        assert_eq!(&substring(&db, t).unwrap(), want, "damaged grams {t}");
    }
    assert!(
        db.runs
            .iter()
            .any(|r| r.index.damaged() & crate::segment::DAMAGED_WORDS != 0),
        "the damaged gram block was found and marked"
    );
    drop(db);
    let db = Database::open(&temp.0).unwrap();
    // Without the dictionary, terms weigh as much as in the other runs: only
    // the order by a single term stays.
    for (n, got) in best(&db).iter().enumerate() {
        if [0, 2, 4].contains(&n) {
            assert_eq!(got, &baseline_best[n], "best with damaged grams");
        }
    }
    drop(db);
    // A deleted gram file is rebuilt by maintenance with the same results.
    for p in &grams {
        std::fs::remove_file(p).unwrap();
    }
    let mut db = Database::open(&temp.0).unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    for (p, bytes) in grams.iter().zip(&original) {
        assert_eq!(&std::fs::read(p).unwrap(), bytes, "rebuilt byte for byte");
    }
    for (t, want) in TERMS.iter().zip(&baseline) {
        assert_eq!(&substring(&db, t).unwrap(), want, "rebuilt {t}");
    }
    assert_eq!(best(&db), baseline_best, "best with rebuilt grams");
}

/// A commit large enough for two word threads and the document encoder:
/// what is stored and what is indexed equal the documents given.
#[test]
fn a_commit_staged_on_several_threads_equals_its_documents() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(
        (0..300)
            .map(|n| put(&format!("{n:04}"), "eski", "silinecek", n))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let mut state = 23u64;
    let mut documents = std::collections::BTreeMap::new();
    let mut batch = Vec::new();
    for n in 0..4000usize {
        let id = format!("{:04}", n * 7 % 4000);
        if n % 40 == 39 {
            batch.push(Mutation::Delete {
                key: Key::new("shared", "files", &id),
                guard: Guard::Any,
            });
            continue;
        }
        // Two are too large to compress; some are too small.
        let words = match n {
            1000 | 3000 => 50_000,
            _ => n % 300,
        };
        let m = put(
            &id,
            &text(&mut state, 2),
            &text(&mut state, words),
            n as i64,
        );
        if let Mutation::Put { document, .. } = &m {
            documents.insert(id, document.clone());
        }
        batch.push(m);
    }
    db.commit(batch).unwrap();
    assert!(scratch_files(&temp.0).is_empty());
    let check = |db: &Database| {
        for n in 0..4000 {
            let id = format!("{n:04}");
            let got = db.get(&Key::new("shared", "files", &id)).unwrap();
            assert_eq!(
                got.as_ref().map(|s| &s.document),
                documents.get(&id),
                "{id}"
            );
        }
    };
    check(&db);
    assert!(check_runs(&db, &temp.0) >= 1);
    drop(db);
    let mut db = Database::open(&temp.0).unwrap();
    check(&db);
    db.maintain_idle().unwrap();
    check(&db);
    assert!(check_runs(&db, &temp.0) >= 1);
}

fn scratch_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.contains(".build-") || n.starts_with("input-"))
        .collect()
}

#[test]
fn a_word_thread_error_fails_the_commit_before_the_wal() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put("keep", "eski", "kitap", 1)]).unwrap();
    let mut batch: Vec<Mutation> = (0..200)
        .map(|n| put(&format!("{n:03}"), "Başlık", "kitaplarımızdan ışık", n))
        .collect();
    batch.push(put("zzz", crate::index::WORD_THREAD_FAILURE, "kitap", 0));
    let error = db.commit(batch).unwrap_err();
    assert!(
        error.to_string().contains("test word thread failure"),
        "{error}"
    );
    assert!(
        scratch_files(&temp.0).is_empty(),
        "{:?}",
        scratch_files(&temp.0)
    );
    drop(db);
    // Nothing of the failed commit is durable: reopen replays no frame.
    let mut db = Database::open(&temp.0).unwrap();
    let mut q = Query::new("shared");
    q.text = "kitap".into();
    q.count = crate::Count::Exact;
    q.limit = 1000;
    let ids: Vec<_> = db
        .search(&q)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.key.id)
        .collect();
    assert_eq!(ids, vec!["keep"]);
    db.commit(vec![put("after", "yeni", "kitap", 2)]).unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(db.search(&q).unwrap().hits.len(), 2);
    assert!(check_runs(&db, &temp.0) >= 1);
}

#[test]
fn an_abandoned_commit_stops_its_word_thread_and_leaves_no_scratch() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put("0003", "eski", "kitap", 1)]).unwrap();
    // Enough distinct words to spill the word table, then a guard conflict
    // on the 2,000th mutation.
    let batch: Vec<Mutation> = (0..2000)
        .map(|n| {
            if n == 1999 {
                return Mutation::Put {
                    document: crate::Document {
                        key: Key::new("shared", "files", "0003"),
                        title: "çakışma".into(),
                        text: "kitap".into(),
                        fields: Default::default(),
                        links: vec![],
                    },
                    guard: Guard::Missing,
                };
            }
            let words: Vec<String> = (0..60).map(|i| format!("w{n}x{i}")).collect();
            put(&format!("n{n:04}"), "Toplu", &words.join(" "), n)
        })
        .collect();
    assert!(db.commit(batch).is_err());
    assert!(
        scratch_files(&temp.0).is_empty(),
        "{:?}",
        scratch_files(&temp.0)
    );
    db.commit(vec![put("after", "yeni", "kitaplık", 2)])
        .unwrap();
    db.maintain_idle().unwrap();
    let mut q = Query::new("shared");
    q.text = "kitap".into();
    q.count = crate::Count::Exact;
    q.limit = 1000;
    let ids: Vec<_> = db
        .search(&q)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.key.id)
        .collect();
    assert_eq!(ids, vec!["0003", "after"]);
    assert!(check_runs(&db, &temp.0) >= 1);
}

/// Large documents reach the word thread in pieces: no handed-over job is
/// larger than a piece and its title (and far below the 0.6–1.2 MiB texts), the dictionary equals a build from the
/// documents, and a document whose words pass the commit budget still has
/// its pairs in one spill.
#[test]
fn large_documents_reach_the_word_thread_in_pieces() {
    let _runs = super::streamed::RunCommits::new();
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let mut state = 11u64;
    // ~600 KiB from the vocabulary: about ten pieces, words repeated across them.
    let big = text(&mut state, 60_000);
    // ~1.2 MiB of distinct words: the table passes the commit word budget
    // inside this document's pieces. "tekrar" repeats on both sides of
    // that point, so a spill inside the document would list its slot twice.
    let distinct = (0..150_000)
        .map(|n| {
            if n % 1000 == 0 {
                format!("d{n} tekrar")
            } else {
                format!("d{n}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let docs = [
        ("big", "Büyük belge", big.as_str()),
        ("distinct", "Ayrı kelimeler", distinct.as_str()),
        ("small", "Küçük", "kitap ışık"),
    ];
    crate::index::LARGEST_WORD_JOB.with(|n| n.set(0));
    db.commit(
        docs.iter()
            .enumerate()
            .map(|(n, (id, title, body))| put(id, title, body, n as i64))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let largest = crate::index::LARGEST_WORD_JOB.with(|n| n.get());
    assert!(
        largest > 0
            && largest <= crate::index::WORD_PIECE + "Ayrı kelimeler".len()
            && largest < 128 * 1024,
        "largest word job {largest}"
    );
    assert_eq!(check_runs(&db, &temp.0), 1);
    for (term, mode) in [
        ("d149999", crate::Match::Word),
        ("d7", crate::Match::Prefix),
        ("kitap", crate::Match::Prefix),
        ("ışık", crate::Match::Word),
        ("büyük", crate::Match::Word),
        ("tekrar", crate::Match::Word),
    ] {
        let mut q = Query::new("shared");
        q.text = term.into();
        q.matching = mode;
        q.count = crate::Count::Exact;
        let got: Vec<_> = db
            .search(&q)
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.key.id)
            .collect();
        let term = crate::index::fold(term);
        let mut expected: Vec<String> = docs
            .iter()
            .filter(|(_, title, body)| {
                [title, body].iter().any(|f| {
                    crate::index::fold(f)
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| match mode {
                            crate::Match::Word => w == term,
                            _ => !w.is_empty() && w.starts_with(&term),
                        })
                })
            })
            .map(|(id, _, _)| id.to_string())
            .collect();
        expected.sort();
        assert_eq!(got, expected, "{term} {mode:?}");
    }
}
