use super::{Database, Record, invalid};
use std::io::{self, Read};

const HEADER: &[u8; 8] = b"FIDB\x01\0\0\0";
pub(super) const MAX_FILE: usize = 512 * 1024 * 1024;
const MAX_ROWS: usize = 1_000_000;
const MAX_TAGS: usize = 4_000_000;
const MAX_TEXT: usize = 1024 * 1024;

const CRC: [u32; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut x = i as u32;
        let mut n = 0;
        while n < 8 {
            x = if x & 1 == 0 {
                x >> 1
            } else {
                (x >> 1) ^ 0xedb88320
            };
            n += 1;
        }
        t[i] = x;
        i += 1;
    }
    t
};

fn crc32(data: &[u8]) -> u32 {
    !data
        .iter()
        .fold(!0u32, |x, &b| (x >> 8) ^ CRC[(x as u8 ^ b) as usize])
}

fn put(buf: &mut Vec<u8>, s: &str) -> io::Result<()> {
    if s.len() > MAX_TEXT || buf.len() + 4 + s.len() > MAX_FILE - 4 {
        return Err(invalid("FIDB size limit exceeded"));
    }
    buf.extend((s.len() as u32).to_le_bytes());
    buf.extend(s.as_bytes());
    Ok(())
}

pub(super) fn encode(generation: u64, rows: &[Record]) -> io::Result<Vec<u8>> {
    if generation == 0 || rows.len() > MAX_ROWS {
        return Err(invalid("invalid generation or row count"));
    }
    let mut buf = HEADER.to_vec();
    buf.extend(generation.to_le_bytes());
    buf.extend((rows.len() as u32).to_le_bytes());
    let mut prev = 0;
    let mut budget = MAX_TAGS;
    for row in rows {
        if row.id <= prev || row.path.is_empty() || row.kind.is_empty() || row.tags.len() > budget {
            return Err(invalid("invalid record or tag count"));
        }
        prev = row.id;
        budget -= row.tags.len();
        buf.extend(row.id.to_le_bytes());
        buf.extend(row.bytes.to_le_bytes());
        buf.push(row.failed.into());
        buf.extend((row.tags.len() as u32).to_le_bytes());
        put(&mut buf, &row.path)?;
        put(&mut buf, &row.kind)?;
        put(&mut buf, &row.extension)?;
        for tag in &row.tags {
            put(&mut buf, tag)?;
        }
    }
    buf.extend(crc32(&buf).to_le_bytes());
    Ok(buf)
}

fn take<const N: usize>(input: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut value = [0; N];
    input.read_exact(&mut value)?;
    Ok(value)
}
fn count(input: &mut &[u8]) -> io::Result<usize> {
    Ok(u32::from_le_bytes(take(input)?) as usize)
}
fn text(input: &mut &[u8]) -> io::Result<String> {
    let len = count(input)?;
    if len > MAX_TEXT {
        return Err(invalid("field too large"));
    }
    let bytes = input
        .split_off(..len)
        .ok_or_else(|| invalid("truncated text"))?;
    Ok(std::str::from_utf8(bytes)
        .map_err(|_| invalid("invalid UTF-8"))?
        .to_owned())
}

pub(super) fn decode(data: &[u8]) -> io::Result<Database> {
    let (mut src, checksum) = data
        .split_last_chunk::<4>()
        .ok_or_else(|| invalid("missing checksum"))?;
    if data.len() > MAX_FILE || !src.starts_with(HEADER) {
        return Err(invalid("unknown FIDB version"));
    }
    if crc32(src) != u32::from_le_bytes(*checksum) {
        return Err(invalid("FIDB checksum mismatch"));
    }
    src = &src[HEADER.len()..];
    let generation = u64::from_le_bytes(take(&mut src)?);
    let n = count(&mut src)?;
    if generation == 0 || n > MAX_ROWS || n > src.len() / 35 {
        return Err(invalid("invalid header"));
    }
    let mut rows = Vec::with_capacity(n);
    let mut prev = 0;
    let mut budget = MAX_TAGS;
    for _ in 0..n {
        let id = i64::from_le_bytes(take(&mut src)?);
        let bytes = u64::from_le_bytes(take(&mut src)?);
        let [failed] = take(&mut src)?;
        let m = count(&mut src)?;
        if id <= prev || failed > 1 || m > budget || m > src.len() / 4 {
            return Err(invalid("invalid record"));
        }
        prev = id;
        budget -= m;
        let path = text(&mut src)?;
        let kind = text(&mut src)?;
        let extension = text(&mut src)?;
        if path.is_empty() || kind.is_empty() {
            return Err(invalid("missing path or kind"));
        }
        let mut tags = Vec::new();
        for _ in 0..m {
            let t = text(&mut src)?;
            if tags.last().is_some_and(|last| last >= &t) {
                return Err(invalid("unsorted tags"));
            }
            tags.push(t);
        }
        rows.push(Record {
            id,
            bytes,
            failed: failed == 1,
            path,
            kind,
            extension,
            tags,
        });
    }
    if !src.is_empty() {
        return Err(invalid("unexpected trailing data"));
    }
    Ok(Database::indexed(generation, rows))
}

#[test]
fn malformed_with_valid_checksum() {
    assert_eq!(crc32(b"123456789"), 0xcbf43926);
    let row = Record {
        id: 1,
        path: "p".into(),
        kind: "f".into(),
        tags: vec![],
        extension: String::new(),
        bytes: 0,
        failed: false,
    };
    let good = encode(1, &[row]).unwrap();
    for i in 0..good.len() {
        assert!(decode(&good[..i]).is_err());
    }
    for i in [4, 16, 27, 36, 40, 44, 45] {
        let mut bad = good[..good.len() - 4].to_vec();
        bad[i] = 255;
        bad.extend(crc32(&bad).to_le_bytes());
        assert!(decode(&bad).is_err(), "offset {i}");
    }
}
