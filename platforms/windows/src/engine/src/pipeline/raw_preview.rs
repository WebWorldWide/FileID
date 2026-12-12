//! Largest embedded JPEG preview in a camera RAW. Decoding it is far cheaper than demosaicing, and on Linux it is the only way to read these files.

const RAW_EXTENSIONS: &[&str] = &[
    "arw", "srf", "sr2", "nef", "nrw", "cr2", "cr3", "orf", "pef", "dng", "raf", "rw2", "rwl", "raw", "3fr", "erf",
    "mef", "mos", "iiq", "srw", "kdc",
];

pub fn is_raw_extension(ext: &str) -> bool {
    RAW_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
}

pub fn largest_embedded_jpeg(bytes: &[u8]) -> Option<&[u8]> {
    candidates(bytes)
        .into_iter()
        .filter(|&(offset, length)| {
            length > 2 && offset.checked_add(length).is_some_and(|end| end <= bytes.len())
                && is_viewable_jpeg(&bytes[offset..offset + length])
        })
        .max_by_key(|&(_, length)| length)
        .map(|(offset, length)| &bytes[offset..offset + length])
}

/// The largest embedded preview, cut off where `bytes` ends. A head read of a
/// large RAW still reaches the preview's EXIF segment, the only EXIF a
/// Fujifilm RAF keeps.
pub fn embedded_jpeg_head(bytes: &[u8]) -> Option<&[u8]> {
    candidates(bytes)
        .into_iter()
        .filter_map(|(offset, length)| {
            let jpeg = bytes.get(offset..offset.saturating_add(length).min(bytes.len()))?;
            (length > 2 && is_viewable_jpeg(jpeg)).then_some((length, jpeg))
        })
        .max_by_key(|&(length, _)| length)
        .map(|(_, jpeg)| jpeg)
}

/// `largest_embedded_jpeg` for a file read in part: `head` is the start of a `file_len`-byte file and `read(offset, len)`
/// returns those bytes. A candidate past the head has its JPEG headers checked on a short prefix before it is read whole,
/// so a RAW's lossless sensor strip is never read just to be rejected. `None` when the walk needs bytes past the head.
pub fn largest_embedded_jpeg_ranged(
    head: &[u8],
    file_len: u64,
    read: impl FnMut(u64, usize) -> Option<Vec<u8>>,
) -> Option<std::borrow::Cow<'_, [u8]>> {
    pick(head, file_len, read, true)
}

/// The start of the preview `largest_embedded_jpeg_ranged` returns, through its frame header: enough to size its
/// decode without reading it.
pub fn largest_embedded_jpeg_header(
    head: &[u8],
    file_len: u64,
    read: impl FnMut(u64, usize) -> Option<Vec<u8>>,
) -> Option<std::borrow::Cow<'_, [u8]>> {
    pick(head, file_len, read, false)
}

fn pick(
    head: &[u8],
    file_len: u64,
    mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>,
    whole: bool,
) -> Option<std::borrow::Cow<'_, [u8]>> {
    use std::borrow::Cow;
    const PROBE: usize = 256 * 1024;
    let (candidates, cut_short) = candidates_and_whether_cut_short(head);
    if cut_short && (head.len() as u64) < file_len {
        return None;
    }
    let mut found: Vec<(usize, usize, usize)> = candidates
        .into_iter()
        .enumerate()
        .filter(|&(_, (offset, length))| {
            length > 2 && offset.checked_add(length).is_some_and(|end| end as u64 <= file_len)
        })
        .map(|(index, (offset, length))| (length, index, offset))
        .collect();
    // Longest first, and the later of equal lengths first: the one `largest_embedded_jpeg`'s max_by_key keeps.
    found.sort_unstable_by(|a, b| b.cmp(a));
    for (length, _, offset) in found {
        if let Some(jpeg) = head.get(offset..offset + length) {
            if is_viewable_jpeg(jpeg) {
                return Some(Cow::Borrowed(jpeg));
            }
            continue;
        }
        let probe = length.min(PROBE);
        let prefix = match head.get(offset..offset + probe) {
            Some(prefix) => Cow::Borrowed(prefix),
            None => match read(offset as u64, probe) {
                Some(prefix) => Cow::Owned(prefix),
                None => continue,
            },
        };
        match viewable(&prefix) {
            Some(false) => continue,
            Some(true) if !whole => return Some(prefix),
            None if probe == length => continue,
            _ => {}
        }
        if let Some(jpeg) = read(offset as u64, length).filter(|jpeg| is_viewable_jpeg(jpeg)) {
            return Some(Cow::Owned(jpeg));
        }
    }
    None
}

/// Whether `bytes`, a whole RAW file, opens as a RAW container yet holds no JPEG preview FileID can show, only sensor
/// data. A preview listed past the end of the file (a cut-short copy) is damage, not a missing preview.
pub fn holds_no_preview(bytes: &[u8]) -> bool {
    let opens = bytes.starts_with(b"FUJIFILMCCD-RAW") || is_bmff(bytes) || Tiff::new(bytes).is_some();
    opens
        && candidates(bytes).iter().all(|&(offset, length)| offset.checked_add(length).is_some_and(|end| end <= bytes.len()))
        && largest_embedded_jpeg(bytes).is_none()
}

/// Whether finding the previews in `head`, the start of a `file_len`-byte file, needs bytes past it.
pub fn head_is_cut_short(head: &[u8], file_len: u64) -> bool {
    (head.len() as u64) < file_len && candidates_and_whether_cut_short(head).1
}

fn candidates(bytes: &[u8]) -> Vec<(usize, usize)> {
    candidates_and_whether_cut_short(bytes).0
}

/// The candidates, and whether the walk looked past the end of `bytes`: true for a head read that may miss some.
fn candidates_and_whether_cut_short(bytes: &[u8]) -> (Vec<(usize, usize)>, bool) {
    let mut candidates: Vec<(usize, usize)> = Vec::new();
    let short = std::cell::Cell::new(false);
    if bytes.starts_with(b"FUJIFILMCCD-RAW") && bytes.len() >= 92 {
        let be32 = |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        candidates.push((be32(84), be32(88)));
    } else if is_bmff(bytes) {
        Bmff::new(bytes, &short).walk(0, bytes.len(), 0, &mut candidates, &mut [None; 4]);
    } else if let Some(tiff) = Tiff::new(bytes) {
        let tiff = Tiff { short: Some(&short), ..tiff };
        tiff.collect(&mut candidates);
    }
    (candidates, short.get())
}

/// EXIF orientation (1-8) the RAW container records in IFD0, or None. Reads
/// ORF and RW2 headers, which the generic EXIF reader rejects, and the CR3
/// `CMT1` TIFF block.
pub fn orientation(bytes: &[u8]) -> Option<u16> {
    let value = if is_bmff(bytes) {
        let mut cmt = [None; 4];
        Bmff::new(bytes, &std::cell::Cell::new(false)).walk(0, bytes.len(), 0, &mut Vec::new(), &mut cmt);
        let (start, end) = cmt[0]?;
        Tiff::new(&bytes[start..end])?.ifd0_value(0x0112)?
    } else {
        Tiff::new(bytes)?.ifd0_value(0x0112)?
    };
    u16::try_from(value).ok().filter(|v| (1..=8).contains(v))
}

pub enum RawExif<'a> {
    Tiff(Vec<u8>),
    /// CR3: IFD0 (`CMT1`), Exif IFD (`CMT2`) and GPS IFD (`CMT4`), each its own TIFF whose first IFD holds the tags.
    Cr3 { ifd0: Option<&'a [u8]>, exif: Option<&'a [u8]>, gps: Option<&'a [u8]> },
}

const EXIF_WINDOW: usize = 4 * 1024 * 1024;

pub fn exif_blocks(bytes: &[u8]) -> Option<RawExif<'_>> {
    if is_bmff(bytes) {
        let mut cmt = [None; 4];
        Bmff::new(bytes, &std::cell::Cell::new(false)).walk(0, bytes.len(), 0, &mut Vec::new(), &mut cmt);
        let block = |i: usize| cmt[i].and_then(|(start, end): (usize, usize)| bytes.get(start..end));
        return cmt.iter().any(Option::is_some).then(|| RawExif::Cr3 { ifd0: block(0), exif: block(1), gps: block(3) });
    }
    let tiff = Tiff::new(bytes)?;
    if tiff.u16(2)? == 42 {
        return None;
    }
    let ifd0 = tiff.u32(4)? as usize;
    let next = ifd0.checked_add(2 + usize::from(tiff.u16(ifd0)?) * 12)?;
    let mut copy = bytes[..bytes.len().min(EXIF_WINDOW)].to_vec();
    copy[2..4].copy_from_slice(&if tiff.little { 42u16.to_le_bytes() } else { 42u16.to_be_bytes() });
    // The EXIF reader gives up on the whole chain at the first IFD it cannot
    // read, and the later IFDs (sensor data) often lie past the window.
    if let Some(link) = copy.get_mut(next..next.saturating_add(4)) {
        link.fill(0);
    }
    Some(RawExif::Tiff(copy))
}

fn is_bmff(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp")
}

struct Bmff<'a> {
    bytes: &'a [u8],
    short: &'a std::cell::Cell<bool>,
}

impl<'a> Bmff<'a> {
    fn new(bytes: &'a [u8], short: &'a std::cell::Cell<bool>) -> Self {
        Self { bytes, short }
    }

    fn get(&self, at: usize, len: usize) -> Option<&'a [u8]> {
        let got = self.bytes.get(at..at.checked_add(len)?);
        if got.is_none() {
            self.short.set(true);
        }
        got
    }

    fn be32(&self, at: usize) -> Option<usize> {
        Some(u32::from_be_bytes(self.get(at, 4)?.try_into().ok()?) as usize)
    }

    fn boxes(&self, start: usize, end: usize) -> Vec<(usize, usize, [u8; 4])> {
        let mut out = Vec::new();
        let mut at = start;
        while at + 8 <= end && out.len() < 256 {
            let (Some(size), Some(name)) = (self.be32(at), self.get(at + 4, 4)) else { break };
            let name: [u8; 4] = name.try_into().unwrap_or_default();
            let (header, size) = match size {
                0 => (8, end - at),
                1 => {
                    let Some(large) = self.get(at + 8, 8) else { break };
                    let large = u64::from_be_bytes(large.try_into().unwrap_or_default());
                    (16, usize::try_from(large).unwrap_or(usize::MAX))
                }
                n => (8, n),
            };
            let Some(box_end) = at.checked_add(size).filter(|e| size >= header && *e <= end) else {
                if at.saturating_add(size) > self.bytes.len() {
                    self.short.set(true);
                }
                break;
            };
            out.push((at + header, box_end, name));
            at = box_end;
        }
        out
    }

    fn walk(&self, start: usize, end: usize, depth: usize, out: &mut Vec<(usize, usize)>, cmt: &mut [Option<(usize, usize)>; 4]) {
        if depth > 4 {
            return;
        }
        for (payload, box_end, name) in self.boxes(start, end) {
            match &name {
                b"moov" => self.walk(payload, box_end, depth + 1, out, cmt),
                // Canon's metadata uuid lists its children right after the
                // 16-byte uuid; the preview uuid has 8 more header bytes.
                b"uuid" => {
                    if let Some(skip) = [16, 24].into_iter().find(|skip| {
                        self.boxes(payload + skip, box_end)
                            .first()
                            .is_some_and(|(_, _, child)| child.iter().all(u8::is_ascii_alphanumeric))
                    }) {
                        self.walk(payload + skip, box_end, depth + 1, out, cmt);
                    }
                }
                b"PRVW" | b"THMB" => {
                    let window = self.bytes.get(payload..box_end.min(payload + 64)).unwrap_or_default();
                    if let Some(soi) = window.windows(3).position(|w| w == [0xFF, 0xD8, 0xFF]) {
                        out.push((payload + soi, box_end - payload - soi));
                    }
                }
                b"CMT1" | b"CMT2" | b"CMT3" | b"CMT4" => cmt[usize::from(name[3] - b'1')] = Some((payload, box_end)),
                _ => {}
            }
        }
    }
}

/// Baseline or progressive JPEG. Raw sensor data is often lossless JPEG (SOF3), which starts with the same marker but isn't a picture an ordinary decoder can show.
fn is_viewable_jpeg(jpeg: &[u8]) -> bool {
    viewable(jpeg) == Some(true)
}

/// `None` when `jpeg` ends before its frame header says either way.
fn viewable(jpeg: &[u8]) -> Option<bool> {
    if jpeg.get(0..2) != Some(&[0xFF, 0xD8]) {
        return Some(false);
    }
    let mut at = 2;
    while at + 4 <= jpeg.len() {
        if jpeg[at] != 0xFF {
            return Some(false);
        }
        let marker = jpeg[at + 1];
        match marker {
            0xC0..=0xC2 => return Some(true),
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xDA | 0xD9 => return Some(false),
            0xFF => {
                at += 1;
                continue;
            }
            _ => {}
        }
        let length = u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]) as usize;
        at += 2 + length;
    }
    None
}

struct Tiff<'a> {
    bytes: &'a [u8],
    little: bool,
    /// Set when a read falls past the end of `bytes`; only the head-read candidate walk asks.
    short: Option<&'a std::cell::Cell<bool>>,
}

impl<'a> Tiff<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let little = match bytes.get(0..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let tiff = Self { bytes, little, short: None };
        let magic = tiff.u16(2)?;
        matches!(magic, 42 | 0x4F52 | 0x5352 | 0x55).then_some(tiff)
    }

    fn get(&self, at: usize, len: usize) -> Option<&'a [u8]> {
        let got = self.bytes.get(at..at.checked_add(len)?);
        if got.is_none()
            && let Some(short) = self.short
        {
            short.set(true);
        }
        got
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.get(at, 2)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.get(at, 4)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    fn ifd0_value(&self, wanted: u16) -> Option<u32> {
        let ifd = self.u32(4)? as usize;
        let count = self.u16(ifd)?;
        (0..count as usize).find_map(|i| {
            let entry = ifd + 2 + i * 12;
            if self.u16(entry)? != wanted {
                return None;
            }
            match (self.u16(entry + 2)?, self.u32(entry + 4)?) {
                (3, 1) => self.u16(entry + 8).map(u32::from),
                (4 | 13, 1) => self.u32(entry + 8),
                _ => None,
            }
        })
    }

    fn collect(&self, out: &mut Vec<(usize, usize)>) {
        const MAX_IFDS: usize = 64;
        let mut queue = vec![self.u32(4).unwrap_or(0) as usize];
        let mut seen = std::collections::HashSet::new();
        // Pushes are bounded too: one crafted IFD can name a million children.
        let push = |queue: &mut Vec<usize>, ifd: usize| {
            if queue.len() < MAX_IFDS {
                queue.push(ifd);
            }
        };
        while let Some(ifd) = queue.pop() {
            if seen.len() >= MAX_IFDS {
                break;
            }
            if ifd == 0 || !seen.insert(ifd) {
                continue;
            }
            let Some(count) = self.u16(ifd) else { continue };
            let mut jpeg_offset = None;
            let mut jpeg_length = None;
            let mut strip_offset = None;
            let mut strip_length = None;
            let mut compression = 0u32;
            for i in 0..count as usize {
                let entry = ifd + 2 + i * 12;
                let (Some(tag), Some(kind), Some(n)) = (self.u16(entry), self.u16(entry + 2), self.u32(entry + 4)) else {
                    break;
                };
                let value = match kind {
                    3 if n == 1 => self.u16(entry + 8).map(u32::from),
                    4 | 13 if n == 1 => self.u32(entry + 8),
                    _ => None,
                };
                match tag {
                    0x002E if kind == 7 => {
                        if let Some(offset) = self.u32(entry + 8) {
                            out.push((offset as usize, n as usize));
                        }
                    }
                    0x0201 => jpeg_offset = value,
                    0x0202 => jpeg_length = value,
                    0x0103 => compression = value.unwrap_or(0),
                    0x0111 => strip_offset = value,
                    0x0117 => strip_length = value,
                    0x014A | 0x8769 => {
                        if n == 1 {
                            if let Some(v) = value {
                                push(&mut queue, v as usize);
                            }
                        } else if kind == 4 || kind == 13 {
                            let at = self.u32(entry + 8).unwrap_or(0) as usize;
                            for k in 0..n.min(16) as usize {
                                if let Some(v) = self.u32(at.saturating_add(k * 4)) {
                                    push(&mut queue, v as usize);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(o), Some(l)) = (jpeg_offset, jpeg_length) {
                out.push((o as usize, l as usize));
            }
            if matches!(compression, 6 | 7 | 99)
                && let (Some(o), Some(l)) = (strip_offset, strip_length) {
                    out.push((o as usize, l as usize));
                }
            if let Some(next) = self.u32(ifd + 2 + count as usize * 12) {
                push(&mut queue, next as usize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let img = fileid_image::Image::from_pixel(
            width,
            height,
            fileid_image::Layout::Rgb,
            &[200, 30, 30],
        );
        fileid_image::encode_jpeg(&img, 85).unwrap()
    }

    fn fake_raw(small: &[u8], large: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"II");
        b.extend_from_slice(&42u16.to_le_bytes());
        b.extend_from_slice(&8u32.to_le_bytes());
        let ifd0 = 8usize;
        let sub = ifd0 + 2 + 3 * 12 + 4;
        let small_at = sub + 2 + 2 * 12 + 4;
        let large_at = small_at + small.len();
        let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, value: u32| {
            b.extend_from_slice(&tag.to_le_bytes());
            b.extend_from_slice(&kind.to_le_bytes());
            b.extend_from_slice(&1u32.to_le_bytes());
            b.extend_from_slice(&value.to_le_bytes());
        };
        b.extend_from_slice(&3u16.to_le_bytes());
        entry(&mut b, 0x014A, 4, sub as u32);
        entry(&mut b, 0x0201, 4, small_at as u32);
        entry(&mut b, 0x0202, 4, small.len() as u32);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        entry(&mut b, 0x0201, 4, large_at as u32);
        entry(&mut b, 0x0202, 4, large.len() as u32);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(small);
        b.extend_from_slice(large);
        b
    }

    #[test]
    fn a_raw_with_only_sensor_data_holds_no_preview_and_a_cut_short_one_is_damaged() {
        let (small, large) = (jpeg(160, 120), jpeg(1616, 1080));
        assert!(holds_no_preview(&tiff_with(42, None)), "a DNG of sensor tiles");
        assert!(!holds_no_preview(&fake_raw(&small, &large)));
        assert!(!holds_no_preview(&tiff_with(0x55, Some(&large))));
        let mut cut = fake_raw(&small, &large);
        cut.truncate(cut.len() - 10);
        assert!(!holds_no_preview(&cut), "its preview runs past the end of the file");
        assert!(!holds_no_preview(b"not a raw file at all"));
        assert!(!holds_no_preview(b""));
    }

    #[test]
    fn picks_the_largest_embedded_jpeg() {
        let small = jpeg(160, 120);
        let large = jpeg(1616, 1080);
        let raw = fake_raw(&small, &large);
        let found = largest_embedded_jpeg(&raw).expect("preview");
        assert_eq!(found.len(), large.len());
        let img = fileid_image::decode_as(found, fileid_image::Format::Jpeg, &fileid_image::Limits::default()).unwrap();
        assert_eq!((img.width(), img.height()), (1616, 1080));
    }

    fn ranged(file: &[u8], head: usize, reads: &mut Vec<(u64, usize)>) -> Option<Vec<u8>> {
        largest_embedded_jpeg_ranged(&file[..head.min(file.len())], file.len() as u64, |offset, len| {
            reads.push((offset, len));
            file.get(offset as usize..offset as usize + len).map(<[u8]>::to_vec)
        })
        .map(|jpeg| jpeg.into_owned())
    }

    #[test]
    fn a_ranged_read_finds_what_the_whole_file_finds_at_every_head_length() {
        let (small, large) = (jpeg(160, 120), jpeg(1616, 1080));
        let mut truncated = fake_raw(&small, &large);
        truncated.truncate(truncated.len() - 10);
        let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        raf.resize(100, 0);
        raf[84..88].copy_from_slice(&100u32.to_be_bytes());
        raf[88..92].copy_from_slice(&(large.len() as u32).to_be_bytes());
        raf.extend_from_slice(&large);
        let files = [
            fake_raw(&small, &large),
            truncated,
            fake_cr3(&small, &large),
            tiff_with(0x55, Some(&large)),
            tiff_with(42, None),
            raf,
            b"not a raw file at all".to_vec(),
        ];
        for (i, file) in files.iter().enumerate() {
            let whole = largest_embedded_jpeg(file).map(<[u8]>::to_vec);
            let header_end = candidates(file).iter().map(|&(offset, _)| offset).min().unwrap_or(file.len());
            assert_eq!(ranged(file, file.len(), &mut Vec::new()), whole, "file {i} whole");
            for head in [header_end, file.len()] {
                let header = largest_embedded_jpeg_header(&file[..head.min(file.len())], file.len() as u64, |offset, len| {
                    file.get(offset as usize..offset as usize + len).map(<[u8]>::to_vec)
                });
                if let (Some(header), Some(whole)) = (&header, &whole) {
                    assert!(whole.starts_with(header), "file {i}: the header is the preview's start");
                    assert_eq!(fileid_image::info(header).ok().map(|i| (i.width, i.height)), fileid_image::info(whole).ok().map(|i| (i.width, i.height)));
                } else {
                    assert!(header.is_none() && (whole.is_none() || is_bmff(file)), "file {i}, head {head}");
                }
            }
            for head in [header_end, header_end + 3, file.len() / 2] {
                let found = ranged(file, head, &mut Vec::new());
                // None sends the caller to the whole file; a different preview would be wrong.
                assert!(found.is_none() || found == whole, "file {i}, head {head} of {}", file.len());
                if !is_bmff(file) {
                    assert_eq!(found, whole, "file {i}, head {head}: headers alone find the preview");
                }
            }
        }
    }

    #[test]
    fn a_lossless_strip_past_the_head_is_rejected_on_its_prefix() {
        let preview = jpeg(320, 240);
        let mut strip = vec![0xFF, 0xD8, 0xFF, 0xC3, 0x00, 0x0B, 8, 0, 16, 0, 16, 1, 1, 0x11, 0];
        strip.resize(4 << 20, 0);
        let mut file = fake_raw(&preview, &strip);
        let mut reads = Vec::new();
        assert_eq!(ranged(&file, 64 * 1024, &mut reads), Some(preview.clone()));
        assert!(reads.iter().all(|&(_, len)| len <= 256 * 1024), "only a prefix of the strip is read: {reads:?}");
        let header_end = file.len() - preview.len() - strip.len();
        file.truncate(header_end + preview.len() + 100);
        assert_eq!(ranged(&file, header_end, &mut Vec::new()), Some(preview), "a strip running past the end is not a candidate");
    }

    #[test]
    fn rejects_non_raw_and_bad_offsets() {
        assert!(largest_embedded_jpeg(b"not a raw file at all").is_none());
        let small = jpeg(16, 16);
        let mut raw = fake_raw(&small, &jpeg(32, 32));
        raw.truncate(raw.len() - 10);
        assert_eq!(largest_embedded_jpeg(&raw).map(<[u8]>::len), Some(small.len()), "truncated preview is skipped");
        assert!(is_raw_extension("ARW") && is_raw_extension("nef") && !is_raw_extension("jpg"));
        let lossless = [0xFF, 0xD8, 0xFF, 0xC3, 0x00, 0x0B, 8, 0, 16, 0, 16, 1, 1, 0x11, 0];
        assert!(!is_viewable_jpeg(&lossless), "lossless sensor data is not a preview");
        assert!(is_viewable_jpeg(&jpeg(8, 8)));
    }

    fn ifd_entry(b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
        b.extend_from_slice(&tag.to_le_bytes());
        b.extend_from_slice(&kind.to_le_bytes());
        b.extend_from_slice(&count.to_le_bytes());
        b.extend_from_slice(&value.to_le_bytes());
    }

    fn tiff_with(magic: u16, jpg_from_raw: Option<&[u8]>) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"II");
        b.extend_from_slice(&magic.to_le_bytes());
        b.extend_from_slice(&8u32.to_le_bytes());
        let entries = 1 + u16::from(jpg_from_raw.is_some());
        let data_at = 8 + 2 + usize::from(entries) * 12 + 4;
        b.extend_from_slice(&entries.to_le_bytes());
        if let Some(jpeg) = jpg_from_raw {
            ifd_entry(&mut b, 0x002E, 7, jpeg.len() as u32, data_at as u32);
        }
        b.extend_from_slice(&0x0112u16.to_le_bytes());
        b.extend_from_slice(&3u16.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&[6, 0, 0, 0]);
        b.extend_from_slice(&0u32.to_le_bytes());
        if let Some(jpeg) = jpg_from_raw {
            b.extend_from_slice(jpeg);
        }
        b
    }

    fn bmff_box(name: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut b = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(name);
        b.extend_from_slice(payload);
        b
    }

    fn fake_cr3(thumb: &[u8], preview: &[u8]) -> Vec<u8> {
        let mut canon = vec![0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48];
        canon.extend(bmff_box(b"CMT1", &tiff_with(42, None)));
        let mut thmb = vec![0u8; 16];
        thmb.extend_from_slice(thumb);
        canon.extend(bmff_box(b"THMB", &thmb));
        let mut prvw_uuid = vec![0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16];
        prvw_uuid.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        let mut prvw = vec![0u8; 16];
        prvw.extend_from_slice(preview);
        prvw_uuid.extend(bmff_box(b"PRVW", &prvw));
        let mut out = bmff_box(b"ftyp", b"crx \0\0\0\x01crx isom");
        out.extend(bmff_box(b"moov", &bmff_box(b"uuid", &canon)));
        out.extend(bmff_box(b"uuid", &prvw_uuid));
        out.extend(bmff_box(b"mdat", &[0u8; 32]));
        out
    }

    #[test]
    fn panasonic_jpg_from_raw_is_found() {
        let preview = jpeg(1920, 1080);
        let rw2 = tiff_with(0x55, Some(&preview));
        assert_eq!(largest_embedded_jpeg(&rw2).map(<[u8]>::len), Some(preview.len()));
        assert_eq!(orientation(&rw2), Some(6));
        assert!(is_raw_extension("RW2") && is_raw_extension("rwl"));
    }

    #[test]
    fn canon_cr3_preview_and_orientation_are_found() {
        let thumb = jpeg(160, 120);
        let preview = jpeg(1620, 1080);
        let cr3 = fake_cr3(&thumb, &preview);
        let found = largest_embedded_jpeg(&cr3).expect("PRVW preview");
        let img = fileid_image::decode_as(found, fileid_image::Format::Jpeg, &fileid_image::Limits::default()).unwrap();
        assert_eq!((img.width(), img.height()), (1620, 1080));
        assert_eq!(orientation(&cr3), Some(6));
        assert!(is_raw_extension("CR3"));
    }

    fn ascii(text: &str) -> (u16, u32, Vec<u8>) {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        (2, bytes.len() as u32, bytes)
    }

    fn rationals(values: &[(u32, u32)]) -> (u16, u32, Vec<u8>) {
        (5, values.len() as u32, values.iter().flat_map(|(n, d)| [n.to_le_bytes(), d.to_le_bytes()]).flatten().collect())
    }

    type Entry = (u16, (u16, u32, Vec<u8>));

    fn tiff_block(magic: u16, ifd0: &[Entry], exif: &[Entry], next: u32) -> Vec<u8> {
        fn ifd(out: &mut Vec<u8>, entries: &[Entry], next: u32) {
            let data_start = out.len() + 2 + entries.len() * 12 + 4;
            let mut data = Vec::new();
            out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
            for (tag, (kind, count, value)) in entries {
                out.extend_from_slice(&tag.to_le_bytes());
                out.extend_from_slice(&kind.to_le_bytes());
                out.extend_from_slice(&count.to_le_bytes());
                if value.len() <= 4 {
                    let mut inline = value.clone();
                    inline.resize(4, 0);
                    out.extend_from_slice(&inline);
                } else {
                    out.extend_from_slice(&((data_start + data.len()) as u32).to_le_bytes());
                    data.extend_from_slice(value);
                    if data.len() % 2 == 1 {
                        data.push(0);
                    }
                }
            }
            out.extend_from_slice(&next.to_le_bytes());
            out.extend_from_slice(&data);
        }
        let mut out = b"II".to_vec();
        out.extend_from_slice(&magic.to_le_bytes());
        out.extend_from_slice(&8u32.to_le_bytes());
        let mut first = ifd0.to_vec();
        if !exif.is_empty() {
            let mut probe = out.clone();
            first.push((0x8769, (4, 1, vec![0; 4])));
            ifd(&mut probe, &first, 0);
            first.last_mut().unwrap().1 .2 = (probe.len() as u32).to_le_bytes().to_vec();
        }
        ifd(&mut out, &first, next);
        if !exif.is_empty() {
            ifd(&mut out, exif, 0);
        }
        out
    }

    #[test]
    fn olympus_panasonic_and_canon_raws_report_camera_date_and_place() {
        use crate::pipeline::decode::{exif_datetime_to_unix, parse_exif_fields};
        let now = crate::util::civil_time::Timestamp::now().unix_seconds() as f64;
        let taken = exif_datetime_to_unix("2026:09:19 18:30:00", Some("-05:00"), now);
        assert!(taken.is_some());
        let date = || [(0x9003, ascii("2026:09:19 18:30:00")), (0x9011, ascii("-05:00"))];
        for magic in [0x4F52, 0x55] {
            let raw = tiff_block(magic, &[(0x0110, ascii("E-M1MarkIII")), (0x0112, (3, 1, vec![6, 0]))], &date(), 0x00FF_FFF0);
            assert!(
                fileid_meta::exif::read(&raw).is_err(),
                "the generic reader rejects {magic:#x}"
            );
            let (model, _, _, captured) = parse_exif_fields(&raw).expect("RAW EXIF");
            assert_eq!(model.as_deref(), Some("E-M1MarkIII"));
            assert_eq!(captured, taken);
            assert_eq!(orientation(&raw), Some(6));
        }

        let cmt1 = tiff_block(42, &[(0x0110, ascii("Canon EOS R5"))], &[], 0);
        let cmt2 = tiff_block(42, &date(), &[], 0);
        let cmt4 = tiff_block(
            42,
            &[
                (0x0001, ascii("N")),
                (0x0002, rationals(&[(38, 1), (30, 1), (0, 1)])),
                (0x0003, ascii("W")),
                (0x0004, rationals(&[(90, 1), (15, 1), (0, 1)])),
            ],
            &[],
            0,
        );
        let mut canon = vec![0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48];
        for (name, block) in [(b"CMT1", &cmt1), (b"CMT2", &cmt2), (b"CMT4", &cmt4)] {
            canon.extend(bmff_box(name, block));
        }
        let mut cr3 = bmff_box(b"ftyp", b"crx \0\0\0\x01crx isom");
        cr3.extend(bmff_box(b"moov", &bmff_box(b"uuid", &canon)));
        assert!(fileid_meta::exif::read(&cr3).is_err());
        let (model, lat, lon, captured) = parse_exif_fields(&cr3).expect("CR3 EXIF");
        assert_eq!(model.as_deref(), Some("Canon EOS R5"));
        assert!((lat.unwrap() - 38.5).abs() < 1e-9 && (lon.unwrap() + 90.25).abs() < 1e-9, "{lat:?} {lon:?}");
        assert_eq!(captured, taken);
    }

    #[test]
    fn fujifilm_raf_reports_the_previews_exif_even_from_a_head_read() {
        let mut preview = vec![0xFF, 0xD8, 0xFF, 0xE1];
        let tiff = tiff_block(42, &[(0x0110, ascii("X-T5"))], &[(0x9003, ascii("2026:09:19 18:30:00"))], 0);
        preview.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        preview.extend_from_slice(b"Exif\0\0");
        preview.extend_from_slice(&tiff);
        preview.extend_from_slice(&jpeg(1600, 1200)[2..]);
        let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        raf.resize(100, 0);
        raf[84..88].copy_from_slice(&100u32.to_be_bytes());
        raf[88..92].copy_from_slice(&(preview.len() as u32).to_be_bytes());
        raf.extend_from_slice(&preview);
        let head = &raf[..raf.len() - preview.len() / 2];
        for bytes in [&raf[..], head] {
            let (model, _, _, captured) = crate::pipeline::decode::parse_exif_fields(bytes).expect("RAF EXIF");
            assert_eq!(model.as_deref(), Some("X-T5"));
            assert!(captured.is_some());
        }
        assert!(largest_embedded_jpeg(head).is_none(), "a cut-off preview is not decoded");
    }

    #[test]
    fn olympus_header_orientation_is_read() {
        assert_eq!(orientation(&tiff_with(0x4F52, None)), Some(6));
        assert_eq!(orientation(b"FUJIFILMCCD-RAW 0201"), None);
        assert_eq!(orientation(&fake_raw(&jpeg(8, 8), &jpeg(16, 16))), None);
    }

    #[test]
    #[ignore = "needs a real camera RAW file in FILEID_RAW_SAMPLE"]
    fn real_raw_sample() {
        let path = std::env::var("FILEID_RAW_SAMPLE").expect("FILEID_RAW_SAMPLE");
        let bytes = std::fs::read(&path).unwrap();
        let start = std::time::Instant::now();
        let found = largest_embedded_jpeg(&bytes).expect("preview");
        let img = fileid_image::decode_as(found, fileid_image::Format::Jpeg, &fileid_image::Limits::default()).expect("decodable preview");
        eprintln!("{}x{} ({} KB) in {:?}", img.width(), img.height(), found.len() / 1024, start.elapsed());
        assert!(img.width().max(img.height()) >= 1024);
    }
}
