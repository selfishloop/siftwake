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
        atomic::{AtomicBool, Ordering},
    },
};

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
}

impl Session {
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

fn open_profile(path: &Path, count: usize, sequence: u64) -> Result<()> {
    let marker = path.join(PROFILE_NAME);
    match File::open(&marker) {
        Ok(file) => {
            let mut contents = Vec::new();
            file.take(PROFILE.len() as u64 + 1)
                .read_to_end(&mut contents)?;
            if contents == PROFILE {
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

pub(crate) fn open(path: &Path) -> Result<u64> {
    let mut writer = Database::open(path).map_err(|error| {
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
    });
    let mut registry = registry().lock().map_err(|_| Failure::poisoned())?;
    let handle = registry.next;
    registry.next = handle
        .checked_add(1)
        .ok_or_else(|| Failure::new(code::LIMIT_EXCEEDED, "handle space exhausted"))?;
    registry.sessions.insert(handle, session);
    Ok(handle)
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
