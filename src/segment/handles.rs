//! Handles of run files, of which a large database has thousands.
//!
//! Each run keeps about seven files, and runs stop growing at 100,000 keys or
//! 64 MiB, so the files grow with the database. Linux refuses to open more
//! than `ulimit -n` in one process, commonly 1,024 with everything else the
//! program has open; other files, sockets included, fail then as well. So
//! elsewhere than on Windows a quarter of that limit is for files that stay
//! open, which are read without any cost for this. Those over it share another
//! quarter: the ones not read lately are closed, and opened again at their
//! next read. A mapped file needs no handle to be read.
//!
//! Windows has no such limit, and its handles also deny other writers
//! (`deny_writers`, `SourceLease`): they stay open there.
//!
//! A file is closed only while its path still leads to it, and opened again
//! only if it is the same file, unchanged. The engine removes no file of a run
//! that an index still uses.
use crate::durable::File;
use crate::{Error, Result};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::SystemTime;

/// Something positional reads go to.
pub(crate) trait Handle {
    fn held(&self) -> Result<Held<'_>>;
}
impl Handle for File {
    fn held(&self) -> Result<Held<'_>> {
        Ok(Held::Kept(self))
    }
}

impl<T: Handle> Handle for Arc<T> {
    fn held(&self) -> Result<Held<'_>> {
        (**self).held()
    }
}

/// An open file for the length of one read.
pub(crate) enum Held<'a> {
    Kept(&'a File),
    Pooled(Arc<File>),
}
impl std::ops::Deref for Held<'_> {
    type Target = File;
    fn deref(&self) -> &File {
        match self {
            Held::Kept(file) => file,
            Held::Pooled(file) => file,
        }
    }
}

/// A file of a run: open, or opened again when it is read.
#[derive(Clone)]
pub(crate) struct RunFile(Arc<Inner>);
enum Inner {
    /// The count ends with the file.
    Kept(File, #[allow(dead_code)] Option<Counted>),
    Pooled(Pooled),
}
/// A file that stays open, counted while it is.
struct Counted(&'static Pool);
impl Drop for Counted {
    fn drop(&mut self) {
        self.0.kept.fetch_sub(1, Ordering::Relaxed);
    }
}
struct Pooled {
    pool: &'static Pool,
    path: PathBuf,
    identity: Identity,
    slot: Mutex<Option<Arc<File>>>,
    /// Read since the pool last looked.
    used: AtomicBool,
}

#[derive(PartialEq, Eq)]
struct Identity {
    file: (u64, u64),
    len: u64,
    modified: Option<SystemTime>,
}
impl Identity {
    fn of(metadata: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        let file = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        #[cfg(not(unix))]
        let file = (0, 0);
        Self {
            file,
            len: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl RunFile {
    /// `file`, complete and not written again. `path` is where it is, or will
    /// be once its writer has renamed it.
    pub(crate) fn new(path: &Path, file: File) -> Result<Self> {
        if cfg!(windows) {
            return Ok(Self::kept(file));
        }
        static POOL: Pool = Pool::new(None);
        Self::within(&POOL, path, file)
    }
    /// `file`, open as long as this value.
    pub(crate) fn kept(file: File) -> Self {
        Self(Arc::new(Inner::Kept(file, None)))
    }
    fn within(pool: &'static Pool, path: &Path, file: File) -> Result<Self> {
        let counted = Counted(pool);
        if pool.kept.fetch_add(1, Ordering::Relaxed) < pool.most() {
            return Ok(Self(Arc::new(Inner::Kept(file, Some(counted)))));
        }
        drop(counted);
        Self::pooled(pool, path, file)
    }
    fn pooled(pool: &'static Pool, path: &Path, file: File) -> Result<Self> {
        let inner = Arc::new(Inner::Pooled(Pooled {
            pool,
            path: path.to_owned(),
            identity: Identity::of(&file.metadata()?),
            slot: Mutex::new(Some(Arc::new(file))),
            used: AtomicBool::new(true),
        }));
        pool.opened(&inner);
        Ok(Self(inner))
    }
    pub(crate) fn metadata(&self) -> Result<std::fs::Metadata> {
        Ok(self.held()?.metadata()?)
    }
    pub(crate) fn try_clone(&self) -> Result<File> {
        Ok(self.held()?.try_clone()?)
    }
    #[cfg(test)]
    fn is_open(&self) -> bool {
        match &*self.0 {
            Inner::Kept(..) => true,
            Inner::Pooled(p) => lock(&p.slot).is_some(),
        }
    }
}

impl Handle for RunFile {
    fn held(&self) -> Result<Held<'_>> {
        let pooled = match &*self.0 {
            Inner::Kept(file, _) => return Ok(Held::Kept(file)),
            Inner::Pooled(pooled) => pooled,
        };
        if !pooled.used.load(Ordering::Relaxed) {
            pooled.used.store(true, Ordering::Relaxed);
        }
        if let Some(file) = &*lock(&pooled.slot) {
            return Ok(Held::Pooled(file.clone()));
        }
        let file = Arc::new(pooled.reopen()?);
        {
            let mut slot = lock(&pooled.slot);
            // Another thread was faster.
            if let Some(file) = &*slot {
                return Ok(Held::Pooled(file.clone()));
            }
            *slot = Some(file.clone());
        }
        pooled.pool.opened(&self.0);
        Ok(Held::Pooled(file))
    }
}

impl Pooled {
    fn reopen(&self) -> Result<File> {
        let file = match File::open(&self.path) {
            Err(e) if too_many(&e) => {
                self.pool.close_unused();
                File::open(&self.path)?
            }
            // As a changed one: a derived file is done without.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::Corrupt("run file removed since its open".into()));
            }
            other => other?,
        };
        if Identity::of(&file.metadata()?) != self.identity {
            return Err(Error::Corrupt("run file changed since its open".into()));
        }
        Ok(file)
    }
    /// Closes the file if it can be opened again.
    fn close(&self) -> bool {
        let same = std::fs::metadata(&self.path).is_ok_and(|m| Identity::of(&m) == self.identity);
        if same {
            // A read that is under way keeps its own reference.
            lock(&self.slot).take();
        }
        same
    }
}

/// The process or the system has no more handles.
fn too_many(e: &std::io::Error) -> bool {
    const ENFILE: i32 = 23;
    const EMFILE: i32 = 24;
    cfg!(unix) && matches!(e.raw_os_error(), Some(ENFILE | EMFILE))
}

struct Pool {
    /// Files that stay open.
    kept: AtomicUsize,
    /// The other open files, the next to be looked at first; some may be dropped.
    open: Mutex<VecDeque<Weak<Inner>>>,
    /// Files of each kind; None: by the limit of the process.
    most: Option<usize>,
}
impl Pool {
    const fn new(most: Option<usize>) -> Self {
        Self {
            kept: AtomicUsize::new(0),
            open: Mutex::new(VecDeque::new()),
            most,
        }
    }
    fn most(&self) -> usize {
        self.most.unwrap_or_else(most_open)
    }
    fn opened(&self, file: &Arc<Inner>) {
        let mut open = lock(&self.open);
        open.push_back(Arc::downgrade(file));
        if open.len() > LEAST {
            Self::shrink(&mut open, self.most());
        }
    }
    fn close_unused(&self) {
        let mut open = lock(&self.open);
        let half = open.len() / 2;
        Self::shrink(&mut open, half);
    }
    /// Passes over a file read since the last look, once.
    fn shrink(open: &mut VecDeque<Weak<Inner>>, most: usize) {
        for _ in 0..open.len() * 2 {
            if open.len() <= most {
                return;
            }
            let Some(next) = open.pop_front() else { return };
            let Some(file) = next.upgrade() else { continue };
            let Inner::Pooled(pooled) = &*file else {
                continue;
            };
            if pooled.used.swap(false, Ordering::Relaxed) || !pooled.close() {
                open.push_back(next);
            }
        }
    }
}

const LEAST: usize = 8;
/// A quarter of what the process may open now: with the files that stay open
/// and the others, half is the program's.
fn most_open() -> usize {
    limit().map_or(usize::MAX, |n| {
        usize::try_from(n / 4).unwrap_or(usize::MAX).max(LEAST)
    })
}

#[cfg(all(unix, target_pointer_width = "64"))]
fn limit() -> Option<u64> {
    #[repr(C)]
    struct Limit {
        now: u64,
        most: u64,
    }
    unsafe extern "C" {
        fn getrlimit(resource: i32, limit: *mut Limit) -> i32;
    }
    // RLIMIT_NOFILE. MIPS Linux has another number and is left at the default.
    const FILES: i32 = if cfg!(any(target_os = "linux", target_os = "android")) {
        7
    } else {
        8
    };
    if cfg!(target_arch = "mips64") {
        return Some(1024);
    }
    let mut limit = Limit { now: 0, most: 0 };
    // SAFETY: `limit` is a valid `struct rlimit` of a 64-bit system, two
    // 64-bit numbers, for the duration of the call.
    (unsafe { getrlimit(FILES, &mut limit) } == 0).then_some(limit.now)
}
#[cfg(not(all(unix, target_pointer_width = "64")))]
fn limit() -> Option<u64> {
    Some(1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self, pool: &'static Pool, n: usize) -> RunFile {
            let path = self.0.join(n.to_string());
            std::fs::write(&path, [n as u8; 9]).unwrap();
            RunFile::pooled(pool, &path, File::open(&path).unwrap()).unwrap()
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn read(file: &RunFile) -> Result<u8> {
        let mut byte = [0];
        crate::segment::read_at(file, 3, &mut byte)?;
        Ok(byte[0])
    }
    fn pool(most: usize) -> &'static Pool {
        Box::leak(Box::new(Pool::new(Some(most))))
    }

    #[test]
    fn files_over_the_limit_close_and_are_read_all_the_same() {
        let dir = Folder::new("fdb-handles");
        let pool = pool(20);
        let files: Vec<_> = (0..70).map(|n| dir.file(pool, n)).collect();
        let open = || files.iter().filter(|f| f.is_open()).count();
        assert_eq!(open(), 20);
        for _ in 0..3 {
            for (n, file) in files.iter().enumerate() {
                assert_eq!(read(file).unwrap(), n as u8);
                assert!(open() <= 20);
            }
        }
        // Dropped files leave room.
        let kept: Vec<_> = files.into_iter().take(10).collect();
        for (n, file) in kept.iter().enumerate() {
            assert_eq!(read(file).unwrap(), n as u8);
        }
        for _ in 0..2 {
            assert!(kept.iter().all(|f| read(f).is_ok()));
        }
        assert!(kept.iter().all(RunFile::is_open));
    }

    #[test]
    fn the_first_files_stay_open_and_leave_their_place() {
        let dir = Folder::new("fdb-handles-kept");
        let pool = pool(9);
        let make = |n: usize| {
            let path = dir.0.join(n.to_string());
            std::fs::write(&path, [n as u8; 9]).unwrap();
            RunFile::within(pool, &path, File::open(&path).unwrap()).unwrap()
        };
        let kept = |f: &RunFile| matches!(&*f.0, Inner::Kept(..));
        let mut files: Vec<_> = (0..40).map(make).collect();
        assert!(files.iter().enumerate().all(|(n, f)| kept(f) == (n < 9)));
        assert_eq!(files.iter().filter(|f| f.is_open()).count(), 18);
        for (n, file) in files.iter().enumerate() {
            assert_eq!(read(file).unwrap(), n as u8);
        }
        files.drain(..3);
        assert!((40..43).all(|n| {
            files.push(make(n));
            kept(files.last().unwrap())
        }));
        assert!(!kept(&make(43)));
    }

    #[test]
    fn a_file_that_cannot_be_opened_again_stays_open() {
        let dir = Folder::new("fdb-handles-gone");
        let pool = pool(17);
        let first = dir.file(pool, 1);
        std::fs::remove_file(dir.0.join("1")).unwrap();
        let files: Vec<_> = (2..60).map(|n| dir.file(pool, n)).collect();
        assert!(first.is_open());
        assert_eq!(read(&first).unwrap(), 1);
        assert_eq!(files.iter().filter(|f| f.is_open()).count(), 16);
    }

    #[test]
    fn a_file_replaced_while_closed_is_refused() {
        let dir = Folder::new("fdb-handles-other");
        let pool = pool(17);
        let first = dir.file(pool, 1);
        let _files: Vec<_> = (2..60).map(|n| dir.file(pool, n)).collect();
        assert!(!first.is_open());
        std::fs::write(dir.0.join("1"), [1; 10]).unwrap();
        assert!(matches!(read(&first), Err(Error::Corrupt(_))));
        std::fs::remove_file(dir.0.join("1")).unwrap();
        assert!(matches!(read(&first), Err(Error::Corrupt(_))));
    }

    #[test]
    fn many_threads_read_through_few_handles() {
        let dir = Folder::new("fdb-handles-threads");
        let pool = pool(17);
        let files: Vec<_> = (0..50).map(|n| dir.file(pool, n)).collect();
        std::thread::scope(|s| {
            for t in 0..8 {
                let files = &files;
                s.spawn(move || {
                    for i in 0..2_000 {
                        let n = (i * 7 + t * 13) % files.len();
                        assert_eq!(read(&files[n]).unwrap(), n as u8);
                    }
                });
            }
        });
        assert!(files.iter().filter(|f| f.is_open()).count() <= 17);
    }
}
