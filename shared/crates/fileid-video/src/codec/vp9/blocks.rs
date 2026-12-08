//! Block-size lookup tables, indexed by BLOCK_4X4 (0) through BLOCK_64X64 (12).

pub const BLOCK_8X8: u8 = 3;
pub const BLOCK_64X64: u8 = 12;
pub const INVALID: u8 = 255;

pub const NUM_8X8_WIDE: [u8; 13] = [1, 1, 1, 1, 1, 2, 2, 2, 4, 4, 4, 8, 8];
pub const NUM_8X8_HIGH: [u8; 13] = [1, 1, 1, 1, 2, 1, 2, 4, 2, 4, 8, 4, 8];
pub const MAX_TX: [u8; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
pub const UV_MAX_TX_420: [u8; 13] = [0, 0, 0, 0, 0, 0, 1, 1, 1, 2, 2, 2, 3];

pub const PARTITION_NONE: usize = 0;
pub const PARTITION_HORZ: usize = 1;
pub const PARTITION_VERT: usize = 2;
pub const PARTITION_SPLIT: usize = 3;

pub const SUBSIZE: [[u8; 13]; 4] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
    [
        INVALID, INVALID, INVALID, 2, INVALID, INVALID, 5, INVALID, INVALID, 8, INVALID, INVALID,
        11,
    ],
    [
        INVALID, INVALID, INVALID, 1, INVALID, INVALID, 4, INVALID, INVALID, 7, INVALID, INVALID,
        10,
    ],
    [
        INVALID, INVALID, INVALID, 0, INVALID, INVALID, 3, INVALID, INVALID, 6, INVALID, INVALID, 9,
    ],
];

/// The (above, left) partition-context bits a block of each size leaves behind.
pub const PARTITION_CONTEXT: [(u8, u8); 13] = [
    (15, 15),
    (15, 14),
    (14, 15),
    (14, 14),
    (14, 12),
    (12, 14),
    (12, 12),
    (12, 8),
    (8, 12),
    (8, 8),
    (8, 0),
    (0, 8),
    (0, 0),
];

pub const PARTITION_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
pub const INTRA_MODE_TREE: [i8; 18] = [
    0, 2, -9, 4, -1, 6, 8, 12, -2, 10, -4, -5, -3, 14, -8, 16, -6, -7,
];
pub const INTRA_MODE_TO_TX_TYPE: [u8; 10] = [0, 1, 2, 0, 3, 1, 2, 2, 1, 3];
