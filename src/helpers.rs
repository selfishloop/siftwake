//! Threads for the short work a commit hands over: compressing documents,
//! cutting and writing words.
//!
//! A database keeps them. Beside long merges a new thread began up to 0.2 s
//! late on Windows, the commit waited for it, and three are needed one after
//! the other; one that is kept wakes at once. They go before other threads:
//! Windows Server lets a thread that computes keep its core for up to 180 ms.
//! The merges keep their priority: behind busy readers a long one took seven
//! times as long without it.
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{Builder, JoinHandle, Result};

type Work = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Kept {
    /// By number; a thread ends when its sender is gone.
    threads: Vec<(Sender<Work>, JoinHandle<()>)>,
    idle: Vec<usize>,
}
/// The threads of one database: as many as its commits needed at once.
#[derive(Clone, Default)]
pub(crate) struct Helpers(Arc<Mutex<Kept>>);
impl Helpers {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// `run` of this thread uses these until the guard is dropped.
    pub(crate) fn enter(&self) -> Entered {
        Entered(CURRENT.replace(Some(self.clone())))
    }
    /// Ends the threads after the work they have.
    pub(crate) fn close(&self) {
        let threads = std::mem::take(&mut *self.kept()).threads;
        for (work, thread) in threads {
            drop(work);
            let _ = thread.join();
        }
    }
    fn start(&self, work: Work) -> std::io::Result<()> {
        let mut kept = self.kept();
        let mut work = work;
        while let Some(at) = kept.idle.pop() {
            match kept.threads[at].0.send(work) {
                Ok(()) => return Ok(()),
                Err(back) => work = back.0,
            }
        }
        let (at, (sender, queue)) = (kept.threads.len(), channel::<Work>());
        // Weak: the threads must not keep themselves.
        let own = Arc::downgrade(&self.0);
        let _ = sender.send(Box::new(move || {
            IDLE.set(Some((own, at)));
            work();
        }));
        let thread = Builder::new()
            .name("fdb-commit".into())
            .spawn(move || queue.into_iter().for_each(|work| work()))?;
        go_first(&thread);
        kept.threads.push((sender, thread));
        Ok(())
    }
}
/// Where a kept thread reports itself idle.
type Place = (std::sync::Weak<Mutex<Kept>>, usize);
thread_local! {
    static CURRENT: RefCell<Option<Helpers>> = const { RefCell::new(None) };
    static IDLE: RefCell<Option<Place>> = const { RefCell::new(None) };
}
pub(crate) struct Entered(Option<Helpers>);
impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.set(self.0.take());
    }
}

/// Work on another thread, over when this is dropped.
pub(crate) struct Helper<T>(Option<Receiver<Result<T>>>);
impl<T> Helper<T> {
    pub(crate) fn join(mut self) -> Result<T> {
        let done = self.0.take().expect("joined once");
        done.recv().unwrap_or_else(|e| Err(Box::new(e)))
    }
}
impl<T> Drop for Helper<T> {
    fn drop(&mut self) {
        if let Some(done) = self.0.take() {
            let _ = done.recv();
        }
    }
}

/// Runs `work` on a kept thread inside a commit, on a new one elsewhere.
pub(crate) fn run<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<Helper<T>> {
    let (done, result) = sync_channel(1);
    let work = move || {
        let result = catch_unwind(AssertUnwindSafe(work));
        // First: whoever hears of the result finds this thread idle.
        IDLE.with_borrow(|place| {
            if let Some((kept, at)) = place
                && let Some(kept) = kept.upgrade()
            {
                let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
                if *at < kept.threads.len() {
                    kept.idle.push(*at);
                }
            }
        });
        let _ = done.send(result);
    };
    match CURRENT.with_borrow(Clone::clone) {
        Some(helpers) => helpers.start(Box::new(work))?,
        None => drop(Builder::new().spawn(work)?),
    }
    Ok(Helper(Some(result)))
}

/// The thread goes before the others of the process. Best effort.
#[cfg(windows)]
fn go_first(thread: &JoinHandle<()>) {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
    }
    const ABOVE_NORMAL: i32 = 1;
    // SAFETY: `thread` owns the handle, which stays open during the call.
    unsafe {
        SetThreadPriority(thread.as_raw_handle(), ABOVE_NORMAL);
    }
}
#[cfg(not(windows))]
fn go_first(_: &JoinHandle<()>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::current;

    #[test]
    fn threads_are_kept_and_end_with_the_database() {
        let helpers = Helpers::default();
        let id = || current().id();
        let entered = helpers.enter();
        let first = run(id).unwrap().join().unwrap();
        for _ in 0..50 {
            assert_eq!(run(id).unwrap().join().unwrap(), first, "the same thread");
        }
        // Two at once are two threads.
        let (go, wait) = channel::<()>();
        let busy = run(move || {
            let _ = wait.recv();
            current().id()
        });
        let other = run(id).unwrap().join().unwrap();
        go.send(()).unwrap();
        assert_ne!(busy.unwrap().join().unwrap(), other);
        assert_eq!(helpers.kept().threads.len(), 2);
        // A panic is reported and the thread serves on.
        assert!(run(|| panic!("asked for")).unwrap().join().is_err());
        assert!(run(id).unwrap().join().is_ok());
        assert_eq!(helpers.kept().threads.len(), 2);
        // Dropped unheard, the work is over all the same.
        let done = Arc::new(Mutex::new(false));
        let set = done.clone();
        drop(run(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            *set.lock().unwrap() = true;
        }));
        assert!(*done.lock().unwrap());
        drop(entered);
        // Outside a commit: a thread of its own.
        assert_ne!(run(id).unwrap().join().unwrap(), first);
        helpers.close();
        assert_eq!(Arc::weak_count(&helpers.0), 0, "a thread is left");
    }

    #[cfg(windows)]
    #[test]
    fn kept_threads_go_before_others() {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn GetThreadPriority(thread: isize) -> i32;
        }
        // SAFETY: the pseudo handle always names the calling thread.
        let own = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let before = own();
        let helpers = Helpers::default();
        {
            let _entered = helpers.enter();
            run(|| ()).unwrap().join().unwrap();
            assert_eq!(run(own).unwrap().join().unwrap(), 1);
        }
        assert_eq!(run(own).unwrap().join().unwrap(), 0);
        assert_eq!(own(), before);
        helpers.close();
    }
}
