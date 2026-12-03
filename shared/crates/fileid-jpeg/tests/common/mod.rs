#![allow(dead_code)]

use std::path::{Path, PathBuf};

use fileid_jpeg::{Limits, PixelFormat, Scale};

pub const SCALES: [Scale; 4] = [Scale::Eighth, Scale::Quarter, Scale::Half, Scale::Full];

pub fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

pub fn fixtures() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(data_dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "jpg"))
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

/// The repository's own JPEGs (README assets, test corpora), when the crate is inside the checkout.
pub fn repo_jpegs() -> Vec<(String, Vec<u8>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut out = Vec::new();
    let mut stack = vec![root.join("shared/docs/assets"), root.join("shared/test-corpus")];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for e in read.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("jpg") || x.eq_ignore_ascii_case("jpeg"))
            {
                out.push((p.to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

pub struct Reference {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub pixels: Vec<u8>,
}

/// jpeg-decoder's output at exactly `scale`.
pub fn reference(data: &[u8], scale: Scale) -> Result<Reference, jpeg_decoder::Error> {
    let mut d = jpeg_decoder::Decoder::new(std::io::Cursor::new(data));
    d.read_info()?;
    let info = d.info().unwrap();
    let (rw, rh) = (
        scale.output_len(u32::from(info.width)),
        scale.output_len(u32::from(info.height)),
    );
    if Scale::for_request(u32::from(info.width), u32::from(info.height), rw, rh) != scale {
        return Err(jpeg_decoder::Error::Format("scale not reachable by request".into()));
    }
    d.scale(rw as u16, rh as u16)?;
    let pixels = d.decode()?;
    let out = d.info().unwrap();
    let format = match out.pixel_format {
        jpeg_decoder::PixelFormat::L8 => PixelFormat::Gray8,
        jpeg_decoder::PixelFormat::RGB24 => PixelFormat::Rgb8,
        jpeg_decoder::PixelFormat::CMYK32 => PixelFormat::Cmyk8,
        jpeg_decoder::PixelFormat::L16 => panic!("16-bit"),
    };
    Ok(Reference {
        width: u32::from(out.width),
        height: u32::from(out.height),
        format,
        pixels,
    })
}

pub fn limits() -> Limits {
    Limits::default()
}
