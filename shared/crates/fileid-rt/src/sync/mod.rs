//! Synchronisation for tasks: everything here waits by returning `Pending`, never by blocking a thread.

pub mod mpsc;
mod mutex;
mod notify;
mod once_cell;
pub mod oneshot;
mod semaphore;
pub mod watch;

pub use mutex::{Mutex, MutexGuard, OwnedMutexGuard, TryLockError};
pub use notify::{Notified, Notify};
pub use once_cell::{OnceCell, SetError};
pub use semaphore::{AcquireError, OwnedSemaphorePermit, Semaphore, SemaphorePermit, TryAcquireError};
