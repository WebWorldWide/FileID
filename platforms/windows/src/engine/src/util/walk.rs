// A parallel directory walker: worker threads read directories from a shared stack, run the caller's per-directory hook (pruning and per-file work happen there, in parallel), and hand the surviving files to one consuming iterator. Symlinks are never followed, except that a root which is itself a symlink is listed as a single child of its parent, exactly like any other child (the hook decides what that means).

use std::ffi::OsString;
use std::fs::FileType;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

/// Batches in flight per worker before a worker blocks on the consumer.
const BATCHES_PER_WORKER: usize = 4;
/// A worker sends its items once it has gathered this many, or when it runs out of directories to read.
const OUTBOX_ITEMS: usize = 256;

pub(crate) struct Child<S> {
    pub name: OsString,
    pub file_type: FileType,
    pub state: S,
}

#[derive(Debug)]
pub(crate) struct WalkError {
    path: Option<PathBuf>,
    source: io::Error,
}

impl WalkError {
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn kind(&self) -> io::ErrorKind {
        self.source.kind()
    }
}

pub(crate) enum WalkItem<S> {
    /// A non-directory child that survived the hook.
    File(S),
    /// One child of a directory could not be read.
    ChildError(WalkError),
    /// A directory could not be listed; everything under it is unseen.
    ListError(WalkError),
}

type Hook<S> = dyn Fn(&Path, &mut Vec<Child<S>>) + Send + Sync;

struct Pending {
    dirs: Vec<PathBuf>,
    in_flight: usize,
}

struct Shared<S> {
    pending: Mutex<Pending>,
    wake: Condvar,
    stop: AtomicBool,
    hook: Box<Hook<S>>,
}

pub(crate) struct Walk<S: Send + 'static> {
    shared: Arc<Shared<S>>,
    batches: Option<Receiver<Vec<WalkItem<S>>>>,
    current: std::vec::IntoIter<WalkItem<S>>,
    workers: Vec<JoinHandle<()>>,
}

impl<S: Default + Send + 'static> Walk<S> {
    /// `hook` sees every directory's children after they are listed and may remove or annotate them; directories it leaves in place are descended. It also sees `root` itself as the only child of its parent, so root-level filters apply to the root.
    pub fn new(
        root: &Path,
        threads: usize,
        hook: impl Fn(&Path, &mut Vec<Child<S>>) + Send + Sync + 'static,
    ) -> Self {
        let threads = threads.max(1);
        let shared = Arc::new(Shared {
            pending: Mutex::new(Pending { dirs: Vec::new(), in_flight: 0 }),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
            hook: Box::new(hook),
        });
        let (sender, receiver) = sync_channel(threads * BATCHES_PER_WORKER);
        let mut first_batch = Vec::new();
        let mut root_dir = None;
        match std::fs::symlink_metadata(root) {
            Err(source) => first_batch.push(WalkItem::ChildError(WalkError { path: Some(root.to_path_buf()), source })),
            Ok(metadata) => {
                let parent = root.parent().unwrap_or(Path::new(""));
                let name = root.file_name().unwrap_or(root.as_os_str()).to_owned();
                let mut children = vec![Child { name, file_type: metadata.file_type(), state: S::default() }];
                (shared.hook)(parent, &mut children);
                for child in children {
                    if child.file_type.is_dir() {
                        root_dir = Some(root.to_path_buf());
                    } else {
                        first_batch.push(WalkItem::File(child.state));
                    }
                }
            }
        }
        if let Some(dir) = root_dir {
            shared.pending.lock().unwrap_or_else(|e| e.into_inner()).dirs.push(dir);
        }
        let workers = (0..threads)
            .map(|index| {
                let shared = shared.clone();
                let sender = sender.clone();
                std::thread::Builder::new()
                    .name(format!("walk-{index}"))
                    .spawn(move || work(&shared, &sender))
                    .expect("spawn walk worker")
            })
            .collect();
        Self { shared, batches: Some(receiver), current: first_batch.into_iter(), workers }
    }
}

impl<S: Send + 'static> Iterator for Walk<S> {
    type Item = WalkItem<S>;

    fn next(&mut self) -> Option<WalkItem<S>> {
        loop {
            if let Some(item) = self.current.next() {
                return Some(item);
            }
            match self.batches.as_ref()?.recv() {
                Ok(batch) => self.current = batch.into_iter(),
                Err(_) => {
                    self.finish();
                    return None;
                }
            }
        }
    }
}

impl<S: Send + 'static> Walk<S> {
    /// A worker panic must fail the walk, not read as a clean, shorter one.
    fn finish(&mut self) {
        self.batches = None;
        for worker in self.workers.drain(..) {
            if let Err(panic) = worker.join() {
                std::panic::resume_unwind(panic);
            }
        }
    }
}

impl<S: Send + 'static> Drop for Walk<S> {
    fn drop(&mut self) {
        self.batches = None;
        self.shared.stop.store(true, Ordering::Release);
        self.shared.wake.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

struct StopOnPanic<'a, S>(&'a Shared<S>);

impl<S> Drop for StopOnPanic<'_, S> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.stop.store(true, Ordering::Release);
            self.0.wake.notify_all();
        }
    }
}

fn work<S: Default + Send + 'static>(shared: &Shared<S>, sender: &SyncSender<Vec<WalkItem<S>>>) {
    let _guard = StopOnPanic(shared);
    let mut outbox = Vec::with_capacity(OUTBOX_ITEMS);
    let mut next = take_dir(shared, sender, &mut outbox);
    while let Some(dir) = next {
        let subdirs = read_dir(shared, &dir, &mut outbox);
        let aborted = outbox.len() >= OUTBOX_ITEMS && !flush(sender, &mut outbox);
        next = finish_dir(shared, sender, &mut outbox, subdirs, aborted);
    }
}

/// Sends the gathered items to the consumer; false when the consumer is gone.
fn flush<S>(sender: &SyncSender<Vec<WalkItem<S>>>, outbox: &mut Vec<WalkItem<S>>) -> bool {
    outbox.is_empty() || sender.send(std::mem::replace(outbox, Vec::with_capacity(OUTBOX_ITEMS))).is_ok()
}

/// Records that a directory is done and returns the next one to read. The worker keeps one of the new subdirectories
/// for itself, which saves a round trip through the shared stack, and offers the rest to idle workers.
fn finish_dir<S>(
    shared: &Shared<S>,
    sender: &SyncSender<Vec<WalkItem<S>>>,
    outbox: &mut Vec<WalkItem<S>>,
    mut subdirs: Vec<PathBuf>,
    aborted: bool,
) -> Option<PathBuf> {
    let mut pending = shared.pending.lock().unwrap_or_else(|e| e.into_inner());
    if aborted {
        shared.stop.store(true, Ordering::Release);
    }
    if shared.stop.load(Ordering::Acquire) {
        pending.in_flight -= 1;
        shared.wake.notify_all();
        return None;
    }
    let own = subdirs.pop();
    let offered = subdirs.len();
    pending.dirs.extend(subdirs);
    if let Some(dir) = own {
        for _ in 0..offered {
            shared.wake.notify_one();
        }
        return Some(dir);
    }
    pending.in_flight -= 1;
    take_dir_locked(shared, sender, outbox, pending)
}

fn take_dir<S>(shared: &Shared<S>, sender: &SyncSender<Vec<WalkItem<S>>>, outbox: &mut Vec<WalkItem<S>>) -> Option<PathBuf> {
    take_dir_locked(shared, sender, outbox, shared.pending.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Pops the next directory. A worker with nothing to read hands over what it has gathered before it waits, so the
/// consumer never idles behind items held by a sleeping worker.
fn take_dir_locked<'a, S>(
    shared: &'a Shared<S>,
    sender: &SyncSender<Vec<WalkItem<S>>>,
    outbox: &mut Vec<WalkItem<S>>,
    mut pending: MutexGuard<'a, Pending>,
) -> Option<PathBuf> {
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return None;
        }
        if let Some(dir) = pending.dirs.pop() {
            pending.in_flight += 1;
            return Some(dir);
        }
        if !outbox.is_empty() {
            drop(pending);
            if !flush(sender, outbox) {
                shared.stop.store(true, Ordering::Release);
                shared.wake.notify_all();
                return None;
            }
            pending = shared.pending.lock().unwrap_or_else(|e| e.into_inner());
            continue;
        }
        if pending.in_flight == 0 {
            shared.wake.notify_all();
            return None;
        }
        pending = shared.wake.wait(pending).unwrap_or_else(|e| e.into_inner());
    }
}

fn read_dir<S: Default>(shared: &Shared<S>, dir: &Path, items: &mut Vec<WalkItem<S>>) -> Vec<PathBuf> {
    let listing = match std::fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(source) => {
            items.push(WalkItem::ListError(WalkError { path: Some(dir.to_path_buf()), source }));
            return Vec::new();
        }
    };
    let mut children = Vec::new();
    for entry in listing {
        let entry = match entry {
            Ok(entry) => entry,
            Err(source) => {
                items.push(WalkItem::ChildError(WalkError { path: None, source }));
                continue;
            }
        };
        match entry.file_type() {
            Ok(file_type) => children.push(Child { name: entry.file_name(), file_type, state: S::default() }),
            Err(source) => items.push(WalkItem::ChildError(WalkError { path: Some(entry.path()), source })),
        }
    }
    (shared.hook)(dir, &mut children);
    let mut subdirs = Vec::new();
    for child in children {
        if child.file_type.is_dir() {
            subdirs.push(dir.join(child.name));
        } else {
            items.push(WalkItem::File(child.state));
        }
    }
    subdirs
}

/// Every entry below `root` down to `max_depth` levels (its children are level 1), without following symlinks, in no particular order. With `strict` the first directory that cannot be read is an error; otherwise it is skipped.
pub(crate) fn entries(root: &Path, max_depth: usize, strict: bool) -> io::Result<Vec<(PathBuf, FileType)>> {
    let mut out = Vec::new();
    let mut pending = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = pending.pop() {
        if depth >= max_depth {
            continue;
        }
        let listing = match std::fs::read_dir(&dir) {
            Ok(listing) => listing,
            Err(error) if strict => return Err(error),
            Err(_) => continue,
        };
        for entry in listing {
            let (path, file_type) = match entry.and_then(|entry| Ok((entry.path(), entry.file_type()?))) {
                Ok(item) => item,
                Err(error) if strict => return Err(error),
                Err(_) => continue,
            };
            if file_type.is_dir() {
                pending.push((path.clone(), depth + 1));
            }
            out.push((path, file_type));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    struct TempDir(PathBuf);

    impl TempDir {
        fn path(&self) -> &Path {
            &self.0
        }

        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!("fileid-walk-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn collect(root: &Path, threads: usize, prune: &'static str) -> (BTreeSet<String>, usize, usize) {
        let walk = Walk::<Option<String>>::new(root, threads, move |dir, children| {
            children.retain(|child| child.name != prune);
            for child in children.iter_mut().filter(|child| child.file_type.is_file()) {
                child.state = Some(dir.join(&child.name).to_string_lossy().into_owned());
            }
        });
        let (mut files, mut child_errors, mut list_errors) = (BTreeSet::new(), 0, 0);
        for item in walk {
            match item {
                WalkItem::File(Some(path)) => {
                    files.insert(path);
                }
                WalkItem::File(None) => {}
                WalkItem::ChildError(_) => child_errors += 1,
                WalkItem::ListError(_) => list_errors += 1,
            }
        }
        (files, child_errors, list_errors)
    }

    fn build_tree(root: &Path) {
        for dir in ["a/b/c", "a/skip", "d", "e/f"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in ["top.txt", "a/one.txt", "a/b/two.txt", "a/b/c/three.txt", "a/skip/hidden.txt", "d/four.txt", "e/f/five.txt"] {
            std::fs::write(root.join(file), b"x").unwrap();
        }
    }

    #[test]
    fn every_file_outside_pruned_directories_is_visited_once_for_any_thread_count() {
        let tmp = TempDir::new();
        build_tree(tmp.path());
        let expected: BTreeSet<String> = ["top.txt", "a/one.txt", "a/b/two.txt", "a/b/c/three.txt", "d/four.txt", "e/f/five.txt"]
            .iter()
            .map(|file| file.split('/').fold(tmp.path().to_path_buf(), |path, part| path.join(part)).to_string_lossy().into_owned())
            .collect();
        for threads in [1, 2, 8] {
            let (files, child_errors, list_errors) = collect(tmp.path(), threads, "skip");
            assert_eq!(files, expected, "threads={threads}");
            assert_eq!((child_errors, list_errors), (0, 0));
        }
    }

    #[test]
    fn a_missing_root_is_one_child_error() {
        let tmp = TempDir::new();
        let (files, child_errors, list_errors) = collect(&tmp.path().join("absent"), 4, "");
        assert!(files.is_empty());
        assert_eq!((child_errors, list_errors), (1, 0));
    }

    #[test]
    fn a_file_root_is_visited_as_a_single_file() {
        let tmp = TempDir::new();
        let file = tmp.path().join("only.txt");
        std::fs::write(&file, b"x").unwrap();
        let (files, ..) = collect(&file, 4, "");
        assert_eq!(files.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_a_directory_is_never_descended() {
        let tmp = TempDir::new();
        build_tree(tmp.path());
        std::os::unix::fs::symlink(tmp.path().join("a"), tmp.path().join("link")).unwrap();
        let (files, ..) = collect(tmp.path(), 4, "skip");
        assert_eq!(files.len(), 6, "files under a symlinked directory must not be listed twice");
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_directory_is_reported_once_and_the_rest_is_still_walked() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new();
        build_tree(tmp.path());
        let locked = tmp.path().join("d");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable_as_root = std::fs::read_dir(&locked).is_ok();
        let (files, child_errors, list_errors) = collect(tmp.path(), 4, "skip");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if readable_as_root {
            return;
        }
        assert_eq!(files.len(), 5);
        assert_eq!((child_errors, list_errors), (0, 1));
    }

    #[test]
    fn dropping_the_walk_early_stops_the_workers_even_when_the_consumer_is_far_behind() {
        let tmp = TempDir::new();
        for dir in 0..40 {
            let dir = tmp.path().join(format!("d{dir}"));
            std::fs::create_dir(&dir).unwrap();
            for file in 0..20 {
                std::fs::write(dir.join(format!("f{file}")), b"x").unwrap();
            }
        }
        let mut walk = Walk::<()>::new(tmp.path(), 4, |_, _| {});
        assert!(walk.next().is_some());
        drop(walk);
    }

    #[test]
    fn a_panicking_hook_fails_the_walk_instead_of_ending_it_cleanly() {
        let tmp = TempDir::new();
        build_tree(tmp.path());
        let walk = Walk::<()>::new(tmp.path(), 4, |dir, _| {
            assert!(dir.file_name().is_none_or(|name| name != "b"), "hook failure");
        });
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| walk.count()));
        assert!(outcome.is_err());
    }

    #[test]
    fn entries_lists_every_level_up_to_the_limit_without_following_links() {
        let tmp = TempDir::new();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("a/b/c")).unwrap();
        std::fs::write(root.join("top.txt"), b"1").unwrap();
        std::fs::write(root.join("a/one.txt"), b"1").unwrap();
        std::fs::write(root.join("a/b/c/deep.txt"), b"1").unwrap();
        let names = |depth| {
            let mut names: Vec<String> = entries(root, depth, true)
                .unwrap()
                .into_iter()
                .map(|(path, _)| path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(1), ["a", "top.txt"]);
        assert_eq!(names(2), ["a", "a/b", "a/one.txt", "top.txt"]);
        assert_eq!(names(9), ["a", "a/b", "a/b/c", "a/b/c/deep.txt", "a/one.txt", "top.txt"]);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("a"), root.join("link")).unwrap();
            let found = entries(root, 9, true).unwrap();
            let link = found.iter().find(|(path, _)| path.ends_with("link")).unwrap();
            assert!(link.1.is_symlink());
            assert!(!found.iter().any(|(path, _)| path != &root.join("link") && path.starts_with(root.join("link"))));
        }
        assert!(entries(&root.join("missing"), 3, true).is_err());
        assert!(entries(&root.join("missing"), 3, false).unwrap().is_empty());
    }
}
