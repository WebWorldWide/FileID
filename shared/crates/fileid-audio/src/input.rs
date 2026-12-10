use std::io::{Read, Seek, SeekFrom};

const BLOCK: u64 = 64 * 1024;
/// Most formats are decided within the first page, so the first read is one page rather than a whole
/// block; copying 64 KiB was most of the time spent on a WAV header.
const FIRST_BLOCK: u64 = 4 * 1024;
const MAX_READ: usize = 64 * 1024 * 1024;

pub(crate) struct Input<R> {
    r: R,
    len: u64,
    block_start: u64,
    block: Vec<u8>,
    loaded: bool,
}

impl<R: Read + Seek> Input<R> {
    pub(crate) fn new(mut r: R) -> Option<Self> {
        let len = r.seek(SeekFrom::End(0)).ok()?;
        Some(Self {
            r,
            len,
            block_start: 0,
            block: Vec::new(),
            loaded: false,
        })
    }

    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    pub(crate) fn byte(&mut self, off: u64) -> Option<u8> {
        if off >= self.len {
            return None;
        }
        if off < self.block_start || off >= self.block_start + self.block.len() as u64 {
            let size = if self.loaded { BLOCK } else { FIRST_BLOCK };
            let start = off - off % size;
            let n = (self.len - start).min(size) as usize;
            let mut block = Vec::with_capacity(n);
            self.r.seek(SeekFrom::Start(start)).ok()?;
            (&mut self.r).take(n as u64).read_to_end(&mut block).ok()?;
            if block.len() != n {
                return None;
            }
            self.block = block;
            self.block_start = start;
            self.loaded = true;
        }
        Some(self.block[(off - self.block_start) as usize])
    }

    pub(crate) fn fill(&mut self, off: u64, buf: &mut [u8]) -> Option<()> {
        let end = off.checked_add(buf.len() as u64)?;
        if end > self.len {
            return None;
        }
        if buf.len() <= 64 {
            if buf.is_empty() {
                return Some(());
            }
            self.byte(off)?;
            if let Some(held) = self.held(off, buf.len()) {
                buf.copy_from_slice(held);
                return Some(());
            }
            for (i, slot) in buf.iter_mut().enumerate() {
                *slot = self.byte(off + i as u64)?;
            }
            return Some(());
        }
        self.r.seek(SeekFrom::Start(off)).ok()?;
        self.r.read_exact(buf).ok()
    }

    /// The `n` bytes at `off` when the block already holds all of them; never reads.
    pub(crate) fn held(&self, off: u64, n: usize) -> Option<&[u8]> {
        let rel = usize::try_from(off.checked_sub(self.block_start)?).ok()?;
        self.block.get(rel..rel.checked_add(n)?)
    }

    /// The block's bytes from `off` on; empty when the block does not hold `off`.
    pub(crate) fn held_from(&self, off: u64) -> &[u8] {
        off.checked_sub(self.block_start)
            .and_then(|rel| usize::try_from(rel).ok())
            .and_then(|rel| self.block.get(rel..))
            .unwrap_or_default()
    }

    pub(crate) fn read(&mut self, off: u64, n: usize) -> Option<Vec<u8>> {
        if n > MAX_READ || off.checked_add(n as u64)? > self.len {
            return None;
        }
        let mut v = vec![0u8; n];
        self.fill(off, &mut v)?;
        Some(v)
    }

    pub(crate) fn be32(&mut self, off: u64) -> Option<u32> {
        let mut b = [0u8; 4];
        self.fill(off, &mut b)?;
        Some(u32::from_be_bytes(b))
    }
}

use crate::{Bad, Res};

/// A bounded cursor: reads past `end` or past the end of the file fail.
pub(crate) struct Cur<'a, R> {
    pub(crate) inp: &'a mut Input<R>,
    pub(crate) pos: u64,
    pub(crate) end: u64,
}

impl<'a, R: Read + Seek> Cur<'a, R> {
    pub(crate) fn new(inp: &'a mut Input<R>, pos: u64) -> Self {
        let end = inp.len();
        Self { inp, pos, end }
    }

    pub(crate) fn avail(&self) -> u64 {
        self.end.saturating_sub(self.pos)
    }

    pub(crate) fn u8(&mut self) -> Res<u8> {
        if self.pos >= self.end {
            return Err(Bad);
        }
        let b = self.inp.byte(self.pos).ok_or(Bad)?;
        self.pos += 1;
        Ok(b)
    }

    pub(crate) fn arr<const N: usize>(&mut self) -> Res<[u8; N]> {
        if self.avail() < N as u64 {
            return Err(Bad);
        }
        let mut b = [0u8; N];
        self.inp.fill(self.pos, &mut b).ok_or(Bad)?;
        self.pos += N as u64;
        Ok(b)
    }

    pub(crate) fn be16(&mut self) -> Res<u16> {
        Ok(u16::from_be_bytes(self.arr()?))
    }

    pub(crate) fn be24(&mut self) -> Res<u32> {
        let b = self.arr::<3>()?;
        Ok(u32::from_be_bytes([0, b[0], b[1], b[2]]))
    }

    pub(crate) fn be32(&mut self) -> Res<u32> {
        Ok(u32::from_be_bytes(self.arr()?))
    }

    pub(crate) fn be64(&mut self) -> Res<u64> {
        Ok(u64::from_be_bytes(self.arr()?))
    }

    pub(crate) fn le16(&mut self) -> Res<u16> {
        Ok(u16::from_le_bytes(self.arr()?))
    }

    pub(crate) fn le32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes(self.arr()?))
    }

    pub(crate) fn skip(&mut self, n: u64) -> Res<()> {
        let to = self.pos.checked_add(n).ok_or(Bad)?;
        if to > self.end || to > self.inp.len() {
            return Err(Bad);
        }
        self.pos = to;
        Ok(())
    }

    pub(crate) fn bytes(&mut self, n: u64) -> Res<Vec<u8>> {
        if n > self.avail() {
            return Err(Bad);
        }
        let v = self
            .inp
            .read(self.pos, usize::try_from(n).map_err(|_| Bad)?)
            .ok_or(Bad)?;
        self.pos += n;
        Ok(v)
    }

    /// Runs `f` with reads limited to the next `len` bytes, then continues after them.
    pub(crate) fn scoped<T>(&mut self, len: u64, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let start = self.pos;
        let block_end = start.checked_add(len).ok_or(Bad)?;
        let old_end = self.end;
        self.end = block_end.min(old_end);
        let out = f(self);
        self.end = old_end;
        let out = out?;
        if block_end > old_end || block_end > self.inp.len() {
            return Err(Bad);
        }
        self.pos = block_end;
        Ok(out)
    }
}
