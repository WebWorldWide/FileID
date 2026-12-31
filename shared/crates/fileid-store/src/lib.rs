//! Portable file and tag database. A writer publishes a complete generation.
//! Readers use an immutable, checked snapshot and rebuild indexes in memory.
#![forbid(unsafe_code)]
mod codec;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Record {
    pub id: i64,
    pub bytes: u64,
    pub failed: bool,
    pub path: String,
    pub kind: String,
    pub extension: String,
    pub tags: Vec<String>,
}

#[derive(Default)]
pub struct Query<'a> {
    pub kind: Option<&'a str>,
    pub extension: Option<&'a str>,
    pub tags: Vec<&'a str>,
    pub contains: Option<&'a str>,
    pub failed_only: bool,
}

type Index = HashMap<String, Vec<usize>>;

pub struct Database {
    generation: u64,
    rows: Vec<Record>,
    tags: Index,
    kinds: Index,
    extensions: Index,
}

fn invalid(detail: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, detail)
}

impl Database {
    fn indexed(generation: u64, rows: Vec<Record>) -> Self {
        let mut tags = Index::new();
        let mut kinds = Index::new();
        let mut extensions = Index::new();
        for (i, row) in rows.iter().enumerate() {
            kinds.entry(row.kind.clone()).or_default().push(i);
            extensions.entry(row.extension.clone()).or_default().push(i);
            for tag in &row.tags {
                tags.entry(tag.clone()).or_default().push(i);
            }
        }
        Self {
            generation,
            rows,
            tags,
            kinds,
            extensions,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn records(&self) -> &[Record] {
        &self.rows
    }
    pub fn get(&self, id: i64) -> Option<&Record> {
        self.rows
            .binary_search_by_key(&id, |r| r.id)
            .ok()
            .map(|i| &self.rows[i])
    }
    /// Return records in increasing id order. Start from the shortest posting list.
    pub fn search(&self, query: &Query<'_>) -> Vec<&Record> {
        let mut lists: Vec<&[usize]> = Vec::new();
        if let Some(k) = query.kind {
            lists.push(self.kinds.get(k).map_or(&[], Vec::as_slice));
        }
        if let Some(e) = query.extension {
            lists.push(self.extensions.get(e).map_or(&[], Vec::as_slice));
        }
        for t in &query.tags {
            lists.push(self.tags.get(*t).map_or(&[], Vec::as_slice));
        }
        let matches = |r: &&Record| {
            (!query.failed_only || r.failed) && query.contains.is_none_or(|s| r.path.contains(s))
        };
        lists.sort_unstable_by_key(|l| l.len());
        if let Some((first, rest)) = lists.split_first() {
            first
                .iter()
                .filter(|i| rest.iter().all(|l| l.binary_search(i).is_ok()))
                .map(|&i| &self.rows[i])
                .filter(matches)
                .collect()
        } else {
            self.rows.iter().filter(matches).collect()
        }
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > codec::MAX_FILE as u64 {
            return Err(invalid("expected a regular FIDB file up to 512 MiB"));
        }
        let mut buf = Vec::new();
        buf.try_reserve_exact(meta.len() as usize)
            .map_err(io::Error::other)?;
        file.take(meta.len() + 1).read_to_end(&mut buf)?;
        if buf.len() as u64 != meta.len() {
            return Err(invalid("file changed during read"));
        }
        codec::decode(&buf)
    }

    /// Create a new database. Never overwrite an existing destination.
    pub fn create(path: &Path, rows: Vec<Record>) -> io::Result<()> {
        publish(path, 1, rows, true)
    }

    /// Serialize cooperating writers and reject stale revisions. Failed transactions
    /// leave the old file untouched. Keep the lock file so waiters share one inode.
    pub fn update(
        path: &Path,
        expected: u64,
        change: impl FnOnce(&mut BTreeMap<i64, Record>) -> io::Result<()>,
    ) -> io::Result<u64> {
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(invalid("update requires a regular file"));
        }
        let path = path.canonicalize()?;
        let lock = private_options()
            .create(true)
            .truncate(false)
            .read(true)
            .open(adjacent(&path, ".lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        let db = Self::open(&path)?;
        if db.generation != expected {
            return Err(invalid("stale database generation"));
        }
        let next = expected
            .checked_add(1)
            .ok_or_else(|| invalid("generation exhausted"))?;
        let mut rows: BTreeMap<_, _> = db.rows.into_iter().map(|r| (r.id, r)).collect();
        change(&mut rows)?;
        if rows.iter().any(|(id, r)| *id != r.id) {
            return Err(invalid("record key mismatch"));
        }
        publish(&path, next, rows.into_values().collect(), false)?;
        Ok(next)
    }
}

fn adjacent(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

fn publish(path: &Path, generation: u64, mut rows: Vec<Record>, new: bool) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    rows.sort_unstable_by_key(|r| r.id);
    for row in &mut rows {
        row.tags.sort_unstable();
        row.tags.dedup();
    }
    let data = codec::encode(generation, &rows)?;
    let tmp = adjacent(
        path,
        &format!(
            ".{}.{}.tmp",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ),
    );
    let mut file = private_options().create_new(true).open(&tmp)?;
    let written = file.write_all(&data).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| {
        if new {
            fs::hard_link(&tmp, path)
        } else {
            fs::rename(&tmp, path)
        }
    });
    if new || result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    #[cfg(unix)]
    {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
