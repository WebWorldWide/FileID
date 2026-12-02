//! Packetised elementary stream headers.

const PTS_MASK: u64 = (1 << 33) - 1;
pub const PTS_WRAP: i64 = 1 << 33;
pub const CLOCK_HZ: i64 = 90_000;

pub struct PesHeader {
    pub pts: Option<u64>,
    pub payload_offset: usize,
}

fn timestamp(b: &[u8]) -> u64 {
    (u64::from(b[0] >> 1) & 0x7) << 30
        | u64::from(b[1]) << 22
        | u64::from(b[2] >> 1) << 15
        | u64::from(b[3]) << 7
        | u64::from(b[4] >> 1)
}

pub fn parse(unit: &[u8]) -> Option<PesHeader> {
    if unit.get(..3)? != [0, 0, 1] {
        return None;
    }
    let flags = *unit.get(7)?;
    let header_len = usize::from(*unit.get(8)?);
    let payload_offset = 9 + header_len;
    if payload_offset > unit.len() && unit.len() < 14 {
        return Some(PesHeader {
            pts: None,
            payload_offset: unit.len(),
        });
    }
    let pts = (flags & 0x80 != 0 && header_len >= 5)
        .then(|| unit.get(9..14))
        .flatten()
        .map(timestamp);
    Some(PesHeader {
        pts: pts.map(|p| p & PTS_MASK),
        payload_offset: payload_offset.min(unit.len()),
    })
}

pub fn unwrap_pts(pts: u64, previous: i64) -> i64 {
    let base = previous - previous.rem_euclid(PTS_WRAP);
    [base - PTS_WRAP, base, base + PTS_WRAP]
        .into_iter()
        .map(|b| b + pts as i64)
        .min_by_key(|candidate| (candidate - previous).abs())
        .unwrap_or(pts as i64)
}

pub fn to_ns(ticks: i64) -> i64 {
    (i128::from(ticks) * 1_000_000_000 / i128::from(CLOCK_HZ)) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(pts: u64) -> [u8; 5] {
        [
            0x21 | ((pts >> 29) & 0x0E) as u8,
            (pts >> 22) as u8,
            ((pts >> 14) & 0xFE) as u8 | 1,
            (pts >> 7) as u8,
            ((pts << 1) & 0xFE) as u8 | 1,
        ]
    }

    #[test]
    fn decodes_the_33_bit_timestamp() {
        for pts in [0u64, 1, 90_000, 0x1_2345_6789, PTS_MASK] {
            let mut unit = vec![0, 0, 1, 0xE0, 0, 0, 0x80, 0x80, 5];
            unit.extend(encode(pts));
            unit.push(0xAA);
            let h = parse(&unit).unwrap();
            assert_eq!(h.pts, Some(pts));
            assert_eq!(h.payload_offset, 14);
        }
    }

    #[test]
    fn rejects_bad_start_code_and_short_units() {
        assert!(parse(&[1, 2, 3, 4, 5, 6, 7, 8, 9]).is_none());
        assert!(parse(&[0, 0, 1]).is_none());
    }

    #[test]
    fn unwrap_follows_the_clock_across_the_wrap() {
        let near_end = PTS_WRAP - 10;
        assert_eq!(unwrap_pts(5, near_end), PTS_WRAP + 5);
        assert_eq!(
            unwrap_pts(PTS_WRAP as u64 - 20, PTS_WRAP + 3),
            PTS_WRAP - 20
        );
    }
}
