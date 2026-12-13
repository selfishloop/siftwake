//! Documents up to `MAX_DOCUMENT_BYTES` (32 MiB): limits and their errors,
//! correctness through commit, search, merge and every open mode, the
//! manifest version 4 marker, cuts, corruption and process kills.
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{
    Check, Count, Database, Document, Error, Guard, Key, MAX_DOCUMENT_BYTES, Mutation, Options,
    Query,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const MIB: usize = 1024 * 1024;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-large-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Exactly `bytes` of text with varied words; `marker` appears once, near the end.
fn text(bytes: usize, marker: &str) -> String {
    let mut s = String::with_capacity(bytes);
    let mut n = 0u64;
    while s.len() + marker.len() + 24 < bytes {
        n = n
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        s.push_str(["kartal", "zeytin", "limon", "pusula", "deniz"][(n >> 60) as usize % 5]);
        s.push_str(&format!("{} ", (n >> 40) % 5000));
    }
    s.push_str(marker);
    while s.len() < bytes {
        s.push(' ');
    }
    s
}

fn doc(id: &str, text: String) -> Document {
    Document {
        key: Key::new("shared", "large", id),
        title: String::new(),
        text,
        fields: BTreeMap::new(),
        links: vec![],
    }
}

fn put(d: Document) -> Mutation {
    Mutation::Put {
        document: d,
        guard: Guard::Any,
    }
}

fn hits(db: &Database, text: &str) -> Vec<String> {
    let mut q = Query::new("shared");
    q.text = text.into();
    q.limit = 1000;
    q.count = Count::Exact;
    db.search(&q)
        .unwrap()
        .hits
        .into_iter()
        .map(|d| d.key.id)
        .collect()
}

fn text_len(db: &Database, id: &str) -> Option<usize> {
    db.get(&Key::new("shared", "large", id))
        .unwrap()
        .map(|d| d.document.text.len())
}

/// The version of the latest published manifest.
fn manifest_version(dir: &Path) -> u32 {
    let latest = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ready"))
        .max()
        .unwrap();
    let bytes = fs::read(latest).unwrap();
    let json = String::from_utf8_lossy(&bytes[20..bytes.len() - 4]).into_owned();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    v["version"].as_u64().unwrap() as u32
}

#[test]
fn sizes_up_to_the_limit_are_accepted_and_one_byte_more_is_refused() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let sizes = [1024, 255 * 1024, 256 * 1024 + 1, 2 * MIB, 8 * MIB];
    for (n, size) in sizes.iter().enumerate() {
        let marker = format!("isaret{n}x");
        db.commit([put(doc(&n.to_string(), text(*size, &marker)))])
            .unwrap();
        assert_eq!(hits(&db, &marker), [n.to_string()], "{size}");
    }
    // The largest text that fits with its key: accepted.
    let largest = MAX_DOCUMENT_BYTES - 4096;
    db.commit([put(doc("largest", text(largest, "enbuyukx")))])
        .unwrap();
    assert_eq!(text_len(&db, "largest"), Some(largest));
    let before = db.stats().unwrap().sequence;
    // One byte over: refused with the limit in the message, and the
    // ordinary document of the same commit is not written either.
    let over = db.commit([
        put(doc("small", "küçük belge".into())),
        put(doc("over", "x".repeat(MAX_DOCUMENT_BYTES + 1))),
    ]);
    match over {
        Err(Error::Invalid(message)) => {
            assert!(message.contains("shared/large/over"), "{message}");
            assert!(message.contains("the limit is 32 MiB"), "{message}");
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
    assert_eq!(db.stats().unwrap().sequence, before);
    assert_eq!(text_len(&db, "small"), None);
    assert_eq!(text_len(&db, "over"), None);
    // Two near-limit documents overflow the 64 MiB commit frame.
    let frame = db.commit([
        put(doc("f1", "x".repeat(MAX_DOCUMENT_BYTES - 4096))),
        put(doc("f2", "x".repeat(MAX_DOCUMENT_BYTES - 4096))),
        put(doc("f3", "x".repeat(MAX_DOCUMENT_BYTES - 4096))),
    ]);
    assert!(
        matches!(frame, Err(Error::Invalid(ref m)) if m.contains("64 MiB")),
        "{frame:?}"
    );
    assert_eq!(db.stats().unwrap().sequence, before);
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert_eq!(text_len(&db, "largest"), Some(largest));
    assert_eq!(hits(&db, "enbuyukx"), ["largest"]);
}

#[test]
fn chunked_commits_keep_the_chunks_before_an_oversized_document() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let input: Vec<Mutation> = (0..40)
        .map(|n| put(doc(&format!("c{n:02}"), format!("parca {n}"))))
        .chain([put(doc("over", "x".repeat(MAX_DOCUMENT_BYTES + 1)))])
        .collect();
    let error = db.commit_chunked(input).unwrap_err();
    let committed = error.committed.mutations;
    assert!(committed > 0 && committed < 41, "{committed}");
    assert_eq!(hits(&db, "parca").len(), committed);
    assert_eq!(text_len(&db, "over"), None);
}

#[test]
fn large_documents_match_a_model_through_merge_and_every_open() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let mut model: BTreeMap<String, String> = BTreeMap::new();
    let write = |db: &mut Database, model: &mut BTreeMap<String, String>, id: &str, size| {
        let body = text(size, &format!("son{id}x"));
        db.commit([put(doc(id, body.clone()))]).unwrap();
        model.insert(id.into(), body);
    };
    write(&mut db, &mut model, "a", 3 * MIB);
    write(&mut db, &mut model, "b", 6 * MIB);
    db.commit((0..50).map(|n| put(doc(&format!("k{n:02}"), format!("kartal kucuk {n}")))))
        .unwrap();
    for n in 0..50 {
        model.insert(format!("k{n:02}"), format!("kartal kucuk {n}"));
    }
    write(&mut db, &mut model, "a", 4 * MIB); // overwrite
    db.commit([Mutation::Delete {
        key: Key::new("shared", "large", "b"),
        guard: Guard::Any,
    }])
    .unwrap();
    model.remove("b");
    let check = |db: &Database, label: &str| {
        for (id, body) in &model {
            assert_eq!(text_len(db, id), Some(body.len()), "{label} {id}");
        }
        assert_eq!(text_len(db, "b"), None, "{label}");
        assert_eq!(hits(db, "sonax"), ["a"], "{label}");
        assert!(hits(db, "sonbx").is_empty(), "{label}");
        let kartal: Vec<String> = model
            .iter()
            .filter(|(_, b)| b.contains("kartal"))
            .map(|(k, _)| k.clone())
            .collect();
        assert_eq!(hits(db, "kartal"), kartal, "{label}");
    };
    check(&db, "written");
    let reader = db.snapshot_reader().unwrap();
    let snapshot = reader.acquire().unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check(&db, "merged");
    let mut q = Query::new("shared");
    q.text = "sonax".into();
    assert_eq!(snapshot.search(&q).unwrap().hits.len(), 1);
    drop(snapshot);
    drop(reader);
    drop(db);
    for check_mode in [Check::Sealed, Check::Strict] {
        let db = Database::open_with_options(
            &t.0,
            Options {
                check: check_mode,
                ..Options::default()
            },
        )
        .unwrap();
        check(&db, &format!("{check_mode:?}"));
    }
}

#[test]
fn the_first_document_above_two_mib_marks_the_manifest_version_four() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    db.commit([put(doc("s", text(MIB, "kucukx")))]).unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(manifest_version(&t.0), 3, "small documents keep version 3");
    db.commit([put(doc("l", text(3 * MIB, "buyukx")))]).unwrap();
    assert_eq!(manifest_version(&t.0), 4);
    db.commit([Mutation::Delete {
        key: Key::new("shared", "large", "l"),
        guard: Guard::Any,
    }])
    .unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(manifest_version(&t.0), 4, "once large, always large");
    drop(db);
    let mut db = Database::open(&t.0).unwrap();
    db.commit([put(doc("s2", "yine kucuk".into()))]).unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(manifest_version(&t.0), 4, "kept across reopen");
    // The owned path marks it too.
    let o = Temp::new();
    let mut db = Database::open(&o.0).unwrap();
    db.commit(vec![put(doc("l", text(3 * MIB, "buyukx")))])
        .unwrap();
    assert_eq!(manifest_version(&o.0), 4);
    drop(db);
    assert_eq!(text_len(&Database::open(&o.0).unwrap(), "l"), Some(3 * MIB));
}

/// A large document in the WAL: every sampled cut of its frame reopens at
/// the previous commit, and no cut shows a partial document.
#[test]
/// Torn frames of a large commit, as a crash mid-append leaves them. Commits
/// stay in the active WAL with the WAL layer on.
fn cuts_of_a_large_wal_frame_recover_the_previous_commit() {
    let t = Temp::new();
    let mut db = Database::open_with_options(
        &t.0,
        siftwake::Options {
            streamed_wal_layer: true,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    db.commit(vec![put(doc("old", "kalici".into()))]).unwrap();
    let log = fs::read_dir(&t.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.to_str().unwrap().contains("generation-") && p.extension().is_some_and(|x| x == "fdb")
        })
        .max()
        .unwrap();
    let old_end = fs::metadata(&log).unwrap().len() as usize;
    db.commit(vec![put(doc("big", text(5 * MIB, "kesikx")))])
        .unwrap();
    drop(db);
    let bytes = fs::read(&log).unwrap();
    let len = bytes.len();
    assert!(len > old_end + 5 * MIB - 1024);
    let mut cuts: Vec<usize> = (old_end..len).step_by((len - old_end) / 61).collect();
    cuts.extend([old_end, old_end + 1, old_end + 24, len - 32, len - 1]);
    for cut in cuts {
        fs::write(&log, &bytes[..cut]).unwrap();
        let db = Database::open(&t.0).unwrap();
        assert_eq!(db.stats().unwrap().documents, 1, "cut={cut}");
        assert_eq!(text_len(&db, "big"), None, "cut={cut}");
        assert!(text_len(&db, "old").is_some(), "cut={cut}");
    }
    fs::write(&log, &bytes).unwrap();
    assert_eq!(
        text_len(&Database::open(&t.0).unwrap(), "big"),
        Some(5 * MIB)
    );
}

/// A large document in a run: damage is reported, never read as text.
/// A large document with more distinct words than the commit's word budget:
/// its word table spills in the middle of the document. Its words, first and
/// last, are found once each, before and after merge.
#[test]
fn a_document_with_many_distinct_words_spills_its_word_table_midway() {
    let t = Temp::new();
    let mut s = String::from("ilkkelime ");
    let mut n = 0u64;
    while s.len() < 6 * MIB {
        n = n
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        // Nearly every word is new: the table passes its budget many times.
        s.push_str(&format!("kelime{} ortak ", n >> 30));
    }
    s.push_str("sonkelime");
    let mut db = Database::open(&t.0).unwrap();
    db.commit([
        put(doc("many", s)),
        put(doc("other", "ortak ilkkelime değil".into())),
    ])
    .unwrap();
    let check = |db: &Database| {
        assert_eq!(hits(db, "ilkkelime"), ["many", "other"]);
        assert_eq!(hits(db, "sonkelime"), ["many"]);
        assert_eq!(hits(db, "ortak"), ["many", "other"]);
    };
    check(&db);
    db.commit([put(doc("third", "sonkelime ortak".into()))])
        .unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(hits(&db, "sonkelime"), ["many", "third"]);
    drop(db);
    let db = Database::open_with_options(
        &t.0,
        Options {
            check: Check::Strict,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(hits(&db, "ilkkelime"), ["many", "other"]);
    assert_eq!(hits(&db, "ortak"), ["many", "other", "third"]);
}

#[test]
fn get_fields_matches_get_without_the_text() {
    let t = Temp::new();
    let with_fields = |id: &str, text: String| {
        let mut d = doc(id, text);
        d.fields = BTreeMap::from([
            ("mtime".to_string(), serde_json::json!(5)),
            ("tag".to_string(), serde_json::json!("büyük")),
        ]);
        put(d)
    };
    let key = |id: &str| Key::new("shared", "large", id);
    let check = |db: &Database, id: &str| {
        let fields = db.get_fields(&key(id)).unwrap();
        assert_eq!(fields, db.get(&key(id)).unwrap().map(|d| d.document.fields));
        fields
    };
    {
        let mut db = Database::open(&t.0).unwrap();
        db.commit([
            with_fields("big", text(3 * MIB, "alanx")),
            with_fields("small", "kısa".into()),
            with_fields("gone", "silinecek".into()),
        ])
        .unwrap();
        db.commit([Mutation::Delete {
            key: key("gone"),
            guard: Guard::Any,
        }])
        .unwrap();
        assert_eq!(check(&db, "big").unwrap()["tag"], "büyük");
        assert!(check(&db, "small").is_some());
        assert_eq!(check(&db, "gone"), None);
        assert_eq!(check(&db, "absent"), None);
        db.maintain_idle().unwrap();
        assert!(check(&db, "big").is_some());
    }
    // A WAL-layer row (small commit) is read from the WAL.
    let mut db = Database::open_with_options(
        &t.0,
        Options {
            streamed_wal_layer: true,
            ..Options::default()
        },
    )
    .unwrap();
    db.commit([with_fields("wal", "katman".into())]).unwrap();
    assert_eq!(check(&db, "wal").unwrap()["mtime"], 5);
    assert!(check(&db, "big").is_some());
}

#[test]
fn damage_inside_a_large_document_is_refused() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    db.commit([put(doc("big", text(6 * MIB, "hasarx")))])
        .unwrap();
    db.maintain_idle().unwrap();
    drop(db);
    let run = fs::read_dir(&t.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.to_str().unwrap().contains("run-") && p.extension().is_some_and(|x| x == "fdb")
        })
        .max()
        .unwrap();
    let original = fs::read(&run).unwrap();
    for at in [
        original.len() / 3,
        original.len() / 2,
        original.len() - 4096,
    ] {
        let mut bytes = original.clone();
        bytes[at] ^= 0x20;
        fs::write(&run, &bytes).unwrap();
        let strict = Database::open_with_options(
            &t.0,
            Options {
                check: Check::Strict,
                ..Options::default()
            },
        );
        assert!(matches!(strict, Err(Error::Corrupt(_))), "strict at {at}");
        // A sealed open checks blocks on read: the damaged read fails.
        if let Ok(db) = Database::open(&t.0) {
            let read = db.get(&Key::new("shared", "large", "big"));
            assert!(
                matches!(read, Err(Error::Corrupt(_))),
                "sealed read at {at}"
            );
            // Reading only the fields still checks the whole record.
            let fields = db.get_fields(&Key::new("shared", "large", "big"));
            assert!(
                matches!(fields, Err(Error::Corrupt(_))),
                "sealed fields at {at}"
            );
        }
    }
    // A cut run is refused at open.
    fs::write(&run, &original[..original.len() / 2]).unwrap();
    assert!(Database::open(&t.0).is_err());
    fs::write(&run, &original).unwrap();
    assert_eq!(
        text_len(&Database::open(&t.0).unwrap(), "big"),
        Some(6 * MIB)
    );
}

/// The CLI is killed at sampled moments during a large commit: after every
/// kill the commit is either fully visible or absent, and earlier data stays.
#[test]
fn process_kill_during_a_large_commit_keeps_it_whole_or_absent() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    let big = text(12 * MIB, "oldurx");
    let body = |id: &str, text: &str| {
        serde_json::json!({"op":"commit","mutations":[{"op":"put","guard":{"kind":"any"},
            "document":{"key":{"scope":"shared","collection":"large","id":id},"title":"","text":text,"fields":{},"links":[]}}]})
            .to_string()
    };
    let (small, large) = (body("old", "onceki belge"), body("big", &big));
    let mut outcomes = BTreeMap::new();
    for delay_ms in [0u64, 2, 5, 10, 20, 40, 80, 160, 320] {
        let t = Temp::new();
        let mut child = Command::new(env!("CARGO_BIN_EXE_siftwake"))
            .arg(&t.0)
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.as_mut().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        writeln!(input, "{small}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.contains("\"ok\":true"), "{line}");
        writeln!(input, "{large}").unwrap();
        input.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        child.kill().unwrap();
        child.wait().unwrap();
        let db = Database::open(&t.0).unwrap();
        assert!(text_len(&db, "old").is_some(), "delay {delay_ms}");
        let got = text_len(&db, "big");
        assert!(
            got.is_none() || got == Some(big.len()),
            "delay {delay_ms}: {got:?}"
        );
        if got.is_some() {
            assert_eq!(hits(&db, "oldurx"), ["big"], "delay {delay_ms}");
        }
        *outcomes.entry(got.is_some()).or_insert(0) += 1;
    }
    // The sampled delays should cover a kill before the commit finished.
    assert!(
        outcomes.get(&false).copied().unwrap_or(0) > 0,
        "{outcomes:?}"
    );
}

/// Runs (`run-*.fdb`) in `dir`, oldest first.
fn runs(dir: &Path) -> Vec<PathBuf> {
    let mut runs: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name().unwrap().to_str().unwrap().starts_with("run-")
                && p.extension().is_some_and(|x| x == "fdb")
        })
        .collect();
    runs.sort();
    runs
}

/// Merges copy documents above 256 KiB in pieces: a damaged byte inside
/// one fails the merge with Corrupt, nothing damaged is published, and the
/// repaired file merges to the same data.
#[test]
fn a_merge_refuses_a_damaged_large_document_copied_in_pieces() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    db.commit([put(doc("big", text(3 * MIB, "parcax")))])
        .unwrap();
    // One sealed run: a sealed open does not read the document whole.
    db.maintain_idle().unwrap();
    drop(db);
    let run = runs(&t.0).into_iter().next().unwrap();
    let original = fs::read(&run).unwrap();
    for at in [original.len() / 3, original.len() / 2 + 70_001] {
        let mut bytes = original.clone();
        bytes[at] ^= 0x20;
        fs::write(&run, &bytes).unwrap();
        let mut db = Database::open(&t.0).unwrap();
        db.commit([put(doc("small", "kucuk belge".into()))])
            .unwrap();
        db.flush().unwrap();
        let r = db.maintain_idle();
        assert!(matches!(r, Err(Error::Corrupt(_))), "damage at {at}");
        drop(db);
        fs::write(&run, &original).unwrap();
    }
    let mut db = Database::open(&t.0).unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert_eq!(runs(&t.0).len(), 1);
    assert_eq!(text_len(&db, "big"), Some(3 * MIB));
    assert_eq!(hits(&db, "parcax"), ["big"]);
    drop(db);
    let db = Database::open_with_options(
        &t.0,
        Options {
            check: Check::Strict,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(text_len(&db, "big"), Some(3 * MIB));
    assert_eq!(text_len(&db, "small"), Some("kucuk belge".len()));
}

#[test]
#[ignore = "subprocess helper, started by process_kill_during_a_large_merge"]
fn large_merge_child() {
    let dir = std::env::var_os("SIFTWAKE_TEST_MERGE_ROOT").unwrap();
    let mut db = Database::open(dir).unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
}

/// A process running maintenance over large documents is killed at sampled
/// moments: every reopen (strict) has every document whole.
#[test]
fn process_kill_during_a_large_merge_keeps_every_document() {
    use std::process::{Command, Stdio};
    let seed = Temp::new();
    {
        let mut db = Database::open(&seed.0).unwrap();
        for (id, mib) in [("a", 8), ("b", 8), ("c", 4)] {
            db.commit([put(doc(id, text(mib * MIB, &format!("son{id}x"))))])
                .unwrap();
            db.flush().unwrap();
        }
    }
    let files: Vec<PathBuf> = fs::read_dir(&seed.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    let mut finished = 0;
    for delay_ms in [0u64, 20, 60, 120, 250, 500, 1000] {
        let t = Temp::new();
        for f in &files {
            fs::copy(f, t.0.join(f.file_name().unwrap())).unwrap();
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "large_merge_child", "--ignored"])
            .env("SIFTWAKE_TEST_MERGE_ROOT", &t.0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        if child.try_wait().unwrap().is_some() {
            finished += 1;
        }
        let _ = child.kill();
        child.wait().unwrap();
        let db = Database::open_with_options(
            &t.0,
            Options {
                check: Check::Strict,
                ..Options::default()
            },
        )
        .unwrap();
        for (id, mib) in [("a", 8), ("b", 8), ("c", 4)] {
            assert_eq!(text_len(&db, id), Some(mib * MIB), "delay {delay_ms} {id}");
            assert_eq!(hits(&db, &format!("son{id}x")), [id], "delay {delay_ms}");
        }
    }
    // Most sampled kills must land before maintenance finished.
    assert!(finished < 5, "{finished} children finished before the kill");
}
