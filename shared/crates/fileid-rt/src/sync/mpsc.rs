//! Many-producer, single-consumer queues. A bounded channel's senders wait for capacity in arrival order.

use super::semaphore::{Acquire, Semaphore, TryAcquireError};
use crate::lock;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

pub mod error {
    use std::fmt;

    /// The receiver is gone; the value comes back.
    #[derive(PartialEq, Eq, Clone, Copy)]
    pub struct SendError<T>(pub T);

    impl<T> fmt::Debug for SendError<T> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("SendError").finish_non_exhaustive()
        }
    }

    impl<T> fmt::Display for SendError<T> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("channel closed")
        }
    }

    impl<T> std::error::Error for SendError<T> {}

    #[derive(PartialEq, Eq, Clone, Copy)]
    pub enum TrySendError<T> {
        Full(T),
        Closed(T),
    }

    impl<T> TrySendError<T> {
        pub fn into_inner(self) -> T {
            match self {
                Self::Full(value) | Self::Closed(value) => value,
            }
        }
    }

    impl<T> fmt::Debug for TrySendError<T> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(match self {
                Self::Full(_) => "Full(..)",
                Self::Closed(_) => "Closed(..)",
            })
        }
    }

    impl<T> fmt::Display for TrySendError<T> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(match self {
                Self::Full(_) => "no available capacity",
                Self::Closed(_) => "channel closed",
            })
        }
    }

    impl<T> std::error::Error for TrySendError<T> {}

    impl<T> From<SendError<T>> for TrySendError<T> {
        fn from(error: SendError<T>) -> Self {
            Self::Closed(error.0)
        }
    }

    #[derive(Debug, PartialEq, Eq, Clone, Copy)]
    pub enum TryRecvError {
        Empty,
        Disconnected,
    }

    impl fmt::Display for TryRecvError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(match self {
                Self::Empty => "receiving on an empty channel",
                Self::Disconnected => "receiving on a closed channel",
            })
        }
    }

    impl std::error::Error for TryRecvError {}
}

use error::{SendError, TryRecvError, TrySendError};

struct State<T> {
    queue: VecDeque<T>,
    senders: usize,
    closed: bool,
    receiver_waker: Option<Waker>,
}

struct Chan<T> {
    state: Mutex<State<T>>,
    capacity: Option<(usize, Semaphore)>,
}

impl<T> Chan<T> {
    fn new(capacity: Option<usize>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                senders: 1,
                closed: false,
                receiver_waker: None,
            }),
            capacity: capacity.map(|n| (n, Semaphore::new(n))),
        })
    }

    fn push(&self, value: T) -> Result<(), T> {
        let waker = {
            let mut state = lock(&self.state);
            if state.closed {
                drop(state);
                if let Some((_, permits)) = &self.capacity {
                    permits.release(1);
                }
                return Err(value);
            }
            state.queue.push_back(value);
            state.receiver_waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        Ok(())
    }

    fn add_sender(&self) {
        lock(&self.state).senders += 1;
    }

    fn drop_sender(&self) {
        let waker = {
            let mut state = lock(&self.state);
            state.senders -= 1;
            if state.senders > 0 {
                return;
            }
            state.receiver_waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn is_closed(&self) -> bool {
        lock(&self.state).closed
    }

    fn close(&self) {
        lock(&self.state).closed = true;
        if let Some((_, permits)) = &self.capacity {
            permits.close();
        }
    }

    fn take(&self, value: Option<T>) -> Option<T> {
        if value.is_some()
            && let Some((_, permits)) = &self.capacity
        {
            permits.release(1);
        }
        value
    }

    fn poll_recv(&self, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let popped = {
            let mut state = lock(&self.state);
            match state.queue.pop_front() {
                Some(value) => Some(value),
                None if state.senders == 0 || state.closed => return Poll::Ready(None),
                None => {
                    if !state.receiver_waker.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
                        state.receiver_waker = Some(cx.waker().clone());
                    }
                    return Poll::Pending;
                }
            }
        };
        Poll::Ready(self.take(popped))
    }

    fn try_recv(&self) -> Result<T, TryRecvError> {
        let popped = {
            let mut state = lock(&self.state);
            match state.queue.pop_front() {
                Some(value) => Some(value),
                None if state.senders == 0 || state.closed => return Err(TryRecvError::Disconnected),
                None => return Err(TryRecvError::Empty),
            }
        };
        self.take(popped).ok_or(TryRecvError::Empty)
    }

    fn len(&self) -> usize {
        lock(&self.state).queue.len()
    }

    fn close_receiver(&self) {
        let queued = {
            let mut state = lock(&self.state);
            state.closed = true;
            std::mem::take(&mut state.queue)
        };
        if let Some((_, permits)) = &self.capacity {
            permits.close();
        }
        drop(queued);
    }
}

/// Creates a channel that holds at most `capacity` values.
///
/// # Panics
/// When `capacity` is zero.
pub fn channel<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    assert!(capacity > 0, "mpsc bounded channel requires capacity > 0");
    let chan = Chan::new(Some(capacity));
    (Sender { chan: chan.clone() }, Receiver { chan })
}

pub fn unbounded_channel<T>() -> (UnboundedSender<T>, UnboundedReceiver<T>) {
    let chan = Chan::new(None);
    (
        UnboundedSender { chan: chan.clone() },
        UnboundedReceiver {
            inner: Receiver { chan },
        },
    )
}

pub struct Sender<T> {
    chan: Arc<Chan<T>>,
}

impl<T> Sender<T> {
    /// Waits for capacity, then queues `value`; fails only when the receiver is gone.
    pub async fn send(&self, value: T) -> Result<(), SendError<T>> {
        let (_, permits) = self.chan.capacity.as_ref().expect("a bounded channel has a capacity");
        if Acquire::new(permits, 1).await.is_err() {
            return Err(SendError(value));
        }
        self.chan.push(value).map_err(SendError)
    }

    pub fn try_send(&self, value: T) -> Result<(), TrySendError<T>> {
        let (_, permits) = self.chan.capacity.as_ref().expect("a bounded channel has a capacity");
        match permits.try_take(1) {
            Ok(()) => self.chan.push(value).map_err(TrySendError::Closed),
            Err(TryAcquireError::NoPermits) => Err(TrySendError::Full(value)),
            Err(TryAcquireError::Closed) => Err(TrySendError::Closed(value)),
        }
    }

    /// Sends by blocking the thread. Never call it on a runtime worker.
    pub fn blocking_send(&self, value: T) -> Result<(), SendError<T>> {
        crate::park::block_on(self.send(value))
    }

    pub fn is_closed(&self) -> bool {
        self.chan.is_closed()
    }

    /// The free slots right now.
    pub fn capacity(&self) -> usize {
        self.chan
            .capacity
            .as_ref()
            .map_or(0, |(_, permits)| permits.available_permits())
    }

    pub fn max_capacity(&self) -> usize {
        self.chan.capacity.as_ref().map_or(0, |(n, _)| *n)
    }

    pub fn same_channel(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.chan, &other.chan)
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        self.chan.add_sender();
        Self {
            chan: self.chan.clone(),
        }
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        self.chan.drop_sender();
    }
}

impl<T> std::fmt::Debug for Sender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sender").finish_non_exhaustive()
    }
}

pub struct Receiver<T> {
    chan: Arc<Chan<T>>,
}

impl<T> Receiver<T> {
    /// The next value, or `None` once every sender is gone (or the channel is closed) and the queue is empty.
    pub async fn recv(&mut self) -> Option<T> {
        std::future::poll_fn(|cx| self.chan.poll_recv(cx)).await
    }

    pub fn poll_recv(&mut self, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.chan.poll_recv(cx)
    }

    pub fn try_recv(&mut self) -> Result<T, TryRecvError> {
        self.chan.try_recv()
    }

    /// Receives by blocking the thread. Never call it on a runtime worker.
    pub fn blocking_recv(&mut self) -> Option<T> {
        crate::park::block_on(self.recv())
    }

    /// Stops new sends; values already queued can still be received.
    pub fn close(&mut self) {
        self.chan.close();
    }

    pub fn is_closed(&self) -> bool {
        let state = lock(&self.chan.state);
        state.closed || state.senders == 0
    }

    pub fn is_empty(&self) -> bool {
        self.chan.len() == 0
    }

    pub fn len(&self) -> usize {
        self.chan.len()
    }

    pub fn capacity(&self) -> usize {
        self.chan
            .capacity
            .as_ref()
            .map_or(0, |(_, permits)| permits.available_permits())
    }

    pub fn max_capacity(&self) -> usize {
        self.chan.capacity.as_ref().map_or(0, |(n, _)| *n)
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        self.chan.close_receiver();
    }
}

impl<T> std::fmt::Debug for Receiver<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Receiver").finish_non_exhaustive()
    }
}

pub struct UnboundedSender<T> {
    chan: Arc<Chan<T>>,
}

impl<T> UnboundedSender<T> {
    pub fn send(&self, value: T) -> Result<(), SendError<T>> {
        self.chan.push(value).map_err(SendError)
    }

    pub fn is_closed(&self) -> bool {
        self.chan.is_closed()
    }

    pub fn same_channel(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.chan, &other.chan)
    }
}

impl<T> Clone for UnboundedSender<T> {
    fn clone(&self) -> Self {
        self.chan.add_sender();
        Self {
            chan: self.chan.clone(),
        }
    }
}

impl<T> Drop for UnboundedSender<T> {
    fn drop(&mut self) {
        self.chan.drop_sender();
    }
}

impl<T> std::fmt::Debug for UnboundedSender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnboundedSender").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct UnboundedReceiver<T> {
    inner: Receiver<T>,
}

impl<T> UnboundedReceiver<T> {
    pub async fn recv(&mut self) -> Option<T> {
        self.inner.recv().await
    }

    pub fn poll_recv(&mut self, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.inner.poll_recv(cx)
    }

    pub fn try_recv(&mut self) -> Result<T, TryRecvError> {
        self.inner.try_recv()
    }

    pub fn blocking_recv(&mut self) -> Option<T> {
        self.inner.blocking_recv()
    }

    pub fn close(&mut self) {
        self.inner.close();
    }

    pub fn is_closed(&self) -> bool {
        self.inner.is_closed()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }
}
