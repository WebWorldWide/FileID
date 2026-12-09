//! FileID's SQLite binding: the bundled SQLite 3.54.1 amalgamation (`sqlite3/`, compiled by `build.rs` with the
//! options rusqlite's `bundled` feature used) behind an API shaped like the subset of rusqlite 0.43 FileID used,
//! with the same results, errors and messages.
//!
//! Two things are faster than rusqlite by design:
//! - [`Connection::execute`] and [`Connection::query_row`] reuse prepared statements for SELECT, INSERT, UPDATE,
//!   DELETE, REPLACE, WITH and VALUES text instead of preparing on every call, from the second time the same text
//!   runs (the first run prepares, runs and finalizes exactly as rusqlite did). When a reused statement fails with
//!   `SQLITE_ERROR` or cannot bind, the SQL is prepared afresh and a failure there is reported instead, so the caller
//!   sees exactly the error a fresh prepare gives (SQLite re-prepares a statement whose schema changed, but reports
//!   that failure without the offset a fresh prepare carries). Everything else (PRAGMA, DDL, transaction control)
//!   is prepared every time, because some of it acts while being prepared.
//! - [`Connection::prepare_cached`] finds a statement without hashing or allocating.
//!
//! All `unsafe` is FFI into SQLite; each block states the invariant it relies on.

mod cache;
mod error;
pub mod ffi;
mod statement;
pub mod types;

pub use cache::CachedStatement;
use cache::fingerprint;
pub use error::{Error, Result};
pub use ffi::ErrorCode;
pub use statement::{
    AndThenRows, MappedRows, Params, ParamsFromIter, Row, RowIndex, Rows, Statement, params_from_iter,
};
pub use types::ToSql;

use cache::StatementCache;
use error::{error_from_handle, error_from_sqlite_code, error_with_offset};
use std::cell::{Cell, OnceCell};
use std::ffi::{CStr, CString, c_char, c_int, c_uint};
use std::fmt;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// A parameter list, bound by position: `params![a, b]`.
#[macro_export]
macro_rules! params {
    () => {
        &[] as &[&dyn $crate::ToSql]
    };
    ($($param:expr),+ $(,)?) => {
        &[$(&$param as &dyn $crate::ToSql),+] as &[&dyn $crate::ToSql]
    };
}

/// A parameter list, bound by name: `named_params! {":a": a}`.
#[macro_export]
macro_rules! named_params {
    () => {
        &[] as &[(&str, &dyn $crate::ToSql)]
    };
    ($($param_name:literal: $param_val:expr),+ $(,)?) => {
        &[$(($param_name, &$param_val as &dyn $crate::ToSql)),+] as &[(&str, &dyn $crate::ToSql)]
    };
}

/// `QueryReturnedNoRows` as `Ok(None)`.
pub trait OptionalExtension<T> {
    fn optional(self) -> Result<Option<T>>;
}

impl<T> OptionalExtension<T> for Result<T> {
    fn optional(self) -> Result<Option<T>> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

pub const MAIN_DB: &CStr = c"main";

const STATEMENT_CACHE_DEFAULT_CAPACITY: usize = 16;
const IMPLICIT_CACHE_CAPACITY: usize = 16;
/// Slots of a direct-mapped set of recently run cacheable SQL fingerprints; text is kept prepared from its second
/// run on.
const SEEN_CAPACITY: usize = 64;
/// Longer SQL, or a statement with more parameters, is generated text (IN lists) that seldom repeats, so it is
/// prepared per call rather than allowed to fill the cache with large statements.
const IMPLICIT_MAX_SQL: usize = 4096;
const IMPLICIT_MAX_PARAMETERS: usize = 64;

/// Flags for [`Connection::open_with_flags`], with SQLite's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpenFlags(c_int);

impl OpenFlags {
    pub const SQLITE_OPEN_READ_ONLY: Self = Self(ffi::SQLITE_OPEN_READONLY);
    pub const SQLITE_OPEN_READ_WRITE: Self = Self(ffi::SQLITE_OPEN_READWRITE);
    pub const SQLITE_OPEN_CREATE: Self = Self(ffi::SQLITE_OPEN_CREATE);
    pub const SQLITE_OPEN_URI: Self = Self(ffi::SQLITE_OPEN_URI);
    pub const SQLITE_OPEN_MEMORY: Self = Self(ffi::SQLITE_OPEN_MEMORY);
    pub const SQLITE_OPEN_NO_MUTEX: Self = Self(ffi::SQLITE_OPEN_NOMUTEX);
    pub const SQLITE_OPEN_FULL_MUTEX: Self = Self(ffi::SQLITE_OPEN_FULLMUTEX);
    pub const SQLITE_OPEN_SHARED_CACHE: Self = Self(ffi::SQLITE_OPEN_SHAREDCACHE);
    pub const SQLITE_OPEN_PRIVATE_CACHE: Self = Self(ffi::SQLITE_OPEN_PRIVATECACHE);
    pub const SQLITE_OPEN_NOFOLLOW: Self = Self(ffi::SQLITE_OPEN_NOFOLLOW);
    pub const SQLITE_OPEN_EXRESCODE: Self = Self(ffi::SQLITE_OPEN_EXRESCODE);

    #[must_use]
    pub const fn bits(self) -> c_int {
        self.0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl Default for OpenFlags {
    /// Read-write, create, no mutex, URI filenames: rusqlite's default.
    fn default() -> Self {
        Self::SQLITE_OPEN_READ_WRITE | Self::SQLITE_OPEN_CREATE | Self::SQLITE_OPEN_NO_MUTEX | Self::SQLITE_OPEN_URI
    }
}

impl std::ops::BitOr for OpenFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for OpenFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// The connection handle as the interrupt handle sees it: null once the connection is closed.
struct SharedHandle(*mut ffi::sqlite3);

// SAFETY: the pointer is only read under the Mutex in InterruptHandle::interrupt, and only passed to
// sqlite3_interrupt, which SQLite documents as safe to call from any thread while the connection is open; the
// connection nulls it under the same Mutex before closing.
unsafe impl Send for SharedHandle {}

/// Interrupts whatever the connection is running, from any thread.
#[derive(Clone)]
pub struct InterruptHandle {
    db: Arc<Mutex<SharedHandle>>,
}

impl InterruptHandle {
    pub fn interrupt(&self) {
        let db = self.db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !db.0.is_null() {
            // SAFETY: non-null means the connection is still open (it nulls this under the lock before closing).
            unsafe { ffi::sqlite3_interrupt(db.0) };
        }
    }
}

const BEGIN: usize = 0;
const COMMIT: usize = 1;
const ROLLBACK: usize = 2;
const FIXED_SQL: [&CStr; 3] = [c"BEGIN DEFERRED", c"COMMIT", c"ROLLBACK"];

/// A database connection. It may move between threads but is used by one at a time (it is not `Sync`).
pub struct Connection {
    db: NonNull<ffi::sqlite3>,
    interrupt: OnceCell<Arc<Mutex<SharedHandle>>>,
    cache: StatementCache,
    implicit: StatementCache,
    seen: [Cell<u32>; SEEN_CAPACITY],
    fixed: [Cell<*mut ffi::sqlite3_stmt>; 3],
    closed: Cell<bool>,
}

// SAFETY: SQLite is built with SQLITE_THREADSAFE=1, so a connection opened in multi-thread (NO_MUTEX) or
// serialized mode may be used from any thread as long as no two threads use it at once. Connection is not Sync
// (its caches are RefCell/Cell), and statements borrow it, so all use of the handle and its statements happens on
// whichever single thread currently owns the Connection.
unsafe impl Send for Connection {}

fn ensure_safe_sqlite_threading_mode() -> Result<()> {
    static SAFE: OnceLock<bool> = OnceLock::new();
    let safe = *SAFE.get_or_init(|| {
        const SQLITE_SINGLETHREADED_MUTEX_MAGIC: usize = 8;
        // SAFETY: both calls are thread-safe and take no pointers from us; a mutex allocated here is freed at once.
        unsafe {
            if ffi::sqlite3_threadsafe() == 0 {
                return false;
            }
            let mutex = ffi::sqlite3_mutex_alloc(0);
            let single = mutex as usize == SQLITE_SINGLETHREADED_MUTEX_MAGIC;
            ffi::sqlite3_mutex_free(mutex);
            !single
        }
    });
    if safe {
        Ok(())
    } else {
        Err(Error::SqliteSingleThreadedMode)
    }
}

fn path_to_cstring(p: &Path) -> Result<CString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Ok(CString::new(p.as_os_str().as_bytes())?)
    }
    #[cfg(not(unix))]
    {
        let s = p.to_str().ok_or_else(|| Error::InvalidPath(p.to_owned()))?;
        Ok(CString::new(s)?)
    }
}

/// Only statements that act when stepped may be reused by `execute`/`query_row`; PRAGMAs, DDL and the rest are
/// prepared per call as rusqlite did, because some of them take effect while being prepared.
fn implicit_cacheable(sql: &str) -> bool {
    if sql.len() > IMPLICIT_MAX_SQL {
        return false;
    }
    let bytes = sql.as_bytes();
    let mut i = 0;
    while bytes.get(i).is_some_and(|b| !b.is_ascii_alphabetic()) {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else if bytes[i..].starts_with(b"--") {
            i += bytes[i..].iter().position(|&b| b == b'\n').unwrap_or(bytes.len() - i);
        } else if bytes[i..].starts_with(b"/*") {
            match sql[i + 2..].find("*/") {
                Some(end) => i += end + 4,
                None => return false,
            }
        } else {
            return false;
        }
    }
    let rest = &bytes[i..];
    // Lowercasing by setting bit 5 is exact for comparing against letters.
    let keyword: &[u8] = match rest.first().map(|b| b | 0x20) {
        Some(b's') => b"select",
        Some(b'i') => b"insert",
        Some(b'u') => b"update",
        Some(b'd') => b"delete",
        Some(b'r') => b"replace",
        Some(b'w') => b"with",
        Some(b'v') => b"values",
        _ => return false,
    };
    rest.len() >= keyword.len()
        && rest.iter().zip(keyword).all(|(b, k)| b | 0x20 == *k)
        && !rest.get(keyword.len()).is_some_and(u8::is_ascii_alphabetic)
}

/// A statement borrowed from the implicit cache (or prepared to join it); returned, reset, when dropped.
struct Implicit<'c, 's> {
    conn: &'c Connection,
    sql: &'s str,
    hash: u64,
    key: Option<Box<str>>,
    stmt: Option<Statement<'c>>,
    cached: bool,
}

impl<'c> Implicit<'c, '_> {
    fn stmt(&self) -> &Statement<'c> {
        self.stmt.as_ref().expect("held until drop")
    }

    fn stmt_mut(&mut self) -> &mut Statement<'c> {
        self.stmt.as_mut().expect("held until drop")
    }

    /// A reused statement may no longer match the schema; what a fresh prepare reports wins, as it would have
    /// without the cache.
    fn bind_failed(&mut self, error: Error) -> Error {
        if self.cached
            && let Err(fresh) = self.conn.prepare_with_flags(self.sql, ffi::SQLITE_PREPARE_PERSISTENT)
        {
            self.stmt = None;
            return fresh;
        }
        error
    }

    /// The first step's result code. A reused statement that fails with `SQLITE_ERROR` may have failed to
    /// re-prepare against a changed schema; then the error a fresh prepare reports wins, as it would have without the
    /// cache. Otherwise the error came from running it, which a fresh statement would hit the same way, so it is
    /// returned without running the statement again.
    fn first_step(&mut self) -> Result<c_int> {
        let r = self.stmt().raw_step();
        if !self.cached || r & 0xff != ffi::SQLITE_ERROR {
            return Ok(r);
        }
        let original = self.stmt().decode_result(r).unwrap_err();
        self.stmt().raw_reset();
        match self.conn.prepare_with_flags(self.sql, ffi::SQLITE_PREPARE_PERSISTENT) {
            Ok(fresh) => {
                self.stmt = Some(fresh);
                Err(original)
            }
            Err(e) => {
                self.stmt = None;
                Err(e)
            }
        }
    }
}

/// A statement positioned on the row `query_row` hands to its closure.
enum Held<'c, 's> {
    Implicit(Implicit<'c, 's>),
    Fresh(Statement<'c>),
}

impl<'c> Held<'c, '_> {
    fn stmt(&self) -> &Statement<'c> {
        match self {
            Held::Implicit(implicit) => implicit.stmt(),
            Held::Fresh(stmt) => stmt,
        }
    }
}

impl Drop for Implicit<'_, '_> {
    fn drop(&mut self) {
        let Some(stmt) = self.stmt.take() else { return };
        if stmt.parameter_count() > IMPLICIT_MAX_PARAMETERS {
            return;
        }
        stmt.raw_reset();
        let key = self.key.take().unwrap_or_else(|| self.sql.into());
        self.conn.implicit.put(self.hash, key, stmt.into_raw());
    }
}

impl Connection {
    /// Opens (creating if needed) a database read-write, with URI filenames and a 5 s busy timeout.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        Self::open_with_flags(path, OpenFlags::default())
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::open_with_flags(":memory:", OpenFlags::default())
    }

    pub fn open_with_flags<P: AsRef<Path>>(path: P, flags: OpenFlags) -> Result<Self> {
        let c_path = path_to_cstring(path.as_ref())?;
        ensure_safe_sqlite_threading_mode()?;
        let flags = flags | OpenFlags::SQLITE_OPEN_EXRESCODE;
        let mut db: *mut ffi::sqlite3 = ptr::null_mut();
        // SAFETY: c_path is NUL-terminated and outlives the call; `db` receives a handle (possibly non-null even on
        // failure, which is then closed below); a null VFS name selects the default VFS.
        let r = unsafe { ffi::sqlite3_open_v2(c_path.as_ptr(), &raw mut db, flags.bits(), ptr::null()) };
        if r != ffi::SQLITE_OK {
            let e = if db.is_null() {
                error_from_sqlite_code(r, Some(c_path.to_string_lossy().into_owned()))
            } else {
                // SAFETY: db is the handle sqlite3_open_v2 returned; it is read for its message, then closed once.
                unsafe {
                    let mut e = error_from_handle(db, r);
                    if let Error::SqliteFailure(
                        ffi::Error {
                            code: ffi::ErrorCode::CannotOpen,
                            ..
                        },
                        Some(msg),
                    ) = &e
                    {
                        e = error_from_sqlite_code(r, Some(format!("{msg}: {}", c_path.to_string_lossy())));
                    }
                    ffi::sqlite3_close(db);
                    e
                }
            };
            return Err(e);
        }
        // SAFETY: open succeeded, so db is an open handle; on failure it is closed once and not used again.
        unsafe {
            let r = ffi::sqlite3_busy_timeout(db, 5000);
            if r != ffi::SQLITE_OK {
                let e = error_from_handle(db, r);
                ffi::sqlite3_close(db);
                return Err(e);
            }
        }
        Ok(Self {
            db: NonNull::new(db).expect("sqlite3_open_v2 returned SQLITE_OK without a handle"),
            interrupt: OnceCell::new(),
            cache: StatementCache::new(STATEMENT_CACHE_DEFAULT_CAPACITY),
            implicit: StatementCache::new(IMPLICIT_CACHE_CAPACITY),
            seen: [const { Cell::new(0) }; SEEN_CAPACITY],
            fixed: [const { Cell::new(ptr::null_mut()) }; 3],
            closed: Cell::new(false),
        })
    }

    pub(crate) fn handle(&self) -> *mut ffi::sqlite3 {
        self.db.as_ptr()
    }

    fn decode_result(&self, code: c_int) -> Result<()> {
        if code == ffi::SQLITE_OK {
            Ok(())
        } else {
            // SAFETY: the handle is open for the life of self.
            Err(unsafe { error_from_handle(self.handle(), code) })
        }
    }

    /// One statement from the front of `sql`, and the byte offset of whatever follows it (0 when nothing does).
    fn prepare_raw(&self, sql: &str, flags: c_uint) -> Result<(Option<NonNull<ffi::sqlite3_stmt>>, usize)> {
        let Ok(len) = c_int::try_from(sql.len()) else {
            return Err(error_from_sqlite_code(ffi::SQLITE_TOOBIG, None));
        };
        let c_sql = sql.as_ptr().cast::<c_char>();
        let mut stmt: *mut ffi::sqlite3_stmt = ptr::null_mut();
        let mut tail: *const c_char = ptr::null();
        // SAFETY: the handle is open; c_sql points at `len` readable bytes (SQLite reads no further when given a
        // length); stmt and tail receive a new statement and a pointer into c_sql.
        let r = unsafe { ffi::sqlite3_prepare_v3(self.handle(), c_sql, len, flags, &raw mut stmt, &raw mut tail) };
        if r != ffi::SQLITE_OK {
            // SAFETY: the handle is open.
            return Err(unsafe { error_with_offset(self.handle(), r, sql) });
        }
        let tail = if tail.is_null() {
            0
        } else {
            let n = (tail as isize) - (c_sql as isize);
            if n <= 0 || n >= len as isize { 0 } else { n as usize }
        };
        Ok((NonNull::new(stmt), tail))
    }

    fn prepare_with_flags(&self, sql: &str, flags: c_uint) -> Result<Statement<'_>> {
        let (stmt, tail) = self.prepare_raw(sql, flags)?;
        let Some(stmt) = stmt else {
            return Err(Error::Empty);
        };
        let stmt = Statement::new(self, stmt);
        if tail == 0 {
            return Ok(stmt);
        }
        let rest = &sql[tail..];
        // Whitespace alone prepares to nothing; anything else is prepared to tell a comment from a second statement.
        if rest.bytes().all(|b| b.is_ascii_whitespace()) {
            return Ok(stmt);
        }
        match self.prepare(rest) {
            Err(Error::Empty) => Ok(stmt),
            Ok(_) => Err(Error::MultipleStatement),
            Err(e) => Err(e),
        }
    }

    /// Prepares exactly one statement; trailing whitespace and comments are allowed, a second statement is not.
    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
        self.prepare_with_flags(sql, 0)
    }

    /// Like [`Connection::prepare`], but keeps the statement for the next call with the same (trimmed) SQL.
    pub fn prepare_cached(&self, sql: &str) -> Result<CachedStatement<'_>> {
        let trimmed = sql.trim();
        let hash = fingerprint(trimmed);
        if let Some((key, raw)) = self.cache.take(hash, trimmed) {
            return Ok(CachedStatement::new(Statement::new(self, raw), hash, key, &self.cache));
        }
        let stmt = self.prepare_with_flags(trimmed, ffi::SQLITE_PREPARE_PERSISTENT)?;
        Ok(CachedStatement::new(stmt, hash, trimmed.into(), &self.cache))
    }

    pub fn set_prepared_statement_cache_capacity(&self, capacity: usize) {
        self.cache.set_capacity(capacity);
    }

    pub fn flush_prepared_statement_cache(&self) {
        self.cache.flush();
    }

    /// Runs every statement in `sql` in turn, ignoring any rows they return; stops at the first error.
    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        let mut sql = sql;
        while !sql.is_empty() {
            let (stmt, tail) = self.prepare_raw(sql, 0)?;
            if let Some(stmt) = stmt {
                Statement::new(self, stmt).step()?;
            }
            if tail == 0 || tail >= sql.len() {
                break;
            }
            sql = &sql[tail..];
        }
        Ok(())
    }

    /// The kept statement for `sql`, or a new one to keep when the text ran recently. `None` the first time:
    /// such SQL is prepared, run and finalized exactly as rusqlite did, so one-off statements (migrations,
    /// generated SQL) never pay for caching.
    fn checkout<'s>(&self, sql: &'s str) -> Result<Option<Implicit<'_, 's>>> {
        // Only cacheable text is ever kept, so a hit needs no classification, and text is classified only once it
        // repeats.
        let hash = fingerprint(sql);
        if let Some((key, raw)) = self.implicit.take(hash, sql) {
            let stmt = Some(Statement::new(self, raw));
            return Ok(Some(Implicit {
                conn: self,
                sql,
                hash,
                key: Some(key),
                stmt,
                cached: true,
            }));
        }
        if !self.seen_before(hash) || !implicit_cacheable(sql) {
            return Ok(None);
        }
        let stmt = self.prepare_with_flags(sql, ffi::SQLITE_PREPARE_PERSISTENT)?;
        Ok(Some(Implicit {
            conn: self,
            sql,
            hash,
            key: None,
            stmt: Some(stmt),
            cached: false,
        }))
    }

    /// Whether SQL with this fingerprint ran recently; records it if not.
    fn seen_before(&self, hash: u64) -> bool {
        let slot = &self.seen[(hash as usize) % SEEN_CAPACITY];
        let tag = (hash >> 32) as u32;
        slot.replace(tag) == tag
    }

    /// Runs one statement that returns no rows and reports how many rows it changed.
    pub fn execute<P: Params>(&self, sql: &str, params: P) -> Result<usize> {
        let mut params = Some(params);
        self.execute_dyn(sql, &mut |stmt| params.take().map_or(Ok(()), |p| p.__bind_in(stmt)))
    }

    // The generic entry points only wrap their parameters; the work lives here once instead of being copied into
    // every call site's instantiation.
    #[inline(never)]
    fn execute_dyn(&self, sql: &str, bind: &mut dyn FnMut(&mut Statement<'_>) -> Result<()>) -> Result<usize> {
        let Some(mut implicit) = self.checkout(sql)? else {
            let mut stmt = self.prepare(sql)?;
            bind(&mut stmt)?;
            return stmt.execute_with_bound_parameters();
        };
        if let Err(e) = bind(implicit.stmt_mut()) {
            return Err(implicit.bind_failed(e));
        }
        let r = implicit.first_step()?;
        let stmt = implicit.stmt();
        let rr = stmt.raw_reset();
        match r {
            ffi::SQLITE_DONE => match rr {
                ffi::SQLITE_OK => Ok(self.changes() as usize),
                _ => Err(stmt.decode_result(rr).unwrap_err()),
            },
            ffi::SQLITE_ROW => Err(Error::ExecuteReturnedResults),
            _ => Err(stmt.decode_result(r).unwrap_err()),
        }
    }

    /// The first row of a query through `f`; `QueryReturnedNoRows` when there is none.
    pub fn query_row<T, P, F>(&self, sql: &str, params: P, f: F) -> Result<T>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> Result<T>,
    {
        let mut params = Some(params);
        let held = self.first_row(sql, &mut |stmt| params.take().map_or(Ok(()), |p| p.__bind_in(stmt)))?;
        let stmt = held.stmt();
        f(&Row {
            stmt,
            columns: stmt.column_count(),
        })
    }

    /// The statement for `sql`, bound and stepped onto its first row.
    #[inline(never)]
    fn first_row<'s>(
        &self,
        sql: &'s str,
        bind: &mut dyn FnMut(&mut Statement<'_>) -> Result<()>,
    ) -> Result<Held<'_, 's>> {
        let (held, r) = if let Some(mut implicit) = self.checkout(sql)? {
            if let Err(e) = bind(implicit.stmt_mut()) {
                return Err(implicit.bind_failed(e));
            }
            let r = implicit.first_step()?;
            (Held::Implicit(implicit), r)
        } else {
            let mut stmt = self.prepare(sql)?;
            bind(&mut stmt)?;
            let r = stmt.raw_step();
            (Held::Fresh(stmt), r)
        };
        let stmt = held.stmt();
        match r {
            ffi::SQLITE_ROW => Ok(held),
            ffi::SQLITE_DONE => {
                stmt.reset()?;
                Err(Error::QueryReturnedNoRows)
            }
            code => {
                let e = stmt.decode_result(code).unwrap_err();
                stmt.raw_reset();
                Err(e)
            }
        }
    }

    fn run_fixed(&self, which: usize) -> Result<()> {
        let mut stmt = self.fixed[which].get();
        if stmt.is_null() {
            let sql = FIXED_SQL[which].to_str().expect("ASCII");
            let (raw, _) = self.prepare_raw(sql, ffi::SQLITE_PREPARE_PERSISTENT)?;
            stmt = raw.expect("transaction control prepares to a statement").as_ptr();
            self.fixed[which].set(stmt);
        }
        // SAFETY: `stmt` is a live statement owned by this connection (finalized only in close_handle).
        let r = unsafe { ffi::sqlite3_step(stmt) };
        let result = if r == ffi::SQLITE_ROW || r == ffi::SQLITE_DONE {
            Ok(())
        } else {
            self.decode_result(r)
        };
        // SAFETY: as above.
        unsafe { ffi::sqlite3_reset(stmt) };
        result
    }

    pub fn last_insert_rowid(&self) -> i64 {
        // SAFETY: the handle is open for the life of self.
        unsafe { ffi::sqlite3_last_insert_rowid(self.handle()) }
    }

    pub fn changes(&self) -> u64 {
        // SAFETY: the handle is open for the life of self.
        unsafe { ffi::sqlite3_changes64(self.handle()) as u64 }
    }

    pub fn is_autocommit(&self) -> bool {
        // SAFETY: the handle is open for the life of self.
        unsafe { ffi::sqlite3_get_autocommit(self.handle()) != 0 }
    }

    pub fn busy_timeout(&self, timeout: Duration) -> Result<()> {
        let ms: c_int = timeout
            .as_secs()
            .checked_mul(1000)
            .and_then(|t| t.checked_add(timeout.subsec_millis().into()))
            .and_then(|t| t.try_into().ok())
            .expect("too big");
        // SAFETY: the handle is open for the life of self.
        self.decode_result(unsafe { ffi::sqlite3_busy_timeout(self.handle(), ms) })
    }

    pub fn is_readonly(&self, db_name: &CStr) -> Result<bool> {
        // SAFETY: the handle is open; db_name is NUL-terminated and outlives the call.
        match unsafe { ffi::sqlite3_db_readonly(self.handle(), db_name.as_ptr()) } {
            0 => Ok(false),
            1 => Ok(true),
            -1 => Err(error_from_sqlite_code(
                ffi::SQLITE_MISUSE,
                Some(format!("{db_name:?} is not the name of a database")),
            )),
            r => Err(error_from_sqlite_code(r, Some("Unexpected result".to_owned()))),
        }
    }

    /// The main database's file name: `Some("")` for an in-memory or temporary database.
    pub fn path(&self) -> Option<&str> {
        // SAFETY: the handle is open; SQLite returns null or a NUL-terminated name it keeps while the database is
        // attached, which is as long as self lives, and the &str borrows self.
        unsafe {
            let name = ffi::sqlite3_db_filename(self.handle(), MAIN_DB.as_ptr());
            if name.is_null() {
                None
            } else {
                CStr::from_ptr(name).to_str().ok()
            }
        }
    }

    pub fn get_interrupt_handle(&self) -> InterruptHandle {
        let db = self
            .interrupt
            .get_or_init(|| Arc::new(Mutex::new(SharedHandle(self.handle()))));
        InterruptHandle { db: Arc::clone(db) }
    }

    pub fn transaction(&mut self) -> Result<Transaction<'_>> {
        Transaction::new_unchecked(self)
    }

    pub fn unchecked_transaction(&self) -> Result<Transaction<'_>> {
        Transaction::new_unchecked(self)
    }

    pub fn savepoint(&mut self) -> Result<Savepoint<'_>> {
        Savepoint::new_(self)
    }

    fn release_statements(&self) {
        self.cache.flush();
        self.implicit.flush();
        for slot in &self.fixed {
            let stmt = slot.replace(ptr::null_mut());
            if !stmt.is_null() {
                // SAFETY: the slot owned this statement; it was just taken out, so it is finalized exactly once.
                unsafe { ffi::sqlite3_finalize(stmt) };
            }
        }
    }

    /// Finalizes every kept statement and closes the handle.
    fn close_handle(&self) -> Result<()> {
        self.release_statements();
        let shared = self
            .interrupt
            .get()
            .map(|db| db.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        // SAFETY: the handle is open and every statement this binding made is finalized (cached ones above, borrowed
        // ones cannot outlive self); the interrupt handle, if any, is held locked until it is nulled.
        let r = unsafe { ffi::sqlite3_close(self.handle()) };
        let result = self.decode_result_after_close(r);
        if result.is_ok() {
            self.closed.set(true);
            if let Some(mut shared) = shared {
                shared.0 = ptr::null_mut();
            }
        }
        result
    }

    fn decode_result_after_close(&self, code: c_int) -> Result<()> {
        if code == ffi::SQLITE_OK {
            Ok(())
        } else {
            // SAFETY: a failed close leaves the handle open.
            Err(unsafe { error_from_handle(self.handle(), code) })
        }
    }

    /// Closes the connection, handing it back with the error if SQLite refuses.
    #[expect(
        clippy::result_large_err,
        reason = "rusqlite's signature: the caller gets the connection back"
    )]
    pub fn close(self) -> std::result::Result<(), (Self, Error)> {
        match self.close_handle() {
            Ok(()) => Ok(()),
            Err(e) => Err((self, e)),
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if !self.closed.get() {
            let _ = self.close_handle();
        }
    }
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection").field("path", &self.path()).finish()
    }
}

/// A transaction: rolled back when dropped unless committed.
#[derive(Debug)]
pub struct Transaction<'conn> {
    conn: &'conn Connection,
}

impl<'conn> Transaction<'conn> {
    fn new_unchecked(conn: &'conn Connection) -> Result<Self> {
        conn.run_fixed(BEGIN).map(|()| Transaction { conn })
    }

    pub fn savepoint(&mut self) -> Result<Savepoint<'_>> {
        Savepoint::new_(self.conn)
    }

    pub fn commit(self) -> Result<()> {
        self.conn.run_fixed(COMMIT)
    }

    pub fn rollback(self) -> Result<()> {
        self.conn.run_fixed(ROLLBACK)
    }

    /// Rolls back, unless the transaction already ended.
    pub fn finish(self) -> Result<()> {
        self.finish_()
    }

    fn finish_(&self) -> Result<()> {
        if self.conn.is_autocommit() {
            return Ok(());
        }
        self.conn.run_fixed(ROLLBACK)
    }
}

impl std::ops::Deref for Transaction<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        let _ = self.finish_();
    }
}

/// A savepoint inside a transaction: rolled back (and released) when dropped unless committed.
#[derive(Debug)]
pub struct Savepoint<'conn> {
    conn: &'conn Connection,
    committed: bool,
}

impl<'conn> Savepoint<'conn> {
    fn new_(conn: &'conn Connection) -> Result<Self> {
        conn.execute_batch("SAVEPOINT _fileid_sp")
            .map(|()| Savepoint { conn, committed: false })
    }

    pub fn savepoint(&mut self) -> Result<Savepoint<'_>> {
        Savepoint::new_(self.conn)
    }

    pub fn commit(mut self) -> Result<()> {
        self.commit_()
    }

    fn commit_(&mut self) -> Result<()> {
        self.conn.execute_batch("RELEASE _fileid_sp")?;
        self.committed = true;
        Ok(())
    }

    /// Undoes everything since the savepoint, which stays open.
    pub fn rollback(&mut self) -> Result<()> {
        self.conn.execute_batch("ROLLBACK TO _fileid_sp")
    }

    pub fn finish(mut self) -> Result<()> {
        self.finish_()
    }

    fn finish_(&mut self) -> Result<()> {
        if self.committed {
            return Ok(());
        }
        self.rollback().and_then(|()| self.commit_())
    }
}

impl std::ops::Deref for Savepoint<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Savepoint<'_> {
    fn drop(&mut self) {
        let _ = self.finish_();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE t(a INTEGER PRIMARY KEY, b TEXT)")
            .unwrap();
        c
    }

    #[test]
    fn prepare_cached_reuses_one_statement_per_trimmed_sql() {
        let c = conn();
        let first = c.prepare_cached("SELECT b FROM t WHERE a = ?").unwrap().ptr();
        let second = c.prepare_cached("  SELECT b FROM t WHERE a = ?\n").unwrap().ptr();
        assert_eq!(first, second);
        let other = c.prepare_cached("SELECT a FROM t").unwrap().ptr();
        assert_ne!(first, other);
        assert_eq!(c.cache.keys().len(), 2);
    }

    #[test]
    fn prepare_cached_evicts_least_recently_used() {
        let c = conn();
        c.set_prepared_statement_cache_capacity(2);
        let a = c.prepare_cached("SELECT 1").unwrap().ptr();
        drop(c.prepare_cached("SELECT 2").unwrap());
        drop(c.prepare_cached("SELECT 1").unwrap());
        drop(c.prepare_cached("SELECT 3").unwrap());
        let keys: Vec<String> = c.cache.keys();
        assert_eq!(keys, ["SELECT 1", "SELECT 3"]);
        assert_eq!(c.prepare_cached("SELECT 1").unwrap().ptr(), a);
        c.set_prepared_statement_cache_capacity(0);
        drop(c.prepare_cached("SELECT 1").unwrap());
        assert!(c.cache.keys().is_empty());
    }

    #[test]
    fn checked_out_statement_is_not_shared() {
        let c = conn();
        let held = c.prepare_cached("SELECT 1").unwrap();
        let again = c.prepare_cached("SELECT 1").unwrap();
        assert_ne!(held.ptr(), again.ptr());
        drop(held);
        drop(again);
        assert_eq!(c.cache.keys().len(), 1);
    }

    #[test]
    fn execute_and_query_row_reuse_dml_but_not_pragmas_or_ddl() {
        let c = conn();
        for i in 0..5 {
            c.execute("INSERT INTO t(b) VALUES (?1)", [format!("v{i}")]).unwrap();
            let n: i64 = c
                .query_row("SELECT count(*) FROM t WHERE a <= ?1", [i + 1], |r| r.get(0))
                .unwrap();
            assert_eq!(n, i + 1);
        }
        c.execute("PRAGMA user_version = 3", []).unwrap();
        let _: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        c.execute("CREATE TABLE u(x)", []).unwrap();
        let keys: Vec<String> = c.implicit.keys();
        assert_eq!(
            keys,
            ["INSERT INTO t(b) VALUES (?1)", "SELECT count(*) FROM t WHERE a <= ?1"]
        );
    }

    #[test]
    fn statements_are_kept_from_their_second_run() {
        let c = conn();
        c.execute("INSERT INTO t(b) VALUES ('once')", []).unwrap();
        let _: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
        assert!(c.implicit.keys().is_empty());
        let _: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(c.implicit.keys(), ["SELECT count(*) FROM t"]);
        c.execute("PRAGMA user_version = 1", []).unwrap();
        c.execute("PRAGMA user_version = 1", []).unwrap();
        assert_eq!(
            c.implicit.keys(),
            ["SELECT count(*) FROM t"],
            "only cacheable text is kept"
        );
    }

    #[test]
    fn implicit_cache_skips_large_statements() {
        let c = conn();
        let many = vec!["?"; IMPLICIT_MAX_PARAMETERS + 1].join(",");
        let sql = format!("SELECT count(*) FROM t WHERE a IN ({many})");
        let n: i64 = c
            .query_row(&sql, params_from_iter(0..=IMPLICIT_MAX_PARAMETERS as i64), |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        let long = format!("SELECT 1 {}", " ".repeat(IMPLICIT_MAX_SQL));
        let one: i64 = c.query_row(&long, [], |r| r.get(0)).unwrap();
        assert_eq!(one, 1);
        assert!(c.implicit.keys().is_empty());
    }

    #[test]
    fn cacheable_classifier() {
        for sql in [
            "SELECT 1",
            "  select 1",
            "-- note\nINSERT INTO t VALUES (1)",
            "/* c */ /* d */update t set b = 1",
            "WITH x AS (SELECT 1) SELECT * FROM x",
            "VALUES (1)",
            "REPLACE INTO t VALUES (1, 'x')",
            "DELETE FROM t",
        ] {
            assert!(implicit_cacheable(sql), "{sql}");
        }
        for sql in [
            "PRAGMA foreign_keys = ON",
            "CREATE TABLE x(a)",
            "BEGIN",
            "ATTACH 'x' AS y",
            "/* unterminated SELECT 1",
            "",
            "   ",
            "-- only a comment",
            "SELECTED",
            "EXPLAIN SELECT 1",
        ] {
            assert!(!implicit_cacheable(sql), "{sql}");
        }
    }

    #[test]
    fn close_finalizes_kept_statements() {
        let c = conn();
        c.execute("INSERT INTO t(b) VALUES ('x')", []).unwrap();
        drop(c.prepare_cached("SELECT b FROM t").unwrap());
        let mut tx = c.unchecked_transaction().unwrap();
        tx.savepoint().unwrap().commit().unwrap();
        tx.commit().unwrap();
        let interrupt = c.get_interrupt_handle();
        c.close().map_err(|(_, e)| e).unwrap();
        interrupt.interrupt();
    }
}
