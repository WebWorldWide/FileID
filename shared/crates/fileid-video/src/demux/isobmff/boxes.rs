//! Box framing for ISO base media files.

use crate::limits::{MAX_BOX_DEPTH, MAX_BOXES};
use crate::{Error, Result};

pub type FourCc = [u8; 4];

#[derive(Clone, Copy)]
pub struct BoxRef<'a> {
    pub kind: FourCc,
    pub payload: &'a [u8],
}

pub struct BoxHeader {
    pub kind: FourCc,
    pub header_len: u64,
    pub size: Option<u64>,
}

pub fn parse_header(bytes: &[u8]) -> Result<BoxHeader> {
    if bytes.len() < 8 {
        return Err(Error::Truncated);
    }
    let size32 = u32::from_be_bytes(bytes[..4].try_into().unwrap());
    let kind: FourCc = bytes[4..8].try_into().unwrap();
    let (header_len, size) = match size32 {
        0 => (8, None),
        1 => {
            let large = bytes.get(8..16).ok_or(Error::Truncated)?;
            (16, Some(u64::from_be_bytes(large.try_into().unwrap())))
        }
        n => (8, Some(u64::from(n))),
    };
    if size.is_some_and(|s| s < header_len) {
        return Err(Error::Malformed("box smaller than its header"));
    }
    Ok(BoxHeader {
        kind,
        header_len,
        size,
    })
}

#[derive(Default)]
pub struct Walker {
    boxes: usize,
}

impl Walker {
    pub fn count_one(&mut self) -> Result<()> {
        self.boxes += 1;
        if self.boxes > MAX_BOXES {
            return Err(Error::LimitExceeded("box count"));
        }
        Ok(())
    }

    pub fn children<'a>(&mut self, data: &'a [u8], depth: usize) -> Result<Vec<BoxRef<'a>>> {
        if depth > MAX_BOX_DEPTH {
            return Err(Error::LimitExceeded("box nesting depth"));
        }
        let mut out = Vec::new();
        let mut rest = data;
        while rest.len() >= 8 {
            self.count_one()?;
            let header = parse_header(rest)?;
            let total = match header.size {
                Some(size) => usize::try_from(size).map_err(|_| Error::Truncated)?,
                None => rest.len(),
            };
            if total > rest.len() {
                return Err(Error::Truncated);
            }
            out.push(BoxRef {
                kind: header.kind,
                payload: &rest[header.header_len as usize..total],
            });
            rest = &rest[total..];
        }
        Ok(out)
    }
}

pub fn find<'a>(boxes: &[BoxRef<'a>], kind: &FourCc) -> Option<&'a [u8]> {
    boxes.iter().find(|b| &b.kind == kind).map(|b| b.payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn walks_siblings_and_finds_by_kind() {
        let mut data = boxed(b"free", &[1, 2]);
        data.extend(boxed(b"moov", &[9]));
        let boxes = Walker::default().children(&data, 0).unwrap();
        assert_eq!(boxes.len(), 2);
        assert_eq!(find(&boxes, b"moov"), Some(&[9][..]));
    }

    #[test]
    fn oversize_and_undersize_boxes_are_rejected() {
        let mut big = boxed(b"moov", &[0; 4]);
        big[3] = 200;
        assert!(matches!(
            Walker::default().children(&big, 0),
            Err(Error::Truncated)
        ));
        let mut tiny = boxed(b"moov", &[]);
        tiny[3] = 4;
        assert!(matches!(
            Walker::default().children(&tiny, 0),
            Err(Error::Malformed(_))
        ));
    }

    #[test]
    fn depth_limit_is_enforced() {
        assert!(matches!(
            Walker::default().children(&[], MAX_BOX_DEPTH + 1),
            Err(Error::LimitExceeded(_))
        ));
    }
}
