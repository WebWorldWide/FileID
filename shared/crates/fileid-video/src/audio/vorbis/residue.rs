//! Residue types 0, 1 and 2: classified partitions of vector-quantised spectrum data.

use super::bitreader::BitReader;
use super::codebook::Codebook;
use crate::{Error, Result};

const PASSES: usize = 8;

pub(super) struct Residue {
    kind: u32,
    begin: usize,
    end: usize,
    partition_size: usize,
    classifications: usize,
    classbook: usize,
    books: Vec<[Option<usize>; PASSES]>,
}

impl Residue {
    pub fn parse(r: &mut BitReader, books: &[Codebook]) -> Result<Self> {
        let kind = r.take(16)?;
        if kind > 2 {
            return Err(Error::Malformed("vorbis residue type"));
        }
        let begin = r.take(24)? as usize;
        let end = r.take(24)? as usize;
        let partition_size = r.take(24)? as usize + 1;
        let classifications = r.take(6)? as usize + 1;
        let classbook = r.take(8)? as usize;
        if classbook >= books.len() {
            return Err(Error::Malformed("vorbis residue classbook"));
        }
        let mut cascade = Vec::with_capacity(classifications);
        for _ in 0..classifications {
            let low = r.take(3)?;
            let high = if r.take_flag()? { r.take(5)? } else { 0 };
            cascade.push(high << 3 | low);
        }
        let mut table = Vec::with_capacity(classifications);
        for bits in cascade {
            let mut row = [None; PASSES];
            for (pass, slot) in row.iter_mut().enumerate() {
                if bits & (1 << pass) != 0 {
                    let index = r.take(8)? as usize;
                    if index >= books.len() || !books[index].has_vectors() {
                        return Err(Error::Malformed("vorbis residue codebook"));
                    }
                    *slot = Some(index);
                }
            }
            table.push(row);
        }
        Ok(Self {
            kind,
            begin,
            end,
            partition_size,
            classifications,
            classbook,
            books: table,
        })
    }

    /// Decodes into the vectors of the channels in `work`; a channel with `skip` set reads nothing and stays zero.
    /// `half` is the number of spectrum values per channel.
    pub fn decode(
        &self,
        books: &[Codebook],
        r: &mut BitReader,
        half: usize,
        work: &mut [Vec<f32>],
        skip: &[bool],
    ) {
        if self.kind != 2 {
            self.run(books, r, self.kind, half, work, skip);
            return;
        }
        if skip.iter().all(|&s| s) {
            return;
        }
        let channels = work.len();
        let mut joined = [vec![0f32; half * channels]];
        self.run(books, r, 1, half * channels, &mut joined, &[false]);
        for (c, vector) in work.iter_mut().enumerate() {
            for (i, slot) in vector.iter_mut().enumerate() {
                *slot = joined[0][i * channels + c];
            }
        }
    }

    fn run(
        &self,
        books: &[Codebook],
        r: &mut BitReader,
        format: u32,
        size: usize,
        work: &mut [Vec<f32>],
        skip: &[bool],
    ) {
        let begin = self.begin.min(size);
        let end = self.end.min(size);
        let partitions = end.saturating_sub(begin) / self.partition_size;
        if partitions == 0 {
            return;
        }
        let classbook = &books[self.classbook];
        let words = classbook.dims;
        let stride = partitions + words;
        let mut classes = vec![0u8; work.len() * stride];
        let divisor = self.classifications as u32;
        for pass in 0..PASSES {
            let mut partition = 0;
            while partition < partitions {
                if pass == 0 {
                    for (j, _) in skip.iter().enumerate().filter(|(_, s)| !**s) {
                        let Some(mut entry) = classbook.scalar(r) else {
                            return;
                        };
                        for i in (0..words).rev() {
                            classes[j * stride + partition + i] = (entry % divisor) as u8;
                            entry /= divisor;
                        }
                    }
                }
                for _ in 0..words {
                    if partition >= partitions {
                        break;
                    }
                    for (j, vector) in work.iter_mut().enumerate() {
                        if skip[j] {
                            continue;
                        }
                        let class = usize::from(classes[j * stride + partition]);
                        let Some(book) = self.books[class][pass] else {
                            continue;
                        };
                        let offset = begin + partition * self.partition_size;
                        let target = &mut vector[offset..offset + self.partition_size];
                        if !add_partition(&books[book], r, format, target) {
                            return;
                        }
                    }
                    partition += 1;
                }
            }
        }
    }
}

fn add_partition(book: &Codebook, r: &mut BitReader, format: u32, target: &mut [f32]) -> bool {
    if format == 0 {
        let step = target.len() / book.dims;
        for i in 0..step {
            let Some(vector) = book.vector(r) else {
                return false;
            };
            for (j, value) in vector.iter().enumerate() {
                target[i + j * step] += value;
            }
        }
        return true;
    }
    let mut i = 0;
    while i < target.len() {
        let Some(vector) = book.vector(r) else {
            return false;
        };
        for value in vector {
            if let Some(slot) = target.get_mut(i) {
                *slot += value;
            }
            i += 1;
        }
    }
    true
}
