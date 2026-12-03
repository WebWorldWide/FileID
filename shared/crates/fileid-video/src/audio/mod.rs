//! Royalty-free audio decoding: FLAC and PCM, plus the downmix and resample that speech models expect.

pub mod flac;
pub mod mp3;
pub mod ogg;
pub mod opus;
pub mod resample;
pub mod vorbis;
pub mod wav;

pub use resample::to_mono_16k;

/// Decoded audio: interleaved samples scaled to 16 bits.
#[derive(Clone, Debug, PartialEq)]
pub struct Pcm {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }
}

/// Most interleaved samples any decoder here returns: two hours of 48 kHz stereo.
pub const MAX_SAMPLES: usize = 2 * 3600 * 48_000 * 2;
