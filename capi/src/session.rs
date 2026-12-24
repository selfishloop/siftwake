use crate::{Failure, Result, code};
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{CancelToken, Database, SnapshotReader};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{Read, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// Host warnings (`sw_content_next_warning`).
pub mod warning {
    pub const NONE: u32 = 0;
    pub const INDEX_DAMAGED: u32 = 1;
    pub const INDEX_REPAIRED: u32 = 2;
    pub const CHECK_FOUND_DAMAGE: u32 = 3;
    pub const MAINTENANCE_LIMITED: u32 = 4;
    pub const DOCUMENT_SKIPPED: u32 = 5;
}
/// Queued warnings kept per session; older ones are dropped beyond this.
const WARNINGS: usize = 16;

const PROFILE_NAME: &str = "siftwake-content-v1.profile";
const PROFILE: &[u8] = b"Siftwake Content ABI 1\nhex16/frunner/files/body-only\n";

pub(crate) struct Resources {
    pub writer: Mutex<Database>,
    pub reader: SnapshotReader,
}

pub(crate) struct Session {
    resources: RwLock<Option<Resources>>,
    pub closing: CancelToken,
    poisoned: AtomicBool,
    /// Pending host warnings, oldest first.
    warnings: Mutex<std::collections::VecDeque<(u32, String)>>,
    /// A damaged index was reported and its repair not yet.
    damage_reported: AtomicBool,
    /// A check was started and its findings are not reported yet.
    pub(crate) check_pending: AtomicBool,
    /// Damaged files maintenance leaves alone were reported.
    limited_reported: AtomicBool,
    /// Damaged documents left out of searches, as last reported.
    skipped_reported: AtomicUsize,
    /// Writes store the caller's titles.
    pub titles: bool,
}

impl Session {
    /// The title a write stores.
    pub fn title<'a>(&self, given: &'a str) -> &'a str {
        if self.titles { given } else { "" }
    }
    pub fn write<T>(
        &self,
        resources: &Resources,
        work: impl FnOnce(&mut Database) -> Result<T>,
    ) -> Result<T> {
        let mut db = resources.writer.lock().map_err(|_| Failure::poisoned())?;
        self.check()?;
        let result = work(&mut db);
        if db.is_poisoned() || result.as_ref().is_err_and(|error| error.poisons_session()) {
            self.poisoned.store(true, Ordering::Release);
        }
        result
    }

    /// Queue a warning when the count of runs with a damaged search index
    /// becomes nonzero, and again when it falls back to zero.
    pub(crate) fn note_damage(&self, damaged_runs: usize, repaired_known: bool) {
        let message = if damaged_runs > 0 {
            if self.damage_reported.swap(true, Ordering::AcqRel) {
                return;
            }
            (
                warning::INDEX_DAMAGED,
                format!(
                    "search index damaged in {damaged_runs} run(s) and being rebuilt: results stay \
                     correct, searches may be slow until maintenance (sw_content_tick) finishes"
                ),
            )
        } else {
            // Only the writer's view knows the repair: a reader may still
            // hold an older snapshot.
            if !repaired_known || !self.damage_reported.swap(false, Ordering::AcqRel) {
                return;
            }
            (
                warning::INDEX_REPAIRED,
                "search index rebuilt: searches are fast again".to_string(),
            )
        };
        self.warn(message);
    }

    /// Queue one warning when maintenance first leaves damaged files alone.
    pub(crate) fn note_limited(&self, damaged_runs: usize) {
        if damaged_runs > 0 && !self.limited_reported.swap(true, Ordering::AcqRel) {
            self.warn((
                warning::MAINTENANCE_LIMITED,
                format!(
                    "maintenance found {damaged_runs} damaged source file(s) and leaves them as \
                     they are: sw_content_check_start names the damaged documents, \
                     sw_content_recover writes the sound ones to a new folder"
                ),
            ));
        }
    }

    /// Queue a warning when searches leave out more damaged documents than
    /// were reported.
    pub(crate) fn note_skipped(&self, documents: usize) {
        if documents > self.skipped_reported.swap(documents, Ordering::AcqRel) {
            self.warn((
                warning::DOCUMENT_SKIPPED,
                format!(
                    "{documents} damaged document(s) are left out of searches, every other \
                     document is searched: upsert them again; sw_content_check_start names them"
                ),
            ));
        }
    }

    fn warn(&self, message: (u32, String)) {
        if let Ok(mut queue) = self.warnings.lock() {
            if queue.len() == WARNINGS {
                queue.pop_front();
            }
            queue.push_back(message);
        }
    }

    /// Queue one warning when a check the host started ends with findings.
    pub(crate) fn note_check(&self, report: &siftwake::CheckReport) {
        if !report.finished || !self.check_pending.swap(false, Ordering::AcqRel) {
            return;
        }
        if !report.is_sound() {
            self.warn((
                warning::CHECK_FOUND_DAMAGE,
                format!(
                    "integrity check found damage: {} document(s), {} old version(s), {} source \
                     file(s), {} index(es)",
                    report.damaged_documents,
                    report.damaged_old_versions,
                    report.damaged_sources,
                    report.damaged_indexes
                ),
            ));
        }
    }

    /// Take the oldest warning if it fits `fits`; (code, message length).
    pub(crate) fn next_warning(&self, fits: impl FnOnce(&str) -> bool) -> Option<(u32, String)> {
        let mut queue = self.warnings.lock().ok()?;
        let (_, message) = queue.front()?;
        if fits(message) {
            queue.pop_front()
        } else {
            queue.front().cloned()
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.closing.is_cancelled() {
            return Err(Failure::new(code::CLOSED, "session is closing"));
        }
        if self.poisoned.load(Ordering::Acquire) {
            return Err(Failure::poisoned());
        }
        Ok(())
    }
}

struct Registry {
    next: u64,
    sessions: BTreeMap<u64, Arc<Session>>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        Mutex::new(Registry {
            next: 1,
            sessions: BTreeMap::new(),
        })
    })
}

thread_local! {
    static LAST_ERROR: RefCell<Option<(u64, String)>> = const { RefCell::new(None) };
}

pub(crate) fn last_error(handle: u64) -> String {
    LAST_ERROR.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|(id, _)| *id == handle)
            .map(|(_, message)| message.clone())
            .unwrap_or_default()
    })
}

/// What a power loss can leave of a marker that was not synced yet: a part of
/// it, with zeros for bytes that never reached the disk.
fn torn_profile(contents: &[u8]) -> bool {
    contents.len() <= PROFILE.len()
        && contents
            .iter()
            .zip(PROFILE)
            .all(|(byte, expected)| byte == expected || *byte == 0)
}

fn open_profile(path: &Path, count: usize, sequence: u64) -> Result<()> {
    let marker = path.join(PROFILE_NAME);
    match File::open(&marker) {
        Ok(file) => {
            let mut contents = Vec::new();
            file.take(PROFILE.len() as u64 + 1)
                .read_to_end(&mut contents)?;
            if contents == PROFILE {
                Ok(())
            } else if count == 0 && sequence == 0 && torn_profile(&contents) {
                // The first open was cut short by a power loss before the
                // marker was synced; nothing has been written since.
                let mut file = OpenOptions::new().write(true).truncate(true).open(marker)?;
                file.write_all(PROFILE)?;
                file.sync_all()?;
                Ok(())
            } else {
                Err(Failure::new(
                    code::REBUILD_REQUIRED,
                    "incompatible content profile",
                ))
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if count != 0 || sequence != 0 {
                return Err(Failure::new(
                    code::REBUILD_REQUIRED,
                    "content profile missing from an existing index",
                ));
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(marker)?;
            file.write_all(PROFILE)?;
            file.sync_all()?;
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

/// Mark a folder this library has just written as a content index.
pub(crate) fn mark_content(path: &Path) -> Result<()> {
    open_profile(path, 0, 0)
}

/// Refuse a folder of another profile. A missing or partly written marker is
/// what a damaged index can have.
pub(crate) fn check_content(path: &Path) -> Result<()> {
    let mut contents = Vec::new();
    match File::open(path.join(PROFILE_NAME)) {
        Ok(file) => {
            file.take(PROFILE.len() as u64 + 1)
                .read_to_end(&mut contents)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    if torn_profile(&contents) {
        Ok(())
    } else {
        Err(Failure::arg("not a content index"))
    }
}

pub(crate) fn open(path: &Path, light: bool, titles: bool) -> Result<u64> {
    let options = siftwake::Options {
        streamed_wal_layer: light,
        ..Default::default()
    };
    let mut writer = Database::open_with_options(path, options).map_err(|error| {
        if matches!(&error, siftwake::Error::Io(io) if io.kind() == std::io::ErrorKind::NotFound)
            && path.join(PROFILE_NAME).is_file()
        {
            Failure::new(
                code::REBUILD_REQUIRED,
                "existing content index has missing source files",
            )
        } else {
            error.into()
        }
    })?;
    let stats = writer.content_stats()?;
    open_profile(path, stats.document_count, stats.sequence)?;
    let reader = writer.snapshot_reader()?;
    let session = Arc::new(Session {
        resources: RwLock::new(Some(Resources {
            writer: Mutex::new(writer),
            reader,
        })),
        closing: CancelToken::new(),
        poisoned: AtomicBool::new(false),
        warnings: Default::default(),
        damage_reported: AtomicBool::new(false),
        check_pending: AtomicBool::new(false),
        limited_reported: AtomicBool::new(false),
        skipped_reported: Default::default(),
        titles,
    });
    let mut registry = registry().lock().map_err(|_| Failure::poisoned())?;
    let handle = registry.next;
    registry.next = handle
        .checked_add(1)
        .ok_or_else(|| Failure::new(code::LIMIT_EXCEEDED, "handle space exhausted"))?;
    registry.sessions.insert(handle, session);
    Ok(handle)
}

#[cfg(test)]
pub(crate) fn registry_session(handle: u64) -> Arc<Session> {
    registry().lock().unwrap().sessions[&handle].clone()
}

pub(crate) fn close(handle: u64) -> Result<()> {
    let session = {
        let mut registry = registry().lock().map_err(|_| Failure::poisoned())?;
        let session = registry
            .sessions
            .remove(&handle)
            .ok_or_else(Failure::handle)?;
        session.closing.cancel();
        session
    };
    let resources = session
        .resources
        .write()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    drop(resources);
    Ok(())
}

pub(crate) fn call(handle: u64, work: impl FnOnce(&Session, &Resources) -> Result<()>) -> i32 {
    let mut active = None;
    let result = guarded(|| {
        let session = registry()
            .lock()
            .map_err(|_| Failure::poisoned())?
            .sessions
            .get(&handle)
            .cloned()
            .ok_or_else(Failure::handle)?;
        active = Some(session);
        let session = active.as_ref().unwrap();
        let resources = session.resources.read().map_err(|_| Failure::poisoned())?;
        session.check()?;
        work(
            session,
            resources
                .as_ref()
                .ok_or_else(|| Failure::new(code::CLOSED, "session is closing"))?,
        )
    });
    if let Err(error) = &result
        && error.poisons_session()
        && let Some(session) = active
    {
        session.poisoned.store(true, Ordering::Release);
    }
    record(handle, result)
}

pub(crate) fn boundary(handle: u64, work: impl FnOnce() -> Result<()>) -> i32 {
    record(handle, guarded(work))
}

pub(crate) fn guarded(work: impl FnOnce() -> Result<()>) -> Result<()> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|payload| {
        // A user-defined panic payload may itself panic when dropped.
        std::mem::forget(payload);
        Err(Failure::new(
            code::PANIC,
            "Rust panic contained at ABI boundary",
        ))
    })
}

pub(crate) fn record(handle: u64, result: Result<()>) -> i32 {
    match result {
        Ok(()) => code::OK,
        Err(error) => {
            LAST_ERROR.with(|slot| *slot.borrow_mut() = Some((handle, error.message)));
            error.code
        }
    }
}
