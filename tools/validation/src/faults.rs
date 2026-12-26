//! Process kills, power cuts (writer and verify run on the VM, the controller
//! keeps the acknowledged list elsewhere) and a really full disk.
use crate::{Result, correct, data::*, model::Model};
use serde_json::json;
use siftwake::*;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const IDS: usize = 3000;
const BATCH: usize = 40;

fn options(light: bool) -> Options {
    Options {
        streamed_wal_layer: light,
        max_delta_keys: 300,
        ..correct::options()
    }
}
fn say(what: &str, n: u64) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{what} {n}").and_then(|()| out.flush());
}

/// Commits batches for ever. `c n` before commit n, `a n` once it returned;
/// other letters mark what runs. A killed process leaves its last line.
pub fn writer(dir: &str, ids: usize, batch: usize, light: bool, stop: u64) -> Result<()> {
    say("o", 0);
    let mut db = Database::open_with_options(dir, options(light))?;
    let mut state = State::replay(ids, batch, db.stats()?.sequence);
    say("a", state.seq);
    let backup = format!("{dir}-backup");
    while stop == 0 || state.seq < stop {
        let mutations = state.mutations();
        say("c", state.seq);
        assert_eq!(db.commit(mutations)?, state.seq);
        say("a", state.seq);
        if state.seq % 3 == 0 {
            say("p", state.seq);
            db.poll_maintenance(Duration::from_millis(5))?;
        }
        if state.seq % 17 == 0 {
            say("m", state.seq);
            db.maintain_idle()?;
        }
        // Commits go on beside it; the next maintenance ends it.
        #[cfg(merge_all)]
        if state.seq % 23 == 0 {
            say("w", state.seq);
            db.start_merge_all()?;
            if state.seq % 2 == 0 {
                db.merge_all()?;
            }
        }
        if state.seq % 29 == 0 {
            say("d", state.seq);
            db.wait_for_derived_indexes()?;
        }
        if state.seq % 41 == 0 {
            say("b", state.seq);
            let _ = std::fs::remove_dir_all(&backup);
            db.snapshot_reader()?.acquire()?.backup(&backup, None)?;
        }
        if state.seq % 53 == 0 {
            say("o", state.seq);
            drop(db);
            db = Database::open_with_options(dir, options(light))?;
        }
    }
    Ok(())
}

/// Everything of an open database against the replayed state.
fn compare(db: &mut Database, state: &State, queries: usize) -> Result<()> {
    if db.stats()?.sequence != state.seq {
        return Err(format!("sequence {} not {}", db.stats()?.sequence, state.seq).into());
    }
    let mut model = Model::default();
    for (id, ver) in state.live() {
        model.put(document(id, ver, mixed_bytes(id, ver)), ver);
    }
    let mut keys = vec![];
    db.snapshot_reader()?.acquire()?.visit_keys(|k| {
        keys.push(k.clone());
        Ok(())
    })?;
    keys.sort();
    if !keys.iter().eq(model.0.keys()) {
        return Err(format!("{} documents, expected {}", keys.len(), model.0.len()).into());
    }
    for row in model.0.values() {
        let stored = db.get(&row.document.key)?.ok_or("missing document")?;
        if stored.version != row.version || stored.document != row.document {
            return Err(format!("document {} differs", row.document.key.id).into());
        }
    }
    let docs: Vec<_> = model.0.values().map(|r| &r.document).collect();
    let mut r = Rng::new(state.seq, 3);
    for _ in 0..queries {
        if docs.is_empty() {
            break;
        }
        let mut q = correct::random_query(&mut r, &docs);
        q.offset = q.offset.min(500);
        match db.search(&q) {
            Err(Error::Invalid(_)) => {}
            _ => drop(model.check(db, &q)?),
        }
    }
    Ok(())
}

/// Open after a crash: between the last acknowledged batch and the one in
/// flight, all of it right, sound, and writable.
fn verify(
    dir: &Path,
    ids: usize,
    batch: usize,
    light: bool,
    low: u64,
    high: u64,
) -> Result<(u64, f64)> {
    let t = Instant::now();
    let mut db = Database::open_with_options(dir, options(light))?;
    let open = t.elapsed().as_secs_f64() * 1000.0;
    let seq = db.stats()?.sequence;
    if seq < low || seq > high {
        return Err(format!("sequence {seq}, acknowledged {low}, at most {high}").into());
    }
    let mut state = State::replay(ids, batch, seq);
    compare(&mut db, &state, 25)?;
    let report = db.check_now()?;
    if !report.is_sound() {
        return Err(format!("full check: {report:?}").into());
    }
    for _ in 0..2 {
        db.commit(state.mutations())?;
    }
    drop(db);
    let mut db = Database::open_with_options(dir, options(light))?;
    compare(&mut db, &state, 5)?;
    Ok((state.seq, open))
}

pub fn verify_cli(dir: &str, ids: usize, batch: usize, light: bool, low: u64) -> Result<()> {
    let (seq, open) = verify(Path::new(dir), ids, batch, light, low, u64::MAX)?;
    println!(
        "{}",
        json!({"status": "PASS", "acknowledged": low, "recovered": seq - 2, "open_ms": open})
    );
    Ok(())
}

pub fn kill(dir: &str, rounds: u64, light: bool) -> Result<()> {
    let path = Path::new(dir);
    let mut r = Rng::new(rounds, u64::from(light));
    let mut phases: BTreeMap<String, u64> = BTreeMap::new();
    let (mut opens, mut in_flight, mut low, mut failed) = (vec![], 0u64, 0, 0);
    for round in 0..rounds {
        if round % 25 == 0 {
            let _ = std::fs::remove_dir_all(path);
            low = 0;
        }
        // Wait for a phase to begin some batches in, then a moment more.
        let phase = ["c", "a", "p", "m", "w", "d", "b", "o"][(round % 8) as usize];
        let after = if phase == "o" {
            0
        } else {
            low + 1 + r.below(12) as u64
        };
        let wait = match phase {
            "c" | "a" | "p" | "o" => r.below(12_000),
            _ => r.below(120_000),
        };
        let mut child = Command::new(std::env::current_exe()?)
            .args(["writer", dir, "3000", "40", if light { "1" } else { "0" }])
            .stdout(Stdio::piped())
            .spawn()?;
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut last = String::new();
        let mut armed = false;
        let mut started = low;
        let mut note = |line: String| {
            if let Some((what, n)) = line.split_once(' ') {
                let n: u64 = n.parse().unwrap_or(0);
                match what {
                    "a" => low = low.max(n),
                    "c" => started = started.max(n),
                    _ => {}
                }
                last = what.into();
            }
            low
        };
        while let Some(Ok(line)) = lines.next() {
            let hit = line.starts_with(phase);
            let seen = note(line);
            if hit && seen >= after {
                armed = true;
                break;
            }
        }
        if !armed {
            return Err(format!("round {round}: the writer ended by itself").into());
        }
        std::thread::sleep(Duration::from_micros(wait as u64));
        child.kill()?;
        child.wait()?;
        for line in lines.map_while(|l| l.ok()) {
            note(line);
        }
        *phases.entry(last.clone()).or_default() += 1;
        let backup = format!("{dir}-backup");
        if last == "b" && Path::new(&backup).exists() {
            // A copy cut short must not open as a database with documents.
            if let Ok(db) = Database::open(&backup) {
                let seq = db.stats()?.sequence;
                drop(db);
                verify(Path::new(&backup), IDS, BATCH, false, seq, seq)
                    .map_err(|e| format!("round {round}: backup: {e}"))?;
            }
        }
        match verify(path, IDS, BATCH, light, low, started) {
            Ok((seq, open)) => {
                in_flight += u64::from(seq - 2 > low);
                low = seq;
                opens.push(open);
            }
            Err(e) => {
                failed += 1;
                println!(
                    "{}",
                    json!({"round": round, "phase": last, "error": e.to_string()})
                );
                let _ = Command::new("cp")
                    .args(["-r", dir, &format!("{dir}-failed-{round}")])
                    .status();
                let _ = std::fs::remove_dir_all(path);
                low = 0;
            }
        }
    }
    opens.sort_by(f64::total_cmp);
    println!(
        "{}",
        json!({"mode": "kill", "light_wal": light, "rounds": rounds, "failed": failed,
            "killed_in_phase": phases, "in_flight_batch_kept": in_flight,
            "open_ms": {"p50": opens.get(opens.len() / 2), "max": opens.last()},
            "phase_names": {"c": "commit", "a": "between", "p": "tick", "m": "maintenance",
                "w": "merge of everything", "d": "derived caches", "b": "backup", "o": "open/recovery"},
            "status": if failed == 0 { "PASS" } else { "FAIL" }})
    );
    if failed == 0 {
        Ok(())
    } else {
        Err("a kill broke the database".into())
    }
}

fn free(dir: &Path) -> Result<u64> {
    let out = Command::new("df")
        .args(["--output=avail", "-B1"])
        .arg(dir)
        .output()?;
    Ok(String::from_utf8(out.stdout)?
        .lines()
        .nth(1)
        .ok_or("df")?
        .trim()
        .parse()?)
}
fn fill(mount: &Path, leave: u64) -> Result<()> {
    let ballast = mount.join("ballast");
    let _ = std::fs::remove_file(&ballast);
    let have = free(mount)?;
    if have > leave {
        let bytes = (have - leave).to_string();
        Command::new("fallocate")
            .args(["-l", &bytes])
            .arg(&ballast)
            .status()?;
    }
    // fallocate rounds and needs metadata: top up to within a block or two.
    if leave == 0 {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(mount.join("ballast2"))?;
        while f.write_all(&[0; 4096]).is_ok() {}
    }
    Ok(())
}
fn relieve(mount: &Path) {
    let _ = std::fs::remove_file(mount.join("ballast"));
    let _ = std::fs::remove_file(mount.join("ballast2"));
    // ext4 gives deleted blocks out again only once its journal has committed.
    let _ = Command::new("sync").arg("-f").arg(mount).status();
}

/// `mount` must be a small file system of its own.
pub fn full(mount: &str, rounds: u64, light: bool) -> Result<()> {
    let mount = Path::new(mount);
    if free(mount)? > 12 << 30 || !mount.join("SIFTWAKE-FULL-TEST").exists() {
        return Err("not the test disk".into());
    }
    let dir = mount.join("db");
    for d in ["db", "copy", "out"] {
        let _ = std::fs::remove_dir_all(mount.join(d));
    }
    relieve(mount);
    // Without the leftovers of a run that was cut short.
    let total = free(mount)?;
    let mut db = Database::open_with_options(&dir, options(light))?;
    let mut state = State::new(IDS, BATCH);
    for _ in 0..60 {
        db.commit(state.mutations())?;
    }
    // [refused with ENOSPC, went through], per operation
    let mut seen: BTreeMap<&str, [u64; 2]> = BTreeMap::new();
    let mut messages: BTreeMap<String, u64> = BTreeMap::new();
    let (mut poisoned, mut slowest) = (0, 0f64);
    let names = [
        "commit", "commit", "maintain", "derived", "open", "backup", "recover", "tick", "rebuild",
        "whole",
    ];
    for round in 0..rounds {
        let mut r = Rng::new(round, 11);
        let name = names[(round % names.len() as u64) as usize];
        let leave = match round / names.len() as u64 {
            0 => total / 5,   // 80 %
            1 => total / 20,  // 95 %
            2 => total / 100, // 99 %
            3 | 4 => 0,
            _ => 4096 << r.below(14), // 4 KiB to 32 MiB
        };
        // Work for the maintenance rounds, before the disk fills up.
        for _ in 0..3 + r.below(10) {
            db.commit(state.mutations())?;
        }
        if matches!(name, "open" | "rebuild") {
            drop(db);
            if name == "rebuild" {
                for f in std::fs::read_dir(&dir)? {
                    let f = f?.path();
                    if f.extension().is_some_and(|e| e == "idx") {
                        std::fs::remove_file(f)?;
                    }
                }
            }
            fill(mount, leave)?;
            let t = Instant::now();
            let opened = Database::open_with_options(&dir, options(light));
            slowest = slowest.max(t.elapsed().as_secs_f64());
            count(name, opened.as_ref().err(), &mut seen, &mut messages)?;
            // Whatever a full disk refused opens once there is room.
            drop(opened);
            relieve(mount);
            db = Database::open_with_options(&dir, options(light))?;
        } else {
            fill(mount, leave)?;
            let t = Instant::now();
            let mut commits = 0;
            let error = loop {
                let step = match name {
                    "commit" => {
                        let before = state.seq;
                        let mutations = state.mutations();
                        let done = db.commit(mutations);
                        if done.is_err() {
                            state = State::replay(IDS, BATCH, before);
                        }
                        commits += 1;
                        done.map(drop)
                    }
                    "maintain" => db.maintain_idle().map(drop),
                    #[cfg(merge_all)]
                    "whole" => db.merge_all().map(drop),
                    #[cfg(not(merge_all))]
                    "whole" => Ok(()),
                    "derived" => db.wait_for_derived_indexes(),
                    "tick" => (0..50)
                        .try_for_each(|_| db.poll_maintenance(Duration::from_millis(5)).map(drop)),
                    "backup" => db
                        .snapshot_reader()
                        .and_then(|s| s.acquire())
                        .and_then(|s| s.backup(mount.join("copy"), None))
                        .map(drop),
                    _ => {
                        drop(db);
                        let done = recover(&dir, mount.join("out"), None).map(drop);
                        relieve(mount);
                        db = Database::open_with_options(&dir, options(light))?;
                        done
                    }
                };
                if step.is_err() || name != "commit" || commits >= 60 {
                    break step.err();
                }
            };
            slowest = slowest.max(t.elapsed().as_secs_f64());
            count(name, error.as_ref(), &mut seen, &mut messages)?;
            // Merges that do not fit must not let runs (and open files) pile up.
            if let Ok(stats) = db.stats()
                && stats.segments > 40
            {
                return Err(format!("round {round} {name}: {} segments", stats.segments).into());
            }
            // Still full: what was acknowledged is there and can be searched.
            match compare(&mut db, &state, 5) {
                Ok(()) => {}
                Err(e) if e.to_string().contains("close and reopen") => poisoned += 1,
                Err(e) => return Err(format!("round {round} {name}, still full: {e}").into()),
            }
            if matches!(error, Some(Error::Poisoned)) || db.stats().is_err() {
                drop(db);
                relieve(mount);
                db = Database::open_with_options(&dir, options(light))?;
                state = State::replay(
                    IDS,
                    BATCH,
                    db.stats()?.sequence.clamp(state.seq, state.seq + 1),
                );
            }
            relieve(mount);
        }
        for d in ["copy", "out"] {
            let d = mount.join(d);
            if d.exists() {
                if let Ok(mut copy) = Database::open_with_options(&d, options(light)) {
                    if copy.stats()?.sequence != 0 {
                        compare(&mut copy, &state, 2)
                            .map_err(|e| format!("round {round} copy: {e}"))?;
                    }
                }
                std::fs::remove_dir_all(&d)?;
            }
        }
        // Room again: the same handle writes, and a new one agrees.
        db.commit(state.mutations())
            .map_err(|e| format!("round {round} {name}: no write after room was made: {e}"))?;
        compare(&mut db, &state, 5).map_err(|e| format!("round {round} {name}: {e}"))?;
        drop(db);
        db = Database::open_with_options(&dir, options(light))?;
        compare(&mut db, &state, 5).map_err(|e| format!("round {round} {name} reopened: {e}"))?;
        let report = db.check_now()?;
        if !report.is_sound() {
            return Err(format!("round {round} {name}: {report:?}").into());
        }
    }
    println!(
        "{}",
        json!({"mode": "full", "light_wal": light, "rounds": rounds, "disk_bytes": total,
            "refused_and_done": seen, "messages": messages, "handles_closed": poisoned,
            "slowest_operation_s": slowest, "status": "PASS"})
    );
    Ok(())
}

fn count(
    name: &'static str,
    error: Option<&Error>,
    seen: &mut BTreeMap<&'static str, [u64; 2]>,
    messages: &mut BTreeMap<String, u64>,
) -> Result<()> {
    let slot = seen.entry(name).or_default();
    match error {
        None => slot[1] += 1,
        Some(e) => {
            slot[0] += 1;
            *messages.entry(e.to_string()).or_default() += 1;
            let full = matches!(e, Error::Io(io) if io.kind() == std::io::ErrorKind::StorageFull);
            if !full && !matches!(e, Error::Poisoned) {
                return Err(format!("{name} on a full disk: {e:?}").into());
            }
        }
    }
    Ok(())
}
