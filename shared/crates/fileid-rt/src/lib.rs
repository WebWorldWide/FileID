//! FileID's async runtime.
//!
//! A work-sharing executor (one queue, workers started on demand, a per-worker slot for the task a worker just woke),
//! a timer thread, an elastic pool for blocking work, the synchronisation primitives the engine uses, and child
//! processes, stdin and files whose I/O runs on the blocking pool. There is no reactor: FileID's only sockets are in
//! `fileid-http`, which does blocking I/O on its own threads.

extern crate self as fileid_rt;

mod blocking;
pub mod fs;
pub mod io;
#[doc(hidden)]
pub mod macros;
mod park;
pub mod process;
pub mod runtime;
pub mod sync;
pub mod task;
pub mod time;

pub use fileid_rt_macros::{main, test};
pub use task::spawn;

pub(crate) fn lock<T: ?Sized>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
