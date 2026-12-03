//! The range decoder shared by SILK and CELT (RFC 6716 section 4.1).

const SYM_BITS: u32 = 8;
const CODE_TOP: u32 = 1 << 31;
const CODE_BOT: u32 = CODE_TOP >> SYM_BITS;
const CODE_EXTRA: u32 = 7;
const UINT_BITS: u32 = 8;
const WINDOW_SIZE: u32 = 32;
pub const BITRES: u32 = 3;

pub struct RangeDecoder<'a> {
    buf: &'a [u8],
    offs: usize,
    end_offs: usize,
    end_window: u32,
    nend_bits: u32,
    pub nbits_total: i32,
    pub rng: u32,
    val: u32,
    ext: u32,
    rem: i32,
    pub error: bool,
}

pub fn ilog(x: u32) -> i32 {
    32 - x.leading_zeros() as i32
}

impl<'a> RangeDecoder<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        let mut dec = Self {
            buf,
            offs: 0,
            end_offs: 0,
            end_window: 0,
            nend_bits: 0,
            nbits_total: 32 + 1 - (((32 - CODE_EXTRA) / SYM_BITS) * SYM_BITS) as i32,
            rng: 1 << CODE_EXTRA,
            val: 0,
            ext: 0,
            rem: 0,
            error: false,
        };
        dec.rem = dec.read_byte();
        dec.val = dec.rng - 1 - (dec.rem as u32 >> (SYM_BITS - CODE_EXTRA));
        dec.normalize();
        dec
    }

    /// Shortens the buffer by `bytes` at the end, as when a redundancy frame follows the main frame.
    pub fn truncate(&mut self, bytes: usize) {
        self.buf = &self.buf[..self.buf.len() - bytes];
    }

    pub fn storage(&self) -> usize {
        self.buf.len()
    }

    fn read_byte(&mut self) -> i32 {
        match self.buf.get(self.offs) {
            Some(&b) => {
                self.offs += 1;
                i32::from(b)
            }
            None => 0,
        }
    }

    fn read_byte_from_end(&mut self) -> u32 {
        if self.end_offs < self.buf.len() {
            self.end_offs += 1;
            u32::from(self.buf[self.buf.len() - self.end_offs])
        } else {
            0
        }
    }

    fn normalize(&mut self) {
        while self.rng <= CODE_BOT {
            self.nbits_total += SYM_BITS as i32;
            self.rng <<= SYM_BITS;
            let mut sym = self.rem;
            self.rem = self.read_byte();
            sym = ((sym << SYM_BITS) | self.rem) >> (SYM_BITS - CODE_EXTRA);
            self.val = ((self.val << SYM_BITS).wrapping_add(255 & !(sym as u32))) & (CODE_TOP - 1);
        }
    }

    pub fn decode(&mut self, ft: u32) -> u32 {
        self.ext = self.rng / ft;
        let s = self.val / self.ext;
        ft - (s + 1).min(ft)
    }

    pub fn decode_bin(&mut self, bits: u32) -> u32 {
        self.ext = self.rng >> bits;
        let s = self.val / self.ext;
        (1 << bits) - (s + 1).min(1 << bits)
    }

    pub fn update(&mut self, fl: u32, fh: u32, ft: u32) {
        let s = self.ext.wrapping_mul(ft - fh);
        self.val = self.val.wrapping_sub(s);
        self.rng = if fl > 0 {
            self.ext.wrapping_mul(fh - fl)
        } else {
            self.rng.wrapping_sub(s)
        };
        self.normalize();
    }

    pub fn bit_logp(&mut self, logp: u32) -> bool {
        let r = self.rng;
        let d = self.val;
        let s = r >> logp;
        let ret = d < s;
        if !ret {
            self.val = d - s;
        }
        self.rng = if ret { s } else { r - s };
        self.normalize();
        ret
    }

    /// Every table ends in 0, so the search always stops inside it.
    pub fn icdf(&mut self, icdf: &[u8], ftb: u32) -> usize {
        let mut s = self.rng;
        let d = self.val;
        let r = s >> ftb;
        let mut ret = 0usize;
        let mut t;
        loop {
            t = s;
            s = r.wrapping_mul(u32::from(icdf[ret]));
            if d >= s {
                break;
            }
            ret += 1;
        }
        self.val = d.wrapping_sub(s);
        self.rng = t.wrapping_sub(s);
        self.normalize();
        ret
    }

    pub fn uint(&mut self, ft: u32) -> u32 {
        let mut ft = ft - 1;
        let ftb = ilog(ft) as u32;
        if ftb > UINT_BITS {
            let shift = ftb - UINT_BITS;
            let top = (ft >> shift) + 1;
            let s = self.decode(top);
            self.update(s, s + 1, top);
            let t = (s << shift) | self.bits(shift);
            if t <= ft {
                return t;
            }
            self.error = true;
            ft
        } else {
            ft += 1;
            let s = self.decode(ft);
            self.update(s, s + 1, ft);
            s
        }
    }

    pub fn bits(&mut self, bits: u32) -> u32 {
        let mut window = self.end_window;
        let mut available = self.nend_bits;
        if available < bits {
            loop {
                window |= self.read_byte_from_end() << available;
                available += SYM_BITS;
                if available > WINDOW_SIZE - SYM_BITS {
                    break;
                }
            }
        }
        let ret = window & ((1u32 << bits) - 1);
        window >>= bits;
        available -= bits;
        self.end_window = window;
        self.nend_bits = available;
        self.nbits_total += bits as i32;
        ret
    }

    pub fn tell(&self) -> i32 {
        self.nbits_total - ilog(self.rng)
    }

    pub fn tell_frac(&self) -> u32 {
        const CORRECTION: [u32; 8] = [35733, 38967, 42495, 46340, 50535, 55109, 60097, 65535];
        let nbits = (self.nbits_total as u32) << BITRES;
        let mut l = ilog(self.rng);
        let r = self.rng >> (l - 16);
        let mut b = ((r >> 12) - 8) as usize;
        if r > CORRECTION[b] {
            b += 1;
        }
        l = (l << 3) + b as i32;
        nbits.wrapping_sub(l as u32)
    }
}
