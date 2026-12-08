//! MKV and WebM sources into MP4, MOV and M4A, and fragmented MP4 sources, checked against ffprobe and a full ffmpeg
//! decode. Clips are generated with the local ffmpeg; tests return quietly when it is not installed.

use super::*;
use crate::commands::media_recipes::{self, tests::recipe};
use std::path::PathBuf;
use std::process::Command;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("fileid-mp4src-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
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
        if std::env::var_os("KEEP_SCRATCH").is_none() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

const H264_AAC: &[&str] = &["-c:v", "h264", "-bf", "2", "-g", "15", "-c:a", "aac"];
const HEVC_AAC: &[&str] = &["-c:v", "hevc", "-x265-params", "log-level=error:bframes=3:keyint=15:min-keyint=15", "-tag:v", "hvc1", "-c:a", "aac"];
const H264_OPUS: &[&str] = &["-c:v", "h264", "-bf", "2", "-g", "15", "-c:a", "libopus"];
const H264_MP3: &[&str] = &["-c:v", "h264", "-bf", "2", "-g", "15", "-c:a", "libmp3lame"];
const AV1_OPUS: &[&str] = &["-c:v", "libsvtav1", "-g", "15", "-c:a", "libopus"];
const VP9_OPUS: &[&str] = &["-c:v", "libvpx-vp9", "-g", "15", "-b:v", "200k", "-c:a", "libopus"];

fn ffmpeg_text(args: &[&str], path: &Path, tail: &[&str]) -> (bool, String, String) {
    let output = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(path).args(args).args(tail).output().unwrap();
    (output.status.success(), String::from_utf8_lossy(&output.stdout).into_owned(), String::from_utf8_lossy(&output.stderr).into_owned())
}

fn decodes_cleanly(path: &Path) {
    let (ok, _, errors) = ffmpeg_text(&["-xerror"], path, &["-f", "null", "-"]);
    assert!(ok && errors.is_empty(), "{}: {errors}", path.display());
}

fn packet_md5(path: &Path, stream: &str) -> String {
    ffmpeg_text(&["-map", stream, "-c", "copy"], path, &["-f", "md5", "-"]).1
}

fn decoded_md5(path: &Path, stream: &str) -> String {
    ffmpeg_text(&["-map", stream], path, &["-f", "md5", "-"]).1
}

fn probe_value(path: &Path, select: &str, entries: &str) -> String {
    let output = Command::new("ffprobe").args(["-v", "error", "-select_streams", select, "-show_entries", entries, "-of", "csv=p=0"]).arg(path).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn run(recipe: &ToolRecipe, source: &Path, out: &Path) -> Result<()> {
    let stage = File::create(out)?;
    let before = media_recipes::export(&CopyRuntime, recipe, source, (out, &stage), &AtomicBool::new(false))?;
    media_recipes::verify_stage(&CopyRuntime, recipe, &before, out)
}

fn trim(format: &str, start: f64, end: f64) -> ToolRecipe {
    ToolRecipe { trim_start_seconds: Some(start), trim_end_seconds: Some(end), trim_mode: Some("keyframe".into()), ..recipe("trim", format) }
}

fn rotate(format: &str, degrees: u32) -> ToolRecipe {
    ToolRecipe { rotation_degrees: Some(degrees), ..recipe("rotate", format) }
}

fn assert_same_streams(source: &Path, out: &Path, audio: bool) {
    assert_eq!(packet_md5(source, "0:v:0"), packet_md5(out, "0:v:0"), "video packets differ");
    assert_eq!(decoded_md5(source, "0:v:0"), decoded_md5(out, "0:v:0"), "decoded pictures differ");
    if audio {
        assert_eq!(packet_md5(source, "0:a:0"), packet_md5(out, "0:a:0"), "audio packets differ");
    }
}

#[test]
fn an_mkv_remuxes_into_mp4_with_every_packet_and_the_right_boxes() {
    let cases: [(&str, &[&str], &str, &str, &str); 5] = [
        ("h264-aac", H264_AAC, "h264", "aac", "avc1,mp4a"),
        ("hevc-aac", HEVC_AAC, "hevc", "aac", "hvc1,mp4a"),
        ("h264-opus", H264_OPUS, "h264", "opus", "avc1,Opus"),
        ("h264-mp3", H264_MP3, "h264", "mp3", "avc1,mp4a"),
        ("av1-opus", AV1_OPUS, "av1", "opus", "av01,Opus"),
    ];
    for (name, codecs, video, audio, tags) in cases {
        let scratch = Scratch::new(name);
        let Some(source) = scratch.clip("source.mkv", codecs) else { return };
        let out = scratch.path("out.mp4");
        run(&recipe("remux", "mp4"), &source, &out).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(probe_value(&out, "v:0", "stream=codec_name"), video, "{name}");
        assert_eq!(probe_value(&out, "a:0", "stream=codec_name"), audio, "{name}");
        let found: Vec<String> = ["v:0", "a:0"].iter().map(|s| probe_value(&out, s, "stream=codec_tag_string")).collect();
        assert_eq!(found.join(","), tags, "{name}");
        decodes_cleanly(&out);
        assert_same_streams(&source, &out, true);
        let sound = |path: &Path| ffmpeg_text(&["-map", "0:a:0", "-t", "3"], path, &["-f", "md5", "-"]).1;
        assert_eq!(sound(&source), sound(&out), "{name}: decoded audio");
        let (before, after) = (CopyRuntime.probe(&source).unwrap(), CopyRuntime.probe(&out).unwrap());
        assert!((after.duration - before.duration).abs() < 0.1, "{name}: {} vs {}", after.duration, before.duration);
    }
}

#[test]
fn a_webm_with_av1_and_opus_and_a_silent_mkv_copy_into_mp4() {
    let scratch = Scratch::new("webm-silent");
    let Some(webm) = scratch.clip("source.webm", AV1_OPUS) else { return };
    let out = scratch.path("from-webm.mp4");
    run(&recipe("remux", "mp4"), &webm, &out).unwrap();
    decodes_cleanly(&out);
    assert_same_streams(&webm, &out, true);
    let silent = scratch.path("silent.mkv");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x96:rate=15:duration=2", "-c:v", "h264", "-bf", "2", "-g", "15", "-pix_fmt", "yuv420p"])
        .arg(&silent)
        .status()
        .unwrap();
    assert!(status.success());
    let out = scratch.path("silent.mp4");
    run(&recipe("remux", "mp4"), &silent, &out).unwrap();
    decodes_cleanly(&out);
    assert_same_streams(&silent, &out, false);
    assert_eq!(probe_value(&out, "a", "stream=codec_name"), "");
    let error = media_recipes::preview(&CopyRuntime, &recipe("audio", "m4a"), &silent).unwrap_err().to_string();
    assert_eq!(error, media_recipes::message::NO_AUDIO);
}

#[test]
fn an_mkv_remuxes_into_mov_only_as_h264_or_hevc_with_aac() {
    let scratch = Scratch::new("mov");
    let (Some(h264), Some(opus), Some(vp9)) = (scratch.clip("h264.mkv", H264_AAC), scratch.clip("opus.mkv", H264_OPUS), scratch.clip("vp9.webm", VP9_OPUS)) else { return };
    let out = scratch.path("out.mov");
    run(&recipe("remux", "mov"), &h264, &out).unwrap();
    decodes_cleanly(&out);
    assert_same_streams(&h264, &out, true);
    for (source, expect) in [(&opus, "into MOV"), (&vp9, "into MOV")] {
        let error = run(&recipe("remux", "mov"), source, &scratch.path("never.mov")).unwrap_err().to_string();
        assert!(error.contains(expect), "{error}");
    }
    let error = run(&recipe("remux", "mp4"), &vp9, &scratch.path("never.mp4")).unwrap_err().to_string();
    assert!(error.contains("would need re-encoding"), "{error}");
}

#[test]
fn a_webm_with_vp9_cannot_be_copied_into_mp4_and_nothing_is_left_behind() {
    let scratch = Scratch::new("vp9");
    let Some(source) = scratch.clip("source.webm", VP9_OPUS) else { return };
    let out = scratch.path("never.mp4");
    assert!(run(&recipe("remux", "mp4"), &source, &out).is_err());
    assert!(!out.exists() || std::fs::metadata(&out).unwrap().len() == 0);
}

#[test]
fn a_keyframe_trim_of_an_mkv_into_mp4_cuts_on_a_keyframe_with_an_edit_list_and_keeps_sync() {
    for codecs in [H264_AAC, HEVC_AAC] {
        let scratch = Scratch::new("trim");
        let Some(source) = scratch.clip("source.mkv", codecs) else { return };
        let out = scratch.path("trimmed.mp4");
        run(&trim("mp4", 1.4, 3.0), &source, &out).unwrap();
        decodes_cleanly(&out);
        let probe = CopyRuntime.probe(&out).unwrap();
        assert!(probe.duration > 1.9 && probe.duration < 2.3, "{}", probe.duration);
        assert!(probe.video_start.unwrap().abs() < 0.01);
        assert!((probe.audio_start.unwrap() - probe.video_start.unwrap()).abs() < 0.1);
        assert_eq!(probe_value(&out, "v:0", "packet=flags").lines().next(), Some("K__"));
        let first = |path: &Path, seek: &str| ffmpeg_text(&["-ss", seek, "-map", "0:v:0", "-frames:v", "1"], path, &["-f", "md5", "-"]).1;
        let (cut, original) = (first(&out, "0"), {
            let output = Command::new("ffmpeg").args(["-v", "error", "-ss", "1.0", "-i"]).arg(&source).args(["-map", "0:v:0", "-frames:v", "1", "-f", "md5", "-"]).output().unwrap();
            String::from_utf8_lossy(&output.stdout).into_owned()
        });
        assert_eq!(cut, original, "the first picture is the keyframe before the requested start");
    }
}

#[test]
fn an_mkv_trim_with_b_frames_gets_a_composition_edit() {
    let scratch = Scratch::new("trim-bframes");
    let Some(source) = scratch.clip("source.mkv", H264_AAC) else { return };
    let out = scratch.path("trimmed.mov");
    run(&trim("mov", 0.0, 4.0), &source, &out).unwrap();
    decodes_cleanly(&out);
    assert_same_streams(&source, &out, false);
}

#[test]
fn aac_audio_comes_out_of_an_mkv_as_m4a() {
    let scratch = Scratch::new("m4a");
    let Some(source) = scratch.clip("source.mkv", H264_AAC) else { return };
    let out = scratch.path("audio.m4a");
    run(&recipe("audio", "m4a"), &source, &out).unwrap();
    decodes_cleanly(&out);
    assert_eq!(probe_value(&out, "a", "stream=codec_name"), "aac");
    assert_eq!(probe_value(&out, "v", "stream=codec_name"), "");
    assert_eq!(packet_md5(&source, "0:a:0"), packet_md5(&out, "0:a:0"), "audio packets");
    let first_three_seconds = |path: &Path| ffmpeg_text(&["-map", "0:a:0", "-t", "3"], path, &["-f", "md5", "-"]).1;
    assert_eq!(first_three_seconds(&source), first_three_seconds(&out), "decoded audio");
    let brand = std::fs::read(&out).unwrap();
    assert_eq!(&brand[4..12], b"ftypM4A ");
    let Some(opus) = scratch.clip("opus.mkv", H264_OPUS) else { return };
    let error = media_recipes::preview(&CopyRuntime, &recipe("audio", "m4a"), &opus).unwrap_err().to_string();
    assert!(error.contains("not AAC"), "{error}");
}

fn roll_of(path: &Path) -> String {
    probe_value(path, "v:0", "stream_side_data=rotation")
}

#[test]
fn rotation_survives_every_copy_between_mp4_and_mkv() {
    let scratch = Scratch::new("rotation");
    let Some(plain) = scratch.clip("plain.mp4", H264_AAC) else { return };
    let turned = scratch.path("turned.mp4");
    assert!(Command::new("ffmpeg").args(["-v", "error", "-y", "-display_rotation", "90", "-i"]).arg(&plain).args(["-c", "copy"]).arg(&turned).status().unwrap().success());
    assert_eq!(roll_of(&turned), "90");

    let mkv = scratch.path("turned.mkv");
    run(&recipe("remux", "mkv"), &turned, &mkv).unwrap();
    decodes_cleanly(&mkv);
    assert_eq!(roll_of(&mkv), "90");
    assert_eq!(CopyRuntime.probe(&mkv).unwrap().rotation, 270);

    let back = scratch.path("back.mp4");
    run(&recipe("remux", "mp4"), &mkv, &back).unwrap();
    decodes_cleanly(&back);
    assert_eq!(roll_of(&back), "90");
    assert_eq!(CopyRuntime.probe(&back).unwrap().rotation, 270);

    let upright = scratch.clip("upright.mkv", H264_AAC).unwrap();
    for degrees in [90u32, 180, 270] {
        let out = scratch.path(&format!("rotated-{degrees}.mkv"));
        run(&rotate("mkv", degrees), &upright, &out).unwrap();
        decodes_cleanly(&out);
        let expected = (360 - degrees) % 360;
        let expected = if expected >= 180 { expected as i32 - 360 } else { expected as i32 };
        assert_eq!(roll_of(&out), expected.to_string(), "mkv rotated {degrees}");
        let again = scratch.path(&format!("again-{degrees}.mp4"));
        run(&recipe("remux", "mp4"), &out, &again).unwrap();
        assert_eq!(CopyRuntime.probe(&again).unwrap().rotation, degrees);
        assert_eq!(roll_of(&again), expected.to_string());
        let twice = scratch.path(&format!("twice-{degrees}.mkv"));
        run(&rotate("mkv", 90), &out, &twice).unwrap();
        assert_eq!(CopyRuntime.probe(&twice).unwrap().rotation, (degrees + 90) % 360);
        let direct = scratch.path(&format!("direct-{degrees}.mp4"));
        run(&rotate("mp4", degrees), &upright, &direct).unwrap();
        assert_eq!(CopyRuntime.probe(&direct).unwrap().rotation, degrees);
    }

    let portrait = scratch.path("portrait.mkv");
    run(&rotate("mkv", 90), &upright, &portrait).unwrap();
    let probe = CopyRuntime.probe(&portrait).unwrap();
    assert_eq!((probe.width, probe.height, probe.rotation), (96.0, 160.0, 90));
    let frame = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&portrait).args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "gray", "-"]).output().unwrap();
    assert_eq!(frame.stdout.len(), 96 * 160, "ffmpeg autorotates the picture to the portrait size");
}

fn fragment(scratch: &Scratch, name: &str, codecs: &[&str], flags: &str) -> Option<PathBuf> {
    let out = scratch.path(name);
    Command::new("ffmpeg").arg("-version").output().ok()?;
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x96:rate=15:duration=4"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4"])
        .args(codecs)
        .args(["-pix_fmt", "yuv420p", "-shortest", "-movflags", flags])
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success(), "ffmpeg could not make {name}");
    Some(out)
}

const FRAGMENT_LAYOUTS: [&str; 4] = [
    "frag_keyframe+empty_moov+default_base_moof",
    "frag_keyframe+empty_moov",
    "frag_keyframe+empty_moov+default_base_moof+negative_cts_offsets",
    "frag_keyframe+empty_moov+default_base_moof+separate_moof",
];

#[test]
fn a_fragmented_mp4_is_a_copy_source_for_every_recipe() {
    for (index, flags) in FRAGMENT_LAYOUTS.into_iter().enumerate() {
        let scratch = Scratch::new("fragmented");
        let Some(source) = fragment(&scratch, "source.mp4", H264_AAC, flags) else { return };
        let before = CopyRuntime.probe(&source).unwrap_or_else(|error| panic!("layout {index}: {error}"));
        assert_eq!((before.video_codec.as_deref(), before.audio_codec.as_deref()), (Some("h264"), Some("aac")));
        assert!((before.duration - 4.0).abs() < 0.2, "{}", before.duration);

        let mov = scratch.path("out.mov");
        run(&recipe("remux", "mov"), &source, &mov).unwrap();
        decodes_cleanly(&mov);
        assert_same_streams(&source, &mov, true);
        assert!(!is_fragmented_file(&mov));

        let mkv = scratch.path("out.mkv");
        run(&recipe("remux", "mkv"), &source, &mkv).unwrap();
        decodes_cleanly(&mkv);
        assert_same_streams(&source, &mkv, true);

        let trimmed = scratch.path("trimmed.mp4");
        run(&trim("mp4", 1.4, 3.0), &source, &trimmed).unwrap();
        decodes_cleanly(&trimmed);
        let probe = CopyRuntime.probe(&trimmed).unwrap();
        assert!(probe.duration > 1.9 && probe.duration < 2.3 && probe.video_start.unwrap().abs() < 0.01, "{probe:?}");

        let audio = scratch.path("audio.m4a");
        run(&recipe("audio", "m4a"), &source, &audio).unwrap();
        decodes_cleanly(&audio);
        assert_eq!(packet_md5(&source, "0:a:0"), packet_md5(&audio, "0:a:0"));

        let turned = scratch.path("turned.mp4");
        run(&rotate("mp4", 90), &source, &turned).unwrap();
        assert_eq!(CopyRuntime.probe(&turned).unwrap().rotation, 90);
        decodes_cleanly(&turned);
    }
}

fn is_fragmented_file(path: &Path) -> bool {
    fragments::is_fragmented(File::open(path).unwrap()).unwrap()
}

#[test]
fn a_fragmented_mp4_with_a_trailing_random_access_index_still_reads() {
    let scratch = Scratch::new("mfra");
    let Some(source) = fragment(&scratch, "source.mp4", H264_AAC, "frag_keyframe+empty_moov+default_base_moof") else { return };
    let bytes = std::fs::read(&source).unwrap();
    assert!(bytes.windows(4).any(|w| w == b"mfra"), "ffmpeg should write an mfra box");
    let movie = Movie::open(&source).unwrap();
    assert_eq!((movie.count(Kind::Video), movie.count(Kind::Audio)), (1, 1));
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn position(&mut self, len: usize) -> usize {
        if self.below(3) == 0 { self.below(len.min(1200)) } else { self.below(len) }
    }
}

fn mutate(rng: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut data = base.to_vec();
    match rng.below(5) {
        0 => {
            for _ in 0..=rng.below(8) {
                let at = rng.position(data.len());
                data[at] ^= 1 + rng.below(255) as u8;
            }
        }
        1 => data.truncate(rng.below(data.len())),
        2 | 3 => {
            let special = [0u64, u64::MAX, 0x8000_0000, 0x7FFF_FFFF, 1, 0xFFFF_FFFF];
            let width = if rng.below(2) == 0 { 4 } else { 8 };
            let at = rng.position(data.len());
            let bytes = special[rng.below(special.len())].to_be_bytes();
            for (i, slot) in data.iter_mut().skip(at).take(width).enumerate() {
                *slot = bytes[8 - width + i];
            }
        }
        _ => {
            let from = rng.below(data.len());
            let len = rng.below(256).min(data.len() - from);
            let to = rng.below(data.len());
            let chunk = data[from..from + len].to_vec();
            for (i, b) in chunk.into_iter().enumerate() {
                if let Some(slot) = data.get_mut(to + i) {
                    *slot = b;
                }
            }
        }
    }
    data
}

fn iterations() -> usize {
    std::env::var("FUZZ_ITERATIONS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500)
}

fn exercise_movie(label: &str, bytes: Vec<u8>) -> bool {
    let started = std::time::Instant::now();
    let length = bytes.len() as u64;
    let read = Movie::read(&mut std::io::Cursor::new(bytes), length);
    let parsed = read.is_ok();
    if let Ok(movie) = read {
        for track in &movie.tracks {
            for sample in &track.samples {
                assert!(sample.offset + u64::from(sample.size) <= length, "{label}: sample outside the file");
            }
        }
        for container in [Container::Mp4, Container::Mov, Container::M4a] {
            for spec in [
                CopySpec { container, keep_video: true, keep_audio: true, trim: None, rotate: None },
                CopySpec { container, keep_video: true, keep_audio: true, trim: Some((0.4, 1.2)), rotate: Some(90) },
                CopySpec { container, keep_video: false, keep_audio: true, trim: None, rotate: None },
            ] {
                if let Ok(outs) = plan(&movie, &spec) {
                    let chunks: Vec<_> = outs.iter().map(chunks_of).collect();
                    let offsets: Vec<Vec<u64>> = chunks.iter().map(|list| vec![0; list.len()]).collect();
                    let _ = build_moov(&outs, movie.timescale, &offsets, &chunks, false);
                }
            }
        }
        let _ = movie.probe();
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "{label}: took {:?}", started.elapsed());
    parsed
}

#[test]
fn mutated_fragmented_files_never_panic_hang_or_point_outside_the_file() {
    let (mut accepted, mut total) = (0usize, 0usize);
    let scratch = Scratch::new("fuzz-fragments");
    for (seed, flags) in FRAGMENT_LAYOUTS.into_iter().enumerate() {
        let Some(source) = fragment(&scratch, &format!("seed{seed}.mp4"), H264_AAC, flags) else { return };
        let base = std::fs::read(&source).unwrap();
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (seed as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03));
        for i in 0..iterations() {
            accepted += usize::from(exercise_movie(&format!("fragmented layout {seed} #{i}"), mutate(&mut rng, &base)));
            total += 1;
        }
    }
    assert!(accepted * 10 > total && accepted < total, "{accepted} of {total} mutants parsed");
}

fn exercise_matroska(label: &str, bytes: Vec<u8>) -> bool {
    let started = std::time::Instant::now();
    let length = bytes.len() as u64;
    let scanned = fileid_video::demux::matroska::streams::scan(std::io::Cursor::new(bytes), &AtomicBool::new(false));
    let mut converted = false;
    if let Ok(file) = scanned {
        for container in [Container::Mp4, Container::Mov, Container::M4a] {
            for spec in [
                CopySpec { container, keep_video: true, keep_audio: true, trim: None, rotate: None },
                CopySpec { container, keep_video: true, keep_audio: true, trim: Some((0.4, 1.2)), rotate: Some(90) },
                CopySpec { container, keep_video: false, keep_audio: true, trim: None, rotate: None },
            ] {
                let Ok(movie) = matroska_source::movie(&file, &spec) else { continue };
                converted = true;
                for track in &movie.tracks {
                    for sample in &track.samples {
                        assert!(sample.offset + u64::from(sample.size) <= length, "{label}: sample outside the file");
                    }
                }
                if let Ok(outs) = plan(&movie, &spec) {
                    let chunks: Vec<_> = outs.iter().map(chunks_of).collect();
                    let offsets: Vec<Vec<u64>> = chunks.iter().map(|list| vec![0; list.len()]).collect();
                    let _ = build_moov(&outs, movie.timescale, &offsets, &chunks, false);
                }
            }
        }
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "{label}: took {:?}", started.elapsed());
    converted
}

#[test]
fn mutated_matroska_files_never_panic_in_the_mp4_source_adapter() {
    let (mut accepted, mut total) = (0usize, 0usize);
    let scratch = Scratch::new("fuzz-matroska");
    for (seed, codecs) in [H264_AAC, H264_OPUS, HEVC_AAC].into_iter().enumerate() {
        let Some(source) = scratch.clip(&format!("seed{seed}.mkv"), codecs) else { return };
        let base = std::fs::read(&source).unwrap();
        assert!(exercise_matroska("the unmutated seed", base.clone()), "the seed converts");
        let mut rng = Rng(0xA076_1D64_78BD_642F ^ (seed as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03));
        for i in 0..iterations() {
            accepted += usize::from(exercise_matroska(&format!("matroska seed {seed} #{i}"), mutate(&mut rng, &base)));
            total += 1;
        }
    }
    assert!(accepted * 10 > total && accepted < total, "{accepted} of {total} mutants converted");
}

fn pipeline(movie: &Movie, spec: &CopySpec) {
    if let Ok(outs) = plan(movie, spec) {
        let chunks: Vec<_> = outs.iter().map(chunks_of).collect();
        let offsets: Vec<Vec<u64>> = chunks.iter().map(|list| vec![0; list.len()]).collect();
        let _ = build_moov(&outs, movie.timescale, &offsets, &chunks, false);
    }
}

const EXTREMES: [i64; 8] = [i64::MAX, i64::MIN, i64::MAX / 2, i64::MIN / 2, 1 << 53, -(1 << 53), u32::MAX as i64, -1];

#[test]
fn extreme_matroska_timestamps_are_refused_or_handled_without_overflow() {
    let scratch = Scratch::new("hostile-times");
    for codecs in [H264_AAC, H264_OPUS] {
        let Some(source) = scratch.clip("seed.mkv", codecs) else { return };
        let base = fileid_video::demux::matroska::streams::scan(File::open(&source).unwrap(), &AtomicBool::new(false)).unwrap();
        for (slot, extreme) in (0..base.packets.len().min(40)).flat_map(|i| EXTREMES.iter().map(move |e| (i, *e))) {
            let mut file = base.clone();
            file.packets[slot].pts_ns = extreme;
            let last = file.packets.len() - 1 - slot % 3;
            file.packets[last].pts_ns = extreme.wrapping_neg();
            for container in [Container::Mp4, Container::Mov, Container::M4a] {
                for trim in [None, Some((0.4, 1.2))] {
                    let spec = CopySpec { container, keep_video: true, keep_audio: true, trim, rotate: Some(90) };
                    if let Ok(movie) = matroska_source::movie(&file, &spec) {
                        pipeline(&movie, &spec);
                    }
                }
            }
        }
        for slot in 0..base.packets.len().min(40) {
            let mut file = base.clone();
            file.packets[slot].duration_ns = Some(u64::MAX);
            let spec = CopySpec { container: Container::Mp4, keep_video: true, keep_audio: true, trim: None, rotate: None };
            if let Ok(movie) = matroska_source::movie(&file, &spec) {
                pipeline(&movie, &spec);
            }
        }
    }
}

fn first_box(bytes: &[u8], from: usize, to: usize, kind: &[u8; 4]) -> Option<(usize, usize)> {
    let mut at = from;
    while at + 8 <= to {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        if size < 8 || at + size > to {
            return None;
        }
        if &bytes[at + 4..at + 8] == kind {
            return Some((at, size));
        }
        at += size;
    }
    None
}

/// Rewrites every tfdt as version 1 with `start` plus the old value, and every trun duration with `duration` when set.
fn hostile_fragments(bytes: &[u8], start: u64, duration: Option<u32>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let kind: [u8; 4] = bytes[at + 4..at + 8].try_into().unwrap();
        if &kind != b"moof" {
            out.extend_from_slice(&bytes[at..at + size]);
            at += size;
            continue;
        }
        let mut moof = bytes[at..at + size].to_vec();
        let mut cursor = 8;
        while let Some((traf_at, traf_size)) = first_box(&moof, cursor, moof.len(), b"traf") {
            if let Some((tfdt_at, tfdt_size)) = first_box(&moof, traf_at + 8, traf_at + traf_size, b"tfdt") {
                let old = if moof[tfdt_at + 8] == 1 { u64::from_be_bytes(moof[tfdt_at + 12..tfdt_at + 20].try_into().unwrap()) } else { u64::from(u32::from_be_bytes(moof[tfdt_at + 12..tfdt_at + 16].try_into().unwrap())) };
                let mut tfdt = 20u32.to_be_bytes().to_vec();
                tfdt.extend_from_slice(b"tfdt");
                tfdt.extend_from_slice(&[1, 0, 0, 0]);
                tfdt.extend_from_slice(&start.wrapping_add(old).to_be_bytes());
                moof.splice(tfdt_at..tfdt_at + tfdt_size, tfdt);
                let grown = (traf_size + 20 - tfdt_size) as u32;
                moof[traf_at..traf_at + 4].copy_from_slice(&grown.to_be_bytes());
                let total = moof.len() as u32;
                moof[0..4].copy_from_slice(&total.to_be_bytes());
                let delta = 20 - tfdt_size as i32;
                let mut inner = traf_at + 8;
                while let Some((trun_at, trun_size)) = first_box(&moof, inner, traf_at + grown as usize, b"trun") {
                    let flags = u32::from_be_bytes(moof[trun_at + 8..trun_at + 12].try_into().unwrap()) & 0xFF_FFFF;
                    if flags & 1 != 0 {
                        let offset = i32::from_be_bytes(moof[trun_at + 16..trun_at + 20].try_into().unwrap()) + delta;
                        moof[trun_at + 16..trun_at + 20].copy_from_slice(&offset.to_be_bytes());
                    }
                    if let (Some(value), true) = (duration, flags & 0x100 != 0) {
                        let count = u32::from_be_bytes(moof[trun_at + 12..trun_at + 16].try_into().unwrap()) as usize;
                        let fields = [0x100, 0x200, 0x400, 0x800].iter().filter(|bit| flags & **bit != 0).count() * 4;
                        let mut sample = trun_at + 16 + if flags & 1 != 0 { 4 } else { 0 } + if flags & 4 != 0 { 4 } else { 0 };
                        for _ in 0..count {
                            moof[sample..sample + 4].copy_from_slice(&value.to_be_bytes());
                            sample += fields;
                        }
                    }
                    inner = trun_at + trun_size;
                }
                cursor = traf_at + grown as usize;
            } else {
                cursor = traf_at + traf_size;
            }
        }
        out.extend_from_slice(&moof);
        at += size;
    }
    out
}

#[test]
fn extreme_fragment_decode_times_and_durations_are_refused_or_handled_without_overflow() {
    let scratch = Scratch::new("hostile-fragments");
    let Some(source) = fragment(&scratch, "source.mp4", H264_AAC, "frag_keyframe+empty_moov+default_base_moof") else { return };
    let base = std::fs::read(&source).unwrap();
    assert!(Movie::read(&mut std::io::Cursor::new(hostile_fragments(&base, 0, None)), base.len() as u64 + 400).is_ok(), "the rewriting itself keeps the file valid");
    let mut reached = 0;
    for start in [0, 1 << 40, i64::MAX as u64 - 1000, i64::MAX as u64, i64::MAX as u64 + 1, u64::MAX, u64::MAX - 5] {
        for duration in [None, Some(u32::MAX), Some(0), Some(1 << 31)] {
            let bytes = hostile_fragments(&base, start, duration);
            let length = bytes.len() as u64;
            if let Ok(movie) = Movie::read(&mut std::io::Cursor::new(bytes), length) {
                reached += 1;
                for container in [Container::Mp4, Container::Mov, Container::M4a] {
                    for trim in [None, Some((0.4, 1.2))] {
                        pipeline(&movie, &CopySpec { container, keep_video: true, keep_audio: true, trim, rotate: Some(90) });
                    }
                }
                let _ = movie.probe();
            }
        }
    }
    eprintln!("hostile fragment files read: {reached}");
    assert!(reached >= 8, "{reached}");
}
