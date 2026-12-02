//! In-process Matroska and WebM stream copy: probe, remux and keyframe trim from MKV, WebM or MP4/MOV sources into MKV or
//! WebM. Packets are copied as they are; no codec runs and no patent-pooled code is involved.

use super::media_recipes::MediaProbe;
use super::mp4_copy::{self, CopySpec, Movie};
use crate::ipc::ToolRecipe;
use anyhow::{bail, ensure, Context, Result};
use fileid_video::demux::matroska::streams::{self, MatroskaFile, PacketRef, TrackInfo, TrackKind};
use fileid_video::mux::matroska::{copy_packets, DocType, Kind, MatroskaWriter, TrackSpec};
use fileid_video::mux::window;
use std::{
    fs::File,
    io::{BufWriter, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const EBML_MAGIC: [u8; 4] = [0x1a, 0x45, 0xdf, 0xa3];
const WRITER: &str = "FileID";
const VIDEO_CODECS: [&str; 5] = ["h264", "hevc", "vp8", "vp9", "av1"];
const AUDIO_CODECS: [&str; 7] = ["aac", "opus", "vorbis", "flac", "mp3", "ac3", "eac3"];
const WEBM_VIDEO_CODECS: [&str; 3] = ["vp8", "vp9", "av1"];
const WEBM_AUDIO_CODECS: [&str; 2] = ["opus", "vorbis"];
const NANOS: f64 = 1e9;

pub(super) const UNSUPPORTED: &str = "MKV and WebM files can be remuxed to MKV or WebM and trimmed at a keyframe; other recipes would re-encode or write a different container, which this build does not do. Nothing was created.";

pub(super) fn is_matroska(path: &Path) -> bool {
    let mut head = [0u8; 4];
    File::open(path).and_then(|mut file| file.read_exact(&mut head)).is_ok() && head == EBML_MAGIC
}

pub(super) fn is_matroska_format(format: &str) -> bool {
    matches!(format, "mkv" | "webm")
}

fn codec_name(codec_id: &str) -> String {
    match codec_id {
        "V_MPEG4/ISO/AVC" => "h264".into(),
        "V_MPEGH/ISO/HEVC" => "hevc".into(),
        "V_VP8" => "vp8".into(),
        "V_VP9" => "vp9".into(),
        "V_AV1" => "av1".into(),
        "A_OPUS" => "opus".into(),
        "A_VORBIS" => "vorbis".into(),
        "A_FLAC" => "flac".into(),
        "A_MPEG/L3" => "mp3".into(),
        "A_AC3" => "ac3".into(),
        "A_EAC3" => "eac3".into(),
        id if id.starts_with("A_AAC") => "aac".into(),
        id => id.to_ascii_lowercase(),
    }
}

fn scan(path: &Path, cancel: &AtomicBool) -> Result<MatroskaFile> {
    let file = File::open(path).context("Cannot open the media file")?;
    streams::scan(file, cancel).map_err(|error| {
        if cancel.load(Ordering::Relaxed) { anyhow::anyhow!("Export cancelled before publication") } else { anyhow::anyhow!("{error}") }
    })
}

struct Span {
    start: f64,
    end: f64,
}

fn track_span(file: &MatroskaFile, track: &TrackInfo) -> Option<Span> {
    let packets: Vec<&PacketRef> = file.packets.iter().filter(|p| p.track == track.number).collect();
    let first = packets.iter().map(|p| p.pts_ns).min()?;
    let last = packets.iter().map(|p| p.pts_ns).max()?;
    let gap = if track.default_duration_ns > 0 {
        track.default_duration_ns as f64
    } else if packets.len() > 1 {
        (last - first) as f64 / (packets.len() - 1) as f64
    } else {
        0.0
    };
    let last_length = packets.iter().filter(|p| p.pts_ns == last).filter_map(|p| p.duration_ns).max().map_or(gap, |d| d as f64);
    Some(Span { start: first as f64 / NANOS, end: (last as f64 + last_length) / NANOS })
}

pub(super) fn probe(path: &Path) -> Result<MediaProbe> {
    let file = scan(path, &AtomicBool::new(false))?;
    let video = file.tracks.iter().find(|t| t.kind == TrackKind::Video);
    let audio = file.tracks.iter().find(|t| t.kind == TrackKind::Audio);
    let count = |kind| file.tracks.iter().filter(|t| t.kind == kind).count();
    let mut probe = MediaProbe {
        duration: 0.0,
        video_count: count(TrackKind::Video),
        audio_count: count(TrackKind::Audio),
        other_count: count(TrackKind::Other),
        width: 0.0,
        height: 0.0,
        rotation: 0,
        video_codec: None,
        audio_codec: None,
        video_start: None,
        audio_start: None,
        audio_duration: None,
        hdr: false,
    };
    probe.duration = file.tracks.iter().filter_map(|t| track_span(&file, t)).map(|s| s.end).fold(0.0, f64::max);
    ensure!(probe.duration > 0.0 && probe.duration <= 21_600.0, "Unsupported media duration or dimensions.");
    if let Some(video) = video {
        ensure!(
            video.width > 0 && video.height > 0 && video.width <= 8192 && video.height <= 8192 && u64::from(video.width) * u64::from(video.height) <= 32_000_000,
            "Unsupported media duration or dimensions."
        );
        (probe.width, probe.height) = (f64::from(video.width), f64::from(video.height));
        probe.video_codec = Some(codec_name(&video.codec_id));
        probe.video_start = Some(track_span(&file, video).context("Invalid video timestamps.")?.start);
        probe.hdr = video.hdr;
    }
    if let Some(audio) = audio {
        let span = track_span(&file, audio).context("Invalid audio timestamps.")?;
        ensure!(span.end > span.start, "Invalid audio timestamps.");
        probe.audio_codec = Some(codec_name(&audio.codec_id));
        probe.audio_start = Some(span.start);
        probe.audio_duration = Some(span.end - span.start);
    }
    Ok(probe)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct MkvSpec {
    doc: DocType,
    trim: Option<(f64, f64)>,
}

pub(super) fn spec_for(recipe: &ToolRecipe) -> Result<MkvSpec> {
    let doc = if recipe.format == "webm" { DocType::WebM } else { DocType::Matroska };
    match recipe.kind.as_str() {
        "remux" => Ok(MkvSpec { doc, trim: None }),
        "trim" if recipe.trim_mode.as_deref() == Some("keyframe") => Ok(MkvSpec {
            doc,
            trim: Some((recipe.trim_start_seconds.context("Choose a trim start.")?, recipe.trim_end_seconds.context("Choose a trim end.")?)),
        }),
        _ => bail!(UNSUPPORTED),
    }
}

pub(super) fn check_codecs(recipe: &ToolRecipe, probe: &MediaProbe) -> Result<()> {
    let webm = recipe.format == "webm";
    let video = probe.video_codec.as_deref().unwrap_or_default();
    let audio = probe.audio_codec.as_deref();
    let (video_ok, audio_ok): (&[&str], &[&str]) = if webm { (&WEBM_VIDEO_CODECS, &WEBM_AUDIO_CODECS) } else { (&VIDEO_CODECS, &AUDIO_CODECS) };
    ensure!(
        video_ok.contains(&video) && audio.is_none_or(|codec| audio_ok.contains(&codec)),
        if webm {
            "WebM carries VP8, VP9 or AV1 video with Opus or Vorbis audio; these codecs would need re-encoding, which this recipe does not do."
        } else {
            "MKV copy supports H.264, HEVC, VP8, VP9 or AV1 video with AAC, Opus, Vorbis, FLAC, MP3 or AC-3 audio; these codecs would need re-encoding, which this recipe does not do."
        }
    );
    Ok(())
}

fn track_spec(track: &TrackInfo) -> TrackSpec {
    TrackSpec {
        number: track.number,
        kind: if track.kind == TrackKind::Video { Kind::Video } else { Kind::Audio },
        codec_id: track.codec_id.clone(),
        codec_private: track.codec_private.clone(),
        width: track.width,
        height: track.height,
        sample_rate: track.sample_rate,
        channels: track.channels,
        bit_depth: track.bit_depth,
        default_duration_ns: track.default_duration_ns,
        codec_delay_ns: track.codec_delay_ns,
        seek_preroll_ns: track.seek_preroll_ns,
        language: track.language.clone(),
    }
}

fn finish(
    spec: &MkvSpec,
    tracks: Vec<TrackSpec>,
    packets: &[PacketRef],
    source: &Path,
    shift_ns: i64,
    duration_ns: u64,
    stage: &File,
    cancelled: &AtomicBool,
) -> Result<()> {
    let writer = MatroskaWriter::new(BufWriter::with_capacity(1 << 20, stage), spec.doc, tracks, WRITER).map_err(|error| anyhow::anyhow!("{error}"))?;
    let source = File::open(source).context("Cannot open the media file")?;
    copy_packets(writer, packets, source, shift_ns, Some(duration_ns), cancelled)
        .map_err(|error| if cancelled.load(Ordering::Acquire) { anyhow::anyhow!("Export cancelled before publication") } else { anyhow::anyhow!("{error}") })?
        .into_inner()
        .map_err(|error| anyhow::anyhow!("{}", error.error()))?;
    stage.sync_all()?;
    Ok(())
}

pub(super) fn from_matroska(spec: &MkvSpec, source: &Path, stage: &File, cancelled: &AtomicBool) -> Result<()> {
    let file = scan(source, cancelled)?;
    let video = file.tracks.iter().find(|t| t.kind == TrackKind::Video);
    let audio = file.tracks.iter().find(|t| t.kind == TrackKind::Audio);
    let kept: Vec<&TrackInfo> = video.into_iter().chain(audio).collect();
    ensure!(!kept.is_empty(), "There is nothing to copy");
    let packets: Vec<PacketRef> = file.packets.iter().filter(|p| kept.iter().any(|t| t.number == p.track)).copied().collect();
    let (selected, shift) = match spec.trim {
        Some((start, end)) => {
            let video = video.context("Trimming needs a video track")?;
            let last = packets.iter().filter(|p| p.track == video.number).map(|p| p.pts_ns).max().unwrap_or(0);
            ensure!((start * NANOS) as i64 <= last, "The trim range is outside this video");
            let window = window::select(&packets, Some(video.number), (start * NANOS) as i64, (end * NANOS) as i64).map_err(|error| anyhow::anyhow!("{error}"))?;
            let origin = window.origin_ns;
            (window.packets, origin)
        }
        None => {
            let lowest = packets.iter().map(|p| p.pts_ns).min().unwrap_or(0);
            (packets, lowest.min(0))
        }
    };
    let sub_file = MatroskaFile { container: file.container, duration_ns: None, tracks: file.tracks.clone(), packets: selected.clone() };
    let end = kept
        .iter()
        .filter_map(|track| track_span(&sub_file, track))
        .map(|span| span.end)
        .fold(0.0, f64::max);
    let duration_ns = ((end * NANOS) as i64 - shift).max(0) as u64;
    let tracks = kept.iter().map(|track| track_spec(track)).collect();
    finish(spec, tracks, &selected, source, shift, duration_ns, stage, cancelled)
}

pub(super) fn from_mp4(spec: &MkvSpec, source: &Path, stage: &File, cancelled: &AtomicBool) -> Result<()> {
    let copy = CopySpec { container: mp4_copy::Container::Mp4, keep_video: true, keep_audio: true, trim: spec.trim, rotate: None };
    let input = mp4_copy::matroska_input(&Movie::open(source)?, &copy)?;
    finish(spec, input.tracks, &input.packets, source, input.shift_ns, input.duration_ns, stage, cancelled)
}

#[cfg(test)]
mod tests {
    use super::super::media_recipes::{self, tests::recipe, MediaRuntime};
    use super::super::mp4_copy::CopyRuntime;
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("fileid-mkvcopy-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
        fn clip(&self, name: &str, codecs: &[&str]) -> Option<PathBuf> {
            let out = self.path(name);
            Command::new("ffmpeg").arg("-version").output().ok()?;
            let status = Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x96:rate=15:duration=4"])
                .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4"])
                .args(codecs)
                .args(["-pix_fmt", "yuv420p", "-shortest"])
                .arg(&out)
                .status()
                .unwrap();
            assert!(status.success(), "ffmpeg could not make {name}");
            Some(out)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const H264_AAC: &[&str] = &["-c:v", "libx264", "-bf", "2", "-g", "15", "-c:a", "aac"];
    const VP9_OPUS: &[&str] = &["-c:v", "libvpx-vp9", "-g", "15", "-b:v", "200k", "-c:a", "libopus"];

    fn decodes_cleanly(path: &Path) {
        let output = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(path).args(["-f", "null", "-"]).output();
        if let Ok(output) = output {
            assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{}", path.display());
        }
    }

    fn run(recipe: &ToolRecipe, source: &Path, out: &Path) -> Result<()> {
        let stage = File::create(out)?;
        let before = media_recipes::export(&CopyRuntime, recipe, source, (out, &stage), &AtomicBool::new(false))?;
        media_recipes::verify_stage(&CopyRuntime, recipe, &before, out)
    }

    fn trim(format: &str, start: f64, end: f64) -> ToolRecipe {
        ToolRecipe { trim_start_seconds: Some(start), trim_end_seconds: Some(end), trim_mode: Some("keyframe".into()), ..recipe("trim", format) }
    }

    #[test]
    fn an_mp4_remuxes_into_mkv_with_every_stream_and_decodes() {
        let scratch = Scratch::new("mp4-mkv");
        let Some(source) = scratch.clip("source.mp4", H264_AAC) else { return };
        let out = scratch.path("out.mkv");
        run(&recipe("remux", "mkv"), &source, &out).unwrap();
        let (before, after) = (CopyRuntime.probe(&source).unwrap(), CopyRuntime.probe(&out).unwrap());
        assert_eq!((after.video_codec.as_deref(), after.audio_codec.as_deref()), (Some("h264"), Some("aac")));
        assert_eq!((after.width, after.height), (before.width, before.height));
        assert!((after.duration - before.duration).abs() < 0.1, "{} vs {}", after.duration, before.duration);
        decodes_cleanly(&out);
    }

    #[test]
    fn an_mkv_remuxes_into_webm_only_when_its_codecs_belong_there() {
        let scratch = Scratch::new("mkv-webm");
        let (Some(vp9), Some(h264)) = (scratch.clip("vp9.mkv", VP9_OPUS), scratch.clip("h264.mkv", H264_AAC)) else { return };
        let out = scratch.path("out.webm");
        run(&recipe("remux", "webm"), &vp9, &out).unwrap();
        assert!(is_matroska(&out));
        assert_eq!(CopyRuntime.probe(&out).unwrap().video_codec.as_deref(), Some("vp9"));
        decodes_cleanly(&out);
        let error = run(&recipe("remux", "webm"), &h264, &scratch.path("never.webm")).unwrap_err();
        assert!(error.to_string().contains("WebM carries"), "{error}");
        assert!(!scratch.path("never.webm").exists() || std::fs::metadata(scratch.path("never.webm")).unwrap().len() == 0);
    }

    #[test]
    fn a_keyframe_trim_of_an_mkv_starts_on_a_keyframe_and_keeps_the_streams_in_sync() {
        let scratch = Scratch::new("mkv-trim");
        let Some(source) = scratch.clip("source.mkv", H264_AAC) else { return };
        let out = scratch.path("trimmed.mkv");
        run(&trim("mkv", 1.5, 3.0), &source, &out).unwrap();
        let probe = CopyRuntime.probe(&out).unwrap();
        assert!(probe.duration > 1.4 && probe.duration < 3.2, "{}", probe.duration);
        assert!(probe.video_start.unwrap().abs() < 0.01);
        assert!((probe.audio_start.unwrap() - probe.video_start.unwrap()).abs() < 0.1);
        decodes_cleanly(&out);
    }

    #[test]
    fn a_keyframe_trim_of_an_mp4_can_land_in_mkv() {
        let scratch = Scratch::new("mp4-trim-mkv");
        let Some(source) = scratch.clip("source.mp4", H264_AAC) else { return };
        let out = scratch.path("trimmed.mkv");
        run(&trim("mkv", 1.0, 2.5), &source, &out).unwrap();
        let probe = CopyRuntime.probe(&out).unwrap();
        assert!(probe.duration > 1.4 && probe.duration < 2.7, "{}", probe.duration);
        decodes_cleanly(&out);
    }

    #[test]
    fn an_mkv_cannot_become_an_mp4_or_lose_its_picture() {
        let scratch = Scratch::new("mkv-refusals");
        let Some(source) = scratch.clip("source.mkv", H264_AAC) else { return };
        for (kind, format) in [("remux", "mp4"), ("remux", "mov"), ("audio", "m4a"), ("rotate", "mp4")] {
            let mut r = recipe(kind, format);
            r.rotation_degrees = (kind == "rotate").then_some(90);
            let error = media_recipes::preview(&CopyRuntime, &r, &source).unwrap_err();
            assert_eq!(error.to_string(), UNSUPPORTED, "{kind} {format}");
        }
    }

    #[test]
    fn a_cancelled_matroska_copy_reports_the_cancellation() {
        let scratch = Scratch::new("mkv-cancel");
        let Some(source) = scratch.clip("source.mp4", H264_AAC) else { return };
        let out = scratch.path("out.mkv");
        let stage = File::create(&out).unwrap();
        let error = media_recipes::export(&CopyRuntime, &recipe("remux", "mkv"), &source, (&out, &stage), &AtomicBool::new(true)).unwrap_err();
        assert_eq!(error.to_string(), "Export cancelled before publication");
    }

    #[test]
    fn matroska_is_only_accepted_by_a_runtime_that_can_copy_it() {
        struct Plain;
        impl MediaRuntime for Plain {
            fn probe(&self, _: &Path) -> Result<MediaProbe> {
                unreachable!()
            }
            fn run(&self, _: &[String], _: &File, _: &AtomicBool) -> Result<()> {
                unreachable!()
            }
        }
        assert!(Plain.can_run(&recipe("remux", "mkv"), None).is_err());
        assert!(CopyRuntime.can_run(&recipe("remux", "mkv"), None).is_ok());
        assert!(CopyRuntime.can_run(&recipe("rotate", "mkv"), None).is_err());
        let scratch = Scratch::new("plain");
        let Some(source) = scratch.clip("source.mkv", H264_AAC) else { return };
        assert_eq!(media_recipes::preview(&Plain, &recipe("remux", "mp4"), &source).unwrap_err().to_string(), media_recipes::message::INPUT);
    }
}
