//! The pool behind `spawn_blocking` and the blocking-backed I/O types: threads start as jobs arrive, up to
//! `MAX_THREADS`, and leave after `KEEP_ALIVE` without work.

use crate::lock;
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

const MAX_THREADS: usize = 512;
const KEEP_ALIVE: Duration = Duration::from_secs(10);

pub(crate) type Job = Box<dyn FnOnce() + Send>;

struct Pool {
    state: Mutex<State>,
    available: Condvar,
}

struct State {
    queue: VecDeque<Job>,
    threads: usize,
    idle: usize,
    notified: usize,
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool {
        state: Mutex::new(State {
            queue: VecDeque::new(),
            threads: 0,
            idle: 0,
            notified: 0,
        }),
        available: Condvar::new(),
    })
}

pub(crate) fn submit(job: Job) {
    let pool = pool();
    let mut state = lock(&pool.state);
    state.queue.push_back(job);
    if state.idle > state.notified {
        state.notified += 1;
        pool.available.notify_one();
        return;
    }
    if state.threads >= MAX_THREADS {
        return;
    }
    state.threads += 1;
    drop(state);
    let started = std::thread::Builder::new()
        .name("fileid-rt-blocking".into())
        .spawn(|| work(pool));
    if started.is_err() {
        lock(&pool.state).threads -= 1;
    }
}

fn work(pool: &'static Pool) {
    let mut state = lock(&pool.state);
    loop {
        if let Some(job) = state.queue.pop_front() {
            drop(state);
            job();
            state = lock(&pool.state);
            continue;
        }
        state.idle += 1;
        let (next, timeout) = pool
            .available
            .wait_timeout(state, KEEP_ALIVE)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state = next;
        state.idle -= 1;
        state.notified = state.notified.saturating_sub(1);
        if timeout.timed_out() && state.queue.is_empty() {
            state.threads -= 1;
            return;
        }
    }
}
