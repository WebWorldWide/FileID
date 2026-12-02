//! Baseline and extended-sequential Huffman JPEG decoding, as found in MJPEG streams.

mod huffman;
mod idct;
mod tables;

use self::huffman::{BitStream, HuffmanTable};
use self::idct::idct_add_128;
use self::tables::{AC_CHROMA, AC_LUMA, DC_CHROMA, DC_LUMA, ZIGZAG};
use crate::frame::{Plane, Planes};
use crate::limits::check_dimensions;
use crate::{Error, Result};

const MAX_COMPONENTS: usize = 3;

struct Component {
    id: u8,
    h: usize,
    v: usize,
    quant: usize,
    plane: Plane,
    block_cols: usize,
    block_rows: usize,
}

struct Decoder<'a> {
    data: &'a [u8],
    quant: [Option<[u16; 64]>; 4],
    dc: [Option<HuffmanTable>; 4],
    ac: [Option<HuffmanTable>; 4],
    restart_interval: usize,
    components: Vec<Component>,
    width: usize,
    height: usize,
    hmax: usize,
    vmax: usize,
    scans_decoded: usize,
}

fn be16(data: &[u8], at: usize) -> Result<usize> {
    data.get(at..at + 2)
        .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
        .ok_or(Error::Truncated)
}

fn extend(value: u32, bits: u32) -> i32 {
    if bits == 0 {
        0
    } else if value < 1 << (bits - 1) {
        value as i32 - (1 << bits) + 1
    } else {
        value as i32
    }
}

pub fn decode_planes(data: &[u8]) -> Result<Planes> {
    if data.get(..2) != Some(&[0xFF, 0xD8]) {
        return Err(Error::Malformed("missing JPEG start of image"));
    }
    let mut d = Decoder {
        data,
        quant: [None; 4],
        dc: [None, None, None, None],
        ac: [None, None, None, None],
        restart_interval: 0,
        components: Vec::new(),
        width: 0,
        height: 0,
        hmax: 1,
        vmax: 1,
        scans_decoded: 0,
    };
    d.walk_markers()?;
    d.finish()
}

impl Decoder<'_> {
    fn walk_markers(&mut self) -> Result<()> {
        let mut pos = 2;
        loop {
            while self.data.get(pos) == Some(&0xFF) && self.data.get(pos + 1) == Some(&0xFF) {
                pos += 1;
            }
            if self.data.get(pos) != Some(&0xFF) {
                return if self.scans_decoded > 0 {
                    Ok(())
                } else {
                    Err(Error::Malformed("expected a JPEG marker"))
                };
            }
            let marker = *self.data.get(pos + 1).ok_or(Error::Truncated)?;
            pos += 2;
            match marker {
                0xD9 => return Ok(()),
                0x01 | 0xD0..=0xD8 => continue,
                _ => {}
            }
            let len = be16(self.data, pos)?;
            let body = self.data.get(pos + 2..pos + len).ok_or(Error::Truncated)?;
            match marker {
                0xDB => self.read_quant(body)?,
                0xC4 => self.read_huffman(body)?,
                0xC0 | 0xC1 => self.read_frame(body)?,
                0xC2 | 0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                    return Err(Error::Malformed(
                        "only sequential Huffman JPEG is supported",
                    ));
                }
                0xDD => self.restart_interval = be16(body, 0)?,
                0xDA => {
                    pos = self.read_scan(body, pos + len)?;
                    continue;
                }
                _ => {}
            }
            pos += len;
        }
    }

    fn read_quant(&mut self, mut body: &[u8]) -> Result<()> {
        while let Some((&head, rest)) = body.split_first() {
            let (precision, id) = (head >> 4, usize::from(head & 15));
            let width = if precision == 0 { 1 } else { 2 };
            let raw = rest.get(..64 * width).ok_or(Error::Truncated)?;
            let slot = self
                .quant
                .get_mut(id)
                .ok_or(Error::Malformed("bad quantisation table id"))?;
            let mut table = [0u16; 64];
            for (i, entry) in table.iter_mut().enumerate() {
                *entry = if width == 1 {
                    u16::from(raw[i])
                } else {
                    u16::from_be_bytes([raw[2 * i], raw[2 * i + 1]])
                };
            }
            *slot = Some(table);
            body = &rest[64 * width..];
        }
        Ok(())
    }

    fn read_huffman(&mut self, mut body: &[u8]) -> Result<()> {
        while body.len() >= 17 {
            let (class, id) = (body[0] >> 4, usize::from(body[0] & 15));
            let counts: [u8; 16] = body[1..17].try_into().unwrap();
            let total: usize = counts.iter().map(|c| usize::from(*c)).sum();
            let symbols = body.get(17..17 + total).ok_or(Error::Truncated)?;
            let table = HuffmanTable::new(&counts, symbols)?;
            let slot = if class == 0 {
                self.dc.get_mut(id)
            } else {
                self.ac.get_mut(id)
            };
            *slot.ok_or(Error::Malformed("bad Huffman table id"))? = Some(table);
            body = &body[17 + total..];
        }
        Ok(())
    }

    fn read_frame(&mut self, body: &[u8]) -> Result<()> {
        if !self.components.is_empty() {
            return Err(Error::Malformed("duplicate frame header"));
        }
        if body.first() != Some(&8) {
            return Err(Error::Malformed("only 8-bit JPEG is supported"));
        }
        let (height, width) = (be16(body, 1)?, be16(body, 3)?);
        check_dimensions(width as u32, height as u32)?;
        let count = usize::from(*body.get(5).ok_or(Error::Truncated)?);
        if count != 1 && count != MAX_COMPONENTS {
            return Err(Error::Malformed("unsupported component count"));
        }
        let mut specs = Vec::new();
        for i in 0..count {
            let c = body.get(6 + i * 3..9 + i * 3).ok_or(Error::Truncated)?;
            let (h, v) = (usize::from(c[1] >> 4), usize::from(c[1] & 15));
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) || usize::from(c[2]) > 3 {
                return Err(Error::Malformed("bad component sampling"));
            }
            specs.push((c[0], h, v, usize::from(c[2])));
        }
        self.hmax = specs.iter().map(|s| s.1).max().unwrap_or(1);
        self.vmax = specs.iter().map(|s| s.2).max().unwrap_or(1);
        let mcu_cols = width.div_ceil(8 * self.hmax);
        let mcu_rows = height.div_ceil(8 * self.vmax);
        for (id, h, v, quant) in specs {
            let (block_cols, block_rows) = (mcu_cols * h, mcu_rows * v);
            let stride = block_cols * 8;
            self.components.push(Component {
                id,
                h,
                v,
                quant,
                plane: Plane {
                    width: (width * h).div_ceil(self.hmax),
                    height: (height * v).div_ceil(self.vmax),
                    stride,
                    data: vec![0; stride * block_rows * 8],
                },
                block_cols,
                block_rows,
            });
        }
        (self.width, self.height) = (width, height);
        Ok(())
    }

    fn read_scan(&mut self, header: &[u8], data_start: usize) -> Result<usize> {
        if self.components.is_empty() {
            return Err(Error::Malformed("scan before frame header"));
        }
        let count = usize::from(*header.first().ok_or(Error::Truncated)?);
        if count == 0 || count > self.components.len() {
            return Err(Error::Malformed("bad scan component count"));
        }
        let mut selected = Vec::new();
        for i in 0..count {
            let entry = header.get(1 + i * 2..3 + i * 2).ok_or(Error::Truncated)?;
            let index = self
                .components
                .iter()
                .position(|c| c.id == entry[0])
                .ok_or(Error::Malformed("unknown scan component"))?;
            selected.push((
                index,
                usize::from(entry[1] >> 4),
                usize::from(entry[1] & 15),
            ));
        }
        let mut bits = BitStream::new(self.data, data_start);
        self.decode_scan(&selected, &mut bits)?;
        self.scans_decoded += 1;
        Ok(bits.position())
    }

    fn table(&self, class_dc: bool, id: usize, luma: bool) -> Result<HuffmanTable> {
        let slot = if class_dc {
            self.dc.get(id)
        } else {
            self.ac.get(id)
        };
        match slot.ok_or(Error::Malformed("bad table selector"))? {
            Some(table) => Ok(table.clone()),
            None => HuffmanTable::from_spec(match (class_dc, luma) {
                (true, true) => &DC_LUMA,
                (true, false) => &DC_CHROMA,
                (false, true) => &AC_LUMA,
                (false, false) => &AC_CHROMA,
            }),
        }
    }

    fn decode_scan(
        &mut self,
        selected: &[(usize, usize, usize)],
        bits: &mut BitStream<'_>,
    ) -> Result<()> {
        let tables: Vec<_> = selected
            .iter()
            .map(|&(comp, dc, ac)| {
                let luma = self.components[comp].id == 1 || selected.len() == 1;
                Ok((self.table(true, dc, luma)?, self.table(false, ac, luma)?))
            })
            .collect::<Result<_>>()?;
        let quants: Vec<[u16; 64]> = selected
            .iter()
            .map(|&(comp, ..)| {
                self.quant[self.components[comp].quant]
                    .ok_or(Error::Malformed("missing quantisation table"))
            })
            .collect::<Result<_>>()?;
        let interleaved = selected.len() > 1;
        let (units_x, units_y) = if interleaved {
            (
                self.width.div_ceil(8 * self.hmax),
                self.height.div_ceil(8 * self.vmax),
            )
        } else {
            let c = &self.components[selected[0].0];
            (c.plane.width.div_ceil(8), c.plane.height.div_ceil(8))
        };
        let mut predictors = vec![0i32; selected.len()];
        let mut since_restart = 0usize;
        for unit in 0..units_x * units_y {
            if self.restart_interval > 0 && since_restart == self.restart_interval {
                bits.restart()?;
                predictors.fill(0);
                since_restart = 0;
            }
            since_restart += 1;
            let (ux, uy) = (unit % units_x, unit / units_x);
            for (slot, &(comp, ..)) in selected.iter().enumerate() {
                let (h, v) = if interleaved {
                    (self.components[comp].h, self.components[comp].v)
                } else {
                    (1, 1)
                };
                for by in 0..v {
                    for bx in 0..h {
                        let block = [ux * h + bx, uy * v + by];
                        let mut coefficients = [0i32; 64];
                        decode_block(
                            bits,
                            &tables[slot],
                            &quants[slot],
                            &mut predictors[slot],
                            &mut coefficients,
                        )?;
                        let c = &mut self.components[comp];
                        if block[0] < c.block_cols && block[1] < c.block_rows {
                            let stride = c.plane.stride;
                            let offset = block[1] * 8 * stride + block[0] * 8;
                            idct_add_128(&coefficients, &mut c.plane.data[offset..], stride);
                        }
                    }
                }
            }
            if bits.overrun() {
                return Err(Error::Truncated);
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Planes> {
        if self.scans_decoded == 0 {
            return Err(Error::Malformed("JPEG has no image data"));
        }
        Ok(Planes {
            width: self.width as u32,
            height: self.height as u32,
            planes: self.components.into_iter().map(|c| c.plane).collect(),
        })
    }
}

fn decode_block(
    bits: &mut BitStream<'_>,
    (dc, ac): &(HuffmanTable, HuffmanTable),
    quant: &[u16; 64],
    predictor: &mut i32,
    out: &mut [i32; 64],
) -> Result<()> {
    let category = u32::from(dc.decode(bits)?);
    if category > 11 {
        return Err(Error::Malformed("bad DC category"));
    }
    *predictor = predictor.wrapping_add(extend(bits.read(category), category));
    out[0] = predictor.wrapping_mul(i32::from(quant[0]));
    let mut k = 1;
    while k < 64 {
        let symbol = ac.decode(bits)?;
        let (run, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
        if size == 0 {
            if run == 15 {
                k += 16;
                continue;
            }
            break;
        }
        k += run;
        if k > 63 {
            return Err(Error::Malformed("AC coefficient index out of range"));
        }
        out[ZIGZAG[k]] = extend(bits.read(size), size).wrapping_mul(i32::from(quant[k]));
        k += 1;
    }
    Ok(())
}
