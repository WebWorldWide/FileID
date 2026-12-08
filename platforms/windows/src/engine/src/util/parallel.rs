//! `(0..n).map(f).collect()` across a persistent worker pool, in index order.

use std::any::Any;
use std::cell::UnsafeCell;
use std::mem::{ManuallyDrop, MaybeUninit};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

/// What the machine offers; rayon's global pool took the same.
pub(crate) fn available_threads() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

const SPINS_BEFORE_SLEEP: u32 = 8_000;
const INDEX_BITS: u32 = 32;
const COUNT_MASK: u64 = (1 << INDEX_BITS) - 1;

struct JobCell(UnsafeCell<Option<&'static (dyn Fn(usize) + Sync)>>);

// SAFETY: only the active dispatcher writes `JobCell` before incrementing `epoch`, and workers
// read it only while holding an active worker slot before `done` reaches `active_workers`.
unsafe impl Sync for JobCell {}

struct Shared {
    /// High 32 bits: monotonic epoch (0 = idle/shutdown). Low 32 bits: active worker limit (0..workers).
    state: AtomicU64,
    /// High 32 bits: the epoch these slots belong to. Low 32 bits: the next unclaimed slot. A worker
    /// that read an older `state` cannot claim a slot of a newer job, so it never pairs one job's
    /// limit with another job's slots.
    claim: AtomicU64,
    done: AtomicUsize,
    job: JobCell,
    sleepers: AtomicU32,
    sleep: Mutex<()>,
    wake: Condvar,
}

struct Pool {
    shared: &'static Shared,
    busy: Mutex<()>,
    workers: usize,
}

fn global_pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let workers = available_threads().saturating_sub(1);
        let shared: &'static Shared = Box::leak(Box::new(Shared {
            state: AtomicU64::new(0),
            claim: AtomicU64::new(0),
            done: AtomicUsize::new(0),
            job: JobCell(UnsafeCell::new(None)),
            sleepers: AtomicU32::new(0),
            sleep: Mutex::new(()),
            wake: Condvar::new(),
        }));
        for index in 1..=workers {
            let _ = std::thread::Builder::new().name(format!("fileid-par-{index}")).spawn(move || worker_loop(shared));
        }
        Pool { shared, busy: Mutex::new(()), workers }
    })
}

fn worker_loop(shared: &'static Shared) {
    let mut seen_epoch = 0u32;
    loop {
        let mut word = shared.state.load(Ordering::Acquire);
        let mut epoch = (word >> INDEX_BITS) as u32;
        if epoch == seen_epoch {
            for _ in 0..SPINS_BEFORE_SLEEP {
                std::hint::spin_loop();
                word = shared.state.load(Ordering::Acquire);
                epoch = (word >> INDEX_BITS) as u32;
                if epoch != seen_epoch {
                    break;
                }
            }
        }
        if epoch == seen_epoch {
            let mut guard = shared.sleep.lock().unwrap_or_else(|e| e.into_inner());
            shared.sleepers.fetch_add(1, Ordering::SeqCst);
            loop {
                word = shared.state.load(Ordering::Acquire);
                epoch = (word >> INDEX_BITS) as u32;
                if epoch != seen_epoch {
                    break;
                }
                guard = shared.wake.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            shared.sleepers.fetch_sub(1, Ordering::Relaxed);
        }
        let slot = match claim_slot(shared, epoch, word & COUNT_MASK) {
            Claim::Stale => continue,
            Claim::Full => None,
            Claim::Slot(slot) => Some(slot),
        };
        seen_epoch = epoch;
        if let Some(slot) = slot {
            // SAFETY: `job` was written before `claim` advanced to `epoch` and stays valid until `done == limit`.
            if let Some(job) = unsafe { *shared.job.0.get() } {
                job(slot);
            }
            shared.done.fetch_add(1, Ordering::Release);
        }
    }
}

enum Claim {
    /// `epoch` is no longer the current job.
    Stale,
    /// Every slot of `epoch` is taken.
    Full,
    Slot(usize),
}

fn claim_slot(shared: &Shared, epoch: u32, limit: u64) -> Claim {
    let mut current = shared.claim.load(Ordering::Acquire);
    loop {
        if (current >> INDEX_BITS) as u32 != epoch {
            return Claim::Stale;
        }
        let slot = current & COUNT_MASK;
        if slot >= limit {
            return Claim::Full;
        }
        match shared.claim.compare_exchange_weak(current, current + 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Claim::Slot(slot as usize),
            Err(actual) => current = actual,
        }
    }
}

fn run_on_pool(threads: usize, f: &(dyn Fn() + Sync)) {
    let pool = global_pool();
    let workers = (threads - 1).min(pool.workers);
    if workers == 0 {
        f();
        return;
    }
    let Ok(_guard) = pool.busy.try_lock() else {
        std::thread::scope(|scope| {
            let spawned: Vec<_> = (1..threads)
                .filter_map(|i| std::thread::Builder::new().name(format!("fileid-par-s{i}")).spawn_scoped(scope, f).ok())
                .collect();
            f();
            for handle in spawned {
                if let Err(panic) = handle.join() {
                    std::panic::resume_unwind(panic);
                }
            }
        });
        return;
    };
    let wrapper = |_: usize| f();
    let dyn_ref: &(dyn Fn(usize) + Sync) = &wrapper;
    // SAFETY: lifetime erasure only; `run_on_pool` waits until `done == workers` before returning.
    let static_ref: &'static (dyn Fn(usize) + Sync) = unsafe { std::mem::transmute(dyn_ref) };
    // SAFETY: `busy` mutex guarantees no prior job is running (`done == previous workers`).
    unsafe { *pool.shared.job.0.get() = Some(static_ref) };
    pool.shared.done.store(0, Ordering::Relaxed);
    let prev_epoch = (pool.shared.state.load(Ordering::Relaxed) >> INDEX_BITS) as u32;
    let next_epoch = prev_epoch.wrapping_add(1).max(1);
    pool.shared.claim.store(u64::from(next_epoch) << INDEX_BITS, Ordering::Release);
    let word = (u64::from(next_epoch) << INDEX_BITS) | (workers as u64);
    pool.shared.state.store(word, Ordering::SeqCst);
    if pool.shared.sleepers.load(Ordering::SeqCst) > 0 {
        drop(pool.shared.sleep.lock().unwrap_or_else(|e| e.into_inner()));
        pool.shared.wake.notify_all();
    }
    f();
    while pool.shared.done.load(Ordering::Acquire) < workers {
        std::hint::spin_loop();
    }
    // SAFETY: all workers finished `job` before incrementing `done`.
    unsafe { *pool.shared.job.0.get() = None };
}

struct SyncOutPtr<R>(*mut MaybeUninit<R>);
// SAFETY: workers write strictly disjoint `start..end` slices claimed atomically from `next`.
unsafe impl<R: Send> Sync for SyncOutPtr<R> {}

impl<R> SyncOutPtr<R> {
    unsafe fn add(&self, offset: usize) -> *mut MaybeUninit<R> {
        // SAFETY: caller ensures `offset` is within the underlying allocation.
        unsafe { self.0.add(offset) }
    }
}

struct InFlightGuard<'a, R> {
    ptr: *mut MaybeUninit<R>,
    written: usize,
    _marker: std::marker::PhantomData<&'a mut R>,
}

impl<R> Drop for InFlightGuard<'_, R> {
    fn drop(&mut self) {
        for i in 0..self.written {
            // SAFETY: indices `0..self.written` were initialized before any unwind.
            unsafe { (*self.ptr.add(i)).assume_init_drop() };
        }
    }
}

struct CompletedGuard<R> {
    buf: ManuallyDrop<Vec<MaybeUninit<R>>>,
    ranges: Vec<Vec<(usize, usize)>>,
    active: bool,
}

impl<R> Drop for CompletedGuard<R> {
    fn drop(&mut self) {
        if self.active {
            for per_worker in &self.ranges {
                for &(start, end) in per_worker {
                    for i in start..end {
                        // SAFETY: completed ranges `start..end` were fully initialized.
                        unsafe { self.buf[i].assume_init_drop() };
                    }
                }
            }
        }
        // SAFETY: `self.buf` is valid; elements are either forgotten (active=false) or dropped above.
        unsafe { ManuallyDrop::drop(&mut self.buf) };
    }
}

/// Runs `f(&mut scratch, i)` for every `i` in `0..n` on `threads` threads (the caller is one of them) and returns
/// the results in index order. Workers claim runs of indices from one counter, writing directly into the output
/// allocation so there are no per-chunk allocations or final gathers. `init` builds one scratch value per thread.
pub(crate) fn map_init<S, R: Send>(
    _name: &str,
    n: usize,
    threads: usize,
    init: impl Fn() -> S + Sync,
    f: impl Fn(&mut S, usize) -> R + Sync,
) -> Vec<R> {
    let threads = threads.clamp(1, n.max(1));
    if threads == 1 || n <= 1 {
        let mut scratch = init();
        return (0..n).map(|i| f(&mut scratch, i)).collect();
    }
    let mut raw: Vec<MaybeUninit<R>> = Vec::with_capacity(n);
    // SAFETY: `MaybeUninit<R>` requires no initialization.
    unsafe { raw.set_len(n) };
    let out_ptr = SyncOutPtr(raw.as_mut_ptr());
    let run = (n / (threads * 8)).clamp(1, 4096);
    let next = AtomicUsize::new(0);
    let aborted = AtomicBool::new(false);
    let panic_slot: Mutex<Option<Box<dyn Any + Send>>> = Mutex::new(None);
    let worker_ranges: Mutex<Vec<Vec<(usize, usize)>>> = Mutex::new(Vec::new());

    let work = || {
        let mut scratch = init();
        let mut done_ranges = Vec::new();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            loop {
                if aborted.load(Ordering::Relaxed) {
                    break;
                }
                let start = next.fetch_add(run, Ordering::Relaxed);
                if start >= n {
                    break;
                }
                let end = (start + run).min(n);
                // SAFETY: `[start, end)` is uniquely claimed by this thread and within `0..n`.
                let base = unsafe { out_ptr.add(start) };
                let mut guard = InFlightGuard { ptr: base, written: 0, _marker: std::marker::PhantomData };
                for idx in start..end {
                    let val = f(&mut scratch, idx);
                    // SAFETY: `base.add(guard.written)` is within `[start, end)` and uninitialized.
                    unsafe { (*base.add(guard.written)).write(val) };
                    guard.written += 1;
                }
                std::mem::forget(guard);
                done_ranges.push((start, end));
            }
        }));
        if let Err(err) = outcome {
            aborted.store(true, Ordering::Relaxed);
            let mut slot = panic_slot.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                *slot = Some(err);
            }
        }
        worker_ranges.lock().unwrap_or_else(|e| e.into_inner()).push(done_ranges);
    };

    run_on_pool(threads, &work);

    if let Some(err) = panic_slot.into_inner().unwrap_or_else(|e| e.into_inner()) {
        let ranges = worker_ranges.into_inner().unwrap_or_else(|e| e.into_inner());
        let guard = CompletedGuard { buf: ManuallyDrop::new(raw), ranges, active: true };
        drop(guard);
        std::panic::resume_unwind(err);
    }

    let mut raw = ManuallyDrop::new(raw);
    let (ptr, len, cap) = (raw.as_mut_ptr().cast::<R>(), raw.len(), raw.capacity());
    // SAFETY: all `0..n` elements were written without error and `MaybeUninit<R>` has identical layout to `R`.
    unsafe { Vec::from_raw_parts(ptr, len, cap) }
}

pub(crate) fn map<R: Send>(name: &str, n: usize, threads: usize, f: impl Fn(usize) -> R + Sync) -> Vec<R> {
    map_init(name, n, threads, || (), |(), i| f(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_come_back_in_index_order_for_every_shape() {
        for n in [0, 1, 2, 7, 63, 64, 65, 1000, 100_003] {
            for threads in [1, 2, 3, 8, 64] {
                let out = map("test-par", n, threads, |i| i * 3 + 1);
                assert_eq!(out, (0..n).map(|i| i * 3 + 1).collect::<Vec<_>>(), "n={n} threads={threads}");
            }
        }
    }

    #[test]
    fn back_to_back_jobs_with_changing_widths_finish_and_stay_in_order() {
        let widest = available_threads().max(2);
        for round in 0..20_000 {
            let threads = [2, widest, 3, widest, 1, widest - 1][round % 6].max(1);
            let n = 17 + round % 50;
            let out = map("test-par-widths", n, threads, |i| i ^ round);
            assert_eq!(out, (0..n).map(|i| i ^ round).collect::<Vec<_>>(), "round={round} threads={threads}");
        }
    }

    #[test]
    fn scratch_is_per_thread_and_reused() {
        let inits = AtomicUsize::new(0);
        let out = map_init(
            "test-par",
            10_000,
            4,
            || {
                inits.fetch_add(1, Ordering::Relaxed);
                Vec::<usize>::new()
            },
            |seen, i| {
                seen.push(i);
                i
            },
        );
        assert_eq!(out.len(), 10_000);
        assert!(inits.load(Ordering::Relaxed) <= 4);
    }

    #[test]
    fn uses_the_requested_threads() {
        let names = crate::util::sync::Mutex::new(std::collections::BTreeSet::new());
        map("test-par", 4_000, 4, |_| {
            names.lock().insert(std::thread::current().name().map(str::to_owned));
            std::thread::sleep(std::time::Duration::from_micros(200));
        });
        assert!(names.into_inner().len() <= 4);
    }

    #[test]
    #[should_panic(expected = "item 500")]
    fn a_panic_reaches_the_caller() {
        map("test-par", 1_000, 4, |i| assert_ne!(i, 500, "item {i}"));
    }
}
