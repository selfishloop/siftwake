//! The full check of an open database: what is damaged is named, what is
//! sound is not, and the database goes on meanwhile.
use super::*;
use crate::durable::fault::{self, Kind as Fault};
use crate::reclaim::tests::Temp;
use crate::{Document, Guard, MaintenanceStep};

pub(super) fn key(n: usize) -> Key {
    Key::new("shared", "files", &format!("d{n:03}"))
}
/// A document above and below the size that is compressed.
pub(super) fn put(n: usize, revision: usize) -> Mutation {
    let words = if n.is_multiple_of(3) { 4 } else { 300 };
    let text: Vec<_> = (0..words)
        .map(|w| format!("kelime{}", (n * 7919 + w * 31 + revision) % 5000))
        .collect();
    Mutation::Put {
        document: Document {
            key: key(n),
            title: format!("başlık {n}"),
            text: text.join(" "),
            fields: BTreeMap::from([("mtime".into(), (n as i64).into())]),
            links: vec![],
        },
        guard: Guard::Any,
    }
}
fn open(dir: &Path) -> Result<Database> {
    Database::open(dir)
}
fn tick_check(db: &mut Database) -> CheckReport {
    db.start_check().unwrap();
    assert!(!db.check_report().unwrap().finished);
    let mut last = 0;
    while db
        .poll_maintenance(std::time::Duration::from_millis(5))
        .unwrap()
        != MaintenanceStep::Idle
    {
        let report = db.check_report().unwrap();
        assert!(report.checked_bytes >= last && report.checked_bytes <= report.total_bytes);
        last = report.checked_bytes;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    db.check_report().unwrap().clone()
}
pub(super) fn tick(db: &mut Database) {
    while db
        .poll_maintenance(std::time::Duration::from_millis(5))
        .unwrap()
        != MaintenanceStep::Idle
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
pub(super) fn flip(path: &Path, at: u64) {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    let mut byte = [0];
    file.seek(SeekFrom::Start(at)).unwrap();
    file.read_exact(&mut byte).unwrap();
    byte[0] ^= 0x10;
    file.seek(SeekFrom::Start(at)).unwrap();
    file.write_all(&byte).unwrap();
}

#[test]
fn a_sound_database_is_reported_sound_while_it_is_written() {
    let temp = Temp::new();
    let mut db = open(&temp.0).unwrap();
    assert!(db.check_report().is_none());
    assert!(db.check_now().unwrap().is_sound());
    db.commit((0..60).map(|n| put(n, 0)).collect::<Vec<_>>())
        .unwrap();
    let report = tick_check(&mut db);
    assert!(report.is_sound(), "{report:?}");
    assert!(report.total_bytes > 0 && report.checked_bytes == report.total_bytes);

    // Commits, deletes and the merges they start replace runs meanwhile.
    db.start_check().unwrap();
    for round in 1..30 {
        db.commit(vec![put(round, round), put(round + 60, round)])
            .unwrap();
        db.commit(vec![Mutation::Delete {
            key: key(round + 30),
            guard: Guard::Any,
        }])
        .unwrap();
        db.poll_maintenance(std::time::Duration::from_millis(5))
            .unwrap();
    }
    tick(&mut db);
    let report = db.check_report().unwrap();
    assert!(report.is_sound(), "{report:?}");
    assert!(tick_check(&mut db).is_sound());

    db.start_check().unwrap();
    db.cancel_check();
    assert!(db.check_report().is_none());
    tick(&mut db);
}

/// Documents that are only in the log yet are read too, and a damaged one is
/// named.
#[test]
fn a_check_covers_documents_still_in_the_log() {
    let temp = Temp::new();
    let options = Options {
        streamed_wal_layer: true,
        ..Options::default()
    };
    let mut db = Database::open_with_options(&temp.0, options).unwrap();
    db.commit((0..24).map(|n| put(n, 0)).collect::<Vec<_>>())
        .unwrap();
    assert!(db.runs.is_empty());
    let report = db.check_now().unwrap();
    assert!(report.is_sound() && report.total_bytes >= db.log.metadata().unwrap().len());
    let row = db.light.get(&key(7)).unwrap().location;
    flip(
        &crate::manifest::path(&temp.0, db.active.id, "fdb"),
        row.offset + 9,
    );
    let report = db.check_now().unwrap();
    let named: Vec<_> = report.damaged.iter().map(|d| (&d.key, d.live)).collect();
    assert_eq!(named, [(&key(7), true)]);
    assert_eq!((report.damaged_sources, report.damaged_documents), (1, 1));
}

/// Every damaged byte of a run source is found, and named when it belongs to
/// a document.
#[test]
fn every_damaged_source_byte_is_reported() {
    const PARTS: usize = 4;
    let found = std::thread::scope(|scope| {
        let parts = [0, 1, 2, 3].map(|part| scope.spawn(move || damage_bytes(part, PARTS)));
        parts.map(|part| part.join().unwrap())
    });
    let [named, between, refused] =
        [0, 1, 2].map(|n| found.iter().map(|part| part[n]).sum::<usize>());
    println!("{named} named, {between} between documents, {refused} refused at open");
    assert!(named > 100 && between > 100);
}

/// Damage every `parts`th of the tested bytes, one at a time, in a folder of
/// its own: documents named, damage between them, opens refused.
fn damage_bytes(part: usize, parts: usize) -> [usize; 3] {
    let temp = Temp::new();
    let mut db = open(&temp.0).unwrap();
    db.commit((0..24).map(|n| put(n, 0)).collect::<Vec<_>>())
        .unwrap();
    tick(&mut db);
    assert_eq!(db.runs.len(), 1);
    let index = &db.runs[0].index;
    let stored: Vec<_> = (0..index.len() as u32)
        .map(|slot| index.stored(slot).unwrap())
        .map(|s| (s.key, s.offset..s.offset + u64::from(s.len)))
        .collect();
    let path = db.runs[0].source.path(&temp.0, "fdb");
    let end = db.runs[0].source.end;
    drop(db);
    let (mut named, mut between, mut refused) = (0, 0, 0);
    // Every byte of the headers, a sample of the documents
    let inside = |at: u64| stored.iter().find(|(_, range)| range.contains(&at));
    // (every one with `FDB_CHECK_ALL_BYTES`).
    let step = if std::env::var_os("FDB_CHECK_ALL_BYTES").is_some() {
        1
    } else {
        29
    };
    let tested = (0..end)
        .filter(|at| inside(*at).is_none() || at % step == 0)
        .skip(part)
        .step_by(parts);
    for at in tested {
        flip(&path, at);
        match open(&temp.0) {
            Ok(mut db) => {
                let report = db.check_now().unwrap();
                assert!(report.finished);
                assert_eq!(report.damaged_sources, 1, "byte {at}");
                assert_eq!(report.damaged_indexes, 0, "byte {at}");
                match inside(at) {
                    Some((key, _)) => {
                        named += 1;
                        let damaged = DamagedDocument {
                            key: key.clone(),
                            live: true,
                            unreadable: false,
                        };
                        assert_eq!(report.damaged, vec![damaged], "byte {at}");
                        // Damage does not close the handle.
                        assert_eq!(report.damaged_documents, 1);
                        assert!(db.get(key).is_err());
                        db.stats().unwrap();
                    }
                    None => {
                        between += 1;
                        assert_eq!(report.damaged_documents, 0, "byte {at}");
                    }
                }
            }
            Err(Error::Corrupt(_) | Error::FormatTooNew(_)) => refused += 1,
            Err(e) => panic!("byte {at}: {e}"),
        }
        flip(&path, at);
    }
    assert!(open(&temp.0).unwrap().check_now().unwrap().is_sound());
    [named, between, refused]
}

/// A damaged index is derived: the check finds it, and the next open builds
/// it again instead of trusting its seal.
#[test]
fn a_damaged_index_is_reported_and_rebuilt_by_the_next_open() {
    // Every open checks two blocks of 256 KiB of the index: enough documents
    // that it has others.
    for (suffix, count) in [("idx", 8000), ("records04.idx", 3000)] {
        let temp = Temp::new();
        let mut db = open(&temp.0).unwrap();
        let batch = (0..count).map(|n| {
            let mut put = put(n, 0);
            if let Mutation::Put { document, .. } = &mut put {
                let start = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let hash = format!("{start:016x}{n:080}");
                document.fields.insert("hash".into(), hash.into());
            }
            put
        });
        db.commit(batch.collect::<Vec<_>>()).unwrap();
        tick(&mut db);
        let path = db.runs[0].source.path(&temp.0, suffix);
        drop(db);
        let size = std::fs::metadata(&path).unwrap().len();
        println!("{suffix}: {size} bytes");
        let mut found = 0;
        for part in 1..5 {
            flip(&path, size * part / 5);
            let Ok(mut db) = open(&temp.0) else {
                panic!("{suffix} {part}: an index is derived")
            };
            // An open that met the damage has rebuilt the file already.
            let report = db.check_now().unwrap();
            assert_eq!(report.damaged_sources, 0);
            assert_eq!(report.damaged_documents, 0);
            found += report.damaged_indexes;
            drop(db);
            let mut db = open(&temp.0).unwrap();
            let report = db.check_now().unwrap();
            assert!(report.is_sound(), "{suffix} {part}: {report:?}");
            for n in (0..count).step_by(count / 30) {
                assert!(db.get(&key(n)).unwrap().is_some());
            }
        }
        assert!(found > 0, "{suffix}: the open met every damage itself");
    }
}

#[test]
fn a_damaged_old_version_is_no_loss() {
    let temp = Temp::new();
    let mut db = open(&temp.0).unwrap();
    db.commit((0..24).map(|n| put(n, 0)).collect::<Vec<_>>())
        .unwrap();
    db.commit(vec![
        put(1, 1),
        Mutation::Delete {
            key: key(2),
            guard: Guard::Any,
        },
    ])
    .unwrap();
    // Sealed: an open without a seal reads every document and refuses.
    tick(&mut db);
    assert_eq!(db.runs.len(), 2);
    let source = db.runs[0].source.clone();
    let spots: Vec<_> = [1, 2, 4]
        .map(|n| {
            let slot = db.runs[0].index.find(&key(n)).unwrap().unwrap();
            db.runs[0].index.stored(slot).unwrap().offset + 9
        })
        .to_vec();
    drop(db);
    for at in spots {
        flip(&source.path(&temp.0, "fdb"), at);
    }
    let mut db = open(&temp.0).unwrap();
    let report = db.check_now().unwrap();
    assert_eq!(
        (report.damaged_documents, report.damaged_old_versions),
        (1, 2)
    );
    let live: Vec<_> = (report.damaged.iter())
        .filter(|d| d.live)
        .map(|d| d.key.clone())
        .collect();
    assert_eq!(live, vec![key(4)]);
    // The host mends it by writing the document again.
    db.commit(vec![put(4, 1)]).unwrap();
    assert_eq!(db.check_now().unwrap().damaged_documents, 0);
}

/// A read error is damage the device reports; the check goes on after it.
#[test]
fn a_read_error_is_reported_and_does_not_end_the_check() {
    let temp = Temp::new();
    let mut db = open(&temp.0).unwrap();
    db.commit((0..24).map(|n| put(n, 0)).collect::<Vec<_>>())
        .unwrap();
    tick(&mut db);
    let dir = temp.0.canonicalize().unwrap();
    fault::set(&dir, Fault::Read, usize::MAX);
    assert!(db.check_now().unwrap().is_sound());
    let (_, reads) = fault::clear(&dir);
    assert!(reads > 5, "{reads}");
    // The count varies a little: tests of the process share a page cache.
    let mut hit = 0;
    for at in 0..reads {
        fault::set(&dir, Fault::Read, at);
        let report = db.check_now().unwrap();
        let (failed, _) = fault::clear(&dir);
        assert!(report.finished);
        hit += usize::from(failed.is_some());
        assert_eq!(report.damaged_documents, 0, "{failed:?}");
        db.stats().unwrap();
    }
    assert!(hit > reads / 2, "{hit} of {reads}");
    assert!(db.check_now().unwrap().is_sound());
    for n in 0..24 {
        assert!(db.get(&key(n)).unwrap().is_some());
    }
}

#[test]
fn a_damaged_log_document_is_named() {
    let temp = Temp::new();
    let options = Options {
        streamed_wal_layer: true,
        ..Options::default()
    };
    let mut db = Database::open_with_options(&temp.0, options).unwrap();
    db.commit(vec![put(1, 0)]).unwrap();
    db.commit(vec![put(2, 0)]).unwrap();
    assert!(!db.light.is_empty());
    assert!(db.check_now().unwrap().is_sound());
    let at = db.light[&key(2)].wal.location.offset + 9;
    flip(&manifest::path(&temp.0, db.active.id, "fdb"), at);
    let report = db.check_now().unwrap();
    assert_eq!((report.damaged_sources, report.damaged_documents), (1, 1));
    assert_eq!(report.damaged[0].key, key(2));
}

/// The publication is read again from disk, not trusted from memory.
#[test]
fn a_damaged_publication_is_reported() {
    let temp = Temp::new();
    let mut db = open(&temp.0).unwrap();
    db.commit((0..5).map(|n| put(n, 0)).collect::<Vec<_>>())
        .unwrap();
    let path = manifest::path(&temp.0, db.generation, "ready");
    let size = std::fs::metadata(&path).unwrap().len();
    for at in 0..size {
        flip(&path, at);
        let report = db.check_now().unwrap();
        assert_eq!(report.damaged_sources, 1, "byte {at}");
        assert_eq!(report.damaged_documents, 0, "byte {at}");
        flip(&path, at);
    }
    assert!(db.check_now().unwrap().is_sound());
}
