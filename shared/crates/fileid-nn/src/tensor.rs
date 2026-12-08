//! Dense row-major tensors. Every float type a model stores is computed in f32 and every integer
//! type in i64, so kernels see three element types. Half-precision weights may stay stored as f16
//! ([`Data::F16`]) until load-time packing widens them, exactly, as they are used; no operator ever
//! receives one.

use crate::error::{Result, bail, ensure};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DType {
    F32,
    I64,
    Bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    F32(Vec<f32>),
    I64(Vec<i64>),
    Bool(Vec<bool>),
    /// f32 values stored as IEEE half bits.
    F16(Vec<u16>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub data: Data,
}

impl Data {
    pub fn len(&self) -> usize {
        match self {
            Data::F32(v) => v.len(),
            Data::I64(v) => v.len(),
            Data::Bool(v) => v.len(),
            Data::F16(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn dtype(&self) -> DType {
        match self {
            Data::F32(_) | Data::F16(_) => DType::F32,
            Data::I64(_) => DType::I64,
            Data::Bool(_) => DType::Bool,
        }
    }
}

pub fn numel(shape: &[usize]) -> usize {
    shape.iter().product()
}

/// Elements of `shape`, or an error past `limit` (also on overflow).
pub fn checked_numel(shape: &[usize], limit: usize) -> Result<usize> {
    let mut n = 1usize;
    for &d in shape {
        n = match n.checked_mul(d) {
            Some(n) if n <= limit => n,
            _ => bail!("tensor of shape {shape:?} exceeds {limit} elements"),
        };
    }
    Ok(n)
}

impl Tensor {
    pub fn f32(shape: Vec<usize>, data: Vec<f32>) -> Self {
        debug_assert_eq!(numel(&shape), data.len());
        Self {
            shape,
            data: Data::F32(data),
        }
    }

    pub fn i64(shape: Vec<usize>, data: Vec<i64>) -> Self {
        debug_assert_eq!(numel(&shape), data.len());
        Self {
            shape,
            data: Data::I64(data),
        }
    }

    pub fn bool(shape: Vec<usize>, data: Vec<bool>) -> Self {
        debug_assert_eq!(numel(&shape), data.len());
        Self {
            shape,
            data: Data::Bool(data),
        }
    }

    pub fn scalar_f32(v: f32) -> Self {
        Self::f32(Vec::new(), vec![v])
    }

    pub fn dtype(&self) -> DType {
        self.data.dtype()
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn as_f32(&self) -> Result<&[f32]> {
        match &self.data {
            Data::F32(v) => Ok(v),
            Data::F16(_) => bail!("half-precision storage reached an operator"),
            other => bail!("expected an f32 tensor, got {:?}", other.dtype()),
        }
    }

    pub fn as_i64(&self) -> Result<&[i64]> {
        match &self.data {
            Data::I64(v) => Ok(v),
            other => bail!("expected an integer tensor, got {:?}", other.dtype()),
        }
    }

    pub fn as_bool(&self) -> Result<&[bool]> {
        match &self.data {
            Data::Bool(v) => Ok(v),
            other => bail!("expected a bool tensor, got {:?}", other.dtype()),
        }
    }

    /// Integer values of a shape-like tensor (i64, or f32 holding integers).
    pub fn to_i64_vec(&self) -> Result<Vec<i64>> {
        match &self.data {
            Data::I64(v) => Ok(v.clone()),
            Data::F32(v) => Ok(v.iter().map(|x| *x as i64).collect()),
            Data::Bool(v) => Ok(v.iter().map(|x| i64::from(*x)).collect()),
            Data::F16(v) => Ok(v.iter().map(|x| f16_to_f32(*x) as i64).collect()),
        }
    }

    pub fn to_f32_vec(&self) -> Vec<f32> {
        match &self.data {
            Data::F32(v) => v.clone(),
            Data::I64(v) => v.iter().map(|x| *x as f32).collect(),
            Data::Bool(v) => v.iter().map(|x| f32::from(u8::from(*x))).collect(),
            Data::F16(v) => {
                let mut out = vec![0f32; v.len()];
                widen_f16(v, &mut out);
                out
            }
        }
    }

    pub fn is_half(&self) -> bool {
        matches!(self.data, Data::F16(_))
    }

    /// The tensor with half-precision storage widened to f32.
    pub fn widened(self) -> Tensor {
        match self.data {
            Data::F16(_) => Tensor::f32(self.shape.clone(), self.to_f32_vec()),
            _ => self,
        }
    }

    pub fn reshaped(mut self, shape: Vec<usize>) -> Result<Self> {
        ensure!(
            numel(&shape) == self.len(),
            "cannot reshape {:?} to {shape:?}",
            self.shape
        );
        self.shape = shape;
        Ok(self)
    }
}

/// IEEE half to single precision, exact for every input including subnormals, infinities and NaN.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exponent = u32::from((h >> 10) & 0x1f);
    let mantissa = u32::from(h & 0x3ff);
    let bits = match (exponent, mantissa) {
        (0, 0) => sign,
        (0, m) => {
            let shift = m.leading_zeros() - 21;
            let m = (m << shift) & 0x3ff;
            sign | ((113 - shift) << 23) | (m << 13)
        }
        (0x1f, m) => sign | 0x7f80_0000 | (m << 13),
        (e, m) => sign | ((e + 112) << 23) | (m << 13),
    };
    f32::from_bits(bits)
}

/// [`f16_to_f32`] over a slice, branch-free so it vectorizes.
pub fn widen_f16(src: &[u16], dst: &mut [f32]) {
    const MAGIC: f32 = f32::from_bits(113 << 23);
    for (d, &h) in dst.iter_mut().zip(src) {
        let h = u32::from(h);
        let shifted = (h & 0x7fff) << 13;
        let exponent = shifted & 0x0f80_0000;
        let normal = shifted + ((127 - 15) << 23);
        let normal = if exponent == 0x0f80_0000 {
            normal + ((128 - 16) << 23)
        } else {
            normal
        };
        let subnormal = (f32::from_bits(normal + (1 << 23)) - MAGIC).to_bits();
        let bits = if exponent == 0 { subnormal } else { normal };
        *d = f32::from_bits(bits | ((h & 0x8000) << 16));
    }
}

pub fn bf16_to_f32(h: u16) -> f32 {
    f32::from_bits(u32::from(h) << 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_precision_widens_exactly() {
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0x7bff), 65504.0);
        assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x03ff), 1023.0 * 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x0400), 2f32.powi(-14));
        assert_eq!(f16_to_f32(0x8000).to_bits(), 0x8000_0000);
        assert_eq!(f16_to_f32(0x7c00), f32::INFINITY);
        assert!(f16_to_f32(0x7e00).is_nan());
        assert_eq!(f16_to_f32(0x3555), 0.333_251_95);
        assert_eq!(bf16_to_f32(0x3f80), 1.0);
    }

    #[test]
    fn vector_widening_matches_scalar_for_every_half() {
        let all: Vec<u16> = (0..=u16::MAX).collect();
        let mut wide = vec![0f32; all.len()];
        widen_f16(&all, &mut wide);
        for (h, w) in all.iter().zip(&wide) {
            assert_eq!(w.to_bits(), f16_to_f32(*h).to_bits(), "{h:#06x}");
        }
    }

    #[test]
    fn element_counts_are_capped() {
        assert_eq!(checked_numel(&[2, 3], 6).unwrap(), 6);
        assert!(checked_numel(&[2, 4], 6).is_err());
        assert!(checked_numel(&[usize::MAX, 2], usize::MAX).is_err());
    }
}
