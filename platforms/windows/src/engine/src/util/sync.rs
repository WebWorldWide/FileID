//! `std::sync` locks with the non-poisoning surface the engine was written against.
//!
//! Poison policy: a panic while a guard is held does not lock anyone else out. Every acquire here (`lock`,
//! `try_lock`, `read`, `write`, the `Condvar` waits, `into_inner`, `get_mut`) recovers the poisoned guard with
//! `PoisonError::into_inner` and hands back the data as the panicking holder left it. That is what parking_lot
//! did, and it keeps the engine serving after a caught panic (the IPC loop's panic firewall relies on it). Code
//! that cannot trust a half-written value must check its own invariant; poisoning never did that job here.
//!
//! The guards are std's, so they are `!Send` like parking_lot's and cannot be held across a Tokio `.await`.

use std::fmt;
use std::sync::{PoisonError, TryLockError};
use std::time::Duration;

pub use std::sync::{MutexGuard, RwLockReadGuard, RwLockWriteGuard};

#[derive(Default)]
pub struct Mutex<T: ?Sized>(std::sync::Mutex<T>);

impl<T> Mutex<T> {
    #[inline]
    pub const fn new(value: T) -> Self {
        Self(std::sync::Mutex::new(value))
    }

    #[inline]
    pub fn into_inner(self) -> T {
        self.0.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T: ?Sized> Mutex<T> {
    #[inline]
    pub fn lock(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` only while another guard is alive.
    #[inline]
    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        match self.0.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    #[inline]
    pub fn is_locked(&self) -> bool {
        matches!(self.0.try_lock(), Err(TryLockError::WouldBlock))
    }

    #[inline]
    pub fn get_mut(&mut self) -> &mut T {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> From<T> for Mutex<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for Mutex<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Default)]
pub struct RwLock<T: ?Sized>(std::sync::RwLock<T>);

impl<T> RwLock<T> {
    #[inline]
    pub const fn new(value: T) -> Self {
        Self(std::sync::RwLock::new(value))
    }

    #[inline]
    pub fn into_inner(self) -> T {
        self.0.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T: ?Sized> RwLock<T> {
    #[inline]
    pub fn read(&self) -> RwLockReadGuard<'_, T> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    #[inline]
    pub fn write(&self) -> RwLockWriteGuard<'_, T> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }

    #[inline]
    pub fn get_mut(&mut self) -> &mut T {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for RwLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// std's condition variable; the waits take the guard by value and return it, recovered from poisoning.
#[derive(Default, Debug)]
pub struct Condvar(std::sync::Condvar);

impl Condvar {
    #[inline]
    pub const fn new() -> Self {
        Self(std::sync::Condvar::new())
    }

    #[inline]
    pub fn wait<'a, T>(&self, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
        self.0.wait(guard).unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the guard and whether the timeout elapsed.
    #[inline]
    pub fn wait_timeout<'a, T>(&self, guard: MutexGuard<'a, T>, timeout: Duration) -> (MutexGuard<'a, T>, bool) {
        let (guard, result) = self.0.wait_timeout(guard, timeout).unwrap_or_else(PoisonError::into_inner);
        (guard, result.timed_out())
    }

    #[inline]
    pub fn notify_one(&self) {
        self.0.notify_one();
    }

    #[inline]
    pub fn notify_all(&self) {
        self.0.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_panicking_holder_does_not_lock_others_out() {
        let lock = Arc::new(Mutex::new(1));
        let held = Arc::clone(&lock);
        let _ = std::thread::spawn(move || {
            let mut guard = held.lock();
            *guard = 2;
            panic!("holder panics");
        })
        .join();
        assert_eq!(*lock.lock(), 2);
        assert_eq!(*lock.try_lock().unwrap(), 2);
        let rw = Arc::new(RwLock::new(1));
        let held = Arc::clone(&rw);
        let _ = std::thread::spawn(move || {
            *held.write() = 3;
            panic!("writer panics");
        })
        .join();
        assert_eq!(*rw.read(), 3);
        *rw.write() += 1;
        assert_eq!(Arc::try_unwrap(rw).unwrap().into_inner(), 4);
        assert_eq!(Arc::try_unwrap(lock).unwrap().into_inner(), 2);
    }

    #[test]
    fn try_lock_is_none_only_while_held() {
        let lock = Mutex::new(());
        let guard = lock.lock();
        assert!(lock.try_lock().is_none());
        assert!(lock.is_locked());
        drop(guard);
        assert!(lock.try_lock().is_some());
        assert!(!lock.is_locked());
    }

    #[test]
    fn condvar_wakes_a_waiter_and_reports_timeouts() {
        let shared = Arc::new((Mutex::new(false), Condvar::new()));
        let (lock, changed) = &*shared;
        let (guard, timed_out) = changed.wait_timeout(lock.lock(), Duration::from_millis(1));
        assert!(timed_out);
        drop(guard);
        let other = Arc::clone(&shared);
        let setter = std::thread::spawn(move || {
            *other.0.lock() = true;
            other.1.notify_all();
        });
        let mut ready = lock.lock();
        while !*ready {
            ready = changed.wait(ready);
        }
        drop(ready);
        setter.join().unwrap();
    }
}
