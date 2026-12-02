//! Opus decoder (RFC 6716): SILK, CELT and hybrid frames at 48 kHz, mono or stereo.
//!
//! The SILK path is integer arithmetic identical to the reference decoder; CELT is floating point. A frame with no
//! data is concealed the way libopus does, which is also how a switch between modes is bridged.

// The loops keep the reference code's indexing so each can be checked against it line by line.
#![allow(clippy::needless_range_loop)]

pub mod celt;
mod range;
pub mod silk;
pub mod stream;

use range::RangeDecoder;

pub const SAMPLE_RATE: u32 = 48_000;
const F20: usize = 960;
const F10: usize = 480;
const F5: usize = 240;
const F2_5: usize = 120;
const MAX_PACKET_SAMPLES: usize = 5760;
const MAX_FRAME_BYTES: usize = 1275;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidPacket,
    Corrupt,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::InvalidPacket => "invalid Opus packet",
            Error::Corrupt => "corrupt Opus frame",
        })
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    SilkOnly,
    Hybrid,
    CeltOnly,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bandwidth {
    Narrow,
    Medium,
    Wide,
    SuperWide,
    Full,
}

struct Toc {
    mode: Mode,
    bandwidth: Bandwidth,
    frame_size: usize,
    stereo: bool,
}

fn parse_toc(toc: u8) -> Toc {
    let (mode, bandwidth) = if toc & 0x80 != 0 {
        let bandwidth = match (toc >> 5) & 3 {
            0 => Bandwidth::Narrow,
            1 => Bandwidth::Wide,
            2 => Bandwidth::SuperWide,
            _ => Bandwidth::Full,
        };
        (Mode::CeltOnly, bandwidth)
    } else if toc & 0x60 == 0x60 {
        (
            Mode::Hybrid,
            if toc & 0x10 != 0 {
                Bandwidth::Full
            } else {
                Bandwidth::SuperWide
            },
        )
    } else {
        let bandwidth = match (toc >> 5) & 3 {
            0 => Bandwidth::Narrow,
            1 => Bandwidth::Medium,
            _ => Bandwidth::Wide,
        };
        (Mode::SilkOnly, bandwidth)
    };
    let frame_size = if toc & 0x80 != 0 {
        (F20 / 8) << ((toc >> 3) & 3)
    } else if toc & 0x60 == 0x60 {
        if toc & 0x08 != 0 { F20 } else { F20 / 2 }
    } else {
        match (toc >> 3) & 3 {
            3 => 2880,
            k => (F20 / 2) << k,
        }
    };
    Toc {
        mode,
        bandwidth,
        frame_size,
        stereo: toc & 4 != 0,
    }
}

fn parse_size(data: &[u8]) -> Option<(usize, usize)> {
    match *data.first()? {
        b if b < 252 => Some((usize::from(b), 1)),
        b => Some((4 * usize::from(*data.get(1)?) + usize::from(b), 2)),
    }
}

/// Splits a packet into its frames (RFC 6716 section 3.2).
fn parse_frames(packet: &[u8], frame_size: usize) -> Result<Vec<&[u8]>, Error> {
    let (&toc, mut data) = packet.split_first().ok_or(Error::InvalidPacket)?;
    let mut sizes: Vec<usize> = Vec::new();
    let count;
    let mut last_size = data.len();
    match toc & 3 {
        0 => count = 1,
        1 => {
            if data.len() & 1 != 0 {
                return Err(Error::InvalidPacket);
            }
            count = 2;
            last_size = data.len() / 2;
            sizes.push(last_size);
        }
        2 => {
            count = 2;
            let (size, used) = parse_size(data).ok_or(Error::InvalidPacket)?;
            data = &data[used..];
            if size > data.len() {
                return Err(Error::InvalidPacket);
            }
            sizes.push(size);
            last_size = data.len() - size;
        }
        _ => {
            let (&ch, rest) = data.split_first().ok_or(Error::InvalidPacket)?;
            data = rest;
            count = usize::from(ch & 0x3F);
            if count == 0 || frame_size * count > MAX_PACKET_SAMPLES {
                return Err(Error::InvalidPacket);
            }
            if ch & 0x40 != 0 {
                let mut padding = 0usize;
                loop {
                    let (&p, rest) = data.split_first().ok_or(Error::InvalidPacket)?;
                    data = rest;
                    padding += if p == 255 { 254 } else { usize::from(p) };
                    if p != 255 {
                        break;
                    }
                }
                if padding > data.len() {
                    return Err(Error::InvalidPacket);
                }
                data = &data[..data.len() - padding];
            }
            if ch & 0x80 != 0 {
                last_size = data.len();
                for _ in 0..count - 1 {
                    let (size, used) = parse_size(data).ok_or(Error::InvalidPacket)?;
                    data = &data[used..];
                    if size > data.len() {
                        return Err(Error::InvalidPacket);
                    }
                    sizes.push(size);
                    last_size = last_size
                        .checked_sub(used + size)
                        .ok_or(Error::InvalidPacket)?;
                }
            } else {
                if data.len() % count != 0 {
                    return Err(Error::InvalidPacket);
                }
                last_size = data.len() / count;
                sizes.extend(std::iter::repeat_n(last_size, count - 1));
            }
        }
    }
    if last_size > MAX_FRAME_BYTES {
        return Err(Error::InvalidPacket);
    }
    sizes.push(last_size);
    debug_assert_eq!(sizes.len(), count);
    let mut frames = Vec::with_capacity(count);
    for size in sizes {
        if size > data.len() {
            return Err(Error::InvalidPacket);
        }
        let (frame, rest) = data.split_at(size);
        frames.push(frame);
        data = rest;
    }
    Ok(frames)
}

pub struct Decoder {
    channels: usize,
    stream_channels: usize,
    silk: silk::Decoder,
    celt: celt::Decoder,
    silk_control: silk::Control,
    mode: Mode,
    bandwidth: Bandwidth,
    frame_size: usize,
    prev_mode: Option<Mode>,
    prev_redundancy: bool,
    decode_gain_q8: i32,
}

fn smooth_fade(in1: &[f32], in2: &[f32], out: &mut [f32], overlap: usize, channels: usize) {
    for c in 0..channels {
        for i in 0..overlap {
            let w = celt::tables::WINDOW_120[i] * celt::tables::WINDOW_120[i];
            out[i * channels + c] = w * in2[i * channels + c] + (1.0 - w) * in1[i * channels + c];
        }
    }
}

impl Decoder {
    pub fn new(channels: usize) -> Option<Self> {
        if !(1..=2).contains(&channels) {
            return None;
        }
        Some(Self {
            channels,
            stream_channels: channels,
            silk: silk::Decoder::new(),
            celt: celt::Decoder::new(channels),
            silk_control: silk::Control {
                payload_size_ms: 20,
                internal_rate_hz: 16000,
                channels_internal: channels,
                channels_api: channels,
                api_rate_hz: SAMPLE_RATE as i32,
            },
            mode: Mode::CeltOnly,
            bandwidth: Bandwidth::Full,
            frame_size: F2_5,
            prev_mode: None,
            prev_redundancy: false,
            decode_gain_q8: 0,
        })
    }

    /// Output gain from the Ogg Opus header, in Q8 dB.
    pub fn set_gain_q8(&mut self, gain: i32) {
        self.decode_gain_q8 = gain;
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Decodes one packet, appending interleaved 48 kHz samples scaled to +-1.0; returns the samples per channel.
    pub fn decode(&mut self, packet: &[u8], out: &mut Vec<f32>) -> Result<usize, Error> {
        let toc_byte = *packet.first().ok_or(Error::InvalidPacket)?;
        let toc = parse_toc(toc_byte);
        let frames = parse_frames(packet, toc.frame_size)?;
        self.mode = toc.mode;
        self.bandwidth = toc.bandwidth;
        self.frame_size = toc.frame_size;
        self.stream_channels = if toc.stereo { 2 } else { 1 };
        let start = out.len();
        let mut total = 0;
        for frame in frames {
            total += self.decode_frame(Some(frame), toc.frame_size, out)?;
        }
        if self.decode_gain_q8 != 0 {
            let gain = (6.488_141e-4_f32 * self.decode_gain_q8 as f32).exp2();
            for v in &mut out[start..] {
                *v = (*v * gain).clamp(-32767.0 / 32768.0, 32767.0 / 32768.0);
            }
        }
        Ok(total)
    }

    /// Decodes one frame, or conceals one when `data` is absent or holds no more than a header byte, appending
    /// the samples to `out`. Returns the samples per channel produced.
    fn decode_frame(
        &mut self,
        data: Option<&[u8]>,
        frame_size: usize,
        out: &mut Vec<f32>,
    ) -> Result<usize, Error> {
        let channels = self.channels;
        let frame_size = frame_size.min(MAX_PACKET_SAMPLES);
        let data = data.filter(|d| d.len() > 1);
        let frame_size = if data.is_none() {
            frame_size.min(self.frame_size)
        } else {
            frame_size
        };
        let mut audiosize;
        let mode;
        if data.is_some() {
            audiosize = self.frame_size;
            mode = self.mode;
        } else {
            audiosize = frame_size;
            mode = if self.prev_redundancy {
                Mode::CeltOnly
            } else {
                self.prev_mode.unwrap_or(Mode::CeltOnly)
            };
            if self.prev_mode.is_none() {
                out.resize(out.len() + audiosize * channels, 0.0);
                return Ok(audiosize);
            }
            if audiosize > F20 {
                let mut remaining = audiosize;
                while remaining > 0 {
                    remaining -= self.decode_frame(None, remaining.min(F20), out)?;
                }
                return Ok(frame_size);
            } else if audiosize < F20 {
                if audiosize > F10 {
                    audiosize = F10;
                } else if mode != Mode::SilkOnly && audiosize > F5 && audiosize < F10 {
                    audiosize = F5;
                }
            }
        }
        if audiosize > frame_size {
            return Err(Error::InvalidPacket);
        }
        let frame_size = audiosize;
        let bandwidth = self.bandwidth;
        let mut rd = RangeDecoder::new(data.unwrap_or(&[]));
        let mut len = data.map_or(0, <[u8]>::len);

        let mut transition = data.is_some()
            && self.prev_mode.is_some()
            && ((mode == Mode::CeltOnly
                && self.prev_mode != Some(Mode::CeltOnly)
                && !self.prev_redundancy)
                || (mode != Mode::CeltOnly && self.prev_mode == Some(Mode::CeltOnly)));
        let mut pcm_transition: Vec<f32> = Vec::new();
        if transition && mode == Mode::CeltOnly {
            self.decode_frame(None, F5.min(audiosize), &mut pcm_transition)?;
        }

        let at = out.len();
        out.resize(at + frame_size * channels, 0.0);

        let mut silk_pcm: Vec<i16> = Vec::new();
        if mode != Mode::CeltOnly {
            if self.prev_mode == Some(Mode::CeltOnly) {
                self.silk = silk::Decoder::new();
            }
            self.silk_control.payload_size_ms =
                (1000 * audiosize / SAMPLE_RATE as usize).max(10) as i32;
            if data.is_some() {
                self.silk_control.channels_internal = self.stream_channels;
                self.silk_control.internal_rate_hz = if mode == Mode::SilkOnly {
                    match bandwidth {
                        Bandwidth::Narrow => 8000,
                        Bandwidth::Medium => 12000,
                        _ => 16000,
                    }
                } else {
                    16000
                };
            }
            let ctl = self.silk_control;
            let mut decoded = 0;
            while decoded < frame_size {
                let n = self
                    .silk
                    .decode(&ctl, data.map(|_| &mut rd), decoded == 0, &mut silk_pcm);
                decoded += match n {
                    Some(n) => n,
                    None if data.is_none() => {
                        silk_pcm.resize(silk_pcm.len() + (frame_size - decoded) * channels, 0);
                        frame_size - decoded
                    }
                    None => return Err(Error::Corrupt),
                };
            }
        }

        let mut redundancy = false;
        let mut celt_to_silk = false;
        let mut redundancy_bytes = 0;
        if data.is_some()
            && mode != Mode::CeltOnly
            && rd.tell() + 17 + 20 * i32::from(mode == Mode::Hybrid) <= 8 * len as i32
        {
            redundancy = if mode == Mode::Hybrid {
                rd.bit_logp(12)
            } else {
                true
            };
            if redundancy {
                celt_to_silk = rd.bit_logp(1);
                redundancy_bytes = if mode == Mode::Hybrid {
                    rd.uint(256) as usize + 2
                } else {
                    len - ((rd.tell() as usize + 7) >> 3)
                };
                if redundancy_bytes > len {
                    return Err(Error::Corrupt);
                }
                len -= redundancy_bytes;
                if (len * 8) as i32 >= rd.tell() {
                    rd.truncate(redundancy_bytes);
                } else {
                    len = 0;
                    redundancy_bytes = 0;
                    redundancy = false;
                }
            }
        }
        let start_band = if mode == Mode::CeltOnly { 0 } else { 17 };
        if redundancy {
            transition = false;
        }
        if transition && mode != Mode::CeltOnly {
            self.decode_frame(None, F5.min(audiosize), &mut pcm_transition)?;
        }
        if data.is_some() {
            self.celt.end = match bandwidth {
                Bandwidth::Narrow => 13,
                Bandwidth::Medium | Bandwidth::Wide => 17,
                Bandwidth::SuperWide => 19,
                Bandwidth::Full => 21,
            };
        }
        self.celt.stream_channels = self.stream_channels;

        let mut redundant_audio = vec![0f32; if redundancy { F5 * channels } else { 0 }];
        let tail = data
            .filter(|_| redundancy)
            .map(|d| &d[d.len() - redundancy_bytes..]);
        if let (true, Some(tail)) = (celt_to_silk, tail) {
            self.celt.start = 0;
            let mut rrd = RangeDecoder::new(tail);
            self.celt
                .decode(&mut rrd, tail.len(), &mut redundant_audio, F5)
                .map_err(|_| Error::Corrupt)?;
        }
        self.celt.start = start_band;
        let pcm = &mut out[at..];
        if mode != Mode::SilkOnly {
            if self.prev_mode.is_some_and(|prev| prev != mode) && !self.prev_redundancy {
                self.celt.reset();
            }
            let celt_frame_size = F20.min(frame_size);
            if data.is_some() {
                self.celt
                    .decode(&mut rd, len, pcm, celt_frame_size)
                    .map_err(|_| Error::Corrupt)?;
            } else {
                self.celt
                    .conceal(celt_frame_size, pcm)
                    .map_err(|_| Error::Corrupt)?;
            }
        } else if self.prev_mode == Some(Mode::Hybrid)
            && !(redundancy && celt_to_silk && self.prev_redundancy)
        {
            self.celt.start = 0;
            let silence = [0xFFu8, 0xFF];
            let mut srd = RangeDecoder::new(&silence);
            self.celt
                .decode(&mut srd, 2, &mut pcm[..F2_5 * channels], F2_5)
                .map_err(|_| Error::Corrupt)?;
        }
        if mode != Mode::CeltOnly {
            for (p, &s) in pcm.iter_mut().zip(&silk_pcm) {
                *p += (1.0 / 32768.0) * f32::from(s);
            }
        }
        if let (false, Some(tail)) = (celt_to_silk, tail) {
            self.celt.reset();
            self.celt.start = 0;
            let mut rrd = RangeDecoder::new(tail);
            self.celt
                .decode(&mut rrd, tail.len(), &mut redundant_audio, F5)
                .map_err(|_| Error::Corrupt)?;
            let from = (frame_size - F2_5) * channels;
            let mut faded = vec![0f32; F2_5 * channels];
            smooth_fade(
                &pcm[from..from + F2_5 * channels],
                &redundant_audio[F2_5 * channels..],
                &mut faded,
                F2_5,
                channels,
            );
            pcm[from..from + F2_5 * channels].copy_from_slice(&faded);
        }
        if redundancy
            && celt_to_silk
            && (self.prev_mode != Some(Mode::SilkOnly) || self.prev_redundancy)
        {
            pcm[..F2_5 * channels].copy_from_slice(&redundant_audio[..F2_5 * channels]);
            let mut faded = vec![0f32; F2_5 * channels];
            smooth_fade(
                &redundant_audio[F2_5 * channels..],
                &pcm[F2_5 * channels..2 * F2_5 * channels],
                &mut faded,
                F2_5,
                channels,
            );
            pcm[F2_5 * channels..2 * F2_5 * channels].copy_from_slice(&faded);
        }
        if transition {
            if audiosize >= F5 {
                pcm[..F2_5 * channels].copy_from_slice(&pcm_transition[..F2_5 * channels]);
                let mut faded = vec![0f32; F2_5 * channels];
                smooth_fade(
                    &pcm_transition[F2_5 * channels..2 * F2_5 * channels],
                    &pcm[F2_5 * channels..2 * F2_5 * channels],
                    &mut faded,
                    F2_5,
                    channels,
                );
                pcm[F2_5 * channels..2 * F2_5 * channels].copy_from_slice(&faded);
            } else {
                let mut faded = vec![0f32; F2_5 * channels];
                smooth_fade(
                    &pcm_transition[..F2_5 * channels],
                    &pcm[..F2_5 * channels],
                    &mut faded,
                    F2_5,
                    channels,
                );
                pcm[..F2_5 * channels].copy_from_slice(&faded);
            }
        }
        self.prev_mode = Some(mode);
        self.prev_redundancy = redundancy && !celt_to_silk;
        Ok(audiosize)
    }
}
