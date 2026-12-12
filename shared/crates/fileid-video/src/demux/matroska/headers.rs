//! Segment `Info` and `Tracks` parsing.

use super::ebml::{elements, find, float, uint};
use crate::limits::check_dimensions;
use crate::{Codec, Error, Result, VideoTrack};

const TIMECODE_SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const VIDEO: u32 = 0xE0;
const PIXEL_WIDTH: u32 = 0xB0;
const PIXEL_HEIGHT: u32 = 0xBA;
const PROJECTION: u32 = 0x7670;
const PROJECTION_POSE_ROLL: u32 = 0x7675;
const TYPE_VIDEO: u64 = 1;
const TYPE_AUDIO: u64 = 2;
const DEFAULT_TIMECODE_SCALE: u64 = 1_000_000;

pub struct SegmentInfo {
    pub timecode_scale: u64,
    pub duration_ns: Option<u64>,
}

pub struct MatroskaTrack {
    pub number: u64,
    pub video: VideoTrack,
    pub roll_degrees: f64,
    pub has_audio: bool,
}

pub fn parse_info(payload: &[u8]) -> Result<SegmentInfo> {
    let children = elements(payload)?;
    let scale = find(&children, TIMECODE_SCALE)
        .map_or(DEFAULT_TIMECODE_SCALE, uint)
        .max(1);
    let duration_ns = find(&children, DURATION)
        .and_then(float)
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| (d * scale as f64) as u64);
    Ok(SegmentInfo {
        timecode_scale: scale,
        duration_ns,
    })
}

fn codec_for(id: &[u8], private: &[u8]) -> Codec {
    match id {
        b"V_MPEG4/ISO/AVC" => Codec::H264,
        b"V_MPEGH/ISO/HEVC" => Codec::Hevc,
        b"V_VP8" => Codec::Vp8,
        b"V_VP9" => Codec::Vp9,
        b"V_AV1" => Codec::Av1,
        b"V_MJPEG" => Codec::Mjpeg,
        b"V_MPEG4/ISO/ASP" | b"V_MPEG4/ISO/SP" | b"V_MPEG4/ISO/AP" => Codec::Mpeg4,
        b"V_MS/VFW/FOURCC" => match private.get(16..20) {
            Some(b"MJPG" | b"mjpg") => Codec::Mjpeg,
            Some(other) => Codec::Other(other.try_into().unwrap()),
            None => Codec::Other([0; 4]),
        },
        _ => Codec::Other([0; 4]),
    }
}

pub fn parse_tracks(payload: &[u8]) -> Result<MatroskaTrack> {
    let mut found: Option<MatroskaTrack> = None;
    let mut has_audio = false;
    for entry in elements(payload)?.iter().filter(|e| e.id == TRACK_ENTRY) {
        let fields = elements(entry.payload)?;
        match find(&fields, TRACK_TYPE).map(uint) {
            Some(TYPE_VIDEO) if found.is_none() => {
                let video = elements(
                    find(&fields, VIDEO)
                        .ok_or(Error::Malformed("video track without Video element"))?,
                )?;
                let dim = |id| find(&video, id).map_or(0, uint).min(u64::from(u32::MAX)) as u32;
                let (width, height) = (dim(PIXEL_WIDTH), dim(PIXEL_HEIGHT));
                check_dimensions(width, height)?;
                let roll_degrees = match find(&video, PROJECTION) {
                    Some(projection) => find(&elements(projection)?, PROJECTION_POSE_ROLL)
                        .and_then(float)
                        .filter(|roll| roll.is_finite() && roll.abs() <= 360.0)
                        .unwrap_or(0.0),
                    None => 0.0,
                };
                let private = find(&fields, CODEC_PRIVATE).unwrap_or_default();
                let codec = codec_for(find(&fields, CODEC_ID).unwrap_or_default(), private);
                let number = find(&fields, TRACK_NUMBER).map_or(0, uint);
                found = Some(MatroskaTrack {
                    number,
                    video: VideoTrack {
                        codec,
                        width,
                        height,
                        duration_ns: None,
                        codec_config: private.to_vec(),
                        track_id: number as u32,
                    },
                    roll_degrees,
                    has_audio: false,
                });
            }
            Some(TYPE_AUDIO) => has_audio = true,
            _ => {}
        }
    }
    let mut track = found.ok_or(Error::NoVideoTrack)?;
    track.has_audio = has_audio;
    Ok(track)
}
