//! CRC-32 (IEEE, reflected) with slicing-by-16 tables built at compile time.

const POLY: u32 = 0xEDB8_8320;

const TABLES: [[u32; 256]; 16] = build();

const fn build() -> [[u32; 256]; 16] {
    let mut tables = [[0u32; 256]; 16];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ POLY } else { crc >> 1 };
            bit += 1;
        }
        tables[0][i] = crc;
        i += 1;
    }
    let mut slice = 1;
    while slice < 16 {
        let mut i = 0;
        while i < 256 {
            let previous = tables[slice - 1][i];
            tables[slice][i] = (previous >> 8) ^ tables[0][(previous & 0xFF) as usize];
            i += 1;
        }
        slice += 1;
    }
    tables
}

#[derive(Clone, Copy)]
pub(crate) struct Crc32(u32);

impl Crc32 {
    pub(crate) fn new() -> Self {
        Self(!0)
    }

    pub(crate) fn update(&mut self, data: &[u8]) {
        let mut crc = self.0;
        let (chunks, remainder) = data.as_chunks::<16>();
        for chunk in chunks {
            let a = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) ^ crc;
            let t = &TABLES;
            crc = t[15][(a & 0xFF) as usize]
                ^ t[14][((a >> 8) & 0xFF) as usize]
                ^ t[13][((a >> 16) & 0xFF) as usize]
                ^ t[12][(a >> 24) as usize]
                ^ t[11][chunk[4] as usize]
                ^ t[10][chunk[5] as usize]
                ^ t[9][chunk[6] as usize]
                ^ t[8][chunk[7] as usize]
                ^ t[7][chunk[8] as usize]
                ^ t[6][chunk[9] as usize]
                ^ t[5][chunk[10] as usize]
                ^ t[4][chunk[11] as usize]
                ^ t[3][chunk[12] as usize]
                ^ t[2][chunk[13] as usize]
                ^ t[1][chunk[14] as usize]
                ^ t[0][chunk[15] as usize];
        }
        for &byte in remainder {
            crc = (crc >> 8) ^ TABLES[0][((crc ^ u32::from(byte)) & 0xFF) as usize];
        }
        self.0 = crc;
    }

    pub(crate) fn finish(self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_standard_check_value() {
        let mut crc = Crc32::new();
        crc.update(b"123456789");
        assert_eq!(crc.finish(), 0xCBF4_3926);
    }

    #[test]
    fn splitting_the_input_does_not_change_the_result() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 31 + 7) as u8).collect();
        let mut whole = Crc32::new();
        whole.update(&data);
        for split in [0, 1, 15, 16, 17, 500, 999, 1000] {
            let mut parts = Crc32::new();
            parts.update(&data[..split]);
            parts.update(&data[split..]);
            assert_eq!(parts.finish(), whole.finish(), "split at {split}");
        }
    }
}
