//! A persistent worker pool (the design of `fileid-llm`'s): workers spin briefly for new work,
//! then sleep, so an inference's hundreds of small operators do not pay thread wake-up latency
//! each time. One process-wide pool serves every session: each concurrent caller publishes its
//! job in a slot of its own and idle workers take chunks from any open slot, so sessions running
//! at once share the cores. A caller that finds every slot taken runs its chunks itself.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

type Task = &'static (dyn Fn(usize) + Sync);

const SPINS_BEFORE_SLEEP: u32 = 20_000;
const SLOTS: usize = 8;

/// The claim word packs a job generation, its chunk count and the next unclaimed chunk, so one
/// compare-and-swap both validates and takes a chunk and a late worker can never pair one job's
/// chunk count with another's index. 24 generation bits wrap after 16 million jobs per slot.
const INDEX_BITS: u32 = 20;
const INDEX_MASK: u64 = (1 << INDEX_BITS) - 1;
const GENERATION_SHIFT: u32 = 2 * INDEX_BITS;

fn claim_word(generation: u32, chunks: u64) -> u64 {
    (u64::from(generation) << GENERATION_SHIFT) | (chunks << INDEX_BITS)
}

/// Keeps a hot atomic alone on its cache line (128 bytes on Apple silicon) so workers claiming
/// chunks do not invalidate the line a caller spins on.
#[repr(align(128))]
struct Padded<T>(T);

/// A slot's current closure, written only by the slot's owner before it publishes a claim word.
struct TaskCell(UnsafeCell<Option<Task>>);

// SAFETY: an owner writes the cell only while no chunk of the slot's previous job is unfinished,
// and a worker reads it only after winning a chunk of the job whose closure it holds.
unsafe impl Sync for TaskCell {}

struct Slot {
    claim: Padded<AtomicU64>,
    done: Padded<AtomicU64>,
    task: TaskCell,
    /// Held by the caller whose job the slot carries.
    owned: AtomicBool,
    /// Bumped by each owner; only the owner touches it.
    generation: AtomicU32,
    /// Set when a task panicked; the owner re-raises it once every chunk has finished.
    panicked: AtomicBool,
}

struct Shared {
    slots: [Slot; SLOTS],
    /// Bumped after every publish so a worker that found nothing to do knows to look again.
    epoch: Padded<AtomicU64>,
    sleepers: AtomicU32,
    sleep: Mutex<()>,
    wake: Condvar,
    shutdown: AtomicBool,
}

pub struct Pool {
    shared: Arc<Shared>,
    handles: Vec<JoinHandle<()>>,
}

impl Pool {
    /// `threads` counts the caller; `threads - 1` workers are spawned.
    pub fn new(threads: usize) -> Self {
        let shared = Arc::new(Shared {
            slots: std::array::from_fn(|_| Slot {
                claim: Padded(AtomicU64::new(0)),
                done: Padded(AtomicU64::new(0)),
                task: TaskCell(UnsafeCell::new(None)),
                owned: AtomicBool::new(false),
                generation: AtomicU32::new(0),
                panicked: AtomicBool::new(false),
            }),
            epoch: Padded(AtomicU64::new(0)),
            sleepers: AtomicU32::new(0),
            sleep: Mutex::new(()),
            wake: Condvar::new(),
            shutdown: AtomicBool::new(false),
        });
        let handles = (1..threads.max(1))
            .map(|id| {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || worker(&shared, id))
            })
            .collect();
        Self { shared, handles }
    }

    pub fn threads(&self) -> usize {
        self.handles.len() + 1
    }

    /// Runs `f(0..chunks)` across the pool and returns once every chunk has finished. When every
    /// slot carries another caller's job the chunks run on this thread instead.
    pub fn run(&self, chunks: usize, f: &(dyn Fn(usize) + Sync)) {
        if chunks == 0 {
            return;
        }
        if self.handles.is_empty() || chunks == 1 {
            (0..chunks).for_each(f);
            return;
        }
        assert!((chunks as u64) <= INDEX_MASK, "{chunks} chunks exceed the pool's limit");
        let Some(slot) = self.shared.slots.iter().find(|slot| {
            slot.owned
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        }) else {
            (0..chunks).for_each(f);
            return;
        };
        let generation = (slot.generation.load(Ordering::Relaxed).wrapping_add(1) & 0x00ff_ffff).max(1);
        slot.generation.store(generation, Ordering::Relaxed);
        // SAFETY: the lifetime is erased only so workers can hold the reference. `run` does not
        // return until `done == chunks`, and a worker dereferences the task only after winning a
        // chunk of this job, so no worker touches `f` after this function returns.
        let task: Task = unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), Task>(f) };
        // SAFETY: owning the slot means its previous job finished (`done == chunks`) before that
        // owner released it, so no worker holds a chunk that reads the cell.
        unsafe { *slot.task.0.get() = Some(task) };
        slot.done.0.store(0, Ordering::Relaxed);
        slot.claim
            .0
            .store(claim_word(generation, chunks as u64), Ordering::SeqCst);
        self.shared.epoch.0.fetch_add(1, Ordering::SeqCst);
        if self.shared.sleepers.load(Ordering::SeqCst) > 0 {
            drop(self.shared.sleep.lock().unwrap_or_else(|e| e.into_inner()));
            self.shared.wake.notify_all();
        }

        claim_loop(slot);
        let mut spins = 0u32;
        while slot.done.0.load(Ordering::Acquire) < chunks as u64 {
            if self
                .shared
                .slots
                .iter()
                .any(|other| !std::ptr::eq(other, slot) && claim_loop(other))
            {
                spins = 0;
                continue;
            }
            spins += 1;
            if spins > 4000 {
                std::thread::yield_now();
            } else {
                std::hint::spin_loop();
            }
        }
        let panicked = slot.panicked.swap(false, Ordering::AcqRel);
        slot.owned.store(false, Ordering::Release);
        if panicked {
            panic!("a pool task panicked");
        }
    }
}

struct SendPtr<T>(*mut T);

// SAFETY: the pointer is only used to build disjoint slices of a buffer that outlives the run.
unsafe impl<T: Send> Sync for SendPtr<T> {}

impl<T> SendPtr<T> {
    fn get(&self) -> *mut T {
        self.0
    }
}

/// Takes and runs chunks of whatever job the slot's claim word currently describes until none is
/// left; returns whether it ran any.
fn claim_loop(slot: &Slot) -> bool {
    let mut ran = false;
    loop {
        let current = slot.claim.0.load(Ordering::Acquire);
        let index = current & INDEX_MASK;
        if index >= (current >> INDEX_BITS) & INDEX_MASK {
            return ran;
        }
        if slot
            .claim
            .0
            .compare_exchange_weak(current, current + 1, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            // SAFETY: winning a chunk means the job is unfinished, so its closure is still
            // the one in the cell and the cell is not being rewritten.
            let task = unsafe { *slot.task.0.get() }.expect("a claimed chunk has a task");
            // A panic must not unwind out of `run` while workers still hold `f`, nor kill a
            // worker before it counts its chunk, so it is recorded and re-raised by `run`.
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(index as usize))).is_err() {
                slot.panicked.store(true, Ordering::Release);
            }
            slot.done.0.fetch_add(1, Ordering::Release);
            ran = true;
        }
    }
}

fn worker(shared: &Shared, id: usize) {
    loop {
        let seen = shared.epoch.0.load(Ordering::SeqCst);
        let mut ran = false;
        for offset in 0..SLOTS {
            ran |= claim_loop(&shared.slots[(id + offset) % SLOTS]);
        }
        if ran {
            continue;
        }
        let mut spins = 0u32;
        loop {
            if shared.shutdown.load(Ordering::Acquire) {
                return;
            }
            if shared.epoch.0.load(Ordering::Acquire) != seen {
                break;
            }
            spins += 1;
            if spins < SPINS_BEFORE_SLEEP {
                std::hint::spin_loop();
                continue;
            }
            let guard = shared.sleep.lock().unwrap_or_else(|e| e.into_inner());
            shared.sleepers.fetch_add(1, Ordering::SeqCst);
            if shared.epoch.0.load(Ordering::SeqCst) == seen && !shared.shutdown.load(Ordering::Acquire) {
                drop(shared.wake.wait(guard).unwrap_or_else(|e| e.into_inner()));
            } else {
                drop(guard);
            }
            shared.sleepers.fetch_sub(1, Ordering::SeqCst);
            spins = 0;
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        {
            let _guard = self.shared.sleep.lock().unwrap_or_else(|e| e.into_inner());
        }
        self.shared.wake.notify_all();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

static POOL: std::sync::OnceLock<Pool> = std::sync::OnceLock::new();
static REQUESTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

thread_local! {
    static SINGLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sets the pool size (the calling thread included). Only the first call before the pool starts
/// has an effect; returns the size in use.
pub fn set_threads(threads: usize) -> usize {
    let _ = REQUESTED.compare_exchange(0, threads.max(1), Ordering::AcqRel, Ordering::Acquire);
    pool().threads()
}

pub fn threads() -> usize {
    pool().threads()
}

fn pool() -> &'static Pool {
    POOL.get_or_init(|| {
        let requested = REQUESTED.load(Ordering::Acquire);
        let threads = if requested > 0 {
            requested
        } else {
            std::thread::available_parallelism().map_or(1, usize::from)
        };
        Pool::new(threads)
    })
}

/// Runs `f` with every operator it starts on this thread kept on this thread.
pub fn single_threaded<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SINGLE.with(|s| s.set(self.0));
        }
    }
    let _restore = Restore(SINGLE.with(|s| s.replace(true)));
    f()
}

/// Number of chunks worth splitting work into on this thread right now.
pub(crate) fn width() -> usize {
    if SINGLE.with(std::cell::Cell::get) {
        1
    } else {
        threads()
    }
}

pub(crate) fn run(chunks: usize, f: &(dyn Fn(usize) + Sync)) {
    if chunks <= 1 || SINGLE.with(std::cell::Cell::get) {
        (0..chunks).for_each(f);
    } else {
        pool().run(chunks, f);
    }
}

/// Splits `data` into `chunk_len` pieces and runs `f(index, piece)` across the pool.
pub(crate) fn for_each_chunk_mut<T: Send>(data: &mut [T], chunk_len: usize, f: &(dyn Fn(usize, &mut [T]) + Sync)) {
    let chunk_len = chunk_len.max(1);
    let len = data.len();
    let base = SendPtr(data.as_mut_ptr());
    run(len.div_ceil(chunk_len), &|index| {
        let start = index * chunk_len;
        let count = chunk_len.min(len - start);
        // SAFETY: chunk `index` covers `start..start + count`, disjoint from every other chunk, and
        // `run` hands out each index exactly once while `data` stays borrowed.
        let piece = unsafe { std::slice::from_raw_parts_mut(base.get().add(start), count) };
        f(index, piece);
    });
}

/// Chunk length that splits `len` items into a few pieces per thread, but none under `min`.
pub(crate) fn chunk_len(len: usize, min: usize) -> usize {
    let pieces = width() * 4;
    len.div_ceil(pieces).max(min).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn every_chunk_runs_exactly_once_for_any_thread_count() {
        for threads in 1..=8 {
            let pool = Pool::new(threads);
            for chunks in [0, 1, 2, 7, 100, 1000] {
                let counts: Vec<AtomicUsize> = (0..chunks).map(|_| AtomicUsize::new(0)).collect();
                pool.run(chunks, &|i| {
                    counts[i].fetch_add(1, Ordering::Relaxed);
                });
                assert!(
                    counts.iter().all(|c| c.load(Ordering::Relaxed) == 1),
                    "{threads} threads, {chunks} chunks"
                );
            }
        }
    }

    #[test]
    fn concurrent_callers_each_finish_every_chunk() {
        let pool = std::sync::Arc::new(Pool::new(4));
        let total = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..12 {
                scope.spawn(|| {
                    for _ in 0..2000 {
                        pool.run(16, &|_| {
                            total.fetch_add(1, Ordering::Relaxed);
                        });
                    }
                });
            }
        });
        assert_eq!(total.load(Ordering::Relaxed), 12 * 2000 * 16);
    }

    #[test]
    fn a_panicking_task_is_reraised_and_the_pool_survives() {
        let pool = Pool::new(4);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.run(64, &|i| assert!(i % 7 != 3, "task failure"));
        }));
        assert!(result.is_err());
        let total = AtomicUsize::new(0);
        pool.run(10, &|_| {
            total.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(total.load(Ordering::Relaxed), 10);
    }

    #[test]
    fn single_threaded_scopes_nest_and_restore() {
        assert!(!SINGLE.with(std::cell::Cell::get));
        single_threaded(|| {
            assert_eq!(width(), 1);
            single_threaded(|| assert_eq!(width(), 1));
            assert_eq!(width(), 1);
        });
        assert!(!SINGLE.with(std::cell::Cell::get));
    }
}
