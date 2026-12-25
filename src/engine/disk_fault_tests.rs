//! A full disk and failing reads and writes at every file operation of a
//! workload (see `durable::fault`): an error is returned as `Io`, nothing
//! acknowledged is lost, a failed transaction is there whole or not at all,
//! and once the fault is over the database goes on.
use super::power_loss_tests::{Model, Step, contents, models, ordinary, searches};
use super::*;
use crate::durable::fault::{self, Kind};
use crate::reclaim::tests::Temp;

/// Fault positions per kind; `FDB_DISK_FAULT_ALL` tests all.
const POSITIONS: usize = 30;

fn device(e: &Error) -> bool {
    matches!(e, Error::Io(_))
}
fn text<T>(r: Result<T>, what: &str) -> std::result::Result<T, String> {
    r.map_err(|e| format!("{what}: {e}"))
}

struct Run<'a> {
    dir: &'a Path,
    options: Options,
    kind: Kind,
    db: Option<Database>,
    cleared: bool,
    failed: Option<String>,
    seen: usize,
}
impl Run<'_> {
    fn clear(&mut self) {
        if !self.cleared {
            (self.failed, self.seen) = fault::clear(self.dir);
            self.cleared = true;
        }
    }
    fn open(&self) -> Result<Database> {
        Database::open_with_options(self.dir, self.options.clone())
    }
    /// Opens; a failure must be the fault and go away with it.
    fn reopen(&mut self) -> std::result::Result<(), String> {
        self.db.take();
        let db = match self.open() {
            Ok(db) => db,
            Err(e) => {
                if !device(&e) || self.cleared {
                    return Err(format!("open reported {e}"));
                }
                self.clear();
                text(self.open(), "open after the fault")?
            }
        };
        self.db = Some(db);
        Ok(())
    }
    /// After a failed call: the content is one of `allowed`, read while the
    /// fault still lasts if the database opens then, and after it.
    fn recover(
        &mut self,
        e: &Error,
        what: &str,
        allowed: &[&Model],
    ) -> std::result::Result<Model, String> {
        if !device(e) && !matches!(e, Error::Poisoned) {
            return Err(format!("{what} reported {e}"));
        }
        let usable = self.db.as_ref().unwrap().stats().is_ok();
        if usable {
            match contents(self.db.as_ref().unwrap()) {
                Ok(found) if allowed.contains(&&found) => {}
                Ok(_) => return Err(format!("{what}: wrong documents in the open handle")),
                Err(e) if device(&e) => {}
                Err(e) => return Err(format!("{what}: read reported {e}")),
            }
        }
        self.clear();
        // A full disk never closes the handle, as what it refuses was not
        // published; only a log frame whose sync failed is in doubt.
        let sync = self.failed.as_ref().is_some_and(|f| f.contains("sync"));
        if !usable && self.kind == Kind::Full && !(self.options.streamed_wal_layer && sync) {
            return Err(format!(
                "{what}: a full disk poisoned the handle at {:?}",
                self.failed
            ));
        }
        if !usable {
            self.reopen()?;
        }
        let found = text(contents(self.db.as_ref().unwrap()), "read after the fault")?;
        if !allowed.contains(&&found) {
            return Err(format!("{what}: documents lost or halved"));
        }
        Ok(found)
    }
}

/// One workload with the fault at `at`; the operations seen and the failed one.
fn attempt(
    options: &Options,
    steps: Vec<Step>,
    kind: Kind,
    at: usize,
) -> (std::result::Result<(), String>, usize, Option<String>) {
    let models = models(&steps);
    let temp = Temp::new();
    std::fs::create_dir_all(&temp.0).unwrap();
    let dir = temp.0.canonicalize().unwrap();
    fault::set(&dir, kind, at);
    let mut run = Run {
        dir: &dir,
        options: options.clone(),
        kind,
        db: None,
        cleared: false,
        failed: None,
        seen: 0,
    };
    let result = (|| {
        run.reopen()?;
        let mut done = 0;
        for step in steps {
            let model = &models[done];
            match step {
                Step::Commit(mutations) => {
                    let next = &models[done + 1];
                    if let Err(e) = run.db.as_mut().unwrap().commit(mutations.clone()) {
                        let found = run.recover(&e, "commit", &[model, next])?;
                        if &found != next {
                            // The same transaction again, with the disk back.
                            let again = run.db.as_mut().unwrap().commit(mutations);
                            text(again, "commit after the fault")?;
                        }
                    }
                    done += 1;
                }
                Step::Maintain => {
                    if let Err(e) = run.db.as_mut().unwrap().maintain_idle() {
                        run.recover(&e, "maintain", &[model])?;
                    }
                }
                Step::Reopen => run.reopen()?,
            }
            let model = &models[done];
            match contents(run.db.as_ref().unwrap()) {
                Ok(found) if &found == model => {}
                Ok(_) => return Err("wrong documents".into()),
                Err(e) if device(&e) && !run.cleared => {}
                Err(e) => return Err(format!("read reported {e}")),
            }
            if let Err(e) = searches(run.db.as_ref().unwrap(), model)
                && (!e.contains("injected") || run.cleared)
            {
                return Err(e);
            }
        }
        run.clear();
        let model = models.last().unwrap();
        if let Err(e) = run.db.as_mut().unwrap().maintain_idle() {
            run.recover(&e, "last maintain", &[model])?;
            text(
                run.db.as_mut().unwrap().maintain_idle(),
                "maintain after the fault",
            )?;
        }
        run.options.check = crate::Check::Strict;
        run.reopen()?;
        let db = run.db.as_ref().unwrap();
        text(db.check_integrity(), "integrity")?;
        if &text(contents(db), "last read")? != model {
            return Err("documents lost at the end".into());
        }
        searches(db, model)
    })();
    run.clear();
    run.db.take();
    (result, run.seen, run.failed)
}

fn faults(options: Options, kind: Kind) {
    faults_with(options, kind, super::streamed::part_rows());
}
/// `faults` with commits written as runs of `rows`.
fn faults_with(options: Options, kind: Kind, rows: usize) {
    let attempt = |options: &Options, steps, kind, at| {
        super::streamed::with_part_rows(rows, || attempt(options, steps, kind, at))
    };
    let (clean, seen, _) = attempt(&options, ordinary(), kind, usize::MAX);
    clean.unwrap();
    let step = if std::env::var_os("FDB_DISK_FAULT_ALL").is_some() {
        1
    } else {
        seen.div_ceil(POSITIONS)
    };
    // One sweep at a time, and few threads in a normal run: all databases of
    // the process share the writer and builder slots other tests wait for.
    static SWEEP: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _sweep = SWEEP.lock().unwrap_or_else(|e| e.into_inner());
    let workers = if step == 1 { 6 } else { 2 };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let hit = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(BTreeMap::<String, (usize, Option<String>)>::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) * step;
                    if at >= seen {
                        break;
                    }
                    let (result, _, failed) =
                        std::panic::catch_unwind(|| attempt(&options, ordinary(), kind, at))
                            .unwrap_or_else(|_| (Err("panic".into()), 0, None));
                    if failed.is_some() {
                        hit.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    if let Err(e) = result {
                        let mut failures = failures.lock().unwrap();
                        failures.entry(e).or_insert((0, failed)).0 += 1;
                    }
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    println!("{kind:?}: {seen} operations, {hit:?} faults");
    assert!(failures.is_empty(), "{failures:#?}");
}
fn light() -> Options {
    Options {
        streamed_wal_layer: true,
        ..Options::with_delta_limits(6, 16 * 1024 * 1024)
    }
}

#[test]
fn a_full_disk_loses_nothing_and_ends_with_the_fault() {
    faults(Options::default(), Kind::Full);
}
#[test]
fn a_failed_write_loses_nothing() {
    faults(Options::default(), Kind::Write);
}
#[test]
fn a_failed_read_is_reported_as_one() {
    faults(Options::default(), Kind::Read);
}
#[test]
fn disk_faults_during_commits_of_many_parts_lose_nothing() {
    for kind in [Kind::Full, Kind::Write, Kind::Read] {
        faults_with(Options::default(), kind, 2);
    }
}
#[test]
fn disk_faults_with_the_light_wal_layer_lose_nothing() {
    for kind in [Kind::Full, Kind::Write, Kind::Read] {
        faults(light(), kind);
    }
}

/// Host ticks until idle.
fn tick(db: &mut Database) -> Result<()> {
    while db.poll_maintenance(std::time::Duration::from_millis(50))? != crate::MaintenanceStep::Idle
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Ok(())
}
fn attached(db: &Database) -> usize {
    (db.runs.iter())
        .filter(|r| r.index.word_index().is_some_and(|w| w.has_grams()))
        .count()
}

/// A cache build that met a full disk used to be given up until the next
/// open: every search of the run scanned documents from then on.
#[test]
fn caches_are_built_once_a_full_disk_has_space_again() {
    let temp = Temp::new();
    let mut db = Database::open_with_options(&temp.0, Options::default()).unwrap();
    let dir = temp.0.canonicalize().unwrap();
    db.commit(vec![super::power_loss_tests::put(0, 0, 20)])
        .unwrap();
    db.flush().unwrap();
    for run in &db.runs {
        run.index.mark_damaged(crate::segment::DAMAGED_WORDS);
    }
    fault::set(&dir, Kind::Full, 0);
    let ticked = tick(&mut db);
    let (failed, _) = fault::clear(&dir);
    ticked.unwrap();
    assert!(failed.is_some(), "no build met the full disk");
    assert_eq!(attached(&db), 0);
    assert_eq!(db.derived.retry_now(), 1);
    tick(&mut db).unwrap();
    assert_eq!(attached(&db), db.runs.len());
}

/// A merge that failed beside the writer is reported by maintenance, once; a
/// commit that has room is not refused for it.
#[test]
fn a_failed_merge_does_not_refuse_the_next_commit() {
    let temp = Temp::new();
    let mut db = Database::open_with_options(&temp.0, Options::default()).unwrap();
    let dir = temp.0.canonicalize().unwrap();
    let mut n = 0;
    let mut commit = |db: &mut Database| {
        n += 1;
        db.commit(vec![super::power_loss_tests::put(n, 0, 20)])
            .map(|_| n)
    };
    for _ in 0..200 {
        commit(&mut db).unwrap();
        if db.job.is_none() {
            continue;
        }
        fault::set(&dir, Kind::Full, 0);
        while !db.job.as_ref().unwrap().handle.is_finished() {
            std::thread::yield_now();
        }
        if fault::clear(&dir).0.is_none() {
            continue; // The merge was faster than the fault.
        }
        let last = commit(&mut db).unwrap();
        assert_eq!(contents(&db).unwrap().len(), last);
        let error = db.poll_maintenance(std::time::Duration::from_millis(5));
        assert!(matches!(error, Err(Error::Io(_))), "{error:?}");
        tick(&mut db).unwrap();
        assert_eq!(contents(&db).unwrap().len(), last);
        return;
    }
    panic!("no merge met the full disk");
}

/// The same for the flush of the light WAL layer: the WAL still holds every
/// commit, so neither a flush that failed beside the writer nor one that
/// could not start, or not follow, may refuse a commit or close the handle.
#[test]
fn a_failed_light_flush_does_not_refuse_commits() {
    let temp = Temp::new();
    let options = Options {
        streamed_wal_layer: true,
        ..Options::default()
    };
    let mut db = Database::open_with_options(&temp.0, options).unwrap();
    let dir = temp.0.canonicalize().unwrap();
    // Every document is read back and found by the search.
    let count = |db: &Database| {
        let found = (0..)
            .take_while(|n| {
                db.get(&super::power_loss_tests::key(n + 1))
                    .unwrap()
                    .is_some()
            })
            .count();
        let mut q = Query::new("shared");
        q.text = "deniz".into();
        q.count = crate::Count::Exact;
        assert_eq!(db.search(&q).unwrap().total.count(), found);
        found
    };
    let mut n = 0;
    let commit = |db: &mut Database, n: &mut usize| {
        db.commit(vec![super::power_loss_tests::put(*n + 1, 0, 20)])?;
        *n += 1;
        Ok::<_, Error>(*n)
    };
    let mut met = 0;
    for _ in 0..40 {
        commit(&mut db, &mut n).unwrap();
        assert!(db.start_light_flush().unwrap());
        fault::set(&dir, Kind::Full, 0);
        while !db.light_flush.as_ref().unwrap().finished() {
            std::thread::yield_now();
        }
        let failed = fault::clear(&dir).0.is_some();
        let last = commit(&mut db, &mut n).unwrap();
        assert_eq!(count(&db), last);
        if failed {
            met += 1;
            let error = db.poll_maintenance(std::time::Duration::from_millis(5));
            assert!(matches!(error, Err(Error::Io(_))), "{error:?}");
        }
    }
    assert!(met > 0, "no flush met the full disk");
    // Every operation of a commit beside a running flush, and of one that
    // starts a flush: once the WAL frame is synced the commit is there.
    for start in [false, true] {
        for at in 0..200 {
            tick(&mut db).unwrap();
            db.flush().unwrap();
            if start {
                for _ in 0..255 {
                    commit(&mut db, &mut n).unwrap();
                }
            } else {
                commit(&mut db, &mut n).unwrap();
                db.start_light_flush().unwrap();
                while !db.light_flush.as_ref().unwrap().finished() {
                    std::thread::yield_now();
                }
            }
            let before = count(&db);
            fault::set(&dir, Kind::Full, at);
            let done = commit(&mut db, &mut n);
            let met = fault::clear(&dir).0;
            match done {
                Ok(last) => assert_eq!(count(&db), last, "{start} {at}"),
                // Refused by the frame itself.
                Err(_) => {
                    drop(db);
                    db = Database::open_with_options(
                        &temp.0,
                        Options {
                            streamed_wal_layer: true,
                            ..Options::default()
                        },
                    )
                    .unwrap();
                    // A frame that was written but whose sync failed is in
                    // doubt: there or not, and the handle was closed for it.
                    n = count(&db);
                    assert!(n == before || n == before + 1, "{start} {at}: {met:?}");
                }
            }
            if met.is_none() {
                break;
            }
            let _ = db.poll_maintenance(std::time::Duration::from_millis(1));
        }
    }
    drop(db);
    let db = Database::open(&temp.0).unwrap();
    assert_eq!(count(&db), n);
}

/// Commits refused by a full disk must not use up what is left of it.
#[test]
fn refused_commits_leave_no_files() {
    refused_commit(1);
    // In parts, some merged before the publication.
    super::streamed::with_part_rows(2, || refused_commit(12));
}
fn refused_commit(documents: usize) {
    let temp = Temp::new();
    let mut db = Database::open_with_options(&temp.0, Options::default()).unwrap();
    let dir = temp.0.canonicalize().unwrap();
    db.commit(vec![super::power_loss_tests::put(0, 0, 20)])
        .unwrap();
    tick(&mut db).unwrap();
    let names = || -> BTreeSet<String> {
        (std::fs::read_dir(&dir).unwrap())
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    let before = names();
    let mut refused = 0;
    for at in 0.. {
        fault::set(&dir, Kind::Full, at);
        let batch = (1..=documents).map(|n| super::power_loss_tests::put(n, 0, 20));
        let result = db.commit(batch.collect::<Vec<_>>());
        fault::clear(&dir);
        if result.is_ok() {
            break;
        }
        refused += 1;
        // Nothing was published: the handle serves searches all the while.
        assert_eq!(contents(&db).unwrap().len(), 1, "position {at}");
        let left: Vec<_> = names().difference(&before).cloned().collect();
        assert!(left.is_empty(), "position {at} left {left:?}");
    }
    assert!(refused > 8, "{refused}");
}

/// On a full disk a database still opens and answers.
#[test]
fn a_database_opens_and_reads_on_a_full_disk() {
    let temp = Temp::new();
    let mut db = Database::open_with_options(&temp.0, Options::default()).unwrap();
    let dir = temp.0.canonicalize().unwrap();
    db.commit(vec![super::power_loss_tests::put(0, 0, 20)])
        .unwrap();
    drop(db);
    for sealed in [false, true] {
        if sealed {
            let mut db = Database::open_with_options(&temp.0, Options::default()).unwrap();
            tick(&mut db).unwrap();
        }
        fault::set(&dir, Kind::Full, 0);
        let read =
            Database::open_with_options(&temp.0, Options::default()).and_then(|db| contents(&db));
        fault::clear(&dir);
        assert_eq!(read.unwrap().len(), 1, "sealed: {sealed}");
    }
}
