//! Memory that finished background work leaves with the allocator.

/// Shortest time between two calls to the allocator. It holds each heap's
/// lock while it looks through it: about 60 ms for each GB of a host with
/// many scattered free blocks, 7 ms for 100 MB.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// Gives freed pages back to the system. glibc keeps what a merge used in the
/// heap of the thread that ran it, and the process grows with every merge
/// that lands in another heap. Other allocators and Windows return it by
/// themselves.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn give_back() {
    use std::sync::Mutex;
    use std::time::Instant;
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|last| last.elapsed() < EVERY) {
            return;
        }
        *last = Some(Instant::now());
    }
    // SAFETY: takes no pointer, may be called from any thread at any time.
    unsafe {
        malloc_trim(0);
    }
}
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn give_back() {}

/// Held by a background thread: gives memory back when its work is done and
/// everything it used is freed, whatever the outcome.
pub(crate) struct GiveBack;
impl Drop for GiveBack {
    fn drop(&mut self) {
        give_back();
    }
}
