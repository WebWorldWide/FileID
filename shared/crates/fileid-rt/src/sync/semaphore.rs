use crate::lock;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// A fair (first come, first served) counting semaphore.
#[derive(Debug)]
pub struct Semaphore {
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    permits: usize,
    closed: bool,
    waiters: VecDeque<Arc<Waiter>>,
}

#[derive(Debug)]
struct Waiter {
    needed: usize,
    granted: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcquireError(());

impl std::fmt::Display for AcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("semaphore closed")
    }
}

impl std::error::Error for AcquireError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryAcquireError {
    Closed,
    NoPermits,
}

impl std::fmt::Display for TryAcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Closed => "semaphore closed",
            Self::NoPermits => "no permits available",
        })
    }
}

impl std::error::Error for TryAcquireError {}

impl Semaphore {
    pub fn new(permits: usize) -> Self {
        Self::const_new(permits)
    }

    pub const fn const_new(permits: usize) -> Self {
        Self {
            state: Mutex::new(State {
                permits,
                closed: false,
                waiters: VecDeque::new(),
            }),
        }
    }

    pub fn available_permits(&self) -> usize {
        lock(&self.state).permits
    }

    pub fn is_closed(&self) -> bool {
        lock(&self.state).closed
    }

    pub fn add_permits(&self, n: usize) {
        self.release(n);
    }

    /// Fails every waiting and future acquire; permits already granted stay valid.
    pub fn close(&self) {
        let waiters = {
            let mut state = lock(&self.state);
            state.closed = true;
            std::mem::take(&mut state.waiters)
        };
        for waiter in waiters {
            if let Some(waker) = lock(&waiter.waker).take() {
                waker.wake();
            }
        }
    }

    pub async fn acquire(&self) -> Result<SemaphorePermit<'_>, AcquireError> {
        self.acquire_many(1).await
    }

    pub async fn acquire_many(&self, n: u32) -> Result<SemaphorePermit<'_>, AcquireError> {
        Acquire::new(self, n as usize).await?;
        Ok(SemaphorePermit {
            semaphore: self,
            permits: n as usize,
        })
    }

    pub async fn acquire_owned(self: Arc<Self>) -> Result<OwnedSemaphorePermit, AcquireError> {
        self.acquire_many_owned(1).await
    }

    pub async fn acquire_many_owned(self: Arc<Self>, n: u32) -> Result<OwnedSemaphorePermit, AcquireError> {
        Acquire::new(&self, n as usize).await?;
        Ok(OwnedSemaphorePermit {
            semaphore: self,
            permits: n as usize,
        })
    }

    pub fn try_acquire(&self) -> Result<SemaphorePermit<'_>, TryAcquireError> {
        self.try_take(1)?;
        Ok(SemaphorePermit {
            semaphore: self,
            permits: 1,
        })
    }

    pub fn try_acquire_owned(self: Arc<Self>) -> Result<OwnedSemaphorePermit, TryAcquireError> {
        self.try_take(1)?;
        Ok(OwnedSemaphorePermit {
            semaphore: self,
            permits: 1,
        })
    }

    pub(crate) fn try_take(&self, n: usize) -> Result<(), TryAcquireError> {
        let mut state = lock(&self.state);
        if state.closed {
            return Err(TryAcquireError::Closed);
        }
        if state.waiters.is_empty() && state.permits >= n {
            state.permits -= n;
            return Ok(());
        }
        Err(TryAcquireError::NoPermits)
    }

    pub(crate) fn release(&self, n: usize) {
        let mut wake = Vec::new();
        {
            let mut state = lock(&self.state);
            state.permits += n;
            grant(&mut state, &mut wake);
        }
        for waker in wake {
            waker.wake();
        }
    }
}

fn grant(state: &mut State, wake: &mut Vec<Waker>) {
    while let Some(front) = state.waiters.front() {
        if front.needed > state.permits {
            break;
        }
        state.permits -= front.needed;
        let Some(waiter) = state.waiters.pop_front() else { break };
        waiter.granted.store(true, Ordering::Release);
        if let Some(waker) = lock(&waiter.waker).take() {
            wake.push(waker);
        }
    }
}

/// Waits for `needed` permits; keeps its place in line across polls, and gives granted permits back if dropped.
pub(crate) struct Acquire<'a> {
    semaphore: &'a Semaphore,
    needed: usize,
    waiter: Option<Arc<Waiter>>,
    done: bool,
}

impl<'a> Acquire<'a> {
    pub(crate) fn new(semaphore: &'a Semaphore, needed: usize) -> Self {
        Self {
            semaphore,
            needed,
            waiter: None,
            done: false,
        }
    }
}

impl Future for Acquire<'_> {
    type Output = Result<(), AcquireError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = &mut *self;
        assert!(!this.done, "Acquire polled after it completed");
        if let Some(waiter) = &this.waiter
            && waiter.granted.load(Ordering::Acquire)
        {
            this.done = true;
            return Poll::Ready(Ok(()));
        }
        let mut state = lock(&this.semaphore.state);
        match &this.waiter {
            Some(waiter) => {
                if waiter.granted.load(Ordering::Acquire) {
                    this.done = true;
                    return Poll::Ready(Ok(()));
                }
                if state.closed {
                    this.done = true;
                    return Poll::Ready(Err(AcquireError(())));
                }
                let mut slot = lock(&waiter.waker);
                if !slot.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
                    *slot = Some(cx.waker().clone());
                }
                Poll::Pending
            }
            None => {
                if state.closed {
                    this.done = true;
                    return Poll::Ready(Err(AcquireError(())));
                }
                if state.waiters.is_empty() && state.permits >= this.needed {
                    state.permits -= this.needed;
                    this.done = true;
                    return Poll::Ready(Ok(()));
                }
                let waiter = Arc::new(Waiter {
                    needed: this.needed,
                    granted: AtomicBool::new(false),
                    waker: Mutex::new(Some(cx.waker().clone())),
                });
                state.waiters.push_back(waiter.clone());
                this.waiter = Some(waiter);
                Poll::Pending
            }
        }
    }
}

impl Drop for Acquire<'_> {
    fn drop(&mut self) {
        let Some(waiter) = self.waiter.take() else { return };
        if self.done {
            return;
        }
        let mut wake = Vec::new();
        {
            let mut state = lock(&self.semaphore.state);
            if waiter.granted.load(Ordering::Acquire) {
                state.permits += waiter.needed;
            } else {
                state.waiters.retain(|w| !Arc::ptr_eq(w, &waiter));
            }
            grant(&mut state, &mut wake);
        }
        for waker in wake {
            waker.wake();
        }
    }
}

/// Permits borrowed from a semaphore, returned on drop.
#[must_use]
#[derive(Debug)]
pub struct SemaphorePermit<'a> {
    semaphore: &'a Semaphore,
    permits: usize,
}

impl SemaphorePermit<'_> {
    /// Keeps the permits out of the semaphore for good.
    pub fn forget(mut self) {
        self.permits = 0;
    }

    pub fn num_permits(&self) -> usize {
        self.permits
    }
}

impl Drop for SemaphorePermit<'_> {
    fn drop(&mut self) {
        if self.permits > 0 {
            self.semaphore.release(self.permits);
        }
    }
}

#[must_use]
#[derive(Debug)]
pub struct OwnedSemaphorePermit {
    semaphore: Arc<Semaphore>,
    permits: usize,
}

impl OwnedSemaphorePermit {
    pub fn forget(mut self) {
        self.permits = 0;
    }

    pub fn num_permits(&self) -> usize {
        self.permits
    }

    pub fn semaphore(&self) -> &Arc<Semaphore> {
        &self.semaphore
    }
}

impl Drop for OwnedSemaphorePermit {
    fn drop(&mut self) {
        if self.permits > 0 {
            self.semaphore.release(self.permits);
        }
    }
}
