//! Library roots as the catalog records them: when a scan started and finished, whether the root is reachable, and the
//! path prefixes that select the files under one.

use std::path::Path;

pub(crate) const HIDDEN_ROW_MESSAGE: &str = "File is no longer present under the completed scan root.";

/// Lists `root` among the library's scanned locations and marks its scan as running.
pub fn record_library_root_started(conn: &fileid_sqlite::Connection, root: &Path, started_unix: f64, display: Option<&str>) -> fileid_sqlite::Result<()> {
    conn.execute(
        "INSERT INTO library_roots(path,display,kind,added_at,last_status) VALUES(?1,COALESCE(?4,?1),?2,?3,'running') \
         ON CONFLICT(path) DO UPDATE SET last_status='running', display=COALESCE(?4,display)",
        fileid_sqlite::params![root.to_string_lossy(), library_root_kind(root), started_unix, display],
    )
    .map(|_| ())
}

pub fn record_library_root_finished(conn: &fileid_sqlite::Connection, root: &Path, completed_unix: f64, status: &str) -> fileid_sqlite::Result<()> {
    conn.execute(
        "UPDATE library_roots SET last_scan_at=?1,last_status=?2 WHERE path=?3",
        fileid_sqlite::params![completed_unix, status, root.to_string_lossy()],
    )
    .map(|_| ())
}

fn library_root_kind(root: &Path) -> &'static str {
    let text = root.to_string_lossy();
    if text.starts_with("\\\\") {
        return "network";
    }
    #[cfg(windows)]
    match crate::platform::storage_type_for_path(root) {
        crate::platform::StorageType::Network => return "network",
        crate::platform::StorageType::Removable => return "external",
        _ => {}
    }
    if external_mount_prefix(&text) { "external" } else { "internal" }
}

fn external_mount_prefix(text: &str) -> bool {
    ["/Volumes/", "/media/", "/run/media/"].iter().any(|prefix| text.starts_with(prefix))
}

/// False when the scan root cannot be trusted to reflect the library: missing, not a directory, empty or unreadable, or (macOS) a leftover
/// `/Volumes/<name>` folder on the boot volume after the drive was unplugged.
pub fn scan_root_reachable(root: &Path) -> bool {
    root_is_trustworthy(root, &device_of)
}

#[cfg(target_os = "macos")]
fn device_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|meta| meta.dev())
}

#[cfg(not(target_os = "macos"))]
fn device_of(_path: &Path) -> Option<u64> {
    None
}

/// `device_of` is the seam for the mount-point check (see [`is_unmounted_volume_stub`]).
fn root_is_trustworthy(root: &Path, device_of: &dyn Fn(&Path) -> Option<u64>) -> bool {
    if !root.is_dir() {
        return false;
    }
    if !std::fs::read_dir(root).is_ok_and(|mut entries| entries.next().is_some()) {
        return false;
    }
    !(cfg!(target_os = "macos") && is_unmounted_volume_stub(root, device_of))
}

/// A folder under `/Volumes` that sits on the same device as `/Volumes` itself is not a
/// mounted drive: macOS leaves it behind when a drive is unplugged. A symlink there (the
/// boot volume's own entry) is not a stub.
fn is_unmounted_volume_stub(root: &Path, device_of: &dyn Fn(&Path) -> Option<u64>) -> bool {
    let volumes = Path::new("/Volumes");
    if root == volumes || !root.starts_with(volumes) {
        return false;
    }
    if std::fs::canonicalize(root).is_ok_and(|resolved| resolved != root) {
        return false;
    }
    matches!((device_of(root), device_of(volumes)), (Some(here), Some(there)) if here == there)
}

pub(crate) fn root_descendant_prefix(root: &Path) -> String {
    let mut prefix = root.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
    prefix.push(std::path::MAIN_SEPARATOR);
    prefix
}

/// Exclusive upper bound for a sargable prefix range: `prefix` with its last
/// Unicode scalar incremented, so `path_text >= prefix AND path_text < upper`
/// selects exactly the rows `LIKE 'prefix%'` would (BINARY collation). Returns
/// None when no finite bound exists.
pub(crate) fn prefix_upper_bound(prefix: &str) -> Option<String> {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        let mut cp = last as u32 + 1;
        // Jump the UTF-16 surrogate gap; those code points are not scalars.
        if (0xD800..=0xDFFF).contains(&cp) {
            cp = 0xE000;
        }
        if let Some(next) = char::from_u32(cp) {
            chars.push(next);
            return Some(chars.iter().collect());
        }
        // cp > 0x10FFFF (last was char::MAX) — carry into the previous char.
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removable_mount_roots_are_filed_as_external() {
        assert!(external_mount_prefix("/media/me/USB"));
        assert!(external_mount_prefix("/run/media/me/USB"));
        assert!(external_mount_prefix("/Volumes/Photos"));
        assert!(!external_mount_prefix("/home/me/Pictures"));
        assert!(!external_mount_prefix("/mnt/c/Users"));
    }

    #[test]
    fn a_scan_root_must_exist_be_a_folder_and_list_something() {
        let dir = std::env::temp_dir().join(format!("fileid-root-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let no_device = |_: &Path| None;
        assert!(!root_is_trustworthy(&dir.join("missing"), &no_device), "missing");
        let file = dir.join("file.txt");
        std::fs::write(&file, b"x").unwrap();
        assert!(!root_is_trustworthy(&file, &no_device), "a file");
        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(!root_is_trustworthy(&empty, &no_device), "empty");
        assert!(root_is_trustworthy(&dir, &no_device), "a folder with entries");
        assert!(scan_root_reachable(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_leftover_volumes_folder_on_the_boot_device_is_a_stub() {
        let same = |_: &Path| Some(7);
        let mounted = |path: &Path| Some(if path == Path::new("/Volumes") { 7 } else { 9 });
        let root = Path::new("/Volumes/Stub/Photos");
        assert!(is_unmounted_volume_stub(root, &same));
        assert!(!is_unmounted_volume_stub(root, &mounted), "a mounted drive has its own device");
        assert!(!is_unmounted_volume_stub(Path::new("/Users/me/Photos"), &same), "only /Volumes");
        assert!(!is_unmounted_volume_stub(Path::new("/Volumes"), &same));
        assert!(!is_unmounted_volume_stub(root, &|_: &Path| None), "no device: do not guess");
    }

    /// The prefix upper bound must select exactly the rows `LIKE 'prefix%'` would under BINARY collation, i.e. lo <= x < hi iff x starts with prefix.
    #[test]
    fn prefix_upper_bound_brackets_the_prefix() {
        let lo = r"C:\Users\a\Photos";
        let hi = prefix_upper_bound(lo).unwrap();
        assert!(lo < hi.as_str(), "lo must sort before hi");
        let child = r"C:\Users\a\Photos\2024\img.jpg";
        assert!(lo <= child && child < hi.as_str());
        let sibling = r"C:\Users\a\Pictures\x.jpg";
        assert!(!(lo <= sibling && sibling < hi.as_str()));
        assert_eq!(prefix_upper_bound(""), None);
        assert_eq!(prefix_upper_bound("abc").as_deref(), Some("abd"));
    }

}
