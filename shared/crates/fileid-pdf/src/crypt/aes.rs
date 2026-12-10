//! AES-128 and AES-256 (FIPS 197) in CBC mode: decryption for AESV2/AESV3 strings and streams,
//! encryption for the revision 6 password hash.

const fn xtime(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 != 0 { 0x1b } else { 0 }
}

const fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0;
    while b != 0 {
        if b & 1 != 0 {
            out ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    out
}

const SBOX: [u8; 256] = {
    let mut table = [0u8; 256];
    let mut x = 0usize;
    while x < 256 {
        let mut inverse = 0u8;
        if x != 0 {
            let mut y = 1usize;
            while y < 256 {
                if gmul(x as u8, y as u8) == 1 {
                    inverse = y as u8;
                    break;
                }
                y += 1;
            }
        }
        let b = inverse;
        table[x] = b
            ^ b.rotate_left(1)
            ^ b.rotate_left(2)
            ^ b.rotate_left(3)
            ^ b.rotate_left(4)
            ^ 0x63;
        x += 1;
    }
    table
};

const INV_SBOX: [u8; 256] = {
    let mut table = [0u8; 256];
    let mut x = 0;
    while x < 256 {
        table[SBOX[x] as usize] = x as u8;
        x += 1;
    }
    table
};

const fn column(a: u8, b: u8, c: u8, d: u8) -> u32 {
    (a as u32) << 24 | (b as u32) << 16 | (c as u32) << 8 | d as u32
}

const TE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut x = 0;
    while x < 256 {
        let s = SBOX[x];
        table[x] = column(gmul(s, 2), s, s, gmul(s, 3));
        x += 1;
    }
    table
};

const TD: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut x = 0;
    while x < 256 {
        let s = INV_SBOX[x];
        table[x] = column(gmul(s, 14), gmul(s, 9), gmul(s, 13), gmul(s, 11));
        x += 1;
    }
    table
};

fn sub_word(w: u32) -> u32 {
    let b = w.to_be_bytes();
    column(
        SBOX[usize::from(b[0])],
        SBOX[usize::from(b[1])],
        SBOX[usize::from(b[2])],
        SBOX[usize::from(b[3])],
    )
}

fn byte(w: u32, n: u32) -> usize {
    ((w >> (24 - 8 * n)) & 0xff) as usize
}

fn round(table: &[u32; 256], a: u32, b: u32, c: u32, d: u32) -> u32 {
    table[byte(a, 0)]
        ^ table[byte(b, 1)].rotate_right(8)
        ^ table[byte(c, 2)].rotate_right(16)
        ^ table[byte(d, 3)].rotate_right(24)
}

fn last(sbox: &[u8; 256], a: u32, b: u32, c: u32, d: u32) -> u32 {
    column(
        sbox[byte(a, 0)],
        sbox[byte(b, 1)],
        sbox[byte(c, 2)],
        sbox[byte(d, 3)],
    )
}

/// An expanded AES-128 or AES-256 key.
pub struct Aes {
    enc: Vec<u32>,
    dec: Vec<u32>,
    rounds: usize,
}

impl Aes {
    /// `None` unless the key is 16 or 32 bytes.
    pub fn new(key: &[u8]) -> Option<Self> {
        let nk = match key.len() {
            16 => 4,
            32 => 8,
            _ => return None,
        };
        let rounds = nk + 6;
        let total = 4 * (rounds + 1);
        let mut enc: Vec<u32> = key
            .chunks_exact(4)
            .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let mut rcon = 1u8;
        for i in nk..total {
            let mut temp = enc[i - 1];
            if i % nk == 0 {
                temp = sub_word(temp.rotate_left(8)) ^ u32::from(rcon) << 24;
                rcon = xtime(rcon);
            } else if nk > 6 && i % nk == 4 {
                temp = sub_word(temp);
            }
            enc.push(enc[i - nk] ^ temp);
        }
        let mut dec = Vec::with_capacity(total);
        for r in (0..=rounds).rev() {
            for k in &enc[4 * r..4 * r + 4] {
                let inv_mixed = if r == 0 || r == rounds {
                    *k
                } else {
                    let s = |n| usize::from(SBOX[byte(*k, n)]);
                    TD[s(0)]
                        ^ TD[s(1)].rotate_right(8)
                        ^ TD[s(2)].rotate_right(16)
                        ^ TD[s(3)].rotate_right(24)
                };
                dec.push(inv_mixed);
            }
        }
        Some(Self { enc, dec, rounds })
    }

    fn load(block: &[u8], keys: &[u32]) -> [u32; 4] {
        std::array::from_fn(|i| {
            u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]) ^ keys[i]
        })
    }

    fn store(state: [u32; 4], block: &mut [u8]) {
        for (chunk, word) in block.chunks_exact_mut(4).zip(state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
    }

    pub fn encrypt_block(&self, block: &mut [u8]) {
        let k = &self.enc;
        let mut s = Self::load(block, k);
        for r in 1..self.rounds {
            let rk = &k[4 * r..];
            s = [
                round(&TE, s[0], s[1], s[2], s[3]) ^ rk[0],
                round(&TE, s[1], s[2], s[3], s[0]) ^ rk[1],
                round(&TE, s[2], s[3], s[0], s[1]) ^ rk[2],
                round(&TE, s[3], s[0], s[1], s[2]) ^ rk[3],
            ];
        }
        let rk = &k[4 * self.rounds..];
        let out = [
            last(&SBOX, s[0], s[1], s[2], s[3]) ^ rk[0],
            last(&SBOX, s[1], s[2], s[3], s[0]) ^ rk[1],
            last(&SBOX, s[2], s[3], s[0], s[1]) ^ rk[2],
            last(&SBOX, s[3], s[0], s[1], s[2]) ^ rk[3],
        ];
        Self::store(out, block);
    }

    pub fn decrypt_block(&self, block: &mut [u8]) {
        let k = &self.dec;
        let mut s = Self::load(block, k);
        for r in 1..self.rounds {
            let rk = &k[4 * r..];
            s = [
                round(&TD, s[0], s[3], s[2], s[1]) ^ rk[0],
                round(&TD, s[1], s[0], s[3], s[2]) ^ rk[1],
                round(&TD, s[2], s[1], s[0], s[3]) ^ rk[2],
                round(&TD, s[3], s[2], s[1], s[0]) ^ rk[3],
            ];
        }
        let rk = &k[4 * self.rounds..];
        let out = [
            last(&INV_SBOX, s[0], s[3], s[2], s[1]) ^ rk[0],
            last(&INV_SBOX, s[1], s[0], s[3], s[2]) ^ rk[1],
            last(&INV_SBOX, s[2], s[1], s[0], s[3]) ^ rk[2],
            last(&INV_SBOX, s[3], s[2], s[1], s[0]) ^ rk[3],
        ];
        Self::store(out, block);
    }

    /// CBC encryption of whole blocks in place; a trailing partial block is left as it is.
    pub fn cbc_encrypt(&self, iv: &[u8; 16], data: &mut [u8]) {
        let mut chain = *iv;
        for block in data.chunks_exact_mut(16) {
            for (b, c) in block.iter_mut().zip(chain) {
                *b ^= c;
            }
            self.encrypt_block(block);
            chain.copy_from_slice(block);
        }
    }

    /// CBC decryption of whole blocks in place; a trailing partial block is dropped.
    pub fn cbc_decrypt(&self, iv: &[u8; 16], data: &mut Vec<u8>) {
        data.truncate(data.len() / 16 * 16);
        let mut chain = *iv;
        for block in data.chunks_exact_mut(16) {
            let mut next = [0u8; 16];
            next.copy_from_slice(block);
            self.decrypt_block(block);
            for (b, c) in block.iter_mut().zip(chain) {
                *b ^= c;
            }
            chain = next;
        }
    }
}

/// Decrypts a PDF AES string or stream: a 16-byte IV, CBC blocks, then PKCS#5 padding. Data too
/// short to hold an IV decrypts to nothing; padding that does not check out is kept.
pub fn decrypt_pdf(aes: &Aes, data: &[u8]) -> Vec<u8> {
    let Some((iv, body)) = data.split_first_chunk::<16>() else {
        return Vec::new();
    };
    let mut out = body.to_vec();
    aes.cbc_decrypt(iv, &mut out);
    if let Some(&pad) = out.last() {
        let pad = usize::from(pad);
        if (1..=16).contains(&pad)
            && pad <= out.len()
            && out[out.len() - pad..].iter().all(|&b| usize::from(b) == pad)
        {
            out.truncate(out.len() - pad);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn the_sbox_matches_fips_197() {
        assert_eq!((SBOX[0x00], SBOX[0x53], SBOX[0xff]), (0x63, 0xed, 0x16));
        assert_eq!(INV_SBOX[0x63], 0x00);
    }

    #[test]
    fn fips_197_appendix_c_vectors() {
        let plain = unhex("00112233445566778899aabbccddeeff");
        for (key, cipher) in [
            (
                "000102030405060708090a0b0c0d0e0f",
                "69c4e0d86a7b0430d8cdb78070b4c55a",
            ),
            (
                "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
                "8ea2b7ca516745bfeafc49904b496089",
            ),
        ] {
            let aes = Aes::new(&unhex(key)).unwrap();
            let mut block = plain.clone();
            aes.encrypt_block(&mut block);
            assert_eq!(block, unhex(cipher), "encrypt with {key}");
            aes.decrypt_block(&mut block);
            assert_eq!(block, plain, "decrypt with {key}");
        }
    }

    #[test]
    fn fips_197_appendix_a1_key_expansion_ends_with_the_published_word() {
        let aes = Aes::new(&unhex("2b7e151628aed2a6abf7158809cf4f3c")).unwrap();
        assert_eq!(aes.enc[43], 0xb6630ca6);
    }

    #[test]
    fn sp800_38a_cbc_aes128_vector() {
        let aes = Aes::new(&unhex("2b7e151628aed2a6abf7158809cf4f3c")).unwrap();
        let iv: [u8; 16] = unhex("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
        let plain = unhex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        let cipher = unhex("7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2");
        let mut data = plain.clone();
        aes.cbc_encrypt(&iv, &mut data);
        assert_eq!(data, cipher);
        aes.cbc_decrypt(&iv, &mut data);
        assert_eq!(data, plain);
    }

    #[test]
    fn pdf_strings_lose_their_iv_and_padding() {
        let aes = Aes::new(&[7u8; 16]).unwrap();
        let iv = [9u8; 16];
        let mut body = b"hello world\x05\x05\x05\x05\x05".to_vec();
        aes.cbc_encrypt(&iv, &mut body);
        let mut data = iv.to_vec();
        data.extend_from_slice(&body);
        assert_eq!(decrypt_pdf(&aes, &data), b"hello world");
        assert!(decrypt_pdf(&aes, &[1, 2, 3]).is_empty());
        assert!(Aes::new(&[0; 24]).is_none());
    }
}
