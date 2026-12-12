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

/// Six flat 32×16 patches of 16-bit Display P3: the three primaries, which lie outside sRGB, and three colours inside.
const P3_PATCHES: [[u16; 3]; 6] =
    [[65535, 0, 0], [0, 65535, 0], [0, 0, 65535], [32768, 16384, 49152], [60000, 52000, 8000], [1000, 40000, 60000]];

/// A baseline little-endian RGB TIFF with 16 bits a sample, uncompressed, in one strip.
fn tiff16(width: u16, height: u16, pixel: impl Fn(u16, u16) -> [u16; 3]) -> Vec<u8> {
    let mut samples = Vec::new();
    for y in 0..height {
        for x in 0..width {
            samples.extend(pixel(x, y).iter().flat_map(|v| v.to_le_bytes()));
        }
    }
    const SHORT: u16 = 3;
    const LONG: u16 = 4;
    let entries = 10u16;
    let bits_at = 8 + 2 + 12 * u32::from(entries) + 4;
    let strip_at = bits_at + 6;
    let fields: [(u16, u16, u32, u32); 10] = [
        (256, SHORT, 1, width.into()),
        (257, SHORT, 1, height.into()),
        (258, SHORT, 3, bits_at),
        (259, SHORT, 1, 1),
        (262, SHORT, 1, 2),
        (273, LONG, 1, strip_at),
        (277, SHORT, 1, 3),
        (278, SHORT, 1, height.into()),
        (279, LONG, 1, samples.len() as u32),
        (284, SHORT, 1, 1),
    ];
    let mut tiff = b"II*\0".to_vec();
    tiff.extend(8u32.to_le_bytes());
    tiff.extend(entries.to_le_bytes());
    for (tag, kind, count, value) in fields {
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(count.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    }
    tiff.extend(0u32.to_le_bytes());
    tiff.extend([16u16, 16, 16].iter().flat_map(|v| v.to_le_bytes()));
    tiff.extend(samples);
    tiff
}

/// `P3_PATCHES` as a 10-bit Display P3 HEIC, the format of iPhone HDR photos, when `sips` can write one.
fn ten_bit_p3_heic(dir: &Path) -> Option<PathBuf> {
    let tiff = dir.join("source.tiff");
    std::fs::write(&tiff, tiff16(64, 48, |x, y| P3_PATCHES[usize::from(x / 32 + 2 * (y / 16))])).unwrap();
    let heic = dir.join("p3.heic");
    let sips = |args: &[&std::ffi::OsStr]| std::process::Command::new("/usr/bin/sips").args(args).output().ok();
    let made = sips(&[
        "-s".as_ref(),
        "format".as_ref(),
        "heic".as_ref(),
        "--embedProfile".as_ref(),
        "/System/Library/ColorSync/Profiles/Display P3.icc".as_ref(),
        tiff.as_os_str(),
        "--out".as_ref(),
        heic.as_os_str(),
    ])
    .is_some_and(|output| output.status.success() && heic.exists());
    let ten_bit = made
        && sips(&["-g".as_ref(), "bitsPerSample".as_ref(), heic.as_os_str()])
            .is_some_and(|output| String::from_utf8_lossy(&output.stdout).contains("bitsPerSample: 10"));
    ten_bit.then_some(heic)
}

/// A 16-bit Display P3 colour in 8-bit sRGB units, relative colorimetric (clipped), from the two spaces' primaries.
fn p3_to_srgb(p3: [u16; 3]) -> [f64; 3] {
    const P3_TO_SRGB: [[f64; 3]; 3] =
        [[1.224_940_18, -0.224_940_18, 0.0], [-0.042_056_95, 1.042_056_95, 0.0], [-0.019_637_55, -0.078_636_05, 1.098_273_60]];
    let linear = p3.map(|v| {
        let v = f64::from(v) / 65535.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    P3_TO_SRGB.map(|row| {
        let l = (row[0] * linear[0] + row[1] * linear[1] + row[2] * linear[2]).clamp(0.0, 1.0);
        255.0 * if l <= 0.003_130_8 { 12.92 * l } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 }
    })
}

/// `sips -s format bmp` converts an 8-bit Display P3 HEIC to sRGB but writes a 10-bit one's P3 values unconverted,
/// so its BMP is off by up to 69 a channel on iPhone HDR photos. The decode converts both.
#[test]
fn a_ten_bit_display_p3_heic_is_converted_to_srgb() {
    let dir = scratch();
    if let Some(heic) = ten_bit_p3_heic(&dir) {
        let (rgb, width, height) = heic::decode_in_process(&heic).unwrap();
        assert_eq!((width, height), (64, 48));
        assert_eq!(heic::decode_in_worker(Path::new(ENGINE), &heic, false).unwrap(), (rgb.clone(), width, height));
        assert_eq!(heic::decode_in_worker(Path::new(ENGINE), &heic, true).unwrap(), grid_of(&rgb, width, height));
        for (i, patch) in P3_PATCHES.iter().enumerate() {
            let (x, y) = (i as u32 % 2 * 32 + 16, i as u32 / 2 * 16 + 8);
            let at = ((y * width + x) * 3) as usize;
            let expected = p3_to_srgb(*patch);
            for c in 0..3 {
                // HEVC is lossy; the 10-bit samples drift by a level or two.
                assert!((f64::from(rgb[at + c]) - expected[c]).abs() <= 2.0, "patch {i}: {:?} against {expected:?}", &rgb[at..at + 3]);
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_worker_returns_the_in_process_frame() {
    let dir = scratch();
    if let Some(heic) = heic_from_gradient(&dir, 64, 48) {
        let expected = heic::decode_in_process(&heic).unwrap();
        assert_eq!((expected.1, expected.2), (64, 48));
        assert_eq!(heic::decode_in_worker(Path::new(ENGINE), &heic, false).unwrap(), expected);
        let grid = grid_of(&expected.0, expected.1, expected.2);
        assert_eq!(heic::decode_grid_in_process(&heic).unwrap(), grid);
        assert_eq!(heic::decode_in_worker(Path::new(ENGINE), &heic, true).unwrap(), grid);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The frame's pixels at the perceptual hash's samples, with the frame's size: what a grid request returns.
fn grid_of(rgb: &[u8], width: u32, height: u32) -> (Vec<u8>, u32, u32) {
    let column = |dx: usize| (((dx as f32 + 0.5) * (width as f32 / 9.0)) as usize).min(width as usize - 1);
    let row = |dy: usize| (((dy as f32 + 0.5) * (height as f32 / 8.0)) as usize).min(height as usize - 1);
    let samples = (0..8).flat_map(|y| (0..9).flat_map(move |x| rgb[(row(y) * width as usize + column(x)) * 3..][..3].to_vec())).collect();
    (samples, width, height)
}

#[test]
fn the_worker_refuses_what_it_cannot_decode() {
    let dir = scratch();
    let engine = Path::new(ENGINE);
    assert!(heic::decode_in_worker(engine, &dir.join("missing.heic"), false).is_err());
    let garbage = dir.join("garbage.heic");
    std::fs::write(&garbage, b"not an image").unwrap();
    assert!(heic::decode_in_worker(engine, &garbage, false).is_err());
    if let Some(heic) = heic_from_gradient(&dir, 64, 48) {
        let bytes = std::fs::read(&heic).unwrap();
        let cut = dir.join("cut.heic");
        for len in [0, 8, bytes.len() / 2] {
            std::fs::write(&cut, &bytes[..len]).unwrap();
            assert!(heic::decode_in_worker(engine, &cut, false).is_err(), "cut at {len}");
            assert!(heic::decode_in_worker(engine, &cut, true).is_err(), "cut at {len}");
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
        let grid = grid_of(&expected.0, expected.1, expected.2);
        for _ in 0..3 {
            assert_eq!(heic::decode_in_worker(engine, &heic, false).unwrap(), expected);
            assert!(heic::decode_in_worker(engine, &garbage, true).is_err());
            assert_eq!(heic::decode_in_worker(engine, &heic, true).unwrap(), grid);
            assert!(heic::decode_in_worker(engine, &garbage, false).is_err());
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
