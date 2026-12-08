//! Runtimes, handles and the scheduler.

use crate::lock;
use crate::task::{self, JoinHandle};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

/// After this many tasks in a row from a worker's own wake slot, the next one goes to the shared queue so it cannot
/// starve the others.
const LIFO_STREAK: usize = 3;
/// A current-thread runtime polls its `block_on` future again after at most this many tasks.
const DRIVER_BATCH: usize = 61;

pub(crate) trait Runnable: Send + Sync {
    fn run(self: Arc<Self>);
    /// Drops the future without polling it again, at shutdown or when spawned on a runtime that is shutting down.
    fn cancel(&self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeFlavor {
    CurrentThread,
    MultiThread,
}

pub(crate) struct Shared {
    sched: Mutex<Sched>,
    available: Condvar,
    flavor: RuntimeFlavor,
    max_workers: usize,
    thread_name: String,
    shutdown: AtomicBool,
    tasks: Mutex<HashMap<u64, Arc<dyn Runnable>>>,
}

struct Sched {
    queue: VecDeque<Arc<dyn Runnable>>,
    workers: usize,
    idle: usize,
    notified: usize,
    /// Workers inside `block_in_place`; each lets one more worker start.
    blocked: usize,
    driver_woken: bool,
    threads: Vec<std::thread::JoinHandle<()>>,
}

struct WorkerLocal {
    shared: Arc<Shared>,
    lifo: Option<Arc<dyn Runnable>>,
}

thread_local! {
    static CONTEXT: RefCell<Option<Handle>> = const { RefCell::new(None) };
    static WORKER: RefCell<Option<WorkerLocal>> = const { RefCell::new(None) };
}

impl Shared {
    pub(crate) fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }

    pub(crate) fn register(&self, id: u64, task: Arc<dyn Runnable>) {
        lock(&self.tasks).insert(id, task);
    }

    pub(crate) fn unregister(&self, id: u64) {
        let removed = lock(&self.tasks).remove(&id);
        drop(removed);
    }

    /// Queues a woken task: on a worker of this runtime it goes to that worker's slot and runs next.
    pub(crate) fn schedule(self: &Arc<Self>, task: Arc<dyn Runnable>) {
        if self.flavor == RuntimeFlavor::MultiThread {
            let displaced = WORKER.with(|cell| match cell.try_borrow_mut() {
                Ok(mut local) => match local.as_mut() {
                    Some(local) if Arc::ptr_eq(&local.shared, self) => local.lifo.replace(task),
                    _ => Some(task),
                },
                Err(_) => Some(task),
            });
            if let Some(task) = displaced {
                self.push(task);
            }
        } else {
            self.push(task);
        }
    }

    pub(crate) fn push(self: &Arc<Self>, task: Arc<dyn Runnable>) {
        let mut sched = lock(&self.sched);
        if self.is_shutdown() {
            drop(sched);
            task.cancel();
            return;
        }
        sched.queue.push_back(task);
        let mut start_worker = false;
        match self.flavor {
            RuntimeFlavor::CurrentThread => self.available.notify_all(),
            RuntimeFlavor::MultiThread => {
                if sched.idle > sched.notified {
                    sched.notified += 1;
                    self.available.notify_one();
                } else if sched.workers < self.max_workers + sched.blocked {
                    sched.workers += 1;
                    start_worker = true;
                }
            }
        }
        drop(sched);
        if start_worker {
            self.start_worker();
        }
    }

    fn start_worker(self: &Arc<Self>) {
        let shared = self.clone();
        let spawned = std::thread::Builder::new()
            .name(self.thread_name.clone())
            .spawn(move || worker_main(shared));
        match spawned {
            Ok(thread) => lock(&self.sched).threads.push(thread),
            Err(_) => lock(&self.sched).workers -= 1,
        }
    }

    pub(crate) fn begin_blocking(self: &Arc<Self>) {
        let displaced = WORKER.with(|cell| cell.borrow_mut().as_mut().and_then(|local| local.lifo.take()));
        let mut sched = lock(&self.sched);
        sched.blocked += 1;
        let start_worker = !sched.queue.is_empty() && sched.idle <= sched.notified;
        if start_worker {
            sched.workers += 1;
        }
        drop(sched);
        if start_worker {
            self.start_worker();
        }
        if let Some(task) = displaced {
            self.push(task);
        }
    }

    pub(crate) fn end_blocking(&self) {
        lock(&self.sched).blocked -= 1;
    }

    fn next_task(&self) -> Option<Arc<dyn Runnable>> {
        let mut sched = lock(&self.sched);
        loop {
            if self.is_shutdown() {
                return None;
            }
            if let Some(task) = sched.queue.pop_front() {
                return Some(task);
            }
            if sched.workers > self.max_workers + sched.blocked {
                sched.workers -= 1;
                return None;
            }
            sched.idle += 1;
            sched = self
                .available
                .wait(sched)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sched.idle -= 1;
            sched.notified = sched.notified.saturating_sub(1);
        }
    }

    fn shutdown(&self, wait: Option<Duration>) {
        if self.shutdown.swap(true, Ordering::AcqRel) {
            return;
        }
        let (queued, threads) = {
            let mut sched = lock(&self.sched);
            self.available.notify_all();
            (std::mem::take(&mut sched.queue), std::mem::take(&mut sched.threads))
        };
        for task in queued {
            task.cancel();
        }
        let live: Vec<Arc<dyn Runnable>> = lock(&self.tasks).drain().map(|(_, task)| task).collect();
        for task in live {
            task.cancel();
        }
        let Some(wait) = wait else { return };
        let me = std::thread::current().id();
        let deadline = Instant::now().checked_add(wait);
        for thread in threads {
            if thread.thread().id() == me {
                continue;
            }
            match deadline {
                None => {
                    let _ = thread.join();
                }
                Some(deadline) => {
                    while !thread.is_finished() && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    if thread.is_finished() {
                        let _ = thread.join();
                    }
                }
            }
        }
    }
}

fn worker_main(shared: Arc<Shared>) {
    let _context = Handle { shared: shared.clone() }.enter();
    WORKER.with(|cell| {
        *cell.borrow_mut() = Some(WorkerLocal {
            shared: shared.clone(),
            lifo: None,
        })
    });
    while let Some(task) = shared.next_task() {
        task.run();
        let mut streak = 0;
        while let Some(next) = WORKER.with(|cell| cell.borrow_mut().as_mut().and_then(|local| local.lifo.take())) {
            if streak == LIFO_STREAK {
                shared.push(next);
                break;
            }
            streak += 1;
            next.run();
        }
    }
    let leftover = WORKER.with(|cell| cell.borrow_mut().take());
    if let Some(task) = leftover.and_then(|local| local.lifo) {
        task.cancel();
    }
}

struct DriverWaker(Arc<Shared>);

impl Wake for DriverWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let mut sched = lock(&self.0.sched);
        sched.driver_woken = true;
        self.0.available.notify_all();
    }
}

/// Runs a current-thread runtime: polls `future` whenever it is woken and runs the queued tasks in between.
fn drive<F: Future>(shared: &Arc<Shared>, future: F) -> F::Output {
    let mut future = pin!(future);
    let waker = Waker::from(Arc::new(DriverWaker(shared.clone())));
    let mut cx = Context::from_waker(&waker);
    let mut woken = true;
    loop {
        if woken && let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        for _ in 0..DRIVER_BATCH {
            let next = lock(&shared.sched).queue.pop_front();
            match next {
                Some(task) => task.run(),
                None => break,
            }
        }
        let mut sched = lock(&shared.sched);
        while !sched.driver_woken && sched.queue.is_empty() {
            sched = shared
                .available
                .wait(sched)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        woken = std::mem::take(&mut sched.driver_woken);
    }
}

/// A reference to a runtime, for spawning onto it from anywhere.
#[derive(Clone)]
pub struct Handle {
    pub(crate) shared: Arc<Shared>,
}

/// Restores the previous runtime context when dropped.
pub struct EnterGuard {
    previous: Option<Handle>,
}

impl Drop for EnterGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        CONTEXT.with(|cell| *cell.borrow_mut() = previous);
    }
}

#[derive(Debug)]
pub struct TryCurrentError(());

impl std::fmt::Display for TryCurrentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("there is no fileid-rt runtime on this thread")
    }
}

impl std::error::Error for TryCurrentError {}

impl Handle {
    /// The runtime this thread runs in.
    ///
    /// # Panics
    /// Outside a runtime.
    pub fn current() -> Self {
        Self::try_current().expect("there is no fileid-rt runtime on this thread")
    }

    pub fn try_current() -> Result<Self, TryCurrentError> {
        CONTEXT.with(|cell| cell.borrow().clone()).ok_or(TryCurrentError(()))
    }

    pub(crate) fn with_current<R>(f: impl FnOnce(Option<&Handle>) -> R) -> R {
        CONTEXT.with(|cell| f(cell.borrow().as_ref()))
    }

    pub fn enter(&self) -> EnterGuard {
        let previous = CONTEXT.with(|cell| cell.borrow_mut().replace(self.clone()));
        EnterGuard { previous }
    }

    pub fn runtime_flavor(&self) -> RuntimeFlavor {
        self.shared.flavor
    }

    pub fn spawn<F>(&self, future: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        task::spawn_on(&self.shared, future)
    }

    pub fn spawn_blocking<F, R>(&self, f: F) -> JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        let _context = self.enter();
        task::spawn_blocking(f)
    }

    /// Runs `future` on this thread with this runtime as its context. On a current-thread runtime, spawned tasks
    /// only run while some thread is in [`Runtime::block_on`].
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        let _context = self.enter();
        crate::park::block_on(future)
    }
}

pub struct Runtime {
    handle: Handle,
}

impl Runtime {
    /// A multi-thread runtime with one worker per CPU.
    pub fn new() -> std::io::Result<Self> {
        Builder::new_multi_thread().build()
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn enter(&self) -> EnterGuard {
        self.handle.enter()
    }

    pub fn spawn<F>(&self, future: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.handle.spawn(future)
    }

    pub fn spawn_blocking<F, R>(&self, f: F) -> JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.handle.spawn_blocking(f)
    }

    /// Runs `future` to completion on this thread. A current-thread runtime also runs its spawned tasks here.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        let _context = self.handle.enter();
        match self.handle.shared.flavor {
            RuntimeFlavor::CurrentThread => drive(&self.handle.shared, future),
            RuntimeFlavor::MultiThread => crate::park::block_on(future),
        }
    }

    /// Drops every task, then waits at most `timeout` for the workers to stop. Blocking work keeps running detached.
    pub fn shutdown_timeout(self, timeout: Duration) {
        self.handle.shared.shutdown(Some(timeout));
    }

    pub fn shutdown_background(self) {
        self.handle.shared.shutdown(None);
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.handle.shared.shutdown(Some(Duration::MAX));
    }
}

pub struct Builder {
    flavor: RuntimeFlavor,
    worker_threads: Option<usize>,
    thread_name: String,
}

impl Builder {
    pub fn new_current_thread() -> Self {
        Self {
            flavor: RuntimeFlavor::CurrentThread,
            worker_threads: None,
            thread_name: "fileid-rt-worker".into(),
        }
    }

    pub fn new_multi_thread() -> Self {
        Self {
            flavor: RuntimeFlavor::MultiThread,
            ..Self::new_current_thread()
        }
    }

    /// The most worker threads a multi-thread runtime starts; they start as work arrives. Defaults to one per CPU.
    pub fn worker_threads(&mut self, count: usize) -> &mut Self {
        assert!(count > 0, "worker_threads must be at least 1");
        self.worker_threads = Some(count);
        self
    }

    pub fn thread_name(&mut self, name: impl Into<String>) -> &mut Self {
        self.thread_name = name.into();
        self
    }

    pub fn build(&mut self) -> std::io::Result<Runtime> {
        let max_workers = match self.flavor {
            RuntimeFlavor::CurrentThread => 0,
            RuntimeFlavor::MultiThread => self
                .worker_threads
                .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, std::num::NonZero::get)),
        };
        let shared = Arc::new(Shared {
            sched: Mutex::new(Sched {
                queue: VecDeque::new(),
                workers: 0,
                idle: 0,
                notified: 0,
                blocked: 0,
                driver_woken: false,
                threads: Vec::new(),
            }),
            available: Condvar::new(),
            flavor: self.flavor,
            max_workers,
            thread_name: self.thread_name.clone(),
            shutdown: AtomicBool::new(false),
            tasks: Mutex::new(HashMap::new()),
        });
        Ok(Runtime {
            handle: Handle { shared },
        })
    }
}

/// The runtime of the worker this thread is, if it is one.
pub(crate) fn current_worker() -> Option<Arc<Shared>> {
    WORKER.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|local| local.as_ref().map(|local| local.shared.clone()))
    })
}
