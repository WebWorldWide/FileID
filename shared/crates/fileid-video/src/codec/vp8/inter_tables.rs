//! Normative inter-frame tables of RFC 6386 (sections 16 to 18), transcribed from the specification.
//! The RFC's data tables are distributed under its Simplified BSD licence; the notice is reproduced in
//! the header of `tables.rs`.

use super::tables::{B_PRED, DC_PRED, H_PRED, TM_PRED, V_PRED};

pub const NEAREST_MV: u8 = 5;
pub const NEAR_MV: u8 = 6;
pub const ZERO_MV: u8 = 7;
pub const NEW_MV: u8 = 8;
pub const SPLIT_MV: u8 = 9;

pub const MV_PROB_COUNT: usize = 19;
pub const MV_IS_SHORT: usize = 0;
pub const MV_SIGN: usize = 1;
pub const MV_SHORT: usize = 2;
pub const MV_LONG: usize = 9;
pub const MV_LONG_BITS: usize = 10;

pub const YMODE_TREE: [i8; 8] = [
    -(DC_PRED as i8),
    2,
    4,
    6,
    -(V_PRED as i8),
    -(H_PRED as i8),
    -(TM_PRED as i8),
    -(B_PRED as i8),
];
pub const DEFAULT_YMODE_PROB: [u8; 4] = [112, 86, 140, 37];
pub const DEFAULT_UV_MODE_PROB: [u8; 3] = [162, 101, 204];
pub const BMODE_PROB: [u8; 9] = [120, 90, 79, 133, 87, 85, 80, 111, 151];

pub const SMALL_MV_TREE: [i8; 14] = [2, 8, 4, 6, 0, -1, -2, -3, 10, 12, -4, -5, -6, -7];

pub const MV_UPDATE_PROBS: [[u8; MV_PROB_COUNT]; 2] = [
    [
        237, 246, 253, 253, 254, 254, 254, 254, 254, 254, 254, 254, 254, 254, 250, 250, 252, 254, 254,
    ],
    [
        231, 243, 245, 253, 254, 254, 254, 254, 254, 254, 254, 254, 254, 254, 251, 251, 254, 254, 254,
    ],
];

pub const DEFAULT_MV_PROBS: [[u8; MV_PROB_COUNT]; 2] = [
    [
        162, 128, 225, 146, 172, 147, 214, 39, 156, 128, 129, 132, 75, 145, 178, 206, 239, 254, 254,
    ],
    [
        164, 128, 204, 170, 119, 235, 140, 230, 228, 128, 130, 130, 74, 148, 180, 203, 236, 254, 254,
    ],
];

pub const MODE_CONTEXTS: [[u8; 4]; 6] = [
    [7, 1, 1, 143],
    [14, 18, 14, 107],
    [135, 64, 57, 68],
    [60, 56, 128, 65],
    [159, 134, 128, 34],
    [234, 188, 128, 28],
];

pub const SPLIT_TREE: [i8; 6] = [-3, 2, -2, 4, 0, -1];
pub const SPLIT_PROBS: [u8; 3] = [110, 111, 150];
pub const SPLIT_PARTS: [usize; 4] = [2, 2, 4, 16];
pub const SPLIT_LAYOUT: [[u8; 16]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1],
    [0, 0, 1, 1, 0, 0, 1, 1, 2, 2, 3, 3, 2, 2, 3, 3],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
];

pub const LEFT_4X4: u8 = 0;
pub const ABOVE_4X4: u8 = 1;
pub const ZERO_4X4: u8 = 2;
pub const NEW_4X4: u8 = 3;
pub const SUB_MV_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
pub const SUB_MV_PROBS: [[u8; 3]; 5] = [
    [147, 136, 18],
    [106, 145, 1],
    [179, 121, 1],
    [223, 1, 34],
    [208, 1, 1],
];

pub const SIX_TAP: [[i32; 6]; 8] = [
    [0, 0, 128, 0, 0, 0],
    [0, -6, 123, 12, -1, 0],
    [2, -11, 108, 36, -8, 1],
    [0, -9, 93, 50, -6, 0],
    [3, -16, 77, 77, -16, 3],
    [0, -6, 50, 93, -9, 0],
    [1, -8, 36, 108, -11, 2],
    [0, -1, 12, 123, -6, 0],
];
