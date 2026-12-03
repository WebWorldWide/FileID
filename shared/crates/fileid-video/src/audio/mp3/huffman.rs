//! Layer III Huffman tables as binary trees built once from the code and length arrays.

use std::sync::OnceLock;

use super::bitstream::Bits;
use super::tables::*;

const LEAF: u16 = 0x8000;
const NONE: u16 = 0xFFFF;

pub struct Tree {
    nodes: Vec<[u16; 2]>,
    pub dim: u32,
    pub linbits: u32,
}

impl Tree {
    fn build(codes: &[u32], lens: &[u8], dim: u32, linbits: u32) -> Self {
        let mut nodes = vec![[NONE; 2]];
        for (value, (&code, &len)) in codes.iter().zip(lens).enumerate() {
            let mut at = 0usize;
            for bit in (0..len).rev() {
                let side = ((code >> bit) & 1) as usize;
                if bit == 0 {
                    nodes[at][side] = LEAF | value as u16;
                } else if nodes[at][side] == NONE {
                    nodes.push([NONE; 2]);
                    let child = nodes.len() - 1;
                    nodes[at][side] = child as u16;
                    at = child;
                } else {
                    at = usize::from(nodes[at][side]);
                }
            }
        }
        Self {
            nodes,
            dim,
            linbits,
        }
    }

    /// The table entry index, or `None` for a bit pattern the table does not contain.
    pub fn decode(&self, bits: &mut Bits) -> Option<u32> {
        let window = bits.peek(19);
        let mut at = 0usize;
        for used in 0..19 {
            let next = self.nodes[at][((window >> (18 - used)) & 1) as usize];
            if next == NONE {
                return None;
            }
            if next & LEAF != 0 {
                bits.skip(used as usize + 1);
                return Some(u32::from(next & !LEAF));
            }
            at = usize::from(next);
        }
        None
    }
}

pub struct Tables {
    pairs: Vec<Option<Tree>>,
    pub quad_a: Tree,
    pub quad_b: Tree,
}

impl Tables {
    /// Big-value table `select`; tables 0, 4 and 14 carry no data and give `None`.
    pub fn pair(&self, select: usize) -> Option<&Tree> {
        self.pairs.get(select)?.as_ref()
    }
}

pub fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let linbits = |n: usize| u32::from(LINBITS[n]);
        let mut pairs: Vec<Option<Tree>> = (0..32).map(|_| None).collect();
        let small: [(usize, &[u32], &[u8], u32); 13] = [
            (1, &CODES_1, &LENS_1, 2),
            (2, &CODES_2, &LENS_2, 3),
            (3, &CODES_3, &LENS_3, 3),
            (5, &CODES_5, &LENS_5, 4),
            (6, &CODES_6, &LENS_6, 4),
            (7, &CODES_7, &LENS_7, 6),
            (8, &CODES_8, &LENS_8, 6),
            (9, &CODES_9, &LENS_9, 6),
            (10, &CODES_10, &LENS_10, 8),
            (11, &CODES_11, &LENS_11, 8),
            (12, &CODES_12, &LENS_12, 8),
            (13, &CODES_13, &LENS_13, 16),
            (15, &CODES_15, &LENS_15, 16),
        ];
        for (n, codes, lens, dim) in small {
            pairs[n] = Some(Tree::build(codes, lens, dim, 0));
        }
        for n in 16..24 {
            pairs[n] = Some(Tree::build(&CODES_16, &LENS_16, 16, linbits(n)));
        }
        for n in 24..32 {
            pairs[n] = Some(Tree::build(&CODES_24, &LENS_24, 16, linbits(n)));
        }
        let quad =
            |codes: &[u8; 16], lens: &[u8; 16]| Tree::build(&codes.map(u32::from), lens, 1, 0);
        Tables {
            pairs,
            quad_a: quad(&QUAD_CODES_A, &QUAD_LENS_A),
            quad_b: quad(&QUAD_CODES_B, &QUAD_LENS_B),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_decode_their_own_codewords() {
        let t = tables();
        let cases: [(usize, &[u32], &[u8]); 5] = [
            (1, &CODES_1, &LENS_1),
            (13, &CODES_13, &LENS_13),
            (15, &CODES_15, &LENS_15),
            (16, &CODES_16, &LENS_16),
            (31, &CODES_24, &LENS_24),
        ];
        for (select, codes, lens) in cases {
            let tree = t.pair(select).unwrap();
            for (value, (&code, &len)) in codes.iter().zip(lens).enumerate() {
                let bytes = (code << (32 - u32::from(len))).to_be_bytes();
                let mut bits = Bits::new(&bytes);
                assert_eq!(
                    tree.decode(&mut bits),
                    Some(value as u32),
                    "table {select} entry {value}"
                );
                assert_eq!(bits.position(), usize::from(len));
            }
        }
    }
}
