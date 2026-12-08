//! Zero-dependency structured local logging facade for FileID.
//!
//! Replaces `tracing` / `tracing-core` for local event emission and filtering without global callsite tables, span
//! tracking or third-party dependencies. Disabled levels pay two relaxed atomic loads, and filtered targets skip
//! evaluating field arguments completely.

#![forbid(unsafe_code)]

use std::any::Any;
use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    ERROR = 1,
    WARN = 2,
    INFO = 3,
    DEBUG = 4,
    TRACE = 5,
}

impl Level {
    pub const fn as_str(self) -> &'static str {
        match self {
            Level::ERROR => "ERROR",
            Level::WARN => "WARN",
            Level::INFO => "INFO",
            Level::DEBUG => "DEBUG",
            Level::TRACE => "TRACE",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub mod level_filters {
    use super::Level;
    use std::cmp::Ordering;
    use std::fmt;
    use std::str::FromStr;

    #[repr(u8)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum LevelFilter {
        OFF = 0,
        ERROR = 1,
        WARN = 2,
        INFO = 3,
        DEBUG = 4,
        TRACE = 5,
    }

    impl LevelFilter {
        pub const fn into_level(self) -> Option<Level> {
            match self {
                LevelFilter::OFF => None,
                LevelFilter::ERROR => Some(Level::ERROR),
                LevelFilter::WARN => Some(Level::WARN),
                LevelFilter::INFO => Some(Level::INFO),
                LevelFilter::DEBUG => Some(Level::DEBUG),
                LevelFilter::TRACE => Some(Level::TRACE),
            }
        }
    }

    impl From<Level> for LevelFilter {
        fn from(level: Level) -> Self {
            match level {
                Level::ERROR => LevelFilter::ERROR,
                Level::WARN => LevelFilter::WARN,
                Level::INFO => LevelFilter::INFO,
                Level::DEBUG => LevelFilter::DEBUG,
                Level::TRACE => LevelFilter::TRACE,
            }
        }
    }

    impl PartialEq<Level> for LevelFilter {
        fn eq(&self, other: &Level) -> bool {
            (*self as u8) == (*other as u8)
        }
    }

    impl PartialOrd<Level> for LevelFilter {
        fn partial_cmp(&self, other: &Level) -> Option<Ordering> {
            Some((*self as u8).cmp(&(*other as u8)))
        }
    }

    impl PartialEq<LevelFilter> for Level {
        fn eq(&self, other: &LevelFilter) -> bool {
            (*self as u8) == (*other as u8)
        }
    }

    impl PartialOrd<LevelFilter> for Level {
        fn partial_cmp(&self, other: &LevelFilter) -> Option<Ordering> {
            Some((*self as u8).cmp(&(*other as u8)))
        }
    }

    impl FromStr for LevelFilter {
        type Err = ParseLevelError;

        fn from_str(s: &str) -> Result<Self, Self::Err> {
            if s.is_empty() || s.eq_ignore_ascii_case("error") || s == "1" {
                Ok(LevelFilter::ERROR)
            } else if s.eq_ignore_ascii_case("off") || s == "0" {
                Ok(LevelFilter::OFF)
            } else if s.eq_ignore_ascii_case("warn") || s == "2" {
                Ok(LevelFilter::WARN)
            } else if s.eq_ignore_ascii_case("info") || s == "3" {
                Ok(LevelFilter::INFO)
            } else if s.eq_ignore_ascii_case("debug") || s == "4" {
                Ok(LevelFilter::DEBUG)
            } else if s.eq_ignore_ascii_case("trace") || s == "5" {
                Ok(LevelFilter::TRACE)
            } else {
                Err(ParseLevelError)
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ParseLevelError;

    impl fmt::Display for ParseLevelError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("invalid log level filter")
        }
    }

    impl std::error::Error for ParseLevelError {}
}

pub use level_filters::LevelFilter;

/// A field visitor keyed by name. Anything not overridden is recorded through its `Debug` representation.
pub trait Fields {
    fn debug(&mut self, name: &str, value: &dyn fmt::Debug);

    fn str(&mut self, name: &str, value: &str) {
        self.debug(name, &value);
    }

    fn i64(&mut self, name: &str, value: i64) {
        self.debug(name, &value);
    }

    fn u64(&mut self, name: &str, value: u64) {
        self.debug(name, &value);
    }

    fn bool(&mut self, name: &str, value: bool) {
        self.debug(name, &value);
    }

    fn f64(&mut self, name: &str, value: f64) {
        self.debug(name, &value);
    }

    fn error(&mut self, name: &str, value: &(dyn std::error::Error + 'static)) {
        self.debug(name, &format_args!("{value}"));
    }
}

pub trait Value {
    fn record(&self, name: &str, fields: &mut dyn Fields);
}

impl Value for str {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.str(name, self);
    }
}

impl Value for String {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.str(name, self.as_str());
    }
}

impl Value for Cow<'_, str> {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.str(name, self.as_ref());
    }
}

impl Value for bool {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.bool(name, *self);
    }
}

impl Value for char {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.debug(name, &format_args!("{self}"));
    }
}

macro_rules! impl_i64 {
    ($($t:ty),*) => {
        $(impl Value for $t {
            fn record(&self, name: &str, fields: &mut dyn Fields) {
                fields.i64(name, i64::from(*self));
            }
        })*
    };
}
impl_i64!(i8, i16, i32, i64);

impl Value for isize {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.i64(name, *self as i64);
    }
}

macro_rules! impl_u64 {
    ($($t:ty),*) => {
        $(impl Value for $t {
            fn record(&self, name: &str, fields: &mut dyn Fields) {
                fields.u64(name, u64::from(*self));
            }
        })*
    };
}
impl_u64!(u8, u16, u32, u64);

impl Value for usize {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.u64(name, *self as u64);
    }
}

impl Value for i128 {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.debug(name, self);
    }
}

impl Value for u128 {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.debug(name, self);
    }
}

impl Value for f32 {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.f64(name, f64::from(*self));
    }
}

impl Value for f64 {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.f64(name, *self);
    }
}

impl Value for fmt::Arguments<'_> {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.debug(name, self);
    }
}

impl Value for dyn std::error::Error + 'static {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.error(name, self);
    }
}

impl Value for dyn std::error::Error + Send + Sync + 'static {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        fields.error(name, self);
    }
}

impl<T: Value + ?Sized> Value for &T {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        (**self).record(name, fields);
    }
}

impl<T: Value> Value for Option<T> {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        if let Some(v) = self {
            v.record(name, fields);
        }
    }
}

impl<T: Value + ?Sized> Value for Box<T> {
    fn record(&self, name: &str, fields: &mut dyn Fields) {
        (**self).record(name, fields);
    }
}

pub mod field {
    use super::{Fields, Value};
    use std::fmt;

    pub struct DebugValue<'a, T: ?Sized>(&'a T);
    impl<T: fmt::Debug + ?Sized> Value for DebugValue<'_, T> {
        fn record(&self, name: &str, fields: &mut dyn Fields) {
            fields.debug(name, &self.0);
        }
    }

    pub fn debug<T: fmt::Debug + ?Sized>(value: &T) -> DebugValue<'_, T> {
        DebugValue(value)
    }

    pub struct DisplayValue<'a, T: ?Sized>(&'a T);
    impl<T: fmt::Display + ?Sized> Value for DisplayValue<'_, T> {
        fn record(&self, name: &str, fields: &mut dyn Fields) {
            fields.debug(name, &format_args!("{}", self.0));
        }
    }

    pub fn display<T: fmt::Display + ?Sized>(value: &T) -> DisplayValue<'_, T> {
        DisplayValue(value)
    }
}

pub trait Subscriber: Send + Sync + 'static {
    fn max_level(&self) -> LevelFilter;
    fn accepts(&self, target: &str, level: Level, field_names: &[&str]) -> bool;
    fn emit(&self, level: Level, target: &str, record: &dyn Fn(&mut dyn Fields));
    fn as_any(&self) -> &dyn Any;
}

struct NoopSubscriber;

impl Subscriber for NoopSubscriber {
    fn max_level(&self) -> LevelFilter {
        LevelFilter::OFF
    }

    fn accepts(&self, _: &str, _: Level, _: &[&str]) -> bool {
        false
    }

    fn emit(&self, _: Level, _: &str, _: &dyn Fn(&mut dyn Fields)) {}

    fn as_any(&self) -> &dyn Any {
        self
    }
}

static NOOP: NoopSubscriber = NoopSubscriber;
static GLOBAL_MAX: AtomicU8 = AtomicU8::new(0);
static LOCAL_ACTIVE: AtomicUsize = AtomicUsize::new(0);
static GLOBAL: OnceLock<Arc<dyn Subscriber>> = OnceLock::new();

thread_local! {
    static LOCAL: RefCell<Option<Arc<dyn Subscriber>>> = const { RefCell::new(None) };
}

pub mod subscriber {
    use super::*;

    #[derive(Debug)]
    pub struct SetGlobalDefaultError;

    impl fmt::Display for SetGlobalDefaultError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a global default logger has already been set")
        }
    }

    impl std::error::Error for SetGlobalDefaultError {}

    pub fn set_global_default<S: Subscriber>(subscriber: S) -> Result<(), SetGlobalDefaultError> {
        let max = subscriber.max_level() as u8;
        let arc: Arc<dyn Subscriber> = Arc::new(subscriber);
        GLOBAL.set(arc).map_err(|_| SetGlobalDefaultError)?;
        GLOBAL_MAX.store(max, Ordering::Release);
        Ok(())
    }

    struct LocalGuard(Option<Arc<dyn Subscriber>>);

    impl Drop for LocalGuard {
        fn drop(&mut self) {
            LOCAL.with(|slot| *slot.borrow_mut() = self.0.take());
            LOCAL_ACTIVE.fetch_sub(1, Ordering::Release);
        }
    }

    pub fn with_default<S: Subscriber, R>(subscriber: S, f: impl FnOnce() -> R) -> R {
        LOCAL_ACTIVE.fetch_add(1, Ordering::Acquire);
        let prev = LOCAL.with(|slot| slot.borrow_mut().replace(Arc::new(subscriber)));
        let _guard = LocalGuard(prev);
        f()
    }
}

pub mod dispatcher {
    use super::*;

    pub struct Dispatch<'a>(&'a dyn Subscriber);

    impl<'a> Dispatch<'a> {
        pub fn downcast_ref<T: 'static>(&self) -> Option<&'a T> {
            self.0.as_any().downcast_ref::<T>()
        }
    }

    pub fn get_default<R>(f: impl FnOnce(Dispatch<'_>) -> R) -> R {
        if LOCAL_ACTIVE.load(Ordering::Acquire) != 0 {
            let local = LOCAL.with(|slot| slot.borrow().clone());
            if let Some(sub) = local {
                return f(Dispatch(sub.as_ref()));
            }
        }
        match GLOBAL.get() {
            Some(sub) => f(Dispatch(sub.as_ref())),
            None => f(Dispatch(&NOOP)),
        }
    }
}

#[doc(hidden)]
pub const fn field_name(raw: &'static str) -> &'static str {
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'r' && bytes[1] == b'#' {
        raw.split_at(2).1
    } else {
        raw
    }
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum Arg<'a> {
    Debug(&'a dyn fmt::Debug),
    Value(&'a dyn Value),
}

#[doc(hidden)]
#[inline(always)]
pub fn max_level_enabled(level: Level) -> bool {
    GLOBAL_MAX.load(Ordering::Relaxed) >= level as u8 || LOCAL_ACTIVE.load(Ordering::Relaxed) != 0
}

#[doc(hidden)]
pub enum ActiveSubscriber {
    Global(&'static dyn Subscriber),
    Local(Arc<dyn Subscriber>),
}

impl ActiveSubscriber {
    #[inline(always)]
    fn as_ref(&self) -> &dyn Subscriber {
        match self {
            ActiveSubscriber::Global(sub) => *sub,
            ActiveSubscriber::Local(sub) => sub.as_ref(),
        }
    }
}

#[doc(hidden)]
pub fn __accepting(level: Level, target: &str, field_names: &[&str]) -> Option<ActiveSubscriber> {
    let sub = if LOCAL_ACTIVE.load(Ordering::Acquire) != 0
        && let Some(local) = LOCAL.with(|slot| slot.borrow().clone())
    {
        ActiveSubscriber::Local(local)
    } else {
        ActiveSubscriber::Global(GLOBAL.get()?.as_ref())
    };
    sub.as_ref().accepts(target, level, field_names).then_some(sub)
}

#[doc(hidden)]
pub fn __emit(
    sub: ActiveSubscriber,
    level: Level,
    target: &str,
    message: Option<fmt::Arguments<'_>>,
    args: &[(&'static str, Arg<'_>)],
) {
    sub.as_ref().emit(level, target, &|fields| {
        if let Some(msg) = message {
            fields.debug("message", &msg);
        }
        for &(raw_name, arg) in args {
            let name = field_name(raw_name);
            match arg {
                Arg::Debug(v) => fields.debug(name, v),
                Arg::Value(v) => v.record(name, fields),
            }
        }
    });
}

#[doc(hidden)]
#[macro_export]
macro_rules! __event {
    ($level:expr, target: $target:expr, $($rest:tt)*) => {
        if $crate::max_level_enabled($level) {
            $crate::__parse_fields!($level, $target, [], $($rest)*);
        }
    };
    ($level:expr, $($rest:tt)*) => {
        if $crate::max_level_enabled($level) {
            $crate::__parse_fields!($level, module_path!(), [], $($rest)*);
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __parse_fields {
    // End with no trailing message
    ($level:expr, $target:expr, [$(($name:expr, $arg:expr))*] $(,)?) => {{
        const FIELD_NAMES: &[&str] = &[$($crate::field_name($name)),*];
        if let Some(__sub) = $crate::__accepting($level, $target, FIELD_NAMES) {
            $crate::__emit(__sub, $level, $target, None, &[$(($name, $arg)),*]);
        }
    }};
    // Trailing format string + args
    ($level:expr, $target:expr, [$(($name:expr, $arg:expr))*], $fmt:literal $(, $val:expr)* $(,)?) => {{
        const FIELD_NAMES: &[&str] = &["message", $($crate::field_name($name)),*];
        if let Some(__sub) = $crate::__accepting($level, $target, FIELD_NAMES) {
            $crate::__emit(
                __sub,
                $level,
                $target,
                Some(format_args!($fmt $(, $val)*)),
                &[$(($name, $arg)),*],
            );
        }
    }};
    // Shorthand debug: ?ident
    ($level:expr, $target:expr, [$($acc:tt)*], ?$k:ident, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Debug(&$k))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], ?$k:ident) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Debug(&$k))])
    };
    // Shorthand display: %ident
    ($level:expr, $target:expr, [$($acc:tt)*], %$k:ident, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Debug(&format_args!("{}", $k)))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], %$k:ident) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Debug(&format_args!("{}", $k)))])
    };
    // 2-segment dotted field name: k1.k2 = ...
    ($level:expr, $target:expr, [$($acc:tt)*], $k1:ident . $k2:ident = ?$v:expr, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (concat!(stringify!($k1), ".", stringify!($k2)), $crate::Arg::Debug(&$v))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k1:ident . $k2:ident = ?$v:expr) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (concat!(stringify!($k1), ".", stringify!($k2)), $crate::Arg::Debug(&$v))])
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k1:ident . $k2:ident = %$v:expr, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (concat!(stringify!($k1), ".", stringify!($k2)), $crate::Arg::Debug(&format_args!("{}", $v)))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k1:ident . $k2:ident = %$v:expr) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (concat!(stringify!($k1), ".", stringify!($k2)), $crate::Arg::Debug(&format_args!("{}", $v)))])
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k1:ident . $k2:ident = $v:expr, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (concat!(stringify!($k1), ".", stringify!($k2)), $crate::Arg::Value(&$v))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k1:ident . $k2:ident = $v:expr) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (concat!(stringify!($k1), ".", stringify!($k2)), $crate::Arg::Value(&$v))])
    };
    // 1-segment named field: k = ...
    ($level:expr, $target:expr, [$($acc:tt)*], $k:ident = ?$v:expr, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Debug(&$v))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k:ident = ?$v:expr) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Debug(&$v))])
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k:ident = %$v:expr, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Debug(&format_args!("{}", $v)))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k:ident = %$v:expr) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Debug(&format_args!("{}", $v)))])
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k:ident = $v:expr, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Value(&$v))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k:ident = $v:expr) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Value(&$v))])
    };
    // Bare field ident: count, ...
    ($level:expr, $target:expr, [$($acc:tt)*], $k:ident, $($rest:tt)*) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Value(&$k))], $($rest)*)
    };
    ($level:expr, $target:expr, [$($acc:tt)*], $k:ident) => {
        $crate::__parse_fields!($level, $target, [$($acc)* (stringify!($k), $crate::Arg::Value(&$k))])
    };
}

#[macro_export]
macro_rules! error {
    ($($tt:tt)*) => { $crate::__event!($crate::Level::ERROR, $($tt)*) };
}

#[macro_export]
macro_rules! warn {
    ($($tt:tt)*) => { $crate::__event!($crate::Level::WARN, $($tt)*) };
}

#[macro_export]
macro_rules! info {
    ($($tt:tt)*) => { $crate::__event!($crate::Level::INFO, $($tt)*) };
}

#[macro_export]
macro_rules! debug {
    ($($tt:tt)*) => { $crate::__event!($crate::Level::DEBUG, $($tt)*) };
}

#[macro_export]
macro_rules! trace {
    ($($tt:tt)*) => { $crate::__event!($crate::Level::TRACE, $($tt)*) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct TestSub {
        max: LevelFilter,
        lines: Arc<Mutex<Vec<String>>>,
    }

    impl Subscriber for TestSub {
        fn max_level(&self) -> LevelFilter {
            self.max
        }
        fn accepts(&self, _target: &str, level: Level, _field_names: &[&str]) -> bool {
            self.max >= level
        }
        fn emit(&self, level: Level, target: &str, record: &dyn Fn(&mut dyn Fields)) {
            struct Collector(Vec<String>);
            impl Fields for Collector {
                fn debug(&mut self, name: &str, value: &dyn fmt::Debug) {
                    self.0.push(format!("{name}={value:?}"));
                }
                fn str(&mut self, name: &str, value: &str) {
                    self.0.push(format!("{name}={value}"));
                }
                fn i64(&mut self, name: &str, value: i64) {
                    self.0.push(format!("{name}=i:{value}"));
                }
                fn u64(&mut self, name: &str, value: u64) {
                    self.0.push(format!("{name}=u:{value}"));
                }
                fn bool(&mut self, name: &str, value: bool) {
                    self.0.push(format!("{name}=b:{value}"));
                }
                fn f64(&mut self, name: &str, value: f64) {
                    self.0.push(format!("{name}=f:{value}"));
                }
                fn error(&mut self, name: &str, value: &(dyn std::error::Error + 'static)) {
                    self.0.push(format!("{name}=e:{value}"));
                }
            }
            let mut c = Collector(Vec::new());
            record(&mut c);
            self.lines
                .lock()
                .unwrap()
                .push(format!("{level} {target} {}", c.0.join(" ")));
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    #[test]
    fn level_filter_parses_empty_names_and_numbers() {
        assert_eq!("".parse::<LevelFilter>().unwrap(), LevelFilter::ERROR);
        assert_eq!("off".parse::<LevelFilter>().unwrap(), LevelFilter::OFF);
        assert_eq!("0".parse::<LevelFilter>().unwrap(), LevelFilter::OFF);
        assert_eq!("3".parse::<LevelFilter>().unwrap(), LevelFilter::INFO);
        assert_eq!("TRACE".parse::<LevelFilter>().unwrap(), LevelFilter::TRACE);
        assert!("9".parse::<LevelFilter>().is_err());
        assert!(" info".parse::<LevelFilter>().is_err());
    }

    #[test]
    fn field_name_strips_raw_prefix_only() {
        assert_eq!(field_name("r#type"), "type");
        assert_eq!(field_name("normal"), "normal");
        assert_eq!(field_name("r"), "r");
    }

    #[test]
    fn with_default_nests_and_restores_on_panic() {
        let outer = Arc::new(Mutex::new(Vec::new()));
        let inner = Arc::new(Mutex::new(Vec::new()));
        subscriber::with_default(
            TestSub {
                max: LevelFilter::INFO,
                lines: outer.clone(),
            },
            || {
                info!(target: "app", count = 2u64, "outer");
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    subscriber::with_default(
                        TestSub {
                            max: LevelFilter::TRACE,
                            lines: inner.clone(),
                        },
                        || {
                            trace!("inside");
                            panic!("boom");
                        },
                    );
                }));
                assert!(res.is_err());
                trace!("dropped_after_restore");
                warn!("after");
                dispatcher::get_default(|d| assert!(d.downcast_ref::<TestSub>().is_some()));
            },
        );
        assert_eq!(
            outer.lock().unwrap().as_slice(),
            &[
                "INFO app message=outer count=u:2",
                "WARN fileid_log::tests message=after"
            ]
        );
        assert_eq!(
            inner.lock().unwrap().as_slice(),
            &["TRACE fileid_log::tests message=inside"]
        );
    }
}
