use crate::ffi;
use crate::statement::Statement;
use std::cell::{Cell, RefCell};
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

/// Fingerprint, SQL text and the statement prepared from it.
type Entry = (u64, Box<str>, NonNull<ffi::sqlite3_stmt>);

/// Prepared statements kept for reuse, most recently returned last. Lookups compare fingerprints, then bytes, newest
/// first: a few dozen entries at most, so a linear scan beats a hash map and never allocates on a hit.
pub(crate) struct StatementCache {
    entries: RefCell<Vec<Entry>>,
    capacity: Cell<usize>,
}

impl StatementCache {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            entries: RefCell::new(Vec::new()),
            capacity: Cell::new(capacity),
        }
    }

    pub(crate) fn take(&self, hash: u64, key: &str) -> Option<(Box<str>, NonNull<ffi::sqlite3_stmt>)> {
        let mut entries = self.entries.borrow_mut();
        let at = entries.iter().rposition(|(h, k, _)| *h == hash && **k == *key)?;
        let (_, key, stmt) = entries.remove(at);
        Some((key, stmt))
    }

    /// Keeps a reset statement for reuse; finalizes it, or the least recently used one, when over capacity.
    pub(crate) fn put(&self, hash: u64, key: Box<str>, stmt: NonNull<ffi::sqlite3_stmt>) {
        // SAFETY: the caller hands over a live, reset statement it no longer uses. Clearing drops the copies of
        // bound text and blobs so a cached statement holds no parameter memory.
        unsafe { ffi::sqlite3_clear_bindings(stmt.as_ptr()) };
        let capacity = self.capacity.get();
        if capacity == 0 {
            finalize(stmt);
            return;
        }
        let mut entries = self.entries.borrow_mut();
        if let Some(at) = entries.iter().position(|(h, k, _)| *h == hash && *k == key) {
            finalize(entries.remove(at).2);
        }
        while entries.len() >= capacity {
            finalize(entries.remove(0).2);
        }
        entries.push((hash, key, stmt));
    }

    pub(crate) fn set_capacity(&self, capacity: usize) {
        self.capacity.set(capacity);
        let mut entries = self.entries.borrow_mut();
        while entries.len() > capacity {
            finalize(entries.remove(0).2);
        }
    }

    #[cfg(test)]
    pub(crate) fn keys(&self) -> Vec<String> {
        self.entries.borrow().iter().map(|(_, k, _)| k.to_string()).collect()
    }

    pub(crate) fn flush(&self) {
        for (_, _, stmt) in self.entries.borrow_mut().drain(..) {
            finalize(stmt);
        }
    }
}

/// A 64-bit fingerprint of SQL text, sixteen bytes per step folded through a 128-bit multiply (wyhash's
/// mixing). Equal fingerprints are always confirmed by comparing the text.
pub(crate) fn fingerprint(sql: &str) -> u64 {
    const P: [u64; 3] = [0xa076_1d64_78bd_642f, 0xe703_7ed1_a0b4_28db, 0x8ebc_6af0_9c88_c6e3];
    fn fold(a: u64, b: u64) -> u64 {
        let product = u128::from(a) * u128::from(b);
        product as u64 ^ (product >> 64) as u64
    }
    let word = |b: &[u8]| u64::from_le_bytes(b.try_into().expect("eight bytes"));
    let (blocks, rest) = sql.as_bytes().as_chunks::<16>();
    let mut hash = sql.len() as u64 ^ P[0];
    for block in blocks {
        hash = fold(word(&block[..8]) ^ P[1], word(&block[8..]) ^ hash);
    }
    let mut tail = [0u8; 16];
    tail[..rest.len()].copy_from_slice(rest);
    hash = fold(word(&tail[..8]) ^ P[1], word(&tail[8..]) ^ hash);
    fold(hash ^ P[2], sql.len() as u64 ^ P[0])
}

fn finalize(stmt: NonNull<ffi::sqlite3_stmt>) {
    // SAFETY: cache entries own their statements; each is finalized exactly once, here, after leaving the cache.
    unsafe { ffi::sqlite3_finalize(stmt.as_ptr()) };
}

/// A statement from [`crate::Connection::prepare_cached`]; it goes back to the cache when dropped.
pub struct CachedStatement<'conn> {
    stmt: Option<Statement<'conn>>,
    key: Option<Box<str>>,
    hash: u64,
    cache: &'conn StatementCache,
}

impl<'conn> CachedStatement<'conn> {
    pub(crate) fn new(stmt: Statement<'conn>, hash: u64, key: Box<str>, cache: &'conn StatementCache) -> Self {
        Self {
            stmt: Some(stmt),
            key: Some(key),
            hash,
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
            self.cache.put(self.hash, key, stmt.into_raw());
        }
    }
}
