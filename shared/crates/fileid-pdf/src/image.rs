//! The dominant image of a page, for scanned documents where the page is one picture.

use crate::content::{self, FontCache, ImageDraw};
use crate::doc::Document;
use crate::error::{PdfError, Result};
use crate::filters::Decoded;
use crate::object::{Dict, Object};

#[derive(Debug, Clone, PartialEq)]
pub enum ImagePixels {
    /// A complete JPEG file, left for the caller's JPEG decoder.
    Jpeg(Vec<u8>),
    /// Interleaved 8-bit RGB, `width * height * 3` bytes.
    Rgb8(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageImage {
    pub width: usize,
    pub height: usize,
    pub pixels: ImagePixels,
    /// Fraction of the page area the image covers when drawn, from 0 to 1 or more.
    pub page_coverage: f64,
}

#[derive(Debug, Clone, PartialEq)]
enum Space {
    Gray,
    Rgb,
    Cmyk,
    Indexed { base: Box<Space>, lookup: Vec<u8> },
}

impl Space {
    fn components(&self) -> usize {
        match self {
            Space::Gray | Space::Indexed { .. } => 1,
            Space::Rgb => 3,
            Space::Cmyk => 4,
        }
    }
}

impl Document {
    /// The image covering the most page area on page `index`, if the page draws any.
    pub fn page_image(&self, index: usize) -> Result<Option<PageImage>> {
        let pages = self.page_list().as_ref().map_err(Clone::clone)?;
        let page = pages
            .get(index)
            .ok_or(PdfError::Malformed("page index out of range"))?;
        let content = content::extract(self, page, &mut FontCache::default())?;
        let page_area = ((page.media_box[2] - page.media_box[0])
            * (page.media_box[3] - page.media_box[1]))
            .abs()
            .max(1.0);
        let area = |draw: &ImageDraw| {
            let [a, b, c, d, ..] = draw.placement.0;
            (a * d - b * c).abs()
        };
        let Some(best) = content
            .images
            .iter()
            .max_by(|x, y| area(x).total_cmp(&area(y)))
        else {
            return Ok(None);
        };
        self.decode_image(best, area(best) / page_area).map(Some)
    }

    fn decode_image(&self, draw: &ImageDraw, page_coverage: f64) -> Result<PageImage> {
        let dict = &draw.stream.dict;
        let width = dimension(self, dict, "Width", "W")?;
        let height = dimension(self, dict, "Height", "H")?;
        if width.saturating_mul(height) > self.limits().max_stream_out / 3 {
            return Err(PdfError::LimitExceeded("image size"));
        }
        let pixels = match self.decode_stream(&draw.stream)? {
            Decoded::Image { filter, bytes } if filter == b"DCTDecode" || filter == b"DCT" => {
                ImagePixels::Jpeg(bytes)
            }
            Decoded::Image { .. } => {
                return Err(PdfError::Unsupported("image codec (JPX, JBIG2 or CCITT)"));
            }
            Decoded::Data(samples) => {
                ImagePixels::Rgb8(to_rgb(self, dict, &samples, width, height)?)
            }
        };
        Ok(PageImage {
            width,
            height,
            pixels,
            page_coverage,
        })
    }
}

fn dimension(doc: &Document, dict: &Dict, long: &str, short: &str) -> Result<usize> {
    let value = dict
        .get(long)
        .or_else(|| dict.get(short))
        .map(|o| doc.resolve(o))
        .and_then(|o| o.as_i64());
    value
        .and_then(|v| usize::try_from(v).ok())
        .filter(|&v| v > 0 && v <= 1 << 20)
        .ok_or(PdfError::Malformed("image size"))
}

fn to_rgb(
    doc: &Document,
    dict: &Dict,
    samples: &[u8],
    width: usize,
    height: usize,
) -> Result<Vec<u8>> {
    let is_mask = dict
        .get("ImageMask")
        .or_else(|| dict.get("IM"))
        .map(|o| doc.resolve(o))
        == Some(Object::Bool(true));
    let space = if is_mask {
        Space::Gray
    } else {
        let object = dict
            .get("ColorSpace")
            .or_else(|| dict.get("CS"))
            .map(|o| doc.resolve(o));
        object
            .and_then(|o| color_space(doc, &o, 0))
            .ok_or(PdfError::Unsupported("image colour space"))?
    };
    let bits = if is_mask {
        1
    } else {
        dict.get("BitsPerComponent")
            .or_else(|| dict.get("BPC"))
            .map(|o| doc.resolve(o))
            .and_then(|o| o.as_i64())
            .unwrap_or(8)
    };
    let bits = usize::try_from(bits)
        .ok()
        .filter(|b| matches!(b, 1 | 2 | 4 | 8 | 16))
        .ok_or(PdfError::Malformed("bits per component"))?;
    let invert = dict
        .get("Decode")
        .or_else(|| dict.get("D"))
        .map(|o| doc.resolve(o))
        .is_some_and(|d| {
            d.as_array().is_some_and(|a| {
                a.first().and_then(Object::as_f64) == Some(1.0)
                    && space.components() == 1
                    && !matches!(space, Space::Indexed { .. })
            })
        });
    let components = space.components();
    let row_bytes = (width * components * bits).div_ceil(8);
    let mut out = Vec::with_capacity(width * height * 3);
    let max_value = (1u32 << bits.min(8)) - 1;
    for y in 0..height {
        let row = samples.get(y * row_bytes..).unwrap_or_default();
        let sample = |index: usize| -> u32 { read_sample(row, index, bits, max_value) };
        for x in 0..width {
            let mut values = [0u32; 4];
            for (c, slot) in values.iter_mut().enumerate().take(components) {
                *slot = sample(x * components + c);
            }
            if invert {
                values[0] = max_value - values[0];
            }
            out.extend_from_slice(&rgb_of(&space, &values, max_value));
        }
    }
    Ok(out)
}

fn read_sample(row: &[u8], index: usize, bits: usize, max_value: u32) -> u32 {
    match bits {
        8 => row.get(index).map_or(max_value, |&b| u32::from(b)),
        16 => row.get(index * 2).map_or(max_value, |&b| u32::from(b)),
        _ => {
            let bit = index * bits;
            let Some(&byte) = row.get(bit / 8) else {
                return max_value;
            };
            let shift = 8 - bits - bit % 8;
            (u32::from(byte) >> shift) & max_value
        }
    }
}

fn rgb_of(space: &Space, v: &[u32; 4], max_value: u32) -> [u8; 3] {
    let scale = |x: u32| (x * 255 / max_value.max(1)) as u8;
    match space {
        Space::Gray => [scale(v[0]); 3],
        Space::Rgb => [scale(v[0]), scale(v[1]), scale(v[2])],
        Space::Cmyk => {
            let k = 255 - u32::from(scale(v[3]));
            let channel = |c: u32| ((255 - u32::from(scale(c))) * k / 255) as u8;
            [channel(v[0]), channel(v[1]), channel(v[2])]
        }
        Space::Indexed { base, lookup } => {
            let n = base.components();
            let at = v[0] as usize * n;
            let mut entry = [0u32; 4];
            for (c, slot) in entry.iter_mut().enumerate().take(n) {
                *slot = lookup.get(at + c).map_or(0, |&b| u32::from(b));
            }
            rgb_of(base, &entry, 255)
        }
    }
}

fn color_space(doc: &Document, object: &Object, depth: usize) -> Option<Space> {
    if depth > 4 {
        return None;
    }
    match object {
        Object::Name(name) => match name.as_slice() {
            b"DeviceGray" | b"G" | b"CalGray" => Some(Space::Gray),
            b"DeviceRGB" | b"RGB" | b"CalRGB" => Some(Space::Rgb),
            b"DeviceCMYK" | b"CMYK" => Some(Space::Cmyk),
            _ => None,
        },
        Object::Array(items) => {
            let head = doc.resolve(items.first()?);
            match head.as_name()? {
                b"ICCBased" => {
                    let profile = doc.resolve(items.get(1)?);
                    match profile.as_dict()?.int("N")? {
                        1 => Some(Space::Gray),
                        3 => Some(Space::Rgb),
                        4 => Some(Space::Cmyk),
                        _ => None,
                    }
                }
                b"Indexed" | b"I" => {
                    let base = color_space(doc, &doc.resolve(items.get(1)?), depth + 1)?;
                    let table = doc.resolve(items.get(3)?);
                    let lookup = match &table {
                        Object::Str(bytes) => bytes.clone(),
                        Object::Stream(stream) => doc.stream_data(stream).ok()?,
                        _ => return None,
                    };
                    Some(Space::Indexed {
                        base: Box::new(base),
                        lookup,
                    })
                }
                b"CalRGB" => Some(Space::Rgb),
                b"CalGray" => Some(Space::Gray),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::PdfBuilder;

    fn image_doc(entries: &str, data: &[u8], placement: &str) -> Document {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [5 0 R] /Count 1 >>");
        let image = b.add_stream(&format!("/Type /XObject /Subtype /Image {entries}"), data);
        let content = b.add_stream("", format!("q {placement} cm /Im Do Q").as_bytes());
        b.add(format!(
            "<< /Type /Page /MediaBox [0 0 100 100] /Resources << /XObject << /Im {image} 0 R >> >> /Contents {content} 0 R >>"
        ));
        Document::open(b.classic(cat)).unwrap()
    }

    #[test]
    fn gray_and_rgb_samples_become_rgb() {
        let doc = image_doc(
            "/Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[0, 255],
            "100 0 0 100 0 0",
        );
        let img = doc.page_image(0).unwrap().unwrap();
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(img.pixels, ImagePixels::Rgb8(vec![0, 0, 0, 255, 255, 255]));
        assert!((img.page_coverage - 1.0).abs() < 1e-9);
        let doc = image_doc(
            "/Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8",
            &[10, 20, 30],
            "50 0 0 50 0 0",
        );
        assert_eq!(
            doc.page_image(0).unwrap().unwrap().pixels,
            ImagePixels::Rgb8(vec![10, 20, 30])
        );
    }

    #[test]
    fn one_bit_images_unpack_rows_on_byte_boundaries() {
        let doc = image_doc(
            "/Width 3 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 1",
            &[0b1010_0000, 0b0100_0000],
            "10 0 0 10 0 0",
        );
        let ImagePixels::Rgb8(px) = doc.page_image(0).unwrap().unwrap().pixels else {
            panic!("expected rgb")
        };
        let gray: Vec<u8> = px.chunks(3).map(|p| p[0]).collect();
        assert_eq!(gray, vec![255, 0, 255, 0, 255, 0]);
    }

    #[test]
    fn indexed_palette_is_looked_up() {
        let doc = image_doc(
            "/Width 2 /Height 1 /ColorSpace [/Indexed /DeviceRGB 1 <FF0000 0000FF>] /BitsPerComponent 8",
            &[1, 0],
            "10 0 0 10 0 0",
        );
        assert_eq!(
            doc.page_image(0).unwrap().unwrap().pixels,
            ImagePixels::Rgb8(vec![0, 0, 255, 255, 0, 0])
        );
    }

    #[test]
    fn cmyk_black_and_white() {
        let doc = image_doc(
            "/Width 2 /Height 1 /ColorSpace /DeviceCMYK /BitsPerComponent 8",
            &[0, 0, 0, 255, 0, 0, 0, 0],
            "10 0 0 10 0 0",
        );
        assert_eq!(
            doc.page_image(0).unwrap().unwrap().pixels,
            ImagePixels::Rgb8(vec![0, 0, 0, 255, 255, 255])
        );
    }

    #[test]
    fn jpeg_bytes_are_passed_through_and_other_codecs_are_unsupported() {
        let doc = image_doc(
            "/Width 4 /Height 4 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            &[0xFF, 0xD8, 0xFF, 0xD9],
            "10 0 0 10 0 0",
        );
        assert_eq!(
            doc.page_image(0).unwrap().unwrap().pixels,
            ImagePixels::Jpeg(vec![0xFF, 0xD8, 0xFF, 0xD9])
        );
        let doc = image_doc(
            "/Width 4 /Height 4 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /CCITTFaxDecode",
            &[0, 0],
            "10 0 0 10 0 0",
        );
        assert!(matches!(doc.page_image(0), Err(PdfError::Unsupported(_))));
    }

    #[test]
    fn short_data_is_padded_and_absurd_sizes_refused() {
        let doc = image_doc(
            "/Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[0],
            "10 0 0 10 0 0",
        );
        let ImagePixels::Rgb8(px) = doc.page_image(0).unwrap().unwrap().pixels else {
            panic!("expected rgb")
        };
        assert_eq!(px.len(), 12);
        let doc = image_doc(
            "/Width 900000 /Height 900000 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[0],
            "10 0 0 10 0 0",
        );
        assert!(doc.page_image(0).is_err());
    }

    #[test]
    fn pages_without_images_return_none() {
        let doc = Document::open(crate::testkit::text_pdf(&["text only"])).unwrap();
        assert_eq!(doc.page_image(0), Ok(None));
    }

    #[test]
    fn mask_images_use_decode_inversion() {
        let doc = image_doc(
            "/Width 2 /Height 1 /ImageMask true /Decode [1 0]",
            &[0b1000_0000],
            "10 0 0 10 0 0",
        );
        let ImagePixels::Rgb8(px) = doc.page_image(0).unwrap().unwrap().pixels else {
            panic!("expected rgb")
        };
        assert_eq!(&px[..], &[0, 0, 0, 255, 255, 255]);
    }
}
