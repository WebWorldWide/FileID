//! RC4, the stream cipher of PDF security handler revisions 2 to 4.

pub fn rc4(key: &[u8], data: &mut [u8]) {
    if key.is_empty() {
        return;
    }
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, usize::from(j));
    }
    let (mut i, mut j) = (0u8, 0u8);
    for byte in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[usize::from(i)]);
        s.swap(usize::from(i), usize::from(j));
        *byte ^= s[usize::from(s[usize::from(i)].wrapping_add(s[usize::from(j)]))];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keystream(key: &[u8], skip: usize, len: usize) -> Vec<u8> {
        let mut buf = vec![0u8; skip + len];
        rc4(key, &mut buf);
        buf.split_off(skip)
    }

    #[test]
    fn rfc_6229_vectors() {
        let k40 = [0x01, 0x02, 0x03, 0x04, 0x05];
        assert_eq!(
            keystream(&k40, 0, 16),
            [
                0xb2, 0x39, 0x63, 0x05, 0xf0, 0x3d, 0xc0, 0x27, 0xcc, 0xc3, 0x52, 0x4a, 0x0a, 0x11,
                0x18, 0xa8
            ]
        );
        assert_eq!(
            keystream(&k40, 4096, 16),
            [
                0xff, 0x25, 0xb5, 0x89, 0x95, 0x99, 0x67, 0x07, 0xe5, 0x1f, 0xbd, 0xf0, 0x8b, 0x34,
                0xd8, 0x75
            ]
        );
        let k128: Vec<u8> = (1..=16).collect();
        assert_eq!(
            keystream(&k128, 0, 16),
            [
                0x9a, 0xc7, 0xcc, 0x9a, 0x60, 0x9d, 0x1e, 0xf7, 0xb2, 0x93, 0x28, 0x99, 0xcd, 0xe4,
                0x1b, 0x97
            ]
        );
    }

    #[test]
    fn decrypting_twice_restores_the_plaintext() {
        let mut data = b"Plaintext".to_vec();
        rc4(b"Key", &mut data);
        assert_eq!(data, [0xbb, 0xf3, 0x16, 0xe8, 0xd9, 0x40, 0xaf, 0x0a, 0xd3]);
        rc4(b"Key", &mut data);
        assert_eq!(data, b"Plaintext");
    }
}
