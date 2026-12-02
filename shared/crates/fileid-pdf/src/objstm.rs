//! Object streams (`/Type /ObjStm`): many objects packed into one compressed stream.

use crate::error::{PdfError, Result};
use crate::lexer::{Lexer, Token};
use crate::object::{Object, Parser};

#[derive(Debug)]
pub struct ObjStm {
    data: Vec<u8>,
    first: usize,
    index: Vec<(u32, usize)>,
}

impl ObjStm {
    pub fn new(data: Vec<u8>, count: usize, first: usize) -> Result<Self> {
        if count > data.len() {
            return Err(PdfError::Malformed("object stream count"));
        }
        let mut lexer = Lexer::new(&data[..first.min(data.len())]);
        let mut index = Vec::with_capacity(count);
        for _ in 0..count {
            let (Ok(Token::Int(num)), Ok(Token::Int(offset))) =
                (lexer.next_token(), lexer.next_token())
            else {
                break;
            };
            let (Ok(num), Ok(offset)) = (u32::try_from(num), usize::try_from(offset)) else {
                break;
            };
            index.push((num, offset));
        }
        Ok(Self { data, first, index })
    }

    /// Returns the object stored at `position`, checking it carries `expected_num` when it can.
    pub fn object(&self, position: usize, expected_num: u32, max_depth: usize) -> Result<Object> {
        let slot = match self.index.get(position) {
            Some(&(num, _)) if num == expected_num => position,
            _ => self
                .index
                .iter()
                .position(|&(num, _)| num == expected_num)
                .ok_or(PdfError::Malformed("object missing from stream"))?,
        };
        let start = self
            .first
            .checked_add(self.index[slot].1)
            .ok_or(PdfError::Malformed("object stream offset"))?;
        if start >= self.data.len() {
            return Err(PdfError::Malformed("object stream offset"));
        }
        Parser::new(&self.data, start, max_depth).parse_object()
    }

    pub fn byte_len(&self) -> usize {
        self.data.len() + self.index.len() * std::mem::size_of::<(u32, usize)>()
    }

    pub fn numbers(&self) -> impl Iterator<Item = (u32, usize)> + '_ {
        self.index.iter().enumerate().map(|(i, &(num, _))| (num, i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ObjStm {
        let header = "10 0 11 9 ";
        let bodies = "<< /A 1 >> [1 2 3]";
        let data = format!("{header}{bodies}").into_bytes();
        ObjStm::new(data, 2, header.len()).unwrap()
    }

    #[test]
    fn objects_come_out_by_position() {
        let s = sample();
        assert!(s.object(0, 10, 8).unwrap().as_dict().is_some());
        assert_eq!(
            s.object(1, 11, 8).unwrap().as_array().map(<[Object]>::len),
            Some(3)
        );
    }

    #[test]
    fn wrong_position_falls_back_to_the_object_number() {
        assert!(sample().object(0, 11, 8).unwrap().as_array().is_some());
        assert!(sample().object(0, 99, 8).is_err());
    }

    #[test]
    fn absurd_counts_are_rejected() {
        assert!(ObjStm::new(b"1 0".to_vec(), 1_000_000, 3).is_err());
    }
}
