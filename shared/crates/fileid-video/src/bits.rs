//! MSB-first bit reader with Exp-Golomb support, for parameter sets.

use crate::{Error, Result};

pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn bit(&mut self) -> Result<u32> {
        let byte = self.data.get(self.pos / 8).ok_or(Error::Truncated)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Ok(u32::from(bit))
    }

    pub fn bits(&mut self, n: u32) -> Result<u32> {
        if n > 32 {
            return Err(Error::Malformed("bit read wider than 32"));
        }
        (0..n).try_fold(0u32, |acc, _| Ok(acc << 1 | self.bit()?))
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        let end = self.pos.checked_add(n).ok_or(Error::Truncated)?;
        if end > self.data.len() * 8 {
            return Err(Error::Truncated);
        }
        self.pos = end;
        Ok(())
    }

    pub fn ue(&mut self) -> Result<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return Err(Error::Malformed("Exp-Golomb code too long"));
            }
        }
        Ok(((1u64 << zeros) - 1 + u64::from(self.bits(zeros)?)) as u32)
    }

    pub fn se(&mut self) -> Result<i32> {
        let k = i64::from(self.ue()?);
        Ok(if k % 2 == 1 { (k + 1) / 2 } else { -(k / 2) } as i32)
    }
}

pub fn strip_emulation_prevention(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fixed_and_exp_golomb_values() {
        let mut r = BitReader::new(&[0b1010_1101, 0b1000_0000]);
        assert_eq!(r.bits(3).unwrap(), 0b101);
        assert_eq!(r.ue().unwrap(), 2);
        assert_eq!(r.se().unwrap(), -1);
    }

    #[test]
    fn running_out_of_bits_is_truncated() {
        let mut r = BitReader::new(&[0]);
        assert!(matches!(
            r.ue(),
            Err(Error::Truncated) | Err(Error::Malformed(_))
        ));
        assert!(matches!(BitReader::new(&[]).bit(), Err(Error::Truncated)));
    }

    #[test]
    fn emulation_prevention_bytes_are_removed() {
        assert_eq!(
            strip_emulation_prevention(&[0, 0, 3, 1, 0, 0, 3]),
            vec![0, 0, 1, 0, 0]
        );
    }
}
