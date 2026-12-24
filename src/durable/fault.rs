//! `File` and `OpenOptions` of test builds: the standard ones, plus failures
//! a test asks for in one database folder. Release builds use the standard
//! types (see `durable`).
use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// No space from the failing operation on, until `clear`: creating,
    /// writing, extending and syncing fail; reading, renaming and removing
    /// do not.
    Full,
    /// One writing operation fails: create, write, sync, rename or remove.
    Write,
    /// One read or open of an existing file fails.
    Read,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Operation {
    Allocate,
    Name,
    Read,
}
struct Plan {
    kind: Kind,
    /// Operations of the kind before the failing one.
    left: usize,
    failed: Option<String>,
    seen: usize,
}

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static PLANS: Mutex<BTreeMap<PathBuf, Plan>> = Mutex::new(BTreeMap::new());
fn plans() -> MutexGuard<'static, BTreeMap<PathBuf, Plan>> {
    PLANS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Fails the operation `at` (from 0) of `kind` in `dir` (canonical).
pub(crate) fn set(dir: &Path, kind: Kind, at: usize) {
    let plan = Plan {
        kind,
        left: at,
        failed: None,
        seen: 0,
    };
    if plans().insert(dir.to_owned(), plan).is_none() {
        ACTIVE.fetch_add(1, Ordering::SeqCst);
    }
}
/// Ends the failures; the operation that failed first and the number seen.
pub(crate) fn clear(dir: &Path) -> (Option<String>, usize) {
    let plan = plans().remove(dir).unwrap();
    ACTIVE.fetch_sub(1, Ordering::SeqCst);
    (plan.failed, plan.seen)
}

pub(crate) fn check(path: Option<&Path>, operation: Operation, what: &str) -> io::Result<()> {
    if ACTIVE.load(Ordering::SeqCst) == 0 {
        return Ok(());
    }
    let Some(path) = path else { return Ok(()) };
    let Some(dir) = path.parent() else {
        return Ok(());
    };
    let mut plans = plans();
    let Some(plan) = plans.get_mut(dir) else {
        return Ok(());
    };
    let counts = match plan.kind {
        Kind::Full => operation == Operation::Allocate,
        Kind::Write => operation != Operation::Read,
        Kind::Read => operation == Operation::Read,
    };
    if !counts {
        return Ok(());
    }
    plan.seen += 1;
    if plan.left > 0 {
        plan.left -= 1;
        return Ok(());
    }
    if plan.kind != Kind::Full && plan.failed.is_some() {
        return Ok(());
    }
    plan.failed.get_or_insert_with(|| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        format!("{what} {name}")
    });
    Err(if plan.kind == Kind::Full {
        io::Error::new(io::ErrorKind::StorageFull, "injected: disk full")
    } else {
        io::Error::other("injected: device error")
    })
}

#[derive(Debug)]
pub(crate) struct File {
    inner: std::fs::File,
    path: Option<Arc<PathBuf>>,
}
impl Deref for File {
    type Target = std::fs::File;
    fn deref(&self) -> &std::fs::File {
        &self.inner
    }
}
impl File {
    pub(crate) fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        OpenOptions::new().read(true).open(path)
    }
    pub(crate) fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
    }
    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            inner: self.inner.try_clone()?,
            path: self.path.clone(),
        })
    }
    pub(crate) fn sync_all(&self) -> io::Result<()> {
        self.check(Operation::Allocate, "sync")?;
        self.inner.sync_all()
    }
    pub(crate) fn set_len(&self, len: u64) -> io::Result<()> {
        // A full disk still lets a file shrink.
        let shrinks = self.inner.metadata()?.len() >= len;
        let operation = if shrinks {
            Operation::Name
        } else {
            Operation::Allocate
        };
        self.check(operation, "set_len")?;
        self.inner.set_len(len)
    }
    /// The positional read the engine uses goes through here.
    pub(crate) fn check_read(&self) -> io::Result<()> {
        self.check(Operation::Read, "read")
    }
    fn check(&self, operation: Operation, what: &str) -> io::Result<()> {
        check(self.path.as_deref().map(|p| p.as_path()), operation, what)
    }
}
impl From<std::fs::File> for File {
    fn from(inner: std::fs::File) -> Self {
        Self { inner, path: None }
    }
}
macro_rules! io_traits {
    ($t:ty) => {
        impl Read for $t {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                self.check(Operation::Read, "read")?;
                (&self.inner).read(buffer)
            }
        }
        impl Write for $t {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if let Err(e) = self.check(Operation::Allocate, "write") {
                    // A failing write may leave a part of its bytes.
                    let _ = (&self.inner).write_all(&bytes[..bytes.len() / 2]);
                    return Err(e);
                }
                (&self.inner).write(bytes)
            }
            fn flush(&mut self) -> io::Result<()> {
                (&self.inner).flush()
            }
        }
        impl Seek for $t {
            fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
                (&self.inner).seek(to)
            }
        }
    };
}
io_traits!(File);
io_traits!(&File);

#[derive(Clone, Debug)]
pub(crate) struct OpenOptions {
    inner: std::fs::OpenOptions,
    creates: bool,
}
macro_rules! option {
    ($($name:ident),*) => { $(
        pub(crate) fn $name(&mut self, value: bool) -> &mut Self {
            self.inner.$name(value);
            self
        }
    )* };
}
impl OpenOptions {
    pub(crate) fn new() -> Self {
        Self {
            inner: std::fs::OpenOptions::new(),
            creates: false,
        }
    }
    option!(read, write, append, truncate);
    pub(crate) fn create(&mut self, value: bool) -> &mut Self {
        self.inner.create(value);
        self
    }
    pub(crate) fn create_new(&mut self, value: bool) -> &mut Self {
        self.inner.create_new(value);
        self.creates = value;
        self
    }
    #[cfg(windows)]
    pub(crate) fn share_mode(&mut self, mode: u32) -> &mut Self {
        use std::os::windows::fs::OpenOptionsExt;
        self.inner.share_mode(mode);
        self
    }
    pub(crate) fn open(&self, path: impl AsRef<Path>) -> io::Result<File> {
        let path = path.as_ref();
        if ACTIVE.load(Ordering::SeqCst) == 0 {
            return Ok(File {
                inner: self.inner.open(path)?,
                path: None,
            });
        }
        // The folder as the plans name it.
        let full = path
            .parent()
            .and_then(|dir| dir.canonicalize().ok())
            .and_then(|dir| Some(dir.join(path.file_name()?)));
        if self.creates {
            check(full.as_deref(), Operation::Allocate, "create")?;
        } else if path.exists() {
            check(full.as_deref(), Operation::Read, "open")?;
        }
        Ok(File {
            inner: self.inner.open(path)?,
            path: full.map(Arc::new),
        })
    }
}
