//! A damaged derived cache file (`*.idx` beside a run) is never the source
//! of truth: open and every search still answer as with sound caches, a
//! damaged cache is never reported as a corrupt database, and maintenance
//! replaces it.
use serde_json::json;
use siftwake::{Database, Document, Guard, Key, Match, Mutation, Options, Query, Sort, SortOrder};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("siftwake-damage-{name}-{}", std::process::id()));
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

const WORDS: &[&str] = &[
    "kendisine",
    "çıkacağını",
    "ışık",
    "ormanların",
    "olduğu",
    "büyük",
    "ve",
    "zafer",
    "güzeli",
    "istanbul",
    "kartal",
    "talep",
    "deniz",
    "kitaplarımızdan",
];
const TERMS: &[&str] = &[
    "kendi",
    "ışık",
    "tal",
    "ve",
    "olduğu büyük",
    "deniz kartal",
    "zzz",
    // Too short for the gram lists: from the documents to the dictionary.
    "zz",
    "ış",
];

fn options() -> Options {
    Options {
        sorted_fields: vec!["mtime".into(), "size".into()],
        ..Default::default()
    }
}

fn put(n: u64, seed: &mut u64) -> Mutation {
    let mut next = || {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 33) as usize
    };
    let text: Vec<&str> = (0..8).map(|_| WORDS[next() % WORDS.len()]).collect();
    let mut fields = BTreeMap::new();
    fields.insert("mtime".into(), json!((next() % 500) as i64));
    fields.insert("size".into(), json!((next() % 300) as i64));
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", &format!("{n:04}")),
            title: String::new(),
            text: text.join(" "),
            fields,
            links: vec![],
        },
        guard: Guard::Any,
    }
}

/// Two runs with every cache on disk.
fn populate(dir: &Path) {
    let mut db = Database::open_with_options(dir, options()).unwrap();
    let mut seed = 7;
    for batch in 0..2u64 {
        db.commit(
            (0..300)
                .map(|n| put(batch * 300 + n, &mut seed))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.flush().unwrap();
    }
    db.wait_for_derived_indexes().unwrap();
}

type Answers = Vec<(String, Vec<String>)>;

fn answers(db: &Database) -> siftwake::Result<Answers> {
    let mut out = Vec::new();
    for term in TERMS {
        for matching in [Match::Word, Match::Prefix, Match::Substring] {
            for sort in [
                Sort::Key,
                Sort::field("mtime", SortOrder::Desc),
                Sort::field("size", SortOrder::Asc),
                Sort::Relevance,
            ] {
                let mut q = Query::new("shared");
                q.collection = Some("files".into());
                q.text = (*term).into();
                q.limit = 20;
                q.matching = matching;
                q.sort = sort.clone();
                // How rare each of two terms is comes from the dictionaries
                // that are there: without one the same documents may change
                // places. One term has no such weight.
                let weighed = sort == Sort::Relevance && term.contains(' ');
                if weighed {
                    q.limit = 1000;
                }
                let hits = db.search(&q)?.hits.into_iter();
                let mut ids: Vec<String> = hits.map(|h| h.key.id).collect();
                if weighed {
                    ids.sort();
                }
                out.push((format!("{term:?} {matching:?} {sort:?}"), ids));
            }
        }
    }
    Ok(out)
}

fn derived(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            n.starts_with("run-")
                && (n.ends_with(".words.idx")
                    || n.ends_with(".grams.idx")
                    || n.ends_with(".order.idx")
                    || n.contains(".sort-"))
        })
        .collect();
    files.sort();
    files
}

/// Every derived cache kind, damaged in its header, its middle and its last
/// byte: same answers, no error, and maintenance writes a sound file again.
#[test]
fn damaged_derived_caches_answer_as_sound_ones_and_are_rebuilt() {
    let reference = Temp::new("ref");
    populate(&reference.0);
    let want = answers(&Database::open_with_options(&reference.0, options()).unwrap()).unwrap();
    let files = derived(&reference.0);
    let kinds = |suffix: &str| {
        files
            .iter()
            .filter(|p| p.to_string_lossy().contains(suffix))
            .count()
    };
    assert!(kinds(".words.idx") > 0 && kinds(".order.idx") > 0 && kinds(".sort-") > 0);
    let mut failures = Vec::new();
    for index in 0..files.len() {
        for place in 0..3 {
            // Each case on a fresh copy of the same database.
            let t = Temp::new(&format!("case-{index}-{place}"));
            populate(&t.0);
            let file = &derived(&t.0)[index];
            let sound = fs::read(file).unwrap();
            let at = [20, sound.len() / 2, sound.len() - 1][place];
            let mut bad = sound.clone();
            bad[at] ^= 0x5a;
            fs::write(file, &bad).unwrap();
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let label = format!("{name} byte {at}/{}", sound.len());
            let mut db = match Database::open_with_options(&t.0, options()) {
                Err(e) => {
                    failures.push(format!("{label}: open {e}"));
                    continue;
                }
                Ok(db) => db,
            };
            match answers(&db) {
                Err(e) => failures.push(format!("{label}: search {e}")),
                Ok(got) if got != want => {
                    let q = &got.iter().zip(&want).find(|(a, b)| a != b).unwrap().0.0;
                    failures.push(format!("{label}: wrong answer {q}"));
                }
                Ok(_) => {}
            }
            if let Err(e) = db
                .maintain_idle()
                .and_then(|_| db.wait_for_derived_indexes())
            {
                failures.push(format!("{label}: maintain {e}"));
            }
            drop(db);
            let db = Database::open_with_options(&t.0, options()).unwrap();
            match answers(&db) {
                Ok(got) if got == want => {}
                other => failures.push(format!(
                    "{label}: after maintenance {}",
                    other.err().map_or("wrong answer".into(), |e| e.to_string())
                )),
            }
            if derived(&t.0).iter().any(|f| fs::read(f).unwrap() == bad) {
                failures.push(format!("{label}: damaged file still in place"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Host ticks alone, no search: a words, grams or order cache damaged in its
/// data is found by the background check, one damaged in its header or cut
/// short by the open. The run is reported as damaged and the cache rebuilt
/// before Idle.
#[test]
fn host_ticks_find_and_rebuild_damage_before_any_search() {
    use siftwake::MaintenanceStep;
    use std::time::Duration;
    let reference = Temp::new("tick-ref");
    populate(&reference.0);
    let want = answers(&Database::open_with_options(&reference.0, options()).unwrap()).unwrap();
    let count = derived(&reference.0).len();
    let mut checked = 0;
    for case in 0..count * 5 {
        let (index, place) = (case / 5, case % 5);
        let t = Temp::new(&format!("tick-{case}"));
        populate(&t.0);
        let file = derived(&t.0)[index].clone();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        // Field caches are fully checked when loaded.
        if name.contains(".sort-") {
            continue;
        }
        let sound = fs::read(&file).unwrap();
        let mut bad = sound.clone();
        match place {
            0 => bad[sound.len() / 2] ^= 0x5a,
            1 => bad[2] ^= 1,
            2 => bad[20] ^= 0x5a,
            3 => bad.truncate(40),
            _ => bad.truncate(sound.len() - 1),
        }
        let name = format!("{name} place {place}");
        fs::write(&file, &bad).unwrap();
        let mut db = Database::open_with_options(&t.0, options()).unwrap();
        let known = usize::from(place != 0);
        assert_eq!(db.damaged_index_runs(), known, "{name}: known at open");
        let mut seen = 0;
        let started = std::time::Instant::now();
        loop {
            let step = db.poll_maintenance(Duration::from_millis(50)).unwrap();
            seen = seen.max(db.damaged_index_runs());
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "{name}: maintenance never idle"
            );
            match step {
                MaintenanceStep::Idle => break,
                // A worker builds the cache: the host polls again later.
                MaintenanceStep::Pending => std::thread::sleep(Duration::from_millis(5)),
                MaintenanceStep::Progressed => {}
            }
        }
        assert_eq!(seen, 1, "{name}: damage found by ticks");
        assert_eq!(db.damaged_index_runs(), 0, "{name}: rebuilt before Idle");
        assert_eq!(answers(&db).unwrap(), want, "{name}");
        assert!(
            derived(&t.0).iter().all(|f| fs::read(f).unwrap() != bad),
            "{name}: damaged file still in place"
        );
        checked += 1;
    }
    assert!(checked >= 20, "{checked} caches checked");
}

/// A cache of another run or format version, or none at all, is built again
/// without calling the index damaged. A damaged order no field asks for any
/// more is still replaced: the report ends.
#[test]
fn a_missing_or_foreign_cache_is_not_reported_as_damaged() {
    let t = Temp::new("foreign");
    populate(&t.0);
    for suffix in [".words.idx", ".order.idx"] {
        let files: Vec<_> = (derived(&t.0).into_iter())
            .filter(|p| p.to_string_lossy().ends_with(suffix))
            .collect();
        assert!(files.len() >= 2, "{suffix}");
        let sound = fs::read(&files[0]).unwrap();
        fs::copy(&files[1], &files[0]).unwrap();
        let db = Database::open_with_options(&t.0, options()).unwrap();
        assert_eq!(db.damaged_index_runs(), 0, "{suffix}: another run's");
        drop(db);
        fs::remove_file(&files[0]).unwrap();
        let db = Database::open_with_options(&t.0, options()).unwrap();
        assert_eq!(db.damaged_index_runs(), 0, "{suffix}: missing");
        drop(db);
        fs::write(&files[0], &sound).unwrap();
    }
    let order = (derived(&t.0).into_iter())
        .find(|p| p.to_string_lossy().ends_with(".order.idx"))
        .unwrap();
    let mut bad = fs::read(&order).unwrap();
    bad[20] ^= 0x5a;
    fs::write(&order, &bad).unwrap();
    let unsorted = Options {
        sorted_fields: vec![],
        ..Default::default()
    };
    let mut db = Database::open_with_options(&t.0, unsorted).unwrap();
    assert_eq!(db.damaged_index_runs(), 1);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert_eq!(db.damaged_index_runs(), 0);
}

/// A cache block is checked once per handle. Another writer changing a
/// checked block in place must not change an answer: the write is refused
/// while the file is open, or the damage is found.
#[cfg(windows)]
#[test]
fn caches_written_in_place_while_open_never_change_an_answer() {
    use std::os::windows::fs::FileExt;
    let t = Temp::new("in-place");
    populate(&t.0);
    let want = answers(&Database::open_with_options(&t.0, options()).unwrap()).unwrap();
    let (mut tried, mut wrong) = (0, Vec::new());
    let mut written = 0;
    for file in derived(&t.0) {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let len = fs::metadata(&file).unwrap().len();
        // Spread over the file; each write costs a round of queries.
        for at in (128..len).step_by((len as usize / 24).max(1)) {
            // A fresh handle: one that found damage no longer uses the cache.
            let db = Database::open_with_options(&t.0, options()).unwrap();
            // Every block the queries use is checked now.
            assert_eq!(answers(&db).unwrap(), want);
            tried += 1;
            let Ok(f) = fs::OpenOptions::new().read(true).write(true).open(&file) else {
                continue;
            };
            let mut b = [0u8];
            f.seek_read(&mut b, at).unwrap();
            f.seek_write(&[b[0] ^ 1], at).unwrap();
            written += 1;
            match answers(&db) {
                Ok(got) if got == want => {}
                Ok(_) => wrong.push(format!("{name} byte {at}/{len}: wrong answer")),
                Err(e) => wrong.push(format!("{name} byte {at}/{len}: {e}")),
            }
            drop(db);
            f.seek_write(&b, at).unwrap();
            if wrong.len() >= 10 {
                break;
            }
        }
    }
    assert!(tried > 0);
    assert!(wrong.is_empty(), "{written} writes:\n{}", wrong.join("\n"));
}

/// The files whose blocks a handle checks once refuse other writers for as
/// long as the database uses them: the handles a commit wrote them with,
/// the ones maintenance opens beside those, after a merge and a reopen.
#[cfg(windows)]
#[test]
fn index_and_cache_files_refuse_writers_while_in_use() {
    let t = Temp::new("refuse");
    let check = |stage: &str, db: &Database| {
        let live = siftwake::diag::DiagnosticInfo::segment_liveness(db).unwrap();
        let mut seen = 0;
        for run in &live {
            for suffix in ["idx", "words.idx", "grams.idx"] {
                let path = t.0.join(format!("run-{:016x}.{suffix}", run.source_id));
                if !path.exists() {
                    continue;
                }
                seen += 1;
                assert!(
                    fs::OpenOptions::new().write(true).open(&path).is_err(),
                    "{stage}: {} is writable",
                    path.display()
                );
                fs::read(&path).unwrap();
            }
        }
        assert!(seen >= 2, "{stage}: {seen} files");
    };
    let mut db = Database::open_with_options(&t.0, options()).unwrap();
    let mut seed = 7;
    for batch in 0..3u64 {
        let puts = (0..300).map(|n| put(batch * 300 + n, &mut seed));
        db.commit(puts.collect::<Vec<_>>()).unwrap();
        db.flush().unwrap();
        check("flush", &db);
    }
    db.wait_for_derived_indexes().unwrap();
    check("caches", &db);
    let want = answers(&db).unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check("merge", &db);
    assert_eq!(answers(&db).unwrap(), want);
    drop(db);
    let db = Database::open_with_options(&t.0, options()).unwrap();
    assert_eq!(answers(&db).unwrap(), want);
    check("reopen", &db);
}
