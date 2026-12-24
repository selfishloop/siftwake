//! A full check of an open database in small steps, asked for by the host.
//!
//! Every run source is read again and compared with the CRC its publication
//! recorded. Only a source that differs has its documents checked one by one,
//! which names the damaged ones. Index files are compared with their own
//! CRCs, derived caches as in the background check. Files are read with plain
//! reads, not through mapped views: a device error is an error here, not an
//! exception.
//!
//! A run replaced while the check goes on is skipped: its replacement was
//! written from documents checked as they were copied, and read back.
use super::*;
use crate::segment::Stored;

/// Bytes read per step, so a maintenance step stays short.
const STEP: u64 = 4 * 1024 * 1024;
const PIECE: usize = 1024 * 1024;
/// Damaged documents listed by name, live ones and old versions each; beyond
/// this they are only counted.
const LISTED: u64 = 10_000;

/// A document whose stored bytes no longer match their checksum.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DamagedDocument {
    pub key: Key,
    /// False when a newer version or a deletion hides it: nothing is lost.
    pub live: bool,
    /// The device returned an error instead of the bytes.
    pub unreadable: bool,
}

/// Progress and findings of a check (`Database::start_check`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CheckReport {
    /// The check has read everything.
    pub finished: bool,
    /// Source, index and log bytes read, of those present when the check began.
    pub checked_bytes: u64,
    pub total_bytes: u64,
    /// Damaged documents: the live ones, then those already replaced or
    /// deleted. `damaged` lists the first 10,000 of each.
    pub damaged_documents: u64,
    pub damaged_old_versions: u64,
    pub damaged: Vec<DamagedDocument>,
    /// Source files (runs, the log, the publication) that differ from their
    /// checksum. One without damaged documents is damaged between them, and
    /// the database may not open again.
    pub damaged_sources: u32,
    /// Runs whose index differs. It is derived: the next open rebuilds it.
    pub damaged_indexes: u32,
}
impl CheckReport {
    fn add(&mut self, damaged: DamagedDocument) {
        let count = if damaged.live {
            &mut self.damaged_documents
        } else {
            &mut self.damaged_old_versions
        };
        *count += 1;
        if *count <= LISTED {
            self.damaged.push(damaged);
        }
    }
    /// The check is finished and found nothing.
    pub fn is_sound(&self) -> bool {
        self.finished
            && self.damaged_sources == 0
            && self.damaged_indexes == 0
            && self.damaged_documents == 0
            && self.damaged_old_versions == 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Source,
    /// Only after a source that differs.
    Documents,
    Index,
    Records,
    Caches,
}

struct Planned {
    source: Source,
    bytes: u64,
}

struct Scan {
    runs: std::collections::VecDeque<Planned>,
    part: Part,
    /// The file being read, kept between steps: an open is slow on Windows.
    file: Option<File>,
    /// Bytes, slots (documents) or blocks (caches) done of this part.
    at: u64,
    crc: u32,
    /// `checked_bytes` when the current run is done.
    run_end: u64,
    index_damaged: bool,
}

#[derive(Default)]
pub(super) struct State {
    scan: Option<Scan>,
    report: Option<CheckReport>,
}

/// What one read says about a file. Every error but a short file is one of
/// the device; both mean the bytes are not there.
fn failed<T>(result: Result<T>) -> std::result::Result<T, bool> {
    result.map_err(|e| matches!(e, Error::Io(_)))
}

/// Length of the checksummed part of an index or record file and its CRC,
/// from the 32-byte footer both formats share.
fn footer(file: &File) -> Result<(u64, u32)> {
    let size = file.metadata()?.len();
    let end = size
        .checked_sub(32)
        .ok_or_else(|| Error::Corrupt("short index file".into()))?;
    let mut footer = [0; 32];
    crate::segment::read_at(file, end, &mut footer)?;
    if format::crc(&footer[..28]) != u32::from_le_bytes(footer[28..].try_into().unwrap()) {
        return Err(Error::Corrupt("invalid index footer".into()));
    }
    Ok((end, u32::from_le_bytes(footer[24..28].try_into().unwrap())))
}

fn stored_bytes(file: &File, stored: &Stored) -> Result<()> {
    let mut left = stored.len as usize;
    let mut piece = vec![0; left.min(PIECE)];
    let (mut at, mut state) = (stored.offset, !0);
    while left > 0 {
        let n = left.min(PIECE);
        crate::segment::read_at(file, at, &mut piece[..n])?;
        state = format::crc_extend(state, &piece[..n]);
        at += n as u64;
        left -= n;
    }
    if !state != stored.checksum {
        return Err(Error::Corrupt("document checksum mismatch".into()));
    }
    Ok(())
}

impl Database {
    /// Begin a full check of the documents and indexes on disk; a check in
    /// progress starts over. `poll_maintenance` advances it, before it starts
    /// new merges. Reads and writes go on meanwhile. See `check_report`.
    pub fn start_check(&mut self) -> Result<()> {
        self.healthy()?;
        self.ensure_sources()?;
        let mut runs = std::collections::VecDeque::new();
        let mut report = CheckReport::default();
        for run in &self.runs {
            let bytes = run.source.end + run.index.bytes;
            report.total_bytes += bytes;
            runs.push_back(Planned {
                source: run.source.clone(),
                bytes,
            });
        }
        // The log is read last, in one step.
        report.total_bytes += self.log.metadata()?.len();
        if !self.publication_is_sound() {
            report.damaged_sources += 1;
        }
        let run_end = runs.front().map_or(0, |run| run.bytes);
        self.integrity = State {
            scan: Some(Scan {
                runs,
                part: Part::Source,
                file: None,
                at: 0,
                crc: !0,
                run_end,
                index_damaged: false,
            }),
            report: Some(report),
        };
        Ok(())
    }

    /// Stop a check in progress; its report goes with it.
    pub fn cancel_check(&mut self) {
        if self.integrity.scan.take().is_some() {
            self.integrity.report = None;
        }
    }

    /// The running or last finished check of this handle.
    pub fn check_report(&self) -> Option<&CheckReport> {
        self.integrity.report.as_ref()
    }

    /// Runs maintenance leaves alone because it found damage in them. Reads of
    /// their sound documents go on; `start_check` names the damaged ones.
    pub fn damaged_runs(&self) -> usize {
        self.damaged_runs.len()
    }

    /// The result of a merge or revision of `inputs`. One that met damage
    /// published nothing: its damaged inputs are left alone from now on,
    /// instead of failing the database on every attempt.
    pub(super) fn without_damaged(
        &mut self,
        result: Result<bool>,
        inputs: &[Source],
    ) -> Result<bool> {
        if self.poisoned || !matches!(result, Err(Error::Corrupt(_) | Error::Damaged(_))) {
            return result;
        }
        let sound = |run: &Run| -> Result<bool> {
            let mut file = File::open(run.source.path(&self.dir, "fdb"))?;
            let index = run.index.verify_reuse().is_ok();
            if !index {
                // As after a full check: the next open builds it again.
                let seal = run.source.path(&self.dir, crate::segment::seal::SUFFIX);
                let _ = crate::durable::remove(&seal);
            }
            Ok(index && format::prefix_crc(&mut file, run.source.end)? == run.source.checksum)
        };
        let mut found: Vec<u64> = (self.runs.iter())
            .filter(|run| inputs.contains(&run.source) && !sound(run).unwrap_or(false))
            .map(|run| run.source.id)
            .collect();
        if found.is_empty() {
            found = inputs.iter().map(|source| source.id).collect();
        }
        self.damaged_runs.extend(found);
        Ok(false)
    }

    /// Run a full check now, to its end.
    pub fn check_now(&mut self) -> Result<CheckReport> {
        self.start_check()?;
        while self.check_step() {}
        Ok(self.integrity.report.clone().unwrap_or_default())
    }

    pub(super) fn check_running(&self) -> bool {
        self.integrity.scan.is_some()
    }

    /// The publication on disk is the one this handle works with.
    fn publication_is_sound(&self) -> bool {
        match manifest::read(&self.dir, self.generation) {
            Ok(Publication::Current(m)) => m.active == self.active && m.runs == self.descriptors(),
            Ok(Publication::Legacy { .. }) => true,
            Err(_) => false,
        }
    }

    /// One bounded step; false when no check is running. Damage goes into the
    /// report and never fails the database.
    pub(super) fn check_step(&mut self) -> bool {
        let Some(mut scan) = self.integrity.scan.take() else {
            return false;
        };
        let mut report = self.integrity.report.take().unwrap_or_default();
        let mut left = STEP;
        while left > 0 {
            let Some(planned) = scan.runs.front() else {
                if !self.log_is_sound(&mut report) {
                    report.damaged_sources += 1;
                }
                report.checked_bytes = report.total_bytes;
                report.finished = true;
                self.integrity.report = Some(report);
                return true;
            };
            let run = (self.runs.iter()).position(|run| run.source == planned.source);
            let next = match run {
                Some(run) => self.check_run(run, &mut scan, &mut report, &mut left),
                None => None,
            };
            match next {
                Some(part) if part == scan.part => {}
                Some(part) => {
                    scan.file = None;
                    (scan.part, scan.at, scan.crc) = (part, 0, !0);
                }
                None => {
                    scan.file = None;
                    report.checked_bytes = scan.run_end;
                    scan.runs.pop_front();
                    scan.run_end += scan.runs.front().map_or(0, |run| run.bytes);
                    (scan.part, scan.at, scan.crc) = (Part::Source, 0, !0);
                    scan.index_damaged = false;
                }
            }
        }
        self.integrity = State {
            scan: Some(scan),
            report: Some(report),
        };
        true
    }

    /// Advance the scan inside one run; the part to go on with, None at the
    /// end of the run.
    fn check_run(
        &self,
        run: usize,
        scan: &mut Scan,
        report: &mut CheckReport,
        left: &mut u64,
    ) -> Option<Part> {
        let Run { source, index } = &self.runs[run];
        match scan.part {
            Part::Source => {
                let expected = (source.end, source.checksum);
                match failed(self.file_step(scan, source, "fdb", Some(expected), report, left)) {
                    Ok(false) => Some(Part::Source),
                    Ok(true) => Some(Part::Index),
                    Err(_) => {
                        report.damaged_sources += 1;
                        Some(if index.references_source() {
                            Part::Documents
                        } else {
                            Part::Index
                        })
                    }
                }
            }
            Part::Documents => {
                if scan.file.is_none() {
                    scan.file = File::open(source.path(&self.dir, "fdb")).ok();
                }
                while *left > 0 {
                    if scan.at >= index.len() as u64 {
                        return Some(Part::Index);
                    }
                    let slot = scan.at as u32;
                    scan.at += 1;
                    // A slot the index cannot name is damage of the index.
                    let Ok(stored) = index.stored(slot) else {
                        *left -= 1;
                        continue;
                    };
                    *left = left.saturating_sub(u64::from(stored.len) + 1);
                    if stored.deleted {
                        continue;
                    }
                    let read = match &scan.file {
                        Some(file) => failed(stored_bytes(file, &stored)),
                        None => Err(true),
                    };
                    if let Err(unreadable) = read {
                        let live = !self.hidden(run, &stored.key);
                        report.add(DamagedDocument {
                            key: stored.key,
                            live,
                            unreadable,
                        });
                    }
                }
                Some(Part::Documents)
            }
            Part::Index | Part::Records => {
                let (suffix, next) = if scan.part == Part::Index {
                    ("idx", Part::Records)
                } else {
                    ("records04.idx", Part::Caches)
                };
                match self.file_step(scan, source, suffix, None, report, left) {
                    Ok(false) => return Some(scan.part),
                    Ok(true) => {}
                    // A database without paged records has no such file.
                    Err(Error::Io(e))
                        if e.kind() == std::io::ErrorKind::NotFound
                            && scan.part == Part::Records
                            && !index.has_record_file() => {}
                    Err(e) => {
                        if !std::mem::replace(&mut scan.index_damaged, true) {
                            report.damaged_indexes += 1;
                        }
                        // Without its seal the run opens strictly next time,
                        // which rebuilds the index from the source.
                        if matches!(e, Error::Corrupt(_)) {
                            let seal = source.path(&self.dir, crate::segment::seal::SUFFIX);
                            let _ = crate::durable::remove(&seal);
                        }
                    }
                }
                Some(next)
            }
            Part::Caches => {
                *left = left.saturating_sub(STEP);
                scan.at = index.scrub(scan.at, derived::SCRUB_BLOCKS)?;
                Some(Part::Caches)
            }
        }
    }

    /// Read on in one file until the step's bytes are used up; true at its
    /// end with the right CRC. `expected` is its checked length and CRC, taken
    /// from the file's own footer when None.
    fn file_step(
        &self,
        scan: &mut Scan,
        source: &Source,
        suffix: &str,
        expected: Option<(u64, u32)>,
        report: &mut CheckReport,
        left: &mut u64,
    ) -> Result<bool> {
        let file = match scan.file.take() {
            Some(file) => file,
            None => File::open(source.path(&self.dir, suffix))?,
        };
        let (end, checksum) = match expected {
            Some(expected) => expected,
            None => footer(&file)?,
        };
        let mut piece = vec![0; PIECE.min((end - scan.at) as usize)];
        while *left > 0 && scan.at < end {
            let n = (end - scan.at).min(piece.len() as u64) as usize;
            crate::segment::read_at(&file, scan.at, &mut piece[..n])?;
            scan.crc = format::crc_extend(scan.crc, &piece[..n]);
            scan.at += n as u64;
            *left = left.saturating_sub(n as u64);
            report.checked_bytes = (report.checked_bytes + n as u64).min(scan.run_end);
        }
        if scan.at < end {
            scan.file = Some(file);
            return Ok(false);
        }
        if !scan.crc != checksum {
            return Err(Error::Corrupt("file checksum mismatch".into()));
        }
        Ok(true)
    }

    /// A newer version or a deletion of `key` hides the one in `run`.
    pub(super) fn hidden(&self, run: usize, key: &Key) -> bool {
        self.shadow.contains(key)
            || (self.runs[run + 1..].iter()).any(|r| r.index.contains_key(key).unwrap_or(false))
    }

    /// The active log; with the light WAL layer it holds documents.
    fn log_is_sound(&self, report: &mut CheckReport) -> bool {
        let checked = (self.log.try_clone().map_err(Error::from))
            .and_then(|mut log| format::check_log(&mut log, self.active.end, |_, _| Ok(())));
        if checked.is_ok_and(|sequence| sequence == self.sequence) {
            return true;
        }
        for (key, row) in &self.light {
            if let Err(unreadable) = failed(row.read(&self.log, key)) {
                report.add(DamagedDocument {
                    key: key.as_ref().clone(),
                    live: true,
                    unreadable,
                });
            }
        }
        false
    }
}
