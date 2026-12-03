//! Writes valid Vorbis I streams with random setup headers (floor 0 and 1, residues 0 to 2, coupling, submaps, both
//! block sizes) and random audio packets, so both decoders run every path of the format on arbitrary spectra.

use std::collections::BTreeSet;

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub fn range(&mut self, low: usize, high: usize) -> usize {
        low + self.below(high - low + 1)
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

#[derive(Default)]
pub struct BitWriter {
    pub bytes: Vec<u8>,
    used: usize,
}

impl BitWriter {
    pub fn put(&mut self, value: u64, bits: u32) {
        for i in 0..bits {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if value >> i & 1 != 0 {
                *self.bytes.last_mut().unwrap() |= 1 << (self.used % 8);
            }
            self.used += 1;
        }
    }

    pub fn flag(&mut self, value: bool) {
        self.put(u64::from(value), 1);
    }
}

fn ilog(value: usize) -> u32 {
    usize::BITS - value.leading_zeros()
}

fn pack_float(value: f64) -> u32 {
    if value == 0.0 {
        return 0;
    }
    let sign = if value < 0.0 { 0x8000_0000 } else { 0 };
    let magnitude = value.abs();
    let mut exponent = 788i32 + magnitude.log2().floor() as i32 - 20;
    let mut mantissa = (magnitude / 2f64.powi(exponent - 788)).round() as u32;
    if mantissa >= 1 << 21 {
        mantissa >>= 1;
        exponent += 1;
    }
    sign | ((exponent as u32) << 21) | mantissa
}

fn lookup1_values(entries: usize, dims: usize) -> usize {
    let mut root = 1usize;
    while (root + 1).pow(dims as u32) <= entries {
        root += 1;
    }
    root
}

struct Lookup {
    kind: u32,
    minimum: f64,
    delta: f64,
    value_bits: u32,
    sequence: bool,
}

struct Book {
    dims: usize,
    lengths: Vec<u8>,
    ordered: bool,
    sparse: bool,
    lookup: Option<Lookup>,
}

fn codewords(lengths: &[u8]) -> Vec<Option<(u32, u8)>> {
    let mut available = [0u32; 33];
    let mut first = true;
    lengths
        .iter()
        .map(|&len| {
            if len == 0 {
                return None;
            }
            let len = usize::from(len);
            let code = if first {
                first = false;
                for (y, slot) in available.iter_mut().enumerate().take(len + 1).skip(1) {
                    *slot = 1u32 << (32 - y);
                }
                0
            } else {
                let mut z = len;
                while available[z] == 0 {
                    z -= 1;
                }
                let code = available[z];
                available[z] = 0;
                for y in (z + 1..=len).rev() {
                    available[y] = code + (1u32 << (32 - y));
                }
                code
            };
            Some((code >> (32 - len), len as u8))
        })
        .collect()
}

fn complete_lengths(rng: &mut Rng, entries: usize, max_depth: u8) -> Vec<u8> {
    let mut leaves = vec![0u8];
    while leaves.len() < entries {
        let at = rng.below(leaves.len());
        if leaves[at] < max_depth {
            let depth = leaves[at] + 1;
            leaves[at] = depth;
            leaves.push(depth);
        }
    }
    leaves
}

impl Book {
    fn scalar(rng: &mut Rng, entries: usize) -> Self {
        let dims = rng.range(1, 3);
        Self::build(rng, dims, entries, None)
    }

    fn vector(
        rng: &mut Rng,
        dims: usize,
        entries: usize,
        delta: f64,
        sequence: bool,
        minimum: f64,
    ) -> Self {
        let kind = 1;
        let lookup = Lookup {
            kind,
            minimum,
            delta,
            value_bits: rng.range(2, 4) as u32,
            sequence,
        };
        Self::build(rng, dims, entries, Some(lookup))
    }

    fn build(rng: &mut Rng, dims: usize, entries: usize, lookup: Option<Lookup>) -> Self {
        let max_depth = if rng.chance(30) { 14 } else { 6 };
        let mut lengths = complete_lengths(rng, entries, max_depth);
        let ordered = rng.chance(35);
        if ordered {
            lengths.sort_unstable();
        } else {
            for i in (1..lengths.len()).rev() {
                lengths.swap(i, rng.below(i + 1));
            }
        }
        let sparse = !ordered && rng.chance(50);
        if sparse {
            let extra = rng.below((entries / 2 + 1).min(65 - entries));
            for _ in 0..extra {
                let at = rng.below(lengths.len() + 1);
                lengths.insert(at, 0);
            }
        }
        Self {
            dims,
            lengths,
            ordered,
            sparse,
            lookup,
        }
    }

    fn put_entry(&self, w: &mut BitWriter, rng: &mut Rng) -> usize {
        let used: Vec<usize> = (0..self.lengths.len())
            .filter(|&i| self.lengths[i] != 0)
            .collect();
        let entry = used[rng.below(used.len())];
        let (code, len) = codewords(&self.lengths)[entry].unwrap();
        for bit in (0..len).rev() {
            w.put(u64::from(code >> bit & 1), 1);
        }
        entry
    }

    fn write(&self, w: &mut BitWriter, rng: &mut Rng) {
        w.put(0x56_4342, 24);
        w.put(self.dims as u64, 16);
        w.put(self.lengths.len() as u64, 24);
        w.flag(self.ordered);
        if self.ordered {
            w.put(u64::from(self.lengths[0]) - 1, 5);
            let mut at = 0;
            let mut length = self.lengths[0];
            while at < self.lengths.len() {
                let run = self.lengths[at..]
                    .iter()
                    .take_while(|&&l| l == length)
                    .count();
                w.put(run as u64, ilog(self.lengths.len() - at));
                at += run;
                length += 1;
            }
        } else {
            w.flag(self.sparse);
            for &length in &self.lengths {
                if self.sparse {
                    w.flag(length != 0);
                }
                if length != 0 || !self.sparse {
                    w.put(u64::from(length.max(1)) - 1, 5);
                }
            }
        }
        match &self.lookup {
            None => w.put(0, 4),
            Some(l) => {
                w.put(u64::from(l.kind), 4);
                w.put(u64::from(pack_float(l.minimum)), 32);
                w.put(u64::from(pack_float(l.delta)), 32);
                w.put(u64::from(l.value_bits - 1), 4);
                w.flag(l.sequence);
                let entries = self.lengths.len();
                let values = if l.kind == 1 {
                    lookup1_values(entries, self.dims)
                } else {
                    entries * self.dims
                };
                for _ in 0..values {
                    w.put(rng.next() & ((1 << l.value_bits) - 1), l.value_bits);
                }
            }
        }
    }
}

struct Floor1Spec {
    partition_classes: Vec<usize>,
    classes: Vec<(usize, u32, usize, Vec<usize>)>,
    multiplier: u64,
    range_bits: u32,
    x: Vec<u64>,
}

enum FloorSpec {
    Zero {
        order: u64,
        rate: u64,
        bark: u64,
        amplitude_bits: u64,
        offset: u64,
        books: Vec<usize>,
    },
    One(Floor1Spec),
}

struct ResidueSpec {
    kind: u64,
    begin: u64,
    end: u64,
    partition_size: u64,
    classbook: usize,
    cascade: Vec<u64>,
    books: Vec<[Option<usize>; 8]>,
}

struct MappingSpec {
    coupling: Vec<(usize, usize)>,
    mux: Vec<usize>,
    submaps: Vec<(usize, usize)>,
}

pub struct Options {
    pub channels: usize,
    pub block_sizes: [usize; 2],
    pub sample_rate: u32,
    pub packets: usize,
    pub packet_bytes: usize,
    pub floor0: bool,
    pub residue_kind: Option<u64>,
}

pub struct Stream {
    pub identification: Vec<u8>,
    pub comment: Vec<u8>,
    pub setup: Vec<u8>,
    pub packets: Vec<Vec<u8>>,
    pub granules: Vec<u64>,
}

fn make_floor(
    rng: &mut Rng,
    opts: &Options,
    half: usize,
    scalars: &[usize],
    floor0_books: &[usize],
) -> FloorSpec {
    if opts.floor0 {
        return FloorSpec::Zero {
            order: rng.range(2, 4) as u64,
            rate: u64::from(opts.sample_rate.min(65_535)),
            bark: rng.range(32, 400) as u64,
            amplitude_bits: rng.range(6, 8) as u64,
            offset: rng.range(1, 4) as u64,
            books: (0..rng.range(1, 2))
                .map(|_| floor0_books[rng.below(floor0_books.len())])
                .collect(),
        };
    }
    let range_bits = half.trailing_zeros();
    let partitions = rng.range(1, 6);
    let class_count = rng.range(1, 3);
    let mut classes = Vec::new();
    for _ in 0..class_count {
        let dims = rng.range(1, 3);
        let subclass_bits = rng.below(3) as u32;
        let master = scalars[rng.below(scalars.len())];
        let subbooks: Vec<usize> = (0..1 << subclass_bits)
            .map(|_| {
                if rng.chance(20) {
                    0
                } else {
                    1 + scalars[rng.below(scalars.len())]
                }
            })
            .collect();
        classes.push((dims, subclass_bits, master, subbooks));
    }
    let partition_classes: Vec<usize> = (0..partitions).map(|_| rng.below(class_count)).collect();
    classes.truncate(partition_classes.iter().max().unwrap() + 1);
    let needed: usize = partition_classes.iter().map(|&c| classes[c].0).sum();
    let mut taken = BTreeSet::new();
    while taken.len() < needed {
        taken.insert(rng.range(1, (1usize << range_bits) - 1) as u64);
    }
    let mut x: Vec<u64> = taken.into_iter().collect();
    for i in (1..x.len()).rev() {
        x.swap(i, rng.below(i + 1));
    }
    FloorSpec::One(Floor1Spec {
        partition_classes,
        classes,
        multiplier: rng.range(1, 4) as u64,
        range_bits,
        x,
    })
}

fn write_floor(w: &mut BitWriter, floor: &FloorSpec) {
    match floor {
        FloorSpec::Zero {
            order,
            rate,
            bark,
            amplitude_bits,
            offset,
            books,
        } => {
            w.put(0, 16);
            w.put(*order, 8);
            w.put(*rate, 16);
            w.put(*bark, 16);
            w.put(*amplitude_bits, 6);
            w.put(*offset, 8);
            w.put(books.len() as u64 - 1, 4);
            for &b in books {
                w.put(b as u64, 8);
            }
        }
        FloorSpec::One(f) => {
            w.put(1, 16);
            w.put(f.partition_classes.len() as u64, 5);
            for &c in &f.partition_classes {
                w.put(c as u64, 4);
            }
            for (dims, bits, master, subbooks) in &f.classes {
                w.put(*dims as u64 - 1, 3);
                w.put(u64::from(*bits), 2);
                if *bits > 0 {
                    w.put(*master as u64, 8);
                }
                for &b in subbooks {
                    w.put(b as u64, 8);
                }
            }
            w.put(f.multiplier - 1, 2);
            w.put(u64::from(f.range_bits), 4);
            for &value in &f.x {
                w.put(value, f.range_bits);
            }
        }
    }
}

fn make_residue(
    rng: &mut Rng,
    opts: &Options,
    half: usize,
    scalars: &[usize],
    vectors: &[(usize, usize)],
) -> ResidueSpec {
    let kind = opts.residue_kind.unwrap_or_else(|| rng.below(3) as u64);
    let partition_size = [8usize, 16, 32][rng.below(3)];
    let classes = rng.range(2, 4);
    let usable: Vec<usize> = vectors
        .iter()
        .filter(|(_, dims)| partition_size.is_multiple_of(*dims))
        .map(|(i, _)| *i)
        .collect();
    let mut cascade = Vec::new();
    let mut books = Vec::new();
    for _ in 0..classes {
        let bits = if rng.chance(15) {
            0
        } else {
            rng.range(1, 7) as u64
        };
        cascade.push(bits);
        let mut row = [None; 8];
        for (pass, slot) in row.iter_mut().enumerate() {
            if bits >> pass & 1 != 0 {
                *slot = Some(usable[rng.below(usable.len())]);
            }
        }
        books.push(row);
    }
    let end = if rng.chance(60) {
        half
    } else {
        rng.range(half / 2, half)
    } as u64;
    ResidueSpec {
        kind,
        begin: if rng.chance(25) {
            rng.below(half / 4) as u64
        } else {
            0
        },
        end,
        partition_size: partition_size as u64,
        classbook: scalars[rng.below(scalars.len())],
        cascade,
        books,
    }
}

fn write_residue(w: &mut BitWriter, r: &ResidueSpec) {
    w.put(r.kind, 16);
    w.put(r.begin, 24);
    w.put(r.end, 24);
    w.put(r.partition_size - 1, 24);
    w.put(r.cascade.len() as u64 - 1, 6);
    w.put(r.classbook as u64, 8);
    for &bits in &r.cascade {
        w.put(bits & 7, 3);
        w.flag(bits >> 3 != 0);
        if bits >> 3 != 0 {
            w.put(bits >> 3, 5);
        }
    }
    for row in &r.books {
        for book in row.iter().flatten() {
            w.put(*book as u64, 8);
        }
    }
}

fn make_mapping(
    rng: &mut Rng,
    opts: &Options,
    floors: &[usize],
    residues: &[usize],
) -> MappingSpec {
    let channels = opts.channels;
    let mut coupling = Vec::new();
    if channels >= 2 && rng.chance(70) {
        let mut order: Vec<usize> = (0..channels).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i + 1));
        }
        for pair in order
            .as_chunks::<2>()
            .0
            .iter()
            .take(rng.range(1, channels / 2))
        {
            coupling.push((pair[0], pair[1]));
        }
    }
    let submap_count = if rng.chance(40) { rng.range(2, 3) } else { 1 };
    let mux = if submap_count > 1 {
        (0..channels).map(|_| rng.below(submap_count)).collect()
    } else {
        vec![0; channels]
    };
    let submaps = (0..submap_count)
        .map(|_| {
            (
                floors[rng.below(floors.len())],
                residues[rng.below(residues.len())],
            )
        })
        .collect();
    MappingSpec {
        coupling,
        mux,
        submaps,
    }
}

fn write_mapping(w: &mut BitWriter, m: &MappingSpec, channels: usize) {
    w.put(0, 16);
    w.flag(m.submaps.len() > 1);
    if m.submaps.len() > 1 {
        w.put(m.submaps.len() as u64 - 1, 4);
    }
    w.flag(!m.coupling.is_empty());
    if !m.coupling.is_empty() {
        w.put(m.coupling.len() as u64 - 1, 8);
        for &(magnitude, angle) in &m.coupling {
            w.put(magnitude as u64, ilog(channels - 1));
            w.put(angle as u64, ilog(channels - 1));
        }
    }
    w.put(0, 2);
    if m.submaps.len() > 1 {
        for &s in &m.mux {
            w.put(s as u64, 4);
        }
    }
    for &(floor, residue) in &m.submaps {
        w.put(0, 8);
        w.put(floor as u64, 8);
        w.put(residue as u64, 8);
    }
}

/// Writes one channel's floor for an audio packet with valid book numbers. Only an uncoupled channel may have no
/// floor, because ffmpeg multiplies a coupled channel with no floor by whatever floor the channel had before.
fn write_floor_data(
    w: &mut BitWriter,
    rng: &mut Rng,
    floor: &FloorSpec,
    books: &[Book],
    may_skip: bool,
) {
    match floor {
        FloorSpec::Zero {
            order,
            amplitude_bits,
            books: used,
            ..
        } => {
            if may_skip && rng.chance(15) {
                w.put(0, *amplitude_bits as u32);
                return;
            }
            w.put(
                rng.range(1, (1 << (amplitude_bits - 5)) - 1) as u64,
                *amplitude_bits as u32,
            );
            let which = rng.below(used.len());
            w.put(which as u64, ilog(used.len()));
            let book = &books[used[which]];
            for _ in 0..(*order as usize).div_ceil(book.dims) {
                book.put_entry(w, rng);
            }
        }
        FloorSpec::One(f) => {
            if may_skip && rng.chance(15) {
                w.flag(false);
                return;
            }
            w.flag(true);
            let range = [256, 128, 86, 64][f.multiplier as usize - 1];
            for _ in 0..2 {
                w.put(rng.below(range) as u64, ilog(range - 1));
            }
            for &class in &f.partition_classes {
                let (dims, bits, master, subbooks) = &f.classes[class];
                let mut selector = if *bits > 0 {
                    books[*master].put_entry(w, rng)
                } else {
                    0
                };
                for _ in 0..*dims {
                    let book = subbooks[selector & ((1 << bits) - 1)];
                    selector >>= bits;
                    if book != 0 {
                        books[book - 1].put_entry(w, rng);
                    }
                }
            }
        }
    }
}

fn header(kind: u8) -> BitWriter {
    let mut w = BitWriter::default();
    w.put(u64::from(kind), 8);
    for &b in b"vorbis" {
        w.put(u64::from(b), 8);
    }
    w
}

pub fn generate(seed: u64, opts: &Options) -> Stream {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    for _ in 0..4 {
        rng.next();
    }
    let channels = opts.channels;
    let mut ident = header(1);
    ident.put(0, 32);
    ident.put(channels as u64, 8);
    ident.put(u64::from(opts.sample_rate), 32);
    ident.put(0, 32);
    ident.put(128_000, 32);
    ident.put(0, 32);
    ident.put(u64::from(opts.block_sizes[0].trailing_zeros()), 4);
    ident.put(u64::from(opts.block_sizes[1].trailing_zeros()), 4);
    ident.flag(true);

    let mut comment = header(3);
    comment.put(6, 32);
    for &b in b"fileid" {
        comment.put(u64::from(b), 8);
    }
    comment.put(0, 32);
    comment.flag(true);

    let mut books = Vec::new();
    let mut scalars = Vec::new();
    for _ in 0..6 {
        scalars.push(books.len());
        let entries = [2, 4, 8, 16, 32, 64][rng.below(6)];
        books.push(Book::scalar(&mut rng, entries));
    }
    let mut vectors = Vec::new();
    for _ in 0..8 {
        let dims = [1, 2, 4, 8][rng.below(4)];
        let entries = [4, 8, 16, 32][rng.below(4)];
        let delta = 1.0 / f64::from(32u32 << rng.below(4));
        vectors.push((books.len(), dims));
        let sequence = rng.chance(30);
        books.push(Book::vector(
            &mut rng,
            dims,
            entries,
            delta,
            sequence,
            -delta * 3.0,
        ));
    }
    let mut floor0_books = Vec::new();
    for _ in 0..2 {
        floor0_books.push(books.len());
        let dims = [2, 4][rng.below(2)];
        books.push(Book::vector(&mut rng, dims, 16, 0.125, true, 0.25));
    }

    let mut setup = header(5);
    setup.put(books.len() as u64 - 1, 8);
    for book in &books {
        book.write(&mut setup, &mut rng);
    }
    setup.put(0, 6);
    setup.put(0, 16);

    let mut floors = Vec::new();
    for flag in 0..2 {
        for _ in 0..rng.range(1, 2) {
            floors.push((
                flag,
                make_floor(
                    &mut rng,
                    opts,
                    opts.block_sizes[flag] / 2,
                    &scalars,
                    &floor0_books,
                ),
            ));
        }
    }
    setup.put(floors.len() as u64 - 1, 6);
    for (_, floor) in &floors {
        write_floor(&mut setup, floor);
    }

    let mut residues = Vec::new();
    for flag in 0..2 {
        for _ in 0..rng.range(1, 2) {
            residues.push((
                flag,
                make_residue(
                    &mut rng,
                    opts,
                    opts.block_sizes[flag] / 2,
                    &scalars,
                    &vectors,
                ),
            ));
        }
    }
    setup.put(residues.len() as u64 - 1, 6);
    for (_, residue) in &residues {
        write_residue(&mut setup, residue);
    }

    let of_flag = |items: &[usize], flag: usize, kinds: &[usize]| -> Vec<usize> {
        let picked: Vec<usize> = items
            .iter()
            .copied()
            .filter(|&i| kinds[i] == flag)
            .collect();
        picked
    };
    let floor_flags: Vec<usize> = floors.iter().map(|(f, _)| *f).collect();
    let residue_flags: Vec<usize> = residues.iter().map(|(f, _)| *f).collect();
    let all_floors: Vec<usize> = (0..floors.len()).collect();
    let all_residues: Vec<usize> = (0..residues.len()).collect();
    let mappings: Vec<MappingSpec> = (0..2)
        .map(|flag| {
            make_mapping(
                &mut rng,
                opts,
                &of_flag(&all_floors, flag, &floor_flags),
                &of_flag(&all_residues, flag, &residue_flags),
            )
        })
        .collect();
    setup.put(mappings.len() as u64 - 1, 6);
    for mapping in &mappings {
        write_mapping(&mut setup, mapping, channels);
    }
    setup.put(1, 6);
    for flag in 0..2u64 {
        setup.flag(flag == 1);
        setup.put(0, 16);
        setup.put(0, 16);
        setup.put(flag, 8);
    }
    setup.flag(true);

    let modes: Vec<usize> = (0..opts.packets)
        .map(|_| usize::from(rng.chance(55)))
        .collect();
    let mut packets = Vec::new();
    let mut granules = Vec::new();
    let mut position = 0u64;
    for (i, &mode) in modes.iter().enumerate() {
        let mapping = &mappings[mode];
        let mut w = BitWriter::default();
        w.put(0, 1);
        w.put(mode as u64, 1);
        if mode == 1 {
            w.flag(i > 0 && modes[i - 1] == 1);
            w.flag(i + 1 < modes.len() && modes[i + 1] == 1);
        }
        for ch in 0..channels {
            let coupled = mapping.coupling.iter().any(|&(m, a)| m == ch || a == ch);
            let floor = &floors[mapping.submaps[mapping.mux[ch]].0].1;
            write_floor_data(&mut w, &mut rng, floor, &books, !coupled);
        }
        while w.bytes.len() < opts.packet_bytes {
            w.put(rng.next() & 0xFF, 8);
        }
        packets.push(w.bytes);
        if i > 0 {
            position += (opts.block_sizes[modes[i - 1]] / 4 + opts.block_sizes[mode] / 4) as u64;
        }
        granules.push(position);
    }
    Stream {
        identification: ident.bytes,
        comment: comment.bytes,
        setup: setup.bytes,
        packets,
        granules,
    }
}

fn crc(page: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in page {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
    }
    crc
}

pub fn ogg_page(serial: u32, sequence: u32, flags: u8, granule: i64, packets: &[&[u8]]) -> Vec<u8> {
    let mut lacing = Vec::new();
    for packet in packets {
        let mut left = packet.len();
        while left >= 255 {
            lacing.push(255u8);
            left -= 255;
        }
        lacing.push(left as u8);
    }
    assert!(lacing.len() <= 255, "page too large");
    page_from(serial, sequence, flags, granule, &lacing, &packets.concat())
}

fn page_from(
    serial: u32,
    sequence: u32,
    flags: u8,
    granule: i64,
    lacing: &[u8],
    body: &[u8],
) -> Vec<u8> {
    let mut page = b"OggS".to_vec();
    page.push(0);
    page.push(flags);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&sequence.to_le_bytes());
    page.extend_from_slice(&[0; 4]);
    page.push(lacing.len() as u8);
    page.extend_from_slice(lacing);
    page.extend_from_slice(body);
    let sum = crc(&page);
    page[22..26].copy_from_slice(&sum.to_le_bytes());
    page
}

/// One packet split over as many pages as it needs. Only the last page carries the granule position.
pub fn ogg_packet_pages(
    serial: u32,
    first_sequence: u32,
    last_flags: u8,
    granule: i64,
    packet: &[u8],
) -> Vec<Vec<u8>> {
    let mut lacing = Vec::new();
    let mut left = packet.len();
    while left >= 255 {
        lacing.push(255u8);
        left -= 255;
    }
    lacing.push(left as u8);
    let mut pages = Vec::new();
    let mut offset = 0;
    let chunks: Vec<&[u8]> = lacing.chunks(255).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        let size: usize = chunk.iter().map(|&l| usize::from(l)).sum();
        let last = i + 1 == chunks.len();
        let flags = if i > 0 { 1 } else { 0 } | if last { last_flags } else { 0 };
        let g = if last { granule } else { -1 };
        pages.push(page_from(
            serial,
            first_sequence + i as u32,
            flags,
            g,
            chunk,
            &packet[offset..offset + size],
        ));
        offset += size;
    }
    pages
}

impl Stream {
    pub fn to_ogg(&self) -> Vec<u8> {
        let mut out = ogg_page(7, 0, 2, 0, &[&self.identification]);
        out.extend(ogg_page(7, 1, 0, 0, &[&self.comment, &self.setup]));
        let mut sequence = 2;
        for (i, packet) in self.packets.iter().enumerate() {
            let flags = if i + 1 == self.packets.len() { 4 } else { 0 };
            for page in ogg_packet_pages(7, sequence, flags, self.granules[i] as i64, packet) {
                out.extend(page);
                sequence += 1;
            }
        }
        out
    }
}
