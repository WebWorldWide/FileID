//! Floor types 0 (line spectral pairs) and 1 (piecewise linear), setup parsing and curve synthesis.

use super::bitreader::{BitReader, ilog};
use super::codebook::Codebook;
use crate::{Error, Result};

const MAX_X: usize = 65;
const RANGES: [i32; 4] = [256, 128, 86, 64];

pub(super) struct Class {
    dims: usize,
    subclass_bits: u32,
    master: usize,
    subbooks: Vec<Option<usize>>,
}

pub(super) struct Floor1 {
    partition_classes: Vec<usize>,
    classes: Vec<Class>,
    multiplier: i32,
    x: Vec<i32>,
    order: Vec<usize>,
    low: Vec<usize>,
    high: Vec<usize>,
}

pub(super) struct Floor0 {
    order: usize,
    bark_map_size: usize,
    amplitude_bits: u32,
    amplitude_offset: f64,
    books: Vec<usize>,
    maps: [Vec<i32>; 2],
}

pub(super) enum Floor {
    Zero(Floor0),
    One(Floor1),
}

fn bark(x: f64) -> f64 {
    13.1 * (0.00074 * x).atan() + 2.24 * (0.000_000_018_5 * x * x).atan() + 0.0001 * x
}

fn book_index(r: &mut BitReader, books: &[Codebook]) -> Result<usize> {
    let index = r.take(8)? as usize;
    if index >= books.len() {
        return Err(Error::Malformed("vorbis floor codebook"));
    }
    Ok(index)
}

impl Floor {
    pub fn parse(r: &mut BitReader, books: &[Codebook], block_sizes: [usize; 2]) -> Result<Self> {
        match r.take(16)? {
            0 => Floor0::parse(r, books, block_sizes).map(Self::Zero),
            1 => Floor1::parse(r, books).map(Self::One),
            _ => Err(Error::Malformed("vorbis floor type")),
        }
    }

    /// Writes the curve for a block of `half * 2` samples. Returns false when the channel has no floor in this packet.
    pub fn decode(
        &self,
        books: &[Codebook],
        r: &mut BitReader,
        blockflag: usize,
        out: &mut [f32],
    ) -> bool {
        match self {
            Self::Zero(floor) => floor.decode(books, r, blockflag, out),
            Self::One(floor) => floor.decode(books, r, out),
        }
    }
}

impl Floor0 {
    fn parse(r: &mut BitReader, books: &[Codebook], block_sizes: [usize; 2]) -> Result<Self> {
        let order = r.take(8)? as usize;
        let rate = f64::from(r.take(16)?);
        let bark_map_size = r.take(16)? as usize;
        let amplitude_bits = r.take(6)?;
        let amplitude_offset = f64::from(r.take(8)?);
        let count = r.take(4)? as usize + 1;
        let mut used = Vec::new();
        for _ in 0..count {
            let index = book_index(r, books)?;
            if !books[index].has_vectors() {
                return Err(Error::Malformed("vorbis floor 0 codebook has no lookup"));
            }
            used.push(index);
        }
        if order == 0 || bark_map_size == 0 || rate == 0.0 || amplitude_bits > 32 {
            return Err(Error::Malformed("vorbis floor 0 parameters"));
        }
        let maps = block_sizes.map(|size| {
            let half = size / 2;
            let scale = bark_map_size as f64 / bark(0.5 * rate);
            (0..half)
                .map(|i| {
                    ((bark(rate * i as f64 / (2.0 * half as f64)) * scale).floor() as i32)
                        .min(bark_map_size as i32 - 1)
                })
                .collect()
        });
        Ok(Self {
            order,
            bark_map_size,
            amplitude_bits,
            amplitude_offset,
            books: used,
            maps,
        })
    }

    fn decode(
        &self,
        books: &[Codebook],
        r: &mut BitReader,
        blockflag: usize,
        out: &mut [f32],
    ) -> bool {
        let amplitude = r.read(self.amplitude_bits);
        if amplitude == 0 || r.overrun() {
            return false;
        }
        let which = r.read(ilog(self.books.len() as u32)) as usize;
        let Some(&index) = self.books.get(which) else {
            return false;
        };
        let book = &books[index];
        let mut coefficients: Vec<f64> = Vec::with_capacity(self.order + book.dims);
        let mut last = 0f64;
        while coefficients.len() < self.order {
            let Some(vector) = book.vector(r) else {
                return false;
            };
            for &value in vector {
                let value = f64::from(value) + last;
                coefficients.push(value);
            }
            last = *coefficients.last().unwrap_or(&0.0);
        }
        coefficients.truncate(self.order);
        let cosines: Vec<f64> = coefficients.iter().map(|c| c.cos()).collect();
        let amplitude_scale = f64::from(amplitude) * self.amplitude_offset
            / ((1u64 << self.amplitude_bits) - 1) as f64;
        let map = &self.maps[blockflag];
        let mut cached = (-1i32, 0f32);
        for (slot, &entry) in out.iter_mut().zip(map) {
            if cached.0 != entry {
                let omega = std::f64::consts::PI * f64::from(entry) / self.bark_map_size as f64;
                let value = self.curve_at(&cosines, omega.cos(), amplitude_scale);
                cached = (entry, value as f32);
            }
            *slot = cached.1;
        }
        true
    }

    fn curve_at(&self, cosines: &[f64], cos_omega: f64, amplitude_scale: f64) -> f64 {
        let term = |c: f64| 4.0 * (c - cos_omega) * (c - cos_omega);
        let order = self.order;
        let (p, q) = if order % 2 == 1 {
            let p = (1.0 - cos_omega * cos_omega)
                * (0..(order - 1) / 2)
                    .map(|j| term(cosines[2 * j + 1]))
                    .product::<f64>();
            let q = 0.25
                * (0..=(order - 1) / 2)
                    .map(|j| term(cosines[2 * j]))
                    .product::<f64>();
            (p, q)
        } else {
            let p = (1.0 - cos_omega) / 2.0
                * (0..order / 2)
                    .map(|j| term(cosines[2 * j + 1]))
                    .product::<f64>();
            let q = (1.0 + cos_omega) / 2.0
                * (0..order / 2)
                    .map(|j| term(cosines[2 * j]))
                    .product::<f64>();
            (p, q)
        };
        (0.115_129_25 * (amplitude_scale / (p + q).sqrt() - self.amplitude_offset)).exp()
    }
}

impl Floor1 {
    fn parse(r: &mut BitReader, books: &[Codebook]) -> Result<Self> {
        let partitions = r.take(5)? as usize;
        let partition_classes: Vec<usize> = (0..partitions)
            .map(|_| r.take(4).map(|c| c as usize))
            .collect::<Result<_>>()?;
        let class_count = partition_classes.iter().max().map_or(0, |m| m + 1);
        let mut classes = Vec::with_capacity(class_count);
        for _ in 0..class_count {
            let dims = r.take(3)? as usize + 1;
            let subclass_bits = r.take(2)?;
            let master = if subclass_bits > 0 {
                book_index(r, books)?
            } else {
                0
            };
            let mut subbooks = Vec::new();
            for _ in 0..1usize << subclass_bits {
                let value = r.take(8)? as usize;
                subbooks.push(match value.checked_sub(1) {
                    Some(index) if index < books.len() => Some(index),
                    Some(_) => return Err(Error::Malformed("vorbis floor 1 subclass book")),
                    None => None,
                });
            }
            classes.push(Class {
                dims,
                subclass_bits,
                master,
                subbooks,
            });
        }
        let multiplier = r.take(2)? as i32 + 1;
        let range_bits = r.take(4)?;
        let mut x = vec![0, 1 << range_bits];
        for &class in &partition_classes {
            for _ in 0..classes[class].dims {
                x.push(r.take(range_bits)? as i32);
            }
        }
        if x.len() > MAX_X {
            return Err(Error::Malformed("vorbis floor 1 point count"));
        }
        let mut order: Vec<usize> = (0..x.len()).collect();
        // At most 65 points: insertion sort, stable like `sort_by_key`, without compiling a `slice::sort` copy.
        for i in 1..order.len() {
            let mut j = i;
            while j > 0 && x[order[j - 1]] > x[order[j]] {
                order.swap(j - 1, j);
                j -= 1;
            }
        }
        if order.windows(2).any(|w| x[w[0]] == x[w[1]]) {
            return Err(Error::Malformed("vorbis floor 1 duplicate point"));
        }
        let (mut low, mut high) = (vec![0; x.len()], vec![0; x.len()]);
        for i in 2..x.len() {
            let below = (0..i).filter(|&j| x[j] < x[i]).max_by_key(|&j| x[j]);
            let above = (0..i).filter(|&j| x[j] > x[i]).min_by_key(|&j| x[j]);
            (low[i], high[i]) = (below.unwrap_or(0), above.unwrap_or(1));
        }
        Ok(Self {
            partition_classes,
            classes,
            multiplier,
            x,
            order,
            low,
            high,
        })
    }

    fn decode(&self, books: &[Codebook], r: &mut BitReader, out: &mut [f32]) -> bool {
        if !r.flag() {
            return false;
        }
        let range = RANGES[self.multiplier as usize - 1];
        let bits = ilog(range as u32 - 1);
        let count = self.x.len();
        let mut y = [0i32; MAX_X];
        y[0] = r.read(bits) as i32;
        y[1] = r.read(bits) as i32;
        let mut at = 2;
        for &class in &self.partition_classes {
            let class = &self.classes[class];
            let mask = (1u32 << class.subclass_bits) - 1;
            let mut selector = 0;
            if class.subclass_bits > 0 {
                let Some(entry) = books[class.master].scalar(r) else {
                    return false;
                };
                selector = entry;
            }
            for _ in 0..class.dims {
                y[at] = match class.subbooks[(selector & mask) as usize] {
                    Some(book) => match books[book].scalar(r) {
                        Some(entry) => entry as i32,
                        None => return false,
                    },
                    None => 0,
                };
                selector >>= class.subclass_bits;
                at += 1;
            }
        }
        if r.overrun() {
            return false;
        }

        let mut value = [0i32; MAX_X];
        let mut keep = [false; MAX_X];
        (value[0], value[1]) = (y[0], y[1]);
        (keep[0], keep[1]) = (true, true);
        for i in 2..count {
            let (low, high) = (self.low[i], self.high[i]);
            let predicted = predict(
                self.x[low],
                value[low],
                self.x[high],
                value[high],
                self.x[i],
            );
            let highroom = range - predicted;
            let lowroom = predicted;
            let room = highroom.min(lowroom) * 2;
            let v = y[i];
            if v == 0 {
                value[i] = predicted;
                continue;
            }
            keep[low] = true;
            keep[high] = true;
            keep[i] = true;
            let adjusted = if v >= room {
                if highroom > lowroom {
                    v - lowroom + predicted
                } else {
                    predicted - v + highroom - 1
                }
            } else if v & 1 != 0 {
                predicted - (v + 1) / 2
            } else {
                predicted + v / 2
            };
            value[i] = adjusted.clamp(0, range - 1);
        }

        let half = out.len() as i32;
        let table = inverse_db();
        let mut line = |x0: i32, y0: i32, x1: i32, y1: i32| {
            let slope = y1 - y0;
            let width = x1 - x0;
            let base = slope / width;
            let sign = if slope < 0 { base - 1 } else { base + 1 };
            let rest = slope.abs() - base.abs() * width;
            let (mut y, mut error) = (y0, 0);
            for x in x0..x1.min(half) {
                out[x as usize] = table[y.clamp(0, 255) as usize];
                error += rest;
                if error >= width {
                    error -= width;
                    y += sign;
                } else {
                    y += base;
                }
            }
        };
        let first = self.order[0];
        let (mut left_x, mut left_y) = (self.x[first], value[first] * self.multiplier);
        for &i in &self.order[1..] {
            if keep[i] {
                let y = value[i] * self.multiplier;
                line(left_x, left_y, self.x[i], y);
                (left_x, left_y) = (self.x[i], y);
            }
        }
        if left_x < half {
            line(left_x, left_y, half, left_y);
        }
        true
    }
}

fn predict(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let slope = y1 - y0;
    let offset = slope.abs() * (x - x0) / (x1 - x0);
    if slope < 0 { y0 - offset } else { y0 + offset }
}

fn inverse_db() -> &'static [f32; 256] {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| 10f64.powf((i as f64 - 255.0) * 0.546_875 / 20.0) as f32)
    })
}

#[cfg(test)]
mod tests {
    use super::super::codebook::Budget;
    use super::*;

    struct Bits(Vec<bool>);

    impl Bits {
        fn put(&mut self, value: u64, count: u32) {
            self.0.extend((0..count).map(|i| value >> i & 1 != 0));
        }

        fn bytes(&self) -> Vec<u8> {
            let mut bytes = vec![0u8; self.0.len().div_ceil(8) + 8];
            for (i, _) in self.0.iter().enumerate().filter(|(_, b)| **b) {
                bytes[i / 8] |= 1 << (i % 8);
            }
            bytes
        }
    }

    /// A book with one used entry whose number is in the millions, as a damaged file can declare.
    fn huge_entry_book() -> Codebook {
        let entries = 3_000_000u64;
        let mut bits = Bits(Vec::new());
        bits.put(0x56_4342, 24);
        bits.put(1, 16);
        bits.put(entries, 24);
        bits.put(0, 1);
        bits.put(1, 1);
        for entry in 0..entries {
            bits.put(u64::from(entry == entries - 1), 1);
            if entry == entries - 1 {
                bits.put(0, 5);
            }
        }
        bits.put(0, 4);
        Codebook::parse(&mut BitReader::new(&bits.bytes()), &mut Budget::new()).unwrap()
    }

    #[test]
    fn floor_one_values_far_outside_the_range_do_not_overflow() {
        let books = [huge_entry_book()];
        let mut setup = Bits(Vec::new());
        setup.put(1, 5);
        setup.put(0, 4);
        setup.put(1, 3);
        setup.put(0, 2);
        setup.put(1, 8);
        setup.put(0, 2);
        setup.put(15, 4);
        setup.put(1 << 14, 15);
        setup.put(1 << 13, 15);
        let floor = Floor1::parse(&mut BitReader::new(&setup.bytes()), &books).unwrap();
        let mut packet = Bits(Vec::new());
        packet.put(1, 1);
        packet.put(0, 8);
        packet.put(0, 8);
        packet.put(0, 2);
        let bytes = packet.bytes();
        let mut out = vec![0f32; 1024];
        for _ in 0..2 {
            floor.decode(&books, &mut BitReader::new(&bytes), &mut out);
        }
        assert!(out.iter().all(|v| v.is_finite()));
    }
}
