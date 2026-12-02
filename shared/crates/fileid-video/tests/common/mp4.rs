//! Writes small ISO-BMFF files with one video track, so tests can state every table exactly.

pub struct Track {
    pub fourcc: [u8; 4],
    pub handler: [u8; 4],
    pub width: u16,
    pub height: u16,
    pub timescale: u32,
    pub deltas: Vec<u32>,
    pub sizes: Vec<u32>,
    pub composition: Option<Vec<i32>>,
    pub sync: Option<Vec<u32>>,
    pub edits: Vec<(u64, i64)>,
    pub co64: bool,
}

impl Track {
    /// A 320x180 `avc1` track of `samples` one-second frames, sizes ramping from 100 bytes.
    pub fn video(samples: usize) -> Self {
        Self {
            fourcc: *b"avc1",
            handler: *b"vide",
            width: 320,
            height: 180,
            timescale: 1000,
            deltas: vec![1000; samples],
            sizes: (0..samples).map(|i| 100 + i as u32).collect(),
            composition: None,
            sync: None,
            edits: Vec::new(),
            co64: false,
        }
    }

    pub fn duration_ticks(&self) -> u32 {
        self.deltas.iter().sum()
    }
}

/// The bytes each sample holds: sample `i` is `sizes[i]` copies of `i + 1`.
pub fn sample_bytes(track: &Track) -> Vec<Vec<u8>> {
    track
        .sizes
        .iter()
        .enumerate()
        .map(|(i, &size)| vec![(i as u8).wrapping_add(1); size as usize])
        .collect()
}

pub fn file(track: &Track) -> Vec<u8> {
    let ftyp = boxed(b"ftyp", b"isom\0\0\x02\0isom");
    let mdat = boxed(b"mdat", &sample_bytes(track).concat());
    let data_at = (ftyp.len() + moov(track, 0).len() + 8) as u64;
    [ftyp, moov(track, data_at), mdat].concat()
}

fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn full(version: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![version, 0, 0, 0];
    out.extend_from_slice(body);
    out
}

fn be32(values: impl IntoIterator<Item = u32>) -> Vec<u8> {
    values.into_iter().flat_map(u32::to_be_bytes).collect()
}

fn moov(t: &Track, data_at: u64) -> Vec<u8> {
    let mut mvhd = vec![0u8; 8];
    mvhd.extend_from_slice(&t.timescale.to_be_bytes());
    mvhd.extend_from_slice(&[0; 84]);

    let mut tkhd = vec![0u8; 8];
    tkhd.extend_from_slice(&1u32.to_be_bytes());
    tkhd.extend_from_slice(&[0; 64]);

    let mut trak = boxed(b"tkhd", &full(0, &tkhd));
    if !t.edits.is_empty() {
        let mut elst = be32([t.edits.len() as u32]);
        for &(duration, media_time) in &t.edits {
            elst.extend_from_slice(&duration.to_be_bytes());
            elst.extend_from_slice(&media_time.to_be_bytes());
            elst.extend_from_slice(&[0, 1, 0, 0]);
        }
        trak.extend(boxed(b"edts", &boxed(b"elst", &full(1, &elst))));
    }
    trak.extend(boxed(b"mdia", &mdia(t, data_at)));
    boxed(
        b"moov",
        &[boxed(b"mvhd", &full(0, &mvhd)), boxed(b"trak", &trak)].concat(),
    )
}

fn mdia(t: &Track, data_at: u64) -> Vec<u8> {
    let mut mdhd = vec![0u8; 8];
    mdhd.extend_from_slice(&t.timescale.to_be_bytes());
    mdhd.extend_from_slice(&t.duration_ticks().to_be_bytes());
    mdhd.extend_from_slice(&[0; 4]);

    let mut hdlr = vec![0u8; 4];
    hdlr.extend_from_slice(&t.handler);
    hdlr.extend_from_slice(&[0; 13]);

    [
        boxed(b"mdhd", &full(0, &mdhd)),
        boxed(b"hdlr", &full(0, &hdlr)),
        boxed(b"minf", &boxed(b"stbl", &stbl(t, data_at))),
    ]
    .concat()
}

fn stbl(t: &Track, data_at: u64) -> Vec<u8> {
    let n = t.deltas.len() as u32;
    let mut stsd = be32([1]);
    stsd.extend(sample_entry(t));
    let mut out = boxed(b"stsd", &full(0, &stsd));

    let stts = be32(std::iter::once(n).chain(t.deltas.iter().flat_map(|d| [1, *d])));
    out.extend(boxed(b"stts", &full(0, &stts)));

    if let Some(sync) = &t.sync {
        let body = be32(std::iter::once(sync.len() as u32).chain(sync.iter().copied()));
        out.extend(boxed(b"stss", &full(0, &body)));
    }
    if let Some(offsets) = &t.composition {
        let version = u8::from(offsets.iter().any(|o| *o < 0));
        let body = be32(std::iter::once(n).chain(offsets.iter().flat_map(|o| [1, *o as u32])));
        out.extend(boxed(b"ctts", &full(version, &body)));
    }

    out.extend(boxed(b"stsc", &full(0, &be32([1, 1, n, 1]))));

    let mut stsz = be32([0, n]);
    stsz.extend(be32(t.sizes.iter().copied()));
    out.extend(boxed(b"stsz", &full(0, &stsz)));

    if t.co64 {
        let mut body = be32([1]);
        body.extend_from_slice(&data_at.to_be_bytes());
        out.extend(boxed(b"co64", &full(0, &body)));
    } else {
        out.extend(boxed(b"stco", &full(0, &be32([1, data_at as u32]))));
    }
    out
}

fn sample_entry(t: &Track) -> Vec<u8> {
    let mut body = vec![0u8; 78];
    body[6..8].copy_from_slice(&1u16.to_be_bytes());
    body[24..26].copy_from_slice(&t.width.to_be_bytes());
    body[26..28].copy_from_slice(&t.height.to_be_bytes());
    boxed(&t.fourcc, &body)
}
