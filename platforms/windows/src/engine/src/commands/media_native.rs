//! Video analysis without FFmpeg: probing, frames at a time, speech audio, signal frames and the proxy copy.
//!
//! Probing and the royalty-free decoders (FLAC, Vorbis, PCM, Opus, MP3, Motion-JPEG, VP9 key frames) run in this process. Everything else uses the
//! decoders the operating system already has: Media Foundation on Windows and, when installed, GStreamer on Linux.
//! Nothing here bundles a codec, and a machine without a needed decoder reports the plain reason instead of failing late.

use super::mkv_copy;
use super::mp4_copy::Movie;
use super::video_export::AnalysisProbe;
use crate::pipeline::timeline_analysis::{MAX_DURATION_SECONDS, SIGNAL_HEIGHT, SIGNAL_WIDTH};
use crate::util::error::{ensure, format_err, Context, Result};
use fileid_video::audio::opus::{self, stream as opus_stream};
use fileid_video::audio::{self, flac, mp3, vorbis, wav};
use fileid_video::demux::matroska::streams::{self, TrackKind};
use fileid_video::Codec;
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_AUDIO_FILE_BYTES: u64 = 1 << 30;
const SIGNAL_OVERSAMPLE: usize = 4;
/// Opus predicts each frame's band energies from the last one, so a decoder started cold is within a 16-bit step of
/// a continuous one only after about 400 ms; decoding starts this far ahead of a window.
const OPUS_LEAD_SECONDS: f64 = 0.4;
/// MP3 frames lean on the bit reservoir of the ones before them, so decoding starts this far ahead of a window.
const MPEG_LEAD_SECONDS: f64 = 1.0;
const MAX_FRAME_SIDE: u32 = 4_096;

/// Whether a capability works on this computer and, in plain words, why or why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Support {
    pub(crate) available: bool,
    pub(crate) reason: String,
}

impl Support {
    fn yes(reason: &str) -> Self {
        Self { available: true, reason: reason.into() }
    }

    #[cfg(unix)]
    fn no(reason: impl Into<String>) -> Self {
        Self { available: false, reason: reason.into() }
    }
}

#[cfg(windows)]
const MEDIA_FOUNDATION: &str = "Windows decodes the video with Media Foundation: H.264 and MPEG-4 always, HEVC, VP9 and AV1 when the Microsoft codec extensions are installed. Without the VP9 extension, VP9 videos in WebM or MKV show the key frame at or before the requested time, decoded by FileID.";

#[cfg(unix)]
fn gstreamer_decoders() -> Support {
    use crate::shell::gstreamer;
    match gstreamer::unavailable_reason() {
        Some(reason) => Support::no(format!("{reason} Motion-JPEG video, VP9 video in WebM or MKV (the key frame at or before the requested time, decoded by FileID) and WAV, FLAC, Vorbis, Opus and MP3 audio still work without it.")),
        None if gstreamer::has_elements(&["uridecodebin", "videoconvert", "audioconvert", "appsink"]) => {
            Support::yes("GStreamer on this computer decodes the video and audio; what it can open depends on the plugins installed (H.264, HEVC and AAC need gst-libav). VP9 videos in WebM or MKV fall back to the key frame at or before the requested time, decoded by FileID.")
        }
        None => Support::no("GStreamer is installed but lacks its base plugins (uridecodebin, videoconvert, audioconvert); install gst-plugins-base."),
    }
}

/// Frames at a time (thumbnail frames, timeline and signal frames).
pub(crate) fn frame_support() -> Support {
    #[cfg(windows)]
    return Support::yes(MEDIA_FOUNDATION);
    #[cfg(unix)]
    return gstreamer_decoders();
}

/// Audio decoded to 16 kHz mono for speech models.
pub(crate) fn audio_support() -> Support {
    #[cfg(windows)]
    return Support::yes(MEDIA_FOUNDATION);
    #[cfg(unix)]
    return gstreamer_decoders();
}

/// The format a proxy copy is written in on this computer, and whether it can be written.
pub(crate) fn proxy_support() -> (&'static str, Support) {
    #[cfg(windows)]
    return ("mp4", Support::yes("Windows writes the 640 or 960 pixel copy as H.264 and AAC with its own Media Foundation encoders."));
    #[cfg(unix)]
    return (
        "webm",
        if crate::shell::gstreamer::unavailable_reason().is_some() {
            Support::no(crate::shell::gstreamer::MISSING)
        } else if crate::shell::gstreamer::has_elements(&["vp9enc", "opusenc", "webmmux"]) {
            Support::yes("GStreamer on this computer writes the 640 or 960 pixel copy as VP9 and Opus in WebM; no patent-pooled encoder is used.")
        } else {
            Support::no("GStreamer is installed but has no VP9 and Opus encoder; install gst-plugins-good and gst-plugins-base.")
        },
    );
}

/// Timeline analysis needs frames, and speech needs audio; frames alone are enough to start.
pub(crate) fn frames_available() -> bool {
    frame_support().available
}

fn too_large(path: &Path) -> Result<()> {
    ensure!(std::fs::metadata(path)?.len() <= MAX_AUDIO_FILE_BYTES, "This audio file is too large to decode in memory");
    Ok(())
}

fn read_head(path: &Path) -> Result<[u8; 12]> {
    let mut head = [0u8; 12];
    File::open(path).context("Cannot open the media file")?.read_exact(&mut head).context("The media file is too short")?;
    Ok(head)
}

fn limits_ok(duration: f64, width: u32, height: u32) -> Result<()> {
    ensure!(duration.is_finite() && duration > 0.0 && duration <= MAX_DURATION_SECONDS && width > 0 && height > 0 && width <= 16_384 && height <= 16_384, "Unsupported video duration or dimensions");
    Ok(())
}

/// Duration, size and whether there is sound, read from the container without decoding anything.
pub(crate) fn probe(source: &Path) -> Result<AnalysisProbe> {
    if mkv_copy::is_matroska(source) {
        let header = fileid_video::demux::matroska::probe_headers(File::open(source).context("Cannot open the media file")?)
            .map_err(|error| format_err!("{error}"))?;
        if let Some(duration_ns) = header.track.duration_ns {
            let duration = duration_ns as f64 / 1e9;
            let rotation = mkv_copy::clockwise_of_roll(header.roll_degrees).unwrap_or(0);
            let (width, height) = if rotation % 180 == 90 { (header.track.height, header.track.width) } else { (header.track.width, header.track.height) };
            limits_ok(duration, width, height)?;
            return Ok(AnalysisProbe { duration, width, height, has_audio: header.has_audio });
        }
        let probe = mkv_copy::probe(source)?;
        ensure!(probe.video_count > 0, "The file has no video stream");
        limits_ok(probe.duration, probe.width as u32, probe.height as u32)?;
        return Ok(AnalysisProbe { duration: probe.duration, width: probe.width as u32, height: probe.height as u32, has_audio: probe.audio_count > 0 });
    }
    if let Ok(movie) = Movie::open(source)
        && let Ok(probe) = movie.probe()
        && probe.video_count > 0
    {
        limits_ok(probe.duration, probe.width as u32, probe.height as u32)?;
        return Ok(AnalysisProbe { duration: probe.duration, width: probe.width as u32, height: probe.height as u32, has_audio: probe.audio_count > 0 });
    }
    let info = fileid_video::probe(File::open(source).context("Cannot open the media file")?).map_err(|error| format_err!("{error}"))?;
    let duration = info.track.duration_ns.map_or(0.0, |ns| ns as f64 / 1e9);
    limits_ok(duration, info.track.width, info.track.height)?;
    Ok(AnalysisProbe { duration, width: info.track.width, height: info.track.height, has_audio: false })
}

fn resize_rgb(rgb: Vec<u8>, from: (u32, u32), to: (u32, u32)) -> Result<Vec<u8>> {
    if from == to {
        return Ok(rgb);
    }
    let image = fileid_image::Image::from_raw(from.0, from.1, fileid_image::Layout::Rgb, rgb).context("Invalid decoded frame")?;
    Ok(image.resize(to.0, to.1, fileid_image::Filter::Triangle).into_data())
}

/// Motion-JPEG pictures are all key frames; a VP9 picture is the key frame at or before `seconds`, which can be
/// earlier than the time asked for.
fn own_frame(source: &Path, seconds: f64, size: (u32, u32)) -> Result<Vec<u8>> {
    let info = fileid_video::probe(File::open(source)?).map_err(|error| format_err!("{error}"))?;
    ensure!(matches!(info.track.codec, Codec::Mjpeg | Codec::Vp9), "no in-process decoder for this video");
    let duration = info.track.duration_ns.map_or(0.0, |ns| ns as f64 / 1e9);
    let fraction = if duration > 0.0 { (seconds / duration).clamp(0.0, 1.0) } else { 0.0 };
    let sample = fileid_video::keyframe_near(File::open(source)?, fraction).map_err(|error| format_err!("{error}"))?;
    let frame = fileid_video::decode_keyframe(&sample).map_err(|error| format_err!("{error}"))?;
    resize_rgb(frame.rgb, (frame.width, frame.height), size)
}

fn system_frame(source: &Path, seconds: f64, width: u32, height: u32, #[cfg_attr(windows, allow(unused_variables))] cancelled: &AtomicBool) -> Result<Vec<u8>> {
    let support = frame_support();
    ensure!(support.available, "{}", support.reason);
    #[cfg(windows)]
    return crate::shell::video::frame_at(source, seconds, width, height);
    #[cfg(unix)]
    return crate::shell::gstreamer::frame(source, seconds, width, height, cancelled);
}

/// The picture at `seconds`, scaled to exactly `width` by `height`, as RGB bytes. Motion-JPEG is decoded in process;
/// VP9 goes to the system decoder for the exact frame and falls back to the in-process key frame when there is none.
pub(crate) fn frame_rgb(source: &Path, seconds: f64, width: u32, height: u32, cancelled: &AtomicBool) -> Result<Vec<u8>> {
    ensure!(width > 0 && height > 0 && width <= MAX_FRAME_SIDE && height <= MAX_FRAME_SIDE && seconds.is_finite() && seconds >= 0.0, "Invalid frame request");
    ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
    let codec = File::open(source).ok().and_then(|file| fileid_video::probe(file).ok()).map(|info| info.track.codec);
    if codec == Some(Codec::Mjpeg)
        && let Ok(frame) = own_frame(source, seconds, (width, height))
    {
        return Ok(frame);
    }
    match system_frame(source, seconds, width, height, cancelled) {
        Err(error) if codec == Some(Codec::Vp9) => own_frame(source, seconds, (width, height)).map_err(|_| error),
        result => result,
    }
}

/// 1 fps grayscale signatures for `[start, end)`, keyed by media time.
pub(crate) fn signal_frames(source: &Path, start: f64, end: f64, cancelled: &AtomicBool) -> Result<Vec<(f64, Vec<u8>)>> {
    ensure!(start.is_finite() && end.is_finite() && start >= 0.0 && end > start && end - start <= MAX_DURATION_SECONDS, "Invalid signal interval");
    let (wide, tall) = (SIGNAL_WIDTH * SIGNAL_OVERSAMPLE, SIGNAL_HEIGHT * SIGNAL_OVERSAMPLE);
    let mut frames = Vec::new();
    let mut at = start;
    while at < end {
        let rgb = frame_rgb(source, at, wide as u32, tall as u32, cancelled)?;
        let mut gray = vec![0u8; SIGNAL_WIDTH * SIGNAL_HEIGHT];
        for y in 0..SIGNAL_HEIGHT {
            for x in 0..SIGNAL_WIDTH {
                let mut sum = 0u32;
                for dy in 0..SIGNAL_OVERSAMPLE {
                    for dx in 0..SIGNAL_OVERSAMPLE {
                        let i = ((y * SIGNAL_OVERSAMPLE + dy) * wide + x * SIGNAL_OVERSAMPLE + dx) * 3;
                        sum += (299 * u32::from(rgb[i]) + 587 * u32::from(rgb[i + 1]) + 114 * u32::from(rgb[i + 2])) / 1000;
                    }
                }
                gray[y * SIGNAL_WIDTH + x] = (sum / (SIGNAL_OVERSAMPLE * SIGNAL_OVERSAMPLE) as u32) as u8;
            }
        }
        frames.push((at, gray));
        at += 1.0;
    }
    Ok(frames)
}

fn window(pcm: &audio::Pcm, start: f64, length: f64) -> Vec<i16> {
    let mono = audio::to_mono_16k(pcm);
    let from = ((start * 16_000.0) as usize).min(mono.len());
    let to = (from + (length * 16_000.0) as usize).min(mono.len());
    mono[from..to].to_vec()
}

fn audio_in_matroska(source: &Path, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Option<Vec<i16>>> {
    let file = streams::scan(File::open(source)?, cancelled).map_err(|error| format_err!("{error}"))?;
    let Some(track) = file.tracks.iter().find(|t| t.kind == TrackKind::Audio) else { return Ok(None) };
    match track.codec_id.as_str() {
        "A_FLAC" => flac_track(source, &file, track, start, length, cancelled),
        "A_VORBIS" => vorbis_track(source, &file, track, start, length, cancelled),
        "A_OPUS" => opus_track(source, &file, track, start, length, cancelled),
        "A_MPEG/L3" | "A_MPEG/L2" | "A_MPEG/L1" => {
            let delay = i64::try_from(track.codec_delay_ns).unwrap_or(i64::MAX);
            let packets: Vec<_> = file.packets.iter().filter(|p| p.track == track.number).map(|p| (p.pts_ns.saturating_sub(delay) as f64 / 1e9, p.offset, p.size)).collect();
            mpeg_audio_packets(source, &packets, start, length, cancelled)
        }
        _ => Ok(None),
    }
}

fn flac_track(source: &Path, file: &streams::MatroskaFile, track: &streams::TrackInfo, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Option<Vec<i16>>> {
    let decoder = flac::Decoder::from_matroska_private(&track.codec_private).map_err(|error| format_err!("{error}"))?;
    let mut data = File::open(source)?;
    let lead = 1_000_000_000;
    let (low, high) = (((start * 1e9) as i64).saturating_sub(lead), ((start + length) * 1e9) as i64);
    let (mut samples, mut rate, mut channels, mut first) = (Vec::new(), 0, 1u16, None);
    for packet in file.packets.iter().filter(|p| p.track == track.number && p.pts_ns >= low && p.pts_ns <= high) {
        ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
        let frame = decoder.decode_frame(&read_at(&mut data, packet.offset, packet.size as usize)?).map_err(|error| format_err!("{error}"))?;
        flac::interleave(&frame, &mut samples).map_err(|error| format_err!("{error}"))?;
        (rate, channels) = (frame.sample_rate, frame.channels as u16);
        first.get_or_insert(packet.pts_ns as f64 / 1e9);
    }
    let Some(first) = first else { return Ok(None) };
    Ok(speech_window(&audio::Pcm { sample_rate: rate, channels, samples }, first, start, length))
}

fn vorbis_track(source: &Path, file: &streams::MatroskaFile, track: &streams::TrackInfo, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Option<Vec<i16>>> {
    let mut decoder = vorbis::Decoder::from_matroska_private(&track.codec_private).map_err(|error| format_err!("{error}"))?;
    let mut data = File::open(source)?;
    let lead = 1_000_000_000;
    let (low, high) = (((start * 1e9) as i64).saturating_sub(lead), ((start + length) * 1e9) as i64);
    let (mut samples, mut rate, mut channels, mut first) = (Vec::new(), 0, 1u16, None);
    let mut planes = Vec::new();
    for packet in file.packets.iter().filter(|p| p.track == track.number && p.pts_ns >= low && p.pts_ns <= high) {
        ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
        let bytes = read_at(&mut data, packet.offset, packet.size as usize)?;
        let decoded_before = samples.len();
        planes.resize(decoder.channels(), Vec::new());
        planes.iter_mut().for_each(Vec::clear);
        let Ok(count) = decoder.decode_packet(&bytes, &mut planes) else { continue };
        vorbis::interleave_s16(&planes, 0, count, &mut samples).map_err(|error| format_err!("{error}"))?;
        (rate, channels) = (decoder.sample_rate(), decoder.channels() as u16);
        if samples.len() > decoded_before {
            first.get_or_insert(packet.pts_ns as f64 / 1e9);
        }
    }
    let Some(first) = first else { return Ok(None) };
    Ok(speech_window(&audio::Pcm { sample_rate: rate, channels, samples }, first, start, length))
}

fn opus_track(source: &Path, file: &streams::MatroskaFile, track: &streams::TrackInfo, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Option<Vec<i16>>> {
    let head = opus_stream::Head::parse(&track.codec_private).map_err(|error| format_err!("{error}"))?;
    let delay = i64::try_from(track.codec_delay_ns).unwrap_or(i64::MAX);
    let begin = ((start - OPUS_LEAD_SECONDS) * 1e9) as i64;
    let end = ((start + length) * 1e9) as i64;
    let packets: Vec<_> = file.packets.iter().filter(|p| p.track == track.number).collect();
    let from = packets.iter().rposition(|p| p.pts_ns.saturating_sub(delay) <= begin).unwrap_or(0);
    let mut data = File::open(source)?;
    let mut payloads = Vec::new();
    for packet in packets[from..].iter().take_while(|p| p.pts_ns.saturating_sub(delay) <= end) {
        ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
        payloads.push(read_at(&mut data, packet.offset, packet.size as usize)?);
    }
    let Some(first) = packets.get(from) else { return Ok(None) };
    let pcm = opus_stream::decode_packets(&head, payloads.iter().map(Vec::as_slice)).map_err(|error| format_err!("{error}"))?;
    Ok(speech_window(&pcm, first.pts_ns.saturating_sub(delay) as f64 / 1e9, start, length))
}

/// Decodes the MPEG audio frames of a container track around `[start, start + length)` seconds; `packets` are
/// (presentation seconds, file offset, size) in presentation order.
fn mpeg_audio_packets(source: &Path, packets: &[(f64, u64, u32)], start: f64, length: f64, cancelled: &AtomicBool) -> Result<Option<Vec<i16>>> {
    let from = packets.iter().rposition(|p| p.0 <= start - MPEG_LEAD_SECONDS).unwrap_or(0);
    let Some(first) = packets.get(from) else { return Ok(None) };
    let mut data = File::open(source)?;
    let mut decoder = mp3::Decoder::new();
    let (mut floats, mut format) = (Vec::new(), None);
    for packet in packets[from..].iter().take_while(|p| p.0 <= start + length) {
        ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
        let bytes = read_at(&mut data, packet.1, packet.2 as usize)?;
        format = format.or(decoder.decode_packet(&bytes, &mut floats).map_err(|error| format_err!("{error}"))?);
    }
    let Some(format) = format else { return Ok(None) };
    let pcm = audio::Pcm { sample_rate: format.sample_rate, channels: format.channels as u16, samples: mp3::to_i16(&floats) };
    Ok(speech_window(&pcm, first.0, start, length))
}

fn audio_in_mp4(source: &Path, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Option<Vec<i16>>> {
    let Some(packets) = Movie::open(source)?.mpeg_audio_packets() else { return Ok(None) };
    mpeg_audio_packets(source, &packets, start, length, cancelled)
}

fn opus_in_ogg(data: &[u8], start: f64, length: f64) -> Result<Option<Vec<i16>>> {
    let ogg = opus_stream::read_ogg(data).map_err(|error| format_err!("{error}"))?;
    let rate = f64::from(opus::SAMPLE_RATE);
    let mut starts = Vec::with_capacity(ogg.packets.len());
    let mut at = -i64::from(ogg.head.pre_skip);
    for packet in &ogg.packets {
        starts.push(at);
        at += opus_stream::packet_samples(packet).context("Invalid Opus packet")? as i64;
    }
    let stream_end = ogg.total_samples.map_or(at, |total| total as i64);
    let begin = ((start - OPUS_LEAD_SECONDS) * rate) as i64;
    let end = (((start + length) * rate) as i64).min(stream_end);
    let from = starts.iter().rposition(|&s| s <= begin).unwrap_or(0);
    let to = starts.iter().position(|&s| s >= end).unwrap_or(starts.len());
    if from >= to {
        return Ok(None);
    }
    let pcm = opus_stream::decode_packets(&ogg.head, ogg.packets[from..to].iter().map(Vec::as_slice)).map_err(|error| format_err!("{error}"))?;
    let mut window = speech_window(&pcm, starts[from] as f64 / rate, start, length);
    if let Some(window) = window.as_mut() {
        window.truncate(((stream_end as f64 / rate - start) * 16_000.0).max(0.0) as usize);
    }
    Ok(window.filter(|w| !w.is_empty()))
}

/// The 16 kHz mono samples of `[start, start + length)` seconds from decoded `pcm` whose first sample is at `first` seconds.
///
/// The cut is made in the source samples, so the 16 kHz grid starts at `start` as it does when the whole file is
/// resampled; a few milliseconds of grid-aligned history before it keep the resampling filter warm.
fn speech_window(pcm: &audio::Pcm, first: f64, start: f64, length: f64) -> Option<Vec<i16>> {
    let (rate, channels) = (u64::from(pcm.sample_rate.max(1)), usize::from(pcm.channels.max(1)));
    let skip = (((start - first) * rate as f64).round().max(0.0) as usize).min(pcm.samples.len() / channels);
    let (mut a, mut b) = (rate, 16_000u64);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let (in_step, out_step) = ((rate / a) as usize, (16_000 / a) as usize);
    let steps = (skip / in_step).min((rate as usize / 100).div_ceil(in_step));
    let history = steps * in_step;
    let trimmed = audio::Pcm { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: pcm.samples[(skip - history) * channels..].to_vec() };
    let mono = audio::to_mono_16k(&trimmed);
    let begin = (steps * out_step).min(mono.len());
    let end = (begin + (length * 16_000.0).round() as usize).min(mono.len());
    (begin < end).then(|| mono[begin..end].to_vec())
}

fn read_at(file: &mut File, offset: u64, length: usize) -> Result<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(length as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() == length, "The file ends inside a block");
    Ok(bytes)
}

/// Samples decoded in this process, for the royalty-free formats only.
fn in_process_audio(source: &Path, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Option<Vec<i16>>> {
    let head = read_head(source)?;
    let is_wav = head.starts_with(b"RIFF") && &head[8..12] == b"WAVE";
    let is_ogg = opus_stream::is_ogg(&head);
    let is_mp4 = &head[4..8] == b"ftyp";
    let may_be_mpeg_audio = head.starts_with(b"ID3") || (head[0] == 0xFF && head[1] & 0xE0 == 0xE0);
    if mkv_copy::is_matroska(source) {
        return audio_in_matroska(source, start, length, cancelled);
    }
    if is_mp4 {
        return audio_in_mp4(source, start, length, cancelled);
    }
    if !head.starts_with(b"fLaC") && !is_wav && !is_ogg && !may_be_mpeg_audio {
        return Ok(None);
    }
    too_large(source)?;
    let data = std::fs::read(source)?;
    let is_flac = data[mp3::id3v2_len(&data)..].starts_with(b"fLaC");
    if may_be_mpeg_audio && !is_flac {
        if !mp3::is_mpeg_audio(&data) {
            return Ok(None);
        }
        let layout = mp3::layout(&data).map_err(|error| format_err!("{error}"))?;
        let rate = f64::from(layout.sample_rate);
        let floats = mp3::decode_layout(&layout, &data, (start * rate) as u64, (length * rate).ceil() as u64).map_err(|error| format_err!("{error}"))?;
        let pcm = audio::Pcm { sample_rate: layout.sample_rate, channels: layout.channels as u16, samples: mp3::to_i16(&floats) };
        return Ok(Some(window(&pcm, 0.0, length)));
    }
    if is_ogg && !vorbis::is_ogg_vorbis(&data) {
        return opus_in_ogg(&data, start, length);
    }
    let decode = |from: u64, count: u64| match (is_wav, is_ogg) {
        (true, _) => wav::decode(&data, from, count),
        (_, true) => vorbis::decode(&data, from, count),
        _ => flac::decode(&data, from, count),
    };
    let rate = decode(0, 0).map_err(|error| format_err!("{error}"))?.sample_rate;
    let pcm = decode((start * f64::from(rate)) as u64, (length * f64::from(rate)).ceil() as u64).map_err(|error| format_err!("{error}"))?;
    Ok(Some(window(&pcm, 0.0, length)))
}

/// A 16 kHz mono 16-bit WAVE file of `[start, start + length)` seconds of the first audio stream.
pub(crate) fn audio_wav(source: &Path, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Vec<u8>> {
    ensure!(start.is_finite() && start >= 0.0 && length.is_finite() && length > 0.0 && length <= 600.0, "Invalid audio interval");
    let samples = match in_process_audio(source, start, length, cancelled) {
        Ok(Some(samples)) => samples,
        Ok(None) | Err(_) => {
            let support = audio_support();
            ensure!(support.available, "{}", support.reason);
            #[cfg(windows)]
            let decoded = crate::shell::mf_media::audio_16k_mono(source, start, length, cancelled);
            #[cfg(unix)]
            let decoded = crate::shell::gstreamer::audio_16k_mono(source, start, length, cancelled);
            decoded?
        }
    };
    ensure!(!samples.is_empty(), "No audio was decoded at that time");
    Ok(wav::encode_mono_16(&samples, 16_000))
}

/// Writes the proxy copy at `output` (the path must not exist) in this computer's proxy format.
pub(crate) fn proxy(source: &Path, output: &Path, max_dimension: u32, cancelled: &AtomicBool) -> Result<()> {
    let (_, support) = proxy_support();
    ensure!(support.available, "{}", support.reason);
    #[cfg(windows)]
    return crate::shell::mf_media::encode_proxy(source, output, max_dimension, cancelled);
    #[cfg(unix)]
    {
        let info = probe(source)?;
        let has_audio = info.has_audio;
        crate::shell::gstreamer::encode_webm_proxy(source, output, max_dimension, info.width, info.height, has_audio, cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("fileid-native-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn make(&self, name: &str, video: bool, codecs: &[&str]) -> Option<PathBuf> {
            Command::new("ffmpeg").arg("-version").output().ok()?;
            let out = self.0.join(name);
            let mut command = Command::new("ffmpeg");
            command.args(["-v", "error", "-y"]);
            if video {
                command.args(["-f", "lavfi", "-i", "testsrc2=size=160x96:rate=10:duration=4"]);
            }
            command.args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100:duration=4"]);
            let status = command.args(codecs).arg(&out).status().unwrap();
            assert!(status.success(), "ffmpeg could not make {name}");
            Some(out)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn rms(samples: &[i16]) -> f64 {
        (samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    }

    fn samples_of(wav_bytes: &[u8]) -> Vec<i16> {
        wav::decode(wav_bytes, 0, u64::MAX).unwrap().samples
    }

    #[test]
    fn containers_are_probed_in_process_for_duration_size_and_sound() {
        let scratch = Scratch::new("probe");
        let Some(mp4) = scratch.make("a.mp4", true, &["-c:v", "h264", "-c:a", "aac", "-shortest"]) else { return };
        let mkv = scratch.make("a.mkv", true, &["-c:v", "libvpx-vp9", "-c:a", "libopus", "-shortest"]).unwrap();
        let avi = scratch.make("a.avi", true, &["-c:v", "mjpeg", "-an"]).unwrap();
        for (path, audio) in [(&mp4, true), (&mkv, true), (&avi, false)] {
            let probe = probe(path).unwrap();
            assert_eq!((probe.width, probe.height, probe.has_audio), (160, 96, audio), "{}", path.display());
            assert!((probe.duration - 4.0).abs() < 0.3, "{}: {}", path.display(), probe.duration);
        }
        assert!(probe(&scratch.0.join("missing.mp4")).is_err());
    }

    fn ebml_vint(n: u64) -> Vec<u8> {
        let len = (1..=8).find(|l| n < (1u64 << (7 * l)) - 1).unwrap();
        (n | (1u64 << (7 * len))).to_be_bytes()[8 - len..].to_vec()
    }

    fn ebml_el(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend(ebml_vint(payload.len() as u64));
        out.extend(payload);
        out
    }

    fn ebml_uint(id: &[u8], value: u64) -> Vec<u8> {
        ebml_el(id, &value.to_be_bytes())
    }

    fn synthetic_mkv(duration_ms: Option<f64>, video: bool, audio: bool, roll: Option<f64>, tail: &[u8]) -> Vec<u8> {
        let mut info = ebml_uint(&[0x2A, 0xD7, 0xB1], 1_000_000);
        if let Some(ms) = duration_ms {
            info.extend(ebml_el(&[0x44, 0x89], &ms.to_be_bytes()));
        }
        let mut track_entries = Vec::new();
        if video {
            let mut entry = ebml_uint(&[0xD7], 1);
            entry.extend(ebml_uint(&[0x83], 1));
            entry.extend(ebml_el(&[0x86], b"V_MPEG4/ISO/AVC"));
            let mut vid = ebml_uint(&[0xB0], 1920);
            vid.extend(ebml_uint(&[0xBA], 1080));
            if let Some(degrees) = roll {
                vid.extend(ebml_el(&[0x76, 0x70], &ebml_el(&[0x76, 0x75], &degrees.to_be_bytes())));
            }
            entry.extend(ebml_el(&[0xE0], &vid));
            track_entries.extend(ebml_el(&[0xAE], &entry));
        }
        if audio {
            let mut entry = ebml_uint(&[0xD7], 2);
            entry.extend(ebml_uint(&[0x83], 2));
            entry.extend(ebml_el(&[0x86], b"A_OPUS"));
            track_entries.extend(ebml_el(&[0xAE], &entry));
        }
        let mut segment = ebml_el(&[0x15, 0x49, 0xA9, 0x66], &info);
        segment.extend(ebml_el(&[0x16, 0x54, 0xAE, 0x6B], &track_entries));
        segment.extend(tail);

        let mut file = ebml_el(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_el(&[0x42, 0x82], b"matroska"));
        file.extend([0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        file.extend(segment);
        file
    }

    #[test]
    fn matroska_probe_reads_headers_without_scanning_clusters_and_falls_back_when_duration_is_missing() {
        let scratch = Scratch::new("mkv-header-probe");
        // Huge declared cluster (28 GiB) truncated right after its header: full cluster scan would fail.
        let mut truncated_huge_cluster = vec![0x1F, 0x43, 0xB6, 0x75];
        truncated_huge_cluster.extend(ebml_vint(28u64 << 30));
        truncated_huge_cluster.extend([0xFF, 0x00, 0xFF]);

        let with_audio = scratch.0.join("movie.mkv");
        std::fs::write(&with_audio, synthetic_mkv(Some(5_400_000.0), true, true, None, &truncated_huge_cluster)).unwrap();
        let probed = probe(&with_audio).unwrap();
        assert_eq!((probed.width, probed.height, probed.has_audio), (1920, 1080, true));
        assert!((probed.duration - 5400.0).abs() < 1e-6);

        let rotated_silent = scratch.0.join("rotated.mkv");
        std::fs::write(&rotated_silent, synthetic_mkv(Some(12_500.0), true, false, Some(-90.0), &truncated_huge_cluster)).unwrap();
        let probed = probe(&rotated_silent).unwrap();
        assert_eq!((probed.width, probed.height, probed.has_audio), (1080, 1920, false));
        assert!((probed.duration - 12.5).abs() < 1e-6);

        let audio_only = scratch.0.join("audio-only.mkv");
        std::fs::write(&audio_only, synthetic_mkv(Some(30_000.0), false, true, None, &truncated_huge_cluster)).unwrap();
        assert!(probe(&audio_only).is_err());

        // Unfinalized MKV lacking Duration in Info: falls back to full scan to compute duration from packets.
        let mut cluster_body = ebml_uint(&[0xE7], 0);
        // Video keyframes at t = 0 ms and t = 1000 ms (track 1), audio packets at t = 0 ms and t = 1000 ms (track 2).
        for &(track_vint, ts_ms) in &[(0x81u8, 0u16), (0x82u8, 0u16), (0x81u8, 1000u16), (0x82u8, 1000u16)] {
            let mut block = vec![track_vint, (ts_ms >> 8) as u8, ts_ms as u8, 0x80, 0xAA, 0xBB];
            if track_vint == 0x81 {
                block.push(0xCC);
            }
            cluster_body.extend(ebml_el(&[0xA3], &block));
        }
        let valid_cluster = ebml_el(&[0x1F, 0x43, 0xB6, 0x75], &cluster_body);
        let unfinalized = scratch.0.join("live.mkv");
        std::fs::write(&unfinalized, synthetic_mkv(None, true, true, None, &valid_cluster)).unwrap();
        let probed = probe(&unfinalized).unwrap();
        assert_eq!((probed.width, probed.height, probed.has_audio), (1920, 1080, true));
        assert!((probed.duration - 2.0).abs() < 1e-6);
    }

    #[test]
    fn royalty_free_audio_formats_decode_to_speech_audio_without_any_system_decoder() {
        let scratch = Scratch::new("audio");
        let Some(flac_file) = scratch.make("a.flac", false, &["-c:a", "flac"]) else { return };
        let wav_file = scratch.make("a.wav", false, &["-c:a", "pcm_s16le"]).unwrap();
        let mkv = scratch.make("a.mkv", true, &["-c:v", "h264", "-c:a", "flac", "-shortest"]).unwrap();
        let vorbis = ["-af", "pan=stereo|c0=c0|c1=c0", "-c:a", "vorbis", "-strict", "-2"];
        let ogg = scratch.make("a.ogg", false, &vorbis).unwrap();
        let vorbis_mkv = scratch.make("v.mkv", true, &[&["-c:v", "h264"], &vorbis[..], &["-shortest"]].concat()).unwrap();
        let vorbis_webm = scratch.make("v.webm", true, &[&["-c:v", "libvpx"], &vorbis[..], &["-shortest"]].concat()).unwrap();
        for path in [&flac_file, &wav_file, &mkv, &ogg, &vorbis_mkv, &vorbis_webm] {
            let wav_bytes = audio_wav(path, 1.0, 2.0, &never()).unwrap();
            assert_eq!(&wav_bytes[..4], b"RIFF");
            let samples = samples_of(&wav_bytes);
            assert!((samples.len() as i64 - 32_000).abs() <= 1_700, "{}: {}", path.display(), samples.len());
            let level = rms(&samples[1000..samples.len() - 1000]);
            assert!(level > 2_600.0 && level < 3_200.0, "{}: {level}", path.display());
        }
        assert!(audio_wav(&flac_file, 0.0, 700.0, &never()).is_err());
    }

    fn ffmpeg_speech(path: &Path, channels: u16, rate: u32) -> Vec<i16> {
        let out = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(path).args(["-f", "s16le", "-acodec", "pcm_s16le", "-"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let samples = out.stdout.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        audio::to_mono_16k(&audio::Pcm { sample_rate: rate, channels, samples })
    }

    #[test]
    fn mp3_in_files_matroska_and_mp4_decodes_in_process_to_what_ffmpeg_gives() {
        let scratch = Scratch::new("mp3");
        let Some(mp3_file) = scratch.make("a.mp3", false, &["-c:a", "libmp3lame", "-b:a", "96k"]) else { return };
        let tagged = scratch.make("t.mp3", false, &["-c:a", "libmp3lame", "-b:a", "64k", "-ar", "22050", "-id3v2_version", "3", "-metadata", "title=Speech"]).unwrap();
        let mkv = scratch.make("a.mkv", true, &["-c:v", "h264", "-c:a", "libmp3lame", "-b:a", "128k", "-shortest"]).unwrap();
        let mp4 = scratch.make("a.mp4", true, &["-c:v", "h264", "-c:a", "libmp3lame", "-b:a", "128k", "-shortest"]).unwrap();
        for (path, rate) in [(&mp3_file, 44_100), (&tagged, 22_050), (&mkv, 44_100), (&mp4, 44_100)] {
            let reference = ffmpeg_speech(path, 1, rate);
            for (start, length) in [(0.0, 3.5), (1.0, 2.0), (2.7, 1.0)] {
                let ours = in_process_audio(path, start, length, &never()).unwrap().unwrap_or_else(|| panic!("{} was not decoded in process", path.display()));
                let from = (start * 16_000.0) as usize;
                let want = &reference[from.min(reference.len())..((from + (length * 16_000.0) as usize).min(reference.len()))];
                assert!((ours.len() as i64 - want.len() as i64).abs() <= 400, "{}: {start}+{length}: {} vs {}", path.display(), ours.len(), want.len());
                let n = ours.len().min(want.len());
                let closest = (-400i64..=400)
                    .step_by(1)
                    .filter(|shift| shift.unsigned_abs() as usize + 64 < n)
                    .map(|shift| {
                        (64..n - 64)
                            .filter_map(|i| usize::try_from(i as i64 + shift).ok().filter(|j| *j < want.len()).map(|j| (i32::from(ours[i]) - i32::from(want[j])).abs()))
                            .max()
                            .unwrap_or(i32::MAX)
                    })
                    .min()
                    .unwrap();
                assert!(closest <= 8, "{}: {start}+{length}: largest difference {closest}", path.display());
            }
            let wav_bytes = audio_wav(path, 1.0, 2.0, &never()).unwrap();
            assert!((samples_of(&wav_bytes).len() as i64 - 32_000).abs() <= 400);
        }
    }

    fn libopus_speech(path: &Path) -> Vec<i16> {
        let out = Command::new("ffmpeg")
            .args(["-v", "error", "-c:a", "libopus", "-i"])
            .arg(path)
            .args(["-ac", "1", "-ar", "48000", "-f", "s16le", "-"])
            .output()
            .unwrap();
        assert!(out.status.success());
        let samples = out.stdout.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        audio::to_mono_16k(&audio::Pcm { sample_rate: 48_000, channels: 1, samples })
    }

    #[test]
    fn opus_in_ogg_webm_and_matroska_decodes_in_process_to_what_libopus_gives() {
        let scratch = Scratch::new("opus");
        let Some(ogg) = scratch.make("a.opus", false, &["-c:a", "libopus", "-b:a", "48k"]) else { return };
        let webm = scratch.make("a.webm", true, &["-c:v", "libvpx-vp9", "-c:a", "libopus", "-shortest"]).unwrap();
        let mkv = scratch.make("a.mkv", true, &["-c:v", "h264", "-c:a", "libopus", "-b:a", "24k", "-shortest"]).unwrap();
        for path in [&ogg, &webm, &mkv] {
            let reference = libopus_speech(path);
            for (start, length) in [(0.0, 4.0), (1.0, 2.0), (2.7, 1.0), (3.5, 5.0)] {
                let ours = in_process_audio(path, start, length, &never()).unwrap().unwrap();
                let from = (start * 16_000.0) as usize;
                let want = &reference[from.min(reference.len())..((from + (length * 16_000.0) as usize).min(reference.len()))];
                let exact = path.extension().is_some_and(|e| e == "opus");
                let length_slack = if exact { 2 } else { 400 };
                assert!((ours.len() as i64 - want.len() as i64).abs() <= length_slack, "{}: {start}+{length}: {} vs {}", path.display(), ours.len(), want.len());
                let edge = 24;
                let n = ours.len().min(want.len()) - 2 * edge - 16;
                let slack = if exact { 0 } else { 16 };
                let closest = (-slack..=slack)
                    .map(|shift: i64| {
                        (0..n).map(|i| (i32::from(ours[edge + 16 + i]) - i32::from(want[(edge as i64 + 16 + i as i64 + shift) as usize])).abs()).max().unwrap()
                    })
                    .min()
                    .unwrap();
                assert!(closest <= 3, "{}: {start}+{length}: largest difference {closest}", path.display());
            }
            let wav_bytes = audio_wav(path, 1.0, 2.0, &never()).unwrap();
            assert!((samples_of(&wav_bytes).len() as i64 - 32_000).abs() <= 2);
        }
    }

    #[test]
    fn hostile_opus_files_fail_or_decode_without_panicking() {
        let scratch = Scratch::new("opus-hostile");
        let Some(ogg) = scratch.make("h.opus", false, &["-c:a", "libopus", "-b:a", "32k", "-t", "2"]) else { return };
        let webm = scratch.make("h.webm", true, &["-c:v", "libvpx-vp9", "-c:a", "libopus", "-t", "2"]).unwrap();
        for path in [ogg, webm] {
            let original = std::fs::read(&path).unwrap();
            let mut seed = 0x9E37_79B9_7F4A_7C15u64;
            let mut next = move || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed
            };
            for round in 0..150 {
                let mut bytes = original.clone();
                if round % 5 == 0 {
                    bytes.truncate((next() as usize) % bytes.len());
                }
                for _ in 0..=round % 8 {
                    let at = (next() as usize) % bytes.len().min(if round % 2 == 0 { 400 } else { usize::MAX });
                    bytes[at] = if round % 3 == 0 { 0xFF } else { next() as u8 };
                }
                let hostile = path.with_file_name(format!("m{round}.{}", path.extension().unwrap().to_str().unwrap()));
                std::fs::write(&hostile, &bytes).unwrap();
                let _ = in_process_audio(&hostile, 0.5, 1.0, &never());
                let _ = in_process_audio(&hostile, 1e12, 1e9, &never());
            }
        }
    }

    #[test]
    fn motion_jpeg_frames_and_signal_frames_come_from_this_process() {
        let scratch = Scratch::new("mjpeg");
        let Some(avi) = scratch.make("a.avi", true, &["-c:v", "mjpeg", "-q:v", "3", "-an"]) else { return };
        let frame = frame_rgb(&avi, 2.0, 80, 48, &never()).unwrap();
        assert_eq!(frame.len(), 80 * 48 * 3);
        let reference = Command::new("ffmpeg")
            .args(["-v", "error", "-ss", "2", "-i"])
            .arg(&avi)
            .args(["-frames:v", "1", "-vf", "scale=80:48", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
            .output()
            .unwrap()
            .stdout;
        let difference = frame.iter().zip(&reference).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).sum::<i32>() as f64 / frame.len() as f64;
        assert!(difference < 25.0, "mean difference {difference}");
        let signals = signal_frames(&avi, 0.0, 3.0, &never()).unwrap();
        assert_eq!(signals.iter().map(|(t, _)| *t).collect::<Vec<_>>(), [0.0, 1.0, 2.0]);
        assert!(signals.iter().all(|(_, pixels)| pixels.len() == SIGNAL_WIDTH * SIGNAL_HEIGHT));
        assert_ne!(signals[0].1, signals[2].1);
        assert!(frame_rgb(&avi, 2.0, 80, 48, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn a_vp9_frame_is_the_key_frame_at_or_before_the_time_asked_for() {
        let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/own-video-media/vp9.webm");
        let at = |seconds: f64| own_frame(&clip, seconds, (80, 48)).unwrap();
        assert_eq!(at(1.05).len(), 80 * 48 * 3);
        assert_eq!(at(1.05), at(1.45));
        assert_ne!(at(1.45), at(1.55));
        assert_ne!(at(0.0), at(1.05));
        let frame = frame_rgb(&clip, 1.2, 80, 48, &never()).unwrap();
        assert!(frame.iter().any(|b| *b != frame[0]));
    }

    #[test]
    fn where_the_system_can_decode_h264_frames_and_speech_come_out_right() {
        let scratch = Scratch::new("system-decode");
        let Some(mp4) = scratch.make("a.mp4", true, &["-c:v", "h264", "-c:a", "aac", "-shortest"]) else { return };
        if frame_support().available {
            let frame = frame_rgb(&mp4, 2.0, 80, 48, &never()).unwrap();
            assert_eq!(frame.len(), 80 * 48 * 3);
            assert!(frame.iter().any(|b| *b != frame[0]));
            assert_eq!(signal_frames(&mp4, 0.0, 2.0, &never()).unwrap().len(), 2);
        }
        if audio_support().available {
            let samples = samples_of(&audio_wav(&mp4, 1.0, 2.0, &never()).unwrap());
            assert!((samples.len() as i64 - 32_000).abs() <= 1_700, "{}", samples.len());
            let level = rms(&samples[1000..samples.len() - 1000]);
            assert!(level > 2_000.0 && level < 3_800.0, "{level}");
        }
    }

    #[test]
    fn where_the_system_can_encode_a_proxy_it_is_small_and_in_the_advertised_codecs() {
        use super::super::media_recipes::MediaRuntime;
        let scratch = Scratch::new("system-proxy");
        let Some(mp4) = scratch.make("a.mp4", true, &["-c:v", "h264", "-c:a", "aac", "-s", "1280x720", "-shortest"]) else { return };
        let (format, support) = proxy_support();
        if !support.available {
            return;
        }
        let out = scratch.0.join(format!("proxy.{format}"));
        proxy(&mp4, &out, 640, &never()).unwrap();
        let probe = super::super::mp4_copy::CopyRuntime.probe(&out).unwrap();
        let (video, audio) = if format == "webm" { ("vp9", "opus") } else { ("h264", "aac") };
        assert_eq!((probe.video_codec.as_deref(), probe.audio_codec.as_deref()), (Some(video), Some(audio)));
        assert!(probe.width.max(probe.height) <= 640.0 && probe.width.max(probe.height) >= 600.0, "{}x{}", probe.width, probe.height);
        assert!((probe.duration - 4.0).abs() < 0.5, "{}", probe.duration);
    }

    #[test]
    fn absurd_frame_and_interval_requests_are_refused_before_any_decoder_runs() {
        let never = AtomicBool::new(false);
        let missing = Path::new("missing.mp4");
        assert_eq!(frame_rgb(missing, 0.0, MAX_FRAME_SIDE + 1, 8, &never).unwrap_err().to_string(), "Invalid frame request");
        assert_eq!(signal_frames(missing, 0.0, MAX_DURATION_SECONDS + 1.0, &never).unwrap_err().to_string(), "Invalid signal interval");
        assert!(signal_frames(missing, f64::NAN, 5.0, &never).is_err());
    }

    #[test]
    fn what_needs_a_system_decoder_says_why_when_none_is_there() {
        let scratch = Scratch::new("system");
        let Some(mp4) = scratch.make("a.mp4", true, &["-c:v", "h264", "-c:a", "aac", "-shortest"]) else { return };
        let (frames, audio, (format, proxy)) = (frame_support(), audio_support(), proxy_support());
        assert!(!frames.reason.is_empty() && !audio.reason.is_empty() && !proxy.reason.is_empty());
        assert_eq!(format, if cfg!(windows) { "mp4" } else { "webm" });
        if !frames.available {
            assert_eq!(frame_rgb(&mp4, 1.0, 32, 18, &never()).unwrap_err().to_string(), frames.reason);
        }
        if !audio.available {
            assert_eq!(audio_wav(&mp4, 0.0, 1.0, &never()).unwrap_err().to_string(), audio.reason);
        }
        if !proxy.available {
            assert_eq!(super::proxy(&mp4, &scratch.0.join("p.webm"), 640, &never()).unwrap_err().to_string(), proxy.reason);
        }
    }
}
