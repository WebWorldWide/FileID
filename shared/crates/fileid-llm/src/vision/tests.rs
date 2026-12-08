// SPDX-License-Identifier: Apache-2.0
use std::io::Cursor;

use super::synthetic::{self, synthetic_mmproj};
use super::*;
use crate::gguf::Gguf;
use crate::rng::Rng;

fn encoder(threads: usize) -> VisionEncoder {
    let bytes = synthetic_mmproj(3).unwrap();
    let gguf = Gguf::read(bytes.as_slice(), bytes.len() as u64).unwrap();
    VisionEncoder::load(&gguf, &mut Cursor::new(&bytes), threads, None).unwrap()
}

fn picture(width: usize, height: usize, seed: u64) -> RgbImage {
    let mut rng = Rng::new(seed);
    let data = (0..width * height * 3)
        .map(|_| (rng.next_u64() & 0xff) as u8)
        .collect();
    RgbImage::new(width, height, data).unwrap()
}

#[test]
fn the_miniature_projector_reads_back_its_configuration() {
    let bytes = synthetic_mmproj(1).unwrap();
    let gguf = Gguf::read(bytes.as_slice(), bytes.len() as u64).unwrap();
    let config = VisionConfig::from_gguf(&gguf).unwrap();
    assert_eq!(config.hidden, synthetic::HIDDEN);
    assert_eq!(config.head_dim, 16);
    assert_eq!(config.deepstack_layers, [synthetic::DEEPSTACK_LAYER]);
    assert_eq!(config.output_width(), 2 * synthetic::PROJECTION);
}

#[test]
fn qwen3_vl_stretches_to_the_grid_without_a_border() {
    let enc = encoder(1);
    let config = enc.config();
    let white = RgbImage::new(37, 21, vec![255; 37 * 21 * 3]).unwrap();
    let prepared = preprocess(&white, config, ImageLimits::default()).unwrap();
    assert_ne!(
        prepared.width * 21,
        prepared.height * 37,
        "the test needs a size that changes the aspect ratio"
    );
    let plane = prepared.width * prepared.height;
    for (c, values) in prepared.planes.chunks_exact(plane).enumerate() {
        let want = (1.0 - config.mean[c]) / config.std[c];
        assert!(values.iter().all(|v| *v == want), "channel {c}");
    }
}

#[test]
fn an_image_becomes_one_finite_vector_per_merged_token() {
    let enc = encoder(2);
    let prepared = preprocess(&picture(30, 20, 1), enc.config(), ImageLimits::default()).unwrap();
    let edge = 2 * synthetic::PATCH;
    assert_eq!((prepared.width % edge, prepared.height % edge), (0, 0));
    let out = enc.encode(&prepared).unwrap();
    assert_eq!(
        out.tokens(),
        (prepared.width / edge) * (prepared.height / edge)
    );
    assert_eq!(out.deepstack.len(), 1);
    assert_eq!(out.main.len(), out.tokens() * synthetic::PROJECTION);
    assert!(
        out.main
            .iter()
            .chain(&out.deepstack[0])
            .all(|v| v.is_finite())
    );
}

#[test]
fn the_thread_count_does_not_change_the_result() {
    let image = picture(40, 24, 2);
    let a = encoder(1);
    let b = encoder(4);
    let prepared = preprocess(&image, a.config(), ImageLimits::default()).unwrap();
    assert_eq!(
        a.encode(&prepared).unwrap().interleaved(),
        b.encode(&prepared).unwrap().interleaved()
    );
}

#[test]
fn different_pictures_give_different_features() {
    let enc = encoder(2);
    let one =
        enc.encode(&preprocess(&picture(32, 32, 1), enc.config(), ImageLimits::default()).unwrap());
    let two =
        enc.encode(&preprocess(&picture(32, 32, 9), enc.config(), ImageLimits::default()).unwrap());
    assert_ne!(one.unwrap().main, two.unwrap().main);
}

#[test]
fn an_image_that_is_not_a_whole_number_of_tokens_is_refused() {
    let enc = encoder(1);
    let bad = Preprocessed {
        width: 12,
        height: 8,
        planes: vec![0.0; 3 * 12 * 8],
    };
    assert!(enc.encode(&bad).is_err());
}

#[test]
fn a_text_model_file_is_not_accepted_as_a_projector() {
    let bytes = crate::model::synthetic::synthetic_gguf(crate::gguf::GgmlType::F16, 1).unwrap();
    let gguf = Gguf::read(bytes.as_slice(), bytes.len() as u64).unwrap();
    assert!(VisionConfig::from_gguf(&gguf).is_err());
}

#[test]
fn a_head_size_the_attention_tiles_cannot_cover_is_refused_at_load() {
    let bytes = synthetic_mmproj(1).unwrap();
    let mut gguf = Gguf::read(bytes.as_slice(), bytes.len() as u64).unwrap();
    for (key, value) in &mut gguf.metadata {
        if key == "clip.vision.attention.head_count" {
            *value = crate::gguf::MetaValue::U32(8);
        }
    }
    assert!(VisionConfig::from_gguf(&gguf).is_err());
}

#[test]
fn the_simd_kernels_match_the_scalar_reference() {
    let bytes = synthetic_mmproj(4).unwrap();
    let gguf = Gguf::read(bytes.as_slice(), bytes.len() as u64).unwrap();
    let load = |isa| VisionEncoder::load(&gguf, &mut Cursor::new(&bytes), 2, Some(isa)).unwrap();
    let scalar = load(crate::kernel::Isa::Scalar);
    let native = load(crate::kernel::Isa::detect());
    let prepared =
        preprocess(&picture(48, 40, 7), scalar.config(), ImageLimits::default()).unwrap();
    let want = scalar.encode(&prepared).unwrap().interleaved();
    let got = native.encode(&prepared).unwrap().interleaved();
    let norm: f32 = want.iter().map(|v| v * v).sum::<f32>().sqrt();
    let diff: f32 = want
        .iter()
        .zip(&got)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f32>()
        .sqrt();
    assert!(diff / norm < 1e-4, "relative difference {}", diff / norm);
}
