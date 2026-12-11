// First PDF page as RGB through Windows.Data.Pdf, the PDF renderer in Windows 10 and later. Deep Analyze hands it to the vision model.

use crate::util::error::{bail, Context, Result};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::HSTRING;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
    ExifOrientationMode,
};
use windows::Storage::StorageFile;
use windows::Storage::Streams::InMemoryRandomAccessStream;

use super::video::ComScope;

/// Renders page 1 of `path` on a white background with its long edge `edge` pixels, keeping the page's aspect ratio.
pub fn render_first_page(path: &Path, edge: u32) -> Result<fileid_image::Image> {
    let _com = ComScope::enter();
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.is_empty() {
        bail!("pdf render: empty path");
    }
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from_wide(&wide))
        .context("StorageFile::GetFileFromPathAsync")?
        .join()
        .context("open the PDF")?;
    let document = PdfDocument::LoadFromFileAsync(&file)
        .context("PdfDocument::LoadFromFileAsync")?
        .join()
        .context("Windows could not read this PDF")?;
    if document.PageCount().context("PageCount")? == 0 {
        bail!("PDF has no pages");
    }
    let page = document.GetPage(0).context("GetPage(0)")?;
    let size = page.Size().context("page size")?;
    let (width, height) = fit(size.Width, size.Height, edge).context("PDF page has no area")?;

    // The destination size is in DIPs, so Windows multiplies it by the display scale (1.8x on a 180% monitor). Ask for
    // the size divided by the scale seen last time, then resample whatever comes back to the exact size.
    let scale = f32::from_bits(DIP_SCALE.load(Ordering::Relaxed));
    let dips = |v: u32| ((v as f32 / scale).round() as u32).max(1);
    let options = PdfPageRenderOptions::new().context("PdfPageRenderOptions")?;
    options.SetDestinationWidth(dips(width))?;
    options.SetDestinationHeight(dips(height))?;
    options.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;
    let stream = InMemoryRandomAccessStream::new().context("InMemoryRandomAccessStream")?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)
        .context("PdfPage::RenderWithOptionsToStreamAsync")?
        .join()
        .context("Windows could not draw the PDF page")?;
    let _ = page.Close();
    stream.Seek(0)?;

    let decoder = BitmapDecoder::CreateWithIdAsync(BitmapDecoder::BmpDecoderId()?, &stream)
        .context("BitmapDecoder::CreateWithIdAsync")?
        .join()
        .context("read the rendered page")?;
    let (pw, ph) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    let bgra = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Ignore,
            &BitmapTransform::new()?,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .context("GetPixelDataTransformedAsync")?
        .join()
        .context("rendered page pixels")?
        .DetachPixelData()
        .context("DetachPixelData")?;
    let pixels = (pw as usize) * (ph as usize);
    if bgra.len() < pixels * 4 {
        bail!("pdf render: short pixel buffer {} < {}", bgra.len(), pixels * 4);
    }
    let mut rgb = Vec::with_capacity(pixels * 3);
    for px in bgra.as_chunks::<4>().0.iter().take(pixels) {
        rgb.extend_from_slice(&[px[2], px[1], px[0]]);
    }
    let image = fileid_image::Image::from_raw(pw, ph, fileid_image::Layout::Rgb, rgb)
        .context("pdf render: pixel buffer mismatch")?;
    let requested = dips(width.max(height));
    let rendered = pw.max(ph);
    if requested > 0 && rendered > 0 {
        let observed = rendered as f32 / requested as f32;
        if observed.is_finite() && (0.25..=8.0).contains(&observed) {
            DIP_SCALE.store(observed.to_bits(), Ordering::Relaxed);
        }
    }
    if (pw, ph) == (width, height) {
        return Ok(image);
    }
    Ok(image.resize(width, height, fileid_image::Filter::Triangle))
}

static DIP_SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000);

fn fit(width: f32, height: f32, edge: u32) -> Option<(u32, u32)> {
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    let scale = edge as f32 / width.max(height);
    let side = |v: f32| ((v * scale).round() as u32).clamp(1, edge);
    Some((side(width), side(height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_page_pdf(media_box: &str, content: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [{media_box}] /Contents 4 0 R /Resources << >> >>"),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes(),
        );
        pdf
    }

    fn scratch(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fileid-pdf-render-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("page.pdf");
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn fit_keeps_the_aspect_ratio_on_the_long_edge() {
        assert_eq!(fit(612.0, 792.0, 1024), Some((791, 1024)));
        assert_eq!(fit(792.0, 612.0, 1024), Some((1024, 791)));
        assert_eq!(fit(1.0, 5000.0, 1024), Some((1, 1024)));
        assert_eq!(fit(0.0, 792.0, 1024), None);
        assert_eq!(fit(f32::NAN, 792.0, 1024), None);
    }

    #[test]
    fn renders_page_one_of_a_generated_pdf() {
        let path = scratch("rect", &one_page_pdf("0 0 612 792", "0 0 0 rg 100 100 200 400 re f"));
        let page = render_first_page(&path, 1024).expect("Windows.Data.Pdf renders the page");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        assert_eq!(page.height(), 1024, "the long edge is the page height");
        assert!((page.width() as i32 - 791).abs() <= 2, "aspect ratio kept: {}", page.width());
        assert!(page.pixel(5, 5).iter().all(|c| *c > 240), "page margin is white: {:?}", page.pixel(5, 5));
        let (x, y) = (page.width() * 200 / 612, page.height() * (792 - 300) / 792);
        assert!(page.pixel(x, y).iter().all(|c| *c < 40), "the filled rectangle is black: {:?}", page.pixel(x, y));
        let dark = page.data().as_chunks::<3>().0.iter().filter(|p| p.iter().all(|c| *c < 40)).count();
        let share = dark as f64 / f64::from(page.width() * page.height());
        assert!((0.10..0.25).contains(&share), "about 16% of the page is the rectangle: {share}");
    }

    #[test]
    fn a_landscape_page_is_drawn_wide() {
        let path = scratch("wide", &one_page_pdf("0 0 792 612", "0 0 1 rg 0 0 396 612 re f"));
        let page = render_first_page(&path, 1024).expect("Windows.Data.Pdf renders the page");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        assert_eq!(page.width(), 1024);
        let left = page.pixel(100, 400);
        let right = page.pixel(900, 400);
        assert!(left[2] > 200 && left[0] < 60, "left half is blue: {left:?}");
        assert!(right.iter().all(|c| *c > 240), "right half is white: {right:?}");
    }

    #[test]
    fn repeated_renders_keep_the_requested_size_on_a_scaled_display() {
        let path = scratch("repeat", &one_page_pdf("0 0 612 792", "0 0 0 rg 100 100 200 400 re f"));
        let sizes: Vec<(u32, u32)> = (0..3)
            .map(|_| render_first_page(&path, 1024).expect("Windows.Data.Pdf renders the page").dimensions())
            .collect();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        assert!(sizes.iter().all(|s| *s == (791, 1024)), "every render is exactly the fitted size: {sizes:?}");
    }

    #[test]
    fn a_file_that_is_not_a_pdf_is_an_error() {
        let path = scratch("junk", b"not a pdf");
        let result = render_first_page(&path, 1024);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        assert!(result.is_err());
        assert!(render_first_page(Path::new(r"C:\does-not-exist-fileid-test.pdf"), 1024).is_err());
    }
}
