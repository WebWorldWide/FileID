//! Image decoding, EXIF parsing, resizing and the perceptual hash: everything the catalog and the thumbnailers need
//! that does not run a model.

use crate::util::error::{bail, ensure, format_err};
use std::sync::atomic::{AtomicU64, Ordering};

use fileid_meta::exif::{Context as ExifContext, Tag, Value};

use crate::shell;
use crate::util::civil_time;

pub static STATS_MPF_PREVIEWS: AtomicU64 = AtomicU64::new(0);

/// Must match the macOS value (0.15) so the same library yields the same embeddings and cluster IDs across platforms.
const FACE_CROP_PAD: f32 = 0.15;

/// Sequential-read open on Windows: FILE_FLAG_SEQUENTIAL_SCAN keeps the cache manager from polluting the standby list and is friendlier to real-time AV scanning.
#[cfg(windows)]
pub(crate) fn open_read_sequential(p: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN)
        .open(p)
}

#[cfg(not(windows))]
pub(crate) fn open_read_sequential(p: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(p)
}

/// Opens a file for decoder-thread pre-reading with `\\?\` long-path support and a short backoff for transient sharing/lock violations (another app writing, AV scanner); genuine errors fail fast.
pub(crate) fn open_image_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let p = crate::util::path_safety::to_extended_length(path);
    let mut last_err: Option<std::io::Error> = None;
    for attempt in 0..3u32 {
        match open_read_sequential(&p) {
            Ok(f) => return Ok(f),
            Err(e) => {
                // ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33) are the only retryable cases.
                let transient = matches!(e.raw_os_error(), Some(32 | 33));
                last_err = Some(e);
                if !transient || attempt == 2 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50 * (u64::from(attempt) + 1)));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("open failed")))
}

/// Largest file `read_image_bytes` will buffer; RAW and TIFF files above it are refused as an ordinary per-file error.
const MAX_IMAGE_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Reads an image file into memory. A mapped file raises SIGBUS (killing the engine) when the drive is pulled or the file is truncated mid-decode; a read turns the same event into an `Err` for that one file.
pub(crate) fn read_image_bytes(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let file = open_image_file(path)?;
    read_capped(file, MAX_IMAGE_FILE_BYTES)
}

/// First bytes of an image file, enough for a JPEG's headers (APP segments are 64 KB each); reading the whole file only to size a reservation would double the I/O of every large image.
/// The first 256 KiB stand in for the 4 MiB window when they already answer everything the head is read for.
pub(crate) fn read_image_head(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let file = open_image_file(path)?;
    let mut head = read_head(&file, EXIF_FIRST_BYTES)?;
    if head.len() as u64 == EXIF_FIRST_BYTES && !head_answers_as_window(&head) {
        extend_head(&file, &mut head, EXIF_HEAD_BYTES)?;
    }
    Ok(head)
}

/// Whether `head` gives the EXIF fields and JPEG reservation that any longer read of the same file would. A strict
/// EXIF parse and the JPEG frame-header walk fail on the first byte they need past the end, so their success settles
/// it; anything else (lenient RAW fallbacks, HEIF, whose boxes may run to the end of the file) takes the full window.
fn head_answers_as_window(head: &[u8]) -> bool {
    if head.get(4..8) == Some(b"ftyp") {
        return false;
    }
    std::panic::catch_unwind(|| {
        fileid_meta::exif::read(head).is_ok()
            && (!head.starts_with(&[0xFF, 0xD8]) || !jpeg_scaled_decode_enabled() || fileid_jpeg::info(head).is_ok())
    })
    .unwrap_or(false)
}

/// Capacity for a buffer the scan holds for one file. macOS's malloc keeps freed blocks over 2 MiB cached, counted in
/// the footprint, and hands one back only for a request of more than half its size, so buffers of every size each
/// kept their own blocks. A power of two plus one page lets a freed block serve any later buffer of its class or the
/// class below. Pages a buffer never touches stay non-resident. `fileid_jpeg` sizes its frames the same way.
pub(crate) fn per_file_capacity(len: usize) -> usize {
    const LARGE: usize = 2 << 20;
    const PAGE: usize = 16 << 10;
    if cfg!(target_os = "macos") && len > LARGE {
        len.checked_next_power_of_two().and_then(|class| class.checked_add(PAGE)).unwrap_or(len)
    } else {
        len
    }
}

/// Up to `max` bytes from the front of `file`, in one allocation of the final size. Growing a `Vec` by doubling to
/// 4 MiB per file left freed 0.5–8 MiB blocks of every size in macOS malloc's large cache, which counted against the
/// scan's footprint.
pub(crate) fn read_head(file: &std::fs::File, max: u64) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    extend_head(file, &mut buf, max)?;
    Ok(buf)
}

/// Reads on from `file`'s position until `head` holds `max` bytes or the file ends, reserving the room once.
fn extend_head(file: &std::fs::File, head: &mut Vec<u8>, max: u64) -> std::io::Result<()> {
    let want = Len::len(file)?.min(max).saturating_sub(head.len() as u64);
    let room = per_file_capacity(head.len() + want as usize) - head.len();
    head.try_reserve_exact(room).map_err(|_| std::io::Error::from(std::io::ErrorKind::OutOfMemory))?;
    std::io::Read::read_to_end(&mut std::io::Read::take(file, max.saturating_sub(head.len() as u64)), head)?;
    Ok(())
}

pub(crate) fn read_capped(mut file: impl std::io::Read + Len, cap: u64) -> std::io::Result<Vec<u8>> {
    let len = file.len()?;
    if len > cap {
        return Err(std::io::Error::other(format!("image file is {len} bytes, over the {cap}-byte read cap")));
    }
    let mut buf = Vec::new();
    buf.try_reserve_exact(len as usize).map_err(|_| std::io::Error::from(std::io::ErrorKind::OutOfMemory))?;
    std::io::Read::read_to_end(&mut std::io::Read::take(&mut file, cap + 1), &mut buf)?;
    if buf.len() as u64 > cap {
        return Err(std::io::Error::other("image file grew past the read cap while reading"));
    }
    Ok(buf)
}

pub(crate) trait Len {
    fn len(&self) -> std::io::Result<u64>;
}

impl Len for std::fs::File {
    fn len(&self) -> std::io::Result<u64> {
        self.metadata().map(|m| m.len())
    }
}

/// Decodes an image to RGB8 on the calling thread, rejecting images over `MAX_DECODED_PIXELS` before commit; `catch_unwind` turns a panicking codec into Err.
/// On Windows it falls back to the WinRT BitmapDecoder (HEIF, camera RAW, system codecs) when fileid-image fails; a missing codec only marks that file undecodable.
pub(crate) fn decode_image_sync(path: &std::path::Path, bytes: Option<&[u8]>) -> crate::util::error::Result<(Vec<u8>, u32, u32)> {
    decode_image_sync_with(path, bytes, None)
}

pub(crate) fn decode_image_sync_with(
    path: &std::path::Path,
    bytes: Option<&[u8]>,
    exif: Option<&PrimaryExif>,
) -> crate::util::error::Result<(Vec<u8>, u32, u32)> {
    let is_raw = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(super::raw_preview::is_raw_extension);
    if is_raw
        && let Some(out) = decode_raw_preview(path, bytes) {
            return Ok(out);
        }
    let primary = decode_image_sync_imagecrate(path, bytes, exif);
    if primary.is_ok() {
        return primary;
    }
    // WIC may provide codecs fileid-image lacks (HEIF, camera RAW); decode_image_sync is only called for files already classified as images.
    #[cfg(windows)]
    {
        match shell::heic::decode(path) {
            Ok(out) => return Ok(out),
            Err(wic_err) => {
                fileid_log::debug!(?wic_err, "Windows bitmap decoder fallback did not decode image");
            }
        }
    }
    // Linux (libheif CLI tools) and macOS (ImageIO): best-effort HEIC/HEIF via shell::heic::decode; on failure fall through to the fileid-image error so the file is just skipped.
    #[cfg(not(windows))]
    {
        let is_heif = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("heic") || e.eq_ignore_ascii_case("heif"));
        if is_heif && let Ok(out) = decode_heif(path) {
            return Ok(out);
        }
        // ImageIO develops a RAW with no usable preview, such as a DNG that holds only its sensor data.
        #[cfg(not(target_os = "linux"))]
        if is_raw && let Ok(out) = decode_heif(path) {
            return Ok(out);
        }
    }
    if is_raw {
        if let Some(out) = decode_raw_preview_at_least(path, bytes, 1, JPEG_SCALED_DECODE_FLOOR_EDGE) {
            return Ok(out);
        }
        if raw_holds_no_preview(path, bytes) {
            return Err(crate::util::error::Error::msg(NoRawPreview));
        }
    }
    primary
}

/// The error for a camera RAW that opens but holds no preview FileID can show, only its sensor data, when no system
/// decoder developed it either. Its row says so instead of calling the file unreadable.
#[derive(Debug)]
pub(crate) struct NoRawPreview;

impl std::fmt::Display for NoRawPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the RAW holds no preview to decode")
    }
}

/// A HEIC's or camera RAW's frame as a scan decodes it, for File Tools' photo export; a RAW's preview is DCT-scaled no
/// lower than `floor`, the export's long edge.
pub(crate) fn decode_photo_for_export(path: &std::path::Path, floor: u32) -> crate::util::error::Result<(Vec<u8>, u32, u32)> {
    let is_raw = path.extension().and_then(|s| s.to_str()).is_some_and(super::raw_preview::is_raw_extension);
    if is_raw && let Some(out) = decode_raw_preview_at_least(path, None, RAW_PREVIEW_MIN_EDGE, floor) {
        return Ok(out);
    }
    decode_image_sync(path, None)
}

pub(crate) fn is_heif(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("heic") || e.eq_ignore_ascii_case("heif"))
}

/// The largest image size a HEIC/HEIF's header lists; `None` when it is not one.
pub(crate) fn heif_extent(path: &std::path::Path) -> Option<(u32, u32)> {
    heif_largest_extent(&read_image_head(path).ok()?)
}

pub(crate) fn raw_holds_no_preview(path: &std::path::Path, bytes: Option<&[u8]>) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match bytes {
        Some(bytes) => super::raw_preview::holds_no_preview(bytes),
        None => read_image_bytes(path).is_ok_and(|bytes| super::raw_preview::holds_no_preview(&bytes)),
    }))
    .unwrap_or(false)
}

/// `shell::heic::decode`; inside `decode_image_phash_with` on macOS the worker draws only the rows the perceptual hash
/// samples and sends back those pixels, and this returns an empty frame of the same size.
#[cfg(not(windows))]
fn decode_heif(path: &std::path::Path) -> crate::util::error::Result<(Vec<u8>, u32, u32)> {
    #[cfg(not(target_os = "linux"))]
    if matches!(PHASH_ONLY.get(), PhashOnly::Wanted) {
        let (samples, w, h) = shell::heic::decode_grid(path)?;
        PHASH_ONLY.set(PhashOnly::Hashed(compute_dhash(&samples, 9, 8)));
        return Ok((Vec::new(), w, h));
    }
    shell::heic::decode(path)
}

/// Camera RAW: largest embedded JPEG preview (≥ 1024 px) with the container's orientation; None falls back to the full
/// decoders, then (on macOS) ImageIO, then a smaller preview.
pub(crate) fn decode_raw_preview(path: &std::path::Path, bytes: Option<&[u8]>) -> Option<(Vec<u8>, u32, u32)> {
    decode_raw_preview_at_least(path, bytes, RAW_PREVIEW_MIN_EDGE, JPEG_SCALED_DECODE_FLOOR_EDGE)
}

const RAW_PREVIEW_MIN_EDGE: u32 = 1024;
/// Working-memory reservation for a baseline RAW JPEG preview decoded only for its 72-pixel perceptual hash
/// (ranged preview JPEG + MCU strip buffer, no decoded frame).
const RAW_PREVIEW_PHASH_RESERVATION_BYTES: usize = 4 * 1024 * 1024;

/// Decode budget for a RAW whose embedded preview the scan will decode, sized from the preview's JPEG header like a JPEG
/// file's. `None` (not a RAW, no preview, or one too small to be used) keeps the whole-budget reservation, which made
/// every large RAW decode alone.
pub(crate) fn raw_preview_reservation_for(path: &std::path::Path, bytes: Option<&[u8]>) -> Option<usize> {
    raw_preview_reservation_with(path, bytes, false)
}

/// Like [`raw_preview_reservation_for`], reserving only hash-decode working memory when `phash_only` is true and the
/// preview is a baseline grey/RGB JPEG that `decode_jpeg_phash` decodes without allocating a frame.
pub(crate) fn raw_preview_reservation_with(path: &std::path::Path, bytes: Option<&[u8]>, phash_only: bool) -> Option<usize> {
    if !path.extension().and_then(|s| s.to_str()).is_some_and(super::raw_preview::is_raw_extension) {
        return None;
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let head;
        let header: std::borrow::Cow<'_, [u8]> = match bytes {
            Some(bytes) => std::borrow::Cow::Borrowed(super::raw_preview::largest_embedded_jpeg(bytes)?),
            None => {
                head = RawHead::read(path)?;
                super::raw_preview::largest_embedded_jpeg_header(&head.head, head.len, |offset, len| read_range(&head.file, offset, len))?
            }
        };
        let info = fileid_image::info(&header).ok()?;
        if info.width.max(info.height) < RAW_PREVIEW_MIN_EDGE {
            return None;
        }
        if phash_only
            && let Ok(jpeg) = fileid_jpeg::info(&header)
            && !jpeg.progressive
            && matches!(jpeg.components, 1 | 3)
            && u64::from(jpeg.width) * u64::from(jpeg.height) <= MAX_DECODED_PIXELS
        {
            return Some(RAW_PREVIEW_PHASH_RESERVATION_BYTES);
        }
        scaled_jpeg_reservation(&header).or_else(|| probe_image_decode_reservation_bytes(&header))
    }))
    .ok()
    .flatten()
}

/// Upright RGB of a RAW's largest embedded preview with long edge ≥ `min_edge`, DCT-scaled to no less than `scale_floor`; thumbnails accept smaller previews than the scan.
pub(crate) fn decode_raw_preview_at_least(
    path: &std::path::Path,
    bytes: Option<&[u8]>,
    min_edge: u32,
    scale_floor: u32,
) -> Option<(Vec<u8>, u32, u32)> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let head = if bytes.is_none() { RawHead::read(path) } else { None };
        let preview = head.as_ref().and_then(RawHead::preview);
        let whole;
        let (bytes, jpeg): (&[u8], &[u8]) = match (bytes, &head, &preview) {
            (Some(pre_read), _, _) => (pre_read, super::raw_preview::largest_embedded_jpeg(pre_read)?),
            (None, Some(head), Some(preview)) => (&head.head, preview),
            // Nothing found from the head (a CR3 preview box that runs past it): the whole file, as before.
            (None, _, _) => {
                whole = read_image_bytes(path).ok()?;
                (&whole, super::raw_preview::largest_embedded_jpeg(&whole)?)
            }
        };
        let info = fileid_image::info(jpeg).ok()?;
        let (w, h) = (info.width, info.height);
        if w.max(h) < min_edge {
            return None;
        }
        let orientation = raw_orientation(bytes, jpeg);
        if let Some(upright) = decode_jpeg_scaled_upright(jpeg, scale_floor, orientation) {
            return Some(upright);
        }
        if let Some(upright) = decode_jpeg_rgb(jpeg, fileid_jpeg::Scale::Full, orientation) {
            return Some(upright);
        }
        let img = fileid_image::decode_as(jpeg, fileid_image::Format::Jpeg, &fileid_image::Limits::default()).ok()?;
        let (w, h) = img.dimensions();
        apply_exif_orientation(img.into_rgb(), w, h, orientation).ok()
    }))
    .ok()
    .flatten()
}

/// The front of a RAW file, enough for its IFDs or boxes; the preview itself is read on its own, not with the whole file.
struct RawHead {
    file: std::fs::File,
    len: u64,
    head: Vec<u8>,
}

impl RawHead {
    /// Most RAWs keep every IFD in the first few KB; a walk that reaches past this reads the larger head.
    const FIRST_BYTES: u64 = 256 * 1024;
    const BYTES: u64 = 4 * 1024 * 1024;

    fn read(path: &std::path::Path) -> Option<Self> {
        let file = open_image_file(path).ok()?;
        let len = Len::len(&file).ok()?;
        if len > MAX_IMAGE_FILE_BYTES {
            return None;
        }
        let mut head = read_head(&file, Self::FIRST_BYTES).ok()?;
        if super::raw_preview::head_is_cut_short(&head, len) {
            extend_head(&file, &mut head, Self::BYTES).ok()?;
        }
        Some(Self { file, len, head })
    }

    fn preview(&self) -> Option<std::borrow::Cow<'_, [u8]>> {
        super::raw_preview::largest_embedded_jpeg_ranged(&self.head, self.len, |offset, len| read_range(&self.file, offset, len))
    }
}

fn read_range(file: &std::fs::File, offset: u64, len: usize) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    buf.try_reserve_exact(per_file_capacity(len.checked_next_power_of_two()?)).ok()?;
    buf.resize(len, 0);
    #[cfg(unix)]
    std::os::unix::fs::FileExt::read_exact_at(file, &mut buf, offset).ok()?;
    #[cfg(windows)]
    {
        let mut done = 0;
        while done < len {
            match std::os::windows::fs::FileExt::seek_read(file, &mut buf[done..], offset + done as u64) {
                Ok(0) | Err(_) => return None,
                Ok(n) => done += n,
            }
        }
    }
    Some(buf)
}

/// Conservative reservation for an image decoded from pre-read bytes: decoder output plus a possible RGB8 conversion. Only headers are read, so admission precedes allocation.
pub(crate) fn probe_image_decode_reservation_bytes(bytes: &[u8]) -> Option<usize> {
    let info = fileid_image::info(bytes).ok()?;
    let (w, h) = (info.width, info.height);
    let pixels = u64::from(w).checked_mul(u64::from(h))?;
    if pixels == 0 || pixels > MAX_DECODED_PIXELS {
        return None;
    }
    let final_rgb = pixels.checked_mul(3)?;
    usize::try_from(info.native_bytes().checked_add(final_rgb)?).ok()
}

/// Engine-heap peak per pixel of the OS HEIF fallbacks in `shell::heic`: WIC's BGRA buffer, its copy and the RGB
/// frame (4 + 4 + 3), or a converted PNG/BMP, its decoded image and the RGB frame; rounded up.
const HEIF_DECODE_BYTES_PER_PIXEL: u64 = 12;

/// Reservation for a HEIC/HEIF that `shell::heic` decodes, from the largest `ispe` in its `meta` box (thumbnails, grid
/// tiles and auxiliary images are never larger than the primary). Without it every HEIC took the whole budget and the
/// pool decoded one at a time. `None` (not HEIF, unparseable, over the pixel cap) keeps the whole-budget reservation.
pub(crate) fn heif_decode_reservation_for(path: &std::path::Path, bytes: Option<&[u8]>) -> Option<usize> {
    let is_heif = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("heic") || e.eq_ignore_ascii_case("heif"));
    if !is_heif {
        return None;
    }
    let head;
    let bytes = match bytes {
        Some(bytes) => bytes,
        None => {
            head = read_image_head(path).ok()?;
            &head
        }
    };
    let (w, h) = heif_largest_extent(bytes)?;
    let pixels = u64::from(w).checked_mul(u64::from(h))?;
    if pixels == 0 || pixels > MAX_DECODED_PIXELS {
        return None;
    }
    usize::try_from(pixels.checked_mul(HEIF_DECODE_BYTES_PER_PIXEL)?).ok()
}

/// Largest `ispe` (width, height) under `meta/iprp/ipco` of an ISO-BMFF file that starts with `ftyp`.
fn heif_largest_extent(bytes: &[u8]) -> Option<(u32, u32)> {
    fn boxes(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
        std::iter::from_fn(move || {
            let size = u32::from_be_bytes(data.get(0..4)?.try_into().ok()?);
            let kind: [u8; 4] = data.get(4..8)?.try_into().ok()?;
            let (header, size) = match size {
                0 => (8, data.len()),
                1 => (16, usize::try_from(u64::from_be_bytes(data.get(8..16)?.try_into().ok()?)).ok()?),
                size => (8, size as usize),
            };
            let body = data.get(header..size)?;
            data = &data[size..];
            Some((kind, body))
        })
    }
    fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
        boxes(data).find(|(k, _)| k == kind).map(|(_, body)| body)
    }
    if boxes(bytes).next()?.0 != *b"ftyp" {
        return None;
    }
    let meta = child(bytes, b"meta")?.get(4..)?;
    let ipco = child(child(meta, b"iprp")?, b"ipco")?;
    boxes(ipco)
        .filter(|(kind, _)| kind == b"ispe")
        .filter_map(|(_, body)| {
            let w = u32::from_be_bytes(body.get(4..8)?.try_into().ok()?);
            let h = u32::from_be_bytes(body.get(8..12)?.try_into().ok()?);
            Some((w, h))
        })
        .max_by_key(|&(w, h)| u64::from(w) * u64::from(h))
}

/// Budget charge for a sequential JPEG that `decode_jpeg_scaled_to` decodes at a DCT-reduced scale: component planes + interleaved RGB + orientation copy at scaled size. Mirrors its eligibility checks; `None` keeps the full-frame reservation.
pub(crate) fn scaled_jpeg_reservation(bytes: &[u8]) -> Option<usize> {
    if !jpeg_scaled_decode_enabled() || !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let floor = JPEG_SCALED_DECODE_FLOOR_EDGE;
    let info = fileid_jpeg::info(bytes).ok()?;
    if info.progressive || !matches!(info.components, 1 | 3) {
        return None;
    }
    let (pw, ph) = (info.width, info.height);
    if u64::from(pw) * u64::from(ph) > MAX_DECODED_PIXELS || pw.max(ph) < floor.saturating_mul(2) {
        return None;
    }
    let scale = jpeg_scale_for(pw, ph, floor);
    (scale.output_len(pw) as usize).checked_mul(scale.output_len(ph) as usize)?.checked_mul(9)
}

/// The DCT scale `decode_jpeg_scaled_to` picks: the smallest whose output still reaches `floor` on the long edge.
fn jpeg_scale_for(pw: u32, ph: u32, floor: u32) -> fileid_jpeg::Scale {
    let long = pw.max(ph);
    let req = |d: u32| ((u64::from(d) * u64::from(floor)) / u64::from(long)).clamp(1, u64::from(u16::MAX)) as u32;
    fileid_jpeg::Scale::for_request(pw, ph, req(pw), req(ph))
}

pub(crate) fn scaled_jpeg_reservation_for(path: &std::path::Path, bytes: Option<&[u8]>) -> Option<usize> {
    if let Some(bytes) = bytes {
        return scaled_jpeg_reservation(bytes);
    }
    if !jpeg_scaled_decode_enabled() {
        return None;
    }
    let bytes = read_image_head(path).ok()?;
    scaled_jpeg_reservation_of_head(&bytes)
}

/// `scaled_jpeg_reservation_for` over a head the caller already read with `read_image_head`.
pub(crate) fn scaled_jpeg_reservation_of_head(head: &[u8]) -> Option<usize> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scaled_jpeg_reservation(head))).ok().flatten()
}

pub(crate) fn jpeg_scaled_decode_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("FILEID_JPEG_SCALED_DECODE").map_or(true, |v| v.trim() != "0"))
}

/// A camera JPEG's MPF large preview, decoded in place of the full frame: full image ≥ a third larger than `floor`, tagged sRGB, upright, whole frame, long side ≥ two thirds of `floor`.
/// Native size up to a third above `floor`, DCT-scaled above. The caller applies the primary orientation; `None` keeps the existing paths. `FILEID_JPEG_MPF_PREVIEW=0` disables it.
#[cfg(test)]
pub(crate) fn decode_mpf_preview(bytes: &[u8], primary_w: u32, primary_h: u32, floor: u32) -> Option<(Vec<u8>, u32, u32)> {
    decode_mpf_preview_with(bytes, primary_w, primary_h, floor, None, None)
}

pub(crate) fn decode_mpf_preview_with(
    bytes: &[u8],
    primary_w: u32,
    primary_h: u32,
    floor: u32,
    srgb: Option<bool>,
    orientation: Option<fileid_image::Orientation>,
) -> Option<(Vec<u8>, u32, u32)> {
    if !mpf_preview_wanted(primary_w, primary_h, floor) || !srgb.unwrap_or_else(|| exif_is_srgb(bytes)) {
        return None;
    }
    decode_found_mpf_preview(super::mpf_preview::largest_preview(bytes)?, primary_w, primary_h, floor, orientation)
}

/// The rest of `decode_mpf_preview_with` once the preview is found and the primary has passed its size and colour
/// checks; the frame comes back turned by the primary's `orientation`.
fn decode_found_mpf_preview(
    preview: &[u8],
    primary_w: u32,
    primary_h: u32,
    floor: u32,
    orientation: Option<fileid_image::Orientation>,
) -> Option<(Vec<u8>, u32, u32)> {
    let cap = floor.saturating_mul(4) / 3;
    let info = fileid_image::info(preview).ok()?;
    let (w, h) = (info.width, info.height);
    if !super::mpf_preview::same_shape(w, h, primary_w, primary_h) || w.max(h) * 3 < floor * 2 {
        return None;
    }
    if exif_orientation(preview).is_some_and(|o| o != fileid_image::Orientation::NoTransforms) {
        return None;
    }
    let scaled = if w.max(h) < cap { None } else { decode_jpeg_scaled_upright(preview, floor, orientation) };
    let decoded = match scaled.or_else(|| decode_jpeg_rgb(preview, fileid_jpeg::Scale::Full, orientation)) {
        Some(decoded) => decoded,
        None => {
            let img = fileid_image::decode_as(preview, fileid_image::Format::Jpeg, &fileid_image::Limits::default()).ok()?;
            let (w, h) = img.dimensions();
            apply_exif_orientation(img.into_rgb(), w, h, orientation).ok()?
        }
    };
    STATS_MPF_PREVIEWS.fetch_add(1, Ordering::Relaxed);
    Some(decoded)
}

/// Whether a primary of this size may be decoded from its MPF preview: enabled, and larger than a third above `floor`.
fn mpf_preview_wanted(primary_w: u32, primary_h: u32, floor: u32) -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("FILEID_JPEG_MPF_PREVIEW").map_or(true, |v| v.trim() != "0"))
        && primary_w.max(primary_h) >= floor.saturating_mul(4) / 3
}

/// A large JPEG not read in advance, decoded from its MPF preview after reading only its headers and the preview.
/// `None` whenever that does not apply (headers past the first 256 KiB, no usable preview, not sRGB, ...): the caller
/// reads the whole file and decides as before.
fn decode_jpeg_mpf_preview_in_part(
    path: &std::path::Path,
    exif: Option<&PrimaryExif>,
) -> Option<crate::util::error::Result<(Vec<u8>, u32, u32)>> {
    const HEAD_BYTES: u64 = 256 * 1024;
    let file = open_image_file(path).ok()?;
    let len = Len::len(&file).ok()?;
    if len > MAX_IMAGE_FILE_BYTES {
        return None;
    }
    let head = read_head(&file, HEAD_BYTES).ok()?;
    if !jpeg_headers_within(&head) {
        return None;
    }
    let info = fileid_image::info(&head).ok()?;
    let (pw, ph) = (info.width, info.height);
    if info.format != fileid_image::Format::Jpeg || u64::from(pw) * u64::from(ph) > MAX_DECODED_PIXELS {
        return None;
    }
    let floor = JPEG_SCALED_DECODE_FLOOR_EDGE;
    let srgb = exif.map_or_else(|| exif_is_srgb(&head), |exif| exif.srgb);
    if !mpf_preview_wanted(pw, ph, floor) || !srgb {
        return None;
    }
    let (offset, size) = super::mpf_preview::largest_preview_range(&head, len)?;
    let preview = read_range(&file, offset as u64, size)?;
    if !preview.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let orientation = exif.map_or_else(|| exif_orientation(&head), |exif| exif.orientation);
    Some(Ok(decode_found_mpf_preview(&preview, pw, ph, floor, orientation)?))
}

/// Every JPEG segment up to and including the frame header lies inside `head`, so header reads agree with the whole file.
fn jpeg_headers_within(head: &[u8]) -> bool {
    if !head.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    let mut at = 2usize;
    while let Some(&[0xFF, marker, hi, lo]) = head.get(at..at + 4) {
        if marker == 0xFF {
            at += 1;
            continue;
        }
        let end = at + 2 + usize::from(u16::from_be_bytes([hi, lo]));
        if end > head.len() || marker == 0xDA || marker == 0xD9 {
            return false;
        }
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return true;
        }
        at = end;
    }
    false
}

/// EXIF ColorSpace == 1 (sRGB); false for Adobe RGB, uncalibrated files or no EXIF, whose preview colour may not match.
pub(crate) fn exif_is_srgb(bytes: &[u8]) -> bool {
    let Ok(exif) = fileid_meta::exif::read(bytes) else {
        return false;
    };
    exif.get(Tag::COLOR_SPACE).and_then(|value| value.get_uint(0)) == Some(1)
}

/// Minimum long edge when DCT-scaling a JPEG. Detection, tagging and CLIP downsample far below it; only SFace's 112² crops read decode resolution, and 2048 px keeps faces wider than ~5 % of the frame at full crop fidelity (corpus-validated: identical RAM++ tags and face counts, embedding cosine ≥ 0.99).
const JPEG_SCALED_DECODE_FLOOR_EDGE: u32 = 2048;

/// DCT-scaled decode for oversized JPEGs; None means use the full decoder (small images, CMYK, any error).
pub(crate) fn decode_jpeg_scaled(bytes: &[u8], orientation: Option<fileid_image::Orientation>) -> Option<(Vec<u8>, u32, u32)> {
    decode_jpeg_scaled_upright(bytes, JPEG_SCALED_DECODE_FLOOR_EDGE, orientation)
}

#[cfg(any(not(windows), test))]
pub(crate) fn decode_jpeg_scaled_to(bytes: &[u8], floor: u32) -> Option<(Vec<u8>, u32, u32)> {
    decode_jpeg_scaled_upright(bytes, floor, None)
}

/// `decode_jpeg_scaled_to`, turned by `orientation` while it decodes.
fn decode_jpeg_scaled_upright(bytes: &[u8], floor: u32, orientation: Option<fileid_image::Orientation>) -> Option<(Vec<u8>, u32, u32)> {
    let floor = floor.max(1);
    // FILEID_JPEG_SCALED_DECODE=0 restores full-resolution decode (also the A/B control).
    if !jpeg_scaled_decode_enabled() {
        return None;
    }
    let info = fileid_jpeg::info(bytes).ok()?;
    let (pw, ph) = (info.width, info.height);
    let pixels = u64::from(pw) * u64::from(ph);
    // Progressive JPEGs keep full-resolution coefficients whatever the DCT scale, so the header size, not the output size, bounds the allocation.
    if pixels > MAX_STREAM_SOURCE_PIXELS || (pixels > MAX_DECODED_PIXELS && info.progressive) {
        return None;
    }
    // DCT scales are powers of two; below 2x the floor even 1/2 would land under it, so only genuinely oversized frames take this path.
    if pw.max(ph) < floor.saturating_mul(2) {
        return None;
    }
    let scale = jpeg_scale_for(pw, ph, floor);
    if u64::from(scale.output_len(pw)) * u64::from(scale.output_len(ph)) > MAX_DECODED_PIXELS {
        return None;
    }
    decode_jpeg_rgb_with_max_pixels(bytes, scale, orientation, MAX_STREAM_SOURCE_PIXELS)
}

/// Upright RGB8 of a grey or colour JPEG at `scale`; None for CMYK, anything over the pixel cap, or any decode error.
/// The decoder writes each pixel to its turned place, so a turned photo never needs a second frame.
/// Inside `decode_image_phash_with` it returns an empty frame of the same size and leaves the frame's perceptual hash.
fn decode_jpeg_rgb(bytes: &[u8], scale: fileid_jpeg::Scale, orientation: Option<fileid_image::Orientation>) -> Option<(Vec<u8>, u32, u32)> {
    decode_jpeg_rgb_with_max_pixels(bytes, scale, orientation, MAX_DECODED_PIXELS)
}

fn decode_jpeg_rgb_with_max_pixels(
    bytes: &[u8],
    scale: fileid_jpeg::Scale,
    orientation: Option<fileid_image::Orientation>,
    max_pixels: u64,
) -> Option<(Vec<u8>, u32, u32)> {
    let limits = fileid_jpeg::Limits {
        max_pixels,
        max_output_bytes: (MAX_DECODED_PIXELS * 3) as usize,
        max_coefficient_bytes: (MAX_DECODED_PIXELS * 3) as usize,
    };
    if matches!(PHASH_ONLY.get(), PhashOnly::Wanted) {
        let (phash, w, h) = decode_jpeg_phash(bytes, scale, &limits, jpeg_orientation(orientation))?;
        PHASH_ONLY.set(PhashOnly::Hashed(phash));
        return Some((Vec::new(), w, h));
    }
    let image = fileid_jpeg::decode_oriented(bytes, scale, &limits, jpeg_orientation(orientation)).ok()?;
    let (w, h) = (image.width, image.height);
    let rgb = match image.format {
        fileid_jpeg::PixelFormat::Rgb8 => image.pixels,
        fileid_jpeg::PixelFormat::Gray8 => {
            let mut rgb = Vec::with_capacity(per_file_capacity(image.pixels.len() * 3));
            for l in image.pixels {
                rgb.extend_from_slice(&[l, l, l]);
            }
            rgb
        }
        fileid_jpeg::PixelFormat::Cmyk8 => return None,
    };
    Some((rgb, w, h))
}

#[derive(Clone, Copy)]
enum PhashOnly {
    Off,
    Wanted,
    Hashed(i64),
}

thread_local! {
    static PHASH_ONLY: std::cell::Cell<PhashOnly> = const { std::cell::Cell::new(PhashOnly::Off) };
}

/// `decode_image_sync_with` for a scan whose only use of the frame is its perceptual hash and size. A JPEG that
/// `fileid_jpeg` decodes (whole file, MPF or RAW preview, any scale), PNG, BMP, TIFF, GIF, WebP (in any orientation)
/// and, on macOS, a HEIC come back as an empty frame with the hash `compute_dhash` would give their frame: only the
/// 72 pixels the hash reads are kept, and no full frame is allocated. Every other decoder returns its frame and no hash.
pub(crate) fn decode_image_phash_with(
    path: &std::path::Path,
    bytes: Option<&[u8]>,
    exif: Option<&PrimaryExif>,
) -> (crate::util::error::Result<(Vec<u8>, u32, u32)>, Option<i64>) {
    struct Off;
    impl Drop for Off {
        fn drop(&mut self) {
            PHASH_ONLY.set(PhashOnly::Off);
        }
    }
    let _off = Off;
    PHASH_ONLY.set(PhashOnly::Wanted);
    let decoded = decode_image_sync_with(path, bytes, exif);
    match PHASH_ONLY.replace(PhashOnly::Off) {
        PhashOnly::Hashed(phash) if decoded.as_ref().is_ok_and(|(rgb, _, _)| rgb.is_empty()) => (decoded, Some(phash)),
        _ => (decoded, None),
    }
}

/// The perceptual hash and size of `decode_jpeg_rgb`'s frame, from the pixels `compute_dhash` samples.
fn decode_jpeg_phash(
    bytes: &[u8],
    scale: fileid_jpeg::Scale,
    limits: &fileid_jpeg::Limits,
    orientation: fileid_jpeg::Orientation,
) -> Option<(i64, u32, u32)> {
    let info = fileid_jpeg::info(bytes).ok()?;
    let (mut w, mut h) = (scale.output_len(info.width), scale.output_len(info.height));
    if orientation.swaps_axes() {
        (w, h) = (h, w);
    }
    if w == 0 || h == 0 {
        return None;
    }
    let (xs, ys) = dhash_grid(w as usize, h as usize);
    let (xs, ys) = (xs.map(|x| x as u32), ys.map(|y| y as u32));
    let samples = fileid_jpeg::decode_samples(bytes, scale, limits, orientation, &xs, &ys).ok()?;
    let rgb: Vec<u8> = match samples.format {
        fileid_jpeg::PixelFormat::Rgb8 => samples.pixels,
        fileid_jpeg::PixelFormat::Gray8 => samples.pixels.iter().flat_map(|&l| [l, l, l]).collect(),
        fileid_jpeg::PixelFormat::Cmyk8 => return None,
    };
    (samples.width == w && samples.height == h).then(|| (compute_dhash(&rgb, 9, 8), w, h))
}

fn jpeg_orientation(orientation: Option<fileid_image::Orientation>) -> fileid_jpeg::Orientation {
    use fileid_image::Orientation as From;
    use fileid_jpeg::Orientation as To;
    match orientation {
        None | Some(From::NoTransforms) => To::Upright,
        Some(From::FlipHorizontal) => To::FlipHorizontal,
        Some(From::Rotate180) => To::Rotate180,
        Some(From::FlipVertical) => To::FlipVertical,
        Some(From::Rotate90FlipH) => To::Rotate90FlipH,
        Some(From::Rotate90) => To::Rotate90,
        Some(From::Rotate270FlipH) => To::Rotate270FlipH,
        Some(From::Rotate270) => To::Rotate270,
    }
}

fn jpeg_native_decode_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("FILEID_JPEG_NATIVE_DECODE").map_or(true, |v| v.trim() != "0"))
}

fn oriented_sample_grid(
    pw: u32,
    ph: u32,
    oxs: &[usize],
    oys: &[usize],
    orientation: Option<fileid_image::Orientation>,
) -> (Vec<usize>, Vec<usize>) {
    use fileid_image::Orientation;
    let (w, h) = (pw as usize, ph as usize);
    match orientation.unwrap_or(Orientation::NoTransforms) {
        Orientation::NoTransforms => (oxs.to_vec(), oys.to_vec()),
        Orientation::FlipHorizontal => (oxs.iter().map(|&ox| w - 1 - ox).collect(), oys.to_vec()),
        Orientation::FlipVertical => (oxs.to_vec(), oys.iter().map(|&oy| h - 1 - oy).collect()),
        Orientation::Rotate180 => (
            oxs.iter().map(|&ox| w - 1 - ox).collect(),
            oys.iter().map(|&oy| h - 1 - oy).collect(),
        ),
        Orientation::Rotate90 => (oys.to_vec(), oxs.iter().map(|&ox| h - 1 - ox).collect()),
        Orientation::Rotate270 => (oys.iter().map(|&oy| w - 1 - oy).collect(), oxs.to_vec()),
        Orientation::Rotate90FlipH => (oys.to_vec(), oxs.to_vec()),
        Orientation::Rotate270FlipH => (
            oys.iter().map(|&oy| w - 1 - oy).collect(),
            oxs.iter().map(|&ox| h - 1 - ox).collect(),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_oriented_samples(
    bytes: &[u8],
    format: fileid_image::Format,
    pw: u32,
    ph: u32,
    oxs: &[usize],
    oys: &[usize],
    orientation: Option<fileid_image::Orientation>,
    limits: &fileid_image::Limits,
) -> fileid_image::Result<fileid_image::Image> {
    let (src_cols, src_rows) = oriented_sample_grid(pw, ph, oxs, oys, orientation);
    let sampled = fileid_image::decode_samples_as(bytes, format, limits, &src_cols, &src_rows)?;
    Ok(if orientation.is_some_and(fileid_image::Orientation::swaps_axes) {
        sampled.oriented(fileid_image::Orientation::Rotate90FlipH)
    } else {
        sampled
    })
}

pub(crate) fn decode_image_sync_imagecrate(
    path: &std::path::Path,
    bytes: Option<&[u8]>,
    exif: Option<&PrimaryExif>,
) -> crate::util::error::Result<(Vec<u8>, u32, u32)> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> crate::util::error::Result<(Vec<u8>, u32, u32)> {
        let owned;
        let bytes: &[u8] = if let Some(pre_read) = bytes {
            pre_read
        } else {
            if let Some(decoded) = decode_jpeg_mpf_preview_in_part(path, exif) {
                return decoded;
            }
            owned = read_image_bytes(path).map_err(|e| format_err!("read: {e}"))?;
            &owned
        };

        let info = fileid_image::info(bytes).map_err(|e| format_err!("dimensions: {e}"))?;
        let (pw, ph) = (info.width, info.height);
        let pixels = pw as u64 * ph as u64;
        if pixels == 0 || pixels > MAX_STREAM_SOURCE_PIXELS {
            bail!(
                "image dimensions {}×{} ({} pixels) exceed cap of {} — refusing to decode",
                pw, ph, pixels, MAX_STREAM_SOURCE_PIXELS
            );
        }
        let oversized = pixels > MAX_DECODED_PIXELS;
        // Oversized JPEGs decode at a DCT-reduced scale (full decode is memory-bandwidth-bound; every vision consumer downsamples far below the floor); any failure falls through to the full decoder when <= MAX_DECODED_PIXELS.
        // Orientation is read once from the same bytes both paths use; neither fileid-image nor the scaled path applies it automatically.
        let orientation = exif.map_or_else(|| exif_orientation(bytes), |exif| exif.orientation);
        if info.format == fileid_image::Format::Jpeg {
            let srgb = exif.map(|exif| exif.srgb);
            if !oversized
                && let Some(upright) = decode_mpf_preview_with(bytes, pw, ph, JPEG_SCALED_DECODE_FLOOR_EDGE, srgb, orientation)
            {
                return Ok(upright);
            }
            if let Some(upright) = decode_jpeg_scaled(bytes, orientation) {
                return Ok(upright);
            }
            if oversized {
                if matches!(PHASH_ONLY.get(), PhashOnly::Wanted)
                    && let Some(upright) = decode_jpeg_rgb_with_max_pixels(
                        bytes,
                        fileid_jpeg::Scale::Eighth,
                        orientation,
                        MAX_STREAM_SOURCE_PIXELS,
                    )
                {
                    return Ok(upright);
                }
                bail!(
                    "image dimensions {}×{} ({} pixels) exceed cap of {} — refusing to decode",
                    pw, ph, pixels, MAX_DECODED_PIXELS
                );
            }
            if jpeg_native_decode_enabled()
                && let Some(upright) = decode_jpeg_rgb(bytes, fileid_jpeg::Scale::Full, orientation)
            {
                return Ok(upright);
            }
        }
        let (ow, oh) = if orientation.is_some_and(fileid_image::Orientation::swaps_axes) {
            (ph, pw)
        } else {
            (pw, ph)
        };
        let limits = fileid_image::Limits {
            max_pixels: if oversized { MAX_STREAM_SOURCE_PIXELS } else { MAX_DECODED_PIXELS },
            max_alloc: if oversized { 128 * 1024 * 1024 } else { fileid_image::Limits::default().max_alloc },
            ..fileid_image::Limits::default()
        };
        // PNG, BMP, TIFF, GIF, and WebP in hash-only mode sample only the 72 pixels the perceptual hash reads.
        if matches!(PHASH_ONLY.get(), PhashOnly::Wanted)
            && matches!(
                info.format,
                fileid_image::Format::Png
                    | fileid_image::Format::Bmp
                    | fileid_image::Format::Tiff
                    | fileid_image::Format::Gif
                    | fileid_image::Format::WebP
            )
        {
            let (oxs, oys) = dhash_grid(ow as usize, oh as usize);
            match decode_oriented_samples(bytes, info.format, pw, ph, &oxs, &oys, orientation, &limits) {
                Ok(samples) => {
                    let rgb = samples.into_rgb();
                    PHASH_ONLY.set(PhashOnly::Hashed(compute_dhash(&rgb, 9, 8)));
                    return Ok((Vec::new(), ow, oh));
                }
                Err(e) if oversized => return Err(format_err!("decode: {e}")),
                Err(_) => {}
            }
        }
        if oversized {
            let (tw, th) = fileid_image::fit_dimensions(ow, oh, OVERSIZED_PREVIEW_MAX_EDGE, OVERSIZED_PREVIEW_MAX_EDGE);
            let oxs: Vec<usize> = (0..tw as usize)
                .map(|dx| (((dx as f64 + 0.5) * (ow as f64 / tw as f64)) as usize).min(ow as usize - 1))
                .collect();
            let oys: Vec<usize> = (0..th as usize)
                .map(|dy| (((dy as f64 + 0.5) * (oh as f64 / th as f64)) as usize).min(oh as usize - 1))
                .collect();
            let img = decode_oriented_samples(bytes, info.format, pw, ph, &oxs, &oys, orientation, &limits)
                .map_err(|e| format_err!("decode: {e}"))?;
            return Ok((img.into_rgb(), tw, th));
        }
        let img = fileid_image::decode(bytes, &limits).map_err(|e| format_err!("decode: {e}"))?;
        let (w, h) = img.dimensions();
        apply_exif_orientation(img.into_rgb(), w, h, orientation)
    }));
    match result {
        Ok(r) => r,
        Err(panic_payload) => {
            let msg = if let Some(s) = panic_payload.downcast_ref::<&'static str>() {
                (*s).to_string()
            } else if let Some(s) = panic_payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            bail!("image decoder panicked (adversarial input?): {msg}");
        }
    }
}


pub(crate) fn decode_video_keyframe_sync(path: &std::path::Path) -> crate::util::error::Result<(Vec<u8>, u32, u32)> {
    let frame = shell::video::keyframe_25pct(path)?;
    Ok((frame.rgb, frame.width, frame.height))
}

/// Hard cap on full-frame image dimensions: a 100 KB JPEG can decode to 4 GB, so reject full-frame decodes above this. 50 MP ≈ 150 MB RGB8.
pub(crate) const MAX_DECODED_PIXELS: u64 = 50_000_000;
/// Streaming/downsampled ceiling for oversized (>50 MP) images, matching the macOS HEIC panorama cap.
pub(crate) const MAX_STREAM_SOURCE_PIXELS: u64 = 128_000_000;
/// Long-edge bound when stream-downsampling an oversized (50-128 MP) image for preview/ML consumers.
const OVERSIZED_PREVIEW_MAX_EDGE: u32 = 4096;

/// EXIF orientation (IFD0 tag 0x0112) or `None`. Camera JPEGs are stored in sensor order with a tag; macOS honours it but the raw decoder and the DCT-scaled path do not, which would feed every consumer (phash, CLIP, RAM++, faces) sideways frames and cost face recall on portraits.
pub(crate) fn exif_orientation(bytes: &[u8]) -> Option<fileid_image::Orientation> {
    let exif = fileid_meta::exif::read(bytes).ok()?;
    let raw = exif.get(Tag::ORIENTATION)?.get_uint(0)?;
    fileid_image::Orientation::from_exif(u8::try_from(raw).ok()?)
}

/// A RAW's orientation: the container's IFD0 tag (ORF, RW2, CR3 need the RAW-aware reader), then generic EXIF, then the preview's own EXIF (the only record Fujifilm RAF keeps).
pub(crate) fn raw_orientation(container: &[u8], jpeg: &[u8]) -> Option<fileid_image::Orientation> {
    super::raw_preview::orientation(container)
        .and_then(|v| fileid_image::Orientation::from_exif(u8::try_from(v).ok()?))
        .or_else(|| exif_orientation(container))
        .or_else(|| exif_orientation(jpeg))
}

/// Rotates/flips a decoded RGB frame upright; a missing tag or the identity orientation returns the buffer untouched.
pub(crate) fn apply_exif_orientation(
    buf: Vec<u8>,
    w: u32,
    h: u32,
    orientation: Option<fileid_image::Orientation>,
) -> crate::util::error::Result<(Vec<u8>, u32, u32)> {
    let Some(orientation) = orientation else {
        return Ok((buf, w, h));
    };
    if orientation == fileid_image::Orientation::NoTransforms {
        return Ok((buf, w, h));
    }
    let img = fileid_image::Image::from_raw(w, h, fileid_image::Layout::Rgb, buf)
        .ok_or_else(|| format_err!("orientation: {w}x{h} does not match the decoded buffer"))?;
    let oriented = img.oriented(orientation);
    let (ow, oh) = (oriented.width(), oriented.height());
    Ok((oriented.into_data(), ow, oh))
}

/// Camera model, latitude, longitude and capture time (Unix seconds).
pub(crate) type ExifFields = (Option<String>, Option<f64>, Option<f64>, Option<f64>);

pub(crate) fn parse_exif_fields(bytes: &[u8]) -> Option<ExifFields> {
    read_primary_exif(bytes).fields
}

pub(crate) struct PrimaryExif {
    pub(crate) fields: Option<ExifFields>,
    pub(crate) orientation: Option<fileid_image::Orientation>,
    pub(crate) srgb: bool,
}

pub(crate) fn read_primary_exif(bytes: &[u8]) -> PrimaryExif {
    match fileid_meta::exif::read(bytes) {
        Ok(exif) => PrimaryExif {
            fields: Some(exif_fields(|tag| exif.get(tag))),
            orientation: exif
                .get(Tag::ORIENTATION)
                .and_then(|value| value.get_uint(0))
                .and_then(|raw| fileid_image::Orientation::from_exif(u8::try_from(raw).ok()?)),
            srgb: exif.get(Tag::COLOR_SPACE).and_then(|value| value.get_uint(0)) == Some(1),
        },
        Err(_) => PrimaryExif { fields: raw_exif_fields(bytes), orientation: None, srgb: false },
    }
}

/// Camera RAWs the generic reader rejects (ORF, RW2, CR3, RAF), read as ImageIO does: the container's EXIF first, gaps filled from the preview's.
pub(crate) fn raw_exif_fields(bytes: &[u8]) -> Option<ExifFields> {
    use super::raw_preview::RawExif;
    fn read(block: &[u8]) -> Option<fileid_meta::exif::Exif<'_>> {
        fileid_meta::exif::read_tiff_lenient(block).ok()
    }
    let container = match super::raw_preview::exif_blocks(bytes) {
        Some(RawExif::Tiff(tiff)) => read(&tiff).map(|exif| exif_fields(|tag| exif.get(tag))),
        Some(RawExif::Cr3 { ifd0, exif, gps }) => {
            let [ifd0, exif, gps] = [ifd0, exif, gps].map(|block| block.and_then(read));
            Some(exif_fields(|tag| {
                let block = match tag.context {
                    ExifContext::Exif => exif.as_ref(),
                    ExifContext::Gps => gps.as_ref(),
                    _ => ifd0.as_ref(),
                }?;
                block.get(Tag::new(ExifContext::Tiff, tag.number))
            }))
        }
        None => None,
    };
    let preview = super::raw_preview::embedded_jpeg_head(bytes)
        .and_then(|jpeg| fileid_meta::exif::read(jpeg).ok())
        .map(|exif| exif_fields(|tag| exif.get(tag)));
    match (container, preview) {
        (Some((model, lat, lon, captured)), Some((p_model, p_lat, p_lon, p_captured))) => {
            let (lat, lon) = if lat.is_some() && lon.is_some() { (lat, lon) } else { (p_lat, p_lon) };
            Some((model.or(p_model), lat, lon, captured.or(p_captured)))
        }
        (container, preview) => container.or(preview),
    }
}

pub(crate) fn exif_fields(field: impl Fn(Tag) -> Option<Value>) -> ExifFields {
    let camera_model = field(Tag::MODEL)
        .map(|value| value.to_string().trim_matches('"').to_string())
        .filter(|s| !s.is_empty());
    // A zero denominator or a junk value would store NaN/inf or an impossible place.
    let lat = read_gps_coord(&field, Tag::GPS_LATITUDE, Tag::GPS_LATITUDE_REF)
        .filter(|v| v.is_finite() && v.abs() <= 90.0);
    let lon = read_gps_coord(&field, Tag::GPS_LONGITUDE, Tag::GPS_LONGITUDE_REF)
        .filter(|v| v.is_finite() && v.abs() <= 180.0);
    let captured = [Tag::DATE_TIME_ORIGINAL, Tag::DATE_TIME_DIGITIZED]
        .into_iter()
        .find_map(|tag| exif_capture_unix(&field, tag));
    (camera_model, lat, lon, captured)
}

/// EXIF wall-clock time with its OffsetTime* companion when present, else read
/// in the machine's zone (what the camera clock meant). Out-of-range or
/// placeholder ("0000:00:00 …") values yield None.
pub(crate) fn exif_capture_unix(field: &impl Fn(Tag) -> Option<Value>, tag: Tag) -> Option<f64> {
    let ascii = |tag: Tag| match field(tag)? {
        Value::Ascii(parts) => parts.first().map(|p| String::from_utf8_lossy(p).into_owned()),
        _ => None,
    };
    let text = ascii(tag)?;
    let (offset_tag, subsec_tag) = if tag == Tag::DATE_TIME_ORIGINAL {
        (Tag::OFFSET_TIME_ORIGINAL, Tag::SUB_SEC_TIME_ORIGINAL)
    } else {
        (Tag::OFFSET_TIME_DIGITIZED, Tag::SUB_SEC_TIME_DIGITIZED)
    };
    let seconds = exif_datetime_to_unix(&text, ascii(offset_tag).as_deref(), civil_time::Timestamp::now().unix_seconds() as f64)?;
    Some(seconds + ascii(subsec_tag).as_deref().map_or(0.0, exif_subsec_fraction))
}

/// SubSecTime* digits as a fraction of a second ("5" → 0.5, "123" → 0.123), so
/// burst frames shot within one second keep their order. Non-digits end it.
pub(crate) fn exif_subsec_fraction(text: &str) -> f64 {
    let digits: String = text.trim().chars().take_while(char::is_ascii_digit).take(9).collect();
    if digits.is_empty() {
        return 0.0;
    }
    digits.parse::<f64>().map_or(0.0, |value| value / 10f64.powi(digits.len() as i32))
}

pub(crate) fn exif_datetime_to_unix(text: &str, offset: Option<&str>, now_unix: f64) -> Option<f64> {
    exif_datetime_in(text, offset, now_unix, &civil_time::Local)
}

/// A wall time that occurs twice when
/// clocks fall back reads as the later (standard-time) instant, and one that
/// never occurs when they spring forward is rejected.
pub(crate) fn exif_datetime_in(text: &str, offset: Option<&str>, now_unix: f64, zone: &impl civil_time::Zone) -> Option<f64> {
    let wall = civil_time::DateTime::parse_exif(text.trim().trim_end_matches('\0'))?;
    let unix = match offset.and_then(exif_offset) {
        Some(fixed) => civil_time::unix_from_wall(&fixed, wall).single()?,
        None => civil_time::unix_from_wall(zone, wall).latest()?,
    } as f64;
    // Before 1990 is almost always a reset camera clock; the future is a wrong one.
    (unix >= 631_152_000.0 && unix <= now_unix + 86_400.0).then_some(unix)
}

/// `±HH:MM`, the only OffsetTime* form accepted.
pub(crate) fn exif_offset(text: &str) -> Option<civil_time::FixedOffset> {
    let text = text.trim();
    let sign = match text.as_bytes() {
        [b'+', _, _, _, _, _] => 1,
        [b'-', _, _, _, _, _] => -1,
        _ => return None,
    };
    let hours: i32 = text.get(1..3)?.parse().ok()?;
    let minutes: i32 = text.get(4..6)?.parse().ok()?;
    civil_time::FixedOffset::east(sign * (hours * 3_600 + minutes * 60))
}

/// EXIF for an image too large to read fully: the APP1/TIFF IFD chain sits at the front, so a bounded 4 MB head read recovers camera/GPS.
const EXIF_HEAD_BYTES: u64 = 4 * 1024 * 1024;
const EXIF_FIRST_BYTES: u64 = 256 * 1024;

/// EXIF capture time read from the front of the file only. JPEG, PNG, CR3,
/// RAF and the TIFF RAWs keep it in the first 256 KiB; HEIF/AVIF and TIFF
/// containers can place it later, so they get the full head window.
pub(crate) fn capture_time_from_head(path: &std::path::Path) -> Option<f64> {
    const FIRST: u64 = 256 * 1024;
    let file = open_image_file(path).ok()?;
    let mut head = read_head(&file, FIRST).ok()?;
    if let Some(captured) = parse_exif_fields(&head).and_then(|fields| fields.3) {
        return Some(captured);
    }
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    let deep = matches!(ext.as_str(), "heic" | "heif" | "avif" | "tif" | "tiff") || super::raw_preview::is_raw_extension(&ext);
    if !deep || (head.len() as u64) < FIRST {
        return None;
    }
    extend_head(&file, &mut head, EXIF_HEAD_BYTES).ok()?;
    parse_exif_fields(&head)?.3
}

/// A video's container creation time shaped like an image's EXIF result, so both scan paths carry it the same way.
pub(crate) fn video_capture_fields(path: &std::path::Path) -> Option<ExifFields> {
    crate::util::video_creation_date::container_creation_unix(path).map(|captured| (None, None, None, Some(captured)))
}

#[cfg(test)]
pub(crate) fn exif_from_head(path: &std::path::Path) -> Option<ExifFields> {
    Some(exif_of_head(&read_image_head(path).ok()?))
}

/// EXIF fields of a head read with `read_image_head` (the same 4 MiB window); `(None, None, None, None)` when it has none.
pub(crate) fn exif_of_head(head: &[u8]) -> ExifFields {
    parse_exif_fields(head).unwrap_or((None, None, None, None))
}

pub(crate) fn read_gps_coord(field: &impl Fn(Tag) -> Option<Value>, value_tag: Tag, ref_tag: Tag) -> Option<f64> {
    let value = field(value_tag)?;
    let reference = field(ref_tag)?;

    let dms = match &value {
        Value::Rational(r) if r.len() >= 3 => [
            r[0].to_f64(),
            r[1].to_f64(),
            r[2].to_f64(),
        ],
        _ => return None,
    };
    let mut decimal = dms[0] + dms[1] / 60.0 + dms[2] / 3600.0;

    let hemisphere = match &reference {
        Value::Ascii(parts) => parts.first().and_then(|part| part.first()).copied(),
        _ => None,
    };
    if matches!(hemisphere, Some(b'S' | b'W')) {
        decimal = -decimal;
    }
    Some(decimal)
}

pub(crate) fn crop_and_resize_face(
    rgb: &[u8],
    img_w: u32,
    img_h: u32,
    bbox: &[f32; 4],
) -> Option<Vec<u8>> {
    let pad_w = bbox[2] * FACE_CROP_PAD;
    let pad_h = bbox[3] * FACE_CROP_PAD;
    let x1 = (bbox[0] - pad_w).max(0.0).round() as i32;
    let y1 = (bbox[1] - pad_h).max(0.0).round() as i32;
    let x2 = (bbox[0] + bbox[2] + pad_w).min(img_w as f32).round() as i32;
    let y2 = (bbox[1] + bbox[3] + pad_h).min(img_h as f32).round() as i32;

    let crop_w = (x2 - x1).max(1) as usize;
    let crop_h = (y2 - y1).max(1) as usize;
    if crop_w < 16 || crop_h < 16 {
        return None;
    }

    let mut crop = vec![0u8; crop_w * crop_h * 3];
    for cy in 0..crop_h {
        let sy = (y1 as usize) + cy;
        if sy >= img_h as usize { continue; }
        for cx in 0..crop_w {
            let sx = (x1 as usize) + cx;
            if sx >= img_w as usize { continue; }
            let s = (sy * img_w as usize + sx) * 3;
            let d = (cy * crop_w + cx) * 3;
            crop[d] = rgb[s];
            crop[d + 1] = rgb[s + 1];
            crop[d + 2] = rgb[s + 2];
        }
    }

    Some(resize_rgb_nearest(&crop, crop_w, crop_h, 112, 112))
}

/// Nearest-neighbor resize: fine for the dHash (9×8) and the 112px face crop, NOT for CLIP, where one-step decimation of a multi-megapixel source aliases and shifts the embedding; use [`resize_rgb_quality`].
pub fn resize_rgb_nearest(
    rgb: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; dst_w * dst_h * 3];
    if src_w == 0 || src_h == 0 {
        return out;
    }
    let sx_step = src_w as f32 / dst_w as f32;
    let sy_step = src_h as f32 / dst_h as f32;
    for dy in 0..dst_h {
        let sy = ((dy as f32 + 0.5) * sy_step) as usize;
        let sy = sy.min(src_h - 1);
        for dx in 0..dst_w {
            let sx = ((dx as f32 + 0.5) * sx_step) as usize;
            let sx = sx.min(src_w - 1);
            let s = (sy * src_w + sx) * 3;
            let d = (dy * dst_w + dx) * 3;
            out[d] = rgb[s];
            out[d + 1] = rgb[s + 1];
            out[d + 2] = rgb[s + 2];
        }
    }
    out
}

/// Bilinear resize for the CLIP 224×224 input. One-step nearest decimation aliases and diverges from the macOS reference (`.high` after a 512px pre-shrink); Triangle closely matches it and is the filter RAM++ preprocessing already trusts. Falls back to nearest if the buffer can't form an image.
pub fn resize_rgb_quality(
    rgb: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Vec<u8> {
    if dst_w == 0 || dst_h == 0 {
        return resize_rgb_nearest(rgb, src_w, src_h, dst_w, dst_h);
    }
    let quality = fileid_image::resize_pixels(
        rgb,
        src_w as u32,
        src_h as u32,
        fileid_image::Layout::Rgb,
        dst_w as u32,
        dst_h as u32,
        fileid_image::Filter::Triangle,
    );
    quality.unwrap_or_else(|| resize_rgb_nearest(rgb, src_w, src_h, dst_w, dst_h))
}

pub fn compute_dhash_for_path(path: &std::path::Path) -> crate::util::error::Result<i64> {
    let (width, height) = fileid_image::dimensions(path)?;
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    ensure!(
        pixels > 0 && pixels <= MAX_DECODED_PIXELS,
        "image dimensions exceed the perceptual-hash safety cap"
    );
    let limits = fileid_image::Limits {
        max_pixels: MAX_DECODED_PIXELS,
        ..fileid_image::Limits::default()
    };
    let bytes = read_image_bytes(path)?;
    let (columns, rows) = dhash_grid(width as usize, height as usize);
    if let Ok(samples) = fileid_image::decode_samples(&bytes, &limits, &columns, &rows) {
        return Ok(compute_dhash(&samples.into_rgb(), 9, 8));
    }
    let image = fileid_image::decode(&bytes, &limits)?.into_rgb();
    Ok(compute_dhash(
        &image,
        width as usize,
        height as usize,
    ))
}

/// The columns and rows `compute_dhash` reads: the pixels `resize_rgb_nearest(rgb, width, height, 9, 8)` keeps. On a
/// 9×8 image they are every pixel, so the hash of those pixels alone is the frame's.
#[inline(never)]
pub(crate) fn dhash_grid(width: usize, height: usize) -> ([usize; 9], [usize; 8]) {
    let column = |dx: usize| (((dx as f32 + 0.5) * (width as f32 / 9.0)) as usize).min(width - 1);
    let row = |dy: usize| (((dy as f32 + 0.5) * (height as f32 / 8.0)) as usize).min(height - 1);
    (std::array::from_fn(column), std::array::from_fn(row))
}

/// Difference hash: 9×8 grayscale → 64 bits, one per horizontal-adjacent comparison.
pub fn compute_dhash(rgb: &[u8], width: usize, height: usize) -> i64 {
    if width == 0 || height == 0 || rgb.len() < width * height * 3 {
        return 0;
    }
    let (columns, rows) = dhash_grid(width, height);
    let mut bits: u64 = 0;
    for (y, &sy) in rows.iter().enumerate() {
        let row = &rgb[sy * width * 3..];
        let luma: [u8; 9] = std::array::from_fn(|x| grayscale(row, 0, columns[x], 0));
        for x in 0..8 {
            if luma[x] > luma[x + 1] {
                bits |= 1u64 << (y * 8 + x);
            }
        }
    }
    bits as i64
}

pub(crate) fn grayscale(rgb: &[u8], stride: usize, x: usize, y: usize) -> u8 {
    let i = (y * stride + x) * 3;
    let r = rgb[i] as u32;
    let g = rgb[i + 1] as u32;
    let b = rgb[i + 2] as u32;
    // Rec. 601 luma.
    ((299 * r + 587 * g + 114 * b) / 1000) as u8
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn jpeg_with_orientation(width: u32, height: u32, orientation: Option<u8>) -> Vec<u8> {
        let img = fileid_image::Image::from_pixel(width, height, fileid_image::Layout::Rgb, &[90, 140, 200]);
        let encoded = fileid_image::encode_jpeg(&img, 85).unwrap();
        let Some(value) = orientation else { return encoded };
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x22];
        out.extend_from_slice(b"Exif\0\0");
        out.extend_from_slice(&[0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00]);
        out.extend_from_slice(&[0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, value, 0x00, 0x00, 0x00]);
        out.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        out.extend_from_slice(&encoded[2..]);
        out
    }

    /// America/Chicago in 2026: CDT from 2026-03-08 08:00 UTC to 2026-11-01 07:00 UTC.
    #[derive(Clone, Copy)]
    struct Chicago2026;

    impl civil_time::Zone for Chicago2026 {
        fn utc_offset(&self, utc: i64) -> Option<i32> {
            const SPRING: i64 = 1_772_956_800;
            const FALL: i64 = 1_793_516_400;
            Some(if (SPRING..FALL).contains(&utc) { -5 * 3_600 } else { -6 * 3_600 })
        }
    }

    pub(crate) fn tiny_png() -> Vec<u8> {
        let img = fileid_image::Image::from_pixel(8, 8, fileid_image::Layout::Rgb, &[200, 40, 40]);
        fileid_image::encode_png(&img)
    }

    fn production_source() -> &'static str {
        let source = include_str!("decode.rs");
        let end = source.find("#[cfg(test)]\npub(crate) mod tests {").or_else(|| source.find("#[cfg(test)]\r\npub(crate) mod tests {")).unwrap_or(source.len());
        &source[..end]
    }

    #[test]
    fn reading_an_image_refuses_a_file_over_the_cap_and_a_missing_file_as_plain_errors() {
        let dir = std::env::temp_dir().join(format!("fileid-read-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.tif");
        std::fs::write(&path, vec![0u8; 4096]).unwrap();
        assert_eq!(read_capped(std::fs::File::open(&path).unwrap(), 8192).unwrap().len(), 4096);
        assert!(read_capped(std::fs::File::open(&path).unwrap(), 1024).is_err());
        assert!(read_image_bytes(&dir.join("gone.jpg")).is_err());
        assert!(decode_image_sync(&dir.join("gone.jpg"), None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dhash_solid_color_is_zero() {
        let rgb = vec![128u8; 64 * 64 * 3];
        assert_eq!(compute_dhash(&rgb, 64, 64), 0);
    }

    #[test]
    fn image_probe_accounts_source_and_rgb_conversion() {
        let image = fileid_image::Image::from_pixel(4, 3, fileid_image::Layout::Rgb, &[1, 2, 3]);
        let encoded = fileid_image::encode_png(&image);
        assert_eq!(probe_image_decode_reservation_bytes(&encoded), Some(4 * 3 * 6));
    }


    #[test]
    fn mpf_preview_replaces_the_full_decode_under_the_mac_rules() {
        use crate::pipeline::mpf_preview::test_support::{jpeg_with_mpf_preview, solid_jpeg};
        let primary = solid_jpeg(600, 400, [200, 30, 30]);
        let preview = solid_jpeg(300, 200, [30, 200, 30]);
        let file = jpeg_with_mpf_preview(&primary, &preview, true);
        let (rgb, w, h) = decode_mpf_preview(&file, 600, 400, 300).expect("preview decodes");
        assert_eq!((w, h), (300, 200));
        assert!(rgb[1] > 150 && rgb[0] < 100, "the frame comes from the green preview");
        assert!(decode_mpf_preview(&file, 600, 400, 2048).is_none(), "a full image under 4/3 of the floor decodes itself");
        assert!(decode_mpf_preview(&file, 600, 400, 460).is_none(), "a preview under 2/3 of the floor is too small");
        let not_srgb = jpeg_with_mpf_preview(&primary, &preview, false);
        assert!(decode_mpf_preview(&not_srgb, 600, 400, 300).is_none());
        assert!(decode_mpf_preview(&primary, 600, 400, 300).is_none(), "no MPF index, no preview");
        let (_, w, h) = decode_image_sync_imagecrate(std::path::Path::new("mpf-test.jpg"), Some(&file), None).unwrap();
        assert_eq!((w, h), (600, 400), "the scan floor is 2048, so this small file still decodes in full");
    }

    #[test]
    fn a_large_jpeg_decodes_its_mpf_preview_from_a_read_in_part_like_the_whole_file() {
        use crate::pipeline::mpf_preview::test_support::{jpeg_with_mpf_preview, solid_jpeg};
        let primary = solid_jpeg(3000, 2000, [200, 30, 30]);
        let preview = solid_jpeg(1500, 1000, [30, 200, 30]);
        let dir = std::env::temp_dir().join(format!("fileid-mpf-in-part-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, srgb, used) in [("srgb.jpg", true, true), ("adobe.jpg", false, false)] {
            let file = jpeg_with_mpf_preview(&primary, &preview, srgb);
            let path = dir.join(name);
            std::fs::write(&path, &file).unwrap();
            let whole = decode_image_sync_imagecrate(&path, Some(&file), None).unwrap();
            match decode_jpeg_mpf_preview_in_part(&path, None) {
                Some(in_part) => {
                    assert!(used, "{name}");
                    assert_eq!(in_part.unwrap(), whole, "{name}");
                    assert_eq!((whole.1, whole.2), (1500, 1000));
                }
                None => assert!(!used, "{name}"),
            }
            assert_eq!(decode_image_sync_imagecrate(&path, None, None).unwrap(), whole, "{name}: the scan's path-backed decode");
        }
        let file = jpeg_with_mpf_preview(&primary, &preview, true);
        let sof = file.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        assert!(jpeg_headers_within(&file[..sof + 20]));
        assert!(!jpeg_headers_within(&file[..sof + 4]), "a frame header cut off");
        assert!(!jpeg_headers_within(&file[..sof]));
        assert!(!jpeg_headers_within(b"\x89PNG"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exif_orientation_transforms_the_decoded_frame() {
        use fileid_image::Orientation;

        let buf = vec![255, 0, 0, 0, 255, 0];

        let (out, w, h) = apply_exif_orientation(buf.clone(), 2, 1, None).unwrap();
        assert_eq!((out, w, h), (buf.clone(), 2, 1));
        let (out, w, h) =
            apply_exif_orientation(buf.clone(), 2, 1, Some(Orientation::NoTransforms)).unwrap();
        assert_eq!((out, w, h), (buf.clone(), 2, 1));

        // A quarter turn swaps the reported dimensions — this is what stops face
        // detection from seeing portrait photos on their side.
        for turn in [Orientation::Rotate90, Orientation::Rotate270] {
            let (out, w, h) = apply_exif_orientation(buf.clone(), 2, 1, Some(turn)).unwrap();
            assert_eq!((w, h), (1, 2), "{turn:?} must swap dimensions");
            assert_eq!(out.len(), buf.len(), "{turn:?} must preserve pixel count");
        }

        let (out, w, h) =
            apply_exif_orientation(buf.clone(), 2, 1, Some(Orientation::Rotate180)).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(out, vec![0, 255, 0, 255, 0, 0]);

        assert!(apply_exif_orientation(vec![1, 2, 3], 9, 9, Some(Orientation::Rotate90)).is_err());
    }

    #[test]
    fn one_exif_read_agrees_with_the_separate_readers_and_decodes_the_same_frame() {
        let path = std::path::Path::new("oriented.jpg");
        for bytes in [jpeg_with_orientation(6, 4, Some(6)), jpeg_with_orientation(6, 4, None), tiny_png(), b"not an image".to_vec()] {
            let read = read_primary_exif(&bytes);
            assert_eq!(read.orientation, exif_orientation(&bytes));
            assert_eq!(read.srgb, exif_is_srgb(&bytes));
            assert_eq!(read.fields, parse_exif_fields(&bytes));
            let hinted = decode_image_sync_with(path, Some(&bytes), Some(&read)).ok();
            assert_eq!(hinted, decode_image_sync(path, Some(&bytes)).ok());
        }
        let turned = jpeg_with_orientation(6, 4, Some(6));
        let (_, w, h) = decode_image_sync_with(path, Some(&turned), Some(&read_primary_exif(&turned))).unwrap();
        assert_eq!((w, h), (4, 6), "the orientation handed down is applied");
    }

    #[test]
    fn a_full_size_jpeg_decodes_natively_and_matches_the_source_within_a_few_levels() {
        let img = fileid_image::Image::from_fn(301, 203, fileid_image::Layout::Rgb, |x, y| {
            [(x * 255 / 301) as u8, (y * 255 / 203) as u8, ((x + y) % 256) as u8, 255]
        });
        let bytes = fileid_image::encode_jpeg(&img, 95).unwrap();
        let (rgb, w, h) = decode_jpeg_rgb(&bytes, fileid_jpeg::Scale::Full, None).expect("native decode");
        let theirs = fileid_image::decode_as(&bytes, fileid_image::Format::Jpeg, &fileid_image::Limits::default())
            .unwrap();
        assert_eq!((w, h), theirs.dimensions());
        let worst = rgb.iter().zip(img.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 16, "native decode differs from source by {worst} levels");
        let (via_pipeline, pw, ph) = decode_image_sync_imagecrate(std::path::Path::new("native.jpg"), Some(&bytes), None).unwrap();
        assert_eq!((pw, ph), (w, h));
        assert_eq!(via_pipeline, rgb, "the pipeline takes the native decoder for a JPEG");
    }

    #[test]
    fn a_grey_jpeg_decodes_to_equal_channels() {
        let img = fileid_image::Image::from_fn(70, 50, fileid_image::Layout::Gray, |x, y| {
            [(x * 3 + y) as u8, 0, 0, 255]
        });
        let bytes = fileid_image::encode_jpeg(&img, 90).unwrap();
        let (rgb, w, h) = decode_jpeg_rgb(&bytes, fileid_jpeg::Scale::Full, None).expect("native decode");
        assert_eq!((w, h), (70, 50));
        assert!(rgb.as_chunks::<3>().0.iter().all(|px| px[0] == px[1] && px[1] == px[2]));
    }

    #[test]
    fn per_file_buffers_fall_into_shared_size_classes_on_macos() {
        assert_eq!(per_file_capacity(2 << 20), 2 << 20, "small blocks are not rounded");
        for len in [(2 << 20) + 1, 5 << 20, 8 << 20, (23 << 20) + 12_345] {
            assert!(per_file_capacity(len) >= len);
            if !cfg!(target_os = "macos") {
                assert_eq!(per_file_capacity(len), len);
            }
        }
        if cfg!(target_os = "macos") {
            assert_eq!(per_file_capacity(5 << 20), per_file_capacity(7 << 20), "one block size per class");
            // malloc reuses a cached block for a request of more than half its size.
            assert!(per_file_capacity(9 << 20) < 2 * per_file_capacity(5 << 20), "a block serves the class below");
        }
    }

    #[test]
    fn scaled_jpeg_reservation_tracks_the_reduced_frame_not_the_full_one() {
        let big = jpeg_with_orientation(4400, 3000, None);
        let reserved = scaled_jpeg_reservation(&big).expect("sequential JPEG above twice the floor is scaled");
        let (rgb, w, h) = decode_jpeg_scaled(&big, None).expect("scaled decode");
        assert!((w as usize) * (h as usize) * 9 == reserved, "{w}x{h} vs {reserved}");
        assert!(reserved >= rgb.len() * 3);
        let full = probe_image_decode_reservation_bytes(&big).unwrap();
        assert!(reserved * 2 < full, "scaled {reserved} should be far below full {full}");

        let dir = std::env::temp_dir().join(format!("fileid-jpeg-reservation-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.jpg");
        std::fs::write(&path, &big).unwrap();
        assert_eq!(scaled_jpeg_reservation_for(&path, None), Some(reserved));
        assert_eq!(scaled_jpeg_reservation_for(&path, Some(&big)), Some(reserved));
        std::fs::write(dir.join("not.jpg"), b"not a jpeg at all").unwrap();
        let mut padded = big.clone();
        padded.resize(40 * 1024 * 1024, 0);
        std::fs::write(dir.join("padded.jpg"), &padded).unwrap();
        assert_eq!(scaled_jpeg_reservation_for(&dir.join("padded.jpg"), None), Some(reserved), "only the head of a large file is needed");
        assert!(production_source().contains("read_image_head(path).ok()?"), "the reservation must not read the whole file");
        assert_eq!(scaled_jpeg_reservation_for(&dir.join("not.jpg"), None), None);
        assert_eq!(scaled_jpeg_reservation_for(&dir.join("missing.jpg"), None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scaled_jpeg_reservation_defers_to_the_full_reservation_when_no_scaling_happens() {
        assert_eq!(scaled_jpeg_reservation(&jpeg_with_orientation(800, 600, None)), None);
        assert_eq!(scaled_jpeg_reservation(&jpeg_with_orientation(4000, 3000, None)), None, "long edge below twice the floor");
        assert_eq!(scaled_jpeg_reservation(&[0x89, b'P', b'N', b'G']), None);
        assert_eq!(scaled_jpeg_reservation(&[]), None);
    }

    #[test]
    fn a_raw_reserves_its_preview_decode_not_the_whole_budget() {
        let tiff_around = |preview: &[u8]| {
            let mut raw = b"II*\0".to_vec();
            raw.extend_from_slice(&8u32.to_le_bytes());
            raw.extend_from_slice(&2u16.to_le_bytes());
            let at = 8 + 2 + 2 * 12 + 4;
            for (tag, value) in [(0x0201u16, at as u32), (0x0202, preview.len() as u32)] {
                raw.extend_from_slice(&tag.to_le_bytes());
                raw.extend_from_slice(&4u16.to_le_bytes());
                raw.extend_from_slice(&1u32.to_le_bytes());
                raw.extend_from_slice(&value.to_le_bytes());
            }
            raw.extend_from_slice(&0u32.to_le_bytes());
            raw.extend_from_slice(preview);
            raw
        };
        let preview = jpeg_with_orientation(4400, 2900, None);
        let raw = tiff_around(&preview);
        let path = std::path::Path::new("/photos/DSC0001.ARW");
        let reserved = raw_preview_reservation_for(path, Some(&raw)).expect("preview header read");
        assert_eq!(Some(reserved), scaled_jpeg_reservation(&preview), "sized like the preview as a JPEG file");
        assert!(reserved < 64 << 20, "{reserved} bytes for a 13 MP preview decoded at half size");

        assert_eq!(raw_preview_reservation_for(std::path::Path::new("/photos/a.tif"), Some(&raw)), None, "not a RAW");
        assert_eq!(raw_preview_reservation_for(path, Some(&tiff_around(&jpeg_with_orientation(800, 600, None)))), None, "too small to be used");
        assert_eq!(raw_preview_reservation_for(path, Some(b"II*\0")), None);

        let dir = std::env::temp_dir().join(format!("fileid-raw-reservation-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let on_disk = dir.join("DSC0002.ARW");
        std::fs::write(&on_disk, &raw).unwrap();
        assert_eq!(raw_preview_reservation_for(&on_disk, None), Some(reserved), "read in part");
        assert_eq!(decode_raw_preview(&on_disk, None).map(|(_, w, h)| (w, h)), Some((2200, 1450)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_raw_with_no_preview_says_so_and_one_with_only_a_small_preview_decodes_it() {
        let dir = std::env::temp_dir().join(format!("fileid-raw-no-preview-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // IFD0 of a DNG that holds only its sensor data: 16-bit CFA in lossless JPEG tiles, nothing to show.
        let mut sensor_only = b"II*\0".to_vec();
        sensor_only.extend_from_slice(&8u32.to_le_bytes());
        sensor_only.extend_from_slice(&5u16.to_le_bytes());
        for (tag, kind, value) in [(0x0100u16, 3u16, 64u32), (0x0101, 3, 48), (0x0103, 3, 7), (0x0106, 3, 32803), (0x0142, 3, 16)] {
            sensor_only.extend_from_slice(&tag.to_le_bytes());
            sensor_only.extend_from_slice(&kind.to_le_bytes());
            sensor_only.extend_from_slice(&1u32.to_le_bytes());
            sensor_only.extend_from_slice(&value.to_le_bytes());
        }
        sensor_only.extend_from_slice(&0u32.to_le_bytes());
        sensor_only.resize(4096, 0);
        let dng = dir.join("IMG_0001.DNG");
        std::fs::write(&dng, &sensor_only).unwrap();
        for bytes in [None, Some(&sensor_only[..])] {
            let error = decode_image_sync(&dng, bytes).unwrap_err();
            assert!(error.is::<NoRawPreview>(), "{error:#}");
            assert!(decode_image_phash_with(&dng, bytes, None).0.unwrap_err().is::<NoRawPreview>());
        }

        let thumbnail = jpeg_with_orientation(320, 240, None);
        let mut small = b"II*\0".to_vec();
        small.extend_from_slice(&8u32.to_le_bytes());
        small.extend_from_slice(&2u16.to_le_bytes());
        for (tag, value) in [(0x0201u16, 8 + 2 + 2 * 12 + 4), (0x0202, thumbnail.len() as u32)] {
            small.extend_from_slice(&tag.to_le_bytes());
            small.extend_from_slice(&4u16.to_le_bytes());
            small.extend_from_slice(&1u32.to_le_bytes());
            small.extend_from_slice(&value.to_le_bytes());
        }
        small.extend_from_slice(&0u32.to_le_bytes());
        small.extend_from_slice(&thumbnail);
        let arw = dir.join("DSC0001.ARW");
        std::fs::write(&arw, &small).unwrap();
        let (rgb, w, h) = decode_image_sync(&arw, None).expect("the small preview");
        assert_eq!((w, h, rgb.len()), (320, 240, 320 * 240 * 3));

        std::fs::write(&arw, &small[..small.len() - 100]).unwrap();
        let error = decode_image_sync(&arw, None).unwrap_err();
        assert!(!error.is::<NoRawPreview>(), "a cut-short preview is damage: {error:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FILEID_JPEG_EQUIVALENCE_LIST names one large JPEG per line; each decodes to the same frame read in part.
    #[test]
    #[ignore = "needs a list of real camera JPEGs in FILEID_JPEG_EQUIVALENCE_LIST"]
    fn a_jpeg_preview_read_in_part_matches_the_whole_file() {
        let list = std::fs::read_to_string(std::env::var("FILEID_JPEG_EQUIVALENCE_LIST").unwrap()).unwrap();
        let (mut in_part, mut whole_file) = (0, 0);
        for path in list.lines().filter(|l| !l.is_empty()).map(std::path::Path::new) {
            let bytes = read_image_bytes(path).unwrap();
            match decode_jpeg_mpf_preview_in_part(path, None) {
                Some(got) => {
                    let expected = decode_image_sync_imagecrate(path, Some(&bytes), None).ok();
                    assert_eq!(got.ok(), expected, "{}", path.display());
                    in_part += 1;
                }
                None => whole_file += 1,
            }
        }
        println!("read in part {in_part}, whole file {whole_file}");
    }

    /// A noisy colour or grey JPEG, so every perceptual-hash bit depends on the pixels it samples.
    fn noisy_jpeg(width: u32, height: u32, layout: fileid_image::Layout, orientation: Option<u8>) -> Vec<u8> {
        let img = fileid_image::Image::from_fn(width, height, layout, |x, y| {
            let v = x.wrapping_mul(2_654_435_761).wrapping_add(y.wrapping_mul(40_503)).rotate_left(x % 13) >> 7;
            [v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]
        });
        let encoded = fileid_image::encode_jpeg(&img, 90).unwrap();
        let Some(value) = orientation else { return encoded };
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x22];
        out.extend_from_slice(b"Exif\0\0");
        out.extend_from_slice(&[0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00]);
        out.extend_from_slice(&[0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, value, 0x00, 0x00, 0x00]);
        out.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        out.extend_from_slice(&encoded[2..]);
        out
    }

    /// `decode_image_phash_with` against the frame `decode_image_sync_with` returns for the same input.
    fn assert_phash_matches_frame(path: &std::path::Path, bytes: Option<&[u8]>) -> bool {
        let exif = bytes.map(read_primary_exif);
        let frame = decode_image_sync_with(path, bytes, exif.as_ref());
        let (decoded, phash) = decode_image_phash_with(path, bytes, exif.as_ref());
        match (frame, decoded, phash) {
            (Ok((rgb, w, h)), Ok((empty, pw, ph)), Some(phash)) => {
                assert!(empty.is_empty(), "{}", path.display());
                assert_eq!((pw, ph), (w, h), "{}", path.display());
                assert_eq!(phash, compute_dhash(&rgb, w as usize, h as usize), "{}", path.display());
                true
            }
            (frame, decoded, None) => {
                assert_eq!(frame.ok(), decoded.ok(), "{}: a decoder that keeps its frame", path.display());
                false
            }
            (frame, _, Some(_)) => panic!("{}: a hash without a frame ({:?})", path.display(), frame.err()),
        }
    }

    #[test]
    fn a_hash_only_decode_matches_the_frames_hash_on_every_jpeg_path() {
        use crate::pipeline::mpf_preview::test_support::jpeg_with_mpf_preview;
        let path = std::path::Path::new("photo.jpg");
        let mut hashed = 0;
        for layout in [fileid_image::Layout::Rgb, fileid_image::Layout::Gray] {
            for orientation in [None, Some(2), Some(3), Some(4), Some(5), Some(6), Some(7), Some(8)] {
                for (w, h) in [(301, 203), (37, 450), (4200, 640)] {
                    hashed += usize::from(assert_phash_matches_frame(path, Some(&noisy_jpeg(w, h, layout, orientation))));
                }
            }
        }
        assert_eq!(hashed, 48, "full and DCT-scaled decodes of grey and colour JPEGs in every orientation");
        let primary = noisy_jpeg(3000, 2000, fileid_image::Layout::Rgb, None);
        let preview = noisy_jpeg(1500, 1000, fileid_image::Layout::Rgb, None);
        assert!(assert_phash_matches_frame(path, Some(&jpeg_with_mpf_preview(&primary, &preview, true))), "MPF preview");
        let png = std::path::Path::new("photo.png");
        for layout in [fileid_image::Layout::Rgb, fileid_image::Layout::Rgba, fileid_image::Layout::Gray, fileid_image::Layout::GrayAlpha] {
            for (w, h) in [(8, 8), (5, 3), (301, 203), (37, 450)] {
                let image = fileid_image::Image::from_fn(w, h, layout, |x, y| [(x * 7) as u8, (y * 11) as u8, (x ^ y) as u8, (x + y) as u8]);
                assert!(assert_phash_matches_frame(png, Some(&fileid_image::encode_png(&image))), "{layout:?} PNG {w}x{h}");
            }
        }
        let mut cut = tiny_png();
        cut.truncate(cut.len() - 20);
        assert!(!assert_phash_matches_frame(png, Some(&cut)), "a PNG the full decoder refuses is refused alike");
        assert!(!assert_phash_matches_frame(path, Some(b"not an image")));
        let (rgb, w, h) = decode_jpeg_rgb(&primary, fileid_jpeg::Scale::Full, None).unwrap();
        assert_eq!(rgb.len(), w as usize * h as usize * 3, "frames come back whole outside a hash-only decode");
    }

    #[test]
    fn a_raw_preview_under_4096_decodes_identically_and_uses_hash_only_path() {
        let tiff_with_orientation = |preview: &[u8], orientation: u16| {
            let mut raw = b"II*\0".to_vec();
            raw.extend_from_slice(&8u32.to_le_bytes());
            raw.extend_from_slice(&3u16.to_le_bytes());
            let at = 8 + 2 + 3 * 12 + 4;
            // Orientation (0x0112, SHORT), JPEGInterchangeFormat (0x0201, LONG), JPEGInterchangeFormatLength (0x0202, LONG)
            for (tag, kind, value) in [
                (0x0112u16, 3u16, u32::from(orientation)),
                (0x0201, 4, at as u32),
                (0x0202, 4, preview.len() as u32),
            ] {
                raw.extend_from_slice(&tag.to_le_bytes());
                raw.extend_from_slice(&kind.to_le_bytes());
                raw.extend_from_slice(&1u32.to_le_bytes());
                raw.extend_from_slice(&value.to_le_bytes());
            }
            raw.extend_from_slice(&0u32.to_le_bytes());
            raw.extend_from_slice(preview);
            raw
        };
        let path = std::path::Path::new("DSC0001.ARW");
        let preview = noisy_jpeg(1600, 1200, fileid_image::Layout::Rgb, None);
        for (exif_code, expected_orientation) in [
            (1u16, Some(fileid_image::Orientation::NoTransforms)),
            (2, Some(fileid_image::Orientation::FlipHorizontal)),
            (3, Some(fileid_image::Orientation::Rotate180)),
            (4, Some(fileid_image::Orientation::FlipVertical)),
            (5, Some(fileid_image::Orientation::Rotate90FlipH)),
            (6, Some(fileid_image::Orientation::Rotate90)),
            (7, Some(fileid_image::Orientation::Rotate270FlipH)),
            (8, Some(fileid_image::Orientation::Rotate270)),
        ] {
            let raw = tiff_with_orientation(&preview, exif_code);
            let got = decode_raw_preview(path, Some(&raw)).expect("preview under 4096 px");
            let img = fileid_image::decode_as(&preview, fileid_image::Format::Jpeg, &fileid_image::Limits::default()).unwrap();
            let (iw, ih) = img.dimensions();
            let want = apply_exif_orientation(img.into_rgb(), iw, ih, expected_orientation).unwrap();
            assert_eq!(got, want, "orientation {exif_code}: decode_jpeg_rgb matches reference decode + orient");
            assert!(
                assert_phash_matches_frame(path, Some(&raw)),
                "orientation {exif_code}: < 4096 px RAW preview must use PHASH_ONLY path"
            );
        }
        let raw = tiff_with_orientation(&preview, 6);
        let full_res = raw_preview_reservation_for(path, Some(&raw)).expect("full reservation");
        let phash_res = raw_preview_reservation_with(path, Some(&raw), true).expect("phash reservation");
        assert!(phash_res < full_res, "phash reservation ({phash_res}) must be smaller than full ({full_res})");
    }

    /// FILEID_PHASH_EQUIVALENCE_LIST names one image per line; a hash-only decode of each must give the size and
    /// perceptual hash of its frame, read whole up to 16 MiB as the scan does and from its path above.
    #[test]
    #[ignore = "needs a list of real photos in FILEID_PHASH_EQUIVALENCE_LIST"]
    fn a_hash_only_decode_matches_the_frames_hash_on_real_photos() {
        let list = std::fs::read_to_string(std::env::var("FILEID_PHASH_EQUIVALENCE_LIST").unwrap()).unwrap();
        let (mut hashed, mut framed) = (0, 0);
        for path in list.lines().filter(|l| !l.is_empty()).map(std::path::Path::new) {
            let small = std::fs::metadata(path).unwrap().len() <= crate::util::content_hash::FULL_HASH_MAX_BYTES;
            let bytes = small.then(|| read_image_bytes(path).unwrap());
            if assert_phash_matches_frame(path, bytes.as_deref()) {
                hashed += 1;
            } else {
                framed += 1;
            }
        }
        println!("hash only {hashed}, whole frame {framed}");
    }

    /// FILEID_RAW_EQUIVALENCE_LIST names one RAW per line; each must give the same preview and orientation read in part.
    #[test]
    #[ignore = "needs a list of real camera RAW files in FILEID_RAW_EQUIVALENCE_LIST"]
    fn a_raw_read_in_part_matches_the_whole_file() {
        let list = std::fs::read_to_string(std::env::var("FILEID_RAW_EQUIVALENCE_LIST").unwrap()).unwrap();
        let (mut same, mut whole_file, mut none) = (0, 0, 0);
        let (mut read_in_part, mut read_whole) = (0u64, 0u64);
        for path in list.lines().filter(|l| !l.is_empty()).map(std::path::Path::new) {
            let bytes = read_image_bytes(path).unwrap();
            let expected = super::super::raw_preview::largest_embedded_jpeg(&bytes);
            let head = RawHead::read(path).unwrap();
            match (expected, head.preview()) {
                (Some(e), Some(got)) => {
                    assert_eq!(e, &*got, "{}", path.display());
                    assert_eq!(raw_preview_reservation_for(path, None), raw_preview_reservation_for(path, Some(&bytes)), "{}", path.display());
                    assert_eq!(raw_orientation(&bytes, e), raw_orientation(&head.head, &got), "{}", path.display());
                    same += 1;
                    read_in_part += (head.head.len() + got.len()) as u64;
                }
                (_, None) => {
                    if expected.is_some() { whole_file += 1 } else { none += 1 }
                    read_in_part += bytes.len() as u64;
                }
                (None, Some(_)) => panic!("{}: a preview the whole file does not have", path.display()),
            }
            read_whole += bytes.len() as u64;
        }
        println!("same {same}, back to the whole file {whole_file}, no preview {none}; read {read_in_part} of {read_whole} bytes");
    }

    fn iso_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    pub(crate) fn heif_with_extents(extents: &[(u32, u32)]) -> Vec<u8> {
        let mut ipco = iso_box(b"colr", b"nclx\0\x01\0\x01\0\x01\x80");
        for &(w, h) in extents {
            let mut ispe = vec![0; 4];
            ispe.extend_from_slice(&w.to_be_bytes());
            ispe.extend_from_slice(&h.to_be_bytes());
            ipco.extend(iso_box(b"ispe", &ispe));
        }
        let iprp = iso_box(b"iprp", &[iso_box(b"ipco", &ipco), iso_box(b"ipma", &[0; 8])].concat());
        let meta = iso_box(b"meta", &[vec![0; 4], iso_box(b"hdlr", &[0; 24]), iprp].concat());
        [iso_box(b"ftyp", b"heic\0\0\0\0mif1heic"), meta, iso_box(b"mdat", &[0; 64])].concat()
    }

    #[test]
    fn heif_reservation_comes_from_the_largest_ispe_so_decodes_can_overlap() {
        let path = std::path::Path::new("/photos/IMG_0001.HEIC");
        let heif = heif_with_extents(&[(512, 512), (4032, 3024), (320, 240)]);
        let reserved = heif_decode_reservation_for(path, Some(&heif)).expect("ispe read");
        assert_eq!(reserved, 4032 * 3024 * HEIF_DECODE_BYTES_PER_PIXEL as usize);
        let scan_budget = 768 * 1024 * 1024;
        assert!(reserved * 4 < scan_budget, "a 12 MP HEIC must not take the whole decode budget");

        assert_eq!(heif_decode_reservation_for(std::path::Path::new("/photos/a.jpg"), Some(&heif)), None);
        assert_eq!(heif_decode_reservation_for(path, Some(&heif_with_extents(&[]))), None);
        assert_eq!(heif_decode_reservation_for(path, Some(&heif_with_extents(&[(10_000, 10_000)]))), None, "over the pixel cap");
        assert_eq!(heif_decode_reservation_for(path, Some(&heif[..heif.len() / 2])), None, "truncated meta box");
        assert_eq!(heif_decode_reservation_for(path, Some(&heif[8..])), None, "no ftyp");
        assert_eq!(heif_decode_reservation_for(path, Some(b"")), None);
        let mut huge = heif.clone();
        huge[24..28].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(heif_decode_reservation_for(path, Some(&huge)), None, "box size past the end");

        let dir = std::env::temp_dir().join(format!("fileid-heif-reservation-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let on_disk = dir.join("photo.heif");
        std::fs::write(&on_disk, &heif).unwrap();
        assert_eq!(heif_decode_reservation_for(&on_disk, None), Some(reserved));
        assert_eq!(heif_decode_reservation_for(&dir.join("missing.heic"), None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn raw_orientation_reads_olympus_headers_and_fuji_previews() {
        use fileid_image::Orientation;
        let mut orf = b"IIRO".to_vec();
        orf.extend_from_slice(&[0x08, 0x00, 0x00, 0x00, 0x01, 0x00]);
        orf.extend_from_slice(&[0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00]);
        orf.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        assert!(exif_orientation(&orf).is_none(), "the generic reader rejects ORF");
        let plain = jpeg_with_orientation(8, 8, None);
        assert_eq!(raw_orientation(&orf, &plain), Some(Orientation::Rotate90));

        let preview = jpeg_with_orientation(1200, 800, Some(6));
        let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        raf.resize(100, 0);
        raf[84..88].copy_from_slice(&100u32.to_be_bytes());
        raf[88..92].copy_from_slice(&(preview.len() as u32).to_be_bytes());
        raf.extend_from_slice(&preview);
        let (_, w, h) = decode_raw_preview(std::path::Path::new("portrait.RAF"), Some(&raf)).expect("RAF preview");
        assert!(h > w, "the preview's own EXIF turns a portrait RAF upright: {w}x{h}");
    }

    #[test]
    fn exif_datetime_reads_offsets_and_rejects_placeholders() {
        let now = 1_900_000_000.0;
        assert_eq!(exif_datetime_to_unix("2019:07:04 12:00:00", Some("+00:00"), now), Some(1_562_241_600.0));
        assert_eq!(exif_datetime_to_unix("2019:07:04 14:00:00", Some("+02:00"), now), Some(1_562_241_600.0));
        assert!(exif_datetime_to_unix("2019:07:04 12:00:00", None, now).is_some());
        assert_eq!(exif_datetime_to_unix("0000:00:00 00:00:00", None, now), None);
        assert_eq!(exif_datetime_to_unix("1980:01:01 00:00:00", Some("+00:00"), now), None);
        assert_eq!(exif_datetime_to_unix("2099:01:01 00:00:00", Some("+00:00"), now), None);
        assert_eq!(exif_datetime_to_unix("    :  :     :  :  ", None, now), None);
        for (text, want) in [("5", 0.5), ("123", 0.123), (" 07\0", 0.07), ("", 0.0), ("ab", 0.0)] {
            assert!((exif_subsec_fraction(text) - want).abs() < 1e-9, "{text:?}");
        }
        for malformed in ["+0200", "+02", "Z", "02:00", "+02:00:00"] {
            assert_eq!(exif_offset(malformed), None, "{malformed}");
        }
        assert_eq!(exif_offset(" -05:30 "), civil_time::FixedOffset::west(5 * 3_600 + 30 * 60));
    }

    /// Values returned in America/Chicago: the
    /// repeated 01:30 on 2026-11-01 is the CST instant, the skipped 02:30 on
    /// 2026-03-08 is no date, and its neighbours are unchanged.
    #[test]
    fn exif_wall_times_across_daylight_saving_match_macos() {
        let now = 1_900_000_000.0;
        let at = |text: &str| exif_datetime_in(text, None, now, &Chicago2026);
        assert_eq!(at("2026:11:01 01:30:00"), Some(1_793_518_200.0));
        assert_eq!(at("2026:11:01 00:59:59"), Some(1_793_512_799.0));
        assert_eq!(at("2026:11:01 02:00:00"), Some(1_793_520_000.0));
        assert_eq!(at("2026:03:08 02:30:00"), None);
        assert_eq!(at("2026:03:08 03:30:00"), Some(1_772_958_600.0));
        assert_eq!(exif_datetime_in("2026:11:01 01:30:00", Some("-05:00"), now, &Chicago2026), Some(1_793_514_600.0));
    }

    #[test]
    fn exif_from_head_extracts_camera_model() {
        let mut jpeg: Vec<u8> = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x28];
        jpeg.extend_from_slice(b"Exif\0\0");
        jpeg.extend_from_slice(&[
            0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, // II*\0, IFD0 @ 8
            0x01, 0x00, // 1 entry
            0x10, 0x01, 0x02, 0x00, 0x06, 0x00, 0x00, 0x00, // Model, ASCII, count 6
            0x1A, 0x00, 0x00, 0x00, // value @ 26
            0x00, 0x00, 0x00, 0x00, // next IFD: none
        ]);
        jpeg.extend_from_slice(b"Pixel\0");
        jpeg.extend_from_slice(&[0xFF, 0xD9]);

        let p = std::env::temp_dir().join(format!(
            "fileid-exifhead-{}.jpg",
            std::process::id()
        ));
        std::fs::write(&p, &jpeg).unwrap();
        let (model, lat, lon, _) = exif_from_head(&p).expect("readable file must yield Some");
        assert_eq!(model.as_deref(), Some("Pixel"));
        assert_eq!((lat, lon), (None, None));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn an_image_head_reads_past_256_kib_only_when_its_exif_or_frame_header_lies_there() {
        let dir = std::env::temp_dir().join(format!("fileid-exif-first-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tiff_with_model_at = |at: usize| {
            let mut tiff = b"II*\0\x08\0\0\0\x01\0\x10\x01\x02\0\x06\0\0\0".to_vec();
            tiff.extend_from_slice(&(at as u32).to_le_bytes());
            tiff.extend_from_slice(&[0; 4]);
            tiff.resize(at, 0);
            tiff.extend_from_slice(b"ILCE7\0");
            tiff.resize(1 << 20, 0);
            tiff
        };
        let with_app2_filler = |jpeg: &[u8], segments: usize| {
            let exif_end = 4 + usize::from(u16::from_be_bytes([jpeg[4], jpeg[5]]));
            let mut out = jpeg[..exif_end].to_vec();
            for _ in 0..segments {
                out.extend_from_slice(&[0xFF, 0xE2, 0xFF, 0xFF]);
                out.resize(out.len() + 0xFFFD, 0);
            }
            out.extend_from_slice(&jpeg[exif_end..]);
            out.resize(out.len().max(1 << 20), 0);
            out
        };
        let jpeg = jpeg_with_orientation(4400, 2900, Some(6));
        let cases = [
            ("front.tif", tiff_with_model_at(1024), 256 << 10),
            ("deep.tif", tiff_with_model_at(300 << 10), 4 << 20),
            ("front.jpg", with_app2_filler(&jpeg, 1), 256 << 10),
            ("deep.jpg", with_app2_filler(&jpeg, 5), 4 << 20),
        ];
        for (name, bytes, read) in cases {
            let path = dir.join(name);
            std::fs::write(&path, &bytes).unwrap();
            let head = read_image_head(&path).unwrap();
            assert_eq!(head.len(), bytes.len().min(read), "{name}");
            assert_eq!(format!("{:?}", exif_of_head(&head)), format!("{:?}", exif_of_head(&bytes)), "{name}");
            assert_eq!(scaled_jpeg_reservation_of_head(&head), scaled_jpeg_reservation(&bytes), "{name}");
        }
        assert_eq!(exif_of_head(&tiff_with_model_at(300 << 10)).0.as_deref(), Some("ILCE7"));
        assert!(scaled_jpeg_reservation(&with_app2_filler(&jpeg, 5)).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FILEID_EXIF_HEAD_LIST names one image over 16 MiB per line; its head read gives what the 4 MiB window gives.
    #[test]
    #[ignore = "needs a list of real large images in FILEID_EXIF_HEAD_LIST"]
    fn an_image_head_read_in_part_matches_the_4_mib_window() {
        let list = std::fs::read_to_string(std::env::var("FILEID_EXIF_HEAD_LIST").unwrap()).unwrap();
        let (mut first_only, mut grown, mut with_fields) = (0, 0, 0);
        for path in list.lines().filter(|l| !l.is_empty()).map(std::path::Path::new) {
            let window = read_head(&open_image_file(path).unwrap(), EXIF_HEAD_BYTES).unwrap();
            let head = read_image_head(path).unwrap();
            assert_eq!(format!("{:?}", exif_of_head(&head)), format!("{:?}", exif_of_head(&window)), "{}", path.display());
            assert_eq!(scaled_jpeg_reservation_of_head(&head), scaled_jpeg_reservation_of_head(&window), "{}", path.display());
            assert_eq!(heif_decode_reservation_for(path, Some(&head)), heif_decode_reservation_for(path, Some(&window)), "{}", path.display());
            if head.len() < window.len() { first_only += 1 } else { grown += 1 }
            let (model, lat, _, captured) = exif_of_head(&head);
            with_fields += usize::from(model.is_some() || lat.is_some() || captured.is_some());
        }
        println!("256 KiB {first_only}, 4 MiB {grown}, with EXIF fields {with_fields}");
    }

    #[test]
    fn dhash_changes_with_horizontal_gradient() {
        // A decreasing gradient sets every bit: the result is -1 (all ones).
        let mut rgb = vec![0u8; 64 * 64 * 3];
        for y in 0..64 {
            for x in 0..64 {
                let v = (252 - x * 4) as u8;
                let i = (y * 64 + x) * 3;
                rgb[i] = v; rgb[i + 1] = v; rgb[i + 2] = v;
            }
        }
        let h = compute_dhash(&rgb, 64, 64);
        assert_ne!(h, 0);
    }

    #[test]
    fn dhash_matches_the_resize_then_compare_definition() {
        fn reference(rgb: &[u8], width: usize, height: usize) -> i64 {
            let small = resize_rgb_nearest(rgb, width, height, 9, 8);
            let mut bits = 0u64;
            for y in 0..8 {
                for x in 0..8 {
                    if grayscale(&small, 9, x, y) > grayscale(&small, 9, x + 1, y) {
                        bits |= 1 << (y * 8 + x);
                    }
                }
            }
            bits as i64
        }
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let sizes = [(1, 1), (1, 9), (9, 1), (8, 7), (9, 8), (10, 9), (17, 3), (63, 65), (640, 427), (4032, 3024)];
        let random: Vec<(usize, usize)> = (0..200)
            .map(|_| {
                let n = next();
                (1 + (n % 700) as usize, 1 + ((n >> 20) % 700) as usize)
            })
            .collect();
        for (width, height) in sizes.into_iter().chain(random) {
            let mut rgb = vec![0u8; width * height * 3 + (next() % 4) as usize];
            for b in &mut rgb {
                *b = next() as u8;
            }
            assert_eq!(compute_dhash(&rgb, width, height), reference(&rgb, width, height), "{width}x{height}");
        }
    }

    #[test]
    fn resize_nearest_preserves_extent() {
        let rgb = vec![200u8; 16 * 16 * 3];
        let out = resize_rgb_nearest(&rgb, 16, 16, 4, 4);
        assert_eq!(out.len(), 4 * 4 * 3);
        assert!(out.iter().all(|&v| v == 200));
    }

    #[test]
    fn crop_face_returns_112x112() {
        let rgb = vec![100u8; 200 * 200 * 3];
        let bbox = [50.0, 60.0, 80.0, 80.0];
        let crop = crop_and_resize_face(&rgb, 200, 200, &bbox).expect("crop");
        assert_eq!(crop.len(), 112 * 112 * 3);
    }

    #[test]
    fn crop_face_rejects_tiny_bbox() {
        let rgb = vec![100u8; 200 * 200 * 3];
        let bbox = [50.0, 50.0, 4.0, 4.0];
        assert!(crop_and_resize_face(&rgb, 200, 200, &bbox).is_none());
    }

    fn png_with_exif_orientation(image: &fileid_image::Image, orientation: u16) -> Vec<u8> {
        let base = fileid_image::encode_png(image);
        let ihdr_end = 8 + 4 + 4 + 13 + 4;
        let mut tiff = b"II*\0\x08\0\0\0\x01\0".to_vec();
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&u32::from(orientation).to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());

        let mut out = base[..ihdr_end].to_vec();
        out.extend_from_slice(&(tiff.len() as u32).to_be_bytes());
        out.extend_from_slice(b"eXIf");
        out.extend_from_slice(&tiff);
        // PNG decoder ignores chunk CRCs; write a placeholder CRC.
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&base[ihdr_end..]);
        out
    }

    fn tiff_with_orientation(image: &fileid_image::Image, orientation: u16) -> Vec<u8> {
        let base = fileid_image::encode_tiff(image).unwrap();
        let count = u16::from_le_bytes([base[8], base[9]]);
        let mut out = base.clone();
        // Replace tag 296 (ResolutionUnit) with 0x0112 (Orientation) inline if present, keeping offsets valid.
        for i in 0..count as usize {
            let at = 10 + i * 12;
            if u16::from_le_bytes([out[at], out[at + 1]]) == 296 {
                out[at..at + 2].copy_from_slice(&0x0112u16.to_le_bytes());
                out[at + 2..at + 4].copy_from_slice(&3u16.to_le_bytes());
                out[at + 4..at + 8].copy_from_slice(&1u32.to_le_bytes());
                out[at + 8..at + 12].copy_from_slice(&u32::from(orientation).to_le_bytes());
                break;
            }
        }
        out
    }

    fn noisy_gif(w: u16, h: u16, interlaced: bool) -> Vec<u8> {
        let palette = [[20, 40, 60], [230, 80, 30], [50, 200, 90], [180, 170, 220]];
        let rows: Vec<usize> = if interlaced {
            [(0, 8), (4, 8), (2, 4), (1, 2)]
                .iter()
                .flat_map(|&(s, step)| (s..h as usize).step_by(step))
                .collect()
        } else {
            (0..h as usize).collect()
        };
        let min_size = 2u8;
        let clear = 1u16 << min_size;
        let end = clear + 1;
        let mut lzw = Vec::new();
        let (mut acc, mut nbits) = (0u32, 0u32);
        let mut put = |code: u16, bits: u32| {
            acc |= u32::from(code) << nbits;
            nbits += bits;
            while nbits >= 8 {
                lzw.push(acc as u8);
                acc >>= 8;
                nbits -= 8;
            }
        };
        put(clear, 3);
        let mut emitted = 0usize;
        for y in rows {
            for x in 0..w as usize {
                if emitted > 0 && emitted % 2 == 0 {
                    // Emit clear every 2 pixels so LZW table size stays <= 7 and codes remain 3-bit.
                    put(clear, 3);
                }
                put(((x * 3 + y * 5) % 4) as u16, 3);
                emitted += 1;
            }
        }
        put(end, 3);
        if nbits > 0 {
            lzw.push(acc as u8);
        }
        let mut out = b"GIF89a".to_vec();
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&[0x81, 0, 0]); // global 4-entry palette
        for c in palette {
            out.extend_from_slice(&c);
        }
        out.push(0x2C);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.push(if interlaced { 0x40 } else { 0 });
        out.push(min_size);
        for chunk in lzw.chunks(250) {
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
        }
        out.push(0);
        out.push(0x3B);
        out
    }

    fn noisy_vp8l_webp(w: u32, h: u32, with_alpha: bool) -> Vec<u8> {
        let mut vp8l = Vec::new();
        let (mut acc, mut nbits) = (0u64, 0u32);
        let mut put = |v: u32, bits: u32| {
            acc |= u64::from(v) << nbits;
            nbits += bits;
            while nbits >= 8 {
                vp8l.push(acc as u8);
                acc >>= 8;
                nbits -= 8;
            }
        };
        put(0x2F, 8);
        put(w - 1, 14);
        put(h - 1, 14);
        put(u32::from(with_alpha), 1);
        put(0, 3); // version
        put(0, 1); // no transforms
        put(0, 1); // no color cache
        put(0, 1); // no meta prefix codes
        // 5 prefix codes: green(20, 220), red(40, 210), blue(70, 190), alpha(90, 255), dist(0)
        for &(a, b) in &[(20u32, 220u32), (40, 210), (70, 190), (90, 255)] {
            put(1, 1); // simple
            put(1, 1); // 2 symbols
            put(1, 1); // 8-bit first symbol
            put(a, 8);
            put(b, 8);
        }
        put(1, 1); // dist: simple
        put(0, 1); // 1 symbol
        put(0, 1); // 1-bit symbol
        put(0, 1); // symbol 0
        for y in 0..h {
            for x in 0..w {
                put((x ^ y) & 1, 1);
                put((x + y) & 1, 1);
                put((x * 3 + y) & 1, 1);
                put(if with_alpha { y & 1 } else { 1 }, 1);
            }
        }
        if nbits > 0 {
            vp8l.push(acc as u8);
        }
        let mut riff = b"RIFF".to_vec();
        riff.extend_from_slice(&((4 + 8 + vp8l.len() + (vp8l.len() & 1)) as u32).to_le_bytes());
        riff.extend_from_slice(b"WEBP");
        riff.extend_from_slice(b"VP8L");
        riff.extend_from_slice(&(vp8l.len() as u32).to_le_bytes());
        riff.extend_from_slice(&vp8l);
        if vp8l.len() & 1 != 0 {
            riff.push(0);
        }
        riff
    }

    #[test]
    fn bmp_tiff_gif_webp_hash_only_paths_match_frame_hashes() {
        let mut hashed = 0usize;
        for (w, h) in [(19, 13), (37, 23)] {
            for layout in [fileid_image::Layout::Rgb, fileid_image::Layout::Rgba] {
                let image = fileid_image::Image::from_fn(w, h, layout, |x, y| {
                    [(x * 13 + y * 5) as u8, (y * 17 + x * 3) as u8, ((x ^ y) * 11) as u8, 180]
                });
                let bmp = fileid_image::encode_bmp(&image);
                assert!(assert_phash_matches_frame(std::path::Path::new("a.bmp"), Some(&bmp)), "BMP {layout:?} {w}x{h}");
                hashed += 1;

                let tiff = fileid_image::encode_tiff(&image).unwrap();
                assert!(assert_phash_matches_frame(std::path::Path::new("a.tif"), Some(&tiff)), "TIFF {layout:?} {w}x{h}");
                hashed += 1;
            }
            let rot_img = fileid_image::Image::from_fn(w, h, fileid_image::Layout::Rgb, |x, y| {
                [(x * 9 + y) as u8, (y * 15) as u8, (x ^ y) as u8, 255]
            });
            for code in [2u16, 3, 6, 8] {
                let tiff_rot = tiff_with_orientation(&rot_img, code);
                assert!(assert_phash_matches_frame(std::path::Path::new("rot.tif"), Some(&tiff_rot)), "TIFF rot {code}");
                hashed += 1;
            }
            for interlaced in [false, true] {
                let gif = noisy_gif(w as u16, h as u16, interlaced);
                assert!(assert_phash_matches_frame(std::path::Path::new("a.gif"), Some(&gif)), "GIF interlaced={interlaced}");
                hashed += 1;
            }
            for alpha in [false, true] {
                let webp = noisy_vp8l_webp(w, h, alpha);
                assert!(assert_phash_matches_frame(std::path::Path::new("a.webp"), Some(&webp)), "WebP alpha={alpha}");
                hashed += 1;
            }
        }
        assert!(hashed >= 24);
    }

    #[test]
    fn oriented_png_hash_and_preview_decode_match_full_decode() {
        for (w, h) in [(37u32, 23u32), (301, 203)] {
            let image = fileid_image::Image::from_fn(w, h, fileid_image::Layout::Rgb, |x, y| {
                [(x * 11 + y * 3) as u8, (y * 19 + x * 7) as u8, ((x ^ y) * 13) as u8, 255]
            });
            let path = std::path::Path::new("oriented.png");
            for code in 1..=8u16 {
                let png = png_with_exif_orientation(&image, code);
                assert!(
                    assert_phash_matches_frame(path, Some(&png)),
                    "oriented PNG {w}x{h} code={code} must take hash-only path"
                );
                let orient = fileid_image::Orientation::from_exif(code as u8).unwrap();
                let (ow, oh) = if orient.swaps_axes() { (h, w) } else { (w, h) };
                let (oxs, oys) = dhash_grid(ow as usize, oh as usize);
                let sampled = decode_oriented_samples(
                    &png,
                    fileid_image::Format::Png,
                    w,
                    h,
                    &oxs,
                    &oys,
                    Some(orient),
                    &fileid_image::Limits::default(),
                )
                .unwrap();
                assert_eq!(sampled.dimensions(), (9, 8));
                let full_upright = image.clone().oriented(orient);
                for (ry, &oy) in oys.iter().enumerate() {
                    for (cx, &ox) in oxs.iter().enumerate() {
                        assert_eq!(sampled.pixel(cx as u32, ry as u32), full_upright.pixel(ox as u32, oy as u32));
                    }
                }
            }
        }
    }

    #[test]
    fn oversized_over_50mp_streaming_and_header_guards() {
        // 1. Compact 60 MP (10,000 x 6,000) RLE8 BMP: hash-only returns empty frame + dhash; sync decode downsamples <= 4096 px.
        let (w, h) = (10_000u32, 6_000u32);
        let mut rle = Vec::with_capacity(h as usize * 82);
        for row in 0..h {
            let idx = u8::from(row >= 3000);
            for _ in 0..40 {
                rle.extend_from_slice(&[250, idx]);
            }
            rle.extend_from_slice(&[0, 0]);
        }
        let offset = 14 + 40 + 8;
        let mut bmp = Vec::with_capacity(offset + rle.len());
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&((offset + rle.len()) as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&(offset as u32).to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(w as i32).to_le_bytes());
        bmp.extend_from_slice(&(h as i32).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&8u16.to_le_bytes());
        bmp.extend_from_slice(&1u32.to_le_bytes());
        bmp.extend_from_slice(&(rle.len() as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 8]);
        bmp.extend_from_slice(&2u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&[20, 40, 200, 0, 210, 180, 30, 0]); // BGR0: RGB(200,40,20) & RGB(30,180,210)
        bmp.extend_from_slice(&rle);

        let bmp_path = std::path::Path::new("big.bmp");
        let (phash_frame, phash) = decode_image_phash_with(bmp_path, Some(&bmp), None);
        let (empty, pw, ph) = phash_frame.expect("60 MP BMP hash-only succeeds");
        assert!(empty.is_empty());
        assert_eq!((pw, ph), (w, h));
        assert!(phash.is_some());

        let (preview, tw, th) = decode_image_sync_with(bmp_path, Some(&bmp), None).expect("60 MP BMP preview downsamples");
        assert_eq!((tw, th), fileid_image::fit_dimensions(w, h, OVERSIZED_PREVIEW_MAX_EDGE, OVERSIZED_PREVIEW_MAX_EDGE));
        assert!(u64::from(tw) * u64::from(th) <= MAX_DECODED_PIXELS);
        assert_eq!(preview.len(), tw as usize * th as usize * 3);
        assert_eq!(phash.unwrap(), compute_dhash(&preview, tw as usize, th as usize));

        // 2. > 128 MP header guard refuses immediately across formats (16,000 x 10,000 = 160 MP).
        let (bw, bh) = (16_000u32, 10_000u32);
        let mut png_bomb = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = bw.to_be_bytes().to_vec();
        ihdr.extend_from_slice(&bh.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        png_bomb.extend_from_slice(&(ihdr.len() as u32).to_be_bytes());
        png_bomb.extend_from_slice(b"IHDR");
        png_bomb.extend_from_slice(&ihdr);
        png_bomb.extend_from_slice(&[0; 4]);
        assert!(decode_image_sync_with(std::path::Path::new("bomb.png"), Some(&png_bomb), None).is_err());
        assert!(decode_image_phash_with(std::path::Path::new("bomb.png"), Some(&png_bomb), None).0.is_err());

        // 3. > 50 MP progressive JPEG is refused without allocating full-resolution coefficients.
        let mut prog_60mp = vec![0xFF, 0xD8, 0xFF, 0xC2, 0, 17, 8];
        prog_60mp.extend_from_slice(&6000u16.to_be_bytes());
        prog_60mp.extend_from_slice(&10000u16.to_be_bytes());
        prog_60mp.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xFF, 0xD9]);
        assert!(decode_image_sync_with(std::path::Path::new("prog.jpg"), Some(&prog_60mp), None).is_err());
        assert!(decode_image_phash_with(std::path::Path::new("prog.jpg"), Some(&prog_60mp), None).0.is_err());
    }
}
