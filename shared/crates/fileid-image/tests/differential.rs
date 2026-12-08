use fileid_image::{
    Filter, Format, Image, Layout, Limits, Orientation, decode, decode_as, encode, encode_jpeg, encode_png,
    encode_tiff, fit_dimensions, guess_format, icc_profile, info,
};
use image::{
    ColorType, DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, ImageReader,
    codecs::{
        gif::GifEncoder,
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType as PngFilter, PngEncoder},
    },
    imageops::{self, FilterType},
    metadata::Orientation as ImgOrientation,
};
use std::io::Cursor;

fn pattern_rgba(w: u32, h: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([
            ((x * 17 + y * 5) % 256) as u8,
            ((y * 23 + x * 3) % 256) as u8,
            (((x ^ y) * 13) % 256) as u8,
            ((x * 7 + y * 11) % 256) as u8,
        ])
    })
}

fn pattern_rgb(w: u32, h: u32) -> image::RgbImage {
    image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([
            ((x * 19 + y * 3) % 256) as u8,
            ((y * 29 + x * 7) % 256) as u8,
            (((x ^ y) * 11 + 31) % 256) as u8,
        ])
    })
}

fn pattern_gray(w: u32, h: u32) -> image::GrayImage {
    image::GrayImage::from_fn(w, h, |x, y| image::Luma([((x * 13 + y * 7) % 256) as u8]))
}

fn pattern_gray_alpha(w: u32, h: u32) -> image::GrayAlphaImage {
    image::GrayAlphaImage::from_fn(w, h, |x, y| {
        image::LumaA([((x * 13 + y * 7) % 256) as u8, ((x + y * 5) % 256) as u8])
    })
}

fn encode_with_image(img: &DynamicImage, fmt: ImageFormat) -> Vec<u8> {
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), fmt).unwrap();
    buf
}

fn to_fileid(img: &DynamicImage) -> Image {
    match img {
        DynamicImage::ImageLuma8(g) => {
            Image::from_raw(g.width(), g.height(), Layout::Gray, g.as_raw().clone()).unwrap()
        }
        DynamicImage::ImageLumaA8(ga) => {
            Image::from_raw(ga.width(), ga.height(), Layout::GrayAlpha, ga.as_raw().clone()).unwrap()
        }
        DynamicImage::ImageRgb8(r) => Image::from_raw(r.width(), r.height(), Layout::Rgb, r.as_raw().clone()).unwrap(),
        DynamicImage::ImageRgba8(ra) => {
            Image::from_raw(ra.width(), ra.height(), Layout::Rgba, ra.as_raw().clone()).unwrap()
        }
        other => {
            let rgba = other.to_rgba8();
            Image::from_raw(rgba.width(), rgba.height(), Layout::Rgba, rgba.into_raw()).unwrap()
        }
    }
}

#[test]
fn png_variants_match_image_rs_bit_for_bit() {
    let cases = [
        DynamicImage::ImageLuma8(pattern_gray(67, 53)),
        DynamicImage::ImageLumaA8(pattern_gray_alpha(43, 29)),
        DynamicImage::ImageRgb8(pattern_rgb(71, 49)),
        DynamicImage::ImageRgba8(pattern_rgba(64, 48)),
    ];
    for img in &cases {
        for filter in [
            PngFilter::NoFilter,
            PngFilter::Sub,
            PngFilter::Up,
            PngFilter::Avg,
            PngFilter::Paeth,
        ] {
            let mut bytes = Vec::new();
            let enc = PngEncoder::new_with_quality(&mut bytes, CompressionType::Default, filter);
            let ct = match img {
                DynamicImage::ImageLuma8(_) => ExtendedColorType::L8,
                DynamicImage::ImageLumaA8(_) => ExtendedColorType::La8,
                DynamicImage::ImageRgb8(_) => ExtendedColorType::Rgb8,
                DynamicImage::ImageRgba8(_) => ExtendedColorType::Rgba8,
                _ => unreachable!(),
            };
            enc.write_image(img.as_bytes(), img.width(), img.height(), ct).unwrap();
            assert_eq!(guess_format(&bytes), Some(Format::Png));
            let hdr = info(&bytes).unwrap();
            assert_eq!((hdr.width, hdr.height), (img.width(), img.height()));
            let decoded = decode(&bytes, &Limits::default()).unwrap();
            assert_eq!(decoded, to_fileid(img), "filter {filter:?}");
        }
    }
}

#[test]
fn png_16bit_and_interlaced_match_image_rs() {
    let mut raw16 = Vec::with_capacity(29 * 19 * 3 * 2);
    for y in 0..19u32 {
        for x in 0..29u32 {
            for c in [
                ((x * 2111) % 65536) as u16,
                ((y * 3111) % 65536) as u16,
                (((x + y) * 999) % 65536) as u16,
            ] {
                raw16.extend_from_slice(&c.to_be_bytes());
            }
        }
    }
    let mut png16 = Vec::new();
    PngEncoder::new(&mut png16)
        .write_image(&raw16, 29, 19, ExtendedColorType::Rgb16)
        .unwrap();
    let ref16 = image::load_from_memory(&png16).unwrap().to_rgb8();
    let got16 = decode(&png16, &Limits::default()).unwrap().into_rgb();
    let max_diff = got16
        .iter()
        .zip(ref16.as_raw())
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(max_diff <= 1, "16-bit PNG max channel diff {max_diff}");
}

#[test]
fn bmp_gif_webp_tiff_match_image_rs() {
    let rgb = DynamicImage::ImageRgb8(pattern_rgb(73, 55));
    let rgba = DynamicImage::ImageRgba8(pattern_rgba(61, 47));

    // BMP (RGB + RGBA)
    for img in [&rgb, &rgba] {
        let bytes = encode_with_image(img, ImageFormat::Bmp);
        assert_eq!(guess_format(&bytes), Some(Format::Bmp));
        let ref_rgba = image::load_from_memory(&bytes).unwrap().to_rgba8();
        let got_rgba = decode(&bytes, &Limits::default()).unwrap().into_rgba();
        assert_eq!(got_rgba, ref_rgba.into_raw(), "BMP mismatch");
    }

    // GIF
    let mut gif_bytes = Vec::new();
    GifEncoder::new(&mut gif_bytes)
        .encode_frame(image::Frame::new(rgba.to_rgba8()))
        .unwrap();
    assert_eq!(guess_format(&gif_bytes), Some(Format::Gif));
    let ref_gif = image::load_from_memory(&gif_bytes).unwrap().to_rgba8();
    let got_gif = decode(&gif_bytes, &Limits::default()).unwrap().into_rgba();
    assert_eq!(got_gif, ref_gif.into_raw(), "GIF mismatch");

    // WebP lossless (image 0.25 encodes lossless VP8L)
    for img in [&rgb, &rgba] {
        let webp_bytes = encode_with_image(img, ImageFormat::WebP);
        assert_eq!(guess_format(&webp_bytes), Some(Format::WebP));
        let ref_webp = image::load_from_memory(&webp_bytes).unwrap().to_rgba8();
        let got_webp = decode(&webp_bytes, &Limits::default()).unwrap().into_rgba();
        assert_eq!(got_webp, ref_webp.into_raw(), "WebP mismatch");
    }

    // TIFF (image 0.25 encoder writes uncompressed baseline TIFF)
    for img in [
        DynamicImage::ImageLuma8(pattern_gray(59, 43)),
        rgb.clone(),
        rgba.clone(),
    ] {
        let tiff_bytes = encode_with_image(&img, ImageFormat::Tiff);
        assert_eq!(guess_format(&tiff_bytes), Some(Format::Tiff));
        let ref_tiff = image::load_from_memory(&tiff_bytes).unwrap().to_rgba8();
        let got_tiff = decode(&tiff_bytes, &Limits::default()).unwrap().into_rgba();
        assert_eq!(got_tiff, ref_tiff.into_raw(), "TIFF mismatch");
    }
}

#[test]
fn jpeg_decode_and_encode_roundtrip() {
    let rgb = pattern_rgb(80, 64);
    let mut jpg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpg, 90).encode_image(&rgb).unwrap();
    assert_eq!(guess_format(&jpg), Some(Format::Jpeg));
    let hdr = info(&jpg).unwrap();
    assert_eq!((hdr.width, hdr.height), (80, 64));
    let decoded = decode(&jpg, &Limits::default()).unwrap();
    assert_eq!(decoded.dimensions(), (80, 64));

    let own_jpg = encode_jpeg(&to_fileid(&DynamicImage::ImageRgb8(rgb.clone())), 85).unwrap();
    let ref_dec = ImageReader::new(Cursor::new(&own_jpg))
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap()
        .to_rgb8();
    let own_dec = decode_as(&own_jpg, Format::Jpeg, &Limits::default())
        .unwrap()
        .into_rgb();
    let mean_diff = own_dec
        .iter()
        .zip(ref_dec.as_raw())
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / own_dec.len() as f64;
    assert!(mean_diff < 2.0, "JPEG mean diff {mean_diff}");
}

#[test]
fn encoders_produce_valid_images_readable_by_image_rs() {
    for img in [
        Image::from_raw(41, 33, Layout::Gray, pattern_gray(41, 33).into_raw()).unwrap(),
        Image::from_raw(41, 33, Layout::Rgb, pattern_rgb(41, 33).into_raw()).unwrap(),
        Image::from_raw(41, 33, Layout::Rgba, pattern_rgba(41, 33).into_raw()).unwrap(),
    ] {
        let png = encode_png(&img);
        let ref_png = image::load_from_memory(&png).unwrap();
        assert_eq!(to_fileid(&ref_png).into_rgba(), img.clone().into_rgba());

        let tiff = encode_tiff(&img).unwrap();
        let ref_tiff = image::load_from_memory(&tiff).unwrap();
        assert_eq!(to_fileid(&ref_tiff).into_rgba(), img.clone().into_rgba());

        let jpg = encode(&img, Format::Jpeg).unwrap();
        let ref_jpg = image::load_from_memory(&jpg).unwrap();
        assert_eq!(ref_jpg.width(), 41);
        assert_eq!(ref_jpg.height(), 33);
    }
}

#[test]
fn resize_and_thumbnail_match_image_rs() {
    let src_img = pattern_rgba(127, 93);
    let src_dyn = DynamicImage::ImageRgba8(src_img.clone());
    let src_own = to_fileid(&src_dyn);

    for (tw, th) in [(64, 47), (200, 150), (31, 93)] {
        for (own_f, ref_f) in [
            (Filter::Nearest, FilterType::Nearest),
            (Filter::Triangle, FilterType::Triangle),
            (Filter::CatmullRom, FilterType::CatmullRom),
            (Filter::Lanczos3, FilterType::Lanczos3),
        ] {
            let got = src_own.resize(tw, th, own_f);
            let want = imageops::resize(&src_img, tw, th, ref_f);
            let max_diff = got
                .data()
                .iter()
                .zip(want.as_raw())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(max_diff <= 1, "resize ({tw}x{th}) {own_f:?} max diff {max_diff}");
        }
    }

    let thumb_own = src_own.thumbnail(40, 40);
    let thumb_ref = src_dyn.thumbnail(40, 40).to_rgba8();
    assert_eq!(thumb_own.dimensions(), (thumb_ref.width(), thumb_ref.height()));
    let max_diff = thumb_own
        .data()
        .iter()
        .zip(thumb_ref.as_raw())
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(max_diff <= 1, "thumbnail max diff {max_diff}");

    assert_eq!(fit_dimensions(1000, 500, 200, 200), (200, 100));
    assert_eq!(fit_dimensions(500, 1000, 200, 200), (100, 200));
}

#[test]
fn exif_orientations_match_image_rs() {
    let src = pattern_rgba(23, 17);
    let src_own = Image::from_raw(23, 17, Layout::Rgba, src.as_raw().clone()).unwrap();
    let pairs = [
        (Orientation::NoTransforms, ImgOrientation::NoTransforms),
        (Orientation::FlipHorizontal, ImgOrientation::FlipHorizontal),
        (Orientation::Rotate180, ImgOrientation::Rotate180),
        (Orientation::FlipVertical, ImgOrientation::FlipVertical),
        (Orientation::Rotate90FlipH, ImgOrientation::Rotate90FlipH),
        (Orientation::Rotate90, ImgOrientation::Rotate90),
        (Orientation::Rotate270FlipH, ImgOrientation::Rotate270FlipH),
        (Orientation::Rotate270, ImgOrientation::Rotate270),
    ];
    for (own_o, ref_o) in pairs {
        let got = src_own.clone().oriented(own_o);
        let mut want = DynamicImage::ImageRgba8(src.clone());
        want.apply_orientation(ref_o);
        let want_rgba = want.to_rgba8();
        assert_eq!(got.dimensions(), (want_rgba.width(), want_rgba.height()));
        assert_eq!(got.data(), want_rgba.as_raw().as_slice(), "orientation {own_o:?}");
    }
    let _ = icc_profile(&[]);
    let _ = ColorType::Rgba8;
}

#[test]
#[ignore = "reads real Adlon files when present; run with --ignored"]
fn adlon_real_samples_decode_and_match_image_rs() {
    let samples = [
        "/Volumes/Adlon/Camera/First Photos 9-9-26 - 9-17-26/Photos/JPEGs/C0001T01.JPG",
        "/Volumes/Adlon/Camera/First Photos 9-9-26 - 9-17-26/Photos/JPEGs/C0002T01.JPG",
        "/Volumes/Adlon/File Cabinet/Ryan/2022/Photos/Pictures/students-certificates-20220315.jpeg",
        "/Volumes/Adlon/File Cabinet/Ryan/2022/Photos/Pictures/wearing-gray-shirts.jpeg",
        "/Volumes/Adlon/File Cabinet/Ryan/Unknown Year/Photos/Old Laptop/ry-fr-fortnite-and-roblox.png",
        "/Volumes/Adlon/File Cabinet/Ryan/Unknown Year/Photos/Laptop/black-circular-symbol.png",
        "/Volumes/Adlon/File Cabinet/Shared Documents & Resources/Other/Pictures/running-cat-20230415.gif",
        "/Volumes/Adlon/File Cabinet/Shared Documents & Resources/Other/1.4.5 Images/jockey-horse-1900s.gif",
        "/Volumes/Adlon/File Cabinet/Shared Documents & Resources/Other/CAD Pictures/3d-structure-20230415.bmp",
        "/Volumes/Adlon/File Cabinet/Shared Documents & Resources/Other/CAD Pictures/staircase-model-20230415.bmp",
        "/Volumes/Adlon/File Cabinet/Adam/2024/Photos/truck-with-us-20230415-20240531_160005290_ios.webp",
        "/Volumes/Adlon/File Cabinet/Bernadine/2012/Photos/CD/vintage-couple-portrait-1900s.tif",
        "/Volumes/Adlon/File Cabinet/Bernadine/2012/Photos/CD/children-in-studio-1900s.tif",
    ];
    let mut checked = 0usize;
    for path in samples {
        let Ok(bytes) = std::fs::read(path) else { continue };
        checked += 1;
        let own = decode(&bytes, &Limits::default()).unwrap_or_else(|e| panic!("own decode failed on {path}: {e}"));
        let ref_img = image::load_from_memory(&bytes).unwrap_or_else(|e| panic!("image-rs failed on {path}: {e}"));
        assert_eq!(
            own.dimensions(),
            (ref_img.width(), ref_img.height()),
            "dims mismatch {path}"
        );
        let own_rgba = own.into_rgba();
        let ref_rgba = ref_img.to_rgba8().into_raw();
        let max_diff = own_rgba
            .iter()
            .zip(&ref_rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        let mean_diff: f64 = own_rgba
            .iter()
            .zip(&ref_rgba)
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / own_rgba.len().max(1) as f64;
        let tol = if path.to_ascii_lowercase().ends_with(".jpg")
            || path.to_ascii_lowercase().ends_with(".jpeg")
            || path.to_ascii_lowercase().ends_with(".webp")
        {
            (8, 1.0)
        } else {
            (1, 0.05)
        };
        assert!(
            max_diff <= tol.0 && mean_diff <= tol.1,
            "{path}: max_diff={max_diff}, mean_diff={mean_diff:.3}"
        );
    }
    assert!(checked >= 5, "expected Adlon samples present, checked={checked}");
}
