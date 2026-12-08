//! The engine's error type: a message or a source error under any number of context layers.
//!
//! `{}` shows the outermost layer, `{:#}` the whole chain joined with ": ", and `{:?}` the outermost layer followed by a
//! "Caused by:" list. Engine error strings travel over IPC and the apps show them, so these formats match anyhow 1.0
//! byte for byte (`error_tests.rs` holds the golden output); unlike anyhow, no backtrace is ever captured.

use std::any::{Any, TypeId};
use std::convert::Infallible;
use std::error::Error as StdError;
use std::fmt::{self, Debug, Display, Write};
use std::ptr::NonNull;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// One pointer wide, like `Box<dyn Error>` without the vtable half: the vtable lives in the allocation.
pub struct Error(NonNull<Header>);

// SAFETY: every layer is `Send + Sync`.
unsafe impl Send for Error {}
// SAFETY: as above.
unsafe impl Sync for Error {}

trait Layer: Send + Sync + 'static {
    fn error(&self) -> &(dyn StdError + Send + Sync + 'static);
    fn downcast(&self, target: TypeId) -> Option<&dyn Any>;
}

#[repr(C)]
struct Header {
    vtable: &'static VTable,
}

#[repr(C)]
struct Repr<L> {
    header: Header,
    layer: L,
}

struct VTable {
    layer: unsafe fn(NonNull<Header>) -> *const dyn Layer,
    drop: unsafe fn(NonNull<Header>),
}

impl<L: Layer> Repr<L> {
    const VTABLE: VTable = VTable { layer: Self::layer, drop: Self::drop };

    /// # Safety
    /// `header` heads a live `Repr<L>` allocated by [`Error::from_layer`].
    unsafe fn layer(header: NonNull<Header>) -> *const dyn Layer {
        let repr = header.cast::<Self>().as_ptr();
        // SAFETY: the caller guarantees `repr` is a live `Repr<L>`.
        unsafe { &raw const (*repr).layer }
    }

    /// # Safety
    /// As for [`Self::layer`], and the allocation is not used again.
    unsafe fn drop(header: NonNull<Header>) {
        // SAFETY: the allocation came from `Box::new` in `Error::from_layer` with this `L`.
        drop(unsafe { Box::from_raw(header.cast::<Self>().as_ptr()) });
    }
}

impl Drop for Error {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `from_layer` and is dropped once.
        unsafe { (self.vtable().drop)(self.0) }
    }
}

impl Error {
    #[cold]
    fn from_layer<L: Layer>(layer: L) -> Self {
        let repr = Box::new(Repr { header: Header { vtable: &Repr::<L>::VTABLE }, layer });
        Self(NonNull::from(Box::leak(repr)).cast())
    }

    fn vtable(&self) -> &'static VTable {
        // SAFETY: `self.0` heads a live `Repr` until `drop`.
        unsafe { (*self.0.as_ptr()).vtable }
    }

    fn layer(&self) -> &dyn Layer {
        // SAFETY: the vtable matches the allocation, which lives as long as `self`.
        unsafe { &*(self.vtable().layer)(self.0) }
    }

    #[cold]
    pub fn new<E: StdError + Send + Sync + 'static>(error: E) -> Self {
        Self::from_layer(Source(error))
    }

    #[cold]
    pub fn msg<M: Display + Debug + Send + Sync + 'static>(message: M) -> Self {
        Self::from_layer(Message(message))
    }

    /// A literal message stays a `&'static str`, an interpolated one becomes a `String`, so either downcasts.
    #[doc(hidden)]
    #[cold]
    pub fn from_args(args: fmt::Arguments<'_>) -> Self {
        match args.as_str() {
            Some(message) => Self::msg(message),
            None => Self::msg(fmt::format(args)),
        }
    }

    #[cold]
    pub fn context<C: Display + Send + Sync + 'static>(self, context: C) -> Self {
        Self::from_layer(Wrapped { context, error: self })
    }

    /// This error followed by each `source()` beneath it.
    pub fn chain(&self) -> Chain<'_> {
        Chain { next: Some(self.layer().error()) }
    }

    /// The source error or message of any layer, context layers included, if it has type `T`.
    pub fn downcast_ref<T: Display + Debug + Send + Sync + 'static>(&self) -> Option<&T> {
        self.layer().downcast(TypeId::of::<T>())?.downcast_ref()
    }

    pub fn is<T: Display + Debug + Send + Sync + 'static>(&self) -> bool {
        self.downcast_ref::<T>().is_some()
    }
}

impl<E: StdError + Send + Sync + 'static> From<E> for Error {
    #[cold]
    fn from(error: E) -> Self {
        Self::new(error)
    }
}

impl AsRef<dyn StdError + 'static> for Error {
    fn as_ref(&self) -> &(dyn StdError + 'static) {
        self.layer().error()
    }
}

/// For APIs that take a boxed error, such as `std::io::Error::other`: formats and chains exactly as this error does.
impl From<Error> for Box<dyn StdError + Send + Sync + 'static> {
    fn from(error: Error) -> Self {
        Box::new(Boxed(error))
    }
}

struct Boxed(Error);

impl Debug for Boxed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Debug::fmt(self.0.layer().error(), f)
    }
}

impl Display for Boxed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(self.0.layer().error(), f)
    }
}

impl StdError for Boxed {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.0.layer().error().source()
    }
}

impl std::ops::Deref for Error {
    type Target = dyn StdError + Send + Sync + 'static;

    fn deref(&self) -> &Self::Target {
        self.layer().error()
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.layer().error())?;
        if f.alternate() {
            for cause in self.chain().skip(1) {
                write!(f, ": {cause}")?;
            }
        }
        Ok(())
    }
}

impl Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let error = self.layer().error();
        if f.alternate() {
            return Debug::fmt(error, f);
        }
        write!(f, "{error}")?;
        if let Some(cause) = error.source() {
            f.write_str("\n\nCaused by:")?;
            let multiple = cause.source().is_some();
            for (n, cause) in (Chain { next: Some(cause) }).enumerate() {
                f.write_char('\n')?;
                write!(Indented { inner: f, number: multiple.then_some(n), started: false }, "{cause}")?;
            }
        }
        Ok(())
    }
}

pub struct Chain<'a> {
    next: Option<&'a (dyn StdError + 'static)>,
}

impl<'a> Iterator for Chain<'a> {
    type Item = &'a (dyn StdError + 'static);

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.next?;
        self.next = current.source();
        Some(current)
    }
}

struct Indented<'a, 'f> {
    inner: &'a mut fmt::Formatter<'f>,
    number: Option<usize>,
    started: bool,
}

impl Write for Indented<'_, '_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for (i, line) in s.split('\n').enumerate() {
            if !self.started {
                self.started = true;
                match self.number {
                    Some(number) => write!(self.inner, "{number: >5}: ")?,
                    None => self.inner.write_str("    ")?,
                }
            } else if i > 0 {
                self.inner.write_char('\n')?;
                self.inner.write_str(if self.number.is_some() { "       " } else { "    " })?;
            }
            self.inner.write_str(line)?;
        }
        Ok(())
    }
}

struct Source<E>(E);

impl<E: StdError + Send + Sync + 'static> Layer for Source<E> {
    fn error(&self) -> &(dyn StdError + Send + Sync + 'static) {
        &self.0
    }

    fn downcast(&self, target: TypeId) -> Option<&dyn Any> {
        (target == TypeId::of::<E>()).then_some(&self.0 as &dyn Any)
    }
}

struct Message<M>(M);

impl<M: Debug> Debug for Message<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Debug::fmt(&self.0, f)
    }
}

impl<M: Display> Display for Message<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.0, f)
    }
}

impl<M: Display + Debug> StdError for Message<M> {}

impl<M: Display + Debug + Send + Sync + 'static> Layer for Message<M> {
    fn error(&self) -> &(dyn StdError + Send + Sync + 'static) {
        self
    }

    fn downcast(&self, target: TypeId) -> Option<&dyn Any> {
        (target == TypeId::of::<M>()).then_some(&self.0 as &dyn Any)
    }
}

/// A message with no `Debug` of its own, as `Option::context` takes: it debug-prints as it displays.
struct DisplayMessage<M>(M);

impl<M: Display> Debug for DisplayMessage<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.0, f)
    }
}

impl<M: Display> Display for DisplayMessage<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.0, f)
    }
}

impl<M: Display> StdError for DisplayMessage<M> {}

impl<M: Display + Send + Sync + 'static> Layer for DisplayMessage<M> {
    fn error(&self) -> &(dyn StdError + Send + Sync + 'static) {
        self
    }

    fn downcast(&self, target: TypeId) -> Option<&dyn Any> {
        (target == TypeId::of::<M>()).then_some(&self.0 as &dyn Any)
    }
}

/// Context over a source error that is not yet an [`Error`].
struct Contextual<C, E> {
    context: C,
    error: E,
}

impl<C: Display, E: Debug> Debug for Contextual<C, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Error").field("context", &Quoted(&self.context)).field("source", &self.error).finish()
    }
}

impl<C: Display, E> Display for Contextual<C, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.context, f)
    }
}

impl<C: Display, E: StdError + 'static> StdError for Contextual<C, E> {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.error)
    }
}

impl<C: Display + Send + Sync + 'static, E: StdError + Send + Sync + 'static> Layer for Contextual<C, E> {
    fn error(&self) -> &(dyn StdError + Send + Sync + 'static) {
        self
    }

    fn downcast(&self, target: TypeId) -> Option<&dyn Any> {
        if target == TypeId::of::<C>() {
            Some(&self.context)
        } else if target == TypeId::of::<E>() {
            Some(&self.error)
        } else {
            None
        }
    }
}

/// Context over an [`Error`]; downcasting looks through to every layer beneath.
struct Wrapped<C> {
    context: C,
    error: Error,
}

impl<C: Display> Debug for Wrapped<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Error").field("context", &Quoted(&self.context)).field("source", &self.error).finish()
    }
}

impl<C: Display> Display for Wrapped<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.context, f)
    }
}

impl<C: Display> StdError for Wrapped<C> {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(self.error.layer().error())
    }
}

impl<C: Display + Send + Sync + 'static> Layer for Wrapped<C> {
    fn error(&self) -> &(dyn StdError + Send + Sync + 'static) {
        self
    }

    fn downcast(&self, target: TypeId) -> Option<&dyn Any> {
        if target == TypeId::of::<C>() { Some(&self.context) } else { self.error.layer().downcast(target) }
    }
}

struct Quoted<C>(C);

impl<C: Display> Debug for Quoted<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_char('"')?;
        write!(Escaped(f), "{}", self.0)?;
        f.write_char('"')
    }
}

struct Escaped<'a, 'f>(&'a mut fmt::Formatter<'f>);

impl Write for Escaped<'_, '_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        Display::fmt(&s.escape_debug(), self.0)
    }
}

/// `context` and `with_context` for `Result` and `Option`.
pub trait Context<T, E> {
    fn context<C: Display + Send + Sync + 'static>(self, context: C) -> Result<T>;

    fn with_context<C: Display + Send + Sync + 'static, F: FnOnce() -> C>(self, context: F) -> Result<T>;
}

mod ext {
    use super::{Contextual, Display, Error, StdError};

    pub trait IntoError {
        fn with_layer<C: Display + Send + Sync + 'static>(self, context: C) -> Error;
    }

    impl<E: StdError + Send + Sync + 'static> IntoError for E {
        #[cold]
        fn with_layer<C: Display + Send + Sync + 'static>(self, context: C) -> Error {
            Error::from_layer(Contextual { context, error: self })
        }
    }

    impl IntoError for Error {
        #[cold]
        fn with_layer<C: Display + Send + Sync + 'static>(self, context: C) -> Error {
            self.context(context)
        }
    }
}

impl<T, E: ext::IntoError> Context<T, E> for Result<T, E> {
    fn context<C: Display + Send + Sync + 'static>(self, context: C) -> Result<T> {
        self.map_err(|error| error.with_layer(context))
    }

    fn with_context<C: Display + Send + Sync + 'static, F: FnOnce() -> C>(self, context: F) -> Result<T> {
        self.map_err(|error| error.with_layer(context()))
    }
}

impl<T> Context<T, Infallible> for Option<T> {
    fn context<C: Display + Send + Sync + 'static>(self, context: C) -> Result<T> {
        self.ok_or_else(|| Error::from_layer(DisplayMessage(context)))
    }

    fn with_context<C: Display + Send + Sync + 'static, F: FnOnce() -> C>(self, context: F) -> Result<T> {
        self.ok_or_else(|| Error::from_layer(DisplayMessage(context())))
    }
}

/// `format_err!(value)` keeps a source error's type and `source()` chain and treats anything else as a message.
#[doc(hidden)]
pub mod kind {
    use super::Error;
    use std::fmt::{Debug, Display};

    pub struct Adhoc;

    pub trait AdhocKind: Sized {
        fn error_kind(&self) -> Adhoc {
            Adhoc
        }
    }

    impl<T: ?Sized + Display + Debug + Send + Sync + 'static> AdhocKind for &T {}

    impl Adhoc {
        pub fn make<M: Display + Debug + Send + Sync + 'static>(self, message: M) -> Error {
            Error::msg(message)
        }
    }

    pub struct Source;

    pub trait SourceKind: Sized {
        fn error_kind(&self) -> Source {
            Source
        }
    }

    impl<E: Into<Error>> SourceKind for E {}

    impl Source {
        pub fn make<E: Into<Error>>(self, error: E) -> Error {
            error.into()
        }
    }

    /// A function call, so clippy does not read `!(a < b)` in `ensure!` as a negated partial-order comparison.
    pub fn not(condition: bool) -> bool {
        !condition
    }
}

#[doc(hidden)]
#[macro_export]
macro_rules! __error_format_err {
    ($msg:literal $(,)?) => {
        $crate::util::error::Error::from_args(::core::format_args!($msg))
    };
    ($err:expr $(,)?) => {{
        use $crate::util::error::kind::*;
        match $err {
            error => (&error).error_kind().make(error),
        }
    }};
    ($fmt:expr, $($arg:tt)*) => {
        $crate::util::error::Error::msg(::std::format!($fmt, $($arg)*))
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __error_bail {
    ($($arg:tt)*) => {
        return ::core::result::Result::Err($crate::__error_format_err!($($arg)*))
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __error_ensure {
    ($cond:expr, $($arg:tt)+) => {
        if $crate::util::error::kind::not($cond) {
            return ::core::result::Result::Err($crate::__error_format_err!($($arg)+));
        }
    };
}

/// An [`Error`] from a format string, a message, or a source error.
pub use crate::__error_format_err as format_err;
/// Return early with [`format_err!`].
pub use crate::__error_bail as bail;
/// Return early with [`format_err!`] unless the condition holds.
pub use crate::__error_ensure as ensure;

/// Keeps `anyhow::`-qualified paths compiling in the model wrappers another branch is rewriting; delete once they
/// import from this module directly.
#[cfg(feature = "ml")]
pub(crate) mod compat {
    pub(crate) use super::{bail, ensure, format_err as anyhow};
}
