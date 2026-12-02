//! Builders for small hand-made PDFs used by tests and the fuzzer.

use std::fmt::Write as _;

#[derive(Default)]
pub struct PdfBuilder {
    objects: Vec<Vec<u8>>,
}

impl PdfBuilder {
    pub fn add(&mut self, body: impl AsRef<[u8]>) -> u32 {
        self.objects.push(body.as_ref().to_vec());
        self.objects.len() as u32
    }

    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    pub fn reserve(&mut self) -> u32 {
        self.add(b"null")
    }

    pub fn set(&mut self, num: u32, body: impl AsRef<[u8]>) {
        self.objects[num as usize - 1] = body.as_ref().to_vec();
    }

    pub fn add_stream(&mut self, dict_entries: &str, data: &[u8]) -> u32 {
        let mut body =
            format!("<< {dict_entries} /Length {} >>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.add(body)
    }

    fn write_objects(&self, out: &mut Vec<u8>) -> Vec<usize> {
        let mut offsets = Vec::new();
        for (i, body) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        offsets
    }

    pub fn classic(&self, root: u32) -> Vec<u8> {
        self.classic_with_trailer(root, "")
    }

    pub fn classic_with_trailer(&self, root: u32, extra: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let offsets = self.write_objects(&mut out);
        let xref_at = out.len();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", self.objects.len() + 1);
        for off in &offsets {
            let _ = writeln!(table, "{off:010} 00000 n ");
        }
        let _ = write!(
            table,
            "trailer\n<< /Size {} /Root {root} 0 R {extra} >>\nstartxref\n{xref_at}\n%%EOF\n",
            self.objects.len() + 1
        );
        out.extend_from_slice(table.as_bytes());
        out
    }

    /// PDF 1.5 layout: the listed non-stream objects go into one object stream, with a cross-reference stream.
    pub fn with_object_stream(&self, root: u32, packed: &[u32]) -> Vec<u8> {
        let packed: Vec<u32> = packed
            .iter()
            .copied()
            .filter(|&n| !self.objects[n as usize - 1].ends_with(b"endstream"))
            .collect();
        let mut out = b"%PDF-1.5\n".to_vec();
        let mut rows: Vec<(u8, u32, u16)> = vec![(0, 0, 0); self.objects.len() + 3];
        for (i, body) in self.objects.iter().enumerate() {
            let num = i as u32 + 1;
            if packed.contains(&num) {
                continue;
            }
            rows[num as usize] = (1, out.len() as u32, 0);
            out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let (mut header, mut bodies) = (String::new(), Vec::new());
        let object_stream = self.objects.len() as u32 + 1;
        for (index, &num) in packed.iter().enumerate() {
            let _ = write!(header, "{num} {} ", bodies.len());
            bodies.extend_from_slice(&self.objects[num as usize - 1]);
            bodies.push(b'\n');
            rows[num as usize] = (2, object_stream, index as u16);
        }
        let mut raw = header.clone().into_bytes();
        raw.extend_from_slice(&bodies);
        let packed_data = zlib_stored(&raw);
        rows[object_stream as usize] = (1, out.len() as u32, 0);
        out.extend_from_slice(
            format!(
                "{object_stream} 0 obj\n<< /Type /ObjStm /N {} /First {} /Filter /FlateDecode /Length {} >>\nstream\n",
                packed.len(),
                header.len(),
                packed_data.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&packed_data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        let xref_num = object_stream + 1;
        let xref_at = out.len();
        rows[xref_num as usize] = (1, xref_at as u32, 0);
        let mut table = Vec::new();
        for &(kind, a, b) in &rows[..=xref_num as usize] {
            table.push(kind);
            table.extend_from_slice(&a.to_be_bytes());
            table.extend_from_slice(&b.to_be_bytes());
        }
        let table = zlib_stored(&table);
        out.extend_from_slice(
            format!(
                "{xref_num} 0 obj\n<< /Type /XRef /Size {} /W [1 4 2] /Root {root} 0 R /Filter /FlateDecode /Length {} >>\nstream\n",
                xref_num + 1,
                table.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&table);
        out.extend_from_slice(
            format!("\nendstream\nendobj\nstartxref\n{xref_at}\n%%EOF\n").as_bytes(),
        );
        out
    }

    pub fn with_xref_stream(&self, root: u32) -> Vec<u8> {
        let mut out = b"%PDF-1.5\n".to_vec();
        let offsets = self.write_objects(&mut out);
        let xref_at = out.len();
        let xref_num = self.objects.len() as u32 + 1;
        let mut rows = vec![0, 0, 0, 0, 0, 0xFF, 0xFF];
        for off in offsets.iter().chain(std::iter::once(&xref_at)) {
            rows.push(1);
            rows.extend_from_slice(&(*off as u32).to_be_bytes());
            rows.extend_from_slice(&[0, 0]);
        }
        let dict = format!(
            "/Type /XRef /Size {} /W [1 4 2] /Root {root} 0 R /Length {}",
            xref_num + 1,
            rows.len()
        );
        out.extend_from_slice(format!("{xref_num} 0 obj\n<< {dict} >>\nstream\n").as_bytes());
        out.extend_from_slice(&rows);
        out.extend_from_slice(
            format!("\nendstream\nendobj\nstartxref\n{xref_at}\n%%EOF\n").as_bytes(),
        );
        out
    }
}

/// Wraps `data` in a zlib container using stored (uncompressed) blocks.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut blocks = data.chunks(65_535).peekable();
    if blocks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(block) = blocks.next() {
        out.push(u8::from(blocks.peek().is_none()));
        out.extend_from_slice(&(block.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        out.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend_from_slice(&(b << 16 | a).to_be_bytes());
    out
}

/// One page per entry; each string is shown as a single Helvetica line.
pub fn text_pdf(pages: &[&str]) -> Vec<u8> {
    let mut b = PdfBuilder::default();
    let catalog = b.reserve();
    let tree = b.reserve();
    let font =
        b.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    let mut kids = String::new();
    for text in pages {
        let escaped = text
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        let content = b.add_stream(
            "",
            format!("BT /F1 12 Tf 72 700 Td ({escaped}) Tj ET").as_bytes(),
        );
        let page = b.add(format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font} 0 R >> >> /Contents {content} 0 R >>"
        ));
        let _ = write!(kids, "{page} 0 R ");
    }
    b.set(
        tree,
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()),
    );
    b.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    b.classic(catalog)
}

fn cff_index(items: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![(items.len() >> 8) as u8, items.len() as u8];
    if items.is_empty() {
        return out;
    }
    out.push(1);
    let mut offset = 1u8;
    out.push(offset);
    for item in items {
        offset += item.len() as u8;
        out.push(offset);
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

fn cff_int(v: i32) -> Vec<u8> {
    let mut out = vec![29];
    out.extend_from_slice(&v.to_be_bytes());
    out
}

/// A minimal CFF font. Glyphs: .notdef, "A" (SID 34), "x1" (custom SID 391). The custom encoding maps code 200 to glyph 1 and 7 to glyph 2.
pub fn cff_font(custom_encoding: bool) -> Vec<u8> {
    let top = |charset: i32, encoding: i32, charstrings: i32| {
        let mut dict = cff_int(charset);
        dict.push(15);
        dict.extend(cff_int(encoding));
        dict.push(16);
        dict.extend(cff_int(charstrings));
        dict.push(17);
        cff_index(&[&dict])
    };
    let mut prefix = vec![1u8, 0, 4, 1];
    prefix.extend(cff_index(&[b"T"]));
    let top_len = top(0, 0, 0).len();
    let strings = cff_index(&[b"x1"]);
    let gsubrs = cff_index(&[]);
    let charset_at = prefix.len() + top_len + strings.len() + gsubrs.len();
    let charset = [0u8, 0, 34, 1, 135];
    let encoding_at = charset_at + charset.len();
    let encoding = [0u8, 2, 200, 7];
    let charstrings_at = encoding_at + if custom_encoding { encoding.len() } else { 0 };
    let mut out = prefix;
    out.extend(top(
        charset_at as i32,
        if custom_encoding {
            encoding_at as i32
        } else {
            0
        },
        charstrings_at as i32,
    ));
    out.extend(strings);
    out.extend(gsubrs);
    out.extend_from_slice(&charset);
    if custom_encoding {
        out.extend_from_slice(&encoding);
    }
    out.extend(cff_index(&[b"\x0e", b"\x0e", b"\x0e"]));
    out
}

pub fn be16(v: u32) -> [u8; 2] {
    (v as u16).to_be_bytes()
}

pub fn truetype_font(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 1, 0, 0];
    out.extend(be16(tables.len() as u32));
    out.extend([0u8; 6]);
    let mut offset = 12 + tables.len() * 16;
    for (tag, body) in tables {
        out.extend_from_slice(*tag);
        out.extend([0u8; 4]);
        out.extend((offset as u32).to_be_bytes());
        out.extend((body.len() as u32).to_be_bytes());
        offset += body.len();
    }
    for (_, body) in tables {
        out.extend_from_slice(body);
    }
    out
}

pub fn format4_subtable(start: u32, end: u32, first_gid: u32) -> Vec<u8> {
    let mut sub = Vec::new();
    for v in [4, 0, 0, 4, 0, 0, 0] {
        sub.extend(be16(v));
    }
    for v in [
        end,
        0xFFFF,
        0,
        start,
        0xFFFF,
        (first_gid + 0x10000 - start) & 0xFFFF,
        1,
        0,
        0,
    ] {
        sub.extend(be16(v));
    }
    sub
}

pub fn cmap_table(platform: u32, encoding: u32, sub: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [0, 1, platform, encoding] {
        out.extend(be16(v));
    }
    out.extend(12u32.to_be_bytes());
    out.extend_from_slice(sub);
    out
}

/// A `post` table (format 2) that names glyph 0 `.notdef` and glyph `n` after `names[n - 1]`.
pub fn post_table(names: &[&str]) -> Vec<u8> {
    let mut out = vec![0, 2, 0, 0];
    out.extend([0u8; 28]);
    out.extend(be16(names.len() as u32 + 1));
    out.extend(be16(0));
    for i in 0..names.len() as u32 {
        out.extend(be16(258 + i));
    }
    for name in names {
        out.push(name.len() as u8);
        out.extend(name.as_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_zlib_round_trips_through_inflate() {
        for len in [0usize, 5, 65_535, 70_000] {
            let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let got = crate::filters::inflate::inflate(&zlib_stored(&data), 1 << 20).unwrap();
            assert!(got.complete);
            assert_eq!(got.data, data);
        }
    }

    #[test]
    fn builder_output_has_the_expected_skeleton() {
        let pdf = text_pdf(&["hi"]);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
    }
}
