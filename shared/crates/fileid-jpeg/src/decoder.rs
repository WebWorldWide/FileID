use crate::bits::{BitReader, skip_entropy};
use crate::error::{Error, Result};
use crate::huffman::{LOOK, LOOK_SIZE, Table, extend};
use crate::idct::{self, Quant};
use crate::pipeline::{CompGeometry, Output, Pipeline, Transform};
use crate::{Image, Info, Limits, Orientation, PixelFormat, Scale};

pub(crate) const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54,
    47, 55, 62, 63,
];

#[derive(Clone)]
pub(crate) struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    blocks_w: usize,
    blocks_h: usize,
    nb_w: usize,
    nb_h: usize,
}

pub(crate) struct Frame {
    width: usize,
    height: usize,
    progressive: bool,
    comps: Vec<Comp>,
    mcus_x: usize,
    mcus_y: usize,
}

struct ScanComp {
    idx: usize,
    td: usize,
    ta: usize,
}

struct Scan {
    comps: Vec<ScanComp>,
    ss: usize,
    se: usize,
    ah: u32,
    al: u32,
}

fn be16(d: &[u8], at: usize) -> Result<usize> {
    match d.get(at..at + 2) {
        Some(b) => Ok(usize::from(b[0]) << 8 | usize::from(b[1])),
        None => Err(Error::Truncated),
    }
}

pub(crate) fn parse_frame(seg: &[u8], progressive: bool) -> Result<Frame> {
    if seg.len() < 6 {
        return Err(Error::Malformed("short frame header"));
    }
    if seg[0] != 8 {
        return Err(Error::Unsupported("sample precision other than 8 bits"));
    }
    let height = be16(seg, 1)?;
    let width = be16(seg, 3)?;
    let n = usize::from(seg[5]);
    if width == 0 || height == 0 {
        return Err(Error::Unsupported("zero or deferred image height"));
    }
    if !matches!(n, 1 | 3 | 4) {
        return Err(Error::Unsupported("component count"));
    }
    if seg.len() != 6 + 3 * n {
        return Err(Error::Malformed("frame header length"));
    }
    let mut comps: Vec<Comp> = Vec::with_capacity(n);
    for i in 0..n {
        let b = &seg[6 + 3 * i..9 + 3 * i];
        let (mut h, mut v) = (usize::from(b[1] >> 4), usize::from(b[1] & 15));
        if !(1..=4).contains(&h) || !(1..=4).contains(&v) || b[2] > 3 {
            return Err(Error::Malformed("component sampling or table index"));
        }
        if comps.iter().any(|c| c.id == b[0]) {
            return Err(Error::Malformed("duplicate component id"));
        }
        if n == 1 {
            (h, v) = (1, 1);
        }
        comps.push(Comp {
            id: b[0],
            h,
            v,
            tq: usize::from(b[2]),
            blocks_w: 0,
            blocks_h: 0,
            nb_w: 0,
            nb_h: 0,
        });
    }
    let hmax = comps.iter().map(|c| c.h).max().unwrap();
    let vmax = comps.iter().map(|c| c.v).max().unwrap();
    let mcus_x = width.div_ceil(hmax * 8);
    let mcus_y = height.div_ceil(vmax * 8);
    for c in &mut comps {
        c.blocks_w = mcus_x * c.h;
        c.blocks_h = mcus_y * c.v;
        c.nb_w = (width * c.h).div_ceil(hmax).div_ceil(8);
        c.nb_h = (height * c.v).div_ceil(vmax).div_ceil(8);
    }
    Ok(Frame {
        width,
        height,
        progressive,
        comps,
        mcus_x,
        mcus_y,
    })
}

pub(crate) fn info(data: &[u8]) -> Result<Info> {
    let limits = Limits::default();
    let d = Decoder::new(data, &limits, Scale::Full, Orientation::Upright);
    d.skip_soi()?;
    let mut pos = 2;
    loop {
        let (marker, at) = d.next_marker(pos)?;
        match marker {
            0xC0..=0xC2 => {
                let seg = d.segment(at)?;
                let f = parse_frame(seg, marker == 0xC2)?;
                return Ok(Info {
                    width: f.width as u32,
                    height: f.height as u32,
                    components: f.comps.len() as u8,
                    progressive: f.progressive,
                });
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err(Error::Unsupported("coding process")),
            0xD9 | 0xDA => return Err(Error::Malformed("no frame header")),
            0x01 | 0xD0..=0xD8 => pos = at + 2,
            _ => pos = at + 2 + be16(data, at + 2)?,
        }
    }
}

pub(crate) struct Decoder<'a> {
    data: &'a [u8],
    limits: &'a Limits,
    scale: Scale,
    orientation: Orientation,
    quant: [Option<[u16; 64]>; 4],
    dc: [Option<Box<Table>>; 4],
    ac: [Option<Box<Table>>; 4],
    restart: usize,
    adobe: Option<u8>,
    jfif: bool,
    frame: Option<Frame>,
    coefs: Option<Vec<Vec<i16>>>,
    samples: Option<(&'a [u32], &'a [u32])>,
}

impl<'a> Decoder<'a> {
    pub(crate) fn new(data: &'a [u8], limits: &'a Limits, scale: Scale, orientation: Orientation) -> Self {
        Self {
            data,
            limits,
            scale,
            orientation,
            quant: [None; 4],
            dc: [None, None, None, None],
            ac: [None, None, None, None],
            restart: 0,
            adobe: None,
            jfif: false,
            frame: None,
            coefs: None,
            samples: None,
        }
    }

    /// Keeps only the pixels at columns `xs` of rows `ys` of the turned frame instead of building it.
    pub(crate) fn sampling(mut self, xs: &'a [u32], ys: &'a [u32]) -> Self {
        self.samples = Some((xs, ys));
        self
    }

    fn skip_soi(&self) -> Result<()> {
        if self.data.starts_with(&[0xFF, 0xD8]) {
            Ok(())
        } else {
            Err(Error::Malformed("missing start of image"))
        }
    }

    /// Finds the next marker at or after `from`; returns its code and the offset of its 0xFF.
    fn next_marker(&self, from: usize) -> Result<(u8, usize)> {
        let d = self.data;
        let mut i = from;
        while i + 1 < d.len() {
            if d[i] == 0xFF && d[i + 1] != 0 && d[i + 1] != 0xFF {
                return Ok((d[i + 1], i));
            }
            i += 1;
        }
        Err(Error::Truncated)
    }

    /// The payload of the length-prefixed segment whose marker starts at `at`.
    fn segment(&self, at: usize) -> Result<&'a [u8]> {
        let len = be16(self.data, at + 2)?;
        if len < 2 {
            return Err(Error::Malformed("segment length"));
        }
        self.data.get(at + 4..at + 2 + len).ok_or(Error::Truncated)
    }

    pub(crate) fn decode(&mut self) -> Result<Image> {
        self.skip_soi()?;
        let mut pos = 2;
        loop {
            let (marker, at) = match self.next_marker(pos) {
                Ok(m) => m,
                Err(Error::Truncated) if self.coefs.is_some() => break,
                Err(e) => return Err(e),
            };
            match marker {
                0xC0..=0xC2 => {
                    if self.frame.is_some() {
                        return Err(Error::Malformed("second frame header"));
                    }
                    let frame = parse_frame(self.segment(at)?, marker == 0xC2)?;
                    if (frame.width as u64) * (frame.height as u64) > self.limits.max_pixels {
                        return Err(Error::TooLarge);
                    }
                    self.frame = Some(frame);
                }
                0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err(Error::Unsupported("coding process")),
                0xC4 => self.read_dht(self.segment(at)?)?,
                0xDB => self.read_dqt(self.segment(at)?)?,
                0xDD => {
                    let seg = self.segment(at)?;
                    if seg.len() != 2 {
                        return Err(Error::Malformed("restart interval length"));
                    }
                    self.restart = be16(seg, 0)?;
                }
                0xE0 => {
                    let seg = self.segment(at)?;
                    if seg.starts_with(b"JFIF\0") {
                        self.jfif = true;
                    }
                }
                0xEE => {
                    let seg = self.segment(at)?;
                    if seg.len() >= 12 && seg.starts_with(b"Adobe") {
                        self.adobe = Some(seg[11]);
                    }
                }
                0xDA => {
                    let seg = self.segment(at)?;
                    let scan = self.parse_scan(seg)?;
                    let start = at + 2 + be16(self.data, at + 2)?;
                    let frame = self
                        .frame
                        .as_ref()
                        .ok_or(Error::Malformed("scan before frame header"))?;
                    if !frame.progressive && self.coefs.is_none() && scan.comps.len() == frame.comps.len() {
                        return match self.samples {
                            Some(_) => self.stream_scan::<true>(&scan, start),
                            None => self.stream_scan::<false>(&scan, start),
                        };
                    }
                    pos = self.coefficient_scan(&scan, start)?;
                    continue;
                }
                0xD9 => break,
                0xDC => return Err(Error::Unsupported("deferred height")),
                0xDE | 0xDF => return Err(Error::Unsupported("hierarchical coding")),
                0x01 | 0xD0..=0xD8 => {
                    pos = at + 2;
                    continue;
                }
                _ => {
                    self.segment(at)?;
                }
            }
            pos = at + 2 + be16(self.data, at + 2)?;
        }
        if self.coefs.is_none() {
            return Err(Error::Malformed("no image data"));
        }
        self.finish_coefficients()
    }

    fn read_dqt(&mut self, mut seg: &[u8]) -> Result<()> {
        while !seg.is_empty() {
            let (pq, tq) = (seg[0] >> 4, usize::from(seg[0] & 15));
            if pq > 1 || tq > 3 {
                return Err(Error::Malformed("quantisation table header"));
            }
            let size = if pq == 0 { 64 } else { 128 };
            let body = seg
                .get(1..1 + size)
                .ok_or(Error::Malformed("short quantisation table"))?;
            let mut table = [0u16; 64];
            for (i, &z) in ZIGZAG.iter().enumerate() {
                table[usize::from(z)] = if pq == 0 {
                    u16::from(body[i])
                } else {
                    u16::from(body[2 * i]) << 8 | u16::from(body[2 * i + 1])
                };
            }
            self.quant[tq] = Some(table);
            seg = &seg[1 + size..];
        }
        Ok(())
    }

    fn read_dht(&mut self, mut seg: &[u8]) -> Result<()> {
        while !seg.is_empty() {
            if seg.len() < 17 {
                return Err(Error::Malformed("short Huffman table"));
            }
            let (class, index) = (seg[0] >> 4, usize::from(seg[0] & 15));
            if class > 1 || index > 3 {
                return Err(Error::Malformed("Huffman table header"));
            }
            let counts: [u8; 16] = seg[1..17].try_into().unwrap();
            let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
            let symbols = seg.get(17..17 + total).ok_or(Error::Malformed("short Huffman table"))?;
            let table = Box::new(Table::new(&counts, symbols, class == 1)?);
            if class == 0 {
                self.dc[index] = Some(table)
            } else {
                self.ac[index] = Some(table)
            }
            seg = &seg[17 + total..];
        }
        Ok(())
    }

    fn parse_scan(&self, seg: &[u8]) -> Result<Scan> {
        let frame = self
            .frame
            .as_ref()
            .ok_or(Error::Malformed("scan before frame header"))?;
        let n = usize::from(*seg.first().ok_or(Error::Malformed("short scan header"))?);
        if n == 0 || n > frame.comps.len() || seg.len() != 4 + 2 * n {
            return Err(Error::Malformed("scan header"));
        }
        let mut comps = Vec::with_capacity(n);
        for i in 0..n {
            let (id, t) = (seg[1 + 2 * i], seg[2 + 2 * i]);
            let idx = frame
                .comps
                .iter()
                .position(|c| c.id == id)
                .ok_or(Error::Malformed("scan names unknown component"))?;
            if comps.iter().any(|c: &ScanComp| c.idx == idx) {
                return Err(Error::Malformed("component repeated in scan"));
            }
            let (td, ta) = (usize::from(t >> 4), usize::from(t & 15));
            if td > 3 || ta > 3 {
                return Err(Error::Malformed("scan table index"));
            }
            comps.push(ScanComp { idx, td, ta });
        }
        let (ss, se, a) = (usize::from(seg[1 + 2 * n]), usize::from(seg[2 + 2 * n]), seg[3 + 2 * n]);
        let scan = if frame.progressive {
            Scan {
                comps,
                ss,
                se,
                ah: u32::from(a >> 4),
                al: u32::from(a & 15),
            }
        } else {
            Scan {
                comps,
                ss: 0,
                se: 63,
                ah: 0,
                al: 0,
            }
        };
        if frame.progressive {
            let ok = scan.ss <= scan.se
                && scan.se <= 63
                && scan.al <= 13
                && (scan.ss == 0 && scan.se == 0 || scan.ss > 0 && scan.comps.len() == 1)
                && (scan.ah == 0 || scan.ah == scan.al + 1);
            if !ok {
                return Err(Error::Malformed("progressive scan parameters"));
            }
        }
        Ok(scan)
    }

    fn tables(&self, scan: &Scan) -> Result<Vec<(Option<&Table>, Option<&Table>)>> {
        let need_dc = scan.ss == 0 && scan.ah == 0;
        let need_ac = scan.se > 0;
        scan.comps
            .iter()
            .map(|c| {
                let dc = self.dc[c.td].as_deref();
                let ac = self.ac[c.ta].as_deref();
                if need_dc && dc.is_none() || need_ac && ac.is_none() {
                    return Err(Error::Malformed("scan uses undefined Huffman table"));
                }
                Ok((dc, ac))
            })
            .collect()
    }

    fn transform(&self) -> Result<Transform> {
        let frame = self.frame.as_ref().unwrap();
        let n = frame.comps.len();
        let ids: Vec<u8> = frame.comps.iter().map(|c| c.id).collect();
        let mut chosen = None;
        if n == 1 {
            chosen = Some(Transform::Gray);
        }
        if chosen.is_none() && n == 3 {
            match (ids[0], ids[1], ids[2]) {
                (1, 2, 3) => chosen = Some(Transform::YCbCr),
                (1, 34, 35) | (114, 103, 98) => return Err(Error::Unsupported("big-gamut colour space")),
                (82, 71, 66) => chosen = Some(Transform::Rgb),
                _ if self.jfif => chosen = Some(Transform::YCbCr),
                _ => {}
            }
        }
        if chosen.is_none() {
            match self.adobe {
                Some(0) if n == 3 => chosen = Some(Transform::Rgb),
                Some(0) if n == 4 => chosen = Some(Transform::Cmyk),
                Some(1) => chosen = Some(Transform::YCbCr),
                Some(2) => chosen = Some(Transform::Ycck),
                None if n == 4 => chosen = Some(Transform::Cmyk),
                _ => {}
            }
        }
        let t = chosen.unwrap_or(if n == 4 { Transform::Ycck } else { Transform::YCbCr });
        if t.channels() != n && !(t == Transform::Rgb && n == 3) || n == 3 && t.channels() != 3 {
            return Err(Error::Malformed("colour transform does not match component count"));
        }
        Ok(t)
    }

    fn pipeline(&self) -> Result<Pipeline> {
        let frame = self.frame.as_ref().unwrap();
        let geometry: Vec<CompGeometry> = frame
            .comps
            .iter()
            .map(|c| CompGeometry {
                h: c.h,
                v: c.v,
                blocks_w: c.blocks_w,
            })
            .collect();
        Pipeline::new(
            frame.width,
            frame.height,
            self.scale.size(),
            &geometry,
            self.transform()?,
            frame.mcus_y,
            Output {
                max_bytes: self.limits.max_output_bytes,
                orientation: self.orientation,
                samples: self.samples,
            },
        )
    }

    fn quants(&self) -> Result<Vec<Quant>> {
        let frame = self.frame.as_ref().unwrap();
        frame
            .comps
            .iter()
            .map(|c| {
                self.quant[c.tq]
                    .map(Quant::new)
                    .ok_or(Error::Malformed("scan uses undefined quantisation table"))
            })
            .collect()
    }

    fn image(&self, pipe: Pipeline) -> Image {
        let format = match self.transform().map(Transform::channels) {
            Ok(1) => PixelFormat::Gray8,
            Ok(4) => PixelFormat::Cmyk8,
            _ => PixelFormat::Rgb8,
        };
        let (width, height) = pipe.output_size();
        let (width, height) = (width as u32, height as u32);
        Image {
            width,
            height,
            format,
            pixels: pipe.into_output(),
        }
    }

    /// Generic over sampling, so that the copy that builds frames is compiled as if sampling did not exist.
    fn stream_scan<const SAMPLED: bool>(&mut self, scan: &Scan, start: usize) -> Result<Image> {
        let quants = self.quants()?;
        let tables = self.tables(scan)?;
        let mut pipe = self.pipeline()?;
        let frame = self.frame.as_ref().unwrap();
        let mut br = BitReader::new(self.data, start);
        let args = Stream {
            frame,
            scan,
            tables: &tables,
            quants: &quants,
            restart: self.restart,
        };
        match self.scale {
            _ if SAMPLED => stream_sampled(&args, &mut br, &mut pipe, self.scale)?,
            Scale::Full => stream::<8>(&args, &mut br, &mut pipe)?,
            Scale::Half => stream::<4>(&args, &mut br, &mut pipe)?,
            Scale::Quarter => stream::<2>(&args, &mut br, &mut pipe)?,
            Scale::Eighth => stream::<1>(&args, &mut br, &mut pipe)?,
        }
        Ok(self.image(pipe))
    }

    fn coefficient_scan(&mut self, scan: &Scan, start: usize) -> Result<usize> {
        let dc_only = self.scale == Scale::Eighth;
        let frame = self.frame.as_ref().unwrap();
        if dc_only && frame.progressive && scan.ss > 0 {
            return Ok(skip_entropy(self.data, start));
        }
        if self.coefs.is_none() {
            let per_block = if dc_only { 1 } else { 64 };
            let mut total = 0usize;
            let mut bufs = Vec::with_capacity(frame.comps.len());
            for c in &frame.comps {
                let blocks = c.blocks_w.checked_mul(c.blocks_h).ok_or(Error::TooLarge)?;
                total = total
                    .checked_add(blocks.checked_mul(2 * per_block).ok_or(Error::TooLarge)?)
                    .ok_or(Error::TooLarge)?;
                if total > self.limits.max_coefficient_bytes {
                    return Err(Error::TooLarge);
                }
                bufs.push(vec![0i16; blocks * per_block]);
            }
            self.coefs = Some(bufs);
        }
        let mut bufs = self.coefs.take().unwrap();
        let tables = self.tables(scan)?;
        let frame = self.frame.as_ref().unwrap();
        let mut br = BitReader::new(self.data, start);
        let done = run_coefficient_scan(frame, scan, &tables, self.restart, dc_only, &mut bufs, &mut br);
        let next = br.finish();
        self.coefs = Some(bufs);
        done?;
        Ok(next)
    }

    fn finish_coefficients(&mut self) -> Result<Image> {
        let quants = self.quants()?;
        let mut pipe = self.pipeline()?;
        let frame = self.frame.as_ref().unwrap();
        let bufs = self.coefs.as_ref().unwrap();
        match self.scale {
            Scale::Full => reconstruct::<8>(frame, bufs, &quants, &mut pipe),
            Scale::Half => reconstruct::<4>(frame, bufs, &quants, &mut pipe),
            Scale::Quarter => reconstruct::<2>(frame, bufs, &quants, &mut pipe),
            Scale::Eighth => reconstruct_dc(frame, bufs, &quants, &mut pipe),
        }
        Ok(self.image(pipe))
    }
}

struct Stream<'s> {
    frame: &'s Frame,
    scan: &'s Scan,
    tables: &'s [(Option<&'s Table>, Option<&'s Table>)],
    quants: &'s [Quant],
    restart: usize,
}

#[inline(always)]
fn decode_block<const S: usize>(
    br: &mut BitReader,
    dc: &Table,
    ac: &Table,
    pred: &mut i32,
    c: &mut [i16; 64],
) -> Result<usize> {
    br.refill();
    let s = u32::from(dc.symbol(br)?);
    if s > 15 {
        return Err(Error::Malformed("DC magnitude"));
    }
    let diff = if s == 0 { 0 } else { extend(br.take(s), s) };
    *pred = pred.wrapping_add(diff);
    c[0] = *pred as i16;
    let mut k = 1usize;
    let fast = ac.fast_ac_table();
    while k < 64 {
        br.refill();
        let e = fast[br.peek(LOOK) as usize & (LOOK_SIZE - 1)];
        if e != 0 {
            br.consume(e & 0xFF);
            let run = ((e >> 8) & 0xFF) as usize;
            let v = (e >> 16) as u16 as i16;
            if v == 0 {
                if run == 0 {
                    break;
                }
                k += 16;
                continue;
            }
            k += run;
            if k > 63 {
                return Err(Error::Malformed("coefficient run past block end"));
            }
            if S > 1 {
                c[usize::from(ZIGZAG[k]) & 63] = v;
            }
            k += 1;
        } else {
            let sym = ac.symbol(br)?;
            let (r, s) = (usize::from(sym >> 4), u32::from(sym & 15));
            if s == 0 {
                if r == 15 {
                    k += 16;
                    continue;
                }
                break;
            }
            k += r;
            if k > 63 {
                return Err(Error::Malformed("coefficient run past block end"));
            }
            let v = extend(br.take(s), s);
            if S > 1 {
                c[usize::from(ZIGZAG[k]) & 63] = v as i16;
            }
            k += 1;
        }
    }
    Ok(k)
}

fn stream<const S: usize>(a: &Stream, br: &mut BitReader, pipe: &mut Pipeline) -> Result<()> {
    let frame = a.frame;
    let mut preds = [0i32; 4];
    let mut c = [0i16; 64];
    let total = frame.mcus_x * frame.mcus_y;
    let mut done = 0usize;
    for my in 0..frame.mcus_y {
        for mx in 0..frame.mcus_x {
            if a.restart > 0 && done > 0 && done.is_multiple_of(a.restart) {
                if !br.restart() {
                    return Err(Error::Malformed("missing restart marker"));
                }
                preds = [0; 4];
            }
            done += 1;
            for (si, sc) in a.scan.comps.iter().enumerate() {
                let comp = &frame.comps[sc.idx];
                let (dc, ac) = (a.tables[si].0.unwrap(), a.tables[si].1.unwrap());
                let pc = &mut pipe.comps[sc.idx];
                let stride = pc.stride;
                let q = &a.quants[sc.idx];
                let strip = pc.strip_mut(my);
                for by in 0..comp.v {
                    for bx in 0..comp.h {
                        let k = decode_block::<S>(br, dc, ac, &mut preds[si], &mut c)?;
                        let out = &mut strip[by * S * stride + (mx * comp.h + bx) * S..];
                        if k <= 1 {
                            idct::idct_dc::<S>(c[0], q.q[0], out, stride);
                        } else if S == 8 && k <= 10 {
                            idct::idct8_corner(&c, q, out, stride);
                            c = [0; 64];
                        } else {
                            idct::idct::<S>(&c, q, out, stride);
                            c = [0; 64];
                        }
                    }
                }
            }
        }
        if br.overrun() {
            return Err(Error::Truncated);
        }
        pipe.finish_strip(my);
    }
    debug_assert_eq!(done, total);
    Ok(())
}

/// `stream` for a sampled decode, one copy for every scale: MCU rows no sample reads are entropy-decoded without
/// scattering AC coefficients or zeroing the block buffer.
#[inline(never)]
fn stream_sampled(a: &Stream, br: &mut BitReader, pipe: &mut Pipeline, scale: Scale) -> Result<()> {
    let frame = a.frame;
    let size = scale.size();
    let mut preds = [0i32; 4];
    let mut c = [0i16; 64];
    let mut done = 0usize;
    for my in 0..frame.mcus_y {
        if pipe.skips_strip(my) {
            for _mx in 0..frame.mcus_x {
                if a.restart > 0 && done > 0 && done.is_multiple_of(a.restart) {
                    if !br.restart() {
                        return Err(Error::Malformed("missing restart marker"));
                    }
                    preds = [0; 4];
                }
                done += 1;
                for (si, sc) in a.scan.comps.iter().enumerate() {
                    let comp = &frame.comps[sc.idx];
                    let (dc, ac) = (a.tables[si].0.unwrap(), a.tables[si].1.unwrap());
                    for _ in 0..comp.v * comp.h {
                        decode_block::<1>(br, dc, ac, &mut preds[si], &mut c)?;
                    }
                }
            }
        } else {
            for mx in 0..frame.mcus_x {
                if a.restart > 0 && done > 0 && done.is_multiple_of(a.restart) {
                    if !br.restart() {
                        return Err(Error::Malformed("missing restart marker"));
                    }
                    preds = [0; 4];
                }
                done += 1;
                for (si, sc) in a.scan.comps.iter().enumerate() {
                    let comp = &frame.comps[sc.idx];
                    let (dc, ac) = (a.tables[si].0.unwrap(), a.tables[si].1.unwrap());
                    let pc = &mut pipe.comps[sc.idx];
                    let stride = pc.stride;
                    let q = &a.quants[sc.idx];
                    let strip = pc.strip_mut(my);
                    for by in 0..comp.v {
                        for bx in 0..comp.h {
                            let k = decode_block::<8>(br, dc, ac, &mut preds[si], &mut c)?;
                            let out = &mut strip[by * size * stride + (mx * comp.h + bx) * size..];
                            match (scale, k <= 1) {
                                (Scale::Full, true) => idct::idct_dc::<8>(c[0], q.q[0], out, stride),
                                (Scale::Half, true) => idct::idct_dc::<4>(c[0], q.q[0], out, stride),
                                (Scale::Quarter, true) => idct::idct_dc::<2>(c[0], q.q[0], out, stride),
                                (Scale::Eighth, true) => idct::idct_dc::<1>(c[0], q.q[0], out, stride),
                                (Scale::Full, false) => idct::idct::<8>(&c, q, out, stride),
                                (Scale::Half, false) => idct::idct::<4>(&c, q, out, stride),
                                (Scale::Quarter, false) => idct::idct::<2>(&c, q, out, stride),
                                (Scale::Eighth, false) => idct::idct::<1>(&c, q, out, stride),
                            }
                            if k > 1 {
                                c = [0; 64];
                            }
                        }
                    }
                }
            }
        }
        if br.overrun() {
            return Err(Error::Truncated);
        }
        pipe.finish_sampled_strip(my);
    }
    Ok(())
}

fn run_coefficient_scan(
    frame: &Frame,
    scan: &Scan,
    tables: &[(Option<&Table>, Option<&Table>)],
    restart: usize,
    dc_only: bool,
    bufs: &mut [Vec<i16>],
    br: &mut BitReader,
) -> Result<()> {
    let per_block = if dc_only { 1 } else { 64 };
    let mut scratch = [0i16; 64];
    let interleaved = scan.comps.len() > 1;
    let (mcus_x, mcus_y) = if interleaved {
        (frame.mcus_x, frame.mcus_y)
    } else {
        let c = &frame.comps[scan.comps[0].idx];
        (c.nb_w, c.nb_h)
    };
    let mut preds = [0i32; 4];
    let mut eobrun = 0u32;
    let mut done = 0usize;
    for my in 0..mcus_y {
        for mx in 0..mcus_x {
            if restart > 0 && done > 0 && done.is_multiple_of(restart) {
                if !br.restart() {
                    return Err(Error::Malformed("missing restart marker"));
                }
                preds = [0; 4];
                eobrun = 0;
            }
            done += 1;
            for (si, sc) in scan.comps.iter().enumerate() {
                let comp = &frame.comps[sc.idx];
                let (dc, ac) = tables[si];
                let (bw, bh) = if interleaved { (comp.h, comp.v) } else { (1, 1) };
                for by in 0..bh {
                    for bx in 0..bw {
                        let index = (my * bh + by) * comp.blocks_w + mx * bw + bx;
                        let block = &mut bufs[sc.idx][index * per_block..(index + 1) * per_block];
                        if frame.progressive {
                            progressive_block(br, scan, dc, ac, &mut preds[si], &mut eobrun, block)?;
                        } else if dc_only {
                            decode_block::<1>(br, dc.unwrap(), ac.unwrap(), &mut preds[si], &mut scratch)?;
                            block[0] = scratch[0];
                        } else {
                            let block: &mut [i16; 64] = block.try_into().unwrap();
                            decode_block::<8>(br, dc.unwrap(), ac.unwrap(), &mut preds[si], block)?;
                        }
                    }
                }
            }
        }
        if br.overrun() {
            return Err(Error::Truncated);
        }
    }
    Ok(())
}

fn progressive_block(
    br: &mut BitReader,
    scan: &Scan,
    dc: Option<&Table>,
    ac: Option<&Table>,
    pred: &mut i32,
    eobrun: &mut u32,
    c: &mut [i16],
) -> Result<()> {
    if scan.ss == 0 {
        if scan.ah == 0 {
            br.refill();
            let s = u32::from(dc.unwrap().symbol(br)?);
            if s > 15 {
                return Err(Error::Malformed("DC magnitude"));
            }
            let diff = if s == 0 { 0 } else { extend(br.take(s), s) };
            *pred = pred.wrapping_add(diff);
            c[0] = (*pred << scan.al) as i16;
        } else if br.bit() {
            c[0] |= 1 << scan.al;
        }
        return Ok(());
    }
    let ac = ac.unwrap();
    if scan.ah == 0 {
        if *eobrun > 0 {
            *eobrun -= 1;
            return Ok(());
        }
        let mut k = scan.ss;
        while k <= scan.se {
            br.refill();
            let sym = ac.symbol(br)?;
            let (r, s) = (usize::from(sym >> 4), u32::from(sym & 15));
            if s != 0 {
                k += r;
                if k > scan.se {
                    return Err(Error::Malformed("coefficient run past band end"));
                }
                let v = extend(br.take(s), s);
                c[usize::from(ZIGZAG[k])] = (v << scan.al) as i16;
                k += 1;
            } else if r == 15 {
                k += 16;
            } else {
                *eobrun = (1 << r) - 1;
                if r > 0 {
                    *eobrun += br.take(r as u32);
                }
                break;
            }
        }
        return Ok(());
    }
    let p1: i16 = 1 << scan.al;
    let m1: i16 = -p1;
    let mut k = scan.ss;
    let correct = |br: &mut BitReader, v: &mut i16| {
        if br.bit() && *v & p1 == 0 {
            *v = v.wrapping_add(if *v >= 0 { p1 } else { m1 });
        }
    };
    if *eobrun == 0 {
        while k <= scan.se {
            br.refill();
            let sym = ac.symbol(br)?;
            let (mut r, s) = (i32::from(sym >> 4), sym & 15);
            let mut value = 0i16;
            if s != 0 {
                if s != 1 {
                    return Err(Error::Malformed("refinement magnitude"));
                }
                value = if br.bit() { p1 } else { m1 };
            } else if r != 15 {
                *eobrun = 1 << r;
                if r > 0 {
                    br.refill();
                    *eobrun += br.take(r as u32);
                }
                break;
            }
            while k <= scan.se {
                let v = &mut c[usize::from(ZIGZAG[k])];
                if *v != 0 {
                    correct(br, v);
                } else {
                    r -= 1;
                    if r < 0 {
                        break;
                    }
                }
                k += 1;
            }
            if value != 0 && k <= scan.se {
                c[usize::from(ZIGZAG[k])] = value;
            }
            k += 1;
        }
    }
    if *eobrun > 0 {
        while k <= scan.se {
            let v = &mut c[usize::from(ZIGZAG[k])];
            if *v != 0 {
                correct(br, v);
            }
            k += 1;
        }
        *eobrun -= 1;
    }
    Ok(())
}

fn reconstruct_dc(frame: &Frame, bufs: &[Vec<i16>], quants: &[Quant], pipe: &mut Pipeline) {
    for my in 0..frame.mcus_y {
        if pipe.sampled() && pipe.skips_strip(my) {
            pipe.finish_sampled_strip(my);
            continue;
        }
        for (ci, comp) in frame.comps.iter().enumerate() {
            let pc = &mut pipe.comps[ci];
            let stride = pc.stride;
            let strip = pc.strip_mut(my);
            for by in 0..comp.v {
                let row = (my * comp.v + by) * comp.blocks_w;
                for bx in 0..comp.blocks_w {
                    strip[by * stride + bx] = idct::dc_value_eighth(bufs[ci][row + bx], quants[ci].q[0]);
                }
            }
        }
        if pipe.sampled() {
            pipe.finish_sampled_strip(my);
        } else {
            pipe.finish_strip(my);
        }
    }
}

fn reconstruct<const S: usize>(frame: &Frame, bufs: &[Vec<i16>], quants: &[Quant], pipe: &mut Pipeline) {
    for my in 0..frame.mcus_y {
        if pipe.sampled() && pipe.skips_strip(my) {
            pipe.finish_sampled_strip(my);
            continue;
        }
        for (ci, comp) in frame.comps.iter().enumerate() {
            let pc = &mut pipe.comps[ci];
            let stride = pc.stride;
            let strip = pc.strip_mut(my);
            for by in 0..comp.v {
                for bx in 0..comp.blocks_w {
                    let index = (my * comp.v + by) * comp.blocks_w + bx;
                    let block: &[i16; 64] = bufs[ci][index * 64..index * 64 + 64].try_into().unwrap();
                    let out = &mut strip[by * S * stride + bx * S..];
                    if block[1..].iter().all(|&v| v == 0) {
                        idct::idct_dc::<S>(block[0], quants[ci].q[0], out, stride);
                    } else {
                        idct::idct::<S>(block, &quants[ci], out, stride);
                    }
                }
            }
        }
        if pipe.sampled() {
            pipe.finish_sampled_strip(my);
        } else {
            pipe.finish_strip(my);
        }
    }
}
