//! Budgeted random-access reads over any `Read + Seek` source.

use std::io::{Read, Seek, SeekFrom};
use std::time::Instant;

use crate::limits;
use crate::{Error, Result};

const WINDOW_BYTES: usize = 16 * 1024;
const SMALL_READ: usize = 4096;

pub struct BoundedReader<R> {
    inner: R,
    len: u64,
    budget: u64,
    deadline: Instant,
    window: Vec<u8>,
    window_start: u64,
}

impl<R: Read + Seek> BoundedReader<R> {
    pub fn new(inner: R) -> Result<Self> {
        Self::with_budget(
            inner,
            limits::MAX_READ_BYTES,
            Instant::now() + limits::DEADLINE,
        )
    }

    pub fn with_budget(mut inner: R, budget: u64, deadline: Instant) -> Result<Self> {
        let len = inner.seek(SeekFrom::End(0))?;
        Ok(Self {
            inner,
            len,
            budget,
            deadline,
            window: Vec::new(),
            window_start: 0,
        })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn read_exact_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        let end = offset
            .checked_add(buf.len() as u64)
            .ok_or(Error::Truncated)?;
        if end > self.len {
            return Err(Error::Truncated);
        }
        if buf.is_empty() {
            return Ok(());
        }
        if buf.len() <= SMALL_READ {
            self.fill_window(offset, end)?;
            let from = (offset - self.window_start) as usize;
            buf.copy_from_slice(&self.window[from..from + buf.len()]);
            return Ok(());
        }
        self.charge(buf.len() as u64)?;
        self.inner.seek(SeekFrom::Start(offset))?;
        self.inner.read_exact(buf)?;
        Ok(())
    }

    pub fn read_vec_at(&mut self, offset: u64, len: u64) -> Result<Vec<u8>> {
        let end = offset.checked_add(len).ok_or(Error::Truncated)?;
        if end > self.len {
            return Err(Error::Truncated);
        }
        if len > self.budget {
            return Err(Error::LimitExceeded("read budget"));
        }
        let mut buf = vec![0u8; len as usize];
        self.read_exact_at(offset, &mut buf)?;
        Ok(buf)
    }

    pub fn read_array_at<const N: usize>(&mut self, offset: u64) -> Result<[u8; N]> {
        let mut buf = [0u8; N];
        self.read_exact_at(offset, &mut buf)?;
        Ok(buf)
    }

    pub fn read_u8_at(&mut self, offset: u64) -> Result<u8> {
        Ok(self.read_array_at::<1>(offset)?[0])
    }

    pub fn read_u32_be_at(&mut self, offset: u64) -> Result<u32> {
        Ok(u32::from_be_bytes(self.read_array_at(offset)?))
    }

    fn fill_window(&mut self, offset: u64, end: u64) -> Result<()> {
        let window_end = self.window_start + self.window.len() as u64;
        if !self.window.is_empty() && offset >= self.window_start && end <= window_end {
            return Ok(());
        }
        let want = (self.len - offset).min(WINDOW_BYTES as u64) as usize;
        self.charge(want as u64)?;
        self.window.resize(want, 0);
        self.window_start = offset;
        self.inner.seek(SeekFrom::Start(offset))?;
        self.inner.read_exact(&mut self.window)?;
        Ok(())
    }

    fn charge(&mut self, bytes: u64) -> Result<()> {
        if Instant::now() > self.deadline {
            return Err(Error::DeadlineExceeded);
        }
        self.budget = self
            .budget
            .checked_sub(bytes)
            .ok_or(Error::LimitExceeded("read budget"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn reader(bytes: Vec<u8>) -> BoundedReader<Cursor<Vec<u8>>> {
        BoundedReader::new(Cursor::new(bytes)).unwrap()
    }

    #[test]
    fn read_past_end_is_truncated_not_a_panic() {
        let mut r = reader(vec![1, 2, 3]);
        assert!(matches!(r.read_vec_at(1, 3), Err(Error::Truncated)));
        assert!(matches!(r.read_u32_be_at(0), Err(Error::Truncated)));
        assert!(matches!(r.read_vec_at(u64::MAX, 2), Err(Error::Truncated)));
        assert!(matches!(r.read_vec_at(0, u64::MAX), Err(Error::Truncated)));
    }

    #[test]
    fn small_reads_come_from_the_window() {
        let mut r = reader((0..=255).collect());
        assert_eq!(r.read_u8_at(7).unwrap(), 7);
        assert_eq!(r.read_u32_be_at(1).unwrap(), 0x0102_0304);
        assert_eq!(
            r.read_vec_at(250, 6).unwrap(),
            vec![250, 251, 252, 253, 254, 255]
        );
    }

    #[test]
    fn budget_is_enforced_for_large_reads() {
        let deadline = Instant::now() + limits::DEADLINE;
        let mut r =
            BoundedReader::with_budget(Cursor::new(vec![0u8; 10_000]), 6_000, deadline).unwrap();
        assert!(r.read_vec_at(0, 5_000).is_ok());
        assert!(matches!(
            r.read_vec_at(0, 5_000),
            Err(Error::LimitExceeded(_))
        ));
    }

    #[test]
    fn expired_deadline_stops_reads() {
        let past = Instant::now() - std::time::Duration::from_secs(1);
        let mut r = BoundedReader::with_budget(Cursor::new(vec![0u8; 100]), 1 << 20, past).unwrap();
        assert!(matches!(r.read_u8_at(0), Err(Error::DeadlineExceeded)));
    }
}
