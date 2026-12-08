use crate::ffi;
use crate::statement::Statement;
use std::cell::{Cell, RefCell};
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

/// Prepared statements kept for reuse, most recently returned last. Lookups compare lengths, then bytes, newest
/// first: a few dozen entries at most, so this beats hashing the SQL text and never allocates on a hit.
pub(crate) struct StatementCache {
    entries: RefCell<Vec<(Box<str>, NonNull<ffi::sqlite3_stmt>)>>,
    capacity: Cell<usize>,
}

impl StatementCache {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            entries: RefCell::new(Vec::new()),
            capacity: Cell::new(capacity),
        }
    }

    pub(crate) fn take(&self, key: &str) -> Option<(Box<str>, NonNull<ffi::sqlite3_stmt>)> {
        let mut entries = self.entries.borrow_mut();
        let at = entries.iter().rposition(|(k, _)| k.len() == key.len() && **k == *key)?;
        Some(entries.remove(at))
    }

    /// Keeps a reset statement for reuse; finalizes it, or the least recently used one, when over capacity.
    pub(crate) fn put(&self, key: Box<str>, stmt: NonNull<ffi::sqlite3_stmt>) {
        // SAFETY: the caller hands over a live, reset statement it no longer uses. Clearing drops the copies of
        // bound text and blobs so a cached statement holds no parameter memory.
        unsafe { ffi::sqlite3_clear_bindings(stmt.as_ptr()) };
        let capacity = self.capacity.get();
        if capacity == 0 {
            finalize(stmt);
            return;
        }
        let mut entries = self.entries.borrow_mut();
        if let Some(at) = entries.iter().position(|(k, _)| *k == key) {
            finalize(entries.remove(at).1);
        }
        while entries.len() >= capacity {
            finalize(entries.remove(0).1);
        }
        entries.push((key, stmt));
    }

    pub(crate) fn set_capacity(&self, capacity: usize) {
        self.capacity.set(capacity);
        let mut entries = self.entries.borrow_mut();
        while entries.len() > capacity {
            finalize(entries.remove(0).1);
        }
    }

    #[cfg(test)]
    pub(crate) fn keys(&self) -> Vec<String> {
        self.entries.borrow().iter().map(|(k, _)| k.to_string()).collect()
    }

    pub(crate) fn flush(&self) {
        for (_, stmt) in self.entries.borrow_mut().drain(..) {
            finalize(stmt);
        }
    }
}

fn finalize(stmt: NonNull<ffi::sqlite3_stmt>) {
    // SAFETY: cache entries own their statements; each is finalized exactly once, here, after leaving the cache.
    unsafe { ffi::sqlite3_finalize(stmt.as_ptr()) };
}

/// A statement from [`crate::Connection::prepare_cached`]; it goes back to the cache when dropped.
pub struct CachedStatement<'conn> {
    stmt: Option<Statement<'conn>>,
    key: Option<Box<str>>,
    cache: &'conn StatementCache,
}

impl<'conn> CachedStatement<'conn> {
    pub(crate) fn new(stmt: Statement<'conn>, key: Box<str>, cache: &'conn StatementCache) -> Self {
        Self {
            stmt: Some(stmt),
            key: Some(key),
            cache,
        }
    }

    /// Finalizes the statement instead of caching it.
    pub fn discard(mut self) {
        self.stmt = None;
    }
}

impl<'conn> Deref for CachedStatement<'conn> {
    type Target = Statement<'conn>;

    fn deref(&self) -> &Statement<'conn> {
        self.stmt.as_ref().expect("held until drop")
    }
}

impl DerefMut for CachedStatement<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.stmt.as_mut().expect("held until drop")
    }
}

impl Drop for CachedStatement<'_> {
    fn drop(&mut self) {
        if let (Some(stmt), Some(key)) = (self.stmt.take(), self.key.take()) {
            self.cache.put(key, stmt.into_raw());
        }
    }
}
