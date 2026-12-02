//! A daily-rolling log file written by one background thread. Producers never block: a full queue drops the line.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender, TrySendError};

use chrono::{NaiveDate, Utc};

const QUEUE_LINES: usize = 16_384;

/// Cloneable handle to the log thread; each `write` call is one queued record.
#[derive(Clone)]
pub(crate) struct DailyLog {
    queue: SyncSender<Vec<u8>>,
}

impl DailyLog {
    /// Opens today's `<prefix>.<YYYY-MM-DD>` file in `dir`, removes the oldest dated siblings beyond `keep` files, and
    /// starts the writer thread. Days are UTC.
    pub(crate) fn open(dir: &Path, prefix: &str, keep: usize) -> io::Result<Self> {
        let today = Utc::now().date_naive();
        let mut file = open_day(dir, prefix, today)?;
        prune(dir, prefix, keep);
        let (queue, records) = mpsc::sync_channel::<Vec<u8>>(QUEUE_LINES);
        let (dir, prefix) = (dir.to_path_buf(), prefix.to_owned());
        std::thread::Builder::new().name("fileid-log".into()).spawn(move || {
            let mut day = today;
            for record in records {
                let now = Utc::now().date_naive();
                if now != day
                    && let Ok(next) = open_day(&dir, &prefix, now)
                {
                    file = next;
                    day = now;
                    prune(&dir, &prefix, keep);
                }
                let _ = file.write_all(&record);
            }
        })?;
        Ok(Self { queue })
    }
}

impl Write for DailyLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.queue.try_send(buf.to_vec()) {
            Ok(()) | Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => Ok(buf.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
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
        let (queue, _held) = mpsc::sync_channel(1);
        let mut log = DailyLog { queue };
        assert_eq!(log.write(b"kept").unwrap(), 4);
        assert_eq!(log.write(b"dropped").unwrap(), 7);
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
