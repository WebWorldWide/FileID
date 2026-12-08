use super::semaphore::{Acquire, Semaphore, TryAcquireError};
use crate::lock;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// A fair async mutex. The value moves into the guard while it is locked and back when the guard drops, so the lock
/// needs no unsafe code. The first lock boxes the value, so later locks move a pointer rather than the value and guards
/// stay pointer-sized.
pub struct Mutex<T> {
    gate: Semaphore,
    value: std::sync::Mutex<Slot<T>>,
}

enum Slot<T> {
    Inline(T),
    Boxed(Box<T>),
    Lent,
}

impl<T> Slot<T> {
    fn into_value(self) -> T {
        match self {
            Slot::Inline(value) => value,
            Slot::Boxed(value) => *value,
            Slot::Lent => unreachable!("fileid-rt Mutex value is present when nothing holds the lock"),
        }
    }

    fn as_mut(&mut self) -> &mut T {
        match self {
            Slot::Inline(value) => value,
            Slot::Boxed(value) => value,
            Slot::Lent => unreachable!("fileid-rt Mutex value is present when nothing holds the lock"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TryLockError(());

impl std::fmt::Display for TryLockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("operation would block")
    }
}

impl std::error::Error for TryLockError {}

impl<T> Mutex<T> {
    pub fn new(value: T) -> Self {
        Self::const_new(value)
    }

    pub const fn const_new(value: T) -> Self {
        Self {
            gate: Semaphore::const_new(1),
            value: std::sync::Mutex::new(Slot::Inline(value)),
        }
    }

    fn take(&self) -> Box<T> {
        match std::mem::replace(&mut *lock(&self.value), Slot::Lent) {
            Slot::Inline(value) => Box::new(value),
            Slot::Boxed(value) => value,
            Slot::Lent => unreachable!("fileid-rt Mutex value is present while its permit is held"),
        }
    }

    pub async fn lock(&self) -> MutexGuard<'_, T> {
        let _ = Acquire::new(&self.gate, 1).await;
        MutexGuard {
            mutex: self,
            value: Some(self.take()),
        }
    }

    pub async fn lock_owned(self: Arc<Self>) -> OwnedMutexGuard<T> {
        let _ = Acquire::new(&self.gate, 1).await;
        let value = self.take();
        OwnedMutexGuard {
            mutex: self,
            value: Some(value),
        }
    }

    pub fn try_lock(&self) -> Result<MutexGuard<'_, T>, TryLockError> {
        match self.gate.try_take(1) {
            Ok(()) => Ok(MutexGuard {
                mutex: self,
                value: Some(self.take()),
            }),
            Err(TryAcquireError::NoPermits | TryAcquireError::Closed) => Err(TryLockError(())),
        }
    }

    pub fn try_lock_owned(self: Arc<Self>) -> Result<OwnedMutexGuard<T>, TryLockError> {
        match self.gate.try_take(1) {
            Ok(()) => {
                let value = self.take();
                Ok(OwnedMutexGuard {
                    mutex: self,
                    value: Some(value),
                })
            }
            Err(_) => Err(TryLockError(())),
        }
    }

    /// Locks from synchronous code by blocking the thread. Never call it on a runtime worker.
    pub fn blocking_lock(&self) -> MutexGuard<'_, T> {
        crate::park::block_on(self.lock())
    }

    pub fn get_mut(&mut self) -> &mut T {
        self.value
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
    }

    pub fn into_inner(self) -> T {
        self.value
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .into_value()
    }

    fn put_back(&self, value: Box<T>) {
        *lock(&self.value) = Slot::Boxed(value);
        self.gate.release(1);
    }
}

impl<T: Default> Default for Mutex<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> From<T> for Mutex<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T> std::fmt::Debug for Mutex<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mutex").finish_non_exhaustive()
    }
}

pub struct MutexGuard<'a, T> {
    mutex: &'a Mutex<T>,
    value: Option<Box<T>>,
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value.as_ref().expect("guard holds the value")
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().expect("guard holds the value")
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            self.mutex.put_back(value);
        }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for MutexGuard<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

pub struct OwnedMutexGuard<T> {
    mutex: Arc<Mutex<T>>,
    value: Option<Box<T>>,
}

impl<T> OwnedMutexGuard<T> {
    pub fn mutex(&self) -> &Arc<Mutex<T>> {
        &self.mutex
    }
}

impl<T> Deref for OwnedMutexGuard<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value.as_ref().expect("guard holds the value")
    }
}

impl<T> DerefMut for OwnedMutexGuard<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().expect("guard holds the value")
    }
}

impl<T> Drop for OwnedMutexGuard<T> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            self.mutex.put_back(value);
        }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for OwnedMutexGuard<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}
