use crate::ffi;
use crate::types::{FromSqlError, Type};
use std::ffi::{CStr, NulError, c_char, c_int};
use std::fmt;
use std::path::PathBuf;
use std::str;

/// Every failure the binding reports. Variant names, payloads, `Display` and `Debug` match rusqlite 0.43, so
/// existing matches, log lines and user-facing messages are unchanged.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    SqliteFailure(ffi::Error, Option<String>),
    SqliteSingleThreadedMode,
    FromSqlConversionFailure(usize, Type, Box<dyn std::error::Error + Send + Sync + 'static>),
    IntegralValueOutOfRange(usize, i64),
    Utf8Error(usize, str::Utf8Error),
    NulError(NulError),
    InvalidParameterName(String),
    InvalidPath(PathBuf),
    ExecuteReturnedResults,
    QueryReturnedNoRows,
    QueryReturnedMoreThanOneRow,
    InvalidColumnIndex(usize),
    InvalidColumnName(String),
    InvalidColumnType(usize, String, Type),
    StatementChangedRows(usize),
    ToSqlConversionFailure(Box<dyn std::error::Error + Send + Sync + 'static>),
    Empty,
    MultipleStatement,
    InvalidParameterCount(usize, usize),
    SqlInputError {
        error: ffi::Error,
        msg: String,
        sql: String,
        offset: c_int,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

const UNKNOWN_COLUMN: usize = usize::MAX;

impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::SqliteFailure(e1, s1), Self::SqliteFailure(e2, s2)) => e1 == e2 && s1 == s2,
            (Self::SqliteSingleThreadedMode, Self::SqliteSingleThreadedMode)
            | (Self::ExecuteReturnedResults, Self::ExecuteReturnedResults)
            | (Self::QueryReturnedNoRows, Self::QueryReturnedNoRows)
            | (Self::QueryReturnedMoreThanOneRow, Self::QueryReturnedMoreThanOneRow)
            | (Self::Empty, Self::Empty)
            | (Self::MultipleStatement, Self::MultipleStatement) => true,
            (Self::IntegralValueOutOfRange(i1, n1), Self::IntegralValueOutOfRange(i2, n2)) => i1 == i2 && n1 == n2,
            (Self::Utf8Error(i1, e1), Self::Utf8Error(i2, e2)) => i1 == i2 && e1 == e2,
            (Self::NulError(e1), Self::NulError(e2)) => e1 == e2,
            (Self::InvalidParameterName(n1), Self::InvalidParameterName(n2))
            | (Self::InvalidColumnName(n1), Self::InvalidColumnName(n2)) => n1 == n2,
            (Self::InvalidPath(p1), Self::InvalidPath(p2)) => p1 == p2,
            (Self::InvalidColumnIndex(i1), Self::InvalidColumnIndex(i2))
            | (Self::StatementChangedRows(i1), Self::StatementChangedRows(i2)) => i1 == i2,
            (Self::InvalidColumnType(i1, n1, t1), Self::InvalidColumnType(i2, n2, t2)) => {
                i1 == i2 && t1 == t2 && n1 == n2
            }
            (Self::InvalidParameterCount(i1, n1), Self::InvalidParameterCount(i2, n2)) => i1 == i2 && n1 == n2,
            (
                Self::SqlInputError {
                    error: e1,
                    msg: m1,
                    sql: s1,
                    offset: o1,
                },
                Self::SqlInputError {
                    error: e2,
                    msg: m2,
                    sql: s2,
                    offset: o2,
                },
            ) => e1 == e2 && m1 == m2 && s1 == s2 && o1 == o2,
            _ => false,
        }
    }
}

impl From<str::Utf8Error> for Error {
    #[cold]
    fn from(err: str::Utf8Error) -> Self {
        Self::Utf8Error(UNKNOWN_COLUMN, err)
    }
}

impl From<NulError> for Error {
    #[cold]
    fn from(err: NulError) -> Self {
        Self::NulError(err)
    }
}

impl From<FromSqlError> for Error {
    #[cold]
    fn from(err: FromSqlError) -> Self {
        match err {
            FromSqlError::OutOfRange(val) => Self::IntegralValueOutOfRange(UNKNOWN_COLUMN, val),
            FromSqlError::InvalidBlobSize { .. } => {
                Self::FromSqlConversionFailure(UNKNOWN_COLUMN, Type::Blob, Box::new(err))
            }
            FromSqlError::Other(source) => Self::FromSqlConversionFailure(UNKNOWN_COLUMN, Type::Null, source),
            _ => Self::FromSqlConversionFailure(UNKNOWN_COLUMN, Type::Null, Box::new(err)),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SqliteFailure(err, None) => err.fmt(f),
            Self::SqliteFailure(_, Some(s)) => write!(f, "{s}"),
            Self::SqliteSingleThreadedMode => {
                write!(f, "SQLite was compiled or configured for single-threaded use only")
            }
            Self::FromSqlConversionFailure(i, t, err) => {
                if *i == UNKNOWN_COLUMN {
                    err.fmt(f)
                } else {
                    write!(f, "Conversion error from type {t} at index: {i}, {err}")
                }
            }
            Self::IntegralValueOutOfRange(col, val) => {
                if *col == UNKNOWN_COLUMN {
                    write!(f, "Integer {val} out of range")
                } else {
                    write!(f, "Integer {val} out of range at index {col}")
                }
            }
            Self::Utf8Error(col, err) => {
                if *col == UNKNOWN_COLUMN {
                    err.fmt(f)
                } else {
                    write!(f, "{err} at index {col}")
                }
            }
            Self::NulError(err) => err.fmt(f),
            Self::InvalidParameterName(name) => write!(f, "Invalid parameter name: {name}"),
            Self::InvalidPath(p) => write!(f, "Invalid path: {}", p.to_string_lossy()),
            Self::ExecuteReturnedResults => write!(f, "Execute returned results - did you mean to call query?"),
            Self::QueryReturnedNoRows => write!(f, "Query returned no rows"),
            Self::QueryReturnedMoreThanOneRow => write!(f, "Query returned more than one row"),
            Self::InvalidColumnIndex(i) => write!(f, "Invalid column index: {i}"),
            Self::InvalidColumnName(name) => write!(f, "Invalid column name: {name}"),
            Self::InvalidColumnType(i, name, t) => write!(f, "Invalid column type {t} at index: {i}, name: {name}"),
            Self::InvalidParameterCount(i1, n1) => {
                write!(f, "Wrong number of parameters passed to query. Got {i1}, needed {n1}")
            }
            Self::StatementChangedRows(i) => write!(f, "Query changed {i} rows"),
            Self::ToSqlConversionFailure(err) => err.fmt(f),
            Self::Empty => write!(f, "SQL is empty or comment only"),
            Self::MultipleStatement => write!(f, "Multiple statements provided"),
            Self::SqlInputError { msg, offset, sql, .. } => write!(f, "{msg} in {sql} at offset {offset}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SqliteFailure(err, _) | Self::SqlInputError { error: err, .. } => Some(err),
            Self::Utf8Error(_, err) => Some(err),
            Self::NulError(err) => Some(err),
            Self::FromSqlConversionFailure(_, _, err) | Self::ToSqlConversionFailure(err) => Some(&**err),
            _ => None,
        }
    }
}

impl Error {
    #[must_use]
    pub fn sqlite_error(&self) -> Option<&ffi::Error> {
        match self {
            Self::SqliteFailure(error, _) => Some(error),
            _ => None,
        }
    }

    #[must_use]
    pub fn sqlite_error_code(&self) -> Option<ffi::ErrorCode> {
        self.sqlite_error().map(|error| error.code)
    }
}

#[cold]
pub(crate) fn error_from_sqlite_code(code: c_int, message: Option<String>) -> Error {
    Error::SqliteFailure(ffi::Error::new(code), message)
}

/// # Safety
/// `ptr` is null or a NUL-terminated string that stays valid for the call.
pub(crate) unsafe fn errmsg_to_string(ptr: *const c_char) -> String {
    // SAFETY: guaranteed by the caller.
    unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
}

/// The message SQLite holds for `code`: the connection's own text when its last error is `code`, else the
/// generic text for the code.
///
/// # Safety
/// `db` is null or an open connection handle.
unsafe fn error_msg(db: *mut ffi::sqlite3, code: c_int) -> Option<String> {
    // SAFETY: db is null (not dereferenced) or open, per the caller; both calls return SQLite-owned strings
    // that stay valid until the next call on this connection, and they are copied out at once.
    unsafe {
        if db.is_null() || ffi::sqlite3_errcode(db) != code {
            let text = ffi::sqlite3_errstr(code);
            if text.is_null() {
                None
            } else {
                Some(errmsg_to_string(text))
            }
        } else {
            Some(errmsg_to_string(ffi::sqlite3_errmsg(db)))
        }
    }
}

/// # Safety
/// `db` is null or an open connection handle.
#[cold]
pub(crate) unsafe fn error_from_handle(db: *mut ffi::sqlite3, code: c_int) -> Error {
    // SAFETY: forwarded from the caller.
    error_from_sqlite_code(code, unsafe { error_msg(db, code) })
}

/// A failed prepare: plain SQL errors carry the byte offset SQLite blamed, as rusqlite reported them.
///
/// # Safety
/// `db` is null or an open connection handle.
#[cold]
pub(crate) unsafe fn error_with_offset(db: *mut ffi::sqlite3, code: c_int, sql: &str) -> Error {
    if db.is_null() {
        return error_from_sqlite_code(code, None);
    }
    let error = ffi::Error::new(code);
    // SAFETY: db is open, per the caller.
    let msg = unsafe { error_msg(db, code) };
    if error.code == ffi::ErrorCode::Unknown {
        // SAFETY: db is open, per the caller.
        let offset = unsafe { ffi::sqlite3_error_offset(db) };
        if offset >= 0 {
            return Error::SqlInputError {
                error,
                msg: msg.unwrap_or_else(|| "error".to_owned()),
                sql: sql.to_owned(),
                offset,
            };
        }
    }
    Error::SqliteFailure(error, msg)
}
