//! AVFoundation media tools, timeline frames and on-device Apple Speech through FileIDAppleKit. Probes, exports and
//! speech run in process; frame decoding, the frame pool and the video export run in this binary's own worker processes
//! (`models::native_process::self_worker`), so a decoder crash on a damaged file ends a worker, not the engine.

use super::ffi;
use crate::models::native_process::self_worker::{self, Worker};
use crate::util::error::{bail, ensure, Context, Error, Result};
use fileid_json::Value;
use std::ffi::{CStr, CString, OsStr, OsString, c_char};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const REPLY_LIMIT: usize = 64 * 1024;
const EXIT_INVALID: i32 = 2;
const EXIT_FAILED: i32 = 3;
const EXIT_SOURCE_CHANGED: i32 = 4;

fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).context("Invalid media path")
}

fn flag(cancel: &AtomicBool) -> *const bool {
    cancel.as_ptr().cast_const()
}

fn reply(pointer: *mut c_char) -> Result<Value> {
    ensure!(!pointer.is_null(), "Reading this video didn’t finish. Try again.");
    // SAFETY: the adapter returned a NUL-terminated string it allocated for us.
    let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
    // SAFETY: released exactly once, with the adapter's allocator.
    unsafe { ffi::fileid_apple_free(pointer.cast()) };
    let value: Value = fileid_json::from_str(&text).context("Reading this video didn’t work. Try again.")?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        bail!("{error}")
    }
    Ok(value)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Probe {
    pub(crate) duration: f64,
    pub(crate) video_count: usize,
    pub(crate) audio_count: usize,
    pub(crate) other_count: usize,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) rotation: u32,
    pub(crate) video_codec: Option<String>,
    pub(crate) audio_codec: Option<String>,
    pub(crate) video_start: Option<f64>,
    pub(crate) audio_start: Option<f64>,
    pub(crate) audio_duration: Option<f64>,
    pub(crate) hdr: bool,
    pub(crate) frame_rate: Option<f64>,
}

fileid_json::object!(de Probe {
    duration: "duration",
    video_count: "videoCount",
    audio_count: "audioCount",
    other_count: "otherCount",
    width: "width",
    height: "height",
    rotation: "rotation",
    video_codec: "videoCodec",
    audio_codec: "audioCodec",
    video_start: "videoStart",
    audio_start: "audioStart",
    audio_duration: "audioDuration",
    hdr: "hdr",
    frame_rate: "frameRate" [default],
});

/// `strict` applies the media tools' refusals; `mime_type` types a staged `.part` file.
pub(crate) fn probe(path: &Path, mime_type: Option<&str>, strict: bool) -> Result<Probe> {
    let path = c_path(path)?;
    let mime = mime_type.map(CString::new).transpose().context("Invalid media type")?;
    let mime_pointer = mime.as_ref().map_or(std::ptr::null(), |mime| mime.as_ptr());
    // SAFETY: both strings outlive the call; the reply is owned by `reply`.
    let value = reply(unsafe { ffi::fileid_apple_media_probe(path.as_ptr(), mime_pointer, strict) })?;
    fileid_json::from_value(value).context("Reading this video didn’t work. Try again.")
}

pub(crate) fn export_common(recipe: &crate::ipc::ToolRecipe, source: &Path, output: &Path, cancel: &AtomicBool) -> Result<Probe> {
    let request = fileid_json::json!({
        "recipe": recipe,
        "source": source.to_str().context("Invalid media path")?,
        "output": output.to_str().context("Invalid media path")?,
    });
    let request = CString::new(request.to_string())?;
    // SAFETY: the request and the flag outlive the synchronous call.
    let value = reply(unsafe { ffi::fileid_apple_media_export(request.as_ptr(), flag(cancel)) })?;
    fileid_json::from_value(value["probe"].clone()).context("Reading this video didn’t work. Try again.")
}

#[derive(Debug, Clone)]
pub(crate) struct Converted {
    pub(crate) summary: String,
}

fileid_json::object!(de Converted {
    summary: "summary" [default],
});

/// `output == None` plans without writing.
pub(crate) fn convert_video(recipe: &crate::ipc::ToolRecipe, source: &Path, output: Option<&Path>, cancel: &AtomicBool) -> Result<Converted> {
    let mut request = fileid_json::json!({ "recipe": recipe, "source": source.to_str().context("Invalid media path")? });
    if let Some(output) = output {
        request["output"] = Value::from(output.to_str().context("Invalid media path")?);
    }
    let planning = output.is_none() && recipe.video_framing.as_deref() != Some("auto");
    let timeout = Duration::from_secs(if planning { 30 } else { 3_600 });
    let request = request.to_string();
    let result = self_worker::run(Worker::ConvertVideo, &[OsStr::new(&request)], timeout, REPLY_LIMIT, cancel)?;
    let value: Value = fileid_json::from_slice(&result.stdout).context("The native video worker did not return a valid result")?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        bail!("{error}")
    }
    ensure!(result.status == 0, "Native video export failed");
    fileid_json::from_value(value).context("The native video worker did not return a valid result")
}

pub(crate) fn sample_frame(source: &Path, seconds: f64, (width, height): (u32, u32), output: &Path, cancel: &AtomicBool) -> Result<f64> {
    let (seconds, width, height) = (seconds.to_string(), width.to_string(), height.to_string());
    let args = [source.as_os_str(), OsStr::new(&seconds), OsStr::new(&width), OsStr::new(&height), output.as_os_str()];
    let result = self_worker::run(Worker::SampleVideo, &args, Duration::from_secs(20), REPLY_LIMIT, cancel)?;
    if result.status != 0 {
        let _ = std::fs::remove_file(output);
        bail!("The video worker could not decode a frame at {seconds} seconds")
    }
    let value: Value = fileid_json::from_slice(&result.stdout).context("The video worker returned an invalid reply")?;
    value["seconds"].as_f64().filter(|seconds| seconds.is_finite()).context("The video worker returned an invalid reply")
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PoolFrame {
    pub(crate) seconds: f64,
    pub(crate) file: String,
    pub(crate) signature: Vec<u8>,
}

fileid_json::object!(de PoolFrame {
    seconds: "seconds",
    file: "file",
    signature: "signature",
});

#[derive(Debug, Clone)]
pub(crate) struct PoolManifest {
    pub(crate) duration: f64,
    pub(crate) frames: Vec<PoolFrame>,
}

fileid_json::object!(de PoolManifest {
    duration: "duration",
    frames: "frames",
});

pub(crate) fn sample_pool(source: &Path, interval: f64, max_side: u32, directory: &Path, duration_hint: f64, cancel: &AtomicBool) -> Result<PoolManifest> {
    std::fs::create_dir_all(directory)?;
    let (interval, max_side) = (interval.to_string(), max_side.to_string());
    let args = [source.as_os_str(), OsStr::new(&interval), OsStr::new(&max_side), directory.as_os_str()];
    let timeout = Duration::from_secs_f64((60.0 + duration_hint.max(0.0) * 2.0).min(3_600.0));
    let result = self_worker::run(Worker::SampleVideoPool, &args, timeout, REPLY_LIMIT, cancel)?;
    match result.status {
        0 => {}
        EXIT_SOURCE_CHANGED => bail!("The source changed during analysis. Rescan it before continuing."),
        _ => bail!("The video worker could not decode a stable source frame."),
    }
    let manifest: PoolManifest = fileid_json::from_slice(&std::fs::read(directory.join("manifest.json"))?)
        .context("The video worker wrote an invalid frame manifest")?;
    ensure!(
        manifest.duration.is_finite()
            && manifest.duration > 0.0
            && !manifest.frames.is_empty()
            && manifest.frames.iter().all(|frame| frame.seconds.is_finite()
                && frame.seconds >= 0.0
                && !frame.file.contains('/')
                && frame.signature.len() == crate::pipeline::timeline_analysis::SIGNAL_WIDTH * crate::pipeline::timeline_analysis::SIGNAL_HEIGHT),
        "The video worker wrote an invalid frame manifest"
    );
    Ok(manifest)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpeechStatus {
    Ready,
    Unavailable,
    /// A request would make macOS end the process: the engine is not inside FileID.app, or the app was started from a
    /// terminal or script, which becomes the process responsible for the request.
    CannotAsk,
}

/// With `ask`, an undecided user sees the system permission prompt for FileID.app.
pub(crate) fn speech_status(ask: bool) -> SpeechStatus {
    // SAFETY: plain value call.
    match unsafe { ffi::fileid_apple_speech_status(ask) } {
        1 => SpeechStatus::Ready,
        -1 => SpeechStatus::CannotAsk,
        _ => SpeechStatus::Unavailable,
    }
}

pub(crate) fn speech_model_version() -> String {
    // SAFETY: no arguments; the reply is a string the adapter allocated for us.
    let pointer = unsafe { ffi::fileid_apple_speech_model_version() };
    if pointer.is_null() {
        return "apple-speech-ondevice-v1/unknown".into();
    }
    // SAFETY: NUL-terminated adapter string, freed once below.
    let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
    // SAFETY: released exactly once, with the adapter's allocator.
    unsafe { ffi::fileid_apple_free(pointer.cast()) };
    text
}

pub(crate) use crate::pipeline::speech_passages::Segment as SpeechSegment;

pub(crate) fn transcribe(source: &Path, start: f64, end: f64, cancel: &AtomicBool) -> Result<Vec<SpeechSegment>> {
    let path = c_path(source)?;
    // SAFETY: the path and the flag outlive the synchronous call.
    let value = reply(unsafe { ffi::fileid_apple_speech_transcribe(path.as_ptr(), start, end, flag(cancel)) })?;
    fileid_json::from_value(value["segments"].clone()).context("The transcript couldn’t be read. Try again.")
}

pub(crate) fn is_worker(args: &[OsString]) -> bool {
    args.first().is_some_and(|flag| Worker::from_flag(flag).is_some())
}

pub(crate) fn run_worker(args: &[OsString]) -> Option<i32> {
    let worker = Worker::from_flag(args.first()?)?;
    watch_parent();
    let args = &args[1..];
    Some(match worker {
        Worker::SampleVideo => frame_worker(args),
        Worker::SampleVideoPool => pool_worker(args),
        Worker::ConvertVideo => convert_worker(args),
    })
}

fn watch_parent() {
    // SAFETY: getppid has no preconditions.
    let parent = unsafe { libc::getppid() };
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        // SAFETY: as above; _exit ends only this worker.
        if unsafe { libc::getppid() } != parent {
            unsafe { libc::_exit(9) }
        }
    });
}

fn print(value: &Value) {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(value.to_string().as_bytes());
    let _ = stdout.flush();
}

fn frame_worker(args: &[OsString]) -> i32 {
    let [source, seconds, width, height, output] = args else { return EXIT_INVALID };
    let (Some(seconds), Some(width), Some(height)) = (
        seconds.to_str().and_then(|s| s.parse::<f64>().ok()).filter(|s| s.is_finite() && *s >= 0.0),
        width.to_str().and_then(|s| s.parse::<u32>().ok()).filter(|w| (2..=8192).contains(w)),
        height.to_str().and_then(|s| s.parse::<u32>().ok()).filter(|h| (2..=8192).contains(h)),
    ) else {
        return EXIT_INVALID;
    };
    let output = PathBuf::from(output);
    if output.exists() {
        return EXIT_INVALID;
    }
    let Ok(path) = c_path(Path::new(source)) else { return EXIT_INVALID };
    let mut actual = f64::NAN;
    // SAFETY: the path outlives the call; `actual` is a valid out-pointer.
    let pixels = unsafe { ffi::fileid_apple_video_frame(path.as_ptr(), seconds, width, height, &raw mut actual) };
    if pixels.is_null() {
        return EXIT_FAILED;
    }
    let length = width as usize * height as usize * 3;
    // SAFETY: the adapter returned `length` bytes it allocated for us.
    let rgb = unsafe { std::slice::from_raw_parts(pixels, length) }.to_vec();
    // SAFETY: released exactly once, with the adapter's allocator.
    unsafe { ffi::fileid_apple_free(pixels.cast()) };
    let Some(image) = fileid_image::Image::from_raw(width, height, fileid_image::Layout::Rgb, rgb) else { return EXIT_FAILED };
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&output).map_err(Error::from).and_then(|file| {
        let mut writer = std::io::BufWriter::new(file);
        image.write_to(&mut writer, fileid_image::Format::Jpeg)?;
        Ok(())
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&output);
        return EXIT_FAILED;
    }
    print(&fileid_json::json!({ "seconds": actual }));
    0
}

/// `<source> <interval> <maxPixelSize> <directory>`, the frame worker's argument order.
fn pool_worker(args: &[OsString]) -> i32 {
    let [source, interval, max_side, directory] = args else { return EXIT_INVALID };
    let (Some(interval), Some(max_side)) = (
        interval.to_str().and_then(|s| s.parse::<f64>().ok()),
        max_side.to_str().and_then(|s| s.parse::<u32>().ok()),
    ) else {
        return EXIT_INVALID;
    };
    let (Ok(path), Ok(directory)) = (c_path(Path::new(source)), c_path(Path::new(directory))) else { return EXIT_INVALID };
    // SAFETY: both strings outlive the call; no cancellation flag (the engine kills the worker).
    unsafe { ffi::fileid_apple_video_pool(path.as_ptr(), interval, max_side, directory.as_ptr(), std::ptr::null()) }
}

fn convert_worker(args: &[OsString]) -> i32 {
    let [request] = args else { return EXIT_INVALID };
    let Ok(request) = CString::new(request.as_bytes()) else { return EXIT_INVALID };
    // SAFETY: the request outlives the call; the reply is freed below.
    let pointer = unsafe { ffi::fileid_apple_media_export(request.as_ptr(), std::ptr::null()) };
    if pointer.is_null() {
        return EXIT_FAILED;
    }
    // SAFETY: NUL-terminated adapter string, freed once below.
    let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
    // SAFETY: released exactly once, with the adapter's allocator.
    unsafe { ffi::fileid_apple_free(pointer.cast()) };
    let value: Value = fileid_json::from_str(&text).unwrap_or_else(|_| fileid_json::json!({ "error": "Native video export failed." }));
    print(&value);
    if value.get("error").is_some() { EXIT_FAILED } else { 0 }
}
