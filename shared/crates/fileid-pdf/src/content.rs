//! Content stream interpreter that collects positioned text (ISO 32000-1 sections 8 and 9).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::doc::Document;
use crate::error::{PdfError, Result};
use crate::font::Font;
use crate::lexer::{Token, is_whitespace};
use crate::matrix::{Matrix, page_matrix};
use crate::object::{Dict, Object, Parser, Stream, find};
use crate::pages::Page;
use crate::textstring;

/// A run of text from one show operator, placed in an upright frame where text reads left to right.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub x: f64,
    pub y: f64,
    pub end_x: f64,
    pub size: f64,
    pub direction: u8,
    pub text: String,
}

/// An image XObject drawn by the page, with the matrix that places the unit square on the page.
#[derive(Debug, Clone)]
pub struct ImageDraw {
    pub stream: Stream,
    pub placement: Matrix,
}

#[derive(Debug, Default)]
pub struct PageContent {
    pub chunks: Vec<Chunk>,
    pub images: Vec<ImageDraw>,
    pub glyphs: usize,
    pub unmapped: usize,
}

const MAX_IMAGE_DRAWS: usize = 256;

#[derive(Default)]
pub struct FontCache {
    by_object: HashMap<u32, Rc<Font>>,
}

const MAX_CACHED_FONTS: usize = 128;
const TJ_SPACE_THRESHOLD: f64 = -180.0;
const TJ_BREAK_THRESHOLD: f64 = -1000.0;

#[derive(Clone)]
struct GState {
    ctm: Matrix,
    font: Option<Rc<Font>>,
    size: f64,
    char_space: f64,
    word_space: f64,
    h_scale: f64,
    leading: f64,
    rise: f64,
}

struct Run<'a> {
    doc: &'a Document,
    fonts: &'a mut FontCache,
    out: PageContent,
    ops: usize,
    active_forms: HashSet<u32>,
    capture: Option<Capture>,
}

/// Glyphs inside a marked-content span with /ActualText are replaced by that text, placed where the glyphs were.
struct Capture {
    text: String,
    first: Option<Chunk>,
    end_x: f64,
    unmapped_before: usize,
}

const MAX_ACTUAL_TEXT_CHARS: usize = 1 << 16;
const MAX_MARKED_DEPTH: usize = 256;

pub fn extract(doc: &Document, page: &Page, fonts: &mut FontCache) -> Result<PageContent> {
    let mut run = Run {
        doc,
        fonts,
        out: PageContent::default(),
        ops: 0,
        active_forms: HashSet::new(),
        capture: None,
    };
    let streams = page_content_streams(doc, page)?;
    let base = GState {
        ctm: page_matrix(page.media_box, page.rotate),
        font: None,
        size: 0.0,
        char_space: 0.0,
        word_space: 0.0,
        h_scale: 1.0,
        leading: 0.0,
        rise: 0.0,
    };
    let mut joined = Vec::new();
    for bytes in streams {
        joined.extend_from_slice(&bytes);
        joined.push(b'\n');
    }
    let resources = page.resources(doc);
    let result = run.execute(&joined, &resources, base, 0);
    run.end_capture();
    match result {
        Err(e @ PdfError::LimitExceeded(_)) if run.out.chunks.is_empty() => Err(e),
        _ => Ok(run.out),
    }
}

fn page_content_streams(doc: &Document, page: &Page) -> Result<Vec<Vec<u8>>> {
    let Some(contents) = page.dict(doc).get("Contents").map(|o| doc.resolve(o)) else {
        return Ok(Vec::new());
    };
    let objects: Vec<Object> = match contents {
        Object::Array(items) => items.iter().map(|o| doc.resolve(o)).collect(),
        other => vec![other],
    };
    let mut streams = Vec::new();
    for stream in objects.iter().filter_map(|o| o.as_stream()) {
        match doc.stream_data(stream) {
            Ok(bytes) => streams.push(bytes),
            Err(e @ PdfError::LimitExceeded(_)) => return Err(e),
            Err(_) => {}
        }
    }
    Ok(streams)
}

impl Run<'_> {
    fn execute(&mut self, data: &[u8], resources: &Dict, base: GState, depth: usize) -> Result<()> {
        let mut interp = Interp::new(base);
        let mut parser = Parser::new(data, 0, self.doc.limits().max_object_depth);
        let mut operands: Vec<Object> = Vec::new();
        let mut local_fonts: HashMap<Vec<u8>, Rc<Font>> = HashMap::new();
        loop {
            match parser.lexer().peek() {
                Ok(Token::Eof) => return Ok(()),
                Ok(Token::Keyword(word)) => {
                    parser.lexer().next_token()?;
                    match word {
                        b"true" => operands.push(Object::Bool(true)),
                        b"false" => operands.push(Object::Bool(false)),
                        b"null" => operands.push(Object::Null),
                        b"BI" => skip_inline_image(&mut parser),
                        op => {
                            self.ops += 1;
                            if self.ops > self.doc.limits().max_ops_per_page {
                                return Err(PdfError::LimitExceeded("content operators"));
                            }
                            if self.ops.is_multiple_of(4096) {
                                self.doc.budget().check_time()?;
                            }
                            self.operator(
                                op,
                                &operands,
                                &mut interp,
                                resources,
                                &mut local_fonts,
                                depth,
                            )?;
                            operands.clear();
                        }
                    }
                }
                Ok(_) => match parser.parse_object() {
                    Ok(object) => {
                        operands.push(object);
                        if operands.len() > 4096 {
                            operands.remove(0);
                        }
                    }
                    Err(PdfError::LimitExceeded(what)) => {
                        return Err(PdfError::LimitExceeded(what));
                    }
                    Err(_) => {}
                },
                Err(_) => return Ok(()),
            }
        }
    }

    fn operator(
        &mut self,
        op: &[u8],
        args: &[Object],
        s: &mut Interp,
        resources: &Dict,
        local_fonts: &mut HashMap<Vec<u8>, Rc<Font>>,
        depth: usize,
    ) -> Result<()> {
        let num = |i: usize| args.get(i).and_then(Object::as_f64).unwrap_or(0.0);
        match op {
            b"q" => {
                if s.stack.len() < 256 {
                    s.stack.push(s.gs.clone());
                }
            }
            b"Q" => {
                if let Some(prev) = s.stack.pop() {
                    s.gs = prev;
                }
            }
            b"cm" => {
                let values: Vec<f64> = args.iter().filter_map(Object::as_f64).collect();
                if let Some(m) = Matrix::from_operands(&values) {
                    s.gs.ctm = m.then(s.gs.ctm);
                }
            }
            b"BT" => {
                s.tm = Matrix::IDENTITY;
                s.tlm = Matrix::IDENTITY;
            }
            b"Tf" => {
                if let Some(name) = args.first().and_then(Object::as_name) {
                    s.gs.font = self.find_font(resources, name, local_fonts);
                }
                s.gs.size = num(1);
            }
            b"Tc" => s.gs.char_space = num(0),
            b"Tw" => s.gs.word_space = num(0),
            b"Tz" => s.gs.h_scale = num(0) / 100.0,
            b"TL" => s.gs.leading = num(0),
            b"Ts" => s.gs.rise = num(0),
            b"Td" => s.move_line(num(0), num(1)),
            b"TD" => {
                s.gs.leading = -num(1);
                s.move_line(num(0), num(1));
            }
            b"Tm" => {
                let values: Vec<f64> = args.iter().filter_map(Object::as_f64).collect();
                if let Some(m) = Matrix::from_operands(&values) {
                    s.tm = m;
                    s.tlm = m;
                }
            }
            b"T*" => s.move_line(0.0, -s.gs.leading),
            b"Tj" => {
                if let Some(bytes) = args.first().and_then(Object::as_str) {
                    self.show(s, &[TextPiece::Bytes(bytes)]);
                }
            }
            b"'" | b"\"" => {
                if op == b"\"" {
                    s.gs.word_space = num(0);
                    s.gs.char_space = num(1);
                }
                s.move_line(0.0, -s.gs.leading);
                if let Some(bytes) = args.last().and_then(Object::as_str) {
                    self.show(s, &[TextPiece::Bytes(bytes)]);
                }
            }
            b"TJ" => {
                if let Some(items) = args.first().and_then(Object::as_array) {
                    let pieces: Vec<TextPiece> = items
                        .iter()
                        .filter_map(|o| match o {
                            Object::Str(b) => Some(TextPiece::Bytes(b)),
                            other => other.as_f64().map(TextPiece::Adjust),
                        })
                        .collect();
                    self.show(s, &pieces);
                }
            }
            b"Do" => {
                if let Some(name) = args.first().and_then(Object::as_name) {
                    self.do_form(resources, name, s, depth)?;
                }
            }
            b"BMC" => s.marked.push(false),
            b"BDC" => {
                let captures = self.capture.is_none() && self.begin_capture(args.get(1), resources);
                if s.marked.len() < MAX_MARKED_DEPTH {
                    s.marked.push(captures);
                }
            }
            b"EMC" => {
                if s.marked.pop() == Some(true) {
                    self.end_capture();
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn find_font(
        &mut self,
        resources: &Dict,
        name: &[u8],
        local: &mut HashMap<Vec<u8>, Rc<Font>>,
    ) -> Option<Rc<Font>> {
        if let Some(font) = local.get(name) {
            return Some(font.clone());
        }
        let fonts = self.doc.resolve_dict(resources.get("Font")?)?;
        let entry = fonts.get(std::str::from_utf8(name).ok()?)?;
        let font = match entry {
            Object::Ref(num, _) => match self.fonts.by_object.get(num) {
                Some(hit) => hit.clone(),
                None => {
                    let loaded = Rc::new(Font::load(self.doc, &self.doc.resolve_dict(entry)?));
                    if self.fonts.by_object.len() >= MAX_CACHED_FONTS {
                        self.fonts.by_object.clear();
                    }
                    self.fonts.by_object.insert(*num, loaded.clone());
                    loaded
                }
            },
            direct => Rc::new(Font::load(self.doc, direct.as_dict()?)),
        };
        local.insert(name.to_vec(), font.clone());
        Some(font)
    }

    fn show(&mut self, s: &mut Interp, pieces: &[TextPiece<'_>]) {
        let Some(font) = s.gs.font.clone() else {
            return;
        };
        let (tm, ctm) = (s.tm, s.gs.ctm);
        let gs = &s.gs;
        let size = (gs.size * tm.then(ctm).y_scale()).abs();
        let direction = Matrix([gs.size * gs.h_scale, 0.0, 0.0, gs.size, 0.0, gs.rise])
            .then(tm)
            .then(ctm)
            .direction();
        let place = |advance: f64| {
            let point = Matrix::translate(advance, gs.rise)
                .then(tm)
                .then(ctm)
                .apply(0.0, 0.0);
            to_frame(point, direction)
        };
        let mut advance = 0.0;
        let mut segment_start = 0.0;
        let mut text = String::new();
        for piece in pieces {
            match piece {
                TextPiece::Bytes(bytes) => {
                    let adv = font.decode_into(bytes, &mut text);
                    self.out.glyphs += adv.glyphs;
                    self.out.unmapped += adv.unmapped;
                    advance += (adv.width_milli / 1000.0 * gs.size
                        + adv.glyphs as f64 * gs.char_space
                        + adv.single_byte_spaces as f64 * gs.word_space)
                        * gs.h_scale;
                }
                TextPiece::Adjust(n) => {
                    if *n <= TJ_BREAK_THRESHOLD {
                        self.push_chunk(
                            std::mem::take(&mut text),
                            place(segment_start),
                            place(advance).0,
                            size,
                            direction,
                        );
                        advance -= n / 1000.0 * gs.size * gs.h_scale;
                        segment_start = advance;
                        continue;
                    }
                    if *n <= TJ_SPACE_THRESHOLD && !text.ends_with(' ') && !text.is_empty() {
                        text.push(' ');
                    }
                    advance -= n / 1000.0 * gs.size * gs.h_scale;
                }
            }
        }
        self.push_chunk(
            text,
            place(segment_start),
            place(advance).0,
            size,
            direction,
        );
        s.tm = Matrix::translate(advance, 0.0).then(tm);
    }

    fn push_chunk(
        &mut self,
        text: String,
        start: (f64, f64),
        end_x: f64,
        size: f64,
        direction: u8,
    ) {
        if text.trim().is_empty()
            || !start.0.is_finite()
            || !start.1.is_finite()
            || !end_x.is_finite()
        {
            return;
        }
        let chunk = Chunk {
            x: start.0,
            y: start.1,
            end_x,
            size,
            direction,
            text,
        };
        match &mut self.capture {
            Some(capture) => {
                capture.end_x = capture.end_x.max(end_x);
                capture.first.get_or_insert(chunk);
            }
            None => self.out.chunks.push(chunk),
        }
    }

    fn begin_capture(&mut self, properties: Option<&Object>, resources: &Dict) -> bool {
        let Some(properties) = properties else {
            return false;
        };
        let dict = match properties {
            Object::Name(name) => std::str::from_utf8(name)
                .ok()
                .zip(resources.get("Properties"))
                .and_then(|(name, all)| self.doc.resolve_dict(all)?.get(name).cloned())
                .and_then(|entry| self.doc.resolve_dict(&entry)),
            other => other.as_dict().cloned(),
        };
        let Some(Object::Str(bytes)) = dict.as_ref().and_then(|d| d.get("ActualText")) else {
            return false;
        };
        self.capture = Some(Capture {
            text: textstring::decode(bytes)
                .chars()
                .take(MAX_ACTUAL_TEXT_CHARS)
                .collect(),
            first: None,
            end_x: f64::NEG_INFINITY,
            unmapped_before: self.out.unmapped,
        });
        true
    }

    fn end_capture(&mut self) {
        let Some(capture) = self.capture.take() else {
            return;
        };
        self.out.unmapped = capture.unmapped_before;
        if let Some(first) = capture.first {
            self.push_chunk(
                capture.text,
                (first.x, first.y),
                capture.end_x,
                first.size,
                first.direction,
            );
        }
    }

    fn do_form(&mut self, resources: &Dict, name: &[u8], s: &Interp, depth: usize) -> Result<()> {
        if depth >= self.doc.limits().max_form_depth {
            return Ok(());
        }
        let Some(xobjects) = resources
            .get("XObject")
            .and_then(|o| self.doc.resolve_dict(o))
        else {
            return Ok(());
        };
        let Some(entry) = std::str::from_utf8(name).ok().and_then(|n| xobjects.get(n)) else {
            return Ok(());
        };
        let form_num = entry.as_ref().map(|(n, _)| n);
        if let Some(n) = form_num
            && !self.active_forms.insert(n)
        {
            return Ok(());
        }
        let result = self.run_form(&self.doc.resolve(entry), resources, s, depth);
        if let Some(n) = form_num {
            self.active_forms.remove(&n);
        }
        result
    }

    fn run_form(&mut self, object: &Object, parent: &Dict, s: &Interp, depth: usize) -> Result<()> {
        let Some(stream) = object.as_stream() else {
            return Ok(());
        };
        match stream.dict.name("Subtype") {
            Some(b"Form") => {}
            Some(b"Image") => {
                if self.out.images.len() < MAX_IMAGE_DRAWS {
                    self.out.images.push(ImageDraw {
                        stream: stream.clone(),
                        placement: s.gs.ctm,
                    });
                }
                return Ok(());
            }
            _ => return Ok(()),
        }
        let resources = stream
            .dict
            .get("Resources")
            .and_then(|o| self.doc.resolve_dict(o))
            .unwrap_or_else(|| parent.clone());
        let values: Vec<f64> = stream
            .dict
            .get("Matrix")
            .map(|o| self.doc.resolve(o))
            .and_then(|m| {
                m.as_array()
                    .map(|a| a.iter().filter_map(Object::as_f64).collect())
            })
            .unwrap_or_default();
        let mut base = s.gs.clone();
        if let Some(m) = Matrix::from_operands(&values) {
            base.ctm = m.then(base.ctm);
        }
        let data = self.doc.stream_data(stream)?;
        self.execute(&data, &resources, base, depth + 1)
    }
}

enum TextPiece<'a> {
    Bytes(&'a [u8]),
    Adjust(f64),
}

struct Interp {
    gs: GState,
    stack: Vec<GState>,
    tm: Matrix,
    tlm: Matrix,
    marked: Vec<bool>,
}

impl Interp {
    fn new(gs: GState) -> Self {
        Self {
            gs,
            stack: Vec::new(),
            tm: Matrix::IDENTITY,
            tlm: Matrix::IDENTITY,
            marked: Vec::new(),
        }
    }

    fn move_line(&mut self, tx: f64, ty: f64) {
        self.tlm = Matrix::translate(tx, ty).then(self.tlm);
        self.tm = self.tlm;
    }
}

fn to_frame((x, y): (f64, f64), direction: u8) -> (f64, f64) {
    match direction {
        1 => (y, -x),
        2 => (-x, -y),
        3 => (-y, x),
        _ => (x, y),
    }
}

fn skip_inline_image(parser: &mut Parser<'_>) {
    let lexer = parser.lexer();
    while let Ok(token) = lexer.next_token() {
        match token {
            Token::Keyword(b"ID") => break,
            Token::Eof => return,
            _ => {}
        }
    }
    let data = lexer.data();
    let mut from = (lexer.pos() + 1).min(data.len());
    while let Some(rel) = find(&data[from..], b"EI") {
        let at = from + rel;
        let before_ok = at == 0 || is_whitespace(data[at - 1]);
        let after_ok = data.get(at + 2).is_none_or(|&b| is_whitespace(b));
        if before_ok && after_ok {
            lexer.set_pos(at + 2);
            return;
        }
        from = at + 2;
    }
    lexer.set_pos(data.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::PdfBuilder;
    use std::fmt::Write as _;

    fn chunks_for(content: &str) -> PageContent {
        let mut b = PdfBuilder::default();
        let cat = b.reserve();
        let tree = b.reserve();
        let helv = b
            .add("<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>");
        let form = b.add_stream(
            "/Type /XObject /Subtype /Form /Matrix [1 0 0 1 100 0] /Resources << /Font << /F1 3 0 R >> >>",
            b"BT /F1 10 Tf 0 0 Td (inside) Tj ET",
        );
        let content = b.add_stream("", content.as_bytes());
        let page = b.add(format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {helv} 0 R >> /XObject << /Fm {form} 0 R >> >> /Contents {content} 0 R >>"
        ));
        let mut kids = String::new();
        let _ = write!(kids, "{page} 0 R");
        b.set(tree, format!("<< /Type /Pages /Kids [{kids}] /Count 1 >>"));
        b.set(cat, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
        let doc = Document::open(b.classic(cat)).unwrap();
        let pages = doc.page_list().as_ref().unwrap();
        extract(&doc, &pages[0], &mut FontCache::default()).unwrap()
    }

    #[test]
    fn td_and_tm_position_text() {
        let out = chunks_for("BT /F1 10 Tf 72 700 Td (Hello) Tj 0 -14 Td (World) Tj ET");
        assert_eq!(out.chunks.len(), 2);
        assert_eq!((out.chunks[0].x, out.chunks[0].y), (72.0, 700.0));
        assert_eq!(out.chunks[1].y, 686.0);
        assert_eq!(out.chunks[0].end_x, 72.0 + 5.0 * 6.0);
        let out = chunks_for("BT /F1 10 Tf 2 0 0 2 50 60 Tm (A) Tj ET");
        assert_eq!(
            (out.chunks[0].x, out.chunks[0].y, out.chunks[0].size),
            (50.0, 60.0, 20.0)
        );
    }

    #[test]
    fn tj_kerning_inserts_spaces_only_for_wide_gaps() {
        let out = chunks_for("BT /F1 10 Tf 0 0 Td [(A) -20 (B) -300 (C)] TJ ET");
        assert_eq!(out.chunks[0].text, "AB C");
        let narrow = chunks_for("BT /F1 10 Tf 0 0 Td [(A) 100 (B)] TJ ET");
        assert_eq!(narrow.chunks[0].text, "AB");
        assert!(narrow.chunks[0].end_x < 12.0);
    }

    #[test]
    fn quote_operators_move_down_by_leading() {
        let out = chunks_for("BT /F1 10 Tf 12 TL 10 100 Td (a) Tj (b) ' 1 2 (c) \" ET");
        let ys: Vec<f64> = out.chunks.iter().map(|c| c.y).collect();
        assert_eq!(ys, vec![100.0, 88.0, 76.0]);
    }

    #[test]
    fn character_and_word_spacing_and_scaling() {
        let out = chunks_for("BT /F1 10 Tf 1 Tc 5 Tw 50 Tz 0 0 Td (a b) Tj ET");
        let expected = (3.0 * 6.0 + 3.0 * 1.0 + 5.0) * 0.5;
        assert!((out.chunks[0].end_x - expected).abs() < 1e-9);
    }

    #[test]
    fn graphics_state_stack_restores_the_ctm() {
        let out = chunks_for(
            "q 1 0 0 1 100 0 cm BT /F1 10 Tf 0 0 Td (a) Tj ET Q BT /F1 10 Tf 0 0 Td (b) Tj ET",
        );
        assert_eq!(out.chunks[0].x, 100.0);
        assert_eq!(out.chunks[1].x, 0.0);
    }

    #[test]
    fn form_xobjects_are_followed_with_their_matrix() {
        let out = chunks_for("/Fm Do");
        assert_eq!(out.chunks.len(), 1);
        assert_eq!(out.chunks[0].text, "inside");
        assert_eq!(out.chunks[0].x, 100.0);
    }

    #[test]
    fn inline_images_and_garbage_are_skipped() {
        let out = chunks_for(
            "BI /W 1 /H 1 /BPC 8 /CS /G ID \x00(fake) Tj EI BT /F1 10 Tf (real) Tj ET ] >> << (",
        );
        assert_eq!(out.chunks.len(), 1);
        assert_eq!(out.chunks[0].text, "real");
    }

    #[test]
    fn image_draws_are_recorded_with_their_placement() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [5 0 R] /Count 1 >>");
        let image = b.add_stream("/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", &[7]);
        let content = b.add_stream("", b"q 200 0 0 100 10 20 cm /Im Do Q");
        b.add(format!("<< /Type /Page /Resources << /XObject << /Im {image} 0 R >> >> /Contents {content} 0 R >>"));
        let doc = Document::open(b.classic(cat)).unwrap();
        let pages = doc.page_list().as_ref().unwrap();
        let out = extract(&doc, &pages[0], &mut FontCache::default()).unwrap();
        assert_eq!(out.images.len(), 1);
        assert_eq!(
            out.images[0].placement,
            Matrix([200.0, 0.0, 0.0, 100.0, 10.0, 20.0])
        );
    }

    #[test]
    fn rotated_text_is_moved_into_its_own_frame() {
        let out = chunks_for("BT /F1 10 Tf 0 1 -1 0 100 100 Tm (up) Tj ET");
        assert_eq!(out.chunks[0].direction, 1);
        assert_eq!(out.chunks[0].x, 100.0);
        assert!(out.chunks[0].end_x > 100.0);
    }

    #[test]
    fn large_tj_jumps_start_a_new_chunk() {
        let out = chunks_for("BT /F1 10 Tf 0 0 Td [(left) -30000 (right)] TJ ET");
        assert_eq!(out.chunks.len(), 2);
        assert_eq!(out.chunks[1].text, "right");
        assert!((out.chunks[1].x - (24.0 + 300.0)).abs() < 1e-9);
    }

    #[test]
    fn actual_text_replaces_the_glyphs_it_covers() {
        let out = chunks_for(
            "BT /F1 10 Tf 10 100 Td (before ) Tj ET /Span << /ActualText <FEFF0939> >> BDC BT /F1 10 Tf 100 100 Td (ab) Tj 0 -12 Td (cd) Tj ET EMC BT /F1 10 Tf 300 100 Td (after) Tj ET",
        );
        let texts: Vec<&str> = out.chunks.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["before ", "\u{0939}", "after"]);
        assert_eq!((out.chunks[1].x, out.chunks[1].end_x), (100.0, 112.0));
    }

    #[test]
    fn empty_actual_text_drops_decorative_glyphs() {
        let out = chunks_for(
            "/Artifact << /ActualText () >> BDC BT /F1 10 Tf 0 0 Td (xx) Tj ET EMC BT /F1 10 Tf 0 20 Td (keep) Tj ET",
        );
        assert_eq!(out.chunks.len(), 1);
        assert_eq!(out.chunks[0].text, "keep");
    }

    #[test]
    fn actual_text_only_spans_cover_their_own_marked_content() {
        let out = chunks_for(
            "/P BMC /Span << /ActualText (X) >> BDC BT /F1 10 Tf 0 0 Td (a) Tj ET EMC BT /F1 10 Tf 20 0 Td (b) Tj ET EMC BT /F1 10 Tf 40 0 Td (c) Tj ET",
        );
        let texts: Vec<&str> = out.chunks.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["X", "b", "c"]);
    }

    #[test]
    fn operator_flood_hits_the_limit() {
        let flood = "q ".repeat(3_000_000);
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [4 0 R] /Count 1 >>");
        let c = b.add_stream("", flood.as_bytes());
        b.add(format!("<< /Type /Page /Contents {c} 0 R >>"));
        let doc = Document::open(b.classic(cat)).unwrap();
        let pages = doc.page_list().as_ref().unwrap();
        assert!(extract(&doc, &pages[0], &mut FontCache::default()).is_err());
    }
}
