//! SEG06 packed postings: mixed SEG05/SEG06 runs, damaged SEG06 caches, and
//! a build without the feature meeting a SEG06 cache. `.fdb`/`.ready` stay
//! the source of truth throughout; `.idx` is only ever rebuilt from them.
#![cfg(feature = "bounded-engine")]
#[cfg(feature = "compressed-postings")]
use siftwake::Error;
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Guard, Key, Mutation, Query};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("fdb-packed-{}-{nonce}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let target = self.0.canonicalize().unwrap();
        assert!(
            target.starts_with(root)
                && target
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("fdb-packed-")
        );
        std::fs::remove_dir_all(target).unwrap();
    }
}

/// Words that are not substrings of each other, so a word query's expected
/// hits are exactly the documents whose text contains that token.
const WORDS: &[&str] = &["ortak", "zeytin", "limon", "kartal", "pusula"];
type Model = BTreeMap<String, String>;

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

/// Every document has "ortak" (a posting of more than one 128-id block once
/// there are >128 documents); the other words are spread with different gaps.
fn text(n: u64, round: u64) -> String {
    let mut t = vec!["ortak".to_string(), format!("tekil{n:04}r{round}")];
    for (w, word) in WORDS.iter().enumerate().skip(1) {
        if (n + round).is_multiple_of(w as u64 + 1) {
            t.push((*word).into());
        }
    }
    t.join(" ")
}

fn commit_round(db: &mut Database, model: &mut Model, round: u64, docs: std::ops::Range<u64>) {
    let mut batch = Vec::new();
    for n in docs {
        let id = format!("{n:04}");
        let t = text(n, round);
        model.insert(id.clone(), t.clone());
        batch.push(put(&id, &t));
    }
    db.commit(batch).unwrap();
    db.flush().unwrap();
}

fn query(word: &str) -> Query {
    let mut q = Query::new("shared");
    q.collection = Some("files".into());
    q.text = word.into();
    q.limit = 1000;
    q
}

fn hits(db: &Database, word: &str) -> siftwake::Result<BTreeSet<String>> {
    Ok(db
        .search(&exact_count(&query(word)))?
        .hits
        .into_iter()
        .map(|d| d.document.key.id)
        .collect())
}

fn expected(model: &Model, word: &str) -> BTreeSet<String> {
    model
        .iter()
        .filter(|(_, t)| t.split(' ').any(|w| w == word))
        .map(|(id, _)| id.clone())
        .collect()
}

/// Words checked after every step: each shared word plus a few single-hit words.
fn probes(model: &Model) -> Vec<String> {
    let mut words: Vec<String> = WORDS.iter().map(|w| (*w).to_string()).collect();
    words.extend(
        model
            .values()
            .step_by(37)
            .map(|t| t.split(' ').nth(1).unwrap().to_string()),
    );
    words
}

fn assert_model(db: &Database, model: &Model) {
    for word in probes(model) {
        assert_eq!(hits(db, &word).unwrap(), expected(model, &word), "{word}");
    }
    for (id, t) in model.iter().step_by(17) {
        let got = db.get(&Key::new("shared", "files", id)).unwrap().unwrap();
        assert_eq!(&got.document.text, t);
    }
}

/// Main run indexes (not seals, MET04, word or order caches).
fn run_indexes(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "idx")
                && p.file_stem().unwrap().to_string_lossy().starts_with("run-")
                && !p.file_stem().unwrap().to_string_lossy().contains('.')
        })
        .collect();
    found.sort();
    found
}

#[cfg(feature = "compressed-postings")]
fn magic(path: &Path) -> [u8; 8] {
    std::fs::read(path).unwrap()[..8].try_into().unwrap()
}

fn sources(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "fdb" || e == "ready"))
        .map(|p| {
            let b = std::fs::read(&p).unwrap();
            (p, b)
        })
        .collect();
    files.sort();
    files
}

/// Footer: magic(8) directory(8) .. prefix CRC at 24, footer CRC at 28.
fn refresh_crcs(bytes: &mut [u8]) {
    let footer = bytes.len() - 32;
    let prefix = crc32fast::hash(&bytes[..footer]);
    bytes[footer + 24..footer + 28].copy_from_slice(&prefix.to_le_bytes());
    let checksum = crc32fast::hash(&bytes[footer..footer + 28]);
    bytes[footer + 28..].copy_from_slice(&checksum.to_le_bytes());
}

/// SEG05 runs left by an earlier build, new SEG06 runs on top, then merges
/// that read both: results equal the model at every step and the merged
/// output is SEG06.
#[cfg(feature = "compressed-postings")]
#[test]
fn seg05_runs_and_new_seg06_runs_merge_to_seg06_with_equal_results() {
    let t = Temp::new();
    let mut model = Model::new();
    {
        let mut db = Database::open_with_options(
            &t.0,
            siftwake::Options {
                check: siftwake::Check::Strict,
                ..siftwake::Options::default()
            },
        )
        .unwrap();
        commit_round(&mut db, &mut model, 0, 0..300);
        commit_round(&mut db, &mut model, 1, 150..400);
    }
    assert!(run_indexes(&t.0).iter().all(|p| &magic(p) == b"FDBSEG06"));
    // Turn every run into SEG05, as a database written without the feature.
    Database::open_with_options(
        &t.0,
        siftwake::Options {
            check: siftwake::Check::Strict,
            ..siftwake::Options::default()
        },
    )
    .unwrap()
    .repack_index_cache(siftwake::IndexCacheLayout::BinarySourceReferences)
    .unwrap();
    let old = run_indexes(&t.0);
    assert!(old.len() >= 2);
    assert!(old.iter().all(|p| &magic(p) == b"FDBSEG05"));
    assert_model(
        &Database::open_with_options(
            &t.0,
            siftwake::Options {
                check: siftwake::Check::Strict,
                ..siftwake::Options::default()
            },
        )
        .unwrap(),
        &model,
    );
    assert_model(&Database::open(&t.0).unwrap(), &model);

    // New writes: overwrites, deletes and new documents land in SEG06 runs.
    {
        let mut db = Database::open(&t.0).unwrap();
        commit_round(&mut db, &mut model, 2, 350..520);
        let mut batch = Vec::new();
        for n in (0..520).step_by(11) {
            let id = format!("{n:04}");
            model.remove(&id);
            batch.push(Mutation::Delete {
                key: Key::new("shared", "files", &id),
                guard: Guard::Any,
            });
        }
        db.commit(batch).unwrap();
        db.flush().unwrap();
        let magics: BTreeSet<_> = run_indexes(&t.0).iter().map(|p| magic(p)).collect();
        assert!(magics.contains(b"FDBSEG05") && magics.contains(b"FDBSEG06"));
        assert_model(&db, &model);
        let source = sources(&t.0);
        // Merge mixed inputs.
        db.compact().unwrap();
        db.wait_for_compaction().unwrap();
        assert_model(&db, &model);
        db.maintain_idle().unwrap();
        assert_model(&db, &model);
        // A merge only adds sources; the ones it read are unchanged until
        // reclaimed.
        for (path, bytes) in source {
            if path.exists() {
                assert_eq!(std::fs::read(&path).unwrap(), bytes, "{path:?}");
            }
        }
    }
    // Strict open reclaims merged inputs; what is left was written now.
    let db = Database::open_with_options(
        &t.0,
        siftwake::Options {
            check: siftwake::Check::Strict,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    assert_model(&db, &model);
    db.check_integrity().unwrap();
    drop(db);
    let live = run_indexes(&t.0);
    assert!(
        live.iter().all(|p| !old.contains(p)),
        "old runs were merged"
    );
    assert!(live.iter().all(|p| &magic(p) == b"FDBSEG06"), "{live:?}");
    assert_model(&Database::open(&t.0).unwrap(), &model);
}

/// One run of 200 documents: "ortak" has two packed blocks and a table.
#[cfg(feature = "compressed-postings")]
fn single_seg06_run(t: &Temp) -> (Model, PathBuf, Vec<u8>) {
    let mut model = Model::new();
    let mut db = Database::open_with_options(
        &t.0,
        siftwake::Options {
            check: siftwake::Check::Strict,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    commit_round(&mut db, &mut model, 0, 0..200);
    drop(db);
    let index = run_indexes(&t.0);
    assert_eq!(index.len(), 1);
    let bytes = std::fs::read(&index[0]).unwrap();
    assert_eq!(&bytes[..8], b"FDBSEG06");
    (model, index[0].clone(), bytes)
}

/// Shared and single-hit words; full model checks per byte are too slow.
#[cfg(feature = "compressed-postings")]
fn quick_probes(model: &Model) -> Vec<(String, BTreeSet<String>)> {
    ["ortak", "limon", "pusula", "tekil0007r0", "tekil0199r0"]
        .into_iter()
        .map(|w| (w.to_string(), expected(model, w)))
        .collect()
}

/// Torn or bit-flipped SEG06 cache: strict open rebuilds it from the source
/// and returns the model; sealed open either returns the model or reports
/// `Corrupt` from the read that reaches the damage. Sources never change.
#[cfg(feature = "compressed-postings")]
#[test]
fn torn_or_flipped_seg06_cache_is_rebuilt_or_reported_never_wrong() {
    let t = Temp::new();
    let (model, path, original) = single_seg06_run(&t);
    // Leave a seal so the default open is a sealed open.
    drop(Database::open(&t.0).unwrap());
    let probes = quick_probes(&model);
    let source = sources(&t.0);
    let footer = original.len() - 32;
    let directory = u64::from_le_bytes(original[footer + 8..footer + 16].try_into().unwrap());
    // Each damage costs two cache rebuilds (~150 ms each here), so positions
    // are sampled: every 97th byte of the posting data (blocks and tables),
    // every 401st elsewhere, the whole footer, cuts every 389th byte plus the
    // last 12. FDB_TEST_FULL_SWEEP=1 checks every byte and every cut.
    let full = std::env::var_os("FDB_TEST_FULL_SWEEP").is_some();
    let (data_step, other_step, cut_step) = if full { (1, 1, 1) } else { (97, 401, 389) };
    let positions: Vec<usize> = (0..original.len())
        .filter(|&at| {
            ((28..directory as usize).contains(&at) && at.is_multiple_of(data_step))
                || at.is_multiple_of(other_step)
                || at >= footer
        })
        .collect();
    let check = |damaged: &[u8], what: &str| {
        std::fs::write(&path, damaged).unwrap();
        match Database::open(&t.0) {
            Ok(db) => {
                for (word, want) in &probes {
                    match hits(&db, word) {
                        Ok(got) => assert_eq!(&got, want, "{what}: {word}"),
                        Err(Error::Corrupt(_)) => {}
                        Err(e) => panic!("{what}: {word}: {e}"),
                    }
                }
            }
            Err(Error::Corrupt(_)) => {}
            Err(e) => panic!("{what}: {e}"),
        }
        std::fs::write(&path, damaged).unwrap();
        let db = Database::open_with_options(
            &t.0,
            siftwake::Options {
                check: siftwake::Check::Strict,
                ..siftwake::Options::default()
            },
        )
        .unwrap();
        for (word, want) in &probes {
            assert_eq!(&hits(&db, word).unwrap(), want, "{what}: strict {word}");
        }
    };
    for cut in (0..original.len())
        .step_by(cut_step)
        .chain(original.len() - 12..original.len())
    {
        check(&original[..cut], &format!("cut {cut}"));
    }
    for &at in &positions {
        let mut bytes = original.clone();
        bytes[at] ^= 1;
        check(&bytes, &format!("flip {at}"));
    }
    assert_eq!(sources(&t.0), source);
}

/// Posting damage behind a valid file CRC: no panic, only `Corrupt` errors,
/// and no hit for a document that does not contain the word (results are
/// confirmed against the source). The rebuilt cache restores the model.
#[cfg(feature = "compressed-postings")]
#[test]
fn crc_valid_packed_posting_damage_fails_closed() {
    let t = Temp::new();
    let (model, path, original) = single_seg06_run(&t);
    let probes = quick_probes(&model);
    let source = sources(&t.0);
    let footer = original.len() - 32;
    let directory =
        u64::from_le_bytes(original[footer + 8..footer + 16].try_into().unwrap()) as usize;
    let mut reported = 0;
    // Every 11th posting byte (every byte with FDB_TEST_FULL_SWEEP=1), three
    // changes each: low bit, continuation bit, all bits.
    let step = if std::env::var_os("FDB_TEST_FULL_SWEEP").is_some() {
        1
    } else {
        11
    };
    for at in (28..directory).step_by(step) {
        for change in [0x01u8, 0x80, 0xff] {
            let mut bytes = original.clone();
            bytes[at] ^= change;
            refresh_crcs(&mut bytes);
            std::fs::write(&path, &bytes).unwrap();
            let db = match Database::open_with_options(
                &t.0,
                siftwake::Options {
                    check: siftwake::Check::Strict,
                    ..siftwake::Options::default()
                },
            ) {
                Ok(db) => db,
                Err(Error::Corrupt(_)) => {
                    reported += 1;
                    continue;
                }
                Err(e) => panic!("byte {at} ^ {change:#x}: {e}"),
            };
            for (word, want) in &probes {
                match hits(&db, word) {
                    Ok(got) => assert!(got.is_subset(want), "byte {at} ^ {change:#x}: {word}"),
                    Err(Error::Corrupt(_)) => reported += 1,
                    Err(e) => panic!("byte {at} ^ {change:#x}: {word}: {e}"),
                }
            }
        }
    }
    assert!(reported > 0, "malformed postings are reported");
    std::fs::remove_file(&path).unwrap();
    let db = Database::open_with_options(
        &t.0,
        siftwake::Options {
            check: siftwake::Check::Strict,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    assert_model(&db, &model);
    drop(db);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "rebuilt byte for byte"
    );
    assert_eq!(sources(&t.0), source);
}

/// A build without the feature (older or rolled back) meets a SEG06 cache:
/// the unknown cache layout is rebuilt from the source as SEG05; sources and
/// results are unchanged. Simulated by giving a valid SEG05 file the SEG06
/// magic with valid CRCs.
#[cfg(not(feature = "compressed-postings"))]
#[test]
fn build_without_the_feature_rebuilds_a_seg06_cache_from_source() {
    let t = Temp::new();
    let mut model = Model::new();
    {
        let mut db = Database::open_with_options(
            &t.0,
            siftwake::Options {
                check: siftwake::Check::Strict,
                ..siftwake::Options::default()
            },
        )
        .unwrap();
        commit_round(&mut db, &mut model, 0, 0..200);
    }
    drop(Database::open(&t.0).unwrap());
    let path = run_indexes(&t.0).pop().unwrap();
    let original = std::fs::read(&path).unwrap();
    assert_eq!(&original[..8], b"FDBSEG05");
    let source = sources(&t.0);
    fn open_strict(dir: &Path) -> siftwake::Result<Database> {
        Database::open_with_options(
            dir,
            siftwake::Options {
                check: siftwake::Check::Strict,
                ..siftwake::Options::default()
            },
        )
    }
    for open in [Database::open, open_strict] {
        let mut bytes = original.clone();
        bytes[..8].copy_from_slice(b"FDBSEG06");
        let footer = bytes.len() - 32;
        bytes[footer..footer + 8].copy_from_slice(b"FDBEND06");
        refresh_crcs(&mut bytes);
        std::fs::write(&path, &bytes).unwrap();
        let db = open(&t.0).unwrap();
        assert_model(&db, &model);
        drop(db);
        assert_eq!(std::fs::read(&path).unwrap(), original, "rebuilt as SEG05");
    }
    assert_eq!(sources(&t.0), source);
}

/// Key order with an exact count: the checked full path.
fn exact_count(q: &siftwake::Query) -> siftwake::Query {
    let mut q = q.clone();
    q.count = siftwake::Count::Exact;
    q
}
