//! The file operations durability depends on: content syncs, renames,
//! removals and directory syncs. Release builds only perform them. Test
//! builds also report them to `recorder`, which derives the folder states a
//! power loss may leave at each of them.
use crate::Result;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};

#[cfg(test)]
pub(crate) use fault::{File, OpenOptions};
#[cfg(not(test))]
pub(crate) use std::fs::{File, OpenOptions};

/// The error of a `read_exact`: a file that ends early is corrupt, a device
/// that does not answer is not.
pub(crate) fn short_read(e: std::io::Error, corrupt: &str) -> crate::Error {
    if e.kind() == std::io::ErrorKind::UnexpectedEof {
        crate::Error::Corrupt(corrupt.into())
    } else {
        crate::Error::Io(e)
    }
}

fn sync_now(file: &File) -> Result<()> {
    file.sync_all()?;
    #[cfg(test)]
    recorder::synced(file);
    Ok(())
}

thread_local! {
    /// Syncs under way for the `Together` of this thread, if there is one.
    static TOGETHER: std::cell::RefCell<Option<Syncs>> = const { std::cell::RefCell::new(None) };
    /// Work for after them.
    static AFTER: std::cell::RefCell<Vec<Work>> = const { std::cell::RefCell::new(Vec::new()) };
}
type Work = Box<dyn FnOnce() + Send>;

/// Runs `work` on a kept thread once the `Together` of this thread has ended,
/// so nothing waits for it; without one, now.
pub(crate) fn after(work: impl FnOnce() + Send + 'static) {
    if TOGETHER.with_borrow(Option::is_some) {
        AFTER.with_borrow_mut(|after| after.push(Box::new(work)));
    } else {
        work();
    }
}

/// Drops `item`, which holds open files, without waiting for it inside a
/// `Together` of this thread. Closing a file that was written makes Windows
/// scan it first: 6 ms at the median and up to 0.3 s in a trace, for every
/// file. Elsewhere closing is cheap. The item must not own a name that is
/// used again before the `Together` has ended.
pub(crate) fn close(item: impl Send + 'static) {
    if cfg!(windows) {
        after(move || drop(item));
    }
}

/// `File::sync_all`. Inside a `Together` of this thread it only starts: the
/// file must not be written again, and `settle` waits for it.
pub(crate) fn sync(file: &File) -> Result<()> {
    TOGETHER.with_borrow_mut(|together| {
        let Some(syncs) = together else {
            return sync_now(file);
        };
        syncs.start(file.try_clone()?)
    })
}

/// Threads that wait for the disk, kept while the database is open. Threads
/// started for each commit would spread the allocations of the other workers
/// over more heaps (glibc arenas), and the process would hold more memory.
#[derive(Default)]
pub(crate) struct Syncers {
    files: Option<Sender<Started>>,
    after: Option<Sender<Work>>,
    removal: crate::reclaim::NextRemoval,
    pub(crate) turn: crate::reclaim::Turn,
    threads: Vec<std::thread::JoinHandle<()>>,
}
struct Started {
    file: File,
    done: Sender<Result<()>>,
}
impl Syncers {
    const THREADS: usize = 4;

    /// The thread for work that nothing waits for.
    fn after(&mut self) -> Result<Sender<Work>> {
        if let Some(after) = &self.after {
            return Ok(after.clone());
        }
        let (after, queue) = channel::<Work>();
        let thread = std::thread::Builder::new()
            .name("fdb-after".into())
            .spawn(move || queue.into_iter().for_each(|work| work()))?;
        self.threads.push(thread);
        self.after = Some(after.clone());
        Ok(after)
    }
    /// `close` outside a `Together`.
    pub(crate) fn close(&mut self, item: impl Send + 'static) {
        if cfg!(windows)
            && let Ok(after) = self.after()
        {
            // When the thread is gone the item is dropped here.
            let _ = after.send(Box::new(move || drop(item)));
        }
    }
    /// Runs `removal`, on Windows after what was given to `close` and without
    /// waiting for it. With `beside` nothing waits elsewhere either, nor for
    /// the removals after that one: they take turns. One not started yet gives
    /// way to a later one. Best effort: what stays is removed by a later one.
    pub(crate) fn remove(&mut self, removal: crate::reclaim::Removal, beside: bool) {
        if (cfg!(windows) || beside || self.after.is_some())
            && let Ok(after) = self.after()
        {
            let next = self.removal.clone();
            *next.lock().unwrap_or_else(|e| e.into_inner()) = Some(removal);
            let _ = after.send(Box::new(move || {
                let removal = next.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(removal) = removal {
                    let _ = removal.run();
                }
            }));
        } else {
            let _ = removal.run();
        }
    }
    /// Waits until everything given to `close` is closed and to `remove` run.
    pub(crate) fn closed(&self) {
        let Some(after) = &self.after else {
            return;
        };
        let (done, wait) = channel::<()>();
        if after.send(Box::new(move || drop(done))).is_ok() {
            let _ = wait.recv();
        }
    }
    fn files(&mut self) -> Result<Sender<Started>> {
        if let Some(files) = &self.files {
            return Ok(files.clone());
        }
        let (files, queue) = channel::<Started>();
        let queue = std::sync::Arc::new(std::sync::Mutex::new(queue));
        for _ in 0..Self::THREADS {
            let queue = queue.clone();
            let thread = std::thread::Builder::new()
                .name("fdb-sync".into())
                .spawn(move || {
                    loop {
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        let Ok(Started { file, done }) = next else {
                            return;
                        };
                        let result = sync_now(&file);
                        // The file is closed before anyone hears it is done.
                        drop(file);
                        let _ = done.send(result);
                    }
                })?;
            self.threads.push(thread);
        }
        self.files = Some(files.clone());
        Ok(files)
    }
}
impl Drop for Syncers {
    fn drop(&mut self) {
        self.files = None;
        self.after = None;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Started syncs, waited for at the latest when dropped.
pub(crate) struct Syncs {
    files: Sender<Started>,
    done: (Sender<Result<()>>, Receiver<Result<()>>),
    left: usize,
}
impl Syncs {
    fn new(files: Sender<Started>) -> Self {
        Self {
            files,
            done: channel(),
            left: 0,
        }
    }
    fn start(&mut self, file: File) -> Result<()> {
        let done = self.done.0.clone();
        self.files
            .send(Started { file, done })
            .map_err(|_| crate::Error::Invalid("sync threads ended".into()))?;
        self.left += 1;
        Ok(())
    }
    /// Waits for all of them; the first error, if any failed.
    pub(crate) fn wait(mut self) -> Result<()> {
        self.finish()
    }
    fn finish(&mut self) -> Result<()> {
        let mut result = Ok(());
        while self.left > 0 {
            self.left -= 1;
            let synced = (self.done.1.recv())
                .unwrap_or_else(|_| Err(crate::Error::Invalid("sync thread ended".into())));
            result = result.and(synced);
        }
        result
    }
}
impl Drop for Syncs {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// While it lives, the syncs of this thread run beside each other instead of
/// one after the other. Whatever makes the files visible calls `settle` first:
/// `manifest::prepare` does, so nothing is published before its files are
/// durable.
pub(crate) struct Together {
    after: Sender<Work>,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl Together {
    pub(crate) fn begin(syncers: &mut Syncers) -> Result<Self> {
        let after = syncers.after()?;
        TOGETHER.set(Some(Syncs::new(syncers.files()?)));
        Ok(Self {
            after,
            _thread: std::marker::PhantomData,
        })
    }
}
impl Drop for Together {
    fn drop(&mut self) {
        drop(TOGETHER.take());
        for work in AFTER.take() {
            // The thread ends only with the database.
            let _ = self.after.send(work);
        }
    }
}
/// The syncs started so far, to be waited for by the caller.
pub(crate) fn started() -> Option<Syncs> {
    TOGETHER.with_borrow_mut(|together| {
        let syncs = together.as_mut()?;
        let next = Syncs::new(syncs.files.clone());
        Some(std::mem::replace(syncs, next))
    })
}
/// Waits until every file synced so far on this thread is durable.
pub(crate) fn settle() -> Result<()> {
    started().map_or(Ok(()), Syncs::wait)
}

/// `std::fs::rename`; not durable before `manifest::sync_dir`.
pub(crate) fn rename(from: &Path, to: &Path) -> Result<()> {
    #[cfg(test)]
    fault::check(Some(from), fault::Operation::Name, "rename")?;
    #[cfg(test)]
    if let Some(result) = recorder::renamed(from, to, || std::fs::rename(from, to)) {
        return Ok(result?);
    }
    std::fs::rename(from, to)?;
    Ok(())
}

/// `std::fs::remove_file`; not durable before `manifest::sync_dir`.
pub(crate) fn remove(path: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    fault::check(Some(path), fault::Operation::Name, "remove")?;
    #[cfg(test)]
    if let Some(result) = recorder::removed(path, || std::fs::remove_file(path)) {
        return result;
    }
    std::fs::remove_file(path)
}

#[cfg(test)]
pub(crate) mod fault;
#[cfg(test)]
pub(crate) mod recorder;
