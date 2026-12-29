//! Payload dictionaries (FDBLOG07, Zstandard): maintenance writes them, every
//! read path returns the written documents, a merge keeps the dictionary and
//! copies its payloads, and damage, cuts and a killed merge are never served.
use super::compressed_tests::{check, document, payloads, put};
use super::*;
use crate::payload::Dict;
use crate::reclaim::tests::Temp;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn dictionary_runs(db: &Database) -> Vec<&Run> {
    db.runs
        .iter()
        .filter(|run| run.index.dictionary().is_some())
        .collect()
}

fn stored(run: &Run) -> std::collections::BTreeSet<Vec<u8>> {
    (0..run.index.len() as u32)
        .filter(|&slot| !run.index.deleted(slot))
        .map(|slot| run.index.read_stored_payload(slot).unwrap())
        .collect()
}

/// How many documents of a source have this form (the payload's first byte).
fn count(path: &Path, form: u8) -> usize {
    (payloads(path).iter())
        .filter(|(_, b)| b[0] == form)
        .count()
}
const LZ4: u8 = 2;
const ZSTD: u8 = 3;
const DICTIONARY_LZ4: u8 = 4;

/// Commits in chunks, then one merge of every run.
fn populated(dir: &Path, documents: usize) -> Database {
    let mut db = Database::open(dir).unwrap();
    for chunk in (0..documents).collect::<Vec<_>>().chunks(documents / 4) {
        db.commit(chunk.iter().map(|&n| put(n)).collect::<Vec<_>>())
            .unwrap();
        db.flush().unwrap();
    }
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    db
}

#[test]
fn a_compressed_payload_needs_its_own_dictionary() {
    let raw = crate::payload::encode(&StoredDocument {
        version: 3,
        document: document(1),
    })
    .unwrap();
    let dict = Dict::new(raw[40..1840].to_vec()).unwrap();
    let other = Dict::new(raw[100..1900].to_vec()).unwrap();
    let packed = crate::payload::recode(&raw, None, Some(&dict))
        .unwrap()
        .unwrap();
    assert_eq!(packed[0], ZSTD);
    let long = crate::payload::encode(&StoredDocument {
        version: 3,
        document: document(3),
    });
    let long = crate::payload::recode(&long.unwrap(), None, Some(&dict));
    assert_eq!(long.unwrap().unwrap()[0], DICTIONARY_LZ4);
    let plain = crate::payload::recode(&raw, None, None).unwrap();
    assert!(plain.is_none(), "copied into a run without a dictionary");
    assert_eq!(
        &*crate::payload::inflated_with(&packed, Some(&dict)).unwrap(),
        &raw[..]
    );
    for wrong in [None, Some(&other)] {
        assert!(matches!(
            crate::payload::inflated_with(&packed, wrong),
            Err(Error::Corrupt(_))
        ));
    }
    // Copied as it is into a run with the same dictionary; recoded for
    // another one or for none.
    assert!(
        crate::payload::recode(&packed, Some(&dict), Some(&dict))
            .unwrap()
            .is_none()
    );
    for to in [None, Some(&other)] {
        let recoded = crate::payload::recode(&packed, Some(&dict), to)
            .unwrap()
            .unwrap();
        assert_eq!(
            &*crate::payload::inflated_with(&recoded, to).unwrap(),
            &raw[..]
        );
    }
}

#[test]
fn the_reused_inflater_lends_every_form_and_follows_the_dictionary() {
    // Documents that compress (see `document`).
    let stored: Vec<StoredDocument> = [1usize, 3, 6, 8, 11, 13]
        .into_iter()
        .map(|n| StoredDocument {
            version: 1 + n as u64,
            document: document(n),
        })
        .collect();
    let raws: Vec<Vec<u8>> = stored
        .iter()
        .map(|d| crate::payload::encode(d).unwrap())
        .collect();
    let all = raws.concat();
    let half = (all.len() / 2).min(Dict::MAX);
    let first = Dict::new(all[..half].to_vec()).unwrap();
    let second = Dict::new(all[all.len() - half..].to_vec()).unwrap();
    let pack = |raw: &[u8], dict: Option<&Dict>| {
        crate::payload::recode(raw, None, dict)
            .unwrap()
            .unwrap_or_else(|| raw.to_vec())
    };
    let mut inflater = crate::payload::Inflater::default();
    // Interleave every form through one buffer, the old ones too: OFZ1, OFZ2
    // and OFF1 of releases up to 0.4.0.
    let off1 = |d: &StoredDocument| {
        let (head, tail) = crate::payload::off1_parts(d.version, d.document.view()).unwrap();
        let text = [d.document.title.as_bytes(), d.document.text.as_bytes()].concat();
        [head, text, tail].concat()
    };
    for round in 0..6 {
        for (n, raw) in raws.iter().enumerate() {
            let old = off1(&stored[n]);
            let old_head = |magic: &[u8]| [magic, &(old.len() as u32).to_le_bytes()].concat();
            let (dict, bytes, expected): (Option<&Dict>, Vec<u8>, &[u8]) = match (n + round) % 6 {
                0 => (Some(&first), pack(raw, Some(&first)), raw),
                1 => (Some(&second), pack(raw, Some(&second)), raw),
                2 => {
                    let mut out = Vec::new();
                    crate::payload::store_into(&stored[n], &mut out).unwrap();
                    assert_eq!(out[0], LZ4);
                    (None, out, raw)
                }
                3 => (None, old.clone(), &old),
                4 => {
                    let block = lz4_flex::block::compress(&old);
                    (None, [old_head(b"OFZ1"), block].concat(), &old)
                }
                _ => {
                    let block = lz4_flex::block::compress_with_dict(&old, second.bytes());
                    let crc = second.crc().to_le_bytes().to_vec();
                    (
                        Some(&second),
                        [old_head(b"OFZ2"), crc, block].concat(),
                        &old,
                    )
                }
            };
            let at = format!("round {round} document {n}");
            assert_eq!(inflater.body(&bytes, dict).unwrap(), expected, "{at}");
            assert_eq!(
                crate::payload::decode_with(&bytes, dict).unwrap(),
                stored[n]
            );
            // A merge turns an old form into the current one.
            if expected == old {
                for to in [None, Some(&first), Some(&second)] {
                    let new = crate::payload::recode(&bytes, dict, to).unwrap().unwrap();
                    assert!(matches!(new[0], 1..=4), "{at}");
                    assert_eq!(*crate::payload::inflated_with(&new, to).unwrap(), raw[..]);
                }
            }
        }
    }
    let packed = pack(&raws[2], Some(&first));
    for wrong in [None, Some(&second)] {
        assert!(matches!(
            inflater.body(&packed, wrong),
            Err(Error::Corrupt(_))
        ));
    }
    let mut damaged = packed.clone();
    damaged.truncate(packed.len() - 3);
    assert!(matches!(
        inflater.body(&damaged, Some(&first)),
        Err(Error::Corrupt(_))
    ));
    assert_eq!(inflater.body(&packed, Some(&first)).unwrap(), &raws[2][..]);
}

#[test]
fn maintenance_writes_a_dictionary_and_every_path_reads_it() {
    let temp = Temp::new();
    let mut db = populated(&temp.0, 40);
    assert_eq!(db.runs.len(), 1);
    let run = dictionary_runs(&db)[0];
    let path = run.source.file(&temp.0);
    assert!(std::fs::read(&path).unwrap().starts_with(format::MAGIC_V7));
    // Every document but the eight of more than `COMPRESS_MAX`.
    let forms = [ZSTD, DICTIONARY_LZ4, LZ4].map(|form| count(&path, form));
    assert_eq!((forms[0] + forms[1], forms[2]), (32, 0), "{forms:?}");
    assert!(forms[0] >= 16 && forms[1] >= 8, "{forms:?}");
    check(&mut db, 40);
    let reader = db.snapshot_reader().unwrap();
    let snapshot = reader.acquire().unwrap();
    for n in 0..40 {
        let key = Key::new("shared", "texts", &format!("{n:03}"));
        assert_eq!(snapshot.get(&key).unwrap().unwrap().document, document(n));
    }
    drop(snapshot);
    drop(reader);
    drop(db);
    for check_mode in [crate::Check::Sealed, crate::Check::Strict] {
        let mut db = Database::open_with_options(
            &temp.0,
            crate::Options {
                check: check_mode,
                ..crate::Options::default()
            },
        )
        .unwrap();
        assert_eq!(dictionary_runs(&db).len(), 1, "{check_mode:?}");
        check(&mut db, 40);
    }
    // Without its derived index the run is rebuilt from the source.
    for entry in std::fs::read_dir(&temp.0).unwrap() {
        let path = entry.unwrap().path();
        if path.to_string_lossy().ends_with(".idx") {
            std::fs::remove_file(path).unwrap();
        }
    }
    let mut db = Database::open(&temp.0).unwrap();
    check(&mut db, 40);
}

#[test]
fn a_merge_keeps_the_dictionary_and_copies_its_payloads() {
    let temp = Temp::new();
    let mut db = populated(&temp.0, 40);
    let before = dictionary_runs(&db)[0].index.dictionary().unwrap().clone();
    let copied = stored(dictionary_runs(&db)[0]);
    db.commit((40..60).map(put).collect::<Vec<_>>()).unwrap();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    assert_eq!(db.runs.len(), 1);
    let after = dictionary_runs(&db)[0];
    assert_eq!(after.index.dictionary().unwrap().crc(), before.crc());
    let output = stored(after);
    assert!(
        copied.is_subset(&output),
        "dictionary payloads copied as stored"
    );
    check(&mut db, 60);
}

#[test]
fn later_merges_use_the_database_dictionary() {
    let temp = Temp::new();
    let mut db = populated(&temp.0, 40);
    let crc = dictionary_runs(&db)[0].index.dictionary().unwrap().crc();
    // New runs merged without the dictionary run get the same dictionary,
    // so a later merge with it copies their payloads instead of recoding.
    let mut separate = 0;
    for round in 0..4 {
        for chunk in 0..4 {
            let first = 100 + round * 200 + chunk * 40;
            db.commit((first..first + 40).map(put).collect::<Vec<_>>())
                .unwrap();
            db.flush().unwrap();
        }
        db.compact().unwrap();
        db.wait_for_compaction().unwrap();
        let runs = dictionary_runs(&db);
        separate = separate.max(runs.len());
        for run in runs {
            assert_eq!(run.index.dictionary().unwrap().crc(), crc, "round {round}");
        }
    }
    assert!(separate >= 2, "a merge without the dictionary run happened");
    let old = 0..40;
    for n in old.chain((0..4).flat_map(|round| 100 + round * 200..100 + round * 200 + 160)) {
        let key = Key::new("shared", "texts", &format!("{n:03}"));
        assert_eq!(db.get(&key).unwrap().unwrap().document, document(n), "{n}");
    }
}

#[test]
fn small_outputs_get_no_dictionary() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit((0..4).filter(|n| n % 5 != 4).map(put).collect::<Vec<_>>())
        .unwrap();
    db.commit([put(5), put(6)]).unwrap();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    assert!(dictionary_runs(&db).is_empty());
    let run = &db.runs[0];
    let bytes = std::fs::read(run.source.file(&temp.0)).unwrap();
    assert!(bytes.starts_with(format::MAGIC_V6));
}

#[test]
fn damaged_or_swapped_dictionary_is_corrupt_not_served() {
    let temp = Temp::new();
    let path = {
        let db = populated(&temp.0, 40);
        dictionary_runs(&db)[0].source.file(&temp.0)
    };
    let good = std::fs::read(&path).unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    // Damage in place, keeping the length and modification time: a sealed
    // open does not read the source CRC, so the dictionary's own CRC is all
    // that refuses it there.
    let write = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        let file = crate::durable::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap();
        file.set_modified(modified).unwrap();
    };
    let len = u32::from_le_bytes(good[8..12].try_into().unwrap()) as usize;
    // A byte of the dictionary, of its length and of its CRC.
    for at in [12 + len / 2, 9, 12 + len + 1] {
        let mut bytes = good.clone();
        bytes[at] ^= 0x20;
        write(&bytes);
        for check_mode in [crate::Check::Sealed, crate::Check::Strict] {
            let opened = Database::open_with_options(
                &temp.0,
                crate::Options {
                    check: check_mode,
                    ..crate::Options::default()
                },
            );
            assert!(
                matches!(opened, Err(Error::Corrupt(_))),
                "byte {at} {check_mode:?}"
            );
        }
    }
    // Another dictionary with a valid CRC: the payloads' dictionary CRC
    // refuses it, so no document is read with it.
    let mut bytes = good.clone();
    bytes[12..12 + len].reverse();
    let checksum = format::crc(&bytes[8..12 + len]);
    bytes[12 + len..16 + len].copy_from_slice(&checksum.to_le_bytes());
    write(&bytes);
    match Database::open(&temp.0) {
        Err(error) => assert!(matches!(error, Error::Corrupt(_)), "{error}"),
        Ok(db) => {
            let read = (0..40).map(|n| db.get(&Key::new("shared", "texts", &format!("{n:03}"))));
            assert!(
                read.into_iter()
                    .any(|r| matches!(r, Err(Error::Corrupt(_))))
            );
            for n in 0..40 {
                let key = Key::new("shared", "texts", &format!("{n:03}"));
                if let Ok(Some(stored)) = db.get(&key) {
                    assert_eq!(stored.document, document(n));
                }
            }
        }
    }
    write(&good);
    let mut db = Database::open(&temp.0).unwrap();
    check(&mut db, 40);
}

#[test]
fn every_cut_of_a_dictionary_source_is_rejected() {
    let temp = Temp::new();
    let path = {
        let db = populated(&temp.0, 40);
        dictionary_runs(&db)[0].source.file(&temp.0)
    };
    let good = std::fs::read(&path).unwrap();
    let len = u32::from_le_bytes(good[8..12].try_into().unwrap()) as usize;
    let cut = temp.0.join("cut.bin");
    let mut cuts: Vec<usize> = (0..=16 + len + 40).step_by(7).collect();
    cuts.extend([12, 12 + len, 16 + len, good.len() - 1]);
    for end in cuts {
        std::fs::write(&cut, &good[..end]).unwrap();
        let mut file = crate::durable::File::open(&cut).unwrap();
        let checksum = format::crc(&good[..end]);
        assert!(
            format::check_native_prefix(&mut file, end as u64, checksum).is_err(),
            "cut at {end}"
        );
    }
    let mut file = crate::durable::File::open(&path).unwrap();
    let checksum = format::crc(&good);
    format::check_native_prefix(&mut file, good.len() as u64, checksum).unwrap();
}

/// Subprocess: commits whose automatic merge parks after the head of its
/// FDBLOG07 source.
#[test]
#[ignore = "subprocess helper, started by process_kill_during_a_dictionary_merge"]
fn dictionary_merge_child() {
    let path = std::env::var_os("FDB_TEST_DICTIONARY_ROOT").unwrap();
    let mut db = Database::open(path).unwrap();
    for chunk in (0..40).collect::<Vec<_>>().chunks(10) {
        db.commit(chunk.iter().map(|&n| put(n)).collect::<Vec<_>>())
            .unwrap();
        db.flush().unwrap();
    }
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    unreachable!("the parent kills this process before the merge ends");
}

#[test]
fn process_kill_during_a_dictionary_merge_keeps_every_document() {
    let temp = Temp::new();
    let marker = temp.0.join("dictionary.marker");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "engine::dictionary_tests::dictionary_merge_child",
            "--ignored",
        ])
        .env("FDB_TEST_DICTIONARY_ROOT", &temp.0)
        .env("FDB_TEST_DICTIONARY_MARKER", &marker)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !marker.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "child did not write a dictionary source"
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
    // Commits are atomic and acknowledged in order: whole chunks, a prefix.
    let present: Vec<bool> = (0..40)
        .map(|n| {
            let key = Key::new("shared", "texts", &format!("{n:03}"));
            db.get(&key).unwrap().is_some()
        })
        .collect();
    let count = present.iter().filter(|&&p| p).count();
    assert!(count % 10 == 0 && count >= 20, "{count}");
    assert!(present[..count].iter().all(|&p| p));
    check(&mut db, count);
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    assert_eq!(dictionary_runs(&db).len(), 1);
    check(&mut db, count);
}

#[test]
fn dictionary_runs_are_storage_format_three() {
    let temp = Temp::new();
    let db = populated(&temp.0, 40);
    assert!(!dictionary_runs(&db).is_empty());
    assert_eq!(crate::storage_format(&temp.0).unwrap(), 3);
    drop(db);
    assert_eq!(crate::storage_format(&temp.0).unwrap(), 3);
}

/// `tests/fixtures/v0.4.0`: a dictionary run, a run without one and a log, as
/// release 0.4.0 wrote them, with every form of its payloads.
#[test]
fn a_database_of_release_0_4_0_reads_and_becomes_current() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v0.4.0");
    let texts: Vec<usize> = (0..40)
        .filter(|n| n % 5 != 4 || *n == 4)
        .chain([40, 41, 42, 43, 46, 47])
        .filter(|&n| n != 1)
        .collect();
    let verify = |db: &Database| {
        for &n in &texts {
            let key = Key::new("shared", "texts", &format!("{n:03}"));
            assert_eq!(db.get(&key).unwrap().unwrap().document, document(n), "{n}");
        }
        let deleted = Key::new("shared", "texts", "001");
        assert!(db.get(&deleted).unwrap().is_none());
        for n in 0..7 {
            let key = Key::new("shared", "small", &format!("{n:03}"));
            let d = db.get(&key).unwrap().unwrap().document;
            assert_eq!(d.text, format!("ışıklı küçük belge {n}"));
            assert_eq!(d.fields["mtime"], serde_json::json!(n - 3));
        }
    };
    let copy = || {
        let temp = Temp::new();
        std::fs::create_dir_all(&temp.0).unwrap();
        for entry in std::fs::read_dir(&fixture).unwrap() {
            let path = entry.unwrap().path();
            std::fs::copy(&path, temp.0.join(path.file_name().unwrap())).unwrap();
        }
        temp
    };
    assert_eq!(crate::storage_format(&fixture).unwrap(), 2);
    for check_mode in [crate::Check::Sealed, crate::Check::Strict] {
        let temp = copy();
        let options = crate::Options {
            check: check_mode,
            ..crate::Options::default()
        };
        let mut db = Database::open_with_options(&temp.0, options).unwrap();
        verify(&db);
        // The log now takes current payloads, so 0.4.0 must refuse it.
        assert_eq!(crate::storage_format(&temp.0).unwrap(), 3);
        db.commit([put(50)]).unwrap();
        verify(&db);
        drop(db);
        let mut db = Database::open(&temp.0).unwrap();
        verify(&db);
        db.merge_all().unwrap();
        verify(&db);
        assert_eq!(db.runs.len(), 1);
        let index = &db.runs[0].index;
        assert!(index.dictionary().is_none_or(|d| !d.outdated));
        for bytes in stored(&db.runs[0]) {
            let large = bytes.len() > crate::payload::COMPRESS_MAX;
            assert!(large || matches!(bytes[0], 1..=4), "{:?}", &bytes[..4]);
        }
    }
    // Recovery reads the same files, with the old dictionary.
    let temp = copy();
    let to = Temp::new();
    crate::recover(&temp.0, &to.0, None).unwrap();
    verify(&Database::open(&to.0).unwrap());
}
