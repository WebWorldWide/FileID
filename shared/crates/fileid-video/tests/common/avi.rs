//! Writes small RIFF AVI files: header list, a `movi` list, and an optional `idx1` or OpenDML index.

pub struct Stream {
    pub strh: Vec<u8>,
    pub strf: Vec<u8>,
}

impl Stream {
    pub fn video(fourcc: &[u8; 4], width: u32, height: i32) -> Self {
        Self {
            strh: stream_header(b"vids", fourcc, 1, 1, 0),
            strf: bitmap_header(fourcc, width, height),
        }
    }

    pub fn audio() -> Self {
        Self {
            strh: stream_header(b"auds", &[0; 4], 1, 1, 0),
            strf: vec![0; 18],
        }
    }
}

pub struct Frame {
    pub id: [u8; 4],
    pub data: Vec<u8>,
    pub key: bool,
}

impl Frame {
    pub fn video(data: Vec<u8>, key: bool) -> Self {
        Self {
            id: *b"00dc",
            data,
            key,
        }
    }
}

pub fn stream_header(
    kind: &[u8; 4],
    handler: &[u8; 4],
    scale: u32,
    rate: u32,
    length: u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(56);
    out.extend_from_slice(kind);
    out.extend_from_slice(handler);
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&scale.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&[0; 20]);
    out
}

pub fn bitmap_header(fourcc: &[u8; 4], width: u32, height: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(40);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(fourcc);
    out.extend_from_slice(&[0; 20]);
    out
}

fn chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn list(kind: &[u8; 4], children: &[u8]) -> Vec<u8> {
    let mut out = b"LIST".to_vec();
    out.extend_from_slice(&((children.len() + 4) as u32).to_le_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(children);
    out
}

fn avih() -> Vec<u8> {
    chunk(b"avih", &[0; 56])
}

fn strl(stream: &Stream, extra: &[u8]) -> Vec<u8> {
    let mut children = chunk(b"strh", &stream.strh);
    children.extend(chunk(b"strf", &stream.strf));
    children.extend_from_slice(extra);
    list(b"strl", &children)
}

fn riff(hdrl: &[u8], rest: &[u8]) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((4 + hdrl.len() + rest.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"AVI ");
    out.extend_from_slice(hdrl);
    out.extend_from_slice(rest);
    out
}

fn movi_chunks(frames: &[Frame]) -> Vec<u8> {
    frames.iter().flat_map(|f| chunk(&f.id, &f.data)).collect()
}

/// Offset of each frame's data relative to the `movi` fourcc, the origin the indexes use.
fn data_offsets(frames: &[Frame]) -> Vec<u32> {
    let mut at = 4u32;
    frames
        .iter()
        .map(|f| {
            let data_at = at + 8;
            at += 8 + f.data.len() as u32 + (f.data.len() % 2) as u32;
            data_at
        })
        .collect()
}

fn header_list(streams: &[Stream]) -> Vec<u8> {
    let mut children = avih();
    for stream in streams {
        children.extend(strl(stream, &[]));
    }
    list(b"hdrl", &children)
}

/// A file with the header list and no `movi` list.
pub fn header_only(streams: &[Stream]) -> Vec<u8> {
    riff(&header_list(streams), &[])
}

/// A file whose `movi` list is followed by an `idx1` index when `idx1` is set.
pub fn file(streams: &[Stream], frames: &[Frame], idx1: bool) -> Vec<u8> {
    let hdrl = header_list(streams);
    let movi = list(b"movi", &movi_chunks(frames));
    let mut rest = movi;
    if idx1 {
        let offsets = data_offsets(frames);
        let mut entries = Vec::new();
        for (frame, data_at) in frames.iter().zip(offsets) {
            entries.extend_from_slice(&frame.id);
            entries.extend_from_slice(&(if frame.key { 0x10u32 } else { 0 }).to_le_bytes());
            entries.extend_from_slice(&(data_at - 8).to_le_bytes());
            entries.extend_from_slice(&(frame.data.len() as u32).to_le_bytes());
        }
        rest.extend(chunk(b"idx1", &entries));
    }
    riff(&hdrl, &rest)
}

/// A one-video-stream file indexed by an OpenDML `indx` that points at a single `ix00` chunk.
///
/// The index entries are relative to `base`, which defaults to the `movi` fourcc when `None`.
pub fn opendml_file(video: &Stream, frames: &[Frame], base: Option<u64>) -> Vec<u8> {
    let n = frames.len() as u32;
    let ix_payload_len = 24 + 8 * frames.len();
    let indx = |ix_at: u64| {
        let mut out = Vec::new();
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(b"00dc");
        out.extend_from_slice(&[0; 12]);
        out.extend_from_slice(&ix_at.to_le_bytes());
        out.extend_from_slice(&(ix_payload_len as u32).to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out
    };
    let hdrl_for = |ix_at: u64| {
        let mut children = avih();
        children.extend(strl(video, &chunk(b"indx", &indx(ix_at))));
        list(b"hdrl", &children)
    };
    let ix_at = 12 + hdrl_for(0).len() as u64;
    let hdrl = hdrl_for(ix_at);
    let movi_fourcc = ix_at + ix_payload_len as u64 + 16;
    let offsets = data_offsets(frames);

    let mut ix = Vec::with_capacity(ix_payload_len);
    ix.extend_from_slice(&2u16.to_le_bytes());
    ix.extend_from_slice(&[0, 1]);
    ix.extend_from_slice(&n.to_le_bytes());
    ix.extend_from_slice(b"00dc");
    ix.extend_from_slice(&base.unwrap_or(movi_fourcc).to_le_bytes());
    ix.extend_from_slice(&[0; 4]);
    for (frame, data_at) in frames.iter().zip(offsets) {
        ix.extend_from_slice(&data_at.to_le_bytes());
        let flag = if frame.key { 0 } else { 0x8000_0000u32 };
        ix.extend_from_slice(&(frame.data.len() as u32 | flag).to_le_bytes());
    }
    let rest = [chunk(b"ix00", &ix), list(b"movi", &movi_chunks(frames))].concat();
    riff(&hdrl, &rest)
}
