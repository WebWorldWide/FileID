use crate::lock;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

const WAITING: u8 = 0;
const NOTIFIED_ONE: u8 = 1;
const NOTIFIED_ALL: u8 = 2;

/// Wakes one waiter (or stores one permit) with [`Notify::notify_one`], or every waiter with
/// [`Notify::notify_waiters`]. A [`Notified`] future sees every `notify_waiters` call made after it was created, even
/// before its first poll.
#[derive(Debug)]
pub struct Notify {
    generation: AtomicU64,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    permit: bool,
    waiters: VecDeque<Arc<Waiter>>,
}

#[derive(Debug)]
struct Waiter {
    notified: AtomicU8,
    waker: Mutex<Option<Waker>>,
}

impl Default for Notify {
    fn default() -> Self {
        Self::new()
    }
}

impl Notify {
    pub const fn new() -> Self {
        Self {
            generation: AtomicU64::new(0),
            state: Mutex::new(State {
                permit: false,
                waiters: VecDeque::new(),
            }),
        }
    }

    pub fn notified(&self) -> Notified<'_> {
        Notified {
            notify: self,
            generation: self.generation.load(Ordering::SeqCst),
            waiter: None,
            done: false,
        }
    }

    pub fn notify_one(&self) {
        let mut state = lock(&self.state);
        Self::notify_one_locked(&mut state);
    }

    fn notify_one_locked(state: &mut std::sync::MutexGuard<'_, State>) {
        match state.waiters.pop_front() {
            Some(waiter) => {
                waiter.notified.store(NOTIFIED_ONE, Ordering::Release);
                if let Some(waker) = lock(&waiter.waker).take() {
                    waker.wake();
                }
            }
            None => state.permit = true,
        }
    }

    pub fn notify_waiters(&self) {
        let waiters = {
            let mut state = lock(&self.state);
            self.generation.fetch_add(1, Ordering::SeqCst);
            std::mem::take(&mut state.waiters)
        };
        for waiter in waiters {
            waiter.notified.store(NOTIFIED_ALL, Ordering::Release);
            if let Some(waker) = lock(&waiter.waker).take() {
                waker.wake();
            }
        }
    }
}

/// Completes when notified.
#[derive(Debug)]
pub struct Notified<'a> {
    notify: &'a Notify,
    generation: u64,
    waiter: Option<Arc<Waiter>>,
    done: bool,
}

impl Notified<'_> {
    /// Joins the queue for `notify_one` without waiting yet (and takes a stored permit if there is one).
    pub fn enable(self: Pin<&mut Self>) -> bool {
        self.get_mut().register(None)
    }

    fn register(&mut self, waker: Option<&Waker>) -> bool {
        if self.done {
            return true;
        }
        if let Some(waiter) = &self.waiter
            && waiter.notified.load(Ordering::Acquire) != WAITING
        {
            self.done = true;
            return true;
        }
        let mut state = lock(&self.notify.state);
        if self.notify.generation.load(Ordering::SeqCst) != self.generation {
            if let Some(waiter) = self.waiter.take() {
                state.waiters.retain(|w| !Arc::ptr_eq(w, &waiter));
            }
            self.done = true;
            return true;
        }
        match &self.waiter {
            Some(waiter) => {
                if waiter.notified.load(Ordering::Acquire) != WAITING {
                    self.done = true;
                    return true;
                }
                if let Some(waker) = waker {
                    let mut slot = lock(&waiter.waker);
                    if !slot.as_ref().is_some_and(|w| w.will_wake(waker)) {
                        *slot = Some(waker.clone());
                    }
                }
                false
            }
            None => {
                if state.permit {
                    state.permit = false;
                    self.done = true;
                    return true;
                }
                let waiter = Arc::new(Waiter {
                    notified: AtomicU8::new(WAITING),
                    waker: Mutex::new(waker.cloned()),
                });
                state.waiters.push_back(waiter.clone());
                self.waiter = Some(waiter);
                false
            }
        }
    }
}

impl Future for Notified<'_> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.get_mut().register(Some(cx.waker())) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

impl Drop for Notified<'_> {
    fn drop(&mut self) {
        let Some(waiter) = self.waiter.take() else { return };
        let mut state = lock(&self.notify.state);
        match waiter.notified.load(Ordering::Acquire) {
            WAITING => state.waiters.retain(|w| !Arc::ptr_eq(w, &waiter)),
            NOTIFIED_ONE if !self.done => Notify::notify_one_locked(&mut state),
            _ => {}
        }
    }
}
