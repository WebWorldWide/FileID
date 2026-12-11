//! Spawning tasks and blocking work, and waiting for them.

use crate::lock;
use crate::runtime::{Handle, Runnable, RuntimeFlavor, Shared};
use std::any::Any;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

const IDLE: u8 = 0;
const SCHEDULED: u8 = 1;
const RUNNING: u8 = 2;
const NOTIFIED: u8 = 3;
const DONE: u8 = 4;

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Why a task produced no output.
pub struct JoinError {
    id: u64,
    panic: Option<Mutex<Option<Box<dyn Any + Send>>>>,
}

impl JoinError {
    fn cancelled(id: u64) -> Self {
        Self { id, panic: None }
    }

    fn panicked(id: u64, payload: Box<dyn Any + Send>) -> Self {
        Self {
            id,
            panic: Some(Mutex::new(Some(payload))),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.panic.is_none()
    }

    pub fn is_panic(&self) -> bool {
        self.panic.is_some()
    }

    /// The panic payload.
    ///
    /// # Panics
    /// When the task was cancelled rather than panicking.
    pub fn into_panic(self) -> Box<dyn Any + Send> {
        self.try_into_panic()
            .unwrap_or_else(|_| panic!("the task was cancelled, it did not panic"))
    }

    pub fn try_into_panic(self) -> Result<Box<dyn Any + Send>, Self> {
        match self.panic {
            Some(payload) => {
                let payload = payload.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
                Ok(payload.unwrap_or_else(|| Box::new(())))
            }
            None => Err(self),
        }
    }

    fn message(&self) -> Option<String> {
        let slot = self.panic.as_ref()?;
        let payload = lock(slot);
        let payload = payload.as_ref()?;
        payload
            .downcast_ref::<&'static str>()
            .map(|s| (*s).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
    }
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.panic, self.message()) {
            (None, _) => write!(f, "task {} was cancelled", self.id),
            (Some(_), Some(message)) => write!(f, "task {} panicked with message {message:?}", self.id),
            (Some(_), None) => write!(f, "task {} panicked", self.id),
        }
    }
}

impl std::fmt::Debug for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.panic {
            None => write!(f, "JoinError::Cancelled({})", self.id),
            Some(_) => write!(f, "JoinError::Panic({}, {:?})", self.id, self.message()),
        }
    }
}

impl std::error::Error for JoinError {}

impl From<JoinError> for std::io::Error {
    fn from(error: JoinError) -> Self {
        std::io::Error::other(error.to_string())
    }
}

struct Output<T> {
    value: Option<Result<T, JoinError>>,
    done: bool,
    interested: bool,
    waker: Option<Waker>,
}

impl<T> Output<T> {
    fn new() -> Mutex<Self> {
        Mutex::new(Self {
            value: None,
            done: false,
            interested: true,
            waker: None,
        })
    }
}

fn store<T>(slot: &Mutex<Output<T>>, result: Result<T, JoinError>) {
    let mut out = lock(slot);
    if out.done {
        return;
    }
    out.done = true;
    let unwanted = if out.interested {
        out.value = Some(result);
        None
    } else {
        Some(result)
    };
    let waker = out.waker.take();
    drop(out);
    drop(unwanted);
    if let Some(waker) = waker {
        waker.wake();
    }
}

fn poll_output<T>(slot: &Mutex<Output<T>>, cx: &mut Context<'_>) -> Poll<Result<T, JoinError>> {
    let mut out = lock(slot);
    if let Some(result) = out.value.take() {
        return Poll::Ready(result);
    }
    assert!(!out.done, "JoinHandle polled after it completed");
    if !out.waker.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
        out.waker = Some(cx.waker().clone());
    }
    Poll::Pending
}

fn detach<T>(slot: &Mutex<Output<T>>) {
    let mut out = lock(slot);
    out.interested = false;
    let value = out.value.take();
    out.waker = None;
    drop(out);
    drop(value);
}

trait JoinTarget<T>: Send + Sync {
    fn poll_join(&self, cx: &mut Context<'_>) -> Poll<Result<T, JoinError>>;
    fn abort(self: Arc<Self>);
    fn is_finished(&self) -> bool;
    fn detach(&self);
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

// Generic over the output only: every spawned future with the same output shares one compiled scheduler path, and
// the future's own poll is one indirect call away.
struct TaskCell<T> {
    id: u64,
    shared: Arc<Shared>,
    state: AtomicU8,
    aborted: AtomicBool,
    future: Mutex<Option<BoxFuture<T>>>,
    output: Mutex<Output<T>>,
}

impl<T: Send + 'static> TaskCell<T> {
    fn wake_task(self: &Arc<Self>) {
        let mut current = self.state.load(Ordering::Acquire);
        loop {
            let next = match current {
                IDLE => SCHEDULED,
                RUNNING => NOTIFIED,
                _ => return,
            };
            match self
                .state
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    if next == SCHEDULED {
                        self.shared.schedule(self.clone());
                    }
                    return;
                }
                Err(actual) => current = actual,
            }
        }
    }

    fn finish(&self, result: Result<T, JoinError>) {
        self.state.store(DONE, Ordering::Release);
        store(&self.output, result);
        self.shared.unregister(self.id);
    }
}

fn drop_quietly<T>(value: T) {
    let _ = catch_unwind(AssertUnwindSafe(move || drop(value)));
}

impl<T: Send + 'static> Wake for TaskCell<T> {
    fn wake(self: Arc<Self>) {
        self.wake_task();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.wake_task();
    }
}

impl<T: Send + 'static> Runnable for TaskCell<T> {
    fn run(self: Arc<Self>) {
        self.state.store(RUNNING, Ordering::Release);
        let Some(mut future) = lock(&self.future).take() else {
            self.state.store(DONE, Ordering::Release);
            return;
        };
        if self.aborted.load(Ordering::Acquire) {
            drop_quietly(future);
            self.finish(Err(JoinError::cancelled(self.id)));
            return;
        }
        let waker = Waker::from(self.clone());
        let mut cx = Context::from_waker(&waker);
        match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(&mut cx))) {
            Ok(Poll::Ready(output)) => {
                drop_quietly(future);
                self.finish(Ok(output));
            }
            Err(payload) => {
                drop_quietly(future);
                self.finish(Err(JoinError::panicked(self.id, payload)));
            }
            Ok(Poll::Pending) => {
                let leftover = {
                    let mut slot = lock(&self.future);
                    if self.shared.is_shutdown() || self.aborted.load(Ordering::Acquire) {
                        Some(future)
                    } else {
                        *slot = Some(future);
                        None
                    }
                };
                if let Some(future) = leftover {
                    drop_quietly(future);
                    self.finish(Err(JoinError::cancelled(self.id)));
                    return;
                }
                if self
                    .state
                    .compare_exchange(RUNNING, IDLE, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    self.state.store(SCHEDULED, Ordering::Release);
                    self.shared.push(self.clone());
                }
            }
        }
    }

    fn cancel(&self) {
        let future = lock(&self.future).take();
        if let Some(future) = future {
            drop_quietly(future);
            self.finish(Err(JoinError::cancelled(self.id)));
        }
    }
}

impl<T: Send + 'static> JoinTarget<T> for TaskCell<T> {
    fn poll_join(&self, cx: &mut Context<'_>) -> Poll<Result<T, JoinError>> {
        poll_output(&self.output, cx)
    }

    fn abort(self: Arc<Self>) {
        self.aborted.store(true, Ordering::Release);
        self.wake_task();
    }

    fn is_finished(&self) -> bool {
        lock(&self.output).done
    }

    fn detach(&self) {
        detach(&self.output);
    }
}

struct BlockingCell<T> {
    aborted: AtomicBool,
    output: Mutex<Output<T>>,
}

impl<T: Send> JoinTarget<T> for BlockingCell<T> {
    fn poll_join(&self, cx: &mut Context<'_>) -> Poll<Result<T, JoinError>> {
        poll_output(&self.output, cx)
    }

    fn abort(self: Arc<Self>) {
        self.aborted.store(true, Ordering::Release);
    }

    fn is_finished(&self) -> bool {
        lock(&self.output).done
    }

    fn detach(&self) {
        detach(&self.output);
    }
}

/// An owned permission to wait for a task's output. Dropping it detaches the task.
pub struct JoinHandle<T> {
    raw: Arc<dyn JoinTarget<T>>,
    id: u64,
}

impl<T> JoinHandle<T> {
    /// Cancels the task. A blocking task is cancelled only if it has not started.
    pub fn abort(&self) {
        self.raw.clone().abort();
    }

    pub fn is_finished(&self) -> bool {
        self.raw.is_finished()
    }

    pub fn id(&self) -> u64 {
        self.id
    }
}

impl<T> Future for JoinHandle<T> {
    type Output = Result<T, JoinError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.raw.poll_join(cx)
    }
}

impl<T> Drop for JoinHandle<T> {
    fn drop(&mut self) {
        self.raw.detach();
    }
}

impl<T> std::fmt::Debug for JoinHandle<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JoinHandle({})", self.id)
    }
}

pub(crate) fn spawn_on<F>(shared: &Arc<Shared>, future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    spawn_boxed(shared, Box::pin(future))
}

fn spawn_boxed<T: Send + 'static>(shared: &Arc<Shared>, future: BoxFuture<T>) -> JoinHandle<T> {
    let id = next_id();
    let cell = Arc::new(TaskCell {
        id,
        shared: shared.clone(),
        state: AtomicU8::new(SCHEDULED),
        aborted: AtomicBool::new(false),
        future: Mutex::new(Some(future)),
        output: Output::new(),
    });
    shared.register(id, cell.clone());
    shared.push(cell.clone());
    JoinHandle { raw: cell, id }
}

/// Runs `future` on the current runtime.
///
/// # Panics
/// Outside a runtime.
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    let future: BoxFuture<F::Output> = Box::pin(future);
    Handle::with_current(|handle| match handle {
        Some(handle) => spawn_boxed(&handle.shared, future),
        None => panic!("fileid_rt::spawn called outside a fileid-rt runtime"),
    })
}

/// Runs `f` on the blocking pool. Inside it, the caller's runtime (if any) is the current one.
pub fn spawn_blocking<F, R>(f: F) -> JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    spawn_blocking_boxed(Box::new(f))
}

// Generic over the output only, like `TaskCell`: the closure is one indirect call away.
fn spawn_blocking_boxed<R: Send + 'static>(f: Box<dyn FnOnce() -> R + Send>) -> JoinHandle<R> {
    let id = next_id();
    let cell = Arc::new(BlockingCell {
        aborted: AtomicBool::new(false),
        output: Output::new(),
    });
    let context = Handle::try_current().ok();
    let job = cell.clone();
    crate::blocking::submit(Box::new(move || {
        let mut f = Some(f);
        let mut value = None;
        let result = match run_blocking(id, &job.aborted, context, &mut || value = f.take().map(|f| f())) {
            Ok(()) => value.ok_or_else(|| JoinError::cancelled(id)),
            Err(error) => Err(error),
        };
        store(&job.output, result);
    }));
    JoinHandle { raw: cell, id }
}

/// The part of a blocking job that does not depend on its closure, compiled once.
fn run_blocking(
    id: u64,
    aborted: &AtomicBool,
    context: Option<Handle>,
    call: &mut dyn FnMut(),
) -> Result<(), JoinError> {
    if aborted.load(Ordering::Acquire) {
        return Err(JoinError::cancelled(id));
    }
    let _context = context.as_ref().map(Handle::enter);
    catch_unwind(AssertUnwindSafe(call)).map_err(|payload| JoinError::panicked(id, payload))
}

/// Runs blocking `f` on this worker thread and lets another worker take over the runtime's queue meanwhile.
pub fn block_in_place<F: FnOnce() -> R, R>(f: F) -> R {
    struct Unblock(Arc<Shared>);
    impl Drop for Unblock {
        fn drop(&mut self) {
            self.0.end_blocking();
        }
    }
    match crate::runtime::current_worker() {
        Some(shared) if Handle::try_current().is_ok_and(|h| h.runtime_flavor() == RuntimeFlavor::MultiThread) => {
            shared.begin_blocking();
            let _unblock = Unblock(shared);
            f()
        }
        _ => f(),
    }
}

/// Lets the other queued tasks run before this one continues.
pub async fn yield_now() {
    struct YieldNow(bool);
    impl Future for YieldNow {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.0 {
                return Poll::Ready(());
            }
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
    YieldNow(false).await;
}
