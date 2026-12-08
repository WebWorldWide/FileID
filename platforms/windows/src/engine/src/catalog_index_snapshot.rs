//! Binary snapshot of the visual search graph and the small set of changes applied on top of it; everything
//! little-endian.
//!
//! Graph file: `FIDGRAPH`, version u32, dimension u32, model length u32 + bytes, point count u64, the `fileid-ann`
//! index (vectors and neighbour lists), then one entry per point (i64 file id, 64 fingerprint bytes).
//!
//! Delta file: `FIDDELTA`, version u32, dimension u32, added count u64, removed count u64, added entries (i64 file id,
//! 64 fingerprint bytes, dimension f32), removed file ids (i64).

use crate::util::hex;
use super::Entry;
use fileid_ann::DEFAULT_M as M;
use crate::util::hnsw_index::Graph;
use fileid_ann::Index;
use crate::util::error::{ensure, format_err, Result};
use crate::util::sha256::Sha256;
use std::io::{BufReader, BufWriter, Read, Write};

const GRAPH_MAGIC: &[u8; 8] = b"FIDGRAPH";
const DELTA_MAGIC: &[u8; 8] = b"FIDDELTA";
pub(super) const VERSION: u32 = 3;
const MAX_MODEL_BYTES: usize = 200;
const FINGERPRINT_BYTES: usize = 64;
const HEADER_ALLOWANCE: u64 = 4096;

/// Upper layers shrink geometrically, so a graph the builder wrote carries far less than one upper list per point.
pub(super) const fn max_graph_bytes(dimension: usize, points: usize) -> u64 {
    let point = 4 * dimension as u64;
    let base = 4 * 2 * M as u64;
    let upper = 4 * M as u64;
    let entry = 1 + 8 + FINGERPRINT_BYTES as u64;
    HEADER_ALLOWANCE + points as u64 * (point + base + upper + entry)
}

pub(super) const fn max_delta_bytes(dimension: usize, added: usize, removed: usize) -> u64 {
    HEADER_ALLOWANCE + added as u64 * (8 + FINGERPRINT_BYTES as u64 + 4 * dimension as u64) + removed as u64 * 8
}

pub(super) struct Shape<'a> {
    pub(super) model: &'a str,
    pub(super) dimension: usize,
    pub(super) max_points: usize,
    pub(super) ef: usize,
    pub(super) valid: &'a dyn Fn(&[f32]) -> bool,
}

struct HashingWriter<'a, W> {
    inner: W,
    hasher: Sha256,
    written: u64,
    stop: &'a dyn Fn() -> bool,
}
impl<W: Write> Write for HashingWriter<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if (self.stop)() {
            return Err(std::io::Error::other("Visual index preparation cancelled"));
        }
        let written = self.inner.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        self.written += written as u64;
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn finish<W: Write>(out: BufWriter<HashingWriter<'_, W>>) -> Result<(String, u64)> {
    let out = out.into_inner().map_err(|error| error.into_error())?;
    Ok((hex::encode(out.hasher.finalize()), out.written))
}

pub(super) fn write_graph<W: Write>(out: W, model: &str, graph: &Graph<Entry>, stop: &dyn Fn() -> bool) -> Result<(String, u64)> {
    ensure!(model.len() <= MAX_MODEL_BYTES, "Visual index model name is too long");
    let mut out = BufWriter::with_capacity(1 << 16, HashingWriter { inner: out, hasher: Sha256::new(), written: 0, stop });
    out.write_all(GRAPH_MAGIC)?;
    out.write_all(&VERSION.to_le_bytes())?;
    out.write_all(&u32::try_from(graph.index.dimension())?.to_le_bytes())?;
    out.write_all(&(model.len() as u32).to_le_bytes())?;
    out.write_all(model.as_bytes())?;
    out.write_all(&(graph.len() as u64).to_le_bytes())?;
    graph.index.write(&mut out)?;
    for entry in &graph.values {
        out.write_all(&entry.file_id.to_le_bytes())?;
        out.write_all(entry.fingerprint.as_bytes())?;
    }
    finish(out)
}

pub(super) struct Delta {
    pub(super) added: Vec<(Vec<f32>, Entry)>,
    pub(super) removed: Vec<i64>,
}

pub(super) fn write_delta<W: Write>(out: W, dimension: usize, delta: &Delta, stop: &dyn Fn() -> bool) -> Result<(String, u64)> {
    let mut out = BufWriter::with_capacity(1 << 16, HashingWriter { inner: out, hasher: Sha256::new(), written: 0, stop });
    out.write_all(DELTA_MAGIC)?;
    out.write_all(&VERSION.to_le_bytes())?;
    out.write_all(&u32::try_from(dimension)?.to_le_bytes())?;
    out.write_all(&(delta.added.len() as u64).to_le_bytes())?;
    out.write_all(&(delta.removed.len() as u64).to_le_bytes())?;
    for (vector, entry) in &delta.added {
        ensure!(vector.len() == dimension && entry.fingerprint.len() == FINGERPRINT_BYTES, "Invalid visual index change");
        out.write_all(&entry.file_id.to_le_bytes())?;
        out.write_all(entry.fingerprint.as_bytes())?;
        for value in vector {
            out.write_all(&value.to_le_bytes())?;
        }
    }
    for id in &delta.removed {
        out.write_all(&id.to_le_bytes())?;
    }
    finish(out)
}

struct Source<R> {
    input: R,
    hasher: Sha256,
    remaining: u64,
}
impl<R: Read> Read for Source<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let allowed = buffer.len().min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let read = self.input.read(&mut buffer[..allowed])?;
        self.hasher.update(&buffer[..read]);
        self.remaining -= read as u64;
        Ok(read)
    }
}
impl<R: Read> Source<R> {
    fn fill(&mut self, buffer: &mut [u8]) -> Result<()> {
        ensure!(buffer.len() as u64 <= self.remaining, "Truncated visual index snapshot");
        self.read_exact(buffer)?;
        Ok(())
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut buffer = [0u8; N];
        self.fill(&mut buffer)?;
        Ok(buffer)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.array()?))
    }
    /// Refuses a declared size the rest of the file cannot hold, before sizing any allocation from it.
    fn holds(&self, items: u64, each: u64) -> Result<usize> {
        let bytes = items.checked_mul(each).ok_or_else(|| format_err!("Invalid visual index size"))?;
        ensure!(bytes <= self.remaining, "Truncated visual index snapshot");
        Ok(usize::try_from(items)?)
    }
    fn floats(&mut self, scratch: &mut [u8], out: &mut Vec<f32>) -> Result<()> {
        self.fill(scratch)?;
        out.extend(scratch.as_chunks::<4>().0.iter().map(|bytes| f32::from_le_bytes(*bytes)));
        Ok(())
    }
    fn end(mut self) -> Result<String> {
        ensure!(self.remaining == 0, "Visual index snapshot has trailing data");
        let mut probe = [0u8; 1];
        ensure!(self.input.read(&mut probe)? == 0, "Visual index snapshot has trailing data");
        Ok(hex::encode(self.hasher.finalize()))
    }
}

fn valid_fingerprint(bytes: &[u8]) -> bool {
    bytes.len() == FINGERPRINT_BYTES && bytes.iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}

/// Nothing is returned until every bound and the checksum hold.
pub(super) fn read_graph<R: Read>(input: R, length: u64, expected_hash: &str, shape: &Shape<'_>) -> Result<Graph<Entry>> {
    let mut source = Source { input: BufReader::with_capacity(1 << 16, input), hasher: Sha256::new(), remaining: length };
    ensure!(&source.array::<8>()? == GRAPH_MAGIC, "Not a visual index snapshot");
    ensure!(source.u32()? == VERSION, "Unsupported visual index snapshot version");
    ensure!(source.u32()? as usize == shape.dimension, "Visual index snapshot dimension mismatch");
    let model_length = source.u32()? as usize;
    ensure!(model_length <= MAX_MODEL_BYTES, "Invalid visual index model");
    let mut model = vec![0u8; model_length];
    source.fill(&mut model)?;
    ensure!(model == shape.model.as_bytes(), "Visual index snapshot model mismatch");
    let declared = source.u64()?;
    ensure!(declared <= shape.max_points as u64, "Invalid visual graph capacity");

    let index = Index::read(&mut source, shape.dimension, shape.max_points)?;
    ensure!(index.len() as u64 == declared, "Invalid visual graph capacity");
    for position in 0..index.len() {
        ensure!((shape.valid)(index.vector(position)), "Invalid visual graph vector");
    }

    source.holds(declared, 8 + FINGERPRINT_BYTES as u64)?;
    let mut values = Vec::with_capacity(index.len());
    let mut seen = std::collections::HashSet::with_capacity(index.len());
    for _ in 0..index.len() {
        let id = source.i64()?;
        ensure!(id > 0 && seen.insert(id), "Invalid visual graph entry");
        let fingerprint = source.array::<FINGERPRINT_BYTES>()?;
        ensure!(valid_fingerprint(&fingerprint), "Invalid visual graph entry");
        values.push(Entry { file_id: id, fingerprint: String::from_utf8(fingerprint.to_vec())? });
    }
    ensure!(source.end()? == expected_hash, "Visual graph checksum mismatch");
    Ok(Graph::from_parts(index, values, shape.ef))
}

pub(super) fn read_delta<R: Read>(input: R, length: u64, expected_hash: &str, shape: &Shape<'_>) -> Result<Delta> {
    let mut source = Source { input: BufReader::with_capacity(1 << 16, input), hasher: Sha256::new(), remaining: length };
    ensure!(&source.array::<8>()? == DELTA_MAGIC, "Not a visual index change file");
    ensure!(source.u32()? == VERSION, "Unsupported visual index change version");
    ensure!(source.u32()? as usize == shape.dimension, "Visual index change dimension mismatch");
    let (added, removed) = (source.u64()?, source.u64()?);
    ensure!(added <= shape.max_points as u64 && removed <= shape.max_points as u64, "Invalid visual index change count");
    let dimension = shape.dimension;
    let added = source.holds(added, 8 + FINGERPRINT_BYTES as u64 + 4 * dimension as u64)?;
    let mut delta = Delta { added: Vec::with_capacity(added), removed: Vec::new() };
    let mut scratch = vec![0u8; dimension * 4];
    let mut seen = std::collections::HashSet::with_capacity(added);
    for _ in 0..added {
        let id = source.i64()?;
        ensure!(id > 0 && seen.insert(id), "Invalid visual index change");
        let fingerprint = source.array::<FINGERPRINT_BYTES>()?;
        ensure!(valid_fingerprint(&fingerprint), "Invalid visual index change");
        let mut vector = Vec::with_capacity(dimension);
        source.floats(&mut scratch, &mut vector)?;
        ensure!((shape.valid)(&vector), "Invalid visual index change");
        delta.added.push((vector, Entry { file_id: id, fingerprint: String::from_utf8(fingerprint.to_vec())? }));
    }
    let removed = source.holds(removed, 8)?;
    delta.removed.reserve(removed);
    let mut gone = std::collections::HashSet::with_capacity(removed);
    for _ in 0..removed {
        let id = source.i64()?;
        ensure!(id > 0 && gone.insert(id), "Invalid visual index change");
        delta.removed.push(id);
    }
    ensure!(source.end()? == expected_hash, "Visual index change checksum mismatch");
    Ok(delta)
}
