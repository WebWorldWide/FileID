//! Sleeps, timeouts and intervals, driven by one timer thread that sleeps until the earliest deadline.

use crate::lock;
use std::collections::BinaryHeap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::task::{Context, Poll, Waker};

pub use std::time::{Duration, Instant};

/// A heap this large with more than half of it abandoned is rebuilt without the abandoned entries.
const COMPACT_ABOVE: usize = 1024;

struct Entry {
    fired: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

struct Scheduled {
    deadline: Instant,
    seq: u64,
    entry: Weak<Entry>,
}

impl PartialEq for Scheduled {
    fn eq(&self, other: &Self) -> bool {
        (self.deadline, self.seq) == (other.deadline, other.seq)
    }
}

impl Eq for Scheduled {}

impl PartialOrd for Scheduled {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Scheduled {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (other.deadline, other.seq).cmp(&(self.deadline, self.seq))
    }
}

struct Timer {
    state: Mutex<TimerState>,
    changed: Condvar,
    abandoned: AtomicUsize,
}

struct TimerState {
    heap: BinaryHeap<Scheduled>,
    seq: u64,
}

fn timer() -> &'static Timer {
    static TIMER: OnceLock<Timer> = OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let timer = TIMER.get_or_init(|| Timer {
        state: Mutex::new(TimerState {
            heap: BinaryHeap::new(),
            seq: 0,
        }),
        changed: Condvar::new(),
        abandoned: AtomicUsize::new(0),
    });
    STARTED.call_once(|| {
        std::thread::Builder::new()
            .name("fileid-rt-timer".into())
            .spawn(move || run_timer(timer))
            .expect("starting the fileid-rt timer thread");
    });
    timer
}

fn run_timer(timer: &'static Timer) {
    let mut due: Vec<Arc<Entry>> = Vec::new();
    let mut state = lock(&timer.state);
    loop {
        let now = Instant::now();
        while state.heap.peek().is_some_and(|top| top.deadline <= now) {
            let Some(top) = state.heap.pop() else { break };
            match top.entry.upgrade() {
                Some(entry) => due.push(entry),
                None => {
                    if timer.abandoned.load(Ordering::Relaxed) > 0 {
                        timer.abandoned.fetch_sub(1, Ordering::Relaxed);
                    }
                }
            }
        }
        let abandoned = timer.abandoned.load(Ordering::Relaxed);
        if state.heap.len() > COMPACT_ABOVE && abandoned * 2 > state.heap.len() {
            state.heap.retain(|scheduled| scheduled.entry.strong_count() > 0);
            timer.abandoned.store(0, Ordering::Relaxed);
        }
        if !due.is_empty() {
            drop(state);
            for entry in due.drain(..) {
                entry.fired.store(true, Ordering::Release);
                let waker = lock(&entry.waker).take();
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
            state = lock(&timer.state);
            continue;
        }
        state = match state.heap.peek() {
            Some(top) => {
                let wait = top.deadline.saturating_duration_since(now);
                timer
                    .changed
                    .wait_timeout(state, wait)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0
            }
            None => timer
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        };
    }
}

fn register(deadline: Instant, waker: Waker) -> Arc<Entry> {
    let timer = timer();
    let entry = Arc::new(Entry {
        fired: AtomicBool::new(false),
        waker: Mutex::new(Some(waker)),
    });
    let mut state = lock(&timer.state);
    let earliest = state.heap.peek().map(|top| top.deadline);
    state.seq += 1;
    let seq = state.seq;
    state.heap.push(Scheduled {
        deadline,
        seq,
        entry: Arc::downgrade(&entry),
    });
    drop(state);
    if earliest.is_none_or(|earliest| deadline < earliest) {
        timer.changed.notify_one();
    }
    entry
}

fn far_future() -> Instant {
    Instant::now() + Duration::from_secs(86_400 * 365 * 30)
}

/// Completes at its deadline.
#[derive(Debug)]
pub struct Sleep {
    deadline: Instant,
    entry: Option<Arc<Entry>>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("fired", &self.fired)
            .finish_non_exhaustive()
    }
}

pub fn sleep(duration: Duration) -> Sleep {
    sleep_until(Instant::now().checked_add(duration).unwrap_or_else(far_future))
}

pub fn sleep_until(deadline: Instant) -> Sleep {
    Sleep { deadline, entry: None }
}

impl Sleep {
    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn is_elapsed(&self) -> bool {
        self.entry
            .as_ref()
            .is_some_and(|entry| entry.fired.load(Ordering::Acquire))
            || Instant::now() >= self.deadline
    }

    pub fn reset(&mut self, deadline: Instant) {
        self.abandon();
        self.deadline = deadline;
    }

    fn abandon(&mut self) {
        if let Some(entry) = self.entry.take()
            && !entry.fired.load(Ordering::Acquire)
        {
            timer().abandoned.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        self.abandon();
    }
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if let Some(entry) = &self.entry {
            if entry.fired.load(Ordering::Acquire) {
                return Poll::Ready(());
            }
            {
                let mut waker = lock(&entry.waker);
                if !waker.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
                    *waker = Some(cx.waker().clone());
                }
            }
            return if entry.fired.load(Ordering::Acquire) {
                Poll::Ready(())
            } else {
                Poll::Pending
            };
        }
        if Instant::now() >= self.deadline {
            return Poll::Ready(());
        }
        self.entry = Some(register(self.deadline, cx.waker().clone()));
        Poll::Pending
    }
}

pub mod error {
    /// A [`timeout`](super::timeout) ran out.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Elapsed(pub(super) ());

    impl std::fmt::Display for Elapsed {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("deadline has elapsed")
        }
    }

    impl std::error::Error for Elapsed {}

    impl From<Elapsed> for std::io::Error {
        fn from(_: Elapsed) -> Self {
            std::io::ErrorKind::TimedOut.into()
        }
    }
}

/// Runs `future` for at most `duration`, counted from this call. The timer starts only if the first poll is pending.
pub fn timeout<F: IntoFuture>(duration: Duration, future: F) -> Timeout<F::IntoFuture> {
    timeout_at(Instant::now().checked_add(duration).unwrap_or_else(far_future), future)
}

pub fn timeout_at<F: IntoFuture>(deadline: Instant, future: F) -> Timeout<F::IntoFuture> {
    Timeout {
        future: Box::pin(future.into_future()),
        deadline,
        sleep: None,
    }
}

/// A future bounded by a deadline. The inner future is boxed: pinning it in place would need unsafe code, and an async
/// block that pins a captured future keeps two copies of it in its state.
#[must_use = "futures do nothing unless polled"]
pub struct Timeout<F> {
    future: Pin<Box<F>>,
    deadline: Instant,
    sleep: Option<Sleep>,
}

impl<F> Timeout<F> {
    pub fn get_ref(&self) -> &F {
        &self.future
    }

    pub fn get_mut(&mut self) -> Pin<&mut F> {
        self.future.as_mut()
    }
}

impl<F: Future> Future for Timeout<F> {
    type Output = Result<F::Output, error::Elapsed>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Poll::Ready(output) = this.future.as_mut().poll(cx) {
            return Poll::Ready(Ok(output));
        }
        let deadline = this.deadline;
        let sleep = this.sleep.get_or_insert_with(|| sleep_until(deadline));
        match Pin::new(sleep).poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(error::Elapsed(()))),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<F> std::fmt::Debug for Timeout<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Timeout")
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

/// What an [`Interval`] does when ticks were missed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MissedTickBehavior {
    /// Fire the missed ticks back to back.
    #[default]
    Burst,
    /// Restart the period from the late tick.
    Delay,
    /// Drop the missed ticks and keep to the original schedule.
    Skip,
}

/// Ticks every `period`; the first tick is immediate.
#[derive(Debug)]
pub struct Interval {
    period: Duration,
    next: Instant,
    behavior: MissedTickBehavior,
    sleep: Sleep,
}

pub fn interval(period: Duration) -> Interval {
    interval_at(Instant::now(), period)
}

pub fn interval_at(start: Instant, period: Duration) -> Interval {
    assert!(!period.is_zero(), "an interval's period must be above zero");
    Interval {
        period,
        next: start,
        behavior: MissedTickBehavior::Burst,
        sleep: sleep_until(start),
    }
}

impl Interval {
    pub fn set_missed_tick_behavior(&mut self, behavior: MissedTickBehavior) {
        self.behavior = behavior;
    }

    pub fn missed_tick_behavior(&self) -> MissedTickBehavior {
        self.behavior
    }

    pub fn period(&self) -> Duration {
        self.period
    }

    pub fn reset(&mut self) {
        self.next = Instant::now() + self.period;
        self.sleep.reset(self.next);
    }

    pub async fn tick(&mut self) -> Instant {
        std::future::poll_fn(|cx| self.poll_tick(cx)).await
    }

    pub fn poll_tick(&mut self, cx: &mut Context<'_>) -> Poll<Instant> {
        if Pin::new(&mut self.sleep).poll(cx).is_pending() {
            return Poll::Pending;
        }
        let scheduled = self.next;
        let now = Instant::now();
        self.next = match self.behavior {
            MissedTickBehavior::Burst => scheduled + self.period,
            MissedTickBehavior::Delay => now + self.period,
            MissedTickBehavior::Skip => {
                let late = now.saturating_duration_since(scheduled).as_nanos();
                let periods = late / self.period.as_nanos() + 1;
                let skip = u32::try_from(periods).unwrap_or(u32::MAX);
                scheduled + self.period.saturating_mul(skip)
            }
        };
        self.sleep.reset(self.next);
        Poll::Ready(scheduled)
    }
}
