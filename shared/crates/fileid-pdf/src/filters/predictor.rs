//! PNG and TIFF predictors applied after Flate or LZW decoding.

use crate::error::{PdfError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    pub predictor: i64,
    pub colors: usize,
    pub bits_per_component: usize,
    pub columns: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            predictor: 1,
            colors: 1,
            bits_per_component: 8,
            columns: 1,
        }
    }
}

pub fn apply(data: Vec<u8>, p: Params) -> Result<Vec<u8>> {
    match p.predictor {
        0 | 1 => Ok(data),
        2 => tiff(data, p),
        10..=15 => png(&data, p),
        _ => Err(PdfError::Unsupported("predictor")),
    }
}

fn row_bytes(p: Params) -> Option<usize> {
    let bits = p
        .colors
        .checked_mul(p.bits_per_component)?
        .checked_mul(p.columns)?;
    Some(bits.div_ceil(8)).filter(|&n| n > 0 && n <= 1 << 28)
}

fn png(data: &[u8], p: Params) -> Result<Vec<u8>> {
    let row = row_bytes(p).ok_or(PdfError::Malformed("predictor geometry"))?;
    let bpp = (p.colors * p.bits_per_component).div_ceil(8).max(1);
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut prev_start: Option<usize> = None;
    for chunk in data.chunks(row + 1) {
        let (&filter, body) = chunk
            .split_first()
            .ok_or(PdfError::Malformed("predictor row"))?;
        let start = out.len();
        out.extend_from_slice(body);
        for i in 0..body.len() {
            let left = if i >= bpp { out[start + i - bpp] } else { 0 };
            let (up, up_left) = match prev_start {
                Some(ps) => (out[ps + i], if i >= bpp { out[ps + i - bpp] } else { 0 }),
                None => (0, 0),
            };
            let add = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => paeth(left, up, up_left),
                _ => 0,
            };
            out[start + i] = out[start + i].wrapping_add(add);
        }
        prev_start = Some(start);
    }
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn tiff(mut data: Vec<u8>, p: Params) -> Result<Vec<u8>> {
    if p.bits_per_component != 8 {
        return Err(PdfError::Unsupported(
            "TIFF predictor with other than 8 bits",
        ));
    }
    let row = row_bytes(p).ok_or(PdfError::Malformed("predictor geometry"))?;
    for line in data.chunks_mut(row) {
        for i in p.colors..line.len() {
            line[i] = line[i].wrapping_add(line[i - p.colors]);
        }
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(predictor: i64, colors: usize, columns: usize) -> Params {
        Params {
            predictor,
            colors,
            bits_per_component: 8,
            columns,
        }
    }

    #[test]
    fn png_up_and_sub_filters_reconstruct_rows() {
        let data = vec![1, 1, 1, 1, 2, 1, 1, 1];
        let got = apply(data, params(15, 1, 3)).unwrap();
        assert_eq!(got, [1, 2, 3, 2, 3, 4]);
    }

    #[test]
    fn png_average_and_paeth_filters() {
        let data = vec![0, 10, 20, 3, 5, 5, 4, 1, 1];
        let got = apply(data, params(12, 1, 2)).unwrap();
        assert_eq!(got[..2], [10, 20]);
        assert_eq!(got[2..4], [10, 20]);
        assert_eq!(got[4..], [11, 21]);
    }

    #[test]
    fn paeth_picks_the_closest_neighbour() {
        assert_eq!(paeth(10, 20, 10), 20);
        assert_eq!(paeth(10, 10, 20), 10);
        assert_eq!(paeth(0, 0, 0), 0);
    }

    #[test]
    fn tiff_predictor_accumulates_per_component() {
        let got = apply(vec![1, 2, 1, 1, 1, 1], params(2, 2, 3)).unwrap();
        assert_eq!(got, [1, 2, 2, 3, 3, 4]);
    }

    #[test]
    fn predictor_one_is_identity_and_unknown_is_unsupported() {
        assert_eq!(apply(vec![1, 2], params(1, 1, 2)).unwrap(), [1, 2]);
        assert!(apply(vec![1], params(99, 1, 1)).is_err());
    }

    #[test]
    fn short_last_row_is_tolerated() {
        let got = apply(vec![2, 1, 1, 2, 1], params(15, 1, 2)).unwrap();
        assert_eq!(got, [1, 1, 2]);
    }
}
