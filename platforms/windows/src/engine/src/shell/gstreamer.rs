//! Video frames, speech audio and a royalty-free proxy through the GStreamer the system already has.
//!
//! GStreamer is opened at run time with `dlopen`; FileID links nothing, bundles no GStreamer or codec, and uses
//! only the plugins the distribution installed (typically `gst-libav` for H.264, HEVC and AAC). When the library
//! or a needed plugin is missing every function says so in plain words and the caller reports the feature as unavailable.

use crate::util::error::{bail, ensure, format_err, Context, Result};
use std::{
    fmt::Write as _,
    ffi::{c_char, c_int, c_uint, c_void, CStr, CString},
    path::Path,
    ptr,
    sync::{atomic::{AtomicBool, Ordering}, OnceLock},
    time::{Duration, Instant},
};

type Ptr = *mut c_void;

const GST_STATE_NULL: c_int = 1;
const GST_STATE_PAUSED: c_int = 3;
const GST_STATE_PLAYING: c_int = 4;
const GST_STATE_CHANGE_FAILURE: c_int = 0;
const GST_STATE_CHANGE_SUCCESS: c_int = 1;
const GST_STATE_CHANGE_NO_PREROLL: c_int = 3;
const GST_FORMAT_TIME: c_int = 3;
const GST_SEEK_FLAG_FLUSH: c_uint = 1;
const GST_SEEK_FLAG_ACCURATE: c_uint = 2;
const GST_MAP_READ: c_uint = 1;
const GST_MESSAGE_EOS: c_uint = 1;
const GST_MESSAGE_ERROR: c_uint = 2;
const NANOS: f64 = 1e9;
const STEP: Duration = Duration::from_millis(100);
const PREROLL_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_FRAME_BYTES: usize = 64 << 20;
const MAX_AUDIO_SECONDS: f64 = 600.0;

pub(crate) const MISSING: &str = "GStreamer is not installed on this computer, so H.264, HEVC and AAC files cannot be decoded here. Install GStreamer with its libav plugins to turn this on.";

#[repr(C)]
struct MapInfo {
    memory: Ptr,
    flags: c_uint,
    data: *mut u8,
    size: usize,
    maxsize: usize,
    user_data: [Ptr; 4],
    reserved: [Ptr; 4],
}

#[repr(C)]
struct GError {
    domain: c_uint,
    code: c_int,
    message: *const c_char,
}

struct Api {
    init_check: unsafe extern "C" fn(*mut c_int, *mut Ptr, *mut Ptr) -> c_int,
    parse_launch: unsafe extern "C" fn(*const c_char, *mut Ptr) -> Ptr,
    set_state: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    get_state: unsafe extern "C" fn(Ptr, *mut c_int, *mut c_int, u64) -> c_int,
    seek_simple: unsafe extern "C" fn(Ptr, c_int, c_uint, i64) -> c_int,
    get_by_name: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
    get_bus: unsafe extern "C" fn(Ptr) -> Ptr,
    pop_filtered: unsafe extern "C" fn(Ptr, u64, c_uint) -> Ptr,
    parse_error: unsafe extern "C" fn(Ptr, *mut *mut GError, *mut *mut c_char),
    mini_object_unref: unsafe extern "C" fn(Ptr),
    object_unref: unsafe extern "C" fn(Ptr),
    sample_buffer: unsafe extern "C" fn(Ptr) -> Ptr,
    buffer_map: unsafe extern "C" fn(Ptr, *mut MapInfo, c_uint) -> c_int,
    buffer_unmap: unsafe extern "C" fn(Ptr, *mut MapInfo),
    free: unsafe extern "C" fn(Ptr),
    error_free: unsafe extern "C" fn(*mut GError),
    factory_find: unsafe extern "C" fn(*const c_char) -> Ptr,
    pull_preroll: unsafe extern "C" fn(Ptr, u64) -> Ptr,
    pull_sample: unsafe extern "C" fn(Ptr, u64) -> Ptr,
    is_eos: unsafe extern "C" fn(Ptr) -> c_int,
}

// SAFETY: the table holds function pointers into libraries that stay loaded for the life of the process.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

fn open(names: &[&str]) -> Option<Ptr> {
    names.iter().find_map(|name| {
        let name = CString::new(*name).ok()?;
        // SAFETY: `name` is a valid NUL-terminated string.
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        (!handle.is_null()).then_some(handle)
    })
}

fn symbol<T: Copy>(handle: Ptr, name: &str) -> Option<T> {
    assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<Ptr>());
    let name = CString::new(name).ok()?;
    // SAFETY: `handle` came from dlopen and `name` is NUL-terminated.
    let address = unsafe { libc::dlsym(handle, name.as_ptr()) };
    // SAFETY: `T` is a function-pointer type of the same size, matching the documented C signature.
    (!address.is_null()).then(|| unsafe { std::mem::transmute_copy::<Ptr, T>(&address) })
}

fn load() -> std::result::Result<Api, String> {
    let core = open(&["libgstreamer-1.0.so.0", "libgstreamer-1.0.0.dylib", "libgstreamer-1.0.dylib"]).ok_or_else(|| MISSING.to_owned())?;
    let app = open(&["libgstapp-1.0.so.0", "libgstapp-1.0.0.dylib", "libgstapp-1.0.dylib"]).ok_or_else(|| MISSING.to_owned())?;
    macro_rules! get {
        ($handle:expr, $name:literal) => {
            symbol($handle, $name).ok_or_else(|| format!("GStreamer is installed but lacks {}; it is too old.", $name))?
        };
    }
    let api = Api {
        init_check: get!(core, "gst_init_check"),
        parse_launch: get!(core, "gst_parse_launch"),
        set_state: get!(core, "gst_element_set_state"),
        get_state: get!(core, "gst_element_get_state"),
        seek_simple: get!(core, "gst_element_seek_simple"),
        get_by_name: get!(core, "gst_bin_get_by_name"),
        get_bus: get!(core, "gst_element_get_bus"),
        pop_filtered: get!(core, "gst_bus_timed_pop_filtered"),
        parse_error: get!(core, "gst_message_parse_error"),
        mini_object_unref: get!(core, "gst_mini_object_unref"),
        object_unref: get!(core, "gst_object_unref"),
        sample_buffer: get!(core, "gst_sample_get_buffer"),
        buffer_map: get!(core, "gst_buffer_map"),
        buffer_unmap: get!(core, "gst_buffer_unmap"),
        free: get!(core, "g_free"),
        error_free: get!(core, "g_error_free"),
        factory_find: get!(core, "gst_element_factory_find"),
        pull_preroll: get!(app, "gst_app_sink_try_pull_preroll"),
        pull_sample: get!(app, "gst_app_sink_try_pull_sample"),
        is_eos: get!(app, "gst_app_sink_is_eos"),
    };
    // SAFETY: plugin scanning stays in this process (no helper), and a null argument list is allowed.
    unsafe {
        libc::setenv(c"GST_REGISTRY_FORK".as_ptr(), c"no".as_ptr(), 0);
        ensure_ok((api.init_check)(ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) != 0)?;
    }
    Ok(api)
}

fn ensure_ok(ok: bool) -> std::result::Result<(), String> {
    ok.then_some(()).ok_or_else(|| "GStreamer is installed but could not start.".to_owned())
}

fn api() -> Result<&'static Api> {
    static API: OnceLock<std::result::Result<Api, String>> = OnceLock::new();
    API.get_or_init(load).as_ref().map_err(|reason| format_err!("{reason}"))
}

/// Why GStreamer cannot be used, or `None` when it loaded.
pub(crate) fn unavailable_reason() -> Option<String> {
    api().err().map(|error| error.to_string())
}

pub(crate) fn has_elements(names: &[&str]) -> bool {
    let Ok(api) = api() else { return false };
    names.iter().all(|name| {
        let Ok(name) = CString::new(*name) else { return false };
        // SAFETY: `name` is NUL-terminated; a non-null factory is released below.
        let factory = unsafe { (api.factory_find)(name.as_ptr()) };
        if factory.is_null() {
            return false;
        }
        // SAFETY: the lookup returned a reference we own.
        unsafe { (api.object_unref)(factory) };
        true
    })
}

struct Pipeline {
    api: &'static Api,
    element: Ptr,
}

impl Pipeline {
    fn launch(description: &str) -> Result<Self> {
        let api = api()?;
        let text = CString::new(description).context("Invalid GStreamer pipeline")?;
        // SAFETY: `text` is NUL-terminated and the error out-pointer may be null.
        let element = unsafe { (api.parse_launch)(text.as_ptr(), ptr::null_mut()) };
        ensure!(!element.is_null(), "GStreamer could not build a pipeline for this file; a decoder plugin is probably missing.");
        Ok(Self { api, element })
    }

    fn state(&self, state: c_int) -> Result<()> {
        // SAFETY: `element` is a live pipeline owned by `self`.
        let result = unsafe { (self.api.set_state)(self.element, state) };
        ensure!(result != GST_STATE_CHANGE_FAILURE, "{}", self.error().unwrap_or_else(|| "GStreamer could not start the pipeline.".into()));
        Ok(())
    }

    fn settle(&self, cancelled: &AtomicBool) -> Result<()> {
        let deadline = Instant::now() + PREROLL_TIMEOUT;
        loop {
            ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
            if let Some(error) = self.error() {
                bail!("{error}");
            }
            // SAFETY: the out-pointers may be null.
            let result = unsafe { (self.api.get_state)(self.element, ptr::null_mut(), ptr::null_mut(), STEP.as_nanos() as u64) };
            if result == GST_STATE_CHANGE_FAILURE {
                bail!("GStreamer could not open this file.");
            }
            if result == GST_STATE_CHANGE_SUCCESS || result == GST_STATE_CHANGE_NO_PREROLL {
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "GStreamer took too long to open this file.");
        }
    }

    fn bus_message(&self, types: c_uint, wait: Duration) -> Option<Ptr> {
        // SAFETY: the bus reference is released before returning; the message, when present, is the caller's.
        unsafe {
            let bus = (self.api.get_bus)(self.element);
            if bus.is_null() {
                return None;
            }
            let message = (self.api.pop_filtered)(bus, wait.as_nanos() as u64, types);
            (self.api.object_unref)(bus);
            (!message.is_null()).then_some(message)
        }
    }

    fn error(&self) -> Option<String> {
        let message = self.bus_message(GST_MESSAGE_ERROR, Duration::ZERO)?;
        let mut error: *mut GError = ptr::null_mut();
        let mut debug: *mut c_char = ptr::null_mut();
        // SAFETY: the message is an error message (filtered above); GStreamer fills both out-pointers.
        let text = unsafe {
            (self.api.parse_error)(message, &raw mut error, &raw mut debug);
            let text = (!error.is_null() && !(*error).message.is_null()).then(|| CStr::from_ptr((*error).message).to_string_lossy().into_owned());
            if !error.is_null() {
                (self.api.error_free)(error);
            }
            if !debug.is_null() {
                (self.api.free)(debug.cast());
            }
            (self.api.mini_object_unref)(message);
            text
        };
        Some(text.map_or_else(|| "GStreamer reported an error.".into(), |text| format!("GStreamer could not decode this file: {text}")))
    }

    fn finished(&self) -> bool {
        self.bus_message(GST_MESSAGE_EOS, Duration::ZERO).is_some_and(|message| {
            // SAFETY: the message is ours to release.
            unsafe { (self.api.mini_object_unref)(message) };
            true
        })
    }

    fn named(&self, name: &str) -> Result<Ptr> {
        let name = CString::new(name)?;
        // SAFETY: `element` is a bin and `name` is NUL-terminated; the result is a new reference or null.
        let found = unsafe { (self.api.get_by_name)(self.element, name.as_ptr()) };
        ensure!(!found.is_null(), "The GStreamer pipeline has no sink.");
        Ok(found)
    }

    fn sample_bytes(&self, sample: Ptr, limit: usize) -> Result<Vec<u8>> {
        // SAFETY: the buffer belongs to `sample`, which the caller keeps alive; the mapping is released before returning.
        unsafe {
            let buffer = (self.api.sample_buffer)(sample);
            ensure!(!buffer.is_null(), "GStreamer returned an empty frame.");
            let mut info: MapInfo = std::mem::zeroed();
            ensure!((self.api.buffer_map)(buffer, &raw mut info, GST_MAP_READ) != 0, "GStreamer could not read a frame.");
            let bytes = (info.size <= limit).then(|| std::slice::from_raw_parts(info.data, info.size).to_vec());
            (self.api.buffer_unmap)(buffer, &raw mut info);
            bytes.context("GStreamer returned an oversized frame.")
        }
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // SAFETY: `element` is the only reference this value holds.
        unsafe {
            (self.api.set_state)(self.element, GST_STATE_NULL);
            (self.api.object_unref)(self.element);
        }
    }
}

fn file_uri(path: &Path) -> Result<String> {
    let absolute = std::path::absolute(path).context("Invalid media path")?;
    let text = absolute.to_str().context("Invalid media path")?;
    let mut uri = String::from("file://");
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    Ok(uri)
}

fn release(api: &Api, object: Ptr) {
    // SAFETY: `object` is a reference this module took.
    unsafe { (api.object_unref)(object) };
}

/// One decoded frame at `seconds`, scaled to exactly `width` by `height`, as RGB bytes.
pub(crate) fn frame(path: &Path, seconds: f64, width: u32, height: u32, cancelled: &AtomicBool) -> Result<Vec<u8>> {
    ensure!(seconds.is_finite() && seconds >= 0.0 && width > 0 && height > 0, "Invalid frame request");
    let uri = file_uri(path)?;
    let pipeline = Pipeline::launch(&format!(
        "uridecodebin uri={uri} name=d ! video/x-raw ! queue ! videoconvert ! videoscale ! video/x-raw,format=RGBx,width={width},height={height} \
         ! appsink name=sink max-buffers=1 sync=false"
    ))?;
    let sink = pipeline.named("sink")?;
    let result = (|| {
        pipeline.state(GST_STATE_PAUSED)?;
        pipeline.settle(cancelled)?;
        if seconds > 0.0 {
            // SAFETY: `element` is a prerolled pipeline.
            let sought = unsafe { (pipeline.api.seek_simple)(pipeline.element, GST_FORMAT_TIME, GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_ACCURATE, (seconds * NANOS) as i64) };
            ensure!(sought != 0, "GStreamer could not seek in this file.");
            pipeline.settle(cancelled)?;
        }
        // SAFETY: `sink` is an appsink; the sample is released after copying.
        let sample = unsafe { (pipeline.api.pull_preroll)(sink, PREROLL_TIMEOUT.as_nanos() as u64) };
        ensure!(!sample.is_null(), "{}", pipeline.error().unwrap_or_else(|| "GStreamer produced no frame at that time.".into()));
        let bytes = pipeline.sample_bytes(sample, MAX_FRAME_BYTES);
        // SAFETY: the sample is ours.
        unsafe { (pipeline.api.mini_object_unref)(sample) };
        let bytes = bytes?;
        ensure!(bytes.len() == width as usize * height as usize * 4, "GStreamer returned a frame of the wrong size.");
        Ok(bytes.as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect())
    })();
    release(pipeline.api, sink);
    result
}

/// 16 kHz mono 16-bit samples of `[start, start + length)` seconds.
pub(crate) fn audio_16k_mono(path: &Path, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Vec<i16>> {
    ensure!(start.is_finite() && start >= 0.0 && length.is_finite() && length > 0.0 && length <= MAX_AUDIO_SECONDS, "Invalid audio interval");
    let uri = file_uri(path)?;
    let pipeline = Pipeline::launch(&format!(
        "uridecodebin uri={uri} name=d ! audio/x-raw ! queue ! audioconvert ! audioresample ! audio/x-raw,format=S16LE,rate=16000,channels=1 \
         ! appsink name=sink sync=false max-buffers=16"
    ))?;
    let sink = pipeline.named("sink")?;
    let wanted = (length * 16_000.0) as usize;
    let result = (|| {
        pipeline.state(GST_STATE_PAUSED)?;
        pipeline.settle(cancelled)?;
        if start > 0.0 {
            // SAFETY: `element` is a prerolled pipeline.
            let sought = unsafe { (pipeline.api.seek_simple)(pipeline.element, GST_FORMAT_TIME, GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_ACCURATE, (start * NANOS) as i64) };
            ensure!(sought != 0, "GStreamer could not seek in this file.");
            pipeline.settle(cancelled)?;
        }
        pipeline.state(GST_STATE_PLAYING)?;
        let mut samples: Vec<i16> = Vec::with_capacity(wanted);
        let deadline = Instant::now() + Duration::from_secs(120);
        while samples.len() < wanted {
            ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
            ensure!(Instant::now() < deadline, "GStreamer took too long to decode the audio.");
            // SAFETY: `sink` is an appsink.
            let sample = unsafe { (pipeline.api.pull_sample)(sink, STEP.as_nanos() as u64) };
            if sample.is_null() {
                if let Some(error) = pipeline.error() {
                    bail!("{error}");
                }
                // SAFETY: `sink` is an appsink.
                if unsafe { (pipeline.api.is_eos)(sink) } != 0 || pipeline.finished() {
                    break;
                }
                continue;
            }
            let bytes = pipeline.sample_bytes(sample, MAX_FRAME_BYTES);
            // SAFETY: the sample is ours.
            unsafe { (pipeline.api.mini_object_unref)(sample) };
            samples.extend(bytes?.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)));
        }
        samples.truncate(wanted);
        ensure!(!samples.is_empty(), "GStreamer found no audio at that time.");
        Ok(samples)
    })();
    release(pipeline.api, sink);
    result
}

/// A VP9 and Opus WebM copy of `source`, no larger than `max_dimension` on its long side. Needs the `vp9enc`,
/// `opusenc` and `webmmux` plugins; returns an error naming that when they are absent.
pub(crate) fn encode_webm_proxy(source: &Path, output: &Path, max_dimension: u32, width: u32, height: u32, has_audio: bool, cancelled: &AtomicBool) -> Result<()> {
    ensure!(has_elements(&["vp9enc", "webmmux"]) && (!has_audio || has_elements(&["opusenc"])), "This computer's GStreamer has no VP9 and Opus encoder; install the gst-plugins-good and gst-plugins-base packages.");
    ensure!(width > 0 && height > 0 && max_dimension > 0, "Invalid proxy size");
    let (scaled_width, scaled_height) = {
        let long = width.max(height);
        let scale = f64::from(max_dimension.min(long)) / f64::from(long);
        (((f64::from(width) * scale / 2.0).round() as u32).max(1) * 2, ((f64::from(height) * scale / 2.0).round() as u32).max(1) * 2)
    };
    let uri = file_uri(source)?;
    let destination = CString::new(output.to_str().context("Invalid output path")?)?;
    ensure!(!destination.to_bytes().iter().any(|b| matches!(b, b'"' | b'\\')), "Invalid output path");
    let audio = if has_audio { "d. ! audio/x-raw ! queue ! audioconvert ! audioresample ! opusenc bitrate=64000 ! queue ! mux." } else { "" };
    let bitrate = if max_dimension <= 640 { 800_000 } else { 1_600_000 };
    let pipeline = Pipeline::launch(&format!(
        "webmmux name=mux ! filesink location=\"{}\" uridecodebin uri={uri} name=d d. ! video/x-raw ! queue ! videoconvert ! videoscale \
         ! video/x-raw,width={scaled_width},height={scaled_height} ! vp9enc target-bitrate={bitrate} deadline=1 cpu-used=4 ! queue ! mux. {audio}",
        destination.to_string_lossy()
    ))?;
    pipeline.state(GST_STATE_PLAYING)?;
    let deadline = Instant::now() + Duration::from_hours(6);
    loop {
        ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
        if let Some(error) = pipeline.error() {
            bail!("{error}");
        }
        if pipeline.bus_message(GST_MESSAGE_EOS, STEP).is_some_and(|message| {
            // SAFETY: the message is ours to release.
            unsafe { (pipeline.api.mini_object_unref)(message) };
            true
        }) {
            return Ok(());
        }
        ensure!(Instant::now() < deadline, "GStreamer took too long to write the proxy.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_gstreamer_every_entry_point_says_so_in_plain_words() {
        if unavailable_reason().is_none() {
            return;
        }
        let never = AtomicBool::new(false);
        let path = Path::new("clip.mp4");
        assert_eq!(frame(path, 0.0, 8, 8, &never).unwrap_err().to_string(), MISSING);
        assert_eq!(audio_16k_mono(path, 0.0, 1.0, &never).unwrap_err().to_string(), MISSING);
        assert!(!has_elements(&["fakesink"]));
        assert_eq!(unavailable_reason().as_deref(), Some(MISSING));
    }

    #[test]
    fn a_found_gstreamer_decodes_a_generated_clip_when_one_can_be_made() {
        if unavailable_reason().is_some() || !has_elements(&["avdec_h264"]) {
            return;
        }
        let dir = std::env::temp_dir().join(format!("fileid-gst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x96:rate=15:duration=2", "-f", "lavfi", "-i", "sine=duration=2", "-c:v", "h264", "-c:a", "aac", "-shortest"])
            .arg(&clip)
            .status();
        if made.is_ok_and(|status| status.success()) {
            let never = AtomicBool::new(false);
            assert_eq!(frame(&clip, 1.0, 80, 48, &never).unwrap().len(), 80 * 48 * 3);
            assert!(audio_16k_mono(&clip, 0.5, 1.0, &never).unwrap().len() >= 15_000);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
