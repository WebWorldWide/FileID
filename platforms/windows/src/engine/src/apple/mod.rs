//! Apple adapters for the engine the macOS app hosts (`Contents/MacOS/fileidd`), compiled only with `--features
//! apple-adapters`. Apple-framework mechanics run in the Swift FileIDAppleKit library behind the C interface in
//! `ffi.rs`; catalog writes, job policy and ranking stay in Rust.

pub mod faces;
mod ffi;
pub(crate) mod media;
pub mod scan;
#[cfg(feature = "own-video")]
pub mod video_own;
pub mod vlm;

use crate::util::error::format_err;
use std::ffi::{CStr, CString, OsString, c_char};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

pub const ABI_VERSION: u32 = 3;

const EXIT_ABI_MISMATCH: i32 = 78;

pub fn adapter_abi_version() -> u32 {
    // SAFETY: no arguments; the library is linked at load time.
    unsafe { ffi::fileid_apple_abi_version() }
}

/// Events on fd 2 (the app reads the engine's stderr), state in the Swift engine's folder, then a hard exit.
pub fn run_hosted() -> ! {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if media::is_worker(&args) {
        if adapter_abi_version() != ABI_VERSION {
            hard_exit(EXIT_ABI_MISMATCH);
        }
        hard_exit(media::run_worker(&args).unwrap_or(2));
    }
    match crate::paths::logs_dir() {
        Ok(logs) => {
            if let Err(error) = crate::ipc::sink::route_events_to_stderr(&logs) {
                crate::logging::note_stderr(format_args!("FileIDEngine: engine-stderr.log unavailable ({error}); events share fd 2"));
            }
        }
        Err(error) => crate::logging::note_stderr(format_args!("FileIDEngine: no logs folder ({error:#}); events share fd 2")),
    }
    let abi = adapter_abi_version();
    if abi != ABI_VERSION {
        crate::logging::note_stderr(format_args!("FileIDEngine: FileIDAppleKit interface {abi}, engine expects {ABI_VERSION}"));
        hard_exit(EXIT_ABI_MISMATCH);
    }
    scan::start_ocr_warmup_when_idle();
    let code = match crate::server::run() {
        Ok(()) => 0,
        Err(error) => {
            crate::logging::note_stderr(format_args!("FileIDEngine: {error:#}"));
            1
        }
    };
    hard_exit(code)
}

/// Skips atexit handlers and static destructors: MLX's destructors crash during normal
/// teardown. The catalog is already checkpointed by `server::run`.
pub fn hard_exit(code: i32) -> ! {
    // SAFETY: no arguments; idempotent in the adapter.
    unsafe { ffi::fileid_apple_shutdown() };
    let _ = std::io::Write::flush(&mut std::io::stderr());
    // SAFETY: terminates the process; nothing runs afterwards.
    unsafe { libc::_exit(code) }
}

/// An IOPM PreventSystemSleep assertion (the display may still sleep). Lid-closed runs on Apple silicon still need AC
/// power.
#[derive(Debug)]
pub struct SleepAssertion(u32);

impl SleepAssertion {
    pub fn begin(reason: &str) -> Option<Self> {
        let reason = CString::new(reason.replace('\0', " ")).ok()?;
        // SAFETY: `reason` is a valid NUL-terminated string for the call.
        let id = unsafe { ffi::fileid_apple_sleep_begin(reason.as_ptr()) };
        (id != 0).then_some(Self(id))
    }
}

impl Drop for SleepAssertion {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from fileid_apple_sleep_begin and is released once.
        unsafe { ffi::fileid_apple_sleep_end(self.0) };
    }
}

#[derive(Debug)]
pub struct BookmarkLease {
    id: u64,
    path: PathBuf,
    stale: bool,
}

impl BookmarkLease {
    pub fn open(bookmark: &[u8]) -> Option<Self> {
        let mut path: *mut c_char = std::ptr::null_mut();
        let mut stale = false;
        // SAFETY: the buffer is valid for `len` bytes; out-pointers point at locals.
        let id = unsafe { ffi::fileid_apple_bookmark_open(bookmark.as_ptr(), bookmark.len(), &raw mut path, &raw mut stale) };
        let resolved = (!path.is_null()).then(|| {
            // SAFETY: the adapter returned a NUL-terminated string it allocated for us.
            let bytes = unsafe { CStr::from_ptr(path) }.to_bytes().to_vec();
            // SAFETY: released exactly once, with the adapter's allocator.
            unsafe { ffi::fileid_apple_free(path.cast()) };
            PathBuf::from(OsString::from_vec(bytes))
        });
        match (id, resolved) {
            (0, _) => None,
            (id, Some(path)) => Some(Self { id, path, stale }),
            (id, None) => {
                // SAFETY: a lease without a path is unusable; close it once.
                unsafe { ffi::fileid_apple_bookmark_close(id) };
                None
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_stale(&self) -> bool {
        self.stale
    }
}

impl Drop for BookmarkLease {
    fn drop(&mut self) {
        // SAFETY: `self.id` came from fileid_apple_bookmark_open and is closed once.
        unsafe { ffi::fileid_apple_bookmark_close(self.id) };
    }
}

fn take_string(pointer: *mut c_char) -> Option<Vec<u8>> {
    (!pointer.is_null()).then(|| {
        // SAFETY: the adapter returned a NUL-terminated string it allocated for us.
        let bytes = unsafe { CStr::from_ptr(pointer) }.to_bytes().to_vec();
        // SAFETY: released exactly once, with the adapter's allocator.
        unsafe { ffi::fileid_apple_free(pointer.cast()) };
        bytes
    })
}

fn c_path(path: &Path) -> crate::util::error::Result<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes()).map_err(|_| format_err!("path contains a NUL byte"))
}

fn adapter_error(error: *mut c_char, fallback: &str) -> crate::util::error::Error {
    let message = take_string(error).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    format_err!(message.unwrap_or_else(|| fallback.to_owned()))
}

/// Callers check identity before and after (`shell::macos::trash`).
pub fn trash_item(path: &Path) -> crate::util::error::Result<Option<PathBuf>> {
    let path = c_path(path)?;
    let mut landed: *mut c_char = std::ptr::null_mut();
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: `path` is NUL-terminated; the out-pointers point at locals.
    let status = unsafe { ffi::fileid_apple_trash_item(path.as_ptr(), &raw mut landed, &raw mut error) };
    let landed = take_string(landed).map(|bytes| PathBuf::from(OsString::from_vec(bytes)));
    if status != 0 {
        return Err(adapter_error(error, "the Trash refused the file"));
    }
    drop(take_string(error));
    Ok(landed)
}

pub fn finder_tags(path: &Path) -> crate::util::error::Result<Vec<String>> {
    let path = c_path(path)?;
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: `path` is NUL-terminated; the out-pointer points at a local.
    let json = unsafe { ffi::fileid_apple_tags_read(path.as_ptr(), &raw mut error) };
    let Some(json) = take_string(json) else {
        return Err(adapter_error(error, "could not read Finder tags"));
    };
    drop(take_string(error));
    Ok(fileid_json::from_slice(&json)?)
}

pub fn set_finder_tags(path: &Path, tags: &[String]) -> crate::util::error::Result<()> {
    let path = c_path(path)?;
    let owned = tags
        .iter()
        .map(|tag| CString::new(tag.as_str()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format_err!("a tag contains a NUL byte"))?;
    let pointers: Vec<*const c_char> = owned.iter().map(|tag| tag.as_ptr()).collect();
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: `pointers` holds `len` NUL-terminated strings that outlive the call.
    let status = unsafe {
        ffi::fileid_apple_tags_write(path.as_ptr(), pointers.as_ptr(), pointers.len(), &raw mut error)
    };
    if status != 0 {
        return Err(adapter_error(error, "could not write Finder tags"));
    }
    drop(take_string(error));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_tags_cross_the_interface() {
        let dir = std::env::temp_dir().join(format!("fileid-apple-tags-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ünïcode photo.jpg");
        std::fs::write(&file, b"x").unwrap();
        set_finder_tags(&file, &["Beach".into(), "Grandma Ö".into()]).unwrap();
        assert_eq!(finder_tags(&file).unwrap(), vec!["Beach", "Grandma Ö"]);
        assert!(finder_tags(&dir.join("missing.jpg")).is_err());
        assert!(set_finder_tags(&dir.join("missing.jpg"), &["x".into()]).is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    // Trash only through the refusal path: a missing file never reaches the user's Trash.
    #[test]
    fn trash_of_a_missing_file_reports_the_error() {
        let missing = std::env::temp_dir().join(format!("fileid-apple-missing-{}", crate::util::uuid::Uuid::new_v4()));
        let error = trash_item(&missing).unwrap_err();
        assert!(!error.to_string().is_empty());
    }

    #[test]
    fn adapter_implements_this_interface() {
        assert_eq!(adapter_abi_version(), ABI_VERSION);
    }

    #[test]
    fn sleep_assertion_is_taken_and_released() {
        let assertion = SleepAssertion::begin("FileID engine test").expect("IOPM assertion");
        assert_ne!(assertion.0, 0);
        drop(assertion);
    }

    #[test]
    fn garbage_bookmark_does_not_resolve() {
        assert!(BookmarkLease::open(b"not a bookmark").is_none());
        assert!(BookmarkLease::open(&[]).is_none());
    }
}
