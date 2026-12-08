// SPDX-License-Identifier: Apache-2.0
//! The few Metal and Foundation calls the backend makes, sent through the Objective-C runtime.
//! Metal and Foundation are OS frameworks; nothing else is linked.

use std::ffi::{CStr, c_char, c_void};

pub type Id = *mut c_void;
pub type Sel = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    pub fn objc_getClass(name: *const c_char) -> Id;
    pub fn sel_registerName(name: *const c_char) -> Sel;
    pub fn objc_msgSend();
    pub fn objc_autoreleasePoolPush() -> *mut c_void;
    pub fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {
    pub fn MTLCreateSystemDefaultDevice() -> Id;
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MtlSize {
    pub width: usize,
    pub height: usize,
    pub depth: usize,
}

pub fn register(name: &str) -> usize {
    let name = CStr::from_bytes_with_nul(name.as_bytes()).expect("selector literal ends in NUL");
    // SAFETY: a NUL-terminated selector name; the returned selector lives for the process.
    unsafe { sel_registerName(name.as_ptr()) as usize }
}

/// A selector registered once per call site.
macro_rules! sel {
    ($name:literal) => {{
        static SEL: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        *SEL.get_or_init(|| $crate::metal::ffi::register(concat!($name, "\0")))
            as $crate::metal::ffi::Sel
    }};
}
pub(crate) use sel;

/// Sends `$name` to `$obj` through `objc_msgSend` cast to the typed signature given.
///
/// SAFETY (caller): the argument and return types must be the selector's real Objective-C
/// signature and `$obj` a live object (or nil, which returns zero).
macro_rules! msg {
    (($($at:ty),*) -> $r:ty, $obj:expr, $name:literal $(, $a:expr)*) => {{
        let f: unsafe extern "C" fn($crate::metal::ffi::Id, $crate::metal::ffi::Sel $(, $at)*) -> $r =
            std::mem::transmute($crate::metal::ffi::objc_msgSend as unsafe extern "C" fn());
        f($obj, $crate::metal::ffi::sel!($name) $(, $a)*)
    }};
}
pub(crate) use msg;

pub fn class(name: &CStr) -> Id {
    // SAFETY: a NUL-terminated class name.
    unsafe { objc_getClass(name.as_ptr()) }
}

/// An autoreleased `NSString`; valid until the enclosing pool pops.
pub fn ns_string(text: &CStr) -> Id {
    // SAFETY: `stringWithUTF8String:` takes a NUL-terminated UTF-8 pointer and returns an object.
    unsafe {
        msg!((*const c_char) -> Id, class(c"NSString"), "stringWithUTF8String:", text.as_ptr())
    }
}

pub fn string_of(object: Id) -> String {
    if object.is_null() {
        return String::new();
    }
    // SAFETY: `UTF8String` on an NSString returns a NUL-terminated pointer valid while the
    // string lives, which is past this copy.
    unsafe {
        let utf8 = msg!(() -> *const c_char, object, "UTF8String");
        if utf8.is_null() {
            return String::new();
        }
        CStr::from_ptr(utf8).to_string_lossy().into_owned()
    }
}

pub fn error_text(error: Id) -> String {
    if error.is_null() {
        return "unknown error".into();
    }
    // SAFETY: `localizedDescription` on an NSError returns an NSString.
    string_of(unsafe { msg!(() -> Id, error, "localizedDescription") })
}

pub fn release(object: Id) {
    if !object.is_null() {
        // SAFETY: the caller owns one reference to a live object.
        unsafe { msg!(() -> (), object, "release") }
    }
}

/// Pops the autorelease pool it pushed when dropped.
pub struct AutoreleasePool(*mut c_void);

impl AutoreleasePool {
    pub fn new() -> Self {
        // SAFETY: pushes a pool that `drop` pops on the same thread.
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for AutoreleasePool {
    fn drop(&mut self) {
        // SAFETY: the token came from the matching push on this thread.
        unsafe { objc_autoreleasePoolPop(self.0) }
    }
}
