use super::*;
use crate::reclaim::tests::{Temp, doc};

/// Puts and deletes in key order, with a few large documents so the source
/// spans several 8 MiB frames.
fn changes(sequence: u64) -> Vec<Change> {
    (0..400)
        .map(|n| {
            let id = format!("k{n:04}");
            if n % 7 == 3 {
                return Change::Delete {
                    key: Key::new("shared", "texts", &id),
                };
            }
            let mut document = doc(&id);
            document.text = if n % 100 == 50 {
                "uzun metin şirket ".repeat(200_000)
            } else {
                format!("{} ortak İstanbul {n}", document.text)
            };
            document
                .fields
                .insert("day".into(), serde_json::json!(n % 5));
            Change::Put {
                stored: StoredDocument {
                    document,
                    version: sequence - (n % 3) as u64,
                },
            }
        })
        .collect()
}

fn copy(changes: &[Change]) -> impl Iterator<Item = Result<Change>> + '_ {
    changes.iter().map(|c| {
        Ok(match c {
            Change::Put { stored } => Change::Put {
                stored: stored.clone(),
            },
            Change::Delete { key } => Change::Delete { key: key.clone() },
        })
    })
}

fn index_and_records(changes: &[Change]) -> (Index, BTreeMap<Key, u32>) {
    let mut index = Index::default();
    let mut records = BTreeMap::new();
    for (slot, change) in changes.iter().enumerate() {
        let key = match change {
            Change::Put { stored } => {
                index.add_builder(stored).unwrap();
                stored.document.key.clone()
            }
            Change::Delete { key } => key.clone(),
        };
        records.insert(key, slot as u32);
    }
    (index, records)
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn recorded_run_is_byte_identical_to_a_run_built_from_its_read_back_source() {
    let sequence = 9;
    let changes = changes(sequence);
    let (index, records) = index_and_records(&changes);
    assert!(
        changes
            .iter()
            .filter_map(|c| match c {
                Change::Put { stored } => Some(stored.document.text.len()),
                Change::Delete { .. } => None,
            })
            .sum::<usize>()
            > 8 * 1024 * 1024
    );

    let recorded = Temp::new();
    let run = write_run_recorded(&recorded.0, 3, sequence, copy(&changes), |_, builder| {
        builder.finish_delta(&index, &records)
    })
    .unwrap();
    let read_back = Temp::new();
    let reference = write_run_built(&read_back.0, 3, sequence, None, copy(&changes), |source| {
        reused_builder(&read_back.0, source)?.finish_delta(&index, &records)
    })
    .unwrap();

    assert_eq!(run.source, reference.source);
    assert_eq!(run.index.len(), changes.len());
    let (a, b) = (files(&recorded.0), files(&read_back.0));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    assert!(a.keys().any(|name| name.ends_with(".records04.idx")));
    for (name, bytes) in &a {
        assert!(bytes == &b[name], "{name} differs");
    }
    for (slot, change) in changes.iter().enumerate() {
        match change {
            Change::Put { stored } => {
                assert!(!run.index.deleted(slot as u32));
                assert_eq!(
                    &run.index.read_selected_document(slot as u32).unwrap(),
                    stored
                );
            }
            Change::Delete { key } => {
                assert!(run.index.deleted(slot as u32));
                assert_eq!(&run.index.key(slot as u32).unwrap(), key);
            }
        }
    }
}

#[test]
fn recorded_run_rejects_unsorted_entries_and_leaves_no_index() {
    let temp = Temp::new();
    let mut changes = changes(9);
    changes.swap(0, 1);
    let (index, records) = index_and_records(&changes);
    let error = write_run_recorded(&temp.0, 3, 9, changes.into_iter().map(Ok), |_, builder| {
        builder.finish_delta(&index, &records)
    })
    .err()
    .unwrap();
    assert!(matches!(error, Error::Corrupt(m) if m.contains("sorted")));
    assert!(
        files(&temp.0).keys().all(|name| !name.contains(".idx")),
        "{:?}",
        files(&temp.0).keys().collect::<Vec<_>>()
    );
}

/// A source frame whose bytes on disk differ from the bytes written fails the
/// commit before any run is published. A large commit writes no WAL frame:
/// the failed commit is not committed, and its unpublished run is collected.
/// The run's dictionary records were written meanwhile on their own thread;
/// without the header that binds them to a run they never load.
#[test]
fn source_read_back_mismatch_fails_the_commit_and_leaves_nothing_committed() {
    let _runs = super::streamed::RunCommits::new();
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit((0..40).map(|n| {
        Ok(Mutation::Put {
            document: doc(&format!("a{n:03}")),
            guard: Guard::Missing,
        })
    }))
    .unwrap();
    let runs = db.stats().unwrap().segments;
    crate::format::READ_BACK_FAULT.with(|f| f.set(true));
    let error = db
        .commit((0..40).map(|n| {
            Ok(Mutation::Put {
                document: doc(&format!("b{n:03}")),
                guard: Guard::Missing,
            })
        }))
        .err()
        .unwrap();
    assert!(crate::format::READ_BACK_FAULT.with(|f| !f.get()));
    assert!(matches!(error, Error::Corrupt(m) if m.contains("read back differs")));
    assert!(db.stats().is_err(), "the handle is poisoned");
    drop(db);
    let unbound = || -> Vec<String> {
        fs::read_dir(&temp.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(crate::segment::words::SUFFIX))
            .filter(|name| fs::read(temp.0.join(name)).unwrap()[..8] == [0; 8])
            .collect()
    };
    assert_eq!(unbound().len(), 1, "{:?}", unbound());

    let mut db = Database::open(&temp.0).unwrap();
    let stats = db.stats().unwrap();
    assert_eq!(stats.documents, 40);
    assert_eq!(stats.segments, runs);
    for n in 0..40 {
        let key = doc(&format!("a{n:03}")).key;
        assert_eq!(db.get(&key).unwrap().unwrap().document, doc(&key.id));
        assert!(db.get(&doc(&format!("b{n:03}")).key).unwrap().is_none());
    }
    // The same commit succeeds now; the unpublished run's files are gone.
    db.commit((0..40).map(|n| {
        Ok(Mutation::Put {
            document: doc(&format!("b{n:03}")),
            guard: Guard::Missing,
        })
    }))
    .unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(db.stats().unwrap().documents, 80);
    // Names only: the open handle's files may not be readable on Windows.
    let sources = fs::read_dir(&temp.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".swdb") && name.starts_with("run-"))
        .count();
    assert_eq!(sources, db.runs.len());
    drop(db);
    assert!(unbound().is_empty(), "{:?}", unbound());
}
