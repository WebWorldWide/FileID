//! A Matroska or WebM file seen as an MP4 movie, so the MP4 writer can copy its packets without decoding them: H.264,
//! HEVC and AV1 video with AAC, Opus or MP3 audio.
//!
//! Matroska stores presentation times only. Decode times come from sorting them: the k-th packet in decode order gets
//! the k-th smallest presentation time, and an edit list start covers the reordering delay. A track's codec delay is
//! subtracted from its timestamps, as Matroska requires, and what lands before time zero (encoder priming) is skipped
//! by the edit list.

use super::{Buf, CopySpec, Container, FourCc, Kind, Movie, Sample, Track, IDENTITY, matrix_for};
use crate::commands::mkv_copy;
use crate::util::error::{bail, ensure, Context, Result};
use fileid_video::demux::matroska::streams::{MatroskaFile, PacketRef, TrackInfo, TrackKind};

const MOVIE_TIMESCALE: u32 = 1000;
const VIDEO_TIMESCALE: u32 = 90_000;
const NANOS: f64 = 1e9;
const SNAP_NS: f64 = 1_500_000.0;
const AAC_FRAMES: [f64; 2] = [1024.0, 2048.0];
const MP3_FRAMES: [f64; 2] = [1152.0, 576.0];
const OPUS_FRAMES_NS: [f64; 6] = [2_500_000.0, 5_000_000.0, 10_000_000.0, 20_000_000.0, 40_000_000.0, 60_000_000.0];
const OPUS_HEAD_FIXED: usize = 19;
const MP4A_MAX_RATE: f64 = 65_535.0;
const UND: u16 = 0x55C4;

struct Timed {
    base_ns: f64,
    media_time: i64,
    samples: Vec<Sample>,
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    crate::util::sort::sort_by(&mut values, f64::total_cmp);
    values.get(values.len() / 2).copied()
}

fn nearest(value: f64, options: &[f64]) -> f64 {
    options.iter().copied().min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs())).unwrap_or(value)
}

fn grid_step_ns(info: &TrackInfo, packets: &[&PacketRef]) -> Option<f64> {
    if info.default_duration_ns > 0 {
        return Some(info.default_duration_ns as f64);
    }
    if info.kind != TrackKind::Audio {
        return None;
    }
    let mut times: Vec<i64> = packets.iter().map(|p| p.pts_ns).collect();
    times.sort_unstable();
    let gap = median(times.windows(2).map(|pair| (pair[1] - pair[0]) as f64).collect())?;
    let per_second = info.sample_rate / NANOS;
    match info.codec_id.as_str() {
        id if id.starts_with("A_AAC") => Some(nearest(gap * per_second, &AAC_FRAMES) / per_second),
        "A_MPEG/L3" => Some(nearest(gap * per_second, &MP3_FRAMES) / per_second),
        "A_OPUS" => Some(nearest(gap, &OPUS_FRAMES_NS)).filter(|step| (step - gap).abs() <= SNAP_NS),
        _ => None,
    }
}

fn snapped_times(packets: &[&PacketRef], step: Option<f64>) -> Vec<f64> {
    let mut order: Vec<usize> = (0..packets.len()).collect();
    crate::util::sort::sort_by_key(&mut order, |&i| packets[i].pts_ns);
    let mut snapped = vec![0.0; packets.len()];
    let mut origin = f64::NAN;
    for i in order {
        let time = packets[i].pts_ns as f64;
        snapped[i] = match step {
            Some(step) if origin.is_finite() => {
                let candidate = origin + ((time - origin) / step).round() * step;
                if (time - candidate).abs() <= SNAP_NS {
                    candidate
                } else {
                    origin = time;
                    time
                }
            }
            _ => {
                origin = time;
                time
            }
        };
    }
    snapped
}

fn timed(info: &TrackInfo, packets: &[&PacketRef], timescale: u32) -> Result<Timed> {
    ensure!(!packets.is_empty(), "A track has no samples");
    let step = grid_step_ns(info, packets);
    let scale = f64::from(timescale) / NANOS;
    let delay_ns = info.codec_delay_ns as f64;
    let presentation: Vec<i64> = snapped_times(packets, step).iter().map(|ns| ((ns - delay_ns) * scale).round() as i64).collect();
    let mut decode = presentation.clone();
    decode.sort_unstable();
    let base = decode[0];
    let delay = presentation.iter().zip(&decode).map(|(p, d)| d - p).max().unwrap_or(0).max(0);
    let fallback = step.map_or(0, |step| (step * scale).round() as i64);
    let mut samples = Vec::with_capacity(packets.len());
    for (index, packet) in packets.iter().enumerate() {
        let next = decode.get(index + 1).map(|next| next - decode[index]);
        let length = next.unwrap_or_else(|| packet.duration_ns.map_or(fallback, |ns| (ns as f64 * scale).round() as i64));
        let length = if length == 0 && next.is_none() { samples.last().map_or(1, |s: &Sample| i64::from(s.dur)) } else { length };
        samples.push(Sample {
            offset: packet.offset,
            size: packet.size,
            dts: decode[index] - base,
            cts_off: i32::try_from(presentation[index] - decode[index] + delay).context("A timestamp is out of range")?,
            dur: u32::try_from(length).context("A timestamp is out of range")?,
            sync: info.kind == TrackKind::Audio || packet.key,
        });
    }
    ensure!(info.kind == TrackKind::Audio || samples[0].sync, "The video does not start at a keyframe");
    Ok(Timed { base_ns: base as f64 / scale, media_time: delay, samples })
}

fn language(code: &str) -> u16 {
    let letters = code.as_bytes();
    if letters.len() != 3 || !letters.iter().all(u8::is_ascii_lowercase) {
        return UND;
    }
    letters.iter().fold(0u16, |packed, letter| (packed << 5) | u16::from(letter - 0x60))
}

fn descriptor(b: &mut Buf, tag: u8, body: impl FnOnce(&mut Buf)) {
    b.0.push(tag);
    let at = b.0.len();
    b.zeros(4);
    body(b);
    let length = (b.0.len() - at - 4) as u32;
    for (i, slot) in b.0[at..at + 4].iter_mut().enumerate() {
        *slot = ((length >> (7 * (3 - i))) & 0x7f) as u8 | if i < 3 { 0x80 } else { 0 };
    }
}

fn esds(b: &mut Buf, object_type: u8, config: &[u8], bits_per_second: u32) {
    b.full(b"esds", 0, 0, |b| {
        descriptor(b, 0x03, |b| {
            b.u16(0);
            b.0.push(0);
            descriptor(b, 0x04, |b| {
                b.0.push(object_type);
                b.0.push(0x15);
                b.zeros(3);
                b.u32(bits_per_second);
                b.u32(bits_per_second);
                if !config.is_empty() {
                    descriptor(b, 0x05, |b| b.bytes(config));
                }
            });
            descriptor(b, 0x06, |b| b.0.push(2));
        });
    });
}

fn video_entry(info: &TrackInfo) -> Result<(String, Vec<u8>)> {
    ensure!(u16::try_from(info.width).is_ok() && u16::try_from(info.height).is_ok(), "Unsupported media duration or dimensions.");
    let private = &info.codec_private;
    let (codec, fourcc, config_box, valid): (&str, FourCc, FourCc, bool) = match info.codec_id.as_str() {
        "V_MPEG4/ISO/AVC" => ("h264", if private.get(5).is_some_and(|sets| sets & 0x1f != 0) { *b"avc1" } else { *b"avc3" }, *b"avcC", private.len() >= 7 && private[0] == 1),
        "V_MPEGH/ISO/HEVC" => ("hevc", if private.get(22).is_some_and(|arrays| *arrays >= 3) { *b"hvc1" } else { *b"hev1" }, *b"hvcC", private.len() >= 23 && private[0] == 1),
        "V_AV1" => ("av1", *b"av01", *b"av1C", private.len() >= 4 && private[0] == 0x81),
        other => bail!("Copying {} from MKV or WebM into MP4 or MOV is not supported.", other.trim_start_matches("V_").to_ascii_lowercase()),
    };
    ensure!(valid, "The video's codec configuration is missing or invalid.");
    let mut b = Buf(Vec::new());
    b.boxed(&fourcc, |b| {
        b.zeros(6);
        b.u16(1);
        b.zeros(16);
        b.u16(info.width as u16);
        b.u16(info.height as u16);
        b.u32(0x0048_0000);
        b.u32(0x0048_0000);
        b.u32(0);
        b.u16(1);
        b.zeros(32);
        b.u16(0x18);
        b.u16(0xFFFF);
        b.boxed(&config_box, |b| b.bytes(private));
    });
    Ok((codec.into(), b.0))
}

fn opus_config(head: &[u8], channels: u16) -> Result<Vec<u8>> {
    ensure!(head.len() >= OPUS_HEAD_FIXED && head.starts_with(b"OpusHead"), "The Opus configuration is invalid.");
    ensure!(head[18] == 0 || head.len() >= OPUS_HEAD_FIXED + 2 + usize::from(channels), "The Opus configuration is invalid.");
    let mut b = Buf(Vec::new());
    b.0.push(0);
    b.0.push(head[9]);
    b.u16(u16::from_le_bytes([head[10], head[11]]));
    b.u32(u32::from_le_bytes(head[12..16].try_into()?));
    b.u16(u16::from_le_bytes([head[16], head[17]]));
    b.0.push(head[18]);
    b.bytes(&head[OPUS_HEAD_FIXED..]);
    Ok(b.0)
}

fn audio_entry(info: &TrackInfo, bits_per_second: u32) -> Result<(String, Vec<u8>)> {
    let rate = info.sample_rate.round();
    ensure!((1.0..=MP4A_MAX_RATE).contains(&rate), "This audio's sample rate cannot be stored in an MP4 sample entry.");
    let channels = info.channels.clamp(1, u32::from(u16::MAX)) as u16;
    let private = &info.codec_private;
    let (codec, fourcc) = match info.codec_id.as_str() {
        id if id.starts_with("A_AAC") => ("aac", *b"mp4a"),
        "A_MPEG/L3" => ("mp3", *b"mp4a"),
        "A_OPUS" => ("opus", *b"Opus"),
        other => bail!("Copying {} from MKV or WebM into MP4 or MOV is not supported.", other.trim_start_matches("A_").to_ascii_lowercase()),
    };
    ensure!(codec != "aac" || !private.is_empty(), "Missing AAC configuration");
    let opus = if codec == "opus" { opus_config(private, channels)? } else { Vec::new() };
    let mut b = Buf(Vec::new());
    b.boxed(&fourcc, |b| {
        b.zeros(6);
        b.u16(1);
        b.zeros(8);
        b.u16(channels);
        b.u16(16);
        b.zeros(4);
        b.u32((if codec == "opus" { 48_000 } else { rate as u32 }) << 16);
        match codec {
            "aac" => esds(b, 0x40, private, bits_per_second),
            "mp3" => esds(b, 0x6b, &[], bits_per_second),
            _ => b.boxed(b"dOps", |b| b.bytes(&opus)),
        }
    });
    Ok((codec.into(), b.0))
}

fn stsd(entry: &[u8]) -> Vec<u8> {
    let mut b = Buf(Vec::new());
    b.u32(0);
    b.u32(1);
    b.bytes(entry);
    b.0
}

fn track(info: &TrackInfo, packets: &[&PacketRef], container: Container) -> Result<(Track, f64)> {
    let video = info.kind == TrackKind::Video;
    let timescale = if video { VIDEO_TIMESCALE } else if info.codec_id == "A_OPUS" { 48_000 } else { info.sample_rate.round().clamp(1.0, f64::from(u32::MAX)) as u32 };
    let timed = timed(info, packets, timescale)?;
    let matrix = if video {
        let quarter = mkv_copy::clockwise_of_roll(info.roll_degrees).context("This video is rotated by an angle other than a quarter turn, which MP4 cannot store.")?;
        matrix_for(quarter)
    } else {
        IDENTITY
    };
    let length: u64 = timed.samples.iter().map(|s| u64::from(s.dur)).sum();
    let bytes: u64 = timed.samples.iter().map(|s| u64::from(s.size)).sum();
    let bits_per_second = u32::try_from(bytes * 8 * u64::from(timescale) / length.max(1)).unwrap_or(0);
    let (codec, entry) = if video { video_entry(info)? } else { audio_entry(info, bits_per_second)? };
    let (container_name, allowed): (&str, &[&str]) = match container {
        Container::Mp4 => ("MP4", &["h264", "hevc", "av1", "aac", "opus", "mp3"]),
        Container::Mov => ("MOV", &["h264", "hevc", "aac"]),
        Container::M4a => ("M4A", &["aac"]),
    };
    ensure!(
        allowed.contains(&codec.as_str()),
        "{container_name} files cannot carry {} without re-encoding, which this recipe does not do.",
        codec.to_uppercase()
    );
    Ok((
        Track {
            id: info.number as u32,
            kind: if video { Kind::Video } else { Kind::Audio },
            timescale,
            samples: timed.samples,
            matrix,
            width: info.width,
            height: info.height,
            stsd: stsd(&entry),
            codec,
            hdr: info.hdr,
            lang: language(&info.language),
            empty: 0,
            media_time: timed.media_time,
            segment: None,
        },
        timed.base_ns,
    ))
}

pub(super) fn movie(file: &MatroskaFile, spec: &CopySpec) -> Result<Movie> {
    let first = |kind| file.tracks.iter().find(|t| t.kind == kind);
    let video = first(TrackKind::Video).filter(|_| spec.keep_video);
    let audio = first(TrackKind::Audio).filter(|_| spec.keep_audio);
    ensure!(video.is_some() || audio.is_some(), "There is nothing to copy");
    let mut built = Vec::new();
    for info in video.into_iter().chain(audio) {
        let packets: Vec<&PacketRef> = file.packets.iter().filter(|p| p.track == info.number).collect();
        built.push(track(info, &packets, spec.container)?);
    }
    let earliest = built.iter().map(|(_, base)| *base).fold(f64::INFINITY, f64::min);
    let origin = earliest.max(0.0);
    let mut tracks = Vec::new();
    for (mut track, base) in built {
        if base >= origin {
            track.empty = ((base - origin) * f64::from(MOVIE_TIMESCALE) / NANOS).round() as u64;
        } else {
            track.media_time += ((origin - base) * f64::from(track.timescale) / NANOS).round() as i64;
        }
        tracks.push(track);
    }
    let other = file.tracks.iter().filter(|t| t.kind == TrackKind::Other).count();
    Ok(Movie { timescale: MOVIE_TIMESCALE, tracks, other })
}
