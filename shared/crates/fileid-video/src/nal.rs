//! Re-packages an H.264 or HEVC key-frame sample for a platform hardware decoder: the parameter
//! sets (from `avcC`/`hvcC`, or found in an Annex B sample) and the sample as length-prefixed NAL units.

use crate::{Codec, Error, KeyframeSample, Result};

const MAX_PARAMETER_SETS: usize = 16;
const MAX_PARAMETER_SET_BYTES: usize = 64 * 1024;
const OUT_LENGTH_SIZE: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecoderInput {
    pub hevc: bool,
    pub nal_length_size: usize,
    pub parameter_sets: Vec<Vec<u8>>,
    pub sample: Vec<u8>,
}

fn be16(d: &[u8], at: usize) -> Result<usize> {
    d.get(at..at + 2)
        .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
        .ok_or(Error::Truncated)
}

fn push_set(sets: &mut Vec<Vec<u8>>, bytes: &[u8]) -> Result<()> {
    if sets.len() >= MAX_PARAMETER_SETS || bytes.is_empty() || bytes.len() > MAX_PARAMETER_SET_BYTES
    {
        return Err(Error::LimitExceeded("parameter sets"));
    }
    sets.push(bytes.to_vec());
    Ok(())
}

fn avcc_sets(cfg: &[u8]) -> Result<(usize, Vec<Vec<u8>>)> {
    let length_size = usize::from(*cfg.get(4).ok_or(Error::Truncated)? & 3) + 1;
    let mut sets = Vec::new();
    let mut pos = 5;
    for pass in 0..2 {
        let raw = *cfg.get(pos).ok_or(Error::Truncated)?;
        let count = if pass == 0 { raw & 0x1F } else { raw };
        pos += 1;
        for _ in 0..count {
            let len = be16(cfg, pos)?;
            push_set(
                &mut sets,
                cfg.get(pos + 2..pos + 2 + len).ok_or(Error::Truncated)?,
            )?;
            pos += 2 + len;
        }
    }
    Ok((length_size, sets))
}

fn hvcc_sets(cfg: &[u8]) -> Result<(usize, Vec<Vec<u8>>)> {
    let length_size = usize::from(*cfg.get(21).ok_or(Error::Truncated)? & 3) + 1;
    let arrays = *cfg.get(22).ok_or(Error::Truncated)?;
    let mut sets = Vec::new();
    let mut pos = 23;
    for _ in 0..arrays {
        let kind = *cfg.get(pos).ok_or(Error::Truncated)? & 0x3F;
        let count = be16(cfg, pos + 1)?;
        pos += 3;
        for _ in 0..count {
            let len = be16(cfg, pos)?;
            let nal = cfg.get(pos + 2..pos + 2 + len).ok_or(Error::Truncated)?;
            if (32..=34).contains(&kind) {
                push_set(&mut sets, nal)?;
            }
            pos += 2 + len;
        }
    }
    Ok((length_size, sets))
}

fn annex_b_nals(d: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= d.len() {
        if d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(k, &s)| {
            let mut e = starts.get(k + 1).map_or(d.len(), |next| next - 3);
            while e > s && d[e - 1] == 0 {
                e -= 1;
            }
            &d[s..e]
        })
        .filter(|nal| !nal.is_empty())
        .collect()
}

fn is_parameter_set(hevc: bool, nal: &[u8]) -> bool {
    let first = nal.first().copied().unwrap_or(0);
    if hevc {
        (32..=34).contains(&((first >> 1) & 0x3F))
    } else {
        matches!(first & 0x1F, 7 | 8)
    }
}

fn from_annex_b(hevc: bool, data: &[u8]) -> Result<DecoderInput> {
    let mut sets = Vec::new();
    let mut sample = Vec::with_capacity(data.len() + 16);
    for nal in annex_b_nals(data) {
        if is_parameter_set(hevc, nal) {
            push_set(&mut sets, nal)?;
        }
        sample.extend((nal.len() as u32).to_be_bytes());
        sample.extend(nal);
    }
    if sample.is_empty() {
        return Err(Error::Malformed("no NAL units in the sample"));
    }
    Ok(DecoderInput {
        hevc,
        nal_length_size: OUT_LENGTH_SIZE,
        parameter_sets: sets,
        sample,
    })
}

pub fn decoder_input(sample: &KeyframeSample) -> Result<DecoderInput> {
    let hevc = match sample.track.codec {
        Codec::H264 => false,
        Codec::Hevc => true,
        codec => return Err(Error::Unsupported { codec }),
    };
    let cfg = &sample.track.codec_config;
    if cfg.first() != Some(&1) {
        let input = from_annex_b(hevc, &sample.data)?;
        if input.parameter_sets.is_empty() {
            return Err(Error::Malformed("no parameter sets for the decoder"));
        }
        return Ok(input);
    }
    let (nal_length_size, parameter_sets) = if hevc {
        hvcc_sets(cfg)?
    } else {
        avcc_sets(cfg)?
    };
    if parameter_sets.is_empty() {
        return Err(Error::Malformed("no parameter sets for the decoder"));
    }
    Ok(DecoderInput {
        hevc,
        nal_length_size,
        parameter_sets,
        sample: sample.data.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Container, SampleRef, VideoTrack};

    fn keyframe(codec: Codec, config: Vec<u8>, data: Vec<u8>) -> KeyframeSample {
        KeyframeSample {
            container: Container::Matroska,
            track: VideoTrack {
                codec,
                width: 16,
                height: 16,
                duration_ns: None,
                codec_config: config,
                track_id: 1,
            },
            sample: SampleRef {
                offset: 0,
                size: data.len() as u32,
                pts_ns: 0,
                is_key: true,
            },
            data,
        }
    }

    #[test]
    fn avcc_config_gives_parameter_sets_and_keeps_the_sample() {
        let cfg = vec![1, 100, 0, 30, 0xFF, 0xE1, 0, 2, 0x67, 1, 1, 0, 1, 0x68];
        let input = decoder_input(&keyframe(Codec::H264, cfg, vec![0, 0, 0, 1, 0x65])).unwrap();
        assert_eq!(input.parameter_sets, vec![vec![0x67, 1], vec![0x68]]);
        assert_eq!(
            (input.nal_length_size, input.sample),
            (4, vec![0, 0, 0, 1, 0x65])
        );
    }

    #[test]
    fn annex_b_sample_is_length_prefixed_and_sets_are_found() {
        let data = vec![0, 0, 0, 1, 0x67, 9, 0, 0, 1, 0x68, 8, 0, 0, 1, 0x65, 7, 7];
        let input = decoder_input(&keyframe(Codec::H264, Vec::new(), data)).unwrap();
        assert_eq!(input.parameter_sets, vec![vec![0x67, 9], vec![0x68, 8]]);
        assert_eq!(
            input.sample,
            vec![
                0, 0, 0, 2, 0x67, 9, 0, 0, 0, 2, 0x68, 8, 0, 0, 0, 3, 0x65, 7, 7
            ]
        );
    }

    #[test]
    fn hevc_config_skips_non_parameter_set_arrays() {
        let mut cfg = vec![0u8; 22];
        cfg[0] = 1;
        cfg[21] = 3;
        cfg.extend([2, 0x20, 0, 1, 0, 2, 0x40, 1, 0x27, 0, 1, 0, 2, 0x4E, 1]);
        let input = decoder_input(&keyframe(Codec::Hevc, cfg, vec![0, 0, 0, 1, 0x26])).unwrap();
        assert_eq!(input.parameter_sets, vec![vec![0x40, 1]]);
    }

    #[test]
    fn truncated_or_oversized_config_is_an_error_not_a_panic() {
        for cut in 0..14 {
            let cfg = vec![1, 100, 0, 30, 0xFF, 0xE1, 0, 2, 0x67, 1, 1, 0, 1, 0x68];
            let _ = decoder_input(&keyframe(Codec::H264, cfg[..cut].to_vec(), vec![1, 2, 3]));
        }
        let cfg = vec![1, 0, 0, 0, 0xFF, 0xE1, 0xFF, 0xFF];
        assert!(decoder_input(&keyframe(Codec::H264, cfg, vec![1])).is_err());
        assert!(matches!(
            decoder_input(&keyframe(Codec::Vp8, Vec::new(), vec![1])),
            Err(Error::Unsupported { .. })
        ));
    }
}
