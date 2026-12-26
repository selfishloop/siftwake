//! Independent reads that wait for the disk, done at the same time.
//!
//! A database that was just opened, or whose files left the system's cache,
//! reads a few small parts of every run. One after another each run adds its
//! own wait. In memory they take microseconds, less than a thread costs, so
//! helpers start only once an item was seen to be slow.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// An item that takes this long waited for the disk, or is worth a thread.
const SLOW: Duration = Duration::from_millis(1);
/// Helpers of one call, and of all calls in the process.
const HELPERS: usize = 7;
const ALL_HELPERS: usize = 16;
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// Helpers this call may start; given back on drop.
struct Helpers(usize);
impl Helpers {
    fn take(wanted: usize) -> Self {
        let before = RUNNING.fetch_add(wanted, Ordering::Relaxed);
        let got = wanted.min(ALL_HELPERS.saturating_sub(before));
        RUNNING.fetch_sub(wanted - got, Ordering::Relaxed);
        Self(got)
    }
}
impl Drop for Helpers {
    fn drop(&mut self) {
        RUNNING.fetch_sub(self.0, Ordering::Relaxed);
    }
}

/// `load` of every item, in order, and whether one of them was slow.
pub(super) fn side_by_side<I: Sync, T: Send>(
    items: &[I],
    load: impl Fn(&I) -> T + Sync,
) -> (Vec<T>, bool) {
    let mut out = Vec::with_capacity(items.len());
    let mut slow = false;
    let mut begin = Instant::now();
    while out.len() < items.len() && !slow {
        out.push(load(&items[out.len()]));
        let end = Instant::now();
        slow = end.duration_since(begin) >= SLOW;
        begin = end;
    }
    let rest = &items[out.len()..];
    if rest.len() < 2 {
        out.extend(rest.iter().map(load));
        return (out, slow);
    }
    out.extend(shared(rest, HELPERS, load));
    (out, slow)
}

/// `load` of every item, in order, with at most `helpers` more threads: for
/// items that are all worth a thread.
pub(super) fn shared<I: Sync, T: Send>(
    items: &[I],
    helpers: usize,
    load: impl Fn(&I) -> T + Sync,
) -> impl Iterator<Item = T> {
    let helpers = Helpers::take(helpers.min(items.len().saturating_sub(1)));
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(n) else {
                return done;
            };
            done.push((n, load(item)));
        }
    };
    let mut done = std::thread::scope(|scope| {
        // Without a thread the others, this one at least, do its share.
        let started: Vec<_> = (0..helpers.0)
            .map_while(|_| {
                let name = std::thread::Builder::new().name("fdb-read-ahead".into());
                name.spawn_scoped(scope, work).ok()
            })
            .collect();
        let mut done = work();
        for helper in started {
            match helper.join() {
                Ok(more) => done.extend(more),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done
    });
    done.sort_unstable_by_key(|(n, _)| *n);
    done.into_iter().map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn keeps_order_and_starts_helpers_only_for_slow_items() {
        let threads = Mutex::new(std::collections::HashSet::new());
        let items: Vec<u64> = (0..40).collect();
        let run = |wait: u64| {
            threads.lock().unwrap().clear();
            let (out, slow) = side_by_side(&items, |&n| {
                std::thread::sleep(Duration::from_millis(wait));
                threads.lock().unwrap().insert(std::thread::current().id());
                n * 2
            });
            assert_eq!(out, items.iter().map(|n| n * 2).collect::<Vec<_>>());
            (slow, threads.lock().unwrap().len())
        };
        let (slow, used) = run(3);
        assert!(slow && used <= HELPERS + 1);
        // Other tests may hold every helper, or this one be descheduled.
        let (slow, used) = run(0);
        assert!(slow || used == 1);
        for few in 0..3u64 {
            let items: Vec<u64> = (0..few).collect();
            assert_eq!(side_by_side(&items, |&n| n).0, items);
        }
    }

    #[test]
    fn helpers_are_bounded_and_returned() {
        let all: Vec<_> = (0..5).map(|_| Helpers::take(HELPERS)).collect();
        assert!(all.iter().map(|h| h.0).sum::<usize>() <= ALL_HELPERS);
        drop(all);
    }
}
