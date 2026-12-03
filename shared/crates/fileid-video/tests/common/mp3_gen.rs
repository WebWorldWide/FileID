//! Writes valid Layer III streams of random content: every block type, mixed blocks, every Huffman table with and
//! without escapes, scale factor sharing, pre-emphasis, bit reservoir use, MPEG-1, 2 and 2.5, mid/side and
//! intensity stereo. Both decoders then run every path of the format on arbitrary spectra.

#![allow(dead_code)]

#[path = "../../src/audio/mp3/tables.rs"]
pub mod tables;

use super::vorbis_gen::Rng;
use tables::*;

#[derive(Clone, Debug)]
pub struct Options {
    /// 0 MPEG-1, 1 MPEG-2, 2 MPEG-2.5.
    pub version: usize,
    pub rate_slot: usize,
    pub bitrate_index: usize,
    /// 0 stereo, 1 joint stereo, 2 dual channel, 3 mono.
    pub mode: usize,
    /// Fixed mode extension for joint stereo; random when `None`.
    pub mode_ext: Option<u8>,
    pub frames: usize,
    pub seed: u64,
    pub switching: bool,
    pub mixed: bool,
    pub reservoir: bool,
    pub block_types: &'static [u32],
    pub switch_percent: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            version: 0,
            rate_slot: 0,
            bitrate_index: 9,
            mode: 0,
            mode_ext: None,
            frames: 24,
            seed: 1,
            switching: true,
            mixed: true,
            reservoir: true,
            block_types: &[1, 2, 3],
            switch_percent: 45,
        }
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    bits: usize,
}

impl Writer {
    fn put(&mut self, value: u32, n: u32) {
        for i in (0..n).rev() {
            if self.bits.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if value >> i & 1 != 0 {
                *self.bytes.last_mut().unwrap() |= 0x80 >> (self.bits % 8);
            }
            self.bits += 1;
        }
    }
}

const V1_KBPS: [u32; 15] = [
    0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const V2_KBPS: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
const RATES: [[u32; 3]; 3] = [
    [44_100, 48_000, 32_000],
    [22_050, 24_000, 16_000],
    [11_025, 12_000, 8_000],
];
const SLEN: [(u32, u32); 16] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (3, 0),
    (1, 1),
    (1, 2),
    (1, 3),
    (2, 1),
    (2, 2),
    (2, 3),
    (3, 1),
    (3, 2),
    (3, 3),
    (4, 2),
    (4, 3),
];
const NSFB: [[[usize; 4]; 3]; 6] = [
    [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
    [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
    [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
    [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
    [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
    [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
];
const VALID_TABLES: [u8; 30] = [
    0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
    28, 29, 30, 31,
];

struct Table {
    codes: &'static [u32],
    lens: &'static [u8],
    dim: usize,
    linbits: u32,
}

fn pair_table(select: usize) -> Option<Table> {
    let (codes, lens, dim): (&'static [u32], &'static [u8], usize) = match select {
        1 => (&CODES_1, &LENS_1, 2),
        2 => (&CODES_2, &LENS_2, 3),
        3 => (&CODES_3, &LENS_3, 3),
        5 => (&CODES_5, &LENS_5, 4),
        6 => (&CODES_6, &LENS_6, 4),
        7 => (&CODES_7, &LENS_7, 6),
        8 => (&CODES_8, &LENS_8, 6),
        9 => (&CODES_9, &LENS_9, 6),
        10 => (&CODES_10, &LENS_10, 8),
        11 => (&CODES_11, &LENS_11, 8),
        12 => (&CODES_12, &LENS_12, 8),
        13 => (&CODES_13, &LENS_13, 16),
        15 => (&CODES_15, &LENS_15, 16),
        16..=23 => (&CODES_16, &LENS_16, 16),
        24..=31 => (&CODES_24, &LENS_24, 16),
        _ => return None,
    };
    Some(Table {
        codes,
        lens,
        dim,
        linbits: u32::from(LINBITS[select]),
    })
}

#[derive(Clone, Default)]
struct Granule {
    part23: usize,
    big_values: usize,
    global_gain: u32,
    compress: u32,
    switching: bool,
    block_type: u32,
    mixed: bool,
    table_select: [u32; 3],
    subblock_gain: [u32; 3],
    region0: u32,
    region1: u32,
    preflag: bool,
    scale_scale: u32,
    count1_table: u32,
}

struct Sf {
    flat: [u32; 40],
}

struct Params {
    lsf: bool,
    rate_index: usize,
    channels: usize,
    ms_intensity: bool,
    intensity: bool,
}

fn long_widths(rate: usize) -> Vec<usize> {
    SFB_LONG_WIDTHS[rate * 22..rate * 22 + 22]
        .iter()
        .map(|&w| usize::from(w))
        .collect()
}

fn short_widths(rate: usize) -> Vec<usize> {
    SFB_SHORT_WIDTHS[rate * 13..rate * 13 + 13]
        .iter()
        .map(|&w| usize::from(w))
        .collect()
}

fn region_ends(rate: usize, g: &Granule) -> [usize; 3] {
    let long = long_widths(rate);
    let edge = |bands: usize| long[..bands.min(22)].iter().sum::<usize>();
    if g.switching {
        let first = if g.block_type == 2 {
            3 * short_widths(rate)[..3].iter().sum::<usize>()
        } else {
            edge(8)
        };
        [first, 576, 576]
    } else {
        [
            edge(g.region0 as usize + 1),
            edge((g.region0 + g.region1) as usize + 2),
            576,
        ]
    }
}

fn slen_for(p: &Params, g: &Granule, ch: usize) -> ([u32; 4], (usize, usize)) {
    let class = match (g.block_type == 2, g.mixed) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    };
    if !p.lsf {
        let (a, b) = SLEN[g.compress as usize];
        return ([a, b, 0, 0], (0, 0));
    }
    let c = g.compress;
    if p.intensity && ch == 1 {
        let c = c >> 1;
        if c < 180 {
            ([c / 36, c % 36 / 6, c % 36 % 6, 0], (3, class))
        } else if c < 244 {
            let c = c - 180;
            ([(c & 63) >> 4, (c & 15) >> 2, c & 3, 0], (4, class))
        } else {
            let c = c - 244;
            ([c / 3, c % 3, 0, 0], (5, class))
        }
    } else if c < 400 {
        (
            [(c >> 4) / 5, (c >> 4) % 5, (c & 15) >> 2, c & 3],
            (0, class),
        )
    } else if c < 500 {
        let c = c - 400;
        ([(c >> 2) / 5, (c >> 2) % 5, c & 3, 0], (1, class))
    } else {
        let c = c - 500;
        ([c / 3, c % 3, 0, 0], (2, class))
    }
}

/// Writes the scale factors of one granule; `shared` marks bands copied from granule 0 through scfsi.
fn write_scale_factors(
    w: &mut Writer,
    p: &Params,
    g: &Granule,
    ch: usize,
    sf: &mut Sf,
    rng: &mut Rng,
    shared: Option<([bool; 4], &Sf)>,
) {
    let (slen, set) = slen_for(p, g, ch);
    let short = g.block_type == 2;
    let mut flat = [0u32; 40];
    let draw = |rng: &mut Rng, bits: u32| {
        if bits == 0 {
            0
        } else {
            rng.below(1 << bits) as u32
        }
    };
    if !p.lsf {
        if short {
            let n1 = if g.mixed { 17 } else { 18 };
            for (i, f) in flat.iter_mut().enumerate().take(n1 + 18) {
                let bits = if i < n1 { slen[0] } else { slen[1] };
                *f = draw(rng, bits);
                w.put(*f, bits);
            }
        } else {
            for (band, (a, b)) in [(0, 6), (6, 11), (11, 16), (16, 21)]
                .into_iter()
                .enumerate()
            {
                let bits = if band < 2 { slen[0] } else { slen[1] };
                match shared {
                    Some((flags, first)) if flags[band] => {
                        flat[a..b].copy_from_slice(&first.flat[a..b])
                    }
                    _ => {
                        for f in &mut flat[a..b] {
                            *f = draw(rng, bits);
                            w.put(*f, bits);
                        }
                    }
                }
            }
        }
    } else {
        let table = NSFB[set.0][set.1];
        let mut at = 0;
        for (count, bits) in table.into_iter().zip(slen) {
            for _ in 0..count {
                if at < 40 {
                    flat[at] = draw(rng, bits);
                    w.put(flat[at], bits);
                    at += 1;
                }
            }
        }
    }
    sf.flat = flat;
}

/// The next block after `previous` (type, mixed), following the window sequence the standard allows: long, start,
/// short (all mixed or none), stop.
fn next_block(rng: &mut Rng, o: &Options, previous: (u32, bool)) -> (bool, u32, bool) {
    let allowed = |t: u32| o.block_types.contains(&t);
    match previous {
        (1, _) if allowed(2) => (true, 2, o.mixed && rng.chance(40)),
        (2, mixed) if allowed(2) && rng.chance(50) => (true, 2, mixed),
        (2, _) if allowed(3) => (true, 3, false),
        (0 | 3, _) if o.switching && allowed(1) && rng.chance(o.switch_percent) => (true, 1, false),
        _ => (false, 0, false),
    }
}

fn random_value(rng: &mut Rng, table: &Table) -> i32 {
    let top = table.dim - 1;
    let magnitude = match rng.below(10) {
        0..=4 => rng.below(top.min(2) + 1),
        5..=8 => rng.below(top + 1),
        _ => top,
    } as u32;
    let magnitude = if magnitude >= 15 && table.linbits > 0 {
        15 + rng.below(1 << table.linbits.min(5)) as u32
    } else {
        magnitude
    };
    if rng.chance(50) {
        -(magnitude as i32)
    } else {
        magnitude as i32
    }
}

fn encode_pair(w: &mut Writer, table: &Table, x: i32, y: i32) {
    let (ax, ay) = (
        x.unsigned_abs().min(15) as usize,
        y.unsigned_abs().min(15) as usize,
    );
    let index = ax * table.dim + ay;
    w.put(table.codes[index], u32::from(table.lens[index]));
    for v in [x, y] {
        let magnitude = v.unsigned_abs();
        if table.linbits > 0 && magnitude >= 15 {
            w.put(magnitude - 15, table.linbits);
        }
        if magnitude != 0 {
            w.put(u32::from(v < 0), 1);
        }
    }
}

struct Built {
    side: Granule,
    sf: Sf,
    bits: Writer,
}

struct Plan {
    block: (bool, u32, bool),
    scfsi: [bool; 4],
    /// Lines the channel may code (the rest stays zero, which is where intensity stereo takes over).
    limit: usize,
    density: usize,
}

fn build_granule(
    rng: &mut Rng,
    p: &Params,
    ch: usize,
    plan: &Plan,
    first: Option<&Built>,
) -> Built {
    let mut g = Granule {
        global_gain: rng.range(130, 185) as u32,
        compress: if plan.density == 0 {
            0
        } else if p.lsf {
            rng.below(512) as u32
        } else {
            rng.below(16) as u32
        },
        switching: plan.block.0,
        block_type: plan.block.1,
        mixed: plan.block.2,
        subblock_gain: [
            rng.below(5) as u32,
            rng.below(5) as u32,
            rng.below(5) as u32,
        ],
        region0: rng.below(16) as u32,
        region1: rng.below(8) as u32,
        preflag: !p.lsf && rng.chance(30),
        scale_scale: rng.below(2) as u32,
        count1_table: rng.below(2) as u32,
        ..Granule::default()
    };
    for t in &mut g.table_select {
        *t = if plan.density < 3 {
            rng.below(3) as u32 + 1
        } else {
            u32::from(VALID_TABLES[rng.below(VALID_TABLES.len())])
        };
    }
    if g.switching {
        g.table_select[2] = 0;
    }
    let ends = region_ends(p.rate_index, &g);
    let max_pairs = (plan.limit / 2).min(288);
    let mut pairs = match plan.density {
        0 => 0,
        1 => rng.below(5),
        2 => rng.below(40),
        _ => rng.below(max_pairs + 1),
    }
    .min(max_pairs);
    let mut quads = {
        let space = (plan.limit - pairs * 2) / 4;
        if plan.density < 2 {
            rng.below(3).min(space)
        } else {
            rng.below(space.min(144) + 1)
        }
    };
    let seed = rng.next() | 1;
    loop {
        let mut data = Rng(seed);
        let mut w = Writer::default();
        let mut sf = Sf { flat: [0; 40] };
        let mut sf_rng = Rng(seed ^ 0x9E37_79B9);
        let shared = first.map(|f| (plan.scfsi, &f.sf));
        write_scale_factors(&mut w, p, &g, ch, &mut sf, &mut sf_rng, shared);
        let mut at = 0;
        while at < pairs * 2 {
            let region = ends.iter().position(|&e| at < e).unwrap_or(2);
            if let Some(table) = pair_table(g.table_select[region] as usize) {
                let x = random_value(&mut data, &table);
                let y = random_value(&mut data, &table);
                encode_pair(&mut w, &table, x, y);
            }
            at += 2;
        }
        for _ in 0..quads {
            let values: [i32; 4] = [0; 4].map(|_: i32| {
                if data.chance(55) {
                    0
                } else if data.chance(50) {
                    -1
                } else {
                    1
                }
            });
            let index = values
                .iter()
                .fold(0usize, |acc, &v| acc << 1 | usize::from(v != 0));
            let (code, len) = if g.count1_table == 0 {
                (u32::from(QUAD_CODES_A[index]), QUAD_LENS_A[index])
            } else {
                (u32::from(QUAD_CODES_B[index]), QUAD_LENS_B[index])
            };
            w.put(code, u32::from(len));
            for &v in &values {
                if v != 0 {
                    w.put(u32::from(v < 0), 1);
                }
            }
        }
        if w.bits <= 4095 {
            g.big_values = pairs;
            g.part23 = w.bits;
            return Built {
                side: g,
                sf,
                bits: w,
            };
        }
        pairs /= 2;
        quads /= 2;
        if pairs == 0 && quads == 0 {
            g.compress = 0;
        }
    }
}

fn put_side_info(
    w: &mut Writer,
    p: &Params,
    main_data_begin: usize,
    scfsi: &[[bool; 4]; 2],
    granules: &[[&Granule; 2]; 2],
) {
    w.put(main_data_begin as u32, if p.lsf { 8 } else { 9 });
    w.put(
        0,
        match (p.lsf, p.channels) {
            (false, 1) => 5,
            (false, _) => 3,
            (true, 1) => 1,
            (true, _) => 2,
        },
    );
    if !p.lsf {
        for flags in scfsi.iter().take(p.channels) {
            for &f in flags {
                w.put(u32::from(f), 1);
            }
        }
    }
    for gr in granules.iter().take(if p.lsf { 1 } else { 2 }) {
        for g in gr.iter().take(p.channels) {
            w.put(g.part23 as u32, 12);
            w.put(g.big_values as u32, 9);
            w.put(g.global_gain, 8);
            w.put(g.compress, if p.lsf { 9 } else { 4 });
            w.put(u32::from(g.switching), 1);
            if g.switching {
                w.put(g.block_type, 2);
                w.put(u32::from(g.mixed), 1);
                for t in &g.table_select[..2] {
                    w.put(*t, 5);
                }
                for s in &g.subblock_gain {
                    w.put(*s, 3);
                }
            } else {
                for t in &g.table_select {
                    w.put(*t, 5);
                }
                w.put(g.region0, 4);
                w.put(g.region1, 3);
            }
            if !p.lsf {
                w.put(u32::from(g.preflag), 1);
            }
            w.put(g.scale_scale, 1);
            w.put(g.count1_table, 1);
        }
    }
}

pub fn generate(o: &Options) -> Vec<u8> {
    let mut rng = Rng(o.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let lsf = o.version != 0;
    let kbps = if lsf {
        V2_KBPS[o.bitrate_index]
    } else {
        V1_KBPS[o.bitrate_index]
    };
    let rate = RATES[o.version][o.rate_slot];
    let channels = if o.mode == 3 { 1 } else { 2 };
    let rate_index = o.version * 3 + o.rate_slot;
    let side_len = match (lsf, channels) {
        (false, 1) => 17,
        (false, _) => 32,
        (true, 1) => 9,
        (true, _) => 17,
    };
    let granules = if lsf { 1 } else { 2 };
    let max_back = if lsf { 255 } else { 511 };
    let mut stream: Vec<u8> = Vec::new();
    let mut frames_meta = Vec::new();
    let mut previous = [(0u32, false); 2];
    let (mut area_start, mut payload_end) = (0usize, 0usize);
    for _ in 0..o.frames {
        let padding = rng.below(2);
        let frame_len =
            (if lsf { 72 } else { 144 }) * kbps as usize * 1000 / rate as usize + padding;
        let area = frame_len - 4 - side_len;
        let mode_ext = if o.mode == 1 {
            o.mode_ext.unwrap_or(rng.below(4) as u8)
        } else {
            0
        };
        let params = Params {
            lsf,
            rate_index,
            channels,
            ms_intensity: mode_ext & 2 != 0,
            intensity: mode_ext & 1 != 0,
        };
        let start = if o.reservoir {
            payload_end.max(area_start.saturating_sub(max_back))
        } else {
            area_start
        };
        let budget_bytes = area_start + area - start;
        let scfsi: [[bool; 4]; 2] = [
            [
                rng.chance(40),
                rng.chance(40),
                rng.chance(40),
                rng.chance(40),
            ],
            [
                rng.chance(40),
                rng.chance(40),
                rng.chance(40),
                rng.chance(40),
            ],
        ];
        let mut density = 3;
        let (granule_sides, payload, types) = loop {
            let mut types = previous;
            let mut built: Vec<Vec<Built>> = Vec::new();
            for gr in 0..granules {
                let mut row: Vec<Built> = Vec::new();
                let first_choice = next_block(&mut rng, o, types[0]);
                for ch in 0..channels {
                    let block = if params.ms_intensity || params.intensity || ch == 0 {
                        first_choice
                    } else {
                        next_block(&mut rng, o, types[ch])
                    };
                    types[ch] = (block.1, block.2);
                    let limit = if params.intensity && ch == 1 {
                        rng.below(577)
                    } else {
                        576
                    };
                    let plan = Plan {
                        block,
                        scfsi: scfsi[ch],
                        limit,
                        density,
                    };
                    let first = if gr == 1 { Some(&built[0][ch]) } else { None };
                    let granule = build_granule(&mut rng, &params, ch, &plan, first);
                    row.push(granule);
                }
                built.push(row);
            }
            let mut payload = Writer::default();
            for row in &built {
                for b in row {
                    for (i, byte) in b.bits.bytes.iter().enumerate() {
                        let remaining = b.bits.bits.saturating_sub(i * 8).min(8) as u32;
                        payload.put(u32::from(*byte) >> (8 - remaining), remaining);
                    }
                }
            }
            if payload.bytes.len() <= budget_bytes {
                break (built, payload, types);
            }
            density = density.saturating_sub(1);
        };
        previous = types;
        let sides: Vec<[Granule; 2]> = granule_sides
            .iter()
            .map(|row| {
                [
                    row[0].side.clone(),
                    row.get(1).map_or_else(Granule::default, |b| b.side.clone()),
                ]
            })
            .collect();
        let main_data_begin = area_start - start;
        let refs = [
            [&sides[0][0], &sides[0][1]],
            [
                sides.get(1).map_or(&sides[0][0], |s| &s[0]),
                sides.get(1).map_or(&sides[0][1], |s| &s[1]),
            ],
        ];
        let mut info = Writer::default();
        put_side_info(&mut info, &params, main_data_begin, &scfsi, &refs);
        if stream.len() < start + payload.bytes.len() {
            stream.resize(start + payload.bytes.len(), 0);
        }
        stream[start..start + payload.bytes.len()].copy_from_slice(&payload.bytes);
        payload_end = start + payload.bytes.len();
        frames_meta.push((padding, mode_ext, info.bytes, area_start, area));
        area_start += area;
    }
    stream.resize(area_start, 0);
    let version_bits = [3u8, 2, 0][o.version];
    let mut out = Vec::new();
    for (padding, mode_ext, info, area_start, area) in frames_meta {
        out.extend_from_slice(&[
            0xFF,
            0xE0 | version_bits << 3 | 0b010 | 1,
            (o.bitrate_index as u8) << 4 | (o.rate_slot as u8) << 2 | (padding as u8) << 1,
            (o.mode as u8) << 6 | mode_ext << 4,
        ]);
        out.extend_from_slice(&info);
        out.extend_from_slice(&stream[area_start..area_start + area]);
    }
    out
}
