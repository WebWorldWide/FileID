//! Speech audio and an H.264/AAC proxy through Media Foundation, with whatever decoders and encoders Windows ships.
//! Nothing is bundled: a codec Windows lacks (HEVC without its extension, for instance) fails with the OS error.

use super::video::{ensure_mf_started, i64_to_propvariant, propvariant_to_i64, ComScope, READF_ENDOFSTREAM};
use crate::util::error::{ensure, Context, Result};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Media::MediaFoundation::{
    MF_SOURCE_READER_ALL_STREAMS,
    IMFAttributes, IMFMediaType, IMFSample, IMFSinkWriter, IMFSourceReader, MFAudioFormat_AAC, MFAudioFormat_PCM,
    MFCreateAttributes, MFCreateMediaType, MFCreateSinkWriterFromURL, MFCreateSourceReaderFromURL, MFMediaType_Audio,
    MFMediaType_Video, MFVideoFormat_H264, MFVideoFormat_NV12, MFVideoInterlace_Progressive,
    MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_PD_DURATION,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;

const SPEECH_RATE: u32 = 16_000;
const MAX_AUDIO_SECONDS: f64 = 600.0;
const TICKS_PER_SECOND: f64 = 1e7;
const MAX_PROXY_SECONDS: f64 = 21_600.0;

fn url(path: &Path) -> Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.to_str().context("The media path must be UTF-8")?.encode_utf16().collect();
    wide.push(0);
    Ok(wide)
}

fn reader_for(path: &Path, advanced_video: bool) -> Result<IMFSourceReader> {
    let wide = url(path)?;
    // SAFETY: `wide` is NUL-terminated and outlives the call; COM objects are released by their wrappers.
    unsafe {
        let mut attributes: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attributes, 2).context("MFCreateAttributes")?;
        let attributes = attributes.context("attributes missing")?;
        if advanced_video {
            attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1).context("enable video processing")?;
        }
        MFCreateSourceReaderFromURL(PCWSTR::from_raw(wide.as_ptr()), &attributes).context("Media Foundation cannot open this file")
    }
}

fn seek(reader: &IMFSourceReader, seconds: f64) {
    if seconds > 0.0 {
        let position = i64_to_propvariant((seconds * TICKS_PER_SECOND) as i64);
        // SAFETY: the variant is initialised above and cleared after the call.
        unsafe {
            let _ = reader.SetCurrentPosition(&GUID::zeroed(), &position);
            let _ = PropVariantClear(&position as *const _ as *mut _);
        }
    }
}

fn contiguous(sample: &IMFSample) -> Result<Vec<u8>> {
    // SAFETY: the buffer stays locked only while its bytes are copied out.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer().context("ConvertToContiguousBuffer")?;
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut length = 0u32;
        buffer.Lock(&mut data, None, Some(&mut length)).context("buffer Lock")?;
        let bytes = std::slice::from_raw_parts(data, length as usize).to_vec();
        let _ = buffer.Unlock();
        Ok(bytes)
    }
}

fn pcm_type(rate: u32, channels: u32) -> Result<IMFMediaType> {
    // SAFETY: plain attribute setters on a media type this function owns.
    unsafe {
        let media: IMFMediaType = MFCreateMediaType().context("MFCreateMediaType")?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2)?;
        media.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * channels * 2)?;
        Ok(media)
    }
}

/// 16 kHz mono 16-bit samples of `[start, start + length)` seconds from the first audio stream.
pub(crate) fn audio_16k_mono(path: &Path, start: f64, length: f64, cancelled: &AtomicBool) -> Result<Vec<i16>> {
    ensure!(start.is_finite() && start >= 0.0 && length.is_finite() && length > 0.0 && length <= MAX_AUDIO_SECONDS, "Invalid audio interval");
    let _com = ComScope::enter();
    ensure_mf_started();
    let reader = reader_for(path, false)?;
    let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    // SAFETY: documented source-reader calls on a reader this function owns.
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).context("deselect streams")?;
        reader.SetStreamSelection(stream, true).context("select audio stream")?;
        reader.SetCurrentMediaType(stream, None, &pcm_type(SPEECH_RATE, 1)?).context("This file's audio cannot be decoded to 16 kHz mono PCM on this computer")?;
        seek(&reader, start);
        let wanted = (length * f64::from(SPEECH_RATE)) as usize;
        let mut samples: Vec<i16> = Vec::with_capacity(wanted);
        let mut skip: Option<usize> = None;
        while samples.len() < wanted {
            ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
            let mut flags = 0u32;
            let mut time = 0i64;
            let mut sample = None;
            reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample)).context("ReadSample")?;
            if flags & READF_ENDOFSTREAM != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let bytes = contiguous(&sample)?;
            let mut pcm: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
            if skip.is_none() {
                let lead = ((start * TICKS_PER_SECOND - time as f64) / TICKS_PER_SECOND * f64::from(SPEECH_RATE)).max(0.0) as usize;
                skip = Some(lead.min(pcm.len()));
                pcm.drain(..lead.min(pcm.len()));
            }
            samples.extend(pcm);
        }
        samples.truncate(wanted);
        ensure!(!samples.is_empty(), "No audio was decoded at that time");
        Ok(samples)
    }
}

fn packed(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn unpack(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, (value & 0xFFFF_FFFF) as u32)
}

fn even(value: f64) -> u32 {
    ((value / 2.0).round() as u32).max(1) * 2
}

/// Writes an H.264 and AAC MP4 no larger than `max_dimension` on its long side, using the Media Foundation encoders.
pub(crate) fn encode_proxy(source: &Path, output: &Path, max_dimension: u32, cancelled: &AtomicBool) -> Result<()> {
    let _com = ComScope::enter();
    ensure_mf_started();
    let reader = reader_for(source, true)?;
    let video_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let audio_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    // SAFETY: documented source-reader and sink-writer calls on objects this function owns; each sample is released by its wrapper.
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).context("deselect streams")?;
        reader.SetStreamSelection(video_stream, true).context("select video stream")?;
        let native = reader.GetNativeMediaType(video_stream, 0).context("native video type")?;
        let (native_width, native_height) = unpack(native.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
        ensure!(native_width > 0 && native_height > 0, "The video has no readable size");
        let (frame_rate_n, frame_rate_d) = unpack(native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or_else(|_| packed(30, 1)));
        let (frame_rate_n, frame_rate_d) = if frame_rate_n == 0 || frame_rate_d == 0 { (30, 1) } else { (frame_rate_n, frame_rate_d) };
        let scale = (f64::from(max_dimension) / f64::from(native_width.max(native_height))).min(1.0);
        let (width, height) = (even(f64::from(native_width) * scale), even(f64::from(native_height) * scale));
        let bitrate = if max_dimension <= 640 { 1_000_000 } else { 2_000_000 };

        let video_in: IMFMediaType = MFCreateMediaType()?;
        video_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        video_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        video_in.SetUINT64(&MF_MT_FRAME_SIZE, packed(width, height))?;
        reader.SetCurrentMediaType(video_stream, None, &video_in).context("This video cannot be decoded on this computer")?;

        let duration = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|value| {
                let ticks = propvariant_to_i64(&value);
                let _ = PropVariantClear(&value as *const _ as *mut _);
                ticks
            })
            .unwrap_or(0);
        ensure!(duration > 0 && duration as f64 / TICKS_PER_SECOND <= MAX_PROXY_SECONDS, "Unsupported media duration or dimensions.");

        let has_audio = match reader.GetNativeMediaType(audio_stream, 0) {
            Ok(native) => {
                reader.SetStreamSelection(audio_stream, true)?;
                let rate = native.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(48_000);
                let rate = if rate == 44_100 { 44_100 } else { 48_000 };
                let channels = native.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2).clamp(1, 2);
                reader.SetCurrentMediaType(audio_stream, None, &pcm_type(rate, channels)?).context("This audio cannot be decoded on this computer")?;
                Some((rate, channels))
            }
            Err(_) => None,
        };

        let wide = url(output)?;
        let mut attributes: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let writer: IMFSinkWriter = MFCreateSinkWriterFromURL(PCWSTR::from_raw(wide.as_ptr()), None, attributes.as_ref()).context("Media Foundation cannot create the output file")?;

        let video_out: IMFMediaType = MFCreateMediaType()?;
        video_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        video_out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        video_out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        video_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        video_out.SetUINT64(&MF_MT_FRAME_SIZE, packed(width, height))?;
        video_out.SetUINT64(&MF_MT_FRAME_RATE, packed(frame_rate_n, frame_rate_d))?;
        video_out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed(1, 1))?;
        let video_index = writer.AddStream(&video_out).context("This computer has no H.264 encoder")?;
        let video_feed: IMFMediaType = MFCreateMediaType()?;
        video_feed.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        video_feed.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        video_feed.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        video_feed.SetUINT64(&MF_MT_FRAME_SIZE, packed(width, height))?;
        video_feed.SetUINT64(&MF_MT_FRAME_RATE, packed(frame_rate_n, frame_rate_d))?;
        video_feed.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed(1, 1))?;
        writer.SetInputMediaType(video_index, &video_feed, None).context("The H.264 encoder rejected the picture format")?;

        let audio_index = match has_audio {
            Some((rate, channels)) => {
                let audio_out: IMFMediaType = MFCreateMediaType()?;
                audio_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                audio_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
                audio_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                audio_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
                audio_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
                audio_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)?;
                audio_out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
                let index = writer.AddStream(&audio_out).context("This computer has no AAC encoder")?;
                writer.SetInputMediaType(index, &pcm_type(rate, channels)?, None).context("The AAC encoder rejected the sound format")?;
                Some(index)
            }
            None => None,
        };
        writer.BeginWriting().context("BeginWriting")?;

        let mut next_video: Option<(IMFSample, i64)> = None;
        let mut next_audio: Option<(IMFSample, i64)> = None;
        let (mut video_done, mut audio_done) = (false, audio_index.is_none());
        let pull = |stream: u32, done: &mut bool| -> Result<Option<(IMFSample, i64)>> {
            while !*done {
                let mut flags = 0u32;
                let mut time = 0i64;
                let mut sample = None;
                reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample)).context("ReadSample")?;
                if flags & READF_ENDOFSTREAM != 0 {
                    *done = true;
                }
                if let Some(sample) = sample {
                    return Ok(Some((sample, time)));
                }
            }
            Ok(None)
        };
        loop {
            ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
            if next_video.is_none() {
                next_video = pull(video_stream, &mut video_done)?;
            }
            if next_audio.is_none() && audio_index.is_some() {
                next_audio = pull(audio_stream, &mut audio_done)?;
            }
            let video_first = match (&next_video, &next_audio) {
                (None, None) => break,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some((_, v)), Some((_, a))) => v <= a,
            };
            if video_first {
                let (sample, _) = next_video.take().context("video sample")?;
                writer.WriteSample(video_index, &sample).context("The H.264 encoder failed")?;
            } else if let (Some((sample, _)), Some(index)) = (next_audio.take(), audio_index) {
                writer.WriteSample(index, &sample).context("The AAC encoder failed")?;
            }
        }
        writer.Finalize().context("Finalize")?;
    }
    Ok(())
}
