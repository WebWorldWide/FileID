//! The macOS engine decodes HEIC in pooled copies of itself (`--decode-heic`). This runs the real binary.
#![cfg(all(target_os = "macos", not(feature = "apple-adapters"), feature = "ml", feature = "audio"))]

use fileid_engine::shell::heic;
use std::path::{Path, PathBuf};

const ENGINE: &str = env!("CARGO_BIN_EXE_FileIDEngine");

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fileid-heic-worker-{}", fileid_engine::util::uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn heic_from_gradient(dir: &Path, width: u32, height: u32) -> Option<PathBuf> {
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&[(x * 4) as u8, (y * 5) as u8, (x + y) as u8]);
        }
    }
    let png = dir.join("source.png");
    fileid_image::Image::from_raw(width, height, fileid_image::Layout::Rgb, pixels).unwrap().save(&png).unwrap();
    let heic = dir.join("photo.heic");
    let made = std::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "heic"])
        .arg(&png)
        .arg("--out")
        .arg(&heic)
        .output()
        .is_ok_and(|output| output.status.success() && heic.exists());
    made.then_some(heic)
}

#[test]
fn the_worker_returns_the_in_process_frame() {
    let dir = scratch();
    if let Some(heic) = heic_from_gradient(&dir, 64, 48) {
        let expected = heic::decode_in_process(&heic).unwrap();
        assert_eq!((expected.1, expected.2), (64, 48));
        assert_eq!(heic::decode_in_worker(Path::new(ENGINE), &heic).unwrap(), expected);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_worker_refuses_what_it_cannot_decode() {
    let dir = scratch();
    let engine = Path::new(ENGINE);
    assert!(heic::decode_in_worker(engine, &dir.join("missing.heic")).is_err());
    let garbage = dir.join("garbage.heic");
    std::fs::write(&garbage, b"not an image").unwrap();
    assert!(heic::decode_in_worker(engine, &garbage).is_err());
    if let Some(heic) = heic_from_gradient(&dir, 64, 48) {
        let bytes = std::fs::read(&heic).unwrap();
        let cut = dir.join("cut.heic");
        for len in [0, 8, bytes.len() / 2] {
            std::fs::write(&cut, &bytes[..len]).unwrap();
            assert!(heic::decode_in_worker(engine, &cut).is_err(), "cut at {len}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_pooled_worker_serves_good_files_after_a_refused_one() {
    let dir = scratch();
    let engine = Path::new(ENGINE);
    if let Some(heic) = heic_from_gradient(&dir, 64, 48) {
        let expected = heic::decode_in_process(&heic).unwrap();
        let garbage = dir.join("garbage.heic");
        std::fs::write(&garbage, b"not an image").unwrap();
        for _ in 0..3 {
            assert_eq!(heic::decode_in_worker(engine, &heic).unwrap(), expected);
            assert!(heic::decode_in_worker(engine, &garbage).is_err());
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
