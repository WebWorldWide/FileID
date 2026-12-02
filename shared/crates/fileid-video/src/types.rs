#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    IsoBmff,
    Matroska,
    WebM,
    Avi,
    MpegTs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Vp8,
    Vp9,
    Av1,
    Mjpeg,
    Mpeg4,
    Other([u8; 4]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoTrack {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub duration_ns: Option<u64>,
    pub codec_config: Vec<u8>,
    pub track_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleRef {
    pub offset: u64,
    pub size: u32,
    pub pts_ns: i64,
    pub is_key: bool,
}

#[derive(Clone, Debug)]
pub struct Index {
    pub container: Container,
    pub track: VideoTrack,
    pub samples: Vec<SampleRef>,
    pub start_ns: i64,
}

#[derive(Clone, Debug)]
pub struct KeyframeSample {
    pub container: Container,
    pub track: VideoTrack,
    pub sample: SampleRef,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}
