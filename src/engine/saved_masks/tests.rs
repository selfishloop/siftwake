use super::*;
use crate::reclaim::tests::{Temp, doc};

fn put(id: usize, text: &str) -> Mutation {
    let mut document = doc(&format!("{id:04}"));
    document.text = format!("ortak {text}");
    Mutation::Put {
        document,
        guard: Guard::Any,
    }
}
fn delete(id: usize) -> Mutation {
    Mutation::Delete {
        key: doc(&format!("{id:04}")).key,
        guard: Guard::Any,
    }
}
/// Four runs that share keys; 290 documents, 80 of them changed.
fn prepared(t: &Temp) {
    let mut db = Database::open(&t.0).unwrap();
    db.set_revision_reclamation(false);
    db.commit((0..200).map(|n| put(n, "eski"))).unwrap();
    db.commit((150..300).map(|n| put(n, "eski"))).unwrap();
    db.commit((20..100).map(|n| put(n, "yeni"))).unwrap();
    db.flush().unwrap();
    db.commit((100..110).map(delete)).unwrap();
    db.flush().unwrap();
    assert_eq!(db.runs.len(), 4);
    db.save_masks(true);
}
fn masks(db: &Database) -> Vec<Vec<u64>> {
    (0..db.runs.len())
        .map(|n| db.first_mask(n).unwrap())
        .collect()
}
/// The masks at open, the counts and the hits are those of a strict open.
fn check(t: &Temp, exact: bool) {
    let found = {
        let db = Database::open(&t.0).unwrap();
        assert_eq!(db.saved_masks == Some(db.descriptors()), exact);
        observed(&db)
    };
    let options = Options {
        check: crate::Check::Strict,
        ..Options::default()
    };
    let db = Database::open_with_options(&t.0, options).unwrap();
    assert_eq!(db.saved_masks, Some(vec![]));
    assert_eq!(found, observed(&db));
}
fn observed(db: &Database) -> (Vec<Vec<u64>>, usize, Vec<usize>) {
    let count = |text: &str| {
        let mut query = Query::new("shared");
        query.text = text.into();
        query.count = crate::Count::Exact;
        db.search(&query).unwrap().total.count()
    };
    let counts = ["ortak", "eski", "yeni"].map(count).to_vec();
    (masks(db), db.stats().unwrap().documents, counts)
}
fn file(t: &Temp) -> PathBuf {
    let mut found: Vec<_> = fs::read_dir(&t.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_str().unwrap().ends_with(SUFFIX))
        .collect();
    assert_eq!(found.len(), 1);
    found.pop().unwrap()
}

#[test]
fn an_open_takes_the_saved_masks() {
    let t = Temp::new();
    prepared(&t);
    check(&t, true);
    let db = Database::open(&t.0).unwrap();
    assert_eq!(observed(&db).1, 290);
    assert_eq!(observed(&db).2, [290, 210, 80]);
}

/// Runs added after the file, by a process that then ended without a close.
#[test]
fn newer_runs_are_looked_up() {
    let t = Temp::new();
    prepared(&t);
    for change in [put(5, "yeni"), delete(6), put(400, "yeni"), put(20, "eski")] {
        let mut db = Database::open(&t.0).unwrap();
        db.set_revision_reclamation(false);
        db.saved_masks = None; // Writes no file when it is dropped.
        db.commit([change]).unwrap();
        db.flush().unwrap();
        db.wait_for_compaction().unwrap();
        drop(db);
        check(&t, false);
    }
}

#[test]
fn a_damaged_or_foreign_file_is_not_used() {
    let t = Temp::new();
    prepared(&t);
    let path = file(&t);
    let good = fs::read(&path).unwrap();
    let runs = Database::open(&t.0).unwrap().descriptors();
    let known = decode(&good, &runs).unwrap();
    for at in 0..good.len() {
        assert!(decode(&good[..at], &runs).is_none(), "cut at {at}");
        let mut bad = good.clone();
        bad[at] ^= 1;
        assert!(decode(&bad, &runs).is_none(), "byte {at}");
    }
    let mut other = runs.clone();
    other[1].checksum ^= 1;
    assert!(decode(&good, &other).is_none());
    assert!(decode(&good, &runs[..3]).is_none());
    assert_eq!(decode(&good, &runs).unwrap(), known);
    for bytes in [vec![], good[..good.len() / 2].to_vec(), vec![0; good.len()]] {
        fs::write(&path, bytes).unwrap();
        check(&t, false);
        // The close wrote a good one again.
        check(&t, true);
    }
    fs::remove_file(&path).unwrap();
    check(&t, false);
}

/// A valid CRC over slots the run does not have.
#[test]
fn slots_outside_the_run_are_refused() {
    let source = |keys| Source {
        kind: Kind::Run,
        id: 1,
        end: 9,
        checksum: 7,
        sequence: 3,
        keys,
        fdb: false,
    };
    let bytes = |mask: &[u64]| {
        let mut cache = MaskCache::default();
        cache.remember(1, 1, false, mask);
        encode(&[source(70)], &cache).unwrap()
    };
    for mask in [[1, 1 << 5], [u64::MAX, 0b11_1111]] {
        assert_eq!(decode(&bytes(&mask), &[source(70)]).unwrap(), [mask]);
    }
    for mask in [[1, 1 << 6], [u64::MAX, 0b111_1111]] {
        assert!(decode(&bytes(&mask), &[source(70)]).is_none());
    }
}

/// Saved at close from what readers were given, and gone with its run.
#[test]
fn a_close_saves_and_a_merge_removes_the_file() {
    let t = Temp::new();
    prepared(&t);
    let first = file(&t);
    let mut db = Database::open(&t.0).unwrap();
    db.set_revision_reclamation(false);
    let _reader = db.snapshot_reader().unwrap();
    db.commit((30..60).map(|n| put(n, "eski"))).unwrap();
    db.flush().unwrap();
    assert_eq!(db.runs.len(), 5);
    drop(_reader);
    drop(db);
    check(&t, true);
    let mut db = Database::open(&t.0).unwrap();
    db.maintain_idle().unwrap();
    // One run is left, and nothing newer that could hide its keys.
    assert_eq!(db.runs.len(), 1);
    drop(db);
    assert!(!first.exists());
    check(&t, false);
}
