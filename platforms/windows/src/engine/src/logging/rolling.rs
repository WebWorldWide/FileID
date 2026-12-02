//! A daily-rolling log file written by one background thread. Producers never block: a full queue drops the line.
//!
//! Producers spread over several queues so concurrent events do not contend on one, and the writer polls them for a
//! while after the last event instead of sleeping at once, so a producer rarely has to wake it.

use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread::Thread;
use std::time::Duration;

use chrono::{NaiveDate, Utc};
use tracing_subscriber::fmt::MakeWriter;

const SHARDS: usize = 8;
const SHARD_LINES: usize = 4_096;
const POLL_INTERVAL: Duration = Duration::from_millis(1);
const IDLE_POLLS: u32 = 100;
/// The writer gathers whatever is already queued, up to this many bytes, into one `write` call.
const BATCH_BYTES: usize = 64 * 1024;

static NEXT_SHARD: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static SHARD: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Handle to the log thread; each `write` call is one queued record. Records from one thread stay in order.
pub(crate) struct DailyLog {
    shards: Box<[SyncSender<Vec<u8>>]>,
    writer: Thread,
    writer_asleep: Arc<AtomicBool>,
}

impl DailyLog {
    /// Opens today's `<prefix>.<YYYY-MM-DD>` file in `dir`, removes the oldest dated siblings beyond `keep` files, and
    /// starts the writer thread. Days are UTC.
    pub(crate) fn open(dir: &Path, prefix: &str, keep: usize) -> io::Result<Self> {
        let today = Utc::now().date_naive();
        let file = open_day(dir, prefix, today)?;
        prune(dir, prefix, keep);
        let (shards, queues): (Vec<_>, Vec<_>) = (0..SHARDS).map(|_| mpsc::sync_channel(SHARD_LINES)).unzip();
        let writer_asleep = Arc::new(AtomicBool::new(false));
        let target = Target { dir: dir.to_path_buf(), prefix: prefix.to_owned(), keep, day: today, file };
        let handle = {
            let asleep = writer_asleep.clone();
            std::thread::Builder::new().name("fileid-log".into()).spawn(move || write_records(&queues, &asleep, target))?
        };
        Ok(Self { shards: shards.into(), writer: handle.thread().clone(), writer_asleep })
    }
}

impl Drop for DailyLog {
    fn drop(&mut self) {
        self.shards = Box::new([]);
        self.writer.unpark();
    }
}

impl Write for DailyLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Write for &DailyLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let shard = SHARD.with(|cell| {
            cell.get().unwrap_or_else(|| {
                let assigned = NEXT_SHARD.fetch_add(1, Ordering::Relaxed);
                cell.set(Some(assigned));
                assigned
            })
        });
        if !self.shards.is_empty() && self.shards[shard % self.shards.len()].try_send(buf.to_vec()).is_ok() && self.writer_asleep.load(Ordering::SeqCst) {
            self.writer.unpark();
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Hands out a borrow of the one shared handle, so an event does not copy or count anything.
impl<'a> MakeWriter<'a> for DailyLog {
    type Writer = &'a DailyLog;

    fn make_writer(&'a self) -> &'a DailyLog {
        self
    }
}

struct Target {
    dir: PathBuf,
    prefix: String,
    keep: usize,
    day: NaiveDate,
    file: File,
}

enum Polled {
    Record(Vec<u8>),
    Empty,
    Closed,
}

fn poll(queues: &[Receiver<Vec<u8>>], start: &mut usize) -> Polled {
    let mut closed = 0;
    for offset in 0..queues.len() {
        let at = (*start + offset) % queues.len();
        match queues[at].try_recv() {
            Ok(record) => {
                *start = at + 1;
                return Polled::Record(record);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => closed += 1,
        }
    }
    if closed == queues.len() { Polled::Closed } else { Polled::Empty }
}

/// Writes queued records until every producer handle is gone and the queues are empty.
fn write_records(queues: &[Receiver<Vec<u8>>], asleep: &AtomicBool, mut target: Target) {
    let mut batch = Vec::with_capacity(BATCH_BYTES + 4096);
    let (mut start, mut idle) = (0, 0);
    loop {
        let first = match poll(queues, &mut start) {
            Polled::Record(record) => record,
            Polled::Closed => return,
            Polled::Empty if idle < IDLE_POLLS => {
                idle += 1;
                std::thread::sleep(POLL_INTERVAL);
                continue;
            }
            Polled::Empty => {
                // A producer that queues after this store sees the flag and unparks us; one that queued before it is
                // caught by the poll below.
                asleep.store(true, Ordering::SeqCst);
                if let Polled::Empty = poll(queues, &mut start) {
                    std::thread::park();
                }
                asleep.store(false, Ordering::SeqCst);
                continue;
            }
        };
        idle = 0;
        batch.extend_from_slice(&first);
        while batch.len() < BATCH_BYTES
            && let Polled::Record(next) = poll(queues, &mut start)
        {
            batch.extend_from_slice(&next);
        }
        target.write_batch(&batch);
        batch.clear();
    }
}

impl Target {
    fn write_batch(&mut self, batch: &[u8]) {
        let now = Utc::now().date_naive();
        if now != self.day
            && let Ok(next) = open_day(&self.dir, &self.prefix, now)
        {
            self.file = next;
            self.day = now;
            prune(&self.dir, &self.prefix, self.keep);
        }
        let _ = self.file.write_all(batch);
    }
}

fn day_file(dir: &Path, prefix: &str, day: NaiveDate) -> PathBuf {
    dir.join(format!("{prefix}.{}", day.format("%Y-%m-%d")))
}

fn open_day(dir: &Path, prefix: &str, day: NaiveDate) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(day_file(dir, prefix, day))
}

/// Deletes the oldest `<prefix>.<date>` files so at most `keep` remain; other files in `dir` are never touched.
fn prune(dir: &Path, prefix: &str, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut dated: Vec<(NaiveDate, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let date = name.strip_prefix(prefix)?.strip_prefix('.')?;
            Some((NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?, entry.path()))
        })
        .collect();
    dated.sort();
    let surplus = dated.len().saturating_sub(keep);
    for (_, path) in dated.into_iter().take(surplus) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fileid-rolling-{name}-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait_for(path: &Path, expected: &str) {
        for _ in 0..200 {
            if std::fs::read_to_string(path).is_ok_and(|text| text == expected) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{} never held {expected:?}: {:?}", path.display(), std::fs::read_to_string(path));
    }

    #[test]
    fn records_land_in_todays_dated_file_in_order() {
        let dir = scratch("write");
        let mut log = DailyLog::open(&dir, "engine.jsonl", 14).unwrap();
        log.write_all(b"one\n").unwrap();
        log.write_all(b"two\n").unwrap();
        wait_for(&day_file(&dir, "engine.jsonl", Utc::now().date_naive()), "one\ntwo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reopening_appends_to_the_same_day() {
        let dir = scratch("append");
        let today = day_file(&dir, "engine.jsonl", Utc::now().date_naive());
        DailyLog::open(&dir, "engine.jsonl", 14).unwrap().write_all(b"a\n").unwrap();
        wait_for(&today, "a\n");
        DailyLog::open(&dir, "engine.jsonl", 14).unwrap().write_all(b"b\n").unwrap();
        wait_for(&today, "a\nb\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_queue_drops_lines_instead_of_blocking() {
        let dir = scratch("full");
        let mut log = DailyLog::open(&dir, "engine.jsonl", 14).unwrap();
        let (shards, _held): (Vec<_>, Vec<_>) = (0..SHARDS).map(|_| mpsc::sync_channel(1)).unzip();
        log.shards = shards.into();
        assert_eq!(log.write(b"kept").unwrap(), 4);
        assert_eq!(log.write(b"dropped").unwrap(), 7);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn records_from_many_threads_all_arrive_and_each_threads_order_holds() {
        let dir = scratch("threads");
        let log = Arc::new(DailyLog::open(&dir, "engine.jsonl", 14).unwrap());
        std::thread::scope(|scope| {
            for thread in 0..12 {
                let log = &log;
                scope.spawn(move || {
                    for sequence in 0..200 {
                        (&**log).write_all(format!("{thread} {sequence}\n").as_bytes()).unwrap();
                    }
                });
            }
        });
        drop(log);
        let path = day_file(&dir, "engine.jsonl", Utc::now().date_naive());
        let mut last = [None::<u32>; 12];
        let mut lines = 0;
        for _ in 0..200 {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            lines = text.lines().count();
            if lines == 2400 {
                for line in text.lines() {
                    let (thread, sequence) = line.split_once(' ').unwrap();
                    let (thread, sequence): (usize, u32) = (thread.parse().unwrap(), sequence.parse().unwrap());
                    assert!(last[thread].is_none_or(|before| before < sequence));
                    last[thread] = Some(sequence);
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(lines, 2400);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_record_queued_while_the_writer_sleeps_still_arrives() {
        let dir = scratch("asleep");
        let mut log = DailyLog::open(&dir, "engine.jsonl", 14).unwrap();
        for _ in 0..500 {
            if log.writer_asleep.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(log.writer_asleep.load(Ordering::SeqCst));
        log.write_all(b"late\n").unwrap();
        wait_for(&day_file(&dir, "engine.jsonl", Utc::now().date_naive()), "late\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn records_queued_just_before_the_handle_drops_still_land() {
        let dir = scratch("drop");
        let mut log = DailyLog::open(&dir, "engine.jsonl", 14).unwrap();
        log.write_all(b"last\n").unwrap();
        drop(log);
        wait_for(&day_file(&dir, "engine.jsonl", Utc::now().date_naive()), "last\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pruning_keeps_the_newest_dated_files_and_leaves_other_files_alone() {
        let dir = scratch("prune");
        for day in 1..=20 {
            std::fs::write(dir.join(format!("engine.jsonl.2020-01-{day:02}")), b"x").unwrap();
        }
        std::fs::write(dir.join("engine-stderr.log"), b"keep").unwrap();
        std::fs::write(dir.join("engine.jsonl.notadate"), b"keep").unwrap();
        prune(&dir, "engine.jsonl", 14);
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names.len(), 16);
        assert!(names.contains(&"engine.jsonl.2020-01-07".to_owned()));
        assert!(!names.contains(&"engine.jsonl.2020-01-06".to_owned()));
        assert!(names.contains(&"engine-stderr.log".to_owned()) && names.contains(&"engine.jsonl.notadate".to_owned()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_cannot_hold_the_file_is_an_error() {
        let dir = scratch("blocked");
        let blocker = dir.join("not-a-folder");
        std::fs::write(&blocker, b"file").unwrap();
        assert!(DailyLog::open(&blocker.join("logs"), "engine.jsonl", 14).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
