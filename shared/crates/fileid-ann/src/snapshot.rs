//! Little-endian snapshot: dimension u32, m u32, point count u64, entry u32, levels (one byte per point), vectors, base
//! layer lists (`2m` u32 per point), upper layer lists (`m` u32 per level per point). Lists are padded with `u32::MAX`.

use crate::{Index, MAX_LEVEL, NONE};
use std::io::{self, Read, Write};

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

impl Index {
    pub fn write<W: Write>(&self, out: &mut W) -> io::Result<()> {
        out.write_all(
            &u32::try_from(self.dimension)
                .map_err(|_| invalid("dimension too large"))?
                .to_le_bytes(),
        )?;
        out.write_all(&(self.m as u32).to_le_bytes())?;
        out.write_all(&(self.len() as u64).to_le_bytes())?;
        out.write_all(&self.entry.to_le_bytes())?;
        out.write_all(&self.levels)?;
        write_words(out, &self.vectors, f32::to_le_bytes)?;
        write_words(out, &self.base, u32::to_le_bytes)?;
        write_words(out, &self.upper, u32::to_le_bytes)
    }

    /// Reads a snapshot of vectors of `dimension` floats, at most `max_points` of them. Every bound is checked and
    /// nothing is allocated beyond what the input actually supplies, so a corrupt or hostile file fails with an error.
    pub fn read<R: Read>(input: &mut R, dimension: usize, max_points: usize) -> io::Result<Self> {
        let stored_dimension = read_u32(input)? as usize;
        let m = read_u32(input)? as usize;
        let count = read_u64(input)?;
        let entry = read_u32(input)?;
        if stored_dimension != dimension || dimension == 0 {
            return Err(invalid("dimension mismatch"));
        }
        if !(2..=64).contains(&m) || count > max_points as u64 || count >= u64::from(NONE) {
            return Err(invalid("invalid index size"));
        }
        let count = count as usize;
        let levels = read_words(input, count, 1, |bytes| bytes[0])?;
        if levels.iter().any(|&level| level as usize > MAX_LEVEL) {
            return Err(invalid("invalid level"));
        }
        let top = levels.iter().copied().max();
        match top {
            None if entry == NONE => {}
            Some(top) if (entry as usize) < count && levels[entry as usize] == top => {}
            _ => return Err(invalid("invalid entry point")),
        }
        let mut upper_start = Vec::with_capacity(count + 1);
        let mut total = 0usize;
        for &level in &levels {
            upper_start.push(total);
            total += level as usize * m;
        }
        upper_start.push(total);
        let vectors = read_words(input, count * dimension, 4, |bytes| {
            f32::from_le_bytes(bytes.try_into().unwrap())
        })?;
        let base = read_words(input, count * 2 * m, 4, |bytes| {
            u32::from_le_bytes(bytes.try_into().unwrap())
        })?;
        let upper = read_words(input, total, 4, |bytes| u32::from_le_bytes(bytes.try_into().unwrap()))?;
        let index = Self {
            dimension,
            m,
            vectors,
            levels,
            base,
            upper_start,
            upper,
            entry,
        };
        index.validate()?;
        Ok(index)
    }

    fn validate(&self) -> io::Result<()> {
        for node in 0..self.len() as u32 {
            for layer in 0..=self.levels[node as usize] as usize {
                let mut ended = false;
                for &next in self.neighbours(node, layer) {
                    if next == NONE {
                        ended = true;
                    } else if ended || next as usize >= self.len() || (self.levels[next as usize] as usize) < layer {
                        return Err(invalid("invalid neighbour"));
                    }
                }
            }
        }
        Ok(())
    }
}

fn write_words<W: Write, T: Copy, const N: usize>(
    out: &mut W,
    words: &[T],
    encode: fn(T) -> [u8; N],
) -> io::Result<()> {
    let mut buffer = Vec::with_capacity(CHUNK * N);
    for chunk in words.chunks(CHUNK) {
        buffer.clear();
        buffer.extend(chunk.iter().flat_map(|&word| encode(word)));
        out.write_all(&buffer)?;
    }
    Ok(())
}

const CHUNK: usize = 1 << 14;

fn read_words<R: Read, T>(
    input: &mut R,
    count: usize,
    width: usize,
    decode: impl Fn(&[u8]) -> T,
) -> io::Result<Vec<T>> {
    let mut words = Vec::with_capacity(count.min(CHUNK));
    let mut buffer = vec![0u8; CHUNK.min(count) * width];
    let mut remaining = count;
    while remaining > 0 {
        let take = remaining.min(CHUNK);
        input.read_exact(&mut buffer[..take * width])?;
        words.extend(buffer[..take * width].chunks_exact(width).map(&decode));
        remaining -= take;
    }
    Ok(words)
}

fn read_u32<R: Read>(input: &mut R) -> io::Result<u32> {
    let mut bytes = [0u8; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64<R: Read>(input: &mut R) -> io::Result<u64> {
    let mut bytes = [0u8; 8];
    input.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}
