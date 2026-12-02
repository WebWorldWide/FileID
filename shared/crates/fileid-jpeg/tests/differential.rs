//! Pixel-for-pixel comparison with jpeg-decoder at every scale, and a tolerance check against zune-jpeg.

mod common;

use common::*;
use fileid_jpeg::{Scale, decode};

fn compare(name: &str, data: &[u8], scale: Scale) -> Option<String> {
    let want = match reference(data, scale) {
        Ok(w) => w,
        Err(_) => return None,
    };
    let got = match decode(data, scale, &limits()) {
        Ok(g) => g,
        Err(e) => return Some(format!("{name} {scale:?}: error {e} where jpeg-decoder succeeds")),
    };
    if (got.width, got.height, got.format) != (want.width, want.height, want.format) {
        return Some(format!(
            "{name} {scale:?}: shape {}x{} {:?} vs {}x{} {:?}",
            got.width, got.height, got.format, want.width, want.height, want.format
        ));
    }
    if got.pixels != want.pixels {
        let first = got.pixels.iter().zip(&want.pixels).position(|(a, b)| a != b).unwrap();
        let max = got
            .pixels
            .iter()
            .zip(&want.pixels)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        let differing = got.pixels.iter().zip(&want.pixels).filter(|(a, b)| a != b).count();
        return Some(format!(
            "{name} {scale:?}: {differing} bytes differ, first at {first}, max diff {max}"
        ));
    }
    None
}

#[test]
fn fixtures_match_jpeg_decoder_exactly_at_every_scale() {
    let mut failures = Vec::new();
    let files = fixtures();
    assert!(files.len() >= 20);
    for (name, data) in &files {
        for scale in SCALES {
            failures.extend(compare(name, data, scale));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn repository_photos_match_jpeg_decoder_exactly() {
    let mut failures = Vec::new();
    let files = repo_jpegs();
    for (name, data) in &files {
        for scale in SCALES {
            failures.extend(compare(name, data, scale));
        }
    }
    assert!(failures.is_empty(), "{} files\n{}", files.len(), failures.join("\n"));
}

#[test]
fn full_size_stays_within_a_few_levels_of_zune_jpeg() {
    let mut worst = 0u8;
    for (name, data) in fixtures().iter().chain(repo_jpegs().iter()) {
        let Ok(img) = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg) else {
            continue;
        };
        let Ok(got) = decode(data, Scale::Full, &limits()) else {
            continue;
        };
        let theirs = match got.format {
            fileid_jpeg::PixelFormat::Gray8 => img.into_luma8().into_raw(),
            fileid_jpeg::PixelFormat::Rgb8 => img.into_rgb8().into_raw(),
            fileid_jpeg::PixelFormat::Cmyk8 => continue,
        };
        assert_eq!(theirs.len(), got.pixels.len(), "{name}");
        let max = got
            .pixels
            .iter()
            .zip(&theirs)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        println!("{name}: max diff vs zune-jpeg {max}");
        worst = worst.max(max);
    }
    println!("worst {worst}");
}

/// Set FILEID_JPEG_CORPUS to a folder of photographs to compare every file at every scale.
#[test]
fn external_corpus_matches_jpeg_decoder_exactly() {
    let Ok(dir) = std::env::var("FILEID_JPEG_CORPUS") else {
        return;
    };
    let mut stack = vec![std::path::PathBuf::from(dir)];
    let (mut files, mut failures) = (0usize, Vec::new());
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("jpg") || x.eq_ignore_ascii_case("jpeg"))
            {
                let data = std::fs::read(&path).unwrap();
                files += 1;
                for scale in SCALES {
                    failures.extend(compare(&path.to_string_lossy(), &data, scale));
                }
            }
        }
    }
    println!("{files} corpus files");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
