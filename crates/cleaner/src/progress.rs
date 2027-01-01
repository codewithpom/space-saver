//! Runs the items of one cleanup side by side and reports how far it has got.

use crate::paths;
use contracts::{CleanupProgress, ProgressSink};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(250);

/// One piece of work and the paths it covers.
pub(crate) struct Unit {
    paths: Vec<String>,
}

impl Unit {
    pub(crate) fn new(paths: Vec<String>) -> Self {
        Self { paths }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Every report is made while holding the state, so none can overtake a newer one.
struct Tracker<'a> {
    sink: ProgressSink<'a>,
    state: Mutex<CleanupProgress>,
    free_before: u64,
}

impl Tracker<'_> {
    fn update(&self, change: impl FnOnce(&mut CleanupProgress)) {
        let mut state = lock(&self.state);
        change(&mut state);
        (self.sink)(state.clone());
    }

    fn measured(&self, free: u64) {
        let gained = free.saturating_sub(self.free_before);
        self.update(|p| {
            let gained = if p.expected > 0 { gained.min(p.expected) } else { gained };
            p.freed = p.freed.max(gained);
        });
    }
}

/// Ends the measuring thread, also if a worker panics.
struct Stop<'a>(&'a (Mutex<bool>, Condvar));

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        *lock(&self.0.0) = true;
        self.0.1.notify_all();
    }
}

/// Returns the results in the order of `units`, and the free space at the end.
pub(crate) fn run<T: Send + Sync>(
    sink: ProgressSink,
    units: &[Unit],
    expected: u64,
    workers: usize,
    free_before: u64,
    free: &(dyn Fn() -> Option<u64> + Sync),
    work: impl Fn(usize) -> T + Sync,
) -> (Vec<T>, u64) {
    let total = units.iter().map(|u| u.paths.len()).sum::<usize>();
    let total = u32::try_from(total).unwrap_or(u32::MAX);
    let tracker = Tracker {
        sink,
        state: Mutex::new(CleanupProgress { total, expected, ..Default::default() }),
        free_before,
    };
    tracker.update(|_| {});

    let results: Vec<OnceLock<T>> = units.iter().map(|_| OnceLock::new()).collect();
    let one = |index: usize| {
        let paths = &units[index].paths;
        tracker.update(|p| p.active.extend(paths.iter().cloned()));
        let result = work(index);
        tracker.update(|p| {
            for path in paths {
                if let Some(at) = p.active.iter().position(|a| a == path) {
                    p.active.remove(at);
                }
                p.done = p.done.saturating_add(1);
            }
        });
        // Each index is taken once, so the place is always empty.
        let _ = results[index].set(result);
    };

    let (together, after) = order(units);
    let stop = (Mutex::new(false), Condvar::new());
    std::thread::scope(|scope| {
        let _stop = Stop(&stop);
        // Without this thread only the live figure is lost.
        let _ = std::thread::Builder::new().spawn_scoped(scope, || {
            loop {
                let stopped = lock(&stop.0);
                let (stopped, _) =
                    stop.1.wait_timeout_while(stopped, EVERY, |s| !*s).unwrap_or_else(PoisonError::into_inner);
                if *stopped {
                    return;
                }
                drop(stopped);
                if let Some(free) = free() {
                    tracker.measured(free);
                }
            }
        });
        let next = AtomicUsize::new(0);
        let take = || {
            while let Some(&index) = together.get(next.fetch_add(1, Ordering::Relaxed)) {
                one(index);
            }
        };
        std::thread::scope(|pool| {
            for _ in 1..workers.min(together.len()) {
                // If a thread cannot start, the others do its share.
                let _ = std::thread::Builder::new().spawn_scoped(pool, take);
            }
            take();
        });
        after.iter().for_each(|&index| one(index));
    });

    let free_after = free().unwrap_or(free_before);
    tracker.measured(free_after);
    (results.into_iter().filter_map(OnceLock::into_inner).collect(), free_after)
}

/// Units that may run together, and those touching the same files as an earlier one, which wait
/// until those are done.
fn order(units: &[Unit]) -> (Vec<usize>, Vec<usize>) {
    let mut taken: HashSet<Vec<String>> = HashSet::new();
    let mut above: HashSet<Vec<String>> = HashSet::new();
    let (mut together, mut after) = (Vec::new(), Vec::new());
    for (index, unit) in units.iter().enumerate() {
        let keys: Vec<Vec<String>> = unit
            .paths
            .iter()
            .filter_map(|p| paths::parts(Path::new(p)).ok().map(|parts| paths::key(&parts)))
            .collect();
        let overlaps =
            keys.iter().any(|key| above.contains(key) || (1..=key.len()).any(|n| taken.contains(&key[..n])));
        if overlaps { after.push(index) } else { together.push(index) }
        for key in keys {
            above.extend((1..key.len()).map(|n| key[..n].to_vec()));
            taken.insert(key);
        }
    }
    (together, after)
}
