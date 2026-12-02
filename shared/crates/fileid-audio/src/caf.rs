use std::io::{Read, Seek};

use crate::input::{Cur, Input};
use crate::{Bad, Res, Tag};

/// `at` is the offset of `caff`. CAF carries no tags the reader looks at.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let mut c = Cur::new(inp, at);
    if &c.arr::<4>()? != b"caff" || c.be16()? != 1 {
        return Err(Bad);
    }
    Ok(Vec::new())
}
