//! VP8 frame tag and the key-frame header fields that precede the token probabilities.

use super::bool_decoder::BoolDecoder;
use crate::limits::check_dimensions;
use crate::{Error, Result};

const START_CODE: [u8; 3] = [0x9D, 0x01, 0x2A];
const MAX_PARTITION_BITS: u32 = 2;

#[derive(Debug, PartialEq, Eq)]
pub struct FrameTag {
    pub key_frame: bool,
    pub version: u8,
    pub show_frame: bool,
    pub first_partition_size: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Dimensions {
    pub width: u32,
    pub height: u32,
    pub horizontal_scale: u8,
    pub vertical_scale: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Segmentation {
    pub enabled: bool,
    pub update_map: bool,
    pub absolute_values: bool,
    pub quantizer: [i32; 4],
    pub filter_level: [i32; 4],
    pub tree_probs: [u8; 3],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoopFilter {
    pub simple: bool,
    pub level: u8,
    pub sharpness: u8,
    pub deltas_enabled: bool,
    pub ref_deltas: [i32; 4],
    pub mode_deltas: [i32; 4],
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Quantizers {
    pub y_ac: i32,
    pub y_dc_delta: i32,
    pub y2_dc_delta: i32,
    pub y2_ac_delta: i32,
    pub uv_dc_delta: i32,
    pub uv_ac_delta: i32,
}

/// Where a golden or alternate reference is copied from before the new frame replaces anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopySource {
    #[default]
    None,
    Last,
    Other,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReferenceUpdates {
    pub refresh_golden: bool,
    pub refresh_altref: bool,
    pub copy_to_golden: CopySource,
    pub copy_to_altref: CopySource,
    pub sign_bias_golden: bool,
    pub sign_bias_altref: bool,
    pub refresh_last: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FrameHeader {
    pub key_frame: bool,
    pub color_space: bool,
    pub clamping_required: bool,
    pub segmentation: Segmentation,
    pub loop_filter: LoopFilter,
    pub partition_count: usize,
    pub quantizers: Quantizers,
    pub refresh_entropy: bool,
    pub references: ReferenceUpdates,
}

/// Header state that later frames inherit when their headers do not restate it.
#[derive(Clone, Debug, Default)]
pub struct HeaderState {
    pub segmentation: Segmentation,
    pub ref_deltas: [i32; 4],
    pub mode_deltas: [i32; 4],
}

pub fn parse_tag(data: &[u8]) -> Result<FrameTag> {
    let raw = data.get(..3).ok_or(Error::Truncated)?;
    let word = u32::from(raw[0]) | u32::from(raw[1]) << 8 | u32::from(raw[2]) << 16;
    Ok(FrameTag {
        key_frame: word & 1 == 0,
        version: (word >> 1 & 7) as u8,
        show_frame: word >> 4 & 1 == 1,
        first_partition_size: (word >> 5) as usize,
    })
}

pub fn parse_dimensions(data: &[u8]) -> Result<Dimensions> {
    let raw = data.get(3..10).ok_or(Error::Truncated)?;
    if raw[..3] != START_CODE {
        return Err(Error::Malformed("missing VP8 key-frame start code"));
    }
    let w = u16::from_le_bytes([raw[3], raw[4]]);
    let h = u16::from_le_bytes([raw[5], raw[6]]);
    let dims = Dimensions {
        width: u32::from(w & 0x3FFF),
        height: u32::from(h & 0x3FFF),
        horizontal_scale: (w >> 14) as u8,
        vertical_scale: (h >> 14) as u8,
    };
    check_dimensions(dims.width, dims.height)?;
    Ok(dims)
}

fn read_segmentation(d: &mut BoolDecoder<'_>, s: &mut Segmentation) {
    s.enabled = d.read_flag();
    s.update_map = false;
    if !s.enabled {
        return;
    }
    s.update_map = d.read_flag();
    if d.read_flag() {
        s.absolute_values = d.read_flag();
        for q in &mut s.quantizer {
            *q = d.read_optional_signed(7);
        }
        for l in &mut s.filter_level {
            *l = d.read_optional_signed(6);
        }
    }
    s.tree_probs = [255; 3];
    if s.update_map {
        for p in &mut s.tree_probs {
            if d.read_flag() {
                *p = d.read_literal(8) as u8;
            }
        }
    }
}

fn read_loop_filter(d: &mut BoolDecoder<'_>, state: &mut HeaderState) -> LoopFilter {
    let simple = d.read_flag();
    let level = d.read_literal(6) as u8;
    let sharpness = d.read_literal(3) as u8;
    let deltas_enabled = d.read_flag();
    if deltas_enabled && d.read_flag() {
        for delta in state
            .ref_deltas
            .iter_mut()
            .chain(state.mode_deltas.iter_mut())
        {
            if d.read_flag() {
                *delta = d.read_signed(6);
            }
        }
    }
    LoopFilter {
        simple,
        level,
        sharpness,
        deltas_enabled,
        ref_deltas: state.ref_deltas,
        mode_deltas: state.mode_deltas,
    }
}

fn read_copy_source(d: &mut BoolDecoder<'_>) -> CopySource {
    match d.read_literal(2) {
        1 => CopySource::Last,
        2 => CopySource::Other,
        _ => CopySource::None,
    }
}

fn read_references(d: &mut BoolDecoder<'_>) -> (ReferenceUpdates, bool) {
    let mut r = ReferenceUpdates {
        refresh_golden: d.read_flag(),
        refresh_altref: d.read_flag(),
        ..ReferenceUpdates::default()
    };
    if !r.refresh_golden {
        r.copy_to_golden = read_copy_source(d);
    }
    if !r.refresh_altref {
        r.copy_to_altref = read_copy_source(d);
    }
    r.sign_bias_golden = d.read_flag();
    r.sign_bias_altref = d.read_flag();
    let refresh_entropy = d.read_flag();
    r.refresh_last = d.read_flag();
    (r, refresh_entropy)
}

/// Reads the frame header fields that precede the token probability updates. A key frame must have
/// reset `state` beforehand.
pub fn read_frame_header(
    d: &mut BoolDecoder<'_>,
    key_frame: bool,
    state: &mut HeaderState,
) -> FrameHeader {
    let (color_space, clamping_required) = if key_frame {
        (d.read_flag(), !d.read_flag())
    } else {
        (false, false)
    };
    read_segmentation(d, &mut state.segmentation);
    let loop_filter = read_loop_filter(d, state);
    let partition_count = 1usize << d.read_literal(MAX_PARTITION_BITS);
    let quantizers = Quantizers {
        y_ac: d.read_literal(7) as i32,
        y_dc_delta: d.read_optional_signed(4),
        y2_dc_delta: d.read_optional_signed(4),
        y2_ac_delta: d.read_optional_signed(4),
        uv_dc_delta: d.read_optional_signed(4),
        uv_ac_delta: d.read_optional_signed(4),
    };
    let (references, refresh_entropy) = if key_frame {
        let refresh_entropy = d.read_flag();
        (
            ReferenceUpdates {
                refresh_golden: true,
                refresh_altref: true,
                refresh_last: true,
                ..ReferenceUpdates::default()
            },
            refresh_entropy,
        )
    } else {
        read_references(d)
    };
    FrameHeader {
        key_frame,
        color_space,
        clamping_required,
        segmentation: state.segmentation.clone(),
        loop_filter,
        partition_count,
        quantizers,
        refresh_entropy,
        references,
    }
}

pub fn parse_key_frame_header(first_partition: &[u8]) -> Result<FrameHeader> {
    let mut d = BoolDecoder::new(first_partition);
    let header = read_frame_header(&mut d, true, &mut HeaderState::default());
    if d.ran_past_end() {
        return Err(Error::Truncated);
    }
    Ok(header)
}

#[cfg(test)]
mod tests {
    use super::super::bool_decoder::tests::BoolEncoder;
    use super::*;

    #[test]
    fn frame_tag_fields_are_unpacked() {
        let word: u32 = 3 << 1 | 1 << 4 | 1234 << 5;
        let bytes = word.to_le_bytes();
        let tag = parse_tag(&bytes[..3]).unwrap();
        assert_eq!(
            tag,
            FrameTag {
                key_frame: true,
                version: 3,
                show_frame: true,
                first_partition_size: 1234
            }
        );
        assert!(!parse_tag(&[1, 0, 0]).unwrap().key_frame);
    }

    #[test]
    fn dimensions_need_the_start_code_and_respect_limits() {
        let mut data = vec![0, 0, 0, 0x9D, 0x01, 0x2A, 0x40, 0x41, 0xB4, 0x00];
        let dims = parse_dimensions(&data).unwrap();
        assert_eq!(
            (
                dims.width,
                dims.height,
                dims.horizontal_scale,
                dims.vertical_scale
            ),
            (320, 180, 1, 0)
        );
        data[3] = 0;
        assert!(matches!(parse_dimensions(&data), Err(Error::Malformed(_))));
        assert!(matches!(parse_dimensions(&[0; 5]), Err(Error::Truncated)));
    }

    #[test]
    fn header_fields_round_trip_through_the_test_encoder() {
        let mut e = BoolEncoder::new();
        e.write_literal(0, 1);
        e.write_literal(0, 1);
        e.write_literal(0, 1);
        e.write_literal(1, 1);
        e.write_literal(37, 6);
        e.write_literal(5, 3);
        e.write_literal(0, 1);
        e.write_literal(2, 2);
        e.write_literal(60, 7);
        e.write_literal(1, 1);
        e.write_literal(3, 4);
        e.write_literal(1, 1);
        for _ in 0..4 {
            e.write_literal(0, 1);
        }
        e.write_literal(1, 1);
        let header = parse_key_frame_header(&e.finish()).unwrap();
        assert!(header.clamping_required);
        assert!(header.loop_filter.simple);
        assert_eq!(
            (header.loop_filter.level, header.loop_filter.sharpness),
            (37, 5)
        );
        assert_eq!(header.partition_count, 4);
        assert_eq!(
            (header.quantizers.y_ac, header.quantizers.y_dc_delta),
            (60, -3)
        );
        assert!(header.refresh_entropy);
    }

    #[test]
    fn an_empty_first_partition_is_truncated() {
        assert!(matches!(parse_key_frame_header(&[]), Err(Error::Truncated)));
    }
}
