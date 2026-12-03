//! A bounded channel between worker threads and futures on the GLib main context, any number of senders and
//! receivers. The engine's `util/mpmc.rs` design: one lock guards the queue and the waiting tasks; each send wakes
//! at most one receiver and each receive at most one sender, and a waiting future that is dropped after being woken
//! passes the wake on, so cancelling a send or a receive loses nothing. Dropping the last sender or the last receiver
//! closes the channel. The `_blocking` forms park the calling thread; never call them on the main thread.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

struct State<T> {
    queue: VecDeque<T>,
    capacity: usize,
    senders: usize,
    receivers: usize,
    next_ticket: u64,
    waiting_receivers: VecDeque<(u64, Waker)>,
    waiting_senders: VecDeque<(u64, Waker)>,
}

struct Shared<T>(Mutex<State<T>>);

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn wake_first(waiting: &mut VecDeque<(u64, Waker)>) -> Option<Waker> {
    waiting.pop_front().map(|(_, waker)| waker)
}

/// Registers or refreshes the waker for `ticket`, keeping its place in the queue.
fn wait(
    waiting: &mut VecDeque<(u64, Waker)>,
    next_ticket: &mut u64,
    ticket: &mut Option<u64>,
    waker: &Waker,
) {
    if let Some(id) = *ticket
        && let Some(entry) = waiting.iter_mut().find(|(t, _)| *t == id)
    {
        entry.1.clone_from(waker);
        return;
    }
    let id = *next_ticket;
    *next_ticket += 1;
    waiting.push_back((id, waker.clone()));
    *ticket = Some(id);
}

/// Drops `ticket`'s entry. False when it was already taken, which means this future was woken.
fn forget(waiting: &mut VecDeque<(u64, Waker)>, ticket: u64) -> bool {
    match waiting.iter().position(|(t, _)| *t == ticket) {
        Some(at) => {
            waiting.remove(at);
            true
        }
        None => false,
    }
}

fn wake(woken: Option<Waker>) {
    if let Some(waker) = woken {
        waker.wake();
    }
}

pub(crate) struct Sender<T>(Arc<Shared<T>>);
pub(crate) struct Receiver<T>(Arc<Shared<T>>);

/// Every receiver is gone; the value comes back.
#[derive(PartialEq, Eq)]
pub(crate) struct SendError<T>(pub T);

impl<T> std::fmt::Debug for SendError<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SendError(..)")
    }
}

#[derive(PartialEq, Eq)]
pub(crate) enum TrySendError<T> {
    Full(T),
    Closed(T),
}

impl<T> std::fmt::Debug for TrySendError<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TrySendError::Full(_) => "Full(..)",
            TrySendError::Closed(_) => "Closed(..)",
        })
    }
}

/// Every sender is gone and the channel is empty.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RecvError;

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TryRecvError {
    Empty,
    Closed,
}

fn with_capacity<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared(Mutex::new(State {
        queue: VecDeque::with_capacity(capacity.min(64)),
        capacity,
        senders: 1,
        receivers: 1,
        next_ticket: 0,
        waiting_receivers: VecDeque::new(),
        waiting_senders: VecDeque::new(),
    })));
    (Sender(shared.clone()), Receiver(shared))
}

pub(crate) fn bounded<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    with_capacity(capacity.max(1))
}

#[cfg(test)]
pub(crate) fn unbounded<T>() -> (Sender<T>, Receiver<T>) {
    with_capacity(usize::MAX)
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        self.0.lock().senders += 1;
        Self(self.0.clone())
    }
}

impl<T> Clone for Receiver<T> {
    fn clone(&self) -> Self {
        self.0.lock().receivers += 1;
        Self(self.0.clone())
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let woken: Vec<Waker> = {
            let mut state = self.0.lock();
            state.senders -= 1;
            if state.senders > 0 {
                return;
            }
            state
                .waiting_receivers
                .drain(..)
                .map(|(_, waker)| waker)
                .collect()
        };
        woken.into_iter().for_each(Waker::wake);
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        let woken: Vec<Waker> = {
            let mut state = self.0.lock();
            state.receivers -= 1;
            if state.receivers > 0 {
                return;
            }
            state
                .waiting_senders
                .drain(..)
                .map(|(_, waker)| waker)
                .collect()
        };
        woken.into_iter().for_each(Waker::wake);
    }
}

impl<T> Sender<T> {
    pub(crate) fn send(&self, value: T) -> Send<'_, T> {
        Send {
            shared: &self.0,
            value: Some(value),
            ticket: None,
        }
    }

    pub(crate) fn send_blocking(&self, value: T) -> Result<(), SendError<T>> {
        block_on(self.send(value))
    }

    pub(crate) fn try_send(&self, value: T) -> Result<(), TrySendError<T>> {
        let woken = {
            let mut state = self.0.lock();
            if state.receivers == 0 {
                return Err(TrySendError::Closed(value));
            }
            if state.queue.len() >= state.capacity {
                return Err(TrySendError::Full(value));
            }
            state.queue.push_back(value);
            wake_first(&mut state.waiting_receivers)
        };
        wake(woken);
        Ok(())
    }

    /// Every receiver is gone.
    pub(crate) fn is_closed(&self) -> bool {
        self.0.lock().receivers == 0
    }
}

impl<T> Receiver<T> {
    pub(crate) fn recv(&self) -> Recv<'_, T> {
        Recv {
            shared: &self.0,
            ticket: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn recv_blocking(&self) -> Result<T, RecvError> {
        block_on(self.recv())
    }

    #[cfg(test)]
    pub(crate) fn try_recv(&self) -> Result<T, TryRecvError> {
        let (value, woken) = {
            let mut state = self.0.lock();
            match state.queue.pop_front() {
                Some(value) => (value, wake_first(&mut state.waiting_senders)),
                None if state.senders == 0 => return Err(TryRecvError::Closed),
                None => return Err(TryRecvError::Empty),
            }
        };
        wake(woken);
        Ok(value)
    }

    /// Every sender is gone.
    #[cfg(test)]
    pub(crate) fn is_closed(&self) -> bool {
        self.0.lock().senders == 0
    }
}

#[must_use = "futures do nothing unless awaited"]
pub(crate) struct Send<'a, T> {
    shared: &'a Shared<T>,
    value: Option<T>,
    ticket: Option<u64>,
}

impl<T> Unpin for Send<'_, T> {}

impl<T> Future for Send<'_, T> {
    type Output = Result<(), SendError<T>>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = &mut *self;
        let mut state = this.shared.lock();
        let Some(value) = this.value.take() else {
            return Poll::Ready(Ok(()));
        };
        if state.receivers == 0 {
            if let Some(ticket) = this.ticket.take() {
                forget(&mut state.waiting_senders, ticket);
            }
            return Poll::Ready(Err(SendError(value)));
        }
        if state.queue.len() < state.capacity {
            if let Some(ticket) = this.ticket.take() {
                forget(&mut state.waiting_senders, ticket);
            }
            state.queue.push_back(value);
            let woken = wake_first(&mut state.waiting_receivers);
            drop(state);
            wake(woken);
            return Poll::Ready(Ok(()));
        }
        this.value = Some(value);
        let state = &mut *state;
        wait(
            &mut state.waiting_senders,
            &mut state.next_ticket,
            &mut this.ticket,
            cx.waker(),
        );
        Poll::Pending
    }
}

impl<T> Drop for Send<'_, T> {
    fn drop(&mut self) {
        let Some(ticket) = self.ticket else { return };
        let woken = {
            let mut state = self.shared.lock();
            let was_woken = !forget(&mut state.waiting_senders, ticket);
            if was_woken && state.queue.len() < state.capacity {
                wake_first(&mut state.waiting_senders)
            } else {
                None
            }
        };
        wake(woken);
    }
}

#[must_use = "futures do nothing unless awaited"]
pub(crate) struct Recv<'a, T> {
    shared: &'a Shared<T>,
    ticket: Option<u64>,
}

impl<T> Future for Recv<'_, T> {
    type Output = Result<T, RecvError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = &mut *self;
        let mut state = this.shared.lock();
        if let Some(value) = state.queue.pop_front() {
            if let Some(ticket) = this.ticket.take() {
                forget(&mut state.waiting_receivers, ticket);
            }
            let woken = wake_first(&mut state.waiting_senders);
            drop(state);
            wake(woken);
            return Poll::Ready(Ok(value));
        }
        if state.senders == 0 {
            if let Some(ticket) = this.ticket.take() {
                forget(&mut state.waiting_receivers, ticket);
            }
            return Poll::Ready(Err(RecvError));
        }
        let state = &mut *state;
        wait(
            &mut state.waiting_receivers,
            &mut state.next_ticket,
            &mut this.ticket,
            cx.waker(),
        );
        Poll::Pending
    }
}

impl<T> Drop for Recv<'_, T> {
    fn drop(&mut self) {
        let Some(ticket) = self.ticket else { return };
        let woken = {
            let mut state = self.shared.lock();
            let was_woken = !forget(&mut state.waiting_receivers, ticket);
            if was_woken && !state.queue.is_empty() {
                wake_first(&mut state.waiting_receivers)
            } else {
                None
            }
        };
        wake(woken);
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn many_threads_on_each_side_move_every_value_exactly_once() {
        for (tx, rx) in [bounded::<u32>(3), unbounded::<u32>()] {
            let senders: Vec<_> = (0..4)
                .map(|s| {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        (0..2_500).for_each(|i| tx.send_blocking(s * 10_000 + i).unwrap())
                    })
                })
                .collect();
            drop(tx);
            let receivers: Vec<_> = (0..4)
                .map(|_| {
                    let rx = rx.clone();
                    std::thread::spawn(move || {
                        std::iter::from_fn(|| rx.recv_blocking().ok()).collect::<Vec<_>>()
                    })
                })
                .collect();
            for sender in senders {
                sender.join().unwrap();
            }
            let got: Vec<u32> = receivers
                .into_iter()
                .flat_map(|h| h.join().unwrap())
                .collect();
            assert_eq!(got.len(), 10_000);
            assert_eq!(got.iter().copied().collect::<BTreeSet<_>>().len(), 10_000);
        }
    }

    #[test]
    fn worker_threads_feed_a_future_on_the_glib_main_context() {
        let context = glib::MainContext::new();
        let (tx, rx) = bounded::<u32>(1);
        let workers: Vec<_> = (0..3)
            .map(|w| {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    (0..200).for_each(|i| tx.send_blocking(w * 1_000 + i).unwrap())
                })
            })
            .collect();
        drop(tx);
        let seen = context.block_on(async move {
            let mut seen = BTreeSet::new();
            while let Ok(value) = rx.recv().await {
                seen.insert(value);
            }
            seen
        });
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(seen.len(), 600);
    }

    #[test]
    fn try_send_reports_full_and_closed_and_try_recv_reports_empty_and_closed() {
        let (tx, rx) = bounded::<u8>(1);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(tx.try_send(1), Ok(()));
        assert_eq!(tx.try_send(2), Err(TrySendError::Full(2)));
        assert_eq!(rx.try_recv(), Ok(1));
        assert!(!tx.is_closed());
        drop(rx);
        assert!(tx.is_closed());
        assert_eq!(tx.try_send(3), Err(TrySendError::Closed(3)));
        assert_eq!(tx.send_blocking(4), Err(SendError(4)));

        let (tx, rx) = unbounded::<u32>();
        (0..10_000).for_each(|i| tx.try_send(i).unwrap());
        drop(tx);
        assert_eq!(std::iter::from_fn(|| rx.try_recv().ok()).count(), 10_000);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Closed));
        assert_eq!(rx.recv_blocking(), Err(RecvError));
    }

    #[test]
    fn values_queued_before_the_senders_close_are_still_received() {
        let (tx, rx) = bounded::<u8>(4);
        tx.send_blocking(1).unwrap();
        tx.send_blocking(2).unwrap();
        drop(tx);
        assert_eq!(rx.recv_blocking(), Ok(1));
        assert_eq!(rx.try_recv(), Ok(2));
        assert_eq!(rx.recv_blocking(), Err(RecvError));
    }

    struct Count(std::sync::atomic::AtomicUsize);
    impl std::task::Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn counting() -> (Arc<Count>, Waker) {
        let count = Arc::new(Count(std::sync::atomic::AtomicUsize::new(0)));
        (count.clone(), Waker::from(count))
    }

    fn wakes(count: &Count) -> usize {
        count.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[test]
    fn a_receiver_dropped_after_its_wake_passes_it_to_the_next() {
        let (tx, rx) = bounded::<u8>(2);
        let (first_count, first_waker) = counting();
        let (second_count, second_waker) = counting();
        let mut first = Box::pin(rx.recv());
        let mut second = Box::pin(rx.recv());
        assert!(
            first
                .as_mut()
                .poll(&mut Context::from_waker(&first_waker))
                .is_pending()
        );
        assert!(
            second
                .as_mut()
                .poll(&mut Context::from_waker(&second_waker))
                .is_pending()
        );
        tx.send_blocking(5).unwrap();
        assert_eq!(
            (wakes(&first_count), wakes(&second_count)),
            (1, 0),
            "one value wakes one receiver"
        );
        drop(first);
        assert_eq!(
            wakes(&second_count),
            1,
            "the dropped receiver's wake moves on"
        );
        assert_eq!(
            second
                .as_mut()
                .poll(&mut Context::from_waker(&second_waker)),
            Poll::Ready(Ok(5))
        );
    }

    #[test]
    fn a_sender_dropped_after_its_wake_passes_it_to_the_next() {
        let (tx, rx) = bounded::<u8>(1);
        tx.send_blocking(1).unwrap();
        let (first_count, first_waker) = counting();
        let (second_count, second_waker) = counting();
        let mut first = Box::pin(tx.send(2));
        let mut second = Box::pin(tx.send(3));
        assert!(
            first
                .as_mut()
                .poll(&mut Context::from_waker(&first_waker))
                .is_pending()
        );
        assert!(
            second
                .as_mut()
                .poll(&mut Context::from_waker(&second_waker))
                .is_pending()
        );
        assert_eq!(rx.try_recv(), Ok(1));
        assert_eq!((wakes(&first_count), wakes(&second_count)), (1, 0));
        drop(first);
        assert_eq!(wakes(&second_count), 1);
        assert_eq!(
            second
                .as_mut()
                .poll(&mut Context::from_waker(&second_waker)),
            Poll::Ready(Ok(()))
        );
        assert_eq!(rx.try_recv(), Ok(3));
    }

    #[test]
    fn closing_either_side_wakes_every_waiter_on_the_other() {
        let (tx, rx) = bounded::<u8>(1);
        let (count, waker) = counting();
        let mut waiting = Box::pin(rx.recv());
        assert!(
            waiting
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        drop(tx);
        assert_eq!(wakes(&count), 1);
        assert_eq!(
            waiting.as_mut().poll(&mut Context::from_waker(&waker)),
            Poll::Ready(Err(RecvError))
        );

        let (tx, rx) = bounded::<u8>(1);
        tx.send_blocking(1).unwrap();
        let (count, waker) = counting();
        let mut waiting = Box::pin(tx.send(2));
        assert!(
            waiting
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        drop(rx);
        assert_eq!(wakes(&count), 1);
        assert_eq!(
            waiting.as_mut().poll(&mut Context::from_waker(&waker)),
            Poll::Ready(Err(SendError(2)))
        );
    }

    #[test]
    fn a_cancelled_receive_loses_nothing() {
        let (tx, rx) = bounded::<u8>(4);
        let (_, waker) = counting();
        let mut waiting = Box::pin(rx.recv());
        assert!(
            waiting
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        drop(waiting);
        tx.send_blocking(1).unwrap();
        assert_eq!(rx.recv_blocking(), Ok(1));
    }
}
