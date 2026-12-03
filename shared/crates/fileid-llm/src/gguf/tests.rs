// SPDX-License-Identifier: Apache-2.0
use std::io::Cursor;

use super::*;

fn sample() -> Vec<u8> {
    let metadata = vec![
        (
            "general.architecture".to_string(),
            MetaValue::Str("qwen3".into()),
        ),
        ("qwen3.block_count".to_string(), MetaValue::U32(2)),
        ("rope.freq".to_string(), MetaValue::F32(5.0e6)),
        ("flag".to_string(), MetaValue::Bool(true)),
        (
            "tokens".to_string(),
            MetaValue::Array(vec![
                MetaValue::Str("a".into()),
                MetaValue::Str("bc".into()),
            ]),
        ),
        (
            "types".to_string(),
            MetaValue::Array(vec![MetaValue::I32(1), MetaValue::I32(3)]),
        ),
    ];
    let tensors = vec![
        TensorDesc {
            name: "a.weight".into(),
            dims: vec![4, 2],
            dtype: GgmlType::F32,
        },
        TensorDesc {
            name: "b.weight".into(),
            dims: vec![32],
            dtype: GgmlType::Q8_0,
        },
    ];
    let mut out = Vec::new();
    write_gguf(&mut out, &metadata, &tensors, |i| {
        Ok(if i == 0 {
            (0..32).collect()
        } else {
            vec![7u8; 34]
        })
    })
    .unwrap();
    out
}

#[test]
fn round_trip_recovers_metadata_and_tensor_bytes() {
    let bytes = sample();
    let gguf = Gguf::read(Cursor::new(&bytes), bytes.len() as u64).unwrap();
    assert_eq!(gguf.version, 3);
    assert_eq!(
        gguf.meta("general.architecture").unwrap().as_str(),
        Some("qwen3")
    );
    assert_eq!(gguf.meta("qwen3.block_count").unwrap().as_u64(), Some(2));
    assert_eq!(gguf.meta("rope.freq").unwrap().as_f32(), Some(5.0e6));
    assert_eq!(gguf.meta("tokens").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(gguf.tensors.len(), 2);
    let b = gguf.tensor("b.weight").unwrap();
    assert_eq!(b.dtype, GgmlType::Q8_0);
    assert_eq!(b.offset % 32, 0);
    assert_eq!(gguf.data_offset % 32, 0);
    let a = gguf
        .read_tensor(&mut Cursor::new(&bytes), gguf.tensor("a.weight").unwrap())
        .unwrap();
    assert_eq!(a, (0..32).collect::<Vec<u8>>());
    let b = gguf.read_tensor(&mut Cursor::new(&bytes), b).unwrap();
    assert_eq!(b, vec![7u8; 34]);
}

#[test]
fn every_truncation_is_an_error_not_a_panic() {
    let bytes = sample();
    let last_tensor_end = bytes.len() - (64 - 34);
    for cut in 0..last_tensor_end {
        let result = Gguf::read(Cursor::new(&bytes[..cut]), cut as u64);
        assert!(result.is_err(), "truncation at {cut} parsed");
    }
}

#[test]
fn bad_magic_and_version_are_rejected() {
    let mut bytes = sample();
    bytes[0] = b'X';
    assert!(Gguf::read(Cursor::new(&bytes), bytes.len() as u64).is_err());
    let mut bytes = sample();
    bytes[4] = 9;
    assert!(matches!(
        Gguf::read(Cursor::new(&bytes), bytes.len() as u64),
        Err(crate::LlmError::Unsupported(_))
    ));
}

#[test]
fn absurd_counts_do_not_allocate() {
    let mut bytes = sample();
    bytes[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(Gguf::read(Cursor::new(&bytes), bytes.len() as u64).is_err());
    let mut bytes = sample();
    bytes[16..24].copy_from_slice(&(1u64 << 60).to_le_bytes());
    assert!(Gguf::read(Cursor::new(&bytes), bytes.len() as u64).is_err());
}

#[test]
fn oversized_string_length_is_rejected() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GGUF");
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    bytes.extend_from_slice(&1u64.to_le_bytes());
    bytes.extend_from_slice(&u64::MAX.to_le_bytes());
    assert!(Gguf::read(Cursor::new(&bytes), bytes.len() as u64).is_err());
}

#[test]
fn tensor_extending_past_file_is_rejected() {
    let bytes = sample();
    let short = &bytes[..bytes.len() - 40];
    assert!(Gguf::read(Cursor::new(short), short.len() as u64).is_err());
}

#[test]
fn writer_rejects_wrong_tensor_size() {
    let tensors = vec![TensorDesc {
        name: "x".into(),
        dims: vec![4],
        dtype: GgmlType::F32,
    }];
    let mut out = Vec::new();
    assert!(write_gguf(&mut out, &[], &tensors, |_| Ok(vec![0u8; 3])).is_err());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u64).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// Assembles a file from raw header sections, padding the header to the default alignment.
fn raw_file(kv: &[u8], kv_count: u64, tensors: &[u8], tensor_count: u64, data: &[u8]) -> Vec<u8> {
    let mut out = b"GGUF".to_vec();
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&tensor_count.to_le_bytes());
    out.extend_from_slice(&kv_count.to_le_bytes());
    out.extend_from_slice(kv);
    out.extend_from_slice(tensors);
    while !out.len().is_multiple_of(DEFAULT_ALIGNMENT as usize) {
        out.push(0);
    }
    out.extend_from_slice(data);
    out
}

fn tensor_record(name: &str, dims: &[u64], dtype: u32, offset: u64) -> Vec<u8> {
    let mut out = Vec::new();
    put_str(&mut out, name);
    out.extend_from_slice(&(dims.len() as u32).to_le_bytes());
    for d in dims {
        out.extend_from_slice(&d.to_le_bytes());
    }
    out.extend_from_slice(&dtype.to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
    out
}

fn one_tensor_file(name: &str, dims: &[u64], dtype: u32, offset: u64, data: &[u8]) -> Vec<u8> {
    raw_file(&[], 0, &tensor_record(name, dims, dtype, offset), 1, data)
}

fn read(bytes: &[u8]) -> crate::error::Result<Gguf> {
    Gguf::read(Cursor::new(bytes), bytes.len() as u64)
}

/// Array value nested `levels` deep, each level a one-element array; the innermost holds u8s.
fn nested_array(levels: usize) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&0u32.to_le_bytes());
    body.extend_from_slice(&1u64.to_le_bytes());
    body.push(7);
    for _ in 1..levels {
        let mut outer = 9u32.to_le_bytes().to_vec();
        outer.extend_from_slice(&1u64.to_le_bytes());
        outer.extend(body);
        body = outer;
    }
    body
}

#[test]
fn metadata_arrays_nest_at_most_four_deep() {
    for (levels, parses) in [(4, true), (5, false)] {
        let mut kv = Vec::new();
        put_str(&mut kv, "k");
        kv.extend_from_slice(&9u32.to_le_bytes());
        kv.extend(nested_array(levels));
        let bytes = raw_file(&kv, 1, &[], 0, &[]);
        assert_eq!(read(&bytes).is_ok(), parses, "{levels} levels");
    }
}

#[test]
fn every_metadata_type_round_trips_through_the_writer() {
    let metadata = vec![
        ("u8".to_string(), MetaValue::U8(255)),
        ("i8".to_string(), MetaValue::I8(-128)),
        ("u16".to_string(), MetaValue::U16(65535)),
        ("i16".to_string(), MetaValue::I16(-32768)),
        ("u32".to_string(), MetaValue::U32(u32::MAX)),
        ("i32".to_string(), MetaValue::I32(i32::MIN)),
        ("f32".to_string(), MetaValue::F32(-0.5)),
        ("bool".to_string(), MetaValue::Bool(true)),
        ("str".to_string(), MetaValue::Str("ünï 😀".into())),
        ("empty".to_string(), MetaValue::Array(Vec::new())),
        ("u64".to_string(), MetaValue::U64(u64::MAX)),
        ("i64".to_string(), MetaValue::I64(i64::MIN)),
        ("f64".to_string(), MetaValue::F64(1.0e300)),
    ];
    let mut out = Vec::new();
    write_gguf(&mut out, &metadata, &[], |_| Ok(Vec::new())).unwrap();
    let gguf = read(&out).unwrap();
    for (key, value) in &metadata {
        assert_eq!(gguf.meta(key), Some(value), "{key}");
    }
}

#[test]
fn writer_rejects_arrays_with_mixed_element_types() {
    let metadata = vec![(
        "k".to_string(),
        MetaValue::Array(vec![MetaValue::U8(1), MetaValue::I8(2)]),
    )];
    let mut out = Vec::new();
    assert!(write_gguf(&mut out, &metadata, &[], |_| Ok(Vec::new())).is_err());
}

#[test]
fn unknown_metadata_type_is_an_error() {
    let mut kv = Vec::new();
    put_str(&mut kv, "k");
    kv.extend_from_slice(&99u32.to_le_bytes());
    kv.push(0);
    assert!(read(&raw_file(&kv, 1, &[], 0, &[])).is_err());
}

#[test]
fn bool_bytes_other_than_zero_and_one_are_errors() {
    let mut kv = Vec::new();
    put_str(&mut kv, "k");
    kv.extend_from_slice(&7u32.to_le_bytes());
    kv.push(2);
    assert!(read(&raw_file(&kv, 1, &[], 0, &[])).is_err());
}

#[test]
fn non_utf8_keys_are_errors() {
    let mut kv = Vec::new();
    kv.extend_from_slice(&2u64.to_le_bytes());
    kv.extend_from_slice(&[0xff, 0xfe]);
    kv.extend_from_slice(&4u32.to_le_bytes());
    kv.extend_from_slice(&1u32.to_le_bytes());
    assert!(read(&raw_file(&kv, 1, &[], 0, &[])).is_err());
}

#[test]
fn alignment_must_be_a_non_zero_power_of_two() {
    for bad in [0u32, 24] {
        let mut kv = Vec::new();
        put_str(&mut kv, "general.alignment");
        kv.extend_from_slice(&4u32.to_le_bytes());
        kv.extend_from_slice(&bad.to_le_bytes());
        assert!(read(&raw_file(&kv, 1, &[], 0, &[])).is_err(), "{bad}");
    }
}

#[test]
fn tensors_need_between_one_and_eight_dimensions() {
    for dims in [vec![], vec![1u64; 9]] {
        let bytes = one_tensor_file("x", &dims, 0, 0, &[0; 16]);
        assert!(read(&bytes).is_err(), "{} dims", dims.len());
    }
}

#[test]
fn misaligned_tensor_offsets_are_rejected() {
    let bytes = one_tensor_file("x", &[4], 0, 4, &[0; 32]);
    assert!(read(&bytes).is_err());
}

#[test]
fn dimension_products_that_overflow_are_errors_not_wraps() {
    let bytes = one_tensor_file("x", &[1 << 40, 1 << 40], 0, 0, &[]);
    assert!(read(&bytes).is_err());
}

#[test]
fn quantised_tensors_must_fill_whole_blocks() {
    let bytes = one_tensor_file("x", &[33], 8, 0, &[0; 34]);
    assert!(read(&bytes).is_err());
}

#[test]
fn unknown_tensor_types_parse_but_cannot_be_read() {
    let bytes = one_tensor_file("x", &[4], 99, 0, &[]);
    let gguf = read(&bytes).unwrap();
    let info = gguf.tensor("x").unwrap();
    assert_eq!(info.dtype, GgmlType::Other(99));
    assert!(gguf.read_tensor(&mut Cursor::new(&bytes), info).is_err());
}

#[test]
fn a_declared_length_longer_than_the_data_fails_when_reading_the_tensor() {
    let bytes = one_tensor_file("x", &[8], 0, 0, &[0u8; 16]);
    let gguf = Gguf::read(Cursor::new(&bytes), bytes.len() as u64 + 100).unwrap();
    let info = gguf.tensor("x").unwrap();
    assert!(gguf.read_tensor(&mut Cursor::new(&bytes), info).is_err());
}

#[test]
fn byte_lengths_that_overflow_u64_are_errors() {
    let info = TensorInfo {
        name: "x".into(),
        dims: vec![1 << 62],
        dtype: GgmlType::F32,
        offset: 0,
    };
    assert!(info.byte_len().is_err());
    let bytes = one_tensor_file("x", &[1 << 62], 0, 0, &[]);
    assert!(read(&bytes).is_err());
}

#[test]
fn every_supported_tensor_type_has_the_ggml_id_and_block_size() {
    for (id, dtype, elems, bytes) in [
        (0, GgmlType::F32, 1, 4),
        (1, GgmlType::F16, 1, 2),
        (2, GgmlType::Q4_0, 32, 18),
        (3, GgmlType::Q4_1, 32, 20),
        (6, GgmlType::Q5_0, 32, 22),
        (7, GgmlType::Q5_1, 32, 24),
        (8, GgmlType::Q8_0, 32, 34),
        (12, GgmlType::Q4K, 256, 144),
        (13, GgmlType::Q5K, 256, 176),
        (14, GgmlType::Q6K, 256, 210),
        (30, GgmlType::BF16, 1, 2),
    ] {
        assert_eq!(GgmlType::from_id(id), dtype);
        assert_eq!(dtype.id(), id);
        assert_eq!(dtype.block_layout(), Some((elems, bytes)));
    }
    assert_eq!(GgmlType::from_id(4), GgmlType::Other(4));
}
