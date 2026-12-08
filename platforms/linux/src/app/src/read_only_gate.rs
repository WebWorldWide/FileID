// Prefix gate for cataloged paths whose library root is read-only. Views disable (never hide)
// write actions when every target is read-only; the engine remains the authority and refuses
// writes itself even if a path was missed.

use std::cell::RefCell;
use std::rc::Rc;

use fileid_engine::ipc::{CommandPayload, LibraryRoot, ListRootsPayload};

use crate::engine_client::EngineClient;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    path: String,
    name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadOnlyGate {
    entries: Vec<Entry>,
}

impl ReadOnlyGate {
    pub fn from_roots(roots: &[LibraryRoot]) -> Self {
        let mut entries: Vec<Entry> = roots
            .iter()
            .filter(|root| root.read_only == Some(true))
            .map(|root| {
                let path = trimmed(&root.path);
                let name = if !root.display.trim().is_empty() {
                    root.display.clone()
                } else {
                    std::path::Path::new(&path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&path)
                        .to_owned()
                };
                Entry { path, name }
            })
            .collect();
        entries.sort_by_key(|a| std::cmp::Reverse(a.path.len()));
        Self { entries }
    }

    pub fn drive(&self, path: &str) -> Option<&str> {
        let path = trimmed(path);
        self.entries.iter().find_map(|entry| {
            let matches = if entry.path == "/" {
                path.starts_with('/')
            } else {
                path == entry.path
                    || path
                        .strip_prefix(&entry.path)
                        .is_some_and(|rest| rest.starts_with('/'))
            };
            matches.then_some(entry.name.as_str())
        })
    }

    pub fn sentence(drive: &str) -> String {
        format!(
            "{drive} is read-only. FileID can show and search these files, but can't move or delete them."
        )
    }

    /// The reason sentence when there is at least one target and every one is read-only; `None` when any can be changed.
    pub fn reason_if_all<'a>(&self, paths: impl IntoIterator<Item = &'a str>) -> Option<String> {
        let mut first_drive: Option<&str> = None;
        for path in paths {
            let drive = self.drive(path)?;
            if first_drive.is_none() {
                first_drive = Some(drive);
            }
        }
        first_drive.map(Self::sentence)
    }
}

pub fn request_roots(engine: &Rc<RefCell<EngineClient>>, request_id: &str) {
    let ready = engine.borrow().is_ready();
    if !ready {
        return;
    }
    let _ = engine
        .borrow_mut()
        .send(CommandPayload::ListRoots(ListRootsPayload {
            request_id: request_id.to_owned(),
        }));
}

fn trimmed(path: &str) -> String {
    let mut s = path.to_owned();
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(path: &str, display: &str, read_only: Option<bool>) -> LibraryRoot {
        LibraryRoot {
            id: 1,
            path: path.to_owned(),
            display: display.to_owned(),
            kind: "external".to_owned(),
            enabled: true,
            online: true,
            file_count: 10,
            total_bytes: 1024,
            last_scan_at: None,
            last_status: None,
            read_only,
        }
    }

    #[test]
    fn reason_is_none_for_empty_or_writable_targets() {
        let gate = ReadOnlyGate::from_roots(&[
            root("/mnt/adlon/", "Adlon", Some(true)),
            root("/home/user/Photos", "Photos", Some(false)),
            root("/home/user/Docs", "Docs", None),
        ]);
        assert_eq!(gate.reason_if_all(std::iter::empty::<&str>()), None);
        assert_eq!(gate.reason_if_all(["/home/user/Photos/a.jpg"]), None);
        assert_eq!(gate.reason_if_all(["/home/user/Docs/b.pdf"]), None);
        assert_eq!(
            gate.reason_if_all(["/mnt/adlon/Camera/a.jpg", "/home/user/Photos/b.jpg"]),
            None
        );
    }

    #[test]
    fn enforces_segment_boundaries_and_prefers_longest_prefix() {
        let gate = ReadOnlyGate::from_roots(&[
            root("/mnt/adlon", "Adlon", Some(true)),
            root("/mnt/adlon/Sub///", "SubDrive", Some(true)),
        ]);
        assert_eq!(gate.drive("/mnt/adlon"), Some("Adlon"));
        assert_eq!(gate.drive("/mnt/adlon/Camera/IMG_1.CR2"), Some("Adlon"));
        assert_eq!(gate.drive("/mnt/adlon/Sub/note.txt"), Some("SubDrive"));
        assert_eq!(gate.drive("/mnt/adlon2/other.jpg"), None);
    }

    #[test]
    fn returns_sentence_when_all_targets_are_read_only() {
        let gate = ReadOnlyGate::from_roots(&[root("/Volumes/Adlon", "Adlon", Some(true))]);
        assert_eq!(
            gate.reason_if_all(["/Volumes/Adlon/a.jpg", "/Volumes/Adlon/Camera/b.jpg"]),
            Some(ReadOnlyGate::sentence("Adlon"))
        );
    }
}
