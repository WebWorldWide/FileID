// SPDX-License-Identifier: Apache-2.0
//! A persistent worker pool. Workers spin briefly for new work, then sleep, so a token's
//! hundreds of small matrix products do not pay thread start-up or wake-up latency each time.
//!
//! Threads keep the default scheduling class. Asking macOS for the user-initiated class made it
//! place a pool's threads on one core cluster in about half of the runs, which caps memory
//! bandwidth near 62 GB/s; with the default class the same pools reach about 90 GB/s.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

type Task = &'static (dyn Fn(usize) + Sync);
type PairTask<'a, A, B> = dyn Fn(usize, &mut [A], &mut [B]) + Sync + 'a;

const SPINS_BEFORE_SLEEP: u32 = 20_000;

/// The claim word packs a job generation, its chunk count and the next unclaimed chunk, so one
/// compare-and-swap both validates and takes a chunk and a late worker can never pair one job's
/// chunk count with another's index. 24 generation bits wrap after 16 million jobs.
const INDEX_BITS: u32 = 20;
const INDEX_MASK: u64 = (1 << INDEX_BITS) - 1;
const GENERATION_SHIFT: u32 = 2 * INDEX_BITS;

fn claim_word(generation: u32, chunks: u64) -> u64 {
    (u64::from(generation) << GENERATION_SHIFT) | (chunks << INDEX_BITS)
}

fn generation_of(word: u64) -> u64 {
    word >> GENERATION_SHIFT
}

/// Keeps a hot atomic alone on its cache line (128 bytes on Apple silicon) so workers claiming
/// chunks do not invalidate the line the caller spins on.
#[repr(align(128))]
struct Padded<T>(T);

/// The current job's closure, written only by `run` before it publishes a claim word.
struct TaskCell(UnsafeCell<Option<Task>>);

// SAFETY: `run` writes the cell only while no chunk of the previous job is unfinished, and a
// worker reads it only after winning a chunk of the job whose closure it holds.
unsafe impl Sync for TaskCell {}

struct Shared {
    claim: Padded<AtomicU64>,
    done: Padded<AtomicU64>,
    task: TaskCell,
    sleepers: AtomicU32,
    sleep: Mutex<()>,
    wake: Condvar,
    shutdown: AtomicBool,
    /// Set when a task panicked; `run` re-raises it once every chunk has finished.
    panicked: AtomicBool,
}

pub struct Pool {
    shared: Arc<Shared>,
    handles: Vec<JoinHandle<()>>,
    generation: Mutex<u32>,
}

impl Pool {
    /// `threads` counts the caller; `threads - 1` workers are spawned.
    pub fn new(threads: usize) -> Self {
        let shared = Arc::new(Shared {
            claim: Padded(AtomicU64::new(0)),
            done: Padded(AtomicU64::new(0)),
            task: TaskCell(UnsafeCell::new(None)),
            sleepers: AtomicU32::new(0),
            sleep: Mutex::new(()),
            wake: Condvar::new(),
            shutdown: AtomicBool::new(false),
            panicked: AtomicBool::new(false),
        });
        let handles = (1..threads.max(1))
            .map(|_| {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || worker(&shared))
            })
            .collect();
        Self {
            shared,
            handles,
            generation: Mutex::new(0),
        }
    }

    pub fn threads(&self) -> usize {
        self.handles.len() + 1
    }

    /// Runs `f(0..chunks)` across the pool and returns once every chunk has finished.
    pub fn run(&self, chunks: usize, f: &(dyn Fn(usize) + Sync)) {
        if chunks == 0 {
            return;
        }
        if self.handles.is_empty() || chunks == 1 {
            (0..chunks).for_each(f);
            return;
        }
        assert!(
            (chunks as u64) <= INDEX_MASK,
            "{chunks} chunks exceed the pool's limit"
        );
        let mut generation = self.generation.lock().unwrap_or_else(|e| e.into_inner());
        *generation = (generation.wrapping_add(1) & 0x00ff_ffff).max(1);
        // SAFETY: the lifetime is erased only so workers can hold the reference. `run` does not
        // return until `done == chunks`, and a worker dereferences the task only after winning a
        // chunk of this job, so no worker touches `f` after this function returns.
        let task: Task = unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), Task>(f) };
        // SAFETY: the previous job finished (`done == chunks`) before its `run` returned and
        // `generation` serialises callers, so no worker holds a chunk that reads the cell.
        unsafe { *self.shared.task.0.get() = Some(task) };
        self.shared.done.0.store(0, Ordering::Relaxed);
        let word = claim_word(*generation, chunks as u64);
        self.shared.claim.0.store(word, Ordering::SeqCst);
        if self.shared.sleepers.load(Ordering::SeqCst) > 0 {
            drop(self.shared.sleep.lock().unwrap_or_else(|e| e.into_inner()));
            self.shared.wake.notify_all();
        }

        claim_loop(&self.shared);
        let mut spins = 0u32;
        while self.shared.done.0.load(Ordering::Acquire) < chunks as u64 {
            spins += 1;
            if spins > 4000 {
                std::thread::yield_now();
            } else {
                std::hint::spin_loop();
            }
        }
        if self.shared.panicked.swap(false, Ordering::AcqRel) {
            panic!("a pool task panicked");
        }
    }

    /// Splits `data` into `chunk_len` pieces and runs `f(index, piece)` on the pool.
    pub fn for_each_chunk_mut<T: Send>(
        &self,
        data: &mut [T],
        chunk_len: usize,
        f: &(dyn Fn(usize, &mut [T]) + Sync),
    ) {
        let chunk_len = chunk_len.max(1);
        let len = data.len();
        let base = SendPtr(data.as_mut_ptr());
        self.run(len.div_ceil(chunk_len), &|index| {
            let start = index * chunk_len;
            let count = chunk_len.min(len - start);
            // SAFETY: chunk `index` covers `start..start + count`, disjoint from every other
            // chunk, and `run` hands out each index exactly once while `data` stays borrowed.
            let piece = unsafe { std::slice::from_raw_parts_mut(base.get().add(start), count) };
            f(index, piece);
        });
    }
}

impl Pool {
    /// Like [`Self::for_each_chunk_mut`] over two buffers at once: chunk `index` gets pieces of
    /// `a_len` and `b_len` elements, and both buffers must split into the same number of chunks.
    pub fn for_each_chunk_pair_mut<A: Send, B: Send>(
        &self,
        a: &mut [A],
        a_len: usize,
        b: &mut [B],
        b_len: usize,
        f: &PairTask<'_, A, B>,
    ) {
        let (a_len, b_len) = (a_len.max(1), b_len.max(1));
        let chunks = a.len().div_ceil(a_len);
        assert_eq!(chunks, b.len().div_ceil(b_len), "buffers split differently");
        let (a_total, b_total) = (a.len(), b.len());
        let (a_base, b_base) = (SendPtr(a.as_mut_ptr()), SendPtr(b.as_mut_ptr()));
        self.run(chunks, &|index| {
            let (a_start, b_start) = (index * a_len, index * b_len);
            // SAFETY: chunk `index` covers `a_start..` of `a` and `b_start..` of `b`, disjoint
            // from every other chunk, and `run` hands out each index exactly once while both
            // buffers stay borrowed.
            let (a_piece, b_piece) = unsafe {
                (
                    std::slice::from_raw_parts_mut(
                        a_base.get().add(a_start),
                        a_len.min(a_total - a_start),
                    ),
                    std::slice::from_raw_parts_mut(
                        b_base.get().add(b_start),
                        b_len.min(b_total - b_start),
                    ),
                )
            };
            f(index, a_piece, b_piece);
        });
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

/// Takes and runs chunks of whatever job the claim word currently describes until none is left.
fn claim_loop(shared: &Shared) {
    loop {
        let current = shared.claim.0.load(Ordering::Acquire);
        let index = current & INDEX_MASK;
        if index >= (current >> INDEX_BITS) & INDEX_MASK {
            return;
        }
        if shared
            .claim
            .0
            .compare_exchange_weak(current, current + 1, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            // SAFETY: winning a chunk means the job is unfinished, so its closure is still
            // the one in the cell and the cell is not being rewritten.
            let task = unsafe { *shared.task.0.get() }.expect("a claimed chunk has a task");
            // A panic must not unwind out of `run` while workers still hold `f`, nor kill a
            // worker before it counts its chunk, so it is recorded and re-raised by `run`.
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(index as usize)))
                .is_err()
            {
                shared.panicked.store(true, Ordering::Release);
            }
            shared.done.0.fetch_add(1, Ordering::Release);
        }
    }
}

fn worker(shared: &Shared) {
    let mut seen = 0u64;
    loop {
        let mut spins = 0u32;
        let current = loop {
            if shared.shutdown.load(Ordering::Acquire) {
                return;
            }
            let current = generation_of(shared.claim.0.load(Ordering::Acquire));
            if current != seen {
                break current;
            }
            spins += 1;
            if spins < SPINS_BEFORE_SLEEP {
                std::hint::spin_loop();
                continue;
            }
            let guard = shared.sleep.lock().unwrap_or_else(|e| e.into_inner());
            shared.sleepers.fetch_add(1, Ordering::SeqCst);
            if generation_of(shared.claim.0.load(Ordering::SeqCst)) == seen
                && !shared.shutdown.load(Ordering::Acquire)
            {
                drop(shared.wake.wait(guard).unwrap_or_else(|e| e.into_inner()));
            } else {
                drop(guard);
            }
            shared.sleepers.fetch_sub(1, Ordering::SeqCst);
            spins = 0;
        };
        seen = current;
        claim_loop(shared);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn every_chunk_runs_exactly_once_for_any_thread_count() {
        for threads in 1..=16 {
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
    fn late_workers_never_run_a_finished_job_with_the_next_jobs_chunk_count() {
        let pool = Pool::new(16);
        let slots: Vec<AtomicUsize> = (0..64).map(|_| AtomicUsize::new(0)).collect();
        for round in 0..60_000usize {
            let chunks = if round % 2 == 0 { 2 } else { 64 };
            for slot in &slots[..chunks] {
                slot.store(0, Ordering::Relaxed);
            }
            pool.run(chunks, &|i| {
                assert!(i < chunks, "index {i} beyond {chunks} chunks");
                slots[i].fetch_add(1, Ordering::Relaxed);
            });
            assert!(
                slots[..chunks]
                    .iter()
                    .all(|s| s.load(Ordering::Relaxed) == 1),
                "round {round}: every chunk must run exactly once before run returns"
            );
        }
    }

    #[test]
    fn many_back_to_back_jobs_and_idle_gaps_do_not_deadlock() {
        let pool = Pool::new(8);
        let total = AtomicUsize::new(0);
        for round in 0..3000 {
            pool.run(9, &|_| {
                total.fetch_add(1, Ordering::Relaxed);
            });
            if round % 500 == 0 {
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
        }
        assert_eq!(total.load(Ordering::Relaxed), 3000 * 9);
    }

    #[test]
    fn chunked_mutation_covers_a_ragged_tail() {
        let pool = Pool::new(4);
        let mut data = vec![0u32; 1003];
        pool.for_each_chunk_mut(&mut data, 100, &|index, piece| {
            for v in piece.iter_mut() {
                *v = index as u32 + 1;
            }
        });
        assert!(
            data.iter()
                .enumerate()
                .all(|(i, v)| *v == (i / 100) as u32 + 1)
        );
    }

    #[test]
    fn paired_chunks_split_both_buffers_alike() {
        let pool = Pool::new(3);
        let mut a = vec![0u32; 10];
        let mut b = vec![0u32; 25];
        pool.for_each_chunk_pair_mut(&mut a, 2, &mut b, 5, &|index, x, y| {
            x.fill(index as u32 + 1);
            y.fill(index as u32 + 1);
        });
        assert!(a.iter().enumerate().all(|(i, v)| *v == (i / 2) as u32 + 1));
        assert!(b.iter().enumerate().all(|(i, v)| *v == (i / 5) as u32 + 1));
    }

    #[test]
    fn a_panicking_task_is_reraised_after_every_chunk_finished_and_the_pool_survives() {
        let pool = Pool::new(4);
        let finished = AtomicUsize::new(0);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.run(64, &|i| {
                if i % 7 == 3 {
                    panic!("task failure");
                }
                finished.fetch_add(1, Ordering::Relaxed);
            });
        }));
        assert!(result.is_err());
        assert_eq!(finished.load(Ordering::Relaxed), 64 - 9);
        let total = AtomicUsize::new(0);
        pool.run(10, &|_| {
            total.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(total.load(Ordering::Relaxed), 10);
    }

    #[test]
    fn dropping_an_idle_pool_joins_its_workers() {
        let pool = Pool::new(6);
        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(pool);
    }
}
