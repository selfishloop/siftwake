//! Compressed source payloads (LZ4): every write, merge, reopen and read
//! path returns the written documents; damage to a compressed payload is
//! reported, never served; a killed commit stays atomic.
use super::*;
use crate::reclaim::tests::Temp;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Compressible text of about `words` words, unique to `n`.
fn prose(n: usize, words: usize) -> String {
    const VOCAB: [&str; 12] = [
        "İstanbul'un",
        "kitaplarımızdan",
        "ŞİRKET",
        "çıkacağını",
        "rapor2024",
        "ışık",
        "東京",
        "Ankara'nın",
        "ve",
        "bir",
        "deniz",
        "kartal",
    ];
    let mut out = format!("belge{n} ");
    for i in 0..words {
        out.push_str(VOCAB[(i * 7 + n) % VOCAB.len()]);
        out.push(' ');
    }
    out
}

/// `chars` pseudo-random CJK characters: LZ4 finds nothing to share.
fn noise(n: usize, chars: usize) -> String {
    let mut state = 0x9e37_79b9_7f4a_7c15u64 ^ n as u64;
    (0..chars)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            char::from_u32(0x4e00 + (state % 0x5000) as u32).unwrap()
        })
        .collect()
}

pub(super) fn document(n: usize) -> crate::Document {
    let text = match n % 5 {
        0 => format!("kısa {n}"),                           // under 128 bytes: raw
        1 => prose(n, 200),                                 // compressed
        2 => format!("{} {}", prose(n, 3), noise(n, 1500)), // does not shrink: raw
        3 => prose(n, 3000),                                // compressed
        _ => prose(n, 40_000),                              // over 256 KiB: raw
    };
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("n".into(), serde_json::json!(n));
    crate::Document {
        key: Key::new("shared", "texts", &format!("{n:03}")),
        title: format!("Başlık {n}"),
        text,
        fields,
        // The key and a link share bytes; the noise document has no link.
        links: if n % 5 == 2 {
            vec![]
        } else {
            vec![Key::new("shared", "texts", "000")]
        },
    }
}

pub(super) fn put(n: usize) -> Mutation {
    Mutation::Put {
        document: document(n),
        guard: Guard::Any,
    }
}

/// The documents a source file holds: payload offset and stored bytes.
pub(super) fn payloads(path: &Path) -> Vec<(usize, Vec<u8>)> {
    let bytes = std::fs::read(path).unwrap();
    let mut file = crate::durable::File::open(path).unwrap();
    let scan = format::scan::scan(&mut file, bytes.len() as u64, true).unwrap();
    (scan.found.iter().filter(|f| f.tag == 0))
        .map(|f| {
            let at = f.offset as usize;
            (at, bytes[at..at + f.len as usize].to_vec())
        })
        .collect()
}

fn source_bytes(dir: &Path) -> (u64, usize) {
    let mut total = 0;
    let mut compressed = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "swdb") {
            total += std::fs::metadata(&path).unwrap().len();
            compressed += (payloads(&path).iter())
                .filter(|(_, bytes)| crate::payload::is_compressed(bytes))
                .count();
        }
    }
    (total, compressed)
}

/// Every document reads back equal, and word and prefix pages find each one.
pub(super) fn check(db: &mut Database, count: usize) {
    for n in 0..count {
        let key = Key::new("shared", "texts", &format!("{n:03}"));
        let stored = db.get(&key).unwrap().unwrap();
        assert_eq!(stored.document, document(n), "{n}");
    }
    for (term, mode) in [
        ("belge7", crate::Match::Word),
        ("kitap", crate::Match::Prefix),
        ("deniz", crate::Match::Word),
        ("kartal", crate::Match::Substring),
    ] {
        let mut q = Query::new("shared");
        q.text = term.into();
        q.matching = mode;
        q.count = crate::Count::Exact;
        q.limit = 1000;
        let got: Vec<_> = db
            .search(&q)
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.key.id)
            .collect();
        let expected: Vec<_> = (0..count)
            .filter(|&n| {
                let d = document(n);
                let words = crate::index::fold(&format!("{} {}", d.title, d.text));
                let term = crate::index::fold(term);
                words
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| match mode {
                        crate::Match::Word => w == term,
                        crate::Match::Prefix => w.starts_with(&term),
                        _ => w.contains(&term),
                    })
            })
            .map(|n| format!("{n:03}"))
            .collect();
        assert_eq!(got, expected, "{term} {mode:?}");
    }
}

#[test]
fn compressed_payloads_read_back_through_every_path() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    // Several commits: runs, then merges of runs.
    for chunk in 0..4 {
        db.commit((chunk * 10..chunk * 10 + 10).map(put).collect::<Vec<_>>())
            .unwrap();
    }
    check(&mut db, 40);
    let (_, compressed) = source_bytes(&temp.0);
    assert!(compressed >= 16, "{compressed} compressed payloads");
    // A resident WAL layer written by `flush`.
    db.commit((40..50).map(put).collect::<Vec<_>>()).unwrap();
    check(&mut db, 50);
    db.flush().unwrap();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    db.maintain_idle().unwrap();
    check(&mut db, 50);
    drop(db);
    let mut db = Database::open_with_options(
        &temp.0,
        crate::Options {
            check: crate::Check::Strict,
            ..crate::Options::default()
        },
    )
    .unwrap();
    check(&mut db, 50);
    // Compressed payloads stay compressed through merges.
    let (total, compressed) = source_bytes(&temp.0);
    assert!(compressed >= 20, "{compressed} compressed payloads");
    let raw: usize = (0..50)
        .map(|n| {
            crate::payload::encode(&StoredDocument {
                document: document(n),
                version: 1,
            })
            .unwrap()
            .len()
        })
        .sum();
    assert!(total < raw as u64, "source {total} raw {raw}");
}

/// Offset of the first LZ4 payload of a source.
fn lz4_payload(path: &Path) -> Option<usize> {
    (payloads(path).into_iter()).find_map(|(at, bytes)| (bytes[0] == 2).then_some(at))
}

#[test]
fn damaged_compressed_payload_is_reported_not_served() {
    let temp = Temp::new();
    let mut q = Query::new("shared");
    q.text = "kitap".into();
    q.matching = crate::Match::Prefix;
    q.limit = 1000;
    let mut found;
    {
        let mut db = Database::open(&temp.0).unwrap();
        db.commit((0..20).map(put).collect::<Vec<_>>()).unwrap();
        db.flush().unwrap();
        db.maintain_idle().unwrap();
        found = db.search(&q).unwrap().hits;
    }
    let sources: Vec<_> = std::fs::read_dir(&temp.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "swdb") && lz4_payload(p).is_some())
        .collect();
    assert_eq!(sources.len(), 1, "{sources:?}");
    let source = &sources[0];
    let mut bytes = std::fs::read(source).unwrap();
    let at = lz4_payload(source).unwrap();
    // One byte inside the LZ4 block, past the header.
    bytes[at + 24] ^= 0x20;
    std::fs::write(source, &bytes).unwrap();
    let db = Database::open(&temp.0).unwrap();
    let mut failed = 0;
    for n in 0..20 {
        let key = Key::new("shared", "texts", &format!("{n:03}"));
        match db.get(&key) {
            Ok(Some(stored)) => assert_eq!(stored.document, document(n)),
            Err(Error::Damaged(_)) => {
                found.retain(|hit| hit.key != key);
                failed += 1;
            }
            other => panic!("{n}: {other:?}"),
        }
    }
    assert_eq!(failed, 1);
    let page = db.search(&q).unwrap();
    assert_eq!((page.hits, page.damaged_skipped), (found, 1));
    drop(db);
    let strict = Database::open_with_options(
        &temp.0,
        crate::Options {
            check: crate::Check::Strict,
            ..crate::Options::default()
        },
    );
    assert!(
        matches!(strict, Err(Error::Corrupt(_))),
        "{:?}",
        strict.err()
    );
}

#[test]
fn compressed_header_damage_is_corrupt() {
    let stored = StoredDocument {
        document: document(3),
        version: 9,
    };
    let mut bytes = Vec::new();
    crate::payload::store_into(&stored, &mut bytes).unwrap();
    assert!(crate::payload::is_compressed(&bytes));
    assert_eq!(crate::payload::decode(&bytes).unwrap(), stored);
    // The tag, then the length of the compact form in three bytes.
    assert!(bytes[0] == 2 && bytes[1] & 128 != 0 && bytes[2] & 128 != 0 && bytes[3] < 128);
    let with = |at: usize, byte: u8| {
        let mut b = bytes.clone();
        b[at] = byte;
        b
    };
    for (name, damaged) in [
        ("other raw length", with(1, bytes[1] ^ 1)),
        ("raw length above the limit", with(3, 127)),
        ("raw length in too many bytes", with(3, 0)),
        ("another form", with(0, 3)),
        ("truncated block", bytes[..bytes.len() - 3].to_vec()),
        ("header only", bytes[..4].to_vec()),
    ] {
        assert!(
            matches!(crate::payload::decode(&damaged), Err(Error::Corrupt(_))),
            "{name}"
        );
        assert!(
            matches!(
                crate::binary_batch::decode_entry(0, &damaged),
                Err(Error::Corrupt(_))
            ),
            "{name}"
        );
    }
    // Short, incompressible and large payloads are stored as encoded.
    for n in [0, 2, 4] {
        let stored = StoredDocument {
            document: document(n),
            version: 1,
        };
        let mut bytes = Vec::new();
        crate::payload::store_into(&stored, &mut bytes).unwrap();
        assert!(!crate::payload::is_compressed(&bytes), "{n}");
        assert_eq!(bytes, crate::payload::encode(&stored).unwrap());
    }
}

/// Subprocess: a commit of compressed documents that parks while its word
/// dictionary is written.
#[test]
#[ignore = "subprocess helper, started by process_kill_during_compressed_commit"]
fn compressed_commit_child() {
    let _runs = super::streamed::RunCommits::new();
    let path = std::env::var_os("FDB_TEST_COMPRESSED_ROOT").unwrap();
    let mut db = Database::open(path).unwrap();
    db.commit((10..110).map(put).collect::<Vec<_>>()).unwrap();
    unreachable!("the parent kills this process before the commit returns");
}

#[test]
fn process_kill_during_compressed_commit_keeps_the_commit_atomic() {
    let _runs = super::streamed::RunCommits::new();
    let temp = Temp::new();
    {
        let mut db = Database::open(&temp.0).unwrap();
        db.commit((0..10).map(put).collect::<Vec<_>>()).unwrap();
    }
    let marker = temp.0.join("stage.marker");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "engine::compressed_tests::compressed_commit_child",
            "--ignored",
        ])
        .env("FDB_TEST_COMPRESSED_ROOT", &temp.0)
        .env("FDB_TEST_WORDS_MARKER", &marker)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !marker.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "child did not reach the dictionary write"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::remove_file(&marker).unwrap();
    let mut db = Database::open_with_options(
        &temp.0,
        crate::Options {
            check: crate::Check::Strict,
            ..crate::Options::default()
        },
    )
    .unwrap();
    let present: Vec<bool> = (0..110)
        .map(|n| {
            let key = Key::new("shared", "texts", &format!("{n:03}"));
            db.get(&key).unwrap().is_some()
        })
        .collect();
    let count = present.iter().filter(|&&p| p).count();
    // All or nothing, and the old commit intact.
    assert!(count == 10 || count == 110, "{count}");
    assert!(present[..count].iter().all(|&p| p));
    check(&mut db, count);
    db.flush().unwrap();
    db.maintain_idle().unwrap();
    check(&mut db, count);
}

fn wal_bytes(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("generation-") && name.ends_with(".swdb")
        })
        .map(|e| e.metadata().unwrap().len())
        .sum()
}

fn run_sources(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("run-") && name.ends_with(".swdb"))
        .count()
}

/// A large commit writes no WAL frame: killed before its manifest is
/// published, it is not committed, and its unpublished run is collected.
#[test]
fn process_kill_before_publication_leaves_the_commit_out() {
    let _runs = super::streamed::RunCommits::new();
    let temp = Temp::new();
    let runs = {
        let mut db = Database::open(&temp.0).unwrap();
        db.commit((0..10).map(put).collect::<Vec<_>>()).unwrap();
        db.runs.len()
    };
    let wal = wal_bytes(&temp.0);
    assert!(wal > 0);
    let marker = temp.0.join("stage.marker");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "engine::compressed_tests::compressed_commit_child",
            "--ignored",
        ])
        .env("FDB_TEST_COMPRESSED_ROOT", &temp.0)
        .env("FDB_TEST_WORDS_MARKER", &marker)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !marker.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "child did not reach the dictionary write"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::remove_file(&marker).unwrap();
    // The new run's source is on disk; the WAL got nothing.
    assert_eq!(run_sources(&temp.0), runs + 1);
    assert_eq!(wal_bytes(&temp.0), wal);
    let mut db = Database::open_with_options(
        &temp.0,
        crate::Options {
            check: crate::Check::Strict,
            ..crate::Options::default()
        },
    )
    .unwrap();
    for n in 0..110 {
        let key = Key::new("shared", "texts", &format!("{n:03}"));
        assert_eq!(db.get(&key).unwrap().is_some(), n < 10, "{n}");
    }
    check(&mut db, 10);
    db.commit((10..20).map(put).collect::<Vec<_>>()).unwrap();
    db.maintain_idle().unwrap();
    check(&mut db, 20);
    assert_eq!(run_sources(&temp.0), db.runs.len());
}

fn passes() -> (usize, usize) {
    (
        crate::format::native_check::SOURCE_PASSES.with(|n| n.get()),
        crate::segment::checksum::INDEX_PASSES.with(|n| n.get()),
    )
}

/// A large commit opens its new run from the index it built. Its three file
/// passes are the writers' own CRCs of the files they wrote (source, index,
/// record pages); opening the run adds none. Before, it read the source
/// twice (its CRC, then a replay of every entry for its sequence), the index
/// file once for its CRC and the record pages once for theirs.
/// A Strict open of the closed database reads and checks both.
#[test]
fn a_written_run_is_opened_without_reading_it_back() {
    let _runs = super::streamed::RunCommits::new();
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit((0..10).map(put).collect::<Vec<_>>()).unwrap();
    let before = passes();
    let runs = db.runs.len();
    db.commit((10..20).map(put).collect::<Vec<_>>()).unwrap();
    assert_eq!(db.runs.len(), runs + 1);
    assert_eq!(passes(), (before.0 + 3, before.1));
    check(&mut db, 20);
    drop(db);
    let mut db = Database::open_with_options(
        &temp.0,
        crate::Options {
            check: crate::Check::Strict,
            ..crate::Options::default()
        },
    )
    .unwrap();
    let after = passes();
    assert!(
        after.0 > before.0 && after.1 > before.1,
        "{before:?} {after:?}"
    );
    check(&mut db, 20);
}

/// The index a commit builds from what it wrote has the same state as an
/// open that parses the written directory and compares the record pages:
/// several record leaves and roots, tombstones, many term pages.
#[test]
fn a_written_index_matches_the_one_parsed_from_its_files() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let small = |n: usize| Mutation::Put {
        document: crate::Document {
            key: Key::new("shared", "small", &format!("{n:05}")),
            title: format!("t{n}"),
            text: format!("kelime{n} ortak ışık{} deniz", n % 37),
            fields: [("n".to_string(), serde_json::json!(n % 11))].into(),
            links: Vec::new(),
        },
        guard: Guard::Any,
    };
    db.commit((0..2200).map(small).collect::<Vec<_>>()).unwrap();
    let mut batch: Vec<_> = (2200..2300).map(small).collect();
    batch.extend((0..2200).step_by(3).map(|n| Mutation::Delete {
        key: Key::new("shared", "small", &format!("{n:05}")),
        guard: Guard::Any,
    }));
    db.commit(batch).unwrap();
    let checked = db
        .runs
        .iter()
        .filter(|run| run.index.len() > 64)
        .map(|run| {
            let reopened =
                crate::segment::DiskIndex::open(&run.source.path(&temp.0, "idx"), None).unwrap();
            assert_eq!(run.index.opened_state(), reopened.opened_state());
        })
        .count();
    assert_eq!(checked, 2);
}

#[test]
fn merge_copies_stored_payloads_byte_for_byte() {
    let _runs = super::streamed::RunCommits::new();
    // The encoded form of each stored payload read from `index`.
    fn raw(index: &crate::segment::DiskIndex, slot: u32) -> Vec<u8> {
        let stored = index.read_stored_payload(slot).unwrap();
        crate::payload::inflated_with(&stored, index.dictionary().map(|d| &**d))
            .unwrap()
            .into_owned()
    }
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit((0..10).map(put).collect::<Vec<_>>()).unwrap();
    db.commit((10..20).map(put).collect::<Vec<_>>()).unwrap();
    db.wait_for_compaction().unwrap();
    assert!(db.runs.len() >= 2, "{} runs", db.runs.len());
    // The stored bytes of every input payload, before the merge.
    let stored: std::collections::BTreeSet<(Vec<u8>, Vec<u8>)> = db
        .runs
        .iter()
        .flat_map(|run| {
            (0..run.index.len() as u32)
                .filter(|&slot| !run.index.deleted(slot))
                .map(|slot| {
                    (
                        run.index.read_stored_payload(slot).unwrap(),
                        raw(&run.index, slot),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    // A merge of undamaged inputs copies them byte for byte, or, for a new
    // payload dictionary, recodes them to the same encoded bytes.
    let copy = Temp::new();
    for entry in std::fs::read_dir(&temp.0).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, copy.0.join(path.file_name().unwrap())).unwrap();
    }
    let run = db
        .runs
        .iter()
        .find(|run| lz4_payload(&run.source.file(&temp.0)).is_some())
        .unwrap()
        .source
        .file(&temp.0);
    drop(db);
    {
        let mut merged = Database::open(&copy.0).unwrap();
        merged.compact().unwrap();
        merged.wait_for_compaction().unwrap();
        assert_eq!(merged.runs.len(), 1);
        let output = &merged.runs[0].index;
        if output.dictionary().is_none() {
            let copied: std::collections::BTreeSet<Vec<u8>> = (0..output.len() as u32)
                .map(|slot| output.read_stored_payload(slot).unwrap())
                .collect();
            assert_eq!(copied, stored.iter().map(|(s, _)| s.clone()).collect());
        }
        let copied: std::collections::BTreeSet<Vec<u8>> = (0..output.len() as u32)
            .map(|slot| raw(output, slot))
            .collect();
        assert_eq!(copied, stored.iter().map(|(_, r)| r.clone()).collect());
        check(&mut merged, 20);
    }
    // A damaged input payload never reaches the copy: an unsealed run does
    // not open, and a merge checks every input source CRC before it starts.
    let mut bytes = std::fs::read(&run).unwrap();
    let at = lz4_payload(&run).unwrap();
    bytes[at + 24] ^= 0x20;
    std::fs::write(&run, &bytes).unwrap();
    assert!(matches!(Database::open(&temp.0), Err(Error::Corrupt(_))));
}
