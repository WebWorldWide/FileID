//! Path-traversal + filename-safety guards for IPC handlers.

use std::path::{Component, Path, PathBuf};
#[cfg(windows)]
use crate::util::error::{bail, Context};

/// True iff `name` is exactly one path component this platform can store. The path-traversal guard for `renameFiles` and Organize destinations; conservative, since the destination is computed by joining to a directory.
///
/// Windows rules (alternate data streams, reserved device names, trailing dot/space) are not applied elsewhere: a macOS or Linux file that already exists as `Meeting 10:30.jpg` or `a|b.jpg` is legal there, so refusing it only strands the file.
pub(crate) fn is_safe_filename(name: &str) -> bool {
    if cfg!(windows) {
        is_safe_windows_filename(name)
    } else {
        is_safe_posix_filename(name)
    }
}

/// What to tell the user when `is_safe_filename` refuses a name.
pub(crate) fn unsafe_filename_reason() -> &'static str {
    if cfg!(windows) {
        "That name can't contain \\ / : * ? \" < > | or end with a space or a dot, and can't be a reserved name such as CON."
    } else {
        "That name can't contain / or \\, and it can't be empty, \".\" or \"..\"."
    }
}

/// True when the volume holding `dir` is exFAT, FAT, NTFS or an SMB share, which cannot store the names `is_safe_posix_filename` allows. Only macOS reports the volume type; elsewhere the answer is false.
pub(crate) fn volume_has_windows_name_rules(dir: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::platform::mount_info(dir)
            .is_some_and(|(fstype, _, _)| matches!(fstype.as_str(), "exfat" | "msdos" | "ntfs" | "smbfs"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = dir;
        false
    }
}

/// Names exFAT, FAT, NTFS and SMB refuse: the characters `: * ? " < > |` and a trailing space or dot.
pub(crate) fn is_storable_on_windows_volume(name: &str) -> bool {
    !name.contains([':', '*', '?', '"', '<', '>', '|']) && !name.ends_with([' ', '.'])
}

/// What to tell the user when `is_storable_on_windows_volume` refuses a name.
pub(crate) fn windows_volume_name_reason() -> &'static str {
    "This disk can’t store names with : * ? \" < > | or ending in a space or a dot. Choose a different name."
}

/// A single component with no separator of either kind and no control character (NUL included).
fn is_safe_posix_filename(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(|c: char| c == '/' || c == '\\' || (c as u32) < 0x20)
}

fn is_safe_windows_filename(name: &str) -> bool {
    if name.is_empty() || name.trim() != name {
        return false;
    }
    if name == "." || name == ".." {
        return false;
    }
    // SEC: trailing dot or space is a Windows quirk that resolves to a
    // different file than the literal name. Reject either side.
    if name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    // SEC: reject ANY occurrence of a path separator. `Path::components()`
    // silently strips trailing separators ("A\\" → ["A"]), which would
    // otherwise let "A\\" sneak past the single-component check below.
    if name.contains('/') || name.contains('\\') {
        return false;
    }
    // SEC: reject Windows-illegal filename characters. ':' is the dangerous
    // one — "name:stream" addresses an NTFS Alternate Data Stream, so a
    // rename to "photo.jpg:evil" would write a hidden stream that this guard
    // is supposed to block. Also reject < > " | ? * and control chars, which
    // are illegal in NTFS names and produce cryptic MoveFileExW failures.
    if name.contains(|c: char| matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*') || (c as u32) < 0x20)
    {
        return false;
    }
    let p = Path::new(name);
    if p.is_absolute() {
        return false;
    }
    let mut comps = p.components();
    let first = match comps.next() {
        Some(c) => c,
        None => return false,
    };
    if comps.next().is_some() {
        return false; // multi-component path — definitely not a filename
    }
    if !matches!(first, Component::Normal(_)) {
        return false;
    }
    // SEC: reject Windows reserved names (CON, PRN, AUX, NUL, COM0..9,
    // LPT0..9), with or without an extension. MoveFileExW returns
    // cryptic errors and on some shells "rename to NUL" silently
    // discards the file. COM0 + LPT0 are reserved per Microsoft Naming
    // Files docs even though the original COM/LPT numbering started at 1.
    // Win32 also ignores spaces before the extension ("NUL .txt" is NUL), and
    // reserves CONIN$/CONOUT$ and COM/LPT with superscript 1-3.
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            | "COM0" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5"
            | "COM6" | "COM7" | "COM8" | "COM9"
            | "COM\u{b9}" | "COM\u{b2}" | "COM\u{b3}"
            | "LPT0" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5"
            | "LPT6" | "LPT7" | "LPT8" | "LPT9"
            | "LPT\u{b9}" | "LPT\u{b2}" | "LPT\u{b3}"
    )
}

/// SEC-7: best-effort canonicalize for a path that may not exist (e.g. in the Recycle Bin): the closest existing ancestor's canonical path joined with the missing tail. Mirrors `canonicalize_safely` in restructure_apply, kept here to avoid a cross-module dependency.
pub(crate) fn canonicalize_for_containment(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    let mut cur = p.to_path_buf();
    let mut tail = PathBuf::new();
    while !cur.exists() {
        if let Some(name) = cur.file_name() {
            tail = if tail.as_os_str().is_empty() {
                PathBuf::from(name)
            } else {
                Path::new(name).join(tail)
            };
        }
        if !cur.pop() {
            break;
        }
    }
    let mut canonical = std::fs::canonicalize(&cur).unwrap_or(cur);
    canonical.push(tail);
    canonical
}

/// Stable hash for a file path, case-folded ONLY where the filesystem is case-insensitive. On NTFS / exfat / default HFS+/APFS a re-scan after a path-case change must hash the same, else ingest creates a duplicate `files` row, so `DefaultHasher` (SipHash) is keyed off `to_ascii_lowercase`. NTFS's Unicode folding table differs for pathological names (Turkish dotted I), bounded to one duplicate row the next scan UPSERTs over.
///
/// Linux filesystems (ext4 / btrfs / xfs / zfs) are case-SENSITIVE: lowercasing would give `Foo.jpg` and `foo.jpg` the same `path_hash` (the dedup/lookup key) and let one overwrite the other on UPSERT, silent data loss. So Linux hashes the path as-is; each platform owns its own DB, so the difference is not cross-platform. The wire schema stores the i64 as-is.
pub fn stable_path_hash(path: &str) -> i64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if cfg!(target_os = "linux") {
        path.hash(&mut h);
    } else {
        path.to_ascii_lowercase().hash(&mut h);
    }
    h.finish() as i64
}

/// Converts an absolute path to Windows extended-length ("\\?\") form so Win32 APIs accept it past MAX_PATH. The engine `.exe` has no long-path manifest (the app's `longPathAware` doesn't cover it) and `LongPathsEnabled` is off by default, so std::fs / jwalk silently fail on deep paths unless we prefix explicitly. Stored and displayed paths stay in normal form (see `strip_extended_length`); the prefix is applied only at FS-access sites.
///
/// Only absolute paths convert (a verbatim path must be fully-qualified, backslash-separated, with no `.`/`..`); relative, already-verbatim and non-Windows paths pass through. Forward slashes become backslashes because verbatim paths reject `/`.
///   `C:\a\b`            → `\\?\C:\a\b`
///   `\\server\share\x`  → `\\?\UNC\server\share\x`
#[cfg(windows)]
pub(crate) fn to_extended_length(path: &Path) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    if !path.is_absolute() {
        return path.to_path_buf();
    }
    let path = lexically_normalized(path);
    const BS: u16 = b'\\' as u16;
    const FS: u16 = b'/' as u16;
    let mut wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .map(|c| if c == FS { BS } else { c })
        .collect();

    if wide.starts_with(&[BS, BS, b'?' as u16, BS]) {
        return PathBuf::from(OsString::from_wide(&wide));
    }
    let out: Vec<u16> = if wide.starts_with(&[BS, BS]) {
        let mut v: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
        v.extend_from_slice(&wide[2..]);
        v
    } else {
        let mut v: Vec<u16> = r"\\?\".encode_utf16().collect();
        v.append(&mut wide);
        v
    };
    PathBuf::from(OsString::from_wide(&out))
}

/// Resolves `.` and `..` by text, as Win32 does for a normal path before it reaches the file system. A verbatim
/// (`\\?\`) path skips that step, so `C:\a\..\b` would otherwise name a folder called `..`.
#[cfg(any(windows, test))]
fn lexically_normalized(path: &Path) -> std::borrow::Cow<'_, Path> {
    use std::path::Component;
    if !path.components().any(|c| matches!(c, Component::CurDir | Component::ParentDir)) {
        return std::borrow::Cow::Borrowed(path);
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    std::borrow::Cow::Owned(out)
}

#[cfg(not(windows))]
pub(crate) fn to_extended_length(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// Inverse of `to_extended_length`: strips "\\?\" / "\\?\UNC\" so stored and displayed paths stay in the user-facing form.
///   `\\?\C:\a\b`              → `C:\a\b`
///   `\\?\UNC\server\share\x`  → `\\server\share\x`
#[cfg(windows)]
pub fn strip_extended_length(path: &Path) -> PathBuf {
    let s = path.as_os_str().to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest.to_owned());
    }
    path.to_path_buf()
}

#[cfg(not(windows))]
pub fn strip_extended_length(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// Canonical comparison form for user folder-exclusion matching: strip any
/// "\\?\" verbatim prefix, unify '/'→'\', trim trailing separators, and
/// lowercase (NTFS is case-insensitive). On non-Windows only trailing '/'
/// are trimmed — Linux filesystems are case-sensitive and '\' is a legal
/// filename character there, so folding either would corrupt paths.
pub(crate) fn normalize_for_exclusion(p: &Path) -> String {
    let stripped = strip_extended_length(p);
    let s = stripped.as_os_str().to_string_lossy();
    if cfg!(windows) {
        let unified: String = s.chars().map(|c| if c == '/' { '\\' } else { c }).collect();
        unified.trim_end_matches('\\').to_lowercase()
    } else {
        let t = s.trim_end_matches('/');
        if t.is_empty() { "/".to_string() } else { t.to_string() }
    }
}

/// `normalize_for_exclusion` folded for matching a walked folder against a saved exclusion. macOS volumes (APFS, exFAT, HFS+) are case-insensitive, so a folder renamed `private` to `Private` in Finder must still match the exclusion saved earlier; the fold is kept out of `normalize_for_exclusion` itself because other callers use it as an identity key.
pub(crate) fn normalize_for_exclusion_match(p: &Path) -> String {
    let normalized = normalize_for_exclusion(p);
    if cfg!(target_os = "macos") { normalized.to_lowercase() } else { normalized }
}

/// A user exclusion validated against a scan root. `original` keeps the
/// caller's casing (verbatim-stripped, separators unified, trailing
/// separators trimmed) for BINARY-collating `path_text` range scans;
/// `normalized` is the case-folded form the walker compares against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedExclusion {
    pub original: String,
    pub normalized: String,
}

/// Resolves one absolute path with no root-containment check, for `purgeExcluded` where any absolute folder is a valid target. None for relative paths.
pub(crate) fn resolve_exclusion_unrooted(p: &Path) -> Option<ResolvedExclusion> {
    if !p.is_absolute() {
        return None;
    }
    let normalized = normalize_for_exclusion_match(p);
    let stripped = strip_extended_length(p);
    let s = stripped.as_os_str().to_string_lossy();
    let original = if cfg!(windows) {
        let unified: String = s.chars().map(|c| if c == '/' { '\\' } else { c }).collect();
        unified.trim_end_matches('\\').to_string()
    } else {
        s.trim_end_matches('/').to_string()
    };
    Some(ResolvedExclusion { original, normalized })
}

/// Filter + normalize raw exclusion strings against a scan root: drops
/// relative paths, paths not strictly under the root, duplicates, and the
/// root itself (excluding the root would exclude everything — warn instead).
pub(crate) fn resolve_exclusions(root: &Path, raw: &[String]) -> Vec<ResolvedExclusion> {
    let norm_root = normalize_for_exclusion_match(root);
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let mut child_prefix = norm_root.clone();
    if !child_prefix.ends_with(sep) {
        child_prefix.push(sep);
    }
    let mut out: Vec<ResolvedExclusion> = Vec::new();
    let mut seen = std::collections::HashSet::with_capacity(raw.len());
    for r in raw {
        let Some(res) = resolve_exclusion_unrooted(Path::new(r)) else {
            continue;
        };
        if res.normalized == norm_root {
            fileid_log::warn!("exclusion equal to the scan root ignored");
            continue;
        }
        if !res.normalized.starts_with(&child_prefix) {
            fileid_log::warn!("exclusion outside the scan root ignored");
            continue;
        }
        if seen.insert(res.normalized.clone()) {
            out.push(res);
        }
    }
    out
}

/// Maps a string to a filename component safe on NTFS, Linux and BSD, so the restructure planner produces IDENTICAL folder names on every platform (else learn-your-style prototypes never match cross-platform). Replaces illegal/control chars with `_`, trims trailing dots/spaces, suffixes Windows reserved basenames, caps length, never returns empty.
pub fn safe_filename_component(raw: &str) -> String {
    safe_filename_component_max(raw, 200)
}

/// Same sanitization with a caller-supplied scalar cap. macOS `componentSafe(_:maxLength:)`
/// takes 16 for a filename extension, so a long extension must be capped separately from
/// the 200-scalar stem cap — capping the whole `stem.ext` blob cut the suffix off.
pub fn safe_filename_component_max(raw: &str, max_len: usize) -> String {
    const ILLEGAL: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    const RESERVED: &[&str] = &[
        "con", "prn", "aux", "nul", "com0", "com1", "com2", "com3", "com4", "com5",
        "com6", "com7", "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5",
        "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if (ch as u32) < 32 || ILLEGAL.contains(&ch) {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    if out.chars().count() > max_len {
        out = out.chars().take(max_len).collect();
    }
    while matches!(out.chars().last(), Some('.' | ' ')) {
        out.pop();
    }
    if out.is_empty() {
        return "_".to_string();
    }
    let basename = match out.find('.') {
        Some(dot) => out[..dot].to_ascii_lowercase(),
        None => out.to_ascii_lowercase(),
    };
    if RESERVED.contains(&basename.as_str()) {
        out.insert(0, '_');
    }
    out
}

#[cfg(windows)]
pub fn rename_no_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

    let source = to_extended_length(source);
    let destination = to_extended_length(destination);
    let source_wide: Vec<u16> = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let destination_wide: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MoveFileExW(
            PCWSTR(source_wide.as_ptr()),
            PCWSTR(destination_wide.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
        .map_err(windows_io_error)
    }
}

/// `io::Error` carrying the Win32 code of a windows-rs error, so `kind()` and
/// `raw_os_error()` work (AlreadyExists, CrossesDevices, NotFound, ...).
/// `io::Error::other` would hide both, and windows-rs's own conversion keeps
/// the HRESULT, which std does not decode.
#[cfg(windows)]
pub(crate) fn windows_io_error(error: windows::core::Error) -> std::io::Error {
    let code = error.code().0 as u32;
    if code & 0xffff_0000 == 0x8007_0000 {
        std::io::Error::from_raw_os_error((code & 0xffff) as i32)
    } else {
        std::io::Error::other(error)
    }
}

#[cfg(unix)]
fn c_path(path: &Path, label: &str) -> std::io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;

    std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{label} path contains NUL"),
        )
    })
}

#[cfg(target_os = "linux")]
pub fn rename_no_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    let source_c = c_path(source, "source")?;
    let destination_c = c_path(destination, "destination")?;
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source_c.as_ptr(),
            libc::AT_FDCWD,
            destination_c.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if no_replace_flag_unsupported(&error) {
        return rename_no_replace_emulated(source, destination);
    }
    Err(error)
}

#[cfg(target_os = "macos")]
pub fn rename_no_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    let source_c = c_path(source, "source")?;
    let destination_c = c_path(destination, "destination")?;
    let result =
        unsafe { libc::renamex_np(source_c.as_ptr(), destination_c.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if no_replace_flag_unsupported(&error) {
        return rename_no_replace_emulated(source, destination);
    }
    Err(error)
}

/// The volume rejects the no-replace flag itself: exFAT and SMB on macOS
/// return ENOTSUP for RENAME_EXCL, NFS and some FUSE filesystems return EINVAL
/// for RENAME_NOREPLACE, and kernels before 3.15 lack renameat2 (ENOSYS).
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn no_replace_flag_unsupported(error: &std::io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(code) if code == libc::EINVAL
            || code == libc::ENOTSUP
            || code == libc::EOPNOTSUPP
            || code == libc::ENOSYS
    )
}

/// No-clobber rename for volumes without a kernel no-replace flag (and, like
/// exFAT and FAT, often without hard links). The destination name is claimed
/// with an exclusive create, so a file that is already there, or that appears
/// before the claim, is never replaced; the plain rename then replaces only the
/// empty placeholder this call created. A crash between the two steps can leave
/// that empty placeholder behind, which later no-clobber moves treat as
/// occupied rather than overwrite.
#[cfg(unix)]
pub(crate) fn rename_no_replace_emulated(
    source: &Path,
    destination: &Path,
) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let occupied = || std::io::Error::from_raw_os_error(libc::EEXIST);
    let source_metadata = std::fs::symlink_metadata(source)?;
    if let Ok(existing) = std::fs::symlink_metadata(destination) {
        // A case- or normalization-only rename on an insensitive volume names
        // the source itself; a second hard link to it is a distinct name.
        let same_entry = existing.dev() == source_metadata.dev()
            && existing.ino() == source_metadata.ino()
            && source_metadata.nlink() == 1;
        return if same_entry {
            std::fs::rename(source, destination)
        } else {
            Err(occupied())
        };
    }
    let placeholder = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(destination)?;
    let claimed = placeholder.metadata()?;
    drop(placeholder);
    let still_claimed = || {
        std::fs::symlink_metadata(destination).is_ok_and(|current| {
            current.is_file()
                && current.len() == 0
                && current.dev() == claimed.dev()
                && current.ino() == claimed.ino()
        })
    };
    if !still_claimed() {
        return Err(occupied());
    }
    if let Err(error) = std::fs::rename(source, destination) {
        if still_claimed() {
            let _ = std::fs::remove_file(destination);
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn rename_no_replace(_source: &Path, _destination: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "atomic no-replace rename is unavailable on this platform",
    ))
}

#[cfg(windows)]
#[repr(C)]
struct IoStatusBlock {
    status_or_pointer: usize,
    information: usize,
}

#[cfg(windows)]
pub(crate) unsafe fn nt_rename_relative(
    handle: windows::Win32::Foundation::HANDLE,
    information: *const std::ffi::c_void,
    length: u32,
) -> std::io::Result<()> {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSetInformationFile(
            file_handle: *mut std::ffi::c_void,
            io_status_block: *mut IoStatusBlock,
            file_information: *const std::ffi::c_void,
            length: u32,
            file_information_class: u32,
        ) -> i32;
        fn RtlNtStatusToDosError(status: i32) -> u32;
    }

    let mut io_status = IoStatusBlock {
        status_or_pointer: 0,
        information: 0,
    };
    let status = unsafe {
        NtSetInformationFile(
            handle.0,
            &mut io_status,
            information,
            length,
            10,
        )
    };
    if status >= 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ))
    }
}

#[cfg(windows)]
pub(crate) fn windows_handle_path(file: &std::fs::File) -> crate::util::error::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        GetFinalPathNameByHandleW, GETFINALPATHNAMEBYHANDLE_FLAGS,
    };

    let handle = HANDLE(file.as_raw_handle());
    let mut buffer = vec![0u16; 512];
    loop {
        let length = unsafe {
            GetFinalPathNameByHandleW(handle, &mut buffer, GETFINALPATHNAMEBYHANDLE_FLAGS(0))
        } as usize;
        if length == 0 {
            return Err(std::io::Error::last_os_error()).context("resolve restore parent handle");
        }
        if length < buffer.len() {
            return Ok(std::path::PathBuf::from(std::ffi::OsString::from_wide(
                &buffer[..length],
            )));
        }
        buffer.resize(length + 1, 0);
    }
}

#[cfg(windows)]
pub(crate) fn open_windows_directory_lock(path: &std::path::Path) -> crate::util::error::Result<std::fs::File> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let path = to_extended_length(path);
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .map_err(windows_io_error)?;
    if handle.is_invalid() {
        return Err(std::io::Error::last_os_error()).context("open restore directory");
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(handle, &mut info) }
        .map_err(windows_io_error)?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
        bail!("restore path contains a junction or reparse point");
    }
    Ok(unsafe { std::fs::File::from_raw_handle(handle.0 as _) })
}

#[cfg(test)]
mod tests {

    #[test]
    fn lexical_normalization_resolves_dot_and_dot_dot_without_leaving_the_root() {
        for (input, want) in [
            ("/a/b/../c", "/a/c"),
            ("/a/./b/./c", "/a/b/c"),
            ("/a/b/../../../c", "/c"),
            ("/a/b/c", "/a/b/c"),
            ("/../a", "/a"),
        ] {
            assert_eq!(lexically_normalized(Path::new(input)).as_ref(), Path::new(want), "{input}");
        }
        assert!(matches!(lexically_normalized(Path::new("/a/b")), std::borrow::Cow::Borrowed(_)));
    }
    use super::*;

    #[test]
    #[cfg(windows)]
    fn normalize_for_exclusion_windows_forms() {
        let n = |s: &str| normalize_for_exclusion(Path::new(s));
        assert_eq!(n(r"C:\Pics\Raw"), r"c:\pics\raw");
        assert_eq!(n(r"C:\Pics\Raw\"), r"c:\pics\raw");
        assert_eq!(n(r"C:/Pics/Raw"), r"c:\pics\raw");
        assert_eq!(n(r"\\?\C:\Pics\Raw"), r"c:\pics\raw");
        assert_eq!(n(r"\\?\UNC\srv\share\Raw"), r"\\srv\share\raw");
    }

    #[test]
    #[cfg(not(windows))]
    fn normalize_for_exclusion_unix_forms() {
        let n = |s: &str| normalize_for_exclusion(Path::new(s));
        assert_eq!(n("/pics/Raw/"), "/pics/Raw"); // case preserved
        assert_eq!(n("/pics/with\\backslash"), "/pics/with\\backslash");
        assert_eq!(n("/"), "/");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_folder_renamed_by_case_only_still_matches_its_saved_exclusion_on_macos() {
        let saved = resolve_exclusions(Path::new("/Volumes/X"), &["/Volumes/X/private".to_string()]);
        assert_eq!(saved.len(), 1);
        assert_eq!(normalize_for_exclusion_match(Path::new("/Volumes/X/Private")), saved[0].normalized);
        let typed = resolve_exclusions(Path::new("/Volumes/x"), &["/Volumes/X/Private/".to_string()]);
        assert_eq!(typed.len(), 1, "an exclusion typed in another case than the root is kept");
        assert_eq!(normalize_for_exclusion(Path::new("/Volumes/X/Private")), "/Volumes/X/Private", "the identity key stays case-preserving");
    }

    #[test]
    fn names_a_windows_volume_cannot_store_are_recognised() {
        for bad in ["Meeting 10:30.jpg", "a|b.jpg", "what?.jpg", "x.", "trailing ", "q\"uote.jpg"] {
            assert!(!is_storable_on_windows_volume(bad), "{bad}");
        }
        assert!(is_storable_on_windows_volume("Meeting 10-30.jpg"));
        assert!(!windows_volume_name_reason().contains("os error"));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_boot_volume_keeps_posix_name_rules() {
        assert!(!volume_has_windows_name_rules(&std::env::temp_dir()));
    }

    #[test]
    fn resolve_exclusions_containment() {
        let (root, inside, inside_dup, outside) = if cfg!(windows) {
            (r"C:\Pics", r"C:\Pics\Raw\", r"c:\pics\RAW", r"D:\Other")
        } else {
            ("/pics", "/pics/raw/", "/pics/RAW", "/other")
        };
        let raw = vec![
            inside.to_string(),
            inside_dup.to_string(),
            outside.to_string(),
            root.to_string(),        // root-equal → dropped
            "relative/x".to_string(), // relative → dropped
        ];
        let resolved = resolve_exclusions(Path::new(root), &raw);
        // On Linux the "dup" differs by case and is a genuinely distinct dir.
        let expected = if cfg!(any(windows, target_os = "macos")) { 1 } else { 2 };
        assert_eq!(resolved.len(), expected);
        assert_eq!(
            resolved[0].original,
            if cfg!(windows) { r"C:\Pics\Raw" } else { "/pics/raw" }
        );
        // Prefix-boundary: excluding \Pics must not match \PicsBackup.
        let sibling = if cfg!(windows) { r"C:\PicsBackup" } else { "/picsBackup" };
        assert!(resolve_exclusions(Path::new(root), &[sibling.to_string()]).is_empty());
    }

    #[test]
    fn component_safe_matches_macos_rules() {
        assert_eq!(safe_filename_component("Mom: Vacation"), "Mom_ Vacation");
        assert_eq!(safe_filename_component("CON"), "_CON");
        assert_eq!(safe_filename_component("com1.txt"), "_com1.txt");
        assert_eq!(safe_filename_component("trip.  "), "trip");
        assert_eq!(safe_filename_component("a\tb"), "a_b");
        assert_eq!(safe_filename_component("///"), "___");
        assert_eq!(safe_filename_component(""), "_");
    }

    #[test]
    fn no_replace_rename_preserves_an_occupied_destination() {
        let root = std::env::temp_dir().join(format!(
            "fileid-no-replace-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("source");
        let destination = root.join("destination");
        std::fs::write(&source, b"source").unwrap();
        std::fs::write(&destination, b"destination").unwrap();
        let occupied = rename_no_replace(&source, &destination).unwrap_err();
        // Callers retry or report a conflict on this kind; Windows once wrapped
        // the MoveFileExW error as `Other` and lost it.
        assert_eq!(occupied.kind(), std::io::ErrorKind::AlreadyExists, "{occupied:?}");
        assert_eq!(std::fs::read(&source).unwrap(), b"source");
        assert_eq!(std::fs::read(&destination).unwrap(), b"destination");
        std::fs::remove_file(&destination).unwrap();
        rename_no_replace(&source, &destination).unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read(&destination).unwrap(), b"source");
        let _ = std::fs::remove_dir_all(root);
    }

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("fileid-{label}-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[cfg(unix)]
    fn case_insensitive(dir: &Path) -> bool {
        let probe = dir.join("CaseProbe");
        std::fs::write(&probe, b"").unwrap();
        let insensitive = dir.join("caseprobe").exists();
        std::fs::remove_file(probe).unwrap();
        insensitive
    }

    #[test]
    fn case_only_rename_keeps_the_file_on_every_volume() {
        let root = temp_root("case-rename");
        let source = root.join("Photo.JPG");
        let destination = root.join("Photo.jpg");
        std::fs::write(&source, b"pixels").unwrap();
        rename_no_replace(&source, &destination).unwrap();
        let names: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("Photo.jpg")]);
        assert_eq!(std::fs::read(&destination).unwrap(), b"pixels");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[cfg(unix)]
    fn emulated_no_replace_rename_never_clobbers() {
        use std::os::unix::fs::MetadataExt;

        let root = temp_root("emulated-rename");
        let source = root.join("source");
        let destination = root.join("destination");
        std::fs::write(&source, b"source").unwrap();
        std::fs::write(&destination, b"occupant").unwrap();
        let error = rename_no_replace_emulated(&source, &destination).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EEXIST));
        assert_eq!(std::fs::read(&source).unwrap(), b"source");
        assert_eq!(std::fs::read(&destination).unwrap(), b"occupant");

        std::fs::remove_file(&destination).unwrap();
        std::fs::hard_link(&source, &destination).unwrap();
        assert!(rename_no_replace_emulated(&source, &destination).is_err());
        assert!(source.exists() && destination.exists());
        assert_eq!(std::fs::metadata(&source).unwrap().nlink(), 2);
        std::fs::remove_file(&destination).unwrap();

        let source_identity = std::fs::metadata(&source).unwrap().ino();
        rename_no_replace_emulated(&source, &destination).unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::metadata(&destination).unwrap().ino(), source_identity);
        assert_eq!(std::fs::read(&destination).unwrap(), b"source");

        let missing = root.join("missing");
        let target = root.join("target");
        assert!(rename_no_replace_emulated(&missing, &target).is_err());
        assert!(!target.exists());

        if case_insensitive(&root) {
            let upper = root.join("DESTINATION");
            rename_no_replace_emulated(&destination, &upper).unwrap();
            assert_eq!(std::fs::read(&upper).unwrap(), b"source");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Point FILEID_TEST_NO_EXCL_DIR at a directory on a volume without a
    /// no-replace rename flag (an exFAT image on macOS, NFS on Linux) to check
    /// the fallback end to end. Skipped when unset.
    #[test]
    #[cfg(unix)]
    fn no_replace_rename_on_a_volume_without_the_flag() {
        let Some(parent) = std::env::var_os("FILEID_TEST_NO_EXCL_DIR") else {
            return;
        };
        let root = Path::new(&parent).join(format!("fileid-no-excl-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let source = root.join("a.txt");
        let occupant = root.join("b.txt");
        std::fs::write(&source, b"a").unwrap();
        std::fs::write(&occupant, b"b").unwrap();
        assert_eq!(
            rename_no_replace(&source, &occupant).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        rename_no_replace(&source, &root.join("sub/a.txt")).unwrap();
        assert_eq!(std::fs::read(root.join("sub/a.txt")).unwrap(), b"a");
        assert_eq!(std::fs::read(&occupant).unwrap(), b"b");
        rename_no_replace(&root.join("sub/a.txt"), &root.join("sub/A.txt")).unwrap();
        assert_eq!(std::fs::read(root.join("sub/A.txt")).unwrap(), b"a");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn posix_names_accept_what_the_filesystem_allows() {
        for name in [
            "Meeting 10:30 notes.jpg",
            "shot \"final\".jpg",
            "a|b.jpg",
            "who?.jpg",
            "trail dot..jpg",
            "trailing space .jpg ",
            " leading.jpg",
            "CON.jpg",
            "NUL",
            "a<b>c*d.txt",
        ] {
            assert!(is_safe_posix_filename(name), "{name}");
        }
    }

    #[test]
    fn posix_names_reject_separators_dots_and_control_characters() {
        for name in ["", ".", "..", "a/b", "/abs", "back\\slash.jpg", "new\nline.jpg", "tab\t.jpg", "nul\0.jpg"] {
            assert!(!is_safe_posix_filename(name), "{name:?}");
        }
    }

    #[test]
    fn this_platform_picks_its_own_rules() {
        assert_eq!(is_safe_filename("a:b.jpg"), !cfg!(windows));
        assert_eq!(is_safe_filename("CON.jpg"), !cfg!(windows));
        assert!(is_safe_filename("photo.jpg"));
        assert!(!is_safe_filename("a/b"));
    }

    #[test]
    fn safe_filenames_accepted() {
        assert!(is_safe_windows_filename("photo.jpg"));
        assert!(is_safe_windows_filename("My Vacation Photo (2024).heic"));
        assert!(is_safe_windows_filename("a"));
    }

    #[test]
    fn traversal_rejected() {
        assert!(!is_safe_windows_filename(".."));
        assert!(!is_safe_windows_filename("."));
        assert!(!is_safe_windows_filename("../etc/passwd"));
        assert!(!is_safe_windows_filename("..\\windows\\system32"));
        assert!(!is_safe_windows_filename("a/b"));
        assert!(!is_safe_windows_filename("a\\b"));
        assert!(!is_safe_windows_filename("/abs"));
        assert!(!is_safe_windows_filename("\\abs"));
        assert!(!is_safe_windows_filename("C:\\evil.exe"));
        assert!(!is_safe_windows_filename("\\\\unc\\share\\evil.exe"));
        assert!(!is_safe_windows_filename(""));
        assert!(!is_safe_windows_filename("  "));
        assert!(!is_safe_windows_filename(" leading-space.jpg"));
        assert!(!is_safe_windows_filename("trailing-space.jpg "));
        assert!(!is_safe_windows_filename("photo.jpg:evil"));
        assert!(!is_safe_windows_filename("a:b"));
        assert!(!is_safe_windows_filename("a<b"));
        assert!(!is_safe_windows_filename("a>b"));
        assert!(!is_safe_windows_filename("a|b"));
        assert!(!is_safe_windows_filename("a?b"));
        assert!(!is_safe_windows_filename("a*b"));
        assert!(!is_safe_windows_filename("a\"b"));
        for device in ["NUL .txt", "con  .jpg", "CONIN$", "conout$.log", "COM\u{b9}", "lpt\u{b3}.txt"] {
            assert!(!is_safe_windows_filename(device), "{device}");
        }
        assert!(is_safe_windows_filename("console.txt"));
        assert!(is_safe_windows_filename("COM10.txt"));
    }

    #[test]
    fn any_string_with_slash_is_rejected() {
        use crate::util::prop::ALNUM;
        let property = |s: &String| {
            if s.contains('/') || s.contains('\\') {
                assert!(!is_safe_windows_filename(s));
            }
        };
        property(&"A\\".to_owned());
        let alphabet = format!("{ALNUM}./\\");
        crate::util::prop::check("any_string_with_slash_is_rejected", 256, |g| g.string(&alphabet, 1..=40), property);
    }

    // Any leading or trailing whitespace must be rejected: Windows
    // resolves "name " vs. "name" to different paths and the trim
    // mismatch is exactly the bait for filesystem-rename ambiguity.
    #[test]
    fn leading_or_trailing_whitespace_rejected() {
        use crate::util::prop::ALNUM;
        let alphabet = format!("{ALNUM}_");
        // Reserved device names are rejected by a separate rule.
        let is_device = |inner: &str| {
            let upper = inner.to_uppercase();
            matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                || (upper.len() == 4 && (upper.starts_with("COM") || upper.starts_with("LPT")) && upper.as_bytes()[3].is_ascii_digit())
        };
        crate::util::prop::check(
            "leading_or_trailing_whitespace_rejected",
            256,
            |g| {
                let inner = loop {
                    let inner = g.string(&alphabet, 1..=20);
                    if !is_device(&inner) {
                        break inner;
                    }
                };
                (g.string(" ", 0..=3), inner, g.string(" ", 0..=3))
            },
            |(prefix, inner, suffix)| {
                let s = format!("{prefix}{inner}{suffix}");
                if !prefix.is_empty() || !suffix.is_empty() {
                    assert!(!is_safe_windows_filename(&s));
                } else {
                    assert!(is_safe_windows_filename(&s));
                }
            },
        );
    }

    // Case folding follows the filesystem: on case-INSENSITIVE volumes `C:\Users\Foo` and `c:\users\foo` must hash equal (no duplicate row after an Explorer rename); on case-SENSITIVE Linux, case-distinct paths must hash differently (else one shadows the other on UPSERT).
    #[test]
    fn stable_path_hash_case_sensitivity() {
        use crate::util::prop::ALNUM;
        let alphabet = format!("{ALNUM}_./\\");
        crate::util::prop::check(
            "stable_path_hash_case_sensitivity",
            256,
            |g| g.string(&alphabet, 1..=80),
            |s| {
                let lower = s.to_ascii_lowercase();
                let upper = s.to_ascii_uppercase();
                if cfg!(target_os = "linux") {
                    assert_eq!(stable_path_hash(&lower) == stable_path_hash(&upper), lower == upper);
                } else {
                    assert_eq!(stable_path_hash(&lower), stable_path_hash(&upper));
                }
            },
        );
    }

    #[test]
    fn stable_path_hash_is_deterministic() {
        crate::util::prop::check(
            "stable_path_hash_is_deterministic",
            256,
            |g| g.non_control_string(1..=200),
            |s| assert_eq!(stable_path_hash(s), stable_path_hash(s)),
        );
    }

    #[test]
    fn reserved_device_names_are_rejected() {
        use crate::util::prop::{DIGITS, LOWER};
        crate::util::prop::check(
            "reserved_device_names_are_rejected",
            256,
            |g| {
                let mut stem = g.pick(&["CON", "PRN", "AUX", "NUL", "COM", "LPT"]).to_owned();
                if stem == "COM" || stem == "LPT" {
                    stem.push_str(&g.string(DIGITS, 1..=1));
                }
                let ext = g.bool().then(|| g.string(LOWER, 1..=4));
                (stem, g.range(0..=3), ext)
            },
            |(stem, case, ext)| {
                let normalized: String = match case {
                    0 => stem.to_ascii_lowercase(),
                    1 => stem.to_ascii_uppercase(),
                    _ => stem.chars().enumerate().map(|(i, c)| if i % 2 == 0 { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }).collect(),
                };
                let name = if let Some(e) = ext { format!("{normalized}.{e}") } else { normalized };
                assert!(!is_safe_windows_filename(&name), "reserved name {name} must be rejected");
            },
        );
    }

    /// Pin: `files.path_hash` values already stored in users' catalogs depend on DefaultHasher's algorithm; this fails if it ever changes.
    ///
    /// Linux is excluded: its case-sensitive filesystems make `stable_path_hash` preserve case (see `stable_path_hash_case_sensitivity`), and DBs are never shared across OSes.
    #[test]
    #[cfg(not(target_os = "linux"))]
    fn stable_path_hash_pinned_vectors() {
        assert_eq!(stable_path_hash(""), 3_476_900_567_878_811_119);
        assert_eq!(stable_path_hash("a"), 8_186_225_505_942_432_243);
        assert_eq!(
            stable_path_hash("/Users/adam/Photos/IMG_0001.JPG"),
            -6_847_549_264_798_039_763
        );
        assert_eq!(
            stable_path_hash("C:\\Users\\Adam\\Pictures\\Photo.JPG"),
            -5_418_614_373_936_508_534
        );
        assert_eq!(
            stable_path_hash("/Users/ådam/Désktop/Café.jpg"),
            6_025_210_603_525_090_388
        );
        assert_eq!(
            stable_path_hash("/Users/adam/Photos/家族写真.jpg"),
            -1_257_796_233_084_950_905
        );
        assert_eq!(
            stable_path_hash(
                "/Users/adam/Library/Mobile Documents/com~apple~CloudDocs/Tax 2024 (final).pdf"
            ),
            1_387_562_067_336_403_736
        );
    }

    // SEC-7: the trash-restore containment check uses `Path::starts_with` on canonicalized PathBufs, which treats UNC paths component-wise: a restore target under an authorized UNC root must be ACCEPTED and one outside REJECTED.
    #[test]
    #[cfg(windows)]
    fn unc_path_containment_starts_with_matches_when_nested() {
        let root = std::path::PathBuf::from(r"\\srv\share\user");
        let inside = std::path::PathBuf::from(r"\\srv\share\user\photos\trip.jpg");
        let outside = std::path::PathBuf::from(r"\\srv\share\other-user\file.jpg");
        let elsewhere = std::path::PathBuf::from(r"C:\Users\u\file.jpg");

        assert!(inside.starts_with(&root), "nested UNC path must be inside root");
        assert!(!outside.starts_with(&root), "different UNC share-leaf must NOT match root");
        assert!(!elsewhere.starts_with(&root), "drive-letter path must NOT match UNC root");
    }

    /// SEC-7 cross-server UNC paths must not collide. `\\srv1\share\x` is
    /// NOT inside `\\srv2\share\x` even though the trailing components
    /// match exactly.
    #[test]
    #[cfg(windows)]
    fn unc_paths_with_different_servers_dont_collide() {
        let root_srv1 = std::path::PathBuf::from(r"\\srv1\share");
        let path_srv2 = std::path::PathBuf::from(r"\\srv2\share\file.jpg");
        assert!(!path_srv2.starts_with(&root_srv1));
    }

    #[test]
    #[cfg(windows)]
    fn extended_length_roundtrip_drive() {
        let p = Path::new(r"C:\Users\me\pic.jpg");
        let ext = to_extended_length(p);
        assert_eq!(ext.as_os_str().to_string_lossy(), r"\\?\C:\Users\me\pic.jpg");
        assert_eq!(strip_extended_length(&ext), p.to_path_buf());
    }

    #[test]
    #[cfg(windows)]
    fn extended_length_roundtrip_unc() {
        let p = Path::new(r"\\server\share\dir\file.png");
        let ext = to_extended_length(p);
        assert_eq!(ext.as_os_str().to_string_lossy(), r"\\?\UNC\server\share\dir\file.png");
        assert_eq!(strip_extended_length(&ext), p.to_path_buf());
    }

    #[test]
    #[cfg(windows)]
    fn extended_length_idempotent_and_passthrough() {
        let v = Path::new(r"\\?\C:\a\b");
        assert_eq!(to_extended_length(v), v.to_path_buf());
        let rel = Path::new(r"sub\file.jpg");
        assert_eq!(to_extended_length(rel), rel.to_path_buf());
        let plain = Path::new(r"C:\a\b");
        assert_eq!(strip_extended_length(plain), plain.to_path_buf());
    }

    /// Deeper than MAX_PATH: the engine has no long-path manifest, so every
    /// raw Win32 call must go through the verbatim form.
    #[test]
    #[cfg(windows)]
    fn long_paths_rename_move_and_identify() {
        let root = temp_root("long-path");
        let mut deep = root.clone();
        while deep.as_os_str().len() < 300 {
            deep.push("a-directory-name-that-is-long");
        }
        std::fs::create_dir_all(&deep).unwrap();
        let source = deep.join("source.jpg");
        let renamed = deep.join("renamed.jpg");
        std::fs::write(&source, b"pixels").unwrap();
        assert!(source.as_os_str().len() > 260);
        let identity = crate::platform::file_identity(&source).expect("long-path identity");
        rename_no_replace(&source, &renamed).unwrap();
        assert_eq!(crate::platform::file_identity(&renamed), Some(identity));
        std::fs::write(&source, b"occupant").unwrap();
        assert_eq!(
            rename_no_replace(&renamed, &source).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        let moved = deep.join("moved.jpg");
        crate::util::file_move::move_no_clobber(&renamed, &moved, || Ok(())).unwrap();
        assert_eq!(std::fs::read(&moved).unwrap(), b"pixels");
        let _ = std::fs::remove_dir_all(to_extended_length(&root));
    }

    /// Case-insensitive collision, a read-only source and a file another
    /// process holds open without sharing.
    #[test]
    #[cfg(windows)]
    fn windows_collisions_attributes_and_locks() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = temp_root("win-attrs");
        let source = root.join("a.txt");
        let occupant = root.join("b.txt");
        std::fs::write(&source, b"a").unwrap();
        std::fs::write(&occupant, b"b").unwrap();
        let error = rename_no_replace(&source, &root.join("B.TXT")).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists, "{error:?}");
        assert_eq!(std::fs::read(&occupant).unwrap(), b"b");

        let mut permissions = std::fs::metadata(&source).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&source, permissions).unwrap();
        let read_only = root.join("read-only.txt");
        rename_no_replace(&source, &read_only).unwrap();
        assert!(std::fs::metadata(&read_only).unwrap().permissions().readonly());

        let locked = root.join("locked.txt");
        std::fs::write(&locked, b"locked").unwrap();
        let holder = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        let error = rename_no_replace(&locked, &root.join("unlocked.txt")).unwrap_err();
        // ERROR_SHARING_VIOLATION: tagging treats 32/33 as transient.
        assert_eq!(error.raw_os_error(), Some(32), "{error:?}");
        drop(holder);
        assert_eq!(std::fs::read(&locked).unwrap(), b"locked");

        let mut permissions = std::fs::metadata(&read_only).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&read_only, permissions).unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[cfg(windows)]
    fn extended_length_normalizes_forward_slashes() {
        let p = Path::new("C:/Users/me/pic.jpg");
        assert_eq!(
            to_extended_length(p).as_os_str().to_string_lossy(),
            r"\\?\C:\Users\me\pic.jpg"
        );
    }
}
