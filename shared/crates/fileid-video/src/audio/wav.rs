//! RIFF/WAVE PCM reader: 8, 16, 24 and 32-bit integer and 32/64-bit float samples.

use super::{MAX_SAMPLES, Pcm};
use crate::{Error, Result};

const FORMAT_PCM: u16 = 1;
const FORMAT_FLOAT: u16 = 3;
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;

fn u16_at(data: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        data.get(at..at + 2)
            .ok_or(Error::Truncated)?
            .try_into()
            .unwrap(),
    ))
}

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        data.get(at..at + 4)
            .ok_or(Error::Truncated)?
            .try_into()
            .unwrap(),
    ))
}

/// Decodes a whole WAV file held in memory. `from_frame` and `frames` pick the part to return.
pub fn decode(data: &[u8], from_frame: u64, frames: u64) -> Result<Pcm> {
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(Error::UnknownContainer);
    }
    let mut at = 12usize;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= data.len() {
        let id = &data[at..at + 4];
        let declared = u32_at(data, at + 4)? as usize;
        let body = at + 8;
        let size = declared.min(data.len() - body);
        match id {
            b"fmt " => {
                let tag = u16_at(data, body)?;
                let channels = u16_at(data, body + 2)?;
                let rate = u32_at(data, body + 4)?;
                let bits = u16_at(data, body + 14)?;
                let tag = if tag == FORMAT_EXTENSIBLE && size >= 26 {
                    u16_at(data, body + 24)?
                } else {
                    tag
                };
                format = Some((tag, channels, rate, bits));
            }
            b"data" => {
                let (tag, channels, rate, bits) =
                    format.ok_or(Error::Malformed("data before fmt"))?;
                return pcm(
                    &data[body..body + size],
                    tag,
                    channels,
                    rate,
                    bits,
                    from_frame,
                    frames,
                );
            }
            _ => {}
        }
        at = body
            .checked_add(declared + (declared & 1))
            .ok_or(Error::Truncated)?;
    }
    Err(Error::Malformed("no data chunk"))
}

fn pcm(
    body: &[u8],
    tag: u16,
    channels: u16,
    rate: u32,
    bits: u16,
    from_frame: u64,
    frames: u64,
) -> Result<Pcm> {
    if channels == 0 || channels > 8 || rate == 0 || rate > 768_000 {
        return Err(Error::Malformed("wave format"));
    }
    let width = match (tag, bits) {
        (FORMAT_PCM, 8 | 16 | 24 | 32) | (FORMAT_FLOAT, 32 | 64) => usize::from(bits / 8),
        _ => return Err(Error::Refused("this PCM sample format")),
    };
    let frame_bytes = width * usize::from(channels);
    let total = (body.len() / frame_bytes) as u64;
    let first = from_frame.min(total);
    let count = frames.min(total - first);
    if count as usize * usize::from(channels) > MAX_SAMPLES {
        return Err(Error::LimitExceeded("audio length"));
    }
    let start = first as usize * frame_bytes;
    let part = &body[start..start + count as usize * frame_bytes];
    let samples = part
        .chunks_exact(width)
        .map(|s| match (tag, bits) {
            (FORMAT_PCM, 8) => (i16::from(s[0]) - 128) << 8,
            (FORMAT_PCM, 16) => i16::from_le_bytes([s[0], s[1]]),
            (FORMAT_PCM, 24) => i16::from_le_bytes([s[1], s[2]]),
            (FORMAT_PCM, _) => i16::from_le_bytes([s[2], s[3]]),
            (_, 32) => float_sample(f64::from(f32::from_le_bytes(s.try_into().unwrap()))),
            _ => float_sample(f64::from_le_bytes(s.try_into().unwrap())),
        })
        .collect();
    Ok(Pcm {
        sample_rate: rate,
        channels,
        samples,
    })
}

fn float_sample(v: f64) -> i16 {
    if v.is_nan() {
        0
    } else {
        (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
    }
}

/// A 16-bit mono WAVE file, the shape speech models read.
pub fn encode_mono_16(samples: &[i16], rate: u32) -> Vec<u8> {
    let bytes = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&FORMAT_PCM.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(bytes as u32).to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(tag: u16, bits: u16, channels: u16, body: &[u8]) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        out.extend(16u32.to_le_bytes());
        out.extend(tag.to_le_bytes());
        out.extend(channels.to_le_bytes());
        out.extend(8000u32.to_le_bytes());
        out.extend((8000 * u32::from(channels) * u32::from(bits / 8)).to_le_bytes());
        out.extend((channels * bits / 8).to_le_bytes());
        out.extend(bits.to_le_bytes());
        out.extend(b"LIST\x03\0\0\0abc\0data");
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn integer_widths_scale_to_sixteen_bits_and_skip_odd_sized_chunks() {
        let p = decode(&wav(1, 8, 1, &[128, 255, 0]), 0, u64::MAX).unwrap();
        assert_eq!(p.samples, [0, 127 << 8, -32768]);
        let p = decode(
            &wav(1, 24, 1, &[0, 0x34, 0x12, 0xff, 0xff, 0xff]),
            0,
            u64::MAX,
        )
        .unwrap();
        assert_eq!(p.samples, [0x1234, -1]);
        let p = decode(&wav(1, 16, 2, &[1, 0, 2, 0, 3, 0, 4, 0]), 1, 1).unwrap();
        assert_eq!((p.channels, p.samples), (2, vec![3, 4]));
    }

    #[test]
    fn float_samples_clip_and_nan_is_silence() {
        let body: Vec<u8> = [0.5f32, 2.0, f32::NAN, -1.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(
            decode(&wav(3, 32, 1, &body), 0, u64::MAX).unwrap().samples,
            [16384, 32767, 0, -32768]
        );
    }

    #[test]
    fn damaged_or_unsupported_files_are_refused_not_guessed() {
        assert!(decode(b"RIFFxxxxAVI ", 0, 1).is_err());
        assert!(decode(&wav(2, 4, 1, &[0; 4]), 0, 1).is_err());
        assert!(decode(&wav(1, 16, 0, &[0; 4]), 0, 1).is_err());
        assert!(decode(&wav(1, 16, 1, &[0; 4])[..30], 0, 1).is_err());
    }

    #[test]
    fn encoded_speech_wave_reads_back() {
        let samples = [0i16, 100, -100, 32767];
        assert_eq!(
            decode(&encode_mono_16(&samples, 16_000), 0, u64::MAX)
                .unwrap()
                .samples,
            samples
        );
    }
}
