use crate::error::error_from_handle;
use crate::ffi;
use crate::types::{FromSql, FromSqlError, ToSql, ToSqlOutput, Type, ValueRef};
use crate::{Connection, Error, Result};
use std::ffi::{CStr, CString, c_int, c_void};
use std::fmt;
use std::ptr::NonNull;

/// A prepared statement. It borrows its connection and is finalized when dropped.
pub struct Statement<'conn> {
    pub(crate) conn: &'conn Connection,
    pub(crate) raw: NonNull<ffi::sqlite3_stmt>,
}

impl<'conn> Statement<'conn> {
    pub(crate) fn new(conn: &'conn Connection, raw: NonNull<ffi::sqlite3_stmt>) -> Self {
        Self { conn, raw }
    }

    pub(crate) fn ptr(&self) -> *mut ffi::sqlite3_stmt {
        self.raw.as_ptr()
    }

    /// Gives up ownership of the handle without finalizing it.
    pub(crate) fn into_raw(self) -> NonNull<ffi::sqlite3_stmt> {
        let raw = self.raw;
        std::mem::forget(self);
        raw
    }

    pub(crate) fn raw_step(&self) -> c_int {
        // SAFETY: `raw` is a live statement owned by self, whose connection outlives it.
        unsafe { ffi::sqlite3_step(self.ptr()) }
    }

    pub(crate) fn raw_reset(&self) -> c_int {
        // SAFETY: as in raw_step.
        unsafe { ffi::sqlite3_reset(self.ptr()) }
    }

    fn decode(&self, code: c_int) -> Error {
        // SAFETY: the connection handle is open for as long as this statement borrows it.
        unsafe { error_from_handle(self.conn.handle(), code) }
    }

    pub(crate) fn decode_result(&self, code: c_int) -> Result<()> {
        if code == ffi::SQLITE_OK {
            Ok(())
        } else {
            Err(self.decode(code))
        }
    }

    pub(crate) fn step(&self) -> Result<bool> {
        match self.raw_step() {
            ffi::SQLITE_ROW => Ok(true),
            ffi::SQLITE_DONE => Ok(false),
            code => Err(self.decode(code)),
        }
    }

    pub(crate) fn reset(&self) -> Result<()> {
        match self.raw_reset() {
            ffi::SQLITE_OK => Ok(()),
            code => Err(self.decode(code)),
        }
    }

    /// Runs a statement that returns no rows and reports how many rows it changed.
    pub fn execute<P: Params>(&mut self, params: P) -> Result<usize> {
        params.__bind_in(self)?;
        self.execute_with_bound_parameters()
    }

    /// Runs an INSERT that must change exactly one row and returns its rowid.
    pub fn insert<P: Params>(&mut self, params: P) -> Result<i64> {
        let changes = self.execute(params)?;
        match changes {
            1 => Ok(self.conn.last_insert_rowid()),
            _ => Err(Error::StatementChangedRows(changes)),
        }
    }

    pub fn query<P: Params>(&mut self, params: P) -> Result<Rows<'_>> {
        params.__bind_in(self)?;
        Ok(Rows::new(self))
    }

    pub fn query_map<T, P, F>(&mut self, params: P, f: F) -> Result<MappedRows<'_, F>>
    where
        P: Params,
        F: FnMut(&Row<'_>) -> Result<T>,
    {
        self.query(params).map(|rows| rows.mapped(f))
    }

    pub fn query_and_then<T, E, P, F>(&mut self, params: P, f: F) -> Result<AndThenRows<'_, F>>
    where
        P: Params,
        E: From<Error>,
        F: FnMut(&Row<'_>) -> std::result::Result<T, E>,
    {
        self.query(params).map(|rows| rows.and_then(f))
    }

    pub fn exists<P: Params>(&mut self, params: P) -> Result<bool> {
        let mut rows = self.query(params)?;
        let exists = rows.next()?.is_some();
        Ok(exists)
    }

    /// The first row through `f`; `QueryReturnedNoRows` when there is none. Later rows are ignored.
    pub fn query_row<T, P, F>(&mut self, params: P, f: F) -> Result<T>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> Result<T>,
    {
        let mut rows = self.query(params)?;
        rows.get_expected_row().and_then(f)
    }

    pub fn query_one<T, P, F>(&mut self, params: P, f: F) -> Result<T>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> Result<T>,
    {
        let mut rows = self.query(params)?;
        let row = rows.get_expected_row().and_then(f)?;
        if rows.next()?.is_some() {
            return Err(Error::QueryReturnedMoreThanOneRow);
        }
        Ok(row)
    }

    pub fn finalize(self) -> Result<()> {
        let conn = self.conn;
        let raw = self.into_raw();
        // SAFETY: we own `raw` (into_raw released it from self) and finalize it exactly once.
        let rc = unsafe { ffi::sqlite3_finalize(raw.as_ptr()) };
        if rc == ffi::SQLITE_OK {
            Ok(())
        } else {
            // SAFETY: the connection is open while `conn` is borrowed.
            Err(unsafe { error_from_handle(conn.handle(), rc) })
        }
    }

    pub fn column_count(&self) -> usize {
        // SAFETY: as in raw_step.
        unsafe { ffi::sqlite3_column_count(self.ptr()) as usize }
    }

    fn column_name_cstr(&self, col: usize) -> Option<&CStr> {
        if col >= self.column_count() {
            return None;
        }
        // SAFETY: col is in range; SQLite returns a NUL-terminated name owned by the statement that stays valid
        // until the statement is finalized or re-prepared, which needs `&mut self` or a step we do not take while
        // the borrow lives.
        let name = unsafe { ffi::sqlite3_column_name(self.ptr(), col as c_int) };
        assert!(!name.is_null(), "Null pointer from sqlite3_column_name: Out of memory?");
        // SAFETY: non-null and NUL-terminated, per above.
        Some(unsafe { CStr::from_ptr(name) })
    }

    pub fn column_name(&self, col: usize) -> Result<&str> {
        self.column_name_cstr(col)
            .ok_or(Error::InvalidColumnIndex(col))
            .map(|name| name.to_str().expect("Invalid UTF-8 sequence in column name"))
    }

    pub(crate) fn column_name_unwrap(&self, col: usize) -> &str {
        self.column_name(col).expect("Column out of bounds")
    }

    pub fn column_names(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        (0..self.column_count()).map(|i| self.column_name_unwrap(i))
    }

    pub fn column_index(&self, name: &str) -> Result<usize> {
        let bytes = name.as_bytes();
        for i in 0..self.column_count() {
            if self
                .column_name_cstr(i)
                .is_some_and(|n| bytes.eq_ignore_ascii_case(n.to_bytes()))
            {
                return Ok(i);
            }
        }
        Err(Error::InvalidColumnName(String::from(name)))
    }

    pub fn parameter_count(&self) -> usize {
        // SAFETY: as in raw_step.
        unsafe { ffi::sqlite3_bind_parameter_count(self.ptr()) as usize }
    }

    pub fn parameter_index(&self, name: &str) -> Result<Option<usize>> {
        let name = CString::new(name)?;
        // SAFETY: as in raw_step; `name` is NUL-terminated and outlives the call.
        let index = unsafe { ffi::sqlite3_bind_parameter_index(self.ptr(), name.as_ptr()) };
        Ok(usize::try_from(index).ok().filter(|&i| i != 0))
    }

    pub fn raw_bind_parameter<T: ToSql>(&mut self, one_based_index: usize, param: T) -> Result<()> {
        self.bind_parameter(&param, one_based_index)
    }

    pub fn clear_bindings(&mut self) {
        // SAFETY: as in raw_step. Always returns SQLITE_OK.
        unsafe { ffi::sqlite3_clear_bindings(self.ptr()) };
    }

    pub(crate) fn bind_parameter<P: ?Sized + ToSql>(&self, param: &P, index: usize) -> Result<()> {
        let value = param.to_sql()?;
        self.bind_value(&value, index)
    }

    #[inline(never)]
    fn bind_value(&self, value: &ToSqlOutput<'_>, index: usize) -> Result<()> {
        let stmt = self.ptr();
        let index = index as c_int;
        let value = match value {
            ToSqlOutput::Borrowed(v) => *v,
            ToSqlOutput::Owned(v) => ValueRef::from(v),
        };
        // SAFETY: `stmt` is live (see raw_step). Text and blob data are bound SQLITE_TRANSIENT, so SQLite copies
        // them before returning and keeps no pointer into `value`; a zero-length text binds SQLite's static "".
        let rc = unsafe {
            match value {
                ValueRef::Null => ffi::sqlite3_bind_null(stmt, index),
                ValueRef::Integer(i) => ffi::sqlite3_bind_int64(stmt, index, i),
                ValueRef::Real(r) => ffi::sqlite3_bind_double(stmt, index, r),
                ValueRef::Text(s) => {
                    let (ptr, destructor) = if s.is_empty() {
                        (c"".as_ptr(), ffi::SQLITE_STATIC)
                    } else {
                        (s.as_ptr().cast(), ffi::SQLITE_TRANSIENT)
                    };
                    ffi::sqlite3_bind_text64(stmt, index, ptr, s.len() as u64, destructor, ffi::SQLITE_UTF8)
                }
                ValueRef::Blob([]) => ffi::sqlite3_bind_zeroblob64(stmt, index, 0),
                ValueRef::Blob(b) => ffi::sqlite3_bind_blob64(
                    stmt,
                    index,
                    b.as_ptr().cast::<c_void>(),
                    b.len() as u64,
                    ffi::SQLITE_TRANSIENT,
                ),
            }
        };
        self.decode_result(rc)
    }

    pub(crate) fn bind_parameters<P>(&mut self, params: P) -> Result<()>
    where
        P: IntoIterator,
        P::Item: ToSql,
    {
        let expected = self.parameter_count();
        let mut index = 0;
        for p in params {
            index += 1;
            if index > expected {
                break;
            }
            self.bind_parameter(&p, index)?;
        }
        if index == expected {
            Ok(())
        } else {
            Err(Error::InvalidParameterCount(index, expected))
        }
    }

    pub(crate) fn ensure_parameter_count(&self, n: usize) -> Result<()> {
        let count = self.parameter_count();
        if count == n {
            Ok(())
        } else {
            Err(Error::InvalidParameterCount(n, count))
        }
    }

    pub(crate) fn bind_parameters_named<T: ToSql>(&mut self, params: &[(&str, T)]) -> Result<()> {
        for (name, value) in params {
            let index = self
                .parameter_index(name)?
                .ok_or_else(|| Error::InvalidParameterName((*name).to_string()))?;
            self.bind_parameter(value, index)?;
        }
        Ok(())
    }

    pub(crate) fn execute_with_bound_parameters(&mut self) -> Result<usize> {
        let r = self.raw_step();
        let rr = self.raw_reset();
        match r {
            ffi::SQLITE_DONE => match rr {
                ffi::SQLITE_OK => Ok(self.conn.changes() as usize),
                _ => Err(self.decode(rr)),
            },
            ffi::SQLITE_ROW => Err(Error::ExecuteReturnedResults),
            _ => Err(self.decode(r)),
        }
    }

    pub(crate) fn value_ref(&self, col: usize) -> ValueRef<'_> {
        let raw = self.ptr();
        let col = col as c_int;
        // SAFETY: `raw` is live and positioned on a row (Row values exist only between a step that returned
        // SQLITE_ROW and the next step/reset, both of which need the Rows that hands out the Row). The text and
        // blob pointers stay valid until then, and the slice borrows `self`, so it cannot outlive that window.
        // Text is fetched before its length, as SQLite requires.
        unsafe {
            match ffi::sqlite3_column_type(raw, col) {
                ffi::SQLITE_NULL => ValueRef::Null,
                ffi::SQLITE_INTEGER => ValueRef::Integer(ffi::sqlite3_column_int64(raw, col)),
                ffi::SQLITE_FLOAT => ValueRef::Real(ffi::sqlite3_column_double(raw, col)),
                ffi::SQLITE_TEXT => {
                    let text = ffi::sqlite3_column_text(raw, col);
                    let len = ffi::sqlite3_column_bytes(raw, col);
                    assert!(!text.is_null(), "unexpected SQLITE_TEXT column type with NULL data");
                    ValueRef::Text(std::slice::from_raw_parts(text, len as usize))
                }
                ffi::SQLITE_BLOB => {
                    let blob = ffi::sqlite3_column_blob(raw, col);
                    let len = ffi::sqlite3_column_bytes(raw, col);
                    assert!(len >= 0, "unexpected negative return from sqlite3_column_bytes");
                    if len > 0 {
                        assert!(!blob.is_null(), "unexpected SQLITE_BLOB column type with NULL data");
                        ValueRef::Blob(std::slice::from_raw_parts(blob.cast::<u8>(), len as usize))
                    } else {
                        ValueRef::Blob(&[])
                    }
                }
                _ => unreachable!("sqlite3_column_type returned invalid value"),
            }
        }
    }
}

impl fmt::Debug for Statement<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Statement")
            .field("conn", self.conn)
            .field("stmt", &self.raw)
            .finish()
    }
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        // SAFETY: self owns the live handle and nothing uses it after drop.
        unsafe { ffi::sqlite3_finalize(self.ptr()) };
    }
}

mod sealed {
    pub trait Sealed {}
}
use sealed::Sealed;

/// Parameter lists a statement can bind: `[]`, `()`, tuples, arrays, `params!`, `named_params!` and
/// [`params_from_iter`].
pub trait Params: Sealed {
    #[doc(hidden)]
    fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()>;
}

impl Sealed for [&(dyn ToSql + Send + Sync); 0] {}
impl Params for [&(dyn ToSql + Send + Sync); 0] {
    #[inline]
    fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
        stmt.ensure_parameter_count(0)
    }
}

impl Sealed for &[&dyn ToSql] {}
impl Params for &[&dyn ToSql] {
    #[inline]
    fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
        stmt.bind_parameters(self)
    }
}

impl<T: ToSql> Sealed for &[(&str, T)] {}
impl<T: ToSql> Params for &[(&str, T)] {
    #[inline]
    fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
        stmt.bind_parameters_named(self)
    }
}

impl Sealed for () {}
impl Params for () {
    #[inline]
    fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
        stmt.ensure_parameter_count(0)
    }
}

macro_rules! tuple_params {
    ($count:literal : $(($field:tt $ftype:ident)),+) => {
        impl<$($ftype: ToSql),+> Sealed for ($($ftype,)+) {}
        impl<$($ftype: ToSql),+> Params for ($($ftype,)+) {
            fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
                stmt.ensure_parameter_count($count)?;
                $(stmt.bind_parameter(&self.$field, $field + 1)?;)+
                Ok(())
            }
        }
    };
}
tuple_params!(1: (0 A));
tuple_params!(2: (0 A), (1 B));
tuple_params!(3: (0 A), (1 B), (2 C));
tuple_params!(4: (0 A), (1 B), (2 C), (3 D));
tuple_params!(5: (0 A), (1 B), (2 C), (3 D), (4 E));
tuple_params!(6: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F));
tuple_params!(7: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G));
tuple_params!(8: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H));
tuple_params!(9: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H), (8 I));
tuple_params!(10: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H), (8 I), (9 J));
tuple_params!(11: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H), (8 I), (9 J), (10 K));
tuple_params!(12: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H), (8 I), (9 J), (10 K), (11 L));
tuple_params!(13: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H), (8 I), (9 J), (10 K), (11 L), (12 M));
tuple_params!(14: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H), (8 I), (9 J), (10 K), (11 L), (12 M), (13 N));
tuple_params!(15: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H), (8 I), (9 J), (10 K), (11 L), (12 M), (13 N), (14 O));
tuple_params!(16: (0 A), (1 B), (2 C), (3 D), (4 E), (5 F), (6 G), (7 H), (8 I), (9 J), (10 K), (11 L), (12 M), (13 N), (14 O), (15 P));

macro_rules! array_params {
    ($($n:literal)+) => {$(
        impl<T: ToSql + ?Sized> Sealed for &[&T; $n] {}
        impl<T: ToSql + ?Sized> Params for &[&T; $n] {
            fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
                stmt.bind_parameters(self)
            }
        }
        impl<T: ToSql + ?Sized> Sealed for &[(&str, &T); $n] {}
        impl<T: ToSql + ?Sized> Params for &[(&str, &T); $n] {
            fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
                stmt.bind_parameters_named(self)
            }
        }
        impl<T: ToSql> Sealed for [T; $n] {}
        impl<T: ToSql> Params for [T; $n] {
            #[inline]
            fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
                stmt.bind_parameters(&self)
            }
        }
    )+};
}
array_params!(1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32);

/// Parameters taken from any iterator of [`ToSql`] values, bound in order.
#[derive(Clone, Debug)]
pub struct ParamsFromIter<I>(I);

pub fn params_from_iter<I>(iter: I) -> ParamsFromIter<I>
where
    I: IntoIterator,
    I::Item: ToSql,
{
    ParamsFromIter(iter)
}

impl<I> Sealed for ParamsFromIter<I>
where
    I: IntoIterator,
    I::Item: ToSql,
{
}

impl<I> Params for ParamsFromIter<I>
where
    I: IntoIterator,
    I::Item: ToSql,
{
    #[inline]
    fn __bind_in(self, stmt: &mut Statement<'_>) -> Result<()> {
        stmt.bind_parameters(self.0)
    }
}

/// The rows of a running query. Dropping it resets the statement.
#[must_use = "Rows is lazy and will do nothing unless consumed"]
pub struct Rows<'stmt> {
    stmt: Option<&'stmt Statement<'stmt>>,
    row: Option<Row<'stmt>>,
}

impl<'stmt> Rows<'stmt> {
    pub(crate) fn new(stmt: &'stmt Statement<'stmt>) -> Self {
        Rows {
            stmt: Some(stmt),
            row: None,
        }
    }

    fn reset(&mut self) -> Result<()> {
        if let Some(stmt) = self.stmt.take() {
            stmt.reset()
        } else {
            Ok(())
        }
    }

    fn advance(&mut self) -> Result<()> {
        let Some(stmt) = self.stmt else {
            self.row = None;
            return Ok(());
        };
        match stmt.step() {
            Ok(true) => {
                self.row = Some(Row {
                    stmt,
                    columns: stmt.column_count(),
                });
                Ok(())
            }
            Ok(false) => {
                let r = self.reset();
                self.row = None;
                r
            }
            Err(e) => {
                let _ = self.reset();
                self.row = None;
                Err(e)
            }
        }
    }

    #[expect(
        clippy::should_implement_trait,
        reason = "a lending iterator: each row borrows the Rows"
    )]
    pub fn next(&mut self) -> Result<Option<&Row<'stmt>>> {
        self.advance()?;
        Ok(self.row.as_ref())
    }

    pub fn mapped<F, B>(self, f: F) -> MappedRows<'stmt, F>
    where
        F: FnMut(&Row<'_>) -> Result<B>,
    {
        MappedRows { rows: self, map: f }
    }

    pub fn and_then<F, T, E>(self, f: F) -> AndThenRows<'stmt, F>
    where
        F: FnMut(&Row<'_>) -> std::result::Result<T, E>,
    {
        AndThenRows { rows: self, map: f }
    }

    #[must_use]
    pub fn as_ref(&self) -> Option<&Statement<'stmt>> {
        self.stmt
    }

    pub(crate) fn get_expected_row(&mut self) -> Result<&Row<'stmt>> {
        match self.next()? {
            Some(row) => Ok(row),
            None => Err(Error::QueryReturnedNoRows),
        }
    }
}

impl Drop for Rows<'_> {
    fn drop(&mut self) {
        let _ = self.reset();
    }
}

#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct MappedRows<'stmt, F> {
    rows: Rows<'stmt>,
    map: F,
}

impl<T, F> Iterator for MappedRows<'_, F>
where
    F: FnMut(&Row<'_>) -> Result<T>,
{
    type Item = Result<T>;

    fn next(&mut self) -> Option<Result<T>> {
        let map = &mut self.map;
        self.rows.next().transpose().map(|row| row.and_then(map))
    }
}

#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct AndThenRows<'stmt, F> {
    rows: Rows<'stmt>,
    map: F,
}

impl<T, E, F> Iterator for AndThenRows<'_, F>
where
    E: From<Error>,
    F: FnMut(&Row<'_>) -> std::result::Result<T, E>,
{
    type Item = std::result::Result<T, E>;

    fn next(&mut self) -> Option<Self::Item> {
        let map = &mut self.map;
        self.rows
            .next()
            .transpose()
            .map(|row| row.map_err(E::from).and_then(map))
    }
}

/// The current row of a query.
pub struct Row<'stmt> {
    pub(crate) stmt: &'stmt Statement<'stmt>,
    pub(crate) columns: usize,
}

impl Row<'_> {
    /// Column `idx` (an index or a case-insensitive name) as `T`.
    pub fn get<I: RowIndex, T: FromSql>(&self, idx: I) -> Result<T> {
        let idx = idx.idx(self)?;
        let value = self.stmt.value_ref(idx);
        T::column_result(value).map_err(|err| self.conversion_error(idx, value.data_type(), err))
    }

    #[cold]
    #[inline(never)]
    fn conversion_error(&self, idx: usize, data_type: Type, err: FromSqlError) -> Error {
        match err {
            FromSqlError::InvalidType => {
                Error::InvalidColumnType(idx, self.stmt.column_name_unwrap(idx).into(), data_type)
            }
            FromSqlError::OutOfRange(i) => Error::IntegralValueOutOfRange(idx, i),
            FromSqlError::Utf8Error(err) => Error::Utf8Error(idx, err),
            FromSqlError::Other(err) => Error::FromSqlConversionFailure(idx, data_type, err),
            err @ FromSqlError::InvalidBlobSize { .. } => {
                Error::FromSqlConversionFailure(idx, data_type, Box::new(err))
            }
        }
    }

    #[track_caller]
    pub fn get_unwrap<I: RowIndex, T: FromSql>(&self, idx: I) -> T {
        self.get(idx).unwrap()
    }

    pub fn get_ref<I: RowIndex>(&self, idx: I) -> Result<ValueRef<'_>> {
        let idx = idx.idx(self)?;
        Ok(self.stmt.value_ref(idx))
    }

    #[track_caller]
    pub fn get_ref_unwrap<I: RowIndex>(&self, idx: I) -> ValueRef<'_> {
        self.get_ref(idx).unwrap()
    }
}

impl<'stmt> AsRef<Statement<'stmt>> for Row<'stmt> {
    fn as_ref(&self) -> &Statement<'stmt> {
        self.stmt
    }
}

impl fmt::Debug for Row<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut map = f.debug_map();
        for c in 0..self.columns {
            let value = self.stmt.value_ref(c);
            map.key(&self.stmt.column_name_unwrap(c));
            match value {
                ValueRef::Null => map.value(&(value.data_type(), ())),
                ValueRef::Integer(i) => map.value(&(value.data_type(), i)),
                ValueRef::Real(r) => map.value(&(value.data_type(), r)),
                ValueRef::Text(s) => map.value(&(value.data_type(), String::from_utf8_lossy(s))),
                ValueRef::Blob(b) => map.value(&(value.data_type(), b.len())),
            };
        }
        map.finish()
    }
}

mod index_sealed {
    pub trait Sealed {}
    impl Sealed for usize {}
    impl Sealed for &str {}
}

/// A column index or name.
pub trait RowIndex: index_sealed::Sealed + Copy {
    #[doc(hidden)]
    fn idx(&self, row: &Row<'_>) -> Result<usize>;
}

impl RowIndex for usize {
    #[inline]
    fn idx(&self, row: &Row<'_>) -> Result<usize> {
        if *self >= row.columns {
            Err(Error::InvalidColumnIndex(*self))
        } else {
            Ok(*self)
        }
    }
}

impl RowIndex for &str {
    #[inline]
    fn idx(&self, row: &Row<'_>) -> Result<usize> {
        row.stmt.column_index(self)
    }
}
