//! Payload dictionaries (FDBLOG05, OFZ2): maintenance writes them, every
//! read path returns the written documents, a merge keeps the dictionary and
//! copies its payloads, and damage, cuts and a killed merge are never served.
use super::compressed_tests::{check, document, put};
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

fn count(bytes: &[u8], what: &[u8]) -> usize {
    bytes.windows(what.len()).filter(|w| *w == what).count()
}

/// Commits in chunks, then one merge of every run.
fn populated(dir: &Path, documents: usize) -> Database {
    let mut db = Database::open(dir).unwrap();
    for chunk in (0..documents).collect::<Vec<_>>().chunks(documents / 4) {
        db.commit(chunk.iter().map(|&n| put(n)).collect::<Vec<_>>())
            .unwrap();
    }
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    db
}

#[test]
fn ofz2_needs_its_own_dictionary() {
    let raw = crate::payload::encode(&StoredDocument {
        version: 3,
        document: document(1),
    })
    .unwrap();
    let dict = Dict::new(raw[44..2044].to_vec()).unwrap();
    let other = Dict::new(raw[100..2100].to_vec()).unwrap();
    let packed = crate::payload::recode(&raw, None, Some(&dict))
        .unwrap()
        .unwrap();
    assert!(packed.starts_with(b"OFZ2"));
    let plain = crate::payload::recode(&raw, None, None).unwrap();
    assert!(plain.is_none(), "OFF1 for a run without a dictionary");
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
    // Interleave OFZ2 of two dictionaries, OFZ1 and OFF1 through one buffer.
    for round in 0..3 {
        for (n, raw) in raws.iter().enumerate() {
            let (dict, form): (Option<&Dict>, &[u8]) = match (n + round) % 4 {
                0 => (Some(&first), b"OFZ2"),
                1 => (Some(&second), b"OFZ2"),
                2 => (None, b"OFZ1"),
                _ => (None, b"OFF1"),
            };
            let stored = match form {
                b"OFF1" => raw.clone(),
                b"OFZ1" => {
                    let mut out = Vec::new();
                    crate::payload::store_into(&stored[n], &mut out).unwrap();
                    out
                }
                _ => pack(raw, dict),
            };
            assert!(stored.starts_with(form), "round {round} document {n}");
            assert_eq!(inflater.body(&stored, dict).unwrap(), &raw[..]);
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
    let bytes = std::fs::read(run.source.path(&temp.0, "fdb")).unwrap();
    assert!(bytes.starts_with(format::MAGIC_V5));
    assert!(count(&bytes, b"OFZ2") >= 8, "{}", count(&bytes, b"OFZ2"));
    assert_eq!(count(&bytes, b"OFZ1"), 0);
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
    let bytes = std::fs::read(run.source.path(&temp.0, "fdb")).unwrap();
    assert!(bytes.starts_with(format::MAGIC_V4));
}

#[test]
fn damaged_or_swapped_dictionary_is_corrupt_not_served() {
    let temp = Temp::new();
    let path = {
        let db = populated(&temp.0, 40);
        dictionary_runs(&db)[0].source.path(&temp.0, "fdb")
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
        dictionary_runs(&db)[0].source.path(&temp.0, "fdb")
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
/// FDBLOG05 source.
#[test]
#[ignore = "subprocess helper, started by process_kill_during_a_dictionary_merge"]
fn dictionary_merge_child() {
    let path = std::env::var_os("FDB_TEST_DICTIONARY_ROOT").unwrap();
    let mut db = Database::open(path).unwrap();
    for chunk in (0..40).collect::<Vec<_>>().chunks(10) {
        db.commit(chunk.iter().map(|&n| put(n)).collect::<Vec<_>>())
            .unwrap();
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
fn dictionary_runs_are_storage_format_two() {
    let temp = Temp::new();
    let db = populated(&temp.0, 40);
    assert!(!dictionary_runs(&db).is_empty());
    assert_eq!(crate::storage_format(&temp.0).unwrap(), 2);
    drop(db);
    assert_eq!(crate::storage_format(&temp.0).unwrap(), 2);
}
