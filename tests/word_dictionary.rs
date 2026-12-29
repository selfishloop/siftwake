//! Experimental word dictionary: same results as the trigram path and a
//! brute-force model, and a damaged or stale cache never changes results.
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Guard, Key, Mutation, Query};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-words-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const WORDS: &[&str] = &[
    "kendisine",
    "çıkacağını",
    "İstanbul",
    "ışık",
    "ormanların",
    "Yanıklarda",
    "olduğu",
    "büyük",
    "ve",
    "ama",
    "zafer",
    "güzeli",
    "şeyler",
    "ÇALIŞMALARIYLA",
    "İnternetten",
    "hazinem",
    "furlong",
    "a-b",
    "x",
    "Iğdır",
    "ölümü",
];

const QUERIES: &[&str] = &[
    "kendi",
    "çıkacak",
    "kendisine çıkacağını",
    "istanbul",
    "ISIK",
    "ışık",
    "orman",
    "yanık",
    "olduğu büyük",
    "güzeli zafer",
    "ve",
    "a-b",
    "-b",
    "zafer,",
    "lar",
    "qqqq",
    "İnternetten hazinem",
    "şey ve",
    "çalışma",
    "ığd",
    "ölüm x",
    "ler ışı",
];

fn fold(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            match c {
                'İ' | 'ı' => 'i',
                'Ş' | 'ş' => 's',
                'Ğ' | 'ğ' => 'g',
                'Ç' | 'ç' => 'c',
                'Ö' | 'ö' => 'o',
                'Ü' | 'ü' => 'u',
                x => x,
            }
            .to_lowercase()
        })
        .collect()
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn text(rng: &mut Rng, words: usize) -> String {
    let mut out = String::new();
    for n in 0..words {
        if n > 0 {
            out.push(if rng.pick(9) == 0 { '\n' } else { ' ' });
        }
        out.push_str(WORDS[rng.pick(WORDS.len())]);
        match rng.pick(7) {
            0 => out.push(','),
            1 => out.push('.'),
            2 => out.push_str(WORDS[rng.pick(WORDS.len())]),
            _ => {}
        }
    }
    out
}

fn put(id: &str, title: String, text: String) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", id),
            title,
            text,
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    }
}

type Model = BTreeMap<String, (String, String)>;

/// Several runs with replacements and tombstones, then unflushed delta rows.
/// No word dictionaries: the tests build them with `prepare_word_indexes`.
fn populate(dir: &Path, seed: u64) -> Model {
    let mut db = Database::open_with_options(
        dir,
        siftwake::Options {
            derived_indexes: false,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    let mut rng = Rng(seed);
    let mut model = Model::new();
    for round in 0..4 {
        let mut batch = Vec::new();
        for _ in 0..90 {
            let id = format!("{:04}", rng.pick(160));
            if round > 0 && rng.pick(6) == 0 && model.contains_key(&id) {
                model.remove(&id);
                batch.push(Mutation::Delete {
                    key: Key::new("shared", "files", &id),
                    guard: Guard::Any,
                });
                continue;
            }
            let words = 1 + rng.pick(3);
            let title = text(&mut rng, words);
            let words = 3 + rng.pick(40);
            let body = text(&mut rng, words);
            model.insert(id.clone(), (title.clone(), body.clone()));
            batch.push(put(&id, title, body));
        }
        // Keep the last mutation per key so the batch is valid.
        let mut last = BTreeMap::new();
        for m in batch {
            let k = match &m {
                Mutation::Put { document, .. } => document.key.id.clone(),
                Mutation::Delete { key, .. } => key.id.clone(),
            };
            last.insert(k, m);
        }
        db.commit(last.into_values().collect::<Vec<_>>()).unwrap();
        db.flush().unwrap();
    }
    model
}

fn expected(model: &Model, q: &str) -> Vec<String> {
    let terms: Vec<String> = q.split_whitespace().map(fold).collect();
    model
        .iter()
        .filter(|(_, (title, body))| {
            let (t, b) = (fold(title), fold(body));
            terms
                .iter()
                .all(|term| t.contains(term) || b.contains(term))
        })
        .map(|(k, _)| k.clone())
        .collect()
}

fn query(text: &str, limit: usize) -> Query {
    let mut q = substring_query("shared");
    q.collection = Some("files".into());
    q.text = text.into();
    q.limit = limit;
    q
}

type Answers = Vec<(Vec<String>, Vec<String>, Vec<String>)>;

fn answers(db: &Database) -> Answers {
    QUERIES
        .iter()
        .map(|q| {
            let exact: Vec<String> = db
                .search(&exact_count(&query(q, 200)))
                .unwrap()
                .hits
                .into_iter()
                .map(|d| d.key.id)
                .collect();
            let first: Vec<String> = db
                .search(&query(q, 7))
                .unwrap()
                .hits
                .into_iter()
                .map(|d| d.key.id)
                .collect();
            let hybrid: Vec<String> = db
                .search(&query(q, 9))
                .unwrap()
                .hits
                .into_iter()
                .map(|d| d.key.id)
                .collect();
            (exact, first, hybrid)
        })
        .collect()
}

fn words_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_str().is_some_and(|s| s.ends_with(".words.idx")))
        .collect();
    out.sort();
    out
}

#[test]
fn dictionary_results_equal_trigram_path_and_brute_force() {
    for seed in [1, 7, 42] {
        let t = Temp::new();
        let model = populate(&t.0, seed);
        let mut db = Database::open(&t.0).unwrap();
        assert_eq!(db.stats().unwrap().word_index_bytes, 0);
        let baseline = answers(&db);
        for (n, q) in QUERIES.iter().enumerate() {
            let want = expected(&model, q);
            assert_eq!(baseline[n].0, want, "baseline exact {q}");
            assert_eq!(
                baseline[n].1,
                want[..want.len().min(7)],
                "baseline first {q}"
            );
            assert_eq!(
                baseline[n].2,
                want[..want.len().min(9)],
                "baseline hybrid {q}"
            );
        }
        let report = db.prepare_word_indexes().unwrap();
        assert!(report.runs > 0);
        assert_eq!(report.ready_after_reopen, report.runs);
        assert_eq!(report.attached, 0);
        // This handle keeps its trigram choice.
        assert_eq!(db.stats().unwrap().word_index_bytes, 0);
        assert_eq!(answers(&db), baseline);
        drop(db);

        let mut db = Database::open(&t.0).unwrap();
        assert!(db.stats().unwrap().word_index_bytes > 0);
        assert_eq!(answers(&db), baseline, "seed {seed}");
        // A commit writes its run's word records; substring terms of the new
        // run stay on the trigram path.
        db.commit(vec![put(
            "9999",
            "yeni".into(),
            "kendisine çıkacağını ışık".into(),
        )])
        .unwrap();
        let page = db
            .search(&exact_count(&query("kendisine çıkacağını", 200)))
            .unwrap();
        assert!(page.hits.iter().any(|d| d.key.id == "9999"));
        let again = db.prepare_word_indexes().unwrap();
        assert_eq!(again.attached, again.runs);
        assert_eq!(again.built.documents, 0);
    }
}

#[test]
fn damaged_stale_or_truncated_dictionary_never_changes_results() {
    let t = Temp::new();
    populate(&t.0, 3);
    let mut db = Database::open(&t.0).unwrap();
    let baseline = answers(&db);
    db.prepare_word_indexes().unwrap();
    drop(db);
    let files = words_files(&t.0);
    assert!(files.len() >= 2);
    let original: Vec<Vec<u8>> = files.iter().map(|p| fs::read(p).unwrap()).collect();

    // Header damage: the cache is ignored at open.
    let mut bytes = original[0].clone();
    bytes[20] ^= 0x10;
    fs::write(&files[0], &bytes).unwrap();
    let db = Database::open(&t.0).unwrap();
    assert_eq!(answers(&db), baseline);
    drop(db);

    // Stale binding: another run's dictionary under this run's name.
    fs::write(&files[0], &original[1]).unwrap();
    let db = Database::open(&t.0).unwrap();
    assert_eq!(answers(&db), baseline);
    drop(db);

    // Interrupted copy: a truncated file is ignored.
    fs::write(&files[0], &original[0][..original[0].len() / 2]).unwrap();
    let db = Database::open(&t.0).unwrap();
    assert_eq!(answers(&db), baseline);
    drop(db);

    // Data block damage after a valid header: found by the first covered
    // query, which marks the dictionary damaged and answers again without
    // it. Never unchecked candidates, never a corrupt database.
    for (path, bytes) in files.iter().zip(&original) {
        fs::write(path, bytes).unwrap();
    }
    for (path, bytes) in files.iter().zip(&original) {
        let mut damaged = bytes.clone();
        damaged[200] ^= 0x01;
        fs::write(path, &damaged).unwrap();
    }
    let db = Database::open(&t.0).unwrap();
    let before = db.stats().unwrap().word_index_bytes;
    assert!(before > 0);
    assert_eq!(answers(&db), baseline);
    assert!(
        db.stats().unwrap().word_index_bytes < before,
        "a damaged dictionary is no longer counted"
    );
    // Short terms never use the dictionary.
    assert_eq!(
        db.search(&exact_count(&query("ve", 200)))
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.key.id)
            .collect::<Vec<_>>(),
        baseline[QUERIES.iter().position(|q| *q == "ve").unwrap()].0
    );
    drop(db);

    // Deleting the cache restores the trigram path, and it can be rebuilt.
    for path in &files {
        fs::remove_file(path).unwrap();
    }
    let mut db = Database::open(&t.0).unwrap();
    assert_eq!(db.stats().unwrap().word_index_bytes, 0);
    assert_eq!(answers(&db), baseline);
    db.prepare_word_indexes().unwrap();
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert!(db.stats().unwrap().word_index_bytes > 0);
    assert_eq!(answers(&db), baseline);
}

#[test]
fn compaction_drops_dictionaries_of_retired_runs_and_results_stay_equal() {
    let t = Temp::new();
    populate(&t.0, 11);
    let mut db = Database::open(&t.0).unwrap();
    let baseline = answers(&db);
    db.prepare_word_indexes().unwrap();
    drop(db);
    let mut db = Database::open(&t.0).unwrap();
    assert!(db.stats().unwrap().word_index_bytes > 0);
    db.compact().unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(answers(&db), baseline);
    drop(db);
    let mut db = Database::open(&t.0).unwrap();
    assert_eq!(answers(&db), baseline);
    let report = db.prepare_word_indexes().unwrap();
    drop(db);
    // Only live runs keep a dictionary after cleanup.
    let db = Database::open(&t.0).unwrap();
    assert_eq!(answers(&db), baseline);
    assert!(words_files(&t.0).len() as u64 <= report.runs);
}

fn ids(page: Vec<siftwake::Hit>) -> Vec<String> {
    page.into_iter().map(|d| d.key.id).collect()
}

#[test]
fn cost_rule_uses_dictionary_for_exact_and_trigram_for_cheap_first_pages() {
    let t = Temp::new();
    let mut db = Database::open_with_options(
        &t.0,
        siftwake::Options {
            derived_indexes: false,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    // 300 documents carry one distinct azqx* token among unique fillers,
    // so the token records span several 64 KiB blocks and sort first.
    let docs: Vec<Mutation> = (0..600)
        .map(|d| {
            let mut text: Vec<String> = (0..60).map(|i| format!("f{d}x{i}")).collect();
            if d < 300 {
                text.push(format!("azqx{d}"));
            }
            put(&format!("{d:04}"), String::new(), text.join(" "))
        })
        .collect();
    db.commit(docs).unwrap();
    db.flush().unwrap();
    let exact = ids(db.search(&exact_count(&query("zqx", 500))).unwrap().hits);
    let first = ids(db.search(&query("zqx", 3)).unwrap().hits);
    assert_eq!(exact.len(), 300);
    db.prepare_word_indexes().unwrap();
    drop(db);
    let files = words_files(&t.0);
    assert_eq!(files.len(), 1);
    // Damage only blocks wholly inside the slot lists and word blocks; the gram
    // directory that every planning decision reads stays intact.
    let mut bytes = fs::read(&files[0]).unwrap();
    let records_end = u64::from_le_bytes(bytes[80..88].try_into().unwrap()) as usize;
    let mut damaged = 0;
    let mut block = 128;
    while block + 65536 <= records_end {
        bytes[block + 10] ^= 0x01;
        damaged += 1;
        block += 65536;
    }
    assert!(damaged >= 2, "test layout needs several record blocks");
    fs::write(&files[0], bytes).unwrap();
    let db = Database::open(&t.0).unwrap();
    assert!(db.stats().unwrap().word_index_bytes > 0);
    let before = db.stats().unwrap().word_index_bytes;
    // A three-hit first page of a 300-document term stays on early exit:
    // it reads no damaged block.
    assert_eq!(ids(db.search(&query("zqx", 3)).unwrap().hits), first);
    assert_eq!(ids(db.search(&query("zqx", 3)).unwrap().hits), first);
    assert_eq!(db.stats().unwrap().word_index_bytes, before);
    // Counting every match reads token records: the dictionary is chosen,
    // its damage found and the count answered without it.
    assert_eq!(
        ids(db.search(&exact_count(&query("zqx", 500))).unwrap().hits),
        exact
    );
    assert!(
        db.stats().unwrap().word_index_bytes < before,
        "dictionary chosen"
    );
}

#[test]
fn unknown_dictionary_version_is_ignored() {
    let t = Temp::new();
    populate(&t.0, 9);
    let mut db = Database::open(&t.0).unwrap();
    let baseline = answers(&db);
    db.prepare_word_indexes().unwrap();
    drop(db);
    let files = words_files(&t.0);
    for (n, path) in files.iter().enumerate() {
        let mut bytes = fs::read(path).unwrap();
        assert_eq!(&bytes[..8], b"SWWRD007");
        // Alternate between an older version and a newer version tag.
        let (magic, version) = if n % 2 == 0 {
            (b"SWWRD006", 6u32)
        } else {
            (b"SWWRD008", 8u32)
        };
        bytes[..8].copy_from_slice(magic);
        bytes[8..12].copy_from_slice(&version.to_le_bytes());
        let header = crc32fast::hash(&bytes[..124]);
        bytes[124..128].copy_from_slice(&header.to_le_bytes());
        fs::write(path, bytes).unwrap();
    }
    let mut db = Database::open(&t.0).unwrap();
    assert_eq!(db.stats().unwrap().word_index_bytes, 0);
    assert_eq!(answers(&db), baseline);
    // Rebuilding replaces each stale file with the current version.
    let report = db.prepare_word_indexes().unwrap();
    assert!(report.built.documents > 0);
    drop(db);
    for path in &files {
        assert_eq!(&fs::read(path).unwrap()[..8], b"SWWRD007");
    }
    let db = Database::open(&t.0).unwrap();
    assert!(db.stats().unwrap().word_index_bytes > 0);
    assert_eq!(answers(&db), baseline);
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

/// Repeated word searches read each run's dictionary through a mapped view
/// on Windows (mapped after 64 positional reads): while the database is open,
/// the system refuses to shorten a dictionary file; after close the view is
/// gone and it allows it.
#[cfg(windows)]
#[test]
fn word_searches_read_dictionaries_through_mapped_views() {
    let t = Temp::new();
    let model = populate(&t.0, 5);
    let mut db = Database::open(&t.0).unwrap();
    db.prepare_word_indexes().unwrap();
    drop(db);
    let files = words_files(&t.0);
    assert!(files.len() >= 2);
    // Opened before the database, which otherwise refuses any writer.
    let writers: Vec<fs::File> = files
        .iter()
        .map(|p| fs::OpenOptions::new().write(true).open(p).unwrap())
        .collect();
    let shrink = |f: &fs::File| {
        let len = f.metadata().unwrap().len();
        f.set_len(len - 1).map_err(|e| e.raw_os_error())
    };
    let db = Database::open(&t.0).unwrap();
    let word = fold(WORDS[6]);
    let mut q = siftwake::Query::new("shared");
    q.collection = Some("files".into());
    q.matching = siftwake::Match::Word;
    q.text = word.clone();
    q.limit = 200;
    q.count = siftwake::Count::Exact;
    // Every search reads each run's dictionary at least once.
    for _ in 0..65 {
        let page = db.search(&q).unwrap();
        assert!(!page.hits.is_empty(), "{word} occurs in the model");
    }
    assert!(
        model
            .values()
            .any(|(t, b)| fold(t).contains(&word) || fold(b).contains(&word))
    );
    // ERROR_USER_MAPPED_FILE
    for file in &writers {
        assert_eq!(shrink(file), Err(Some(1224)), "{file:?}");
    }
    drop(db);
    for file in &writers {
        assert_eq!(shrink(file), Ok(()), "{file:?}");
    }
}

/// The child of `a_cache_shortened_under_a_reader_costs_the_process_not_the_data`.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "started by its parent test"]
fn shortened_cache_child() {
    let Ok(dir) = std::env::var("SIFTWAKE_TEST_SHORTENED") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let db = Database::open(&dir).unwrap();
    // Enough reads for the files to be mapped.
    let before = answers(&db);
    for _ in 0..5 {
        assert_eq!(answers(&db), before);
    }
    for path in words_files(&dir) {
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(0)
            .unwrap();
    }
    fs::write(dir.join("shortened"), b"").unwrap();
    let after = answers(&db);
    // Not reached; a wrong answer would be worse than the signal.
    std::process::exit(if after == before { 0 } else { 3 });
}

/// Linux maps derived files. Another program that shortens one in place ends
/// this process (SIGBUS); it gets no wrong answer, the sources are untouched,
/// and the next open answers from them.
#[cfg(target_os = "linux")]
#[test]
fn a_cache_shortened_under_a_reader_costs_the_process_not_the_data() {
    use std::os::unix::process::ExitStatusExt;
    const SIGBUS: i32 = 7;
    let t = Temp::new();
    populate(&t.0, 11);
    let mut db = Database::open(&t.0).unwrap();
    let baseline = answers(&db);
    db.prepare_word_indexes().unwrap();
    drop(db);
    let sources = || -> BTreeMap<PathBuf, Vec<u8>> {
        fs::read_dir(&t.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "swdb" || e == "ready"))
            .map(|p| (p.clone(), fs::read(p).unwrap()))
            .collect()
    };
    let before = sources();
    assert!(!before.is_empty());
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "shortened_cache_child", "--ignored"])
        .env("SIFTWAKE_TEST_SHORTENED", &t.0)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(t.0.join("shortened").exists());
    assert_eq!(status.signal(), Some(SIGBUS), "{status}");
    fs::remove_file(t.0.join("shortened")).unwrap();
    assert!(sources() == before);
    let mut db = Database::open(&t.0).unwrap();
    assert_eq!(answers(&db), baseline);
    db.prepare_word_indexes().unwrap();
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert!(db.stats().unwrap().word_index_bytes > 0);
    assert_eq!(answers(&db), baseline);
}
