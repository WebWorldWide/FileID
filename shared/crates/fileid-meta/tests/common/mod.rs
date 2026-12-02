#![allow(dead_code)]

use std::path::{Path, PathBuf};

pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

pub fn mutants_per_run() -> usize {
    std::env::var("FILEID_META_MUTANTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 6_000 } else { 120_000 })
}

pub fn mutate(rng: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut data = base.to_vec();
    for _ in 0..1 + rng.below(4) {
        match rng.below(8) {
            0 if !data.is_empty() => {
                let i = rng.below(data.len());
                data[i] ^= 1 << rng.below(8);
            }
            1 if !data.is_empty() => {
                let i = rng.below(data.len());
                data[i] = rng.next_u64() as u8;
            }
            2 if !data.is_empty() => {
                let keep = rng.below(data.len() + 1);
                data.truncate(keep);
            }
            3 if !data.is_empty() => {
                let i = rng.below(data.len());
                let n = rng.below(16).min(data.len() - i);
                data.drain(i..i + n);
            }
            4 => {
                let i = rng.below(data.len() + 1);
                let n = 1 + rng.below(16);
                let filler: Vec<u8> = (0..n).map(|_| rng.next_u64() as u8).collect();
                data.splice(i..i, filler);
            }
            5 if data.len() >= 4 => {
                let i = rng.below(data.len() - 3);
                let word = [0u32, 1, 0xffff, 0xffff_ffff, 0x8000_0000, data.len() as u32][rng.below(6)];
                let bytes = if rng.chance(50) {
                    word.to_be_bytes()
                } else {
                    word.to_le_bytes()
                };
                data[i..i + 4].copy_from_slice(&bytes);
            }
            6 if data.len() >= 2 => {
                let i = rng.below(data.len() - 1);
                let word = [0u16, 1, 2, 0xffff, 0x8000][rng.below(5)];
                let bytes = if rng.chance(50) {
                    word.to_be_bytes()
                } else {
                    word.to_le_bytes()
                };
                data[i..i + 2].copy_from_slice(&bytes);
            }
            _ if data.len() >= 8 => {
                let a = rng.below(data.len() - 4);
                let b = rng.below(data.len() - 4);
                let chunk: Vec<u8> = data[a..a + 4].to_vec();
                data[b..b + 4].copy_from_slice(&chunk);
            }
            _ => {}
        }
    }
    data
}

const TAG_POOL: &[(u16, bool)] = &[
    (0x010f, false),
    (0x0110, false),
    (0x0112, false),
    (0x0132, false),
    (0x829a, false),
    (0x9003, false),
    (0x9004, false),
    (0x9011, false),
    (0x9012, false),
    (0x9291, false),
    (0x9292, false),
    (0xa001, false),
    (0xa005, false),
    (0x8769, true),
    (0x8825, true),
    (0x0001, false),
    (0x0002, false),
    (0x0003, false),
    (0x0004, false),
    (0x927c, false),
];

pub struct TiffBuilder {
    pub little_endian: bool,
    out: Vec<u8>,
}

impl TiffBuilder {
    fn put16(&mut self, v: u16) {
        let b = if self.little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        self.out.extend_from_slice(&b);
    }

    fn put32(&mut self, v: u32) {
        let b = if self.little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        self.out.extend_from_slice(&b);
    }

    fn patch32(&mut self, at: usize, v: u32) {
        let b = if self.little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        self.out[at..at + 4].copy_from_slice(&b);
    }
}

fn type_len(kind: u16) -> usize {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 1,
    }
}

fn value_bytes(rng: &mut Rng, kind: u16, count: usize, le: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    if kind == 2 {
        for _ in 0..count.saturating_sub(1) {
            let c = match rng.below(12) {
                0 => 0,
                1 => b'"',
                2 => b'\\',
                3 => 0xe9,
                _ => b'A' + rng.below(26) as u8,
            };
            bytes.push(c);
        }
        if count > 0 {
            bytes.push(if rng.chance(90) { 0 } else { b'Z' });
        }
        return bytes;
    }
    for _ in 0..count * type_len(kind) {
        bytes.push(rng.next_u64() as u8);
    }
    if kind == 5 {
        for chunk in bytes.chunks_mut(8) {
            if chunk.len() == 8 && rng.chance(70) {
                let small = (rng.below(90) as u32 + 1).to_be_bytes();
                let small_le = (rng.below(90) as u32 + 1).to_le_bytes();
                chunk[..4].copy_from_slice(if le { &small_le } else { &small });
                let one = if le { 1u32.to_le_bytes() } else { 1u32.to_be_bytes() };
                chunk[4..].copy_from_slice(&one);
            }
        }
    }
    bytes
}

/// A random but mostly well-formed TIFF structure: IFD0 with Exif and GPS child IFDs, an optional IFD1, duplicate
/// tags, every field type, inline and out-of-line values.
pub fn random_tiff(rng: &mut Rng) -> Vec<u8> {
    let le = rng.chance(50);
    let mut b = TiffBuilder {
        little_endian: le,
        out: Vec::new(),
    };
    b.out.extend_from_slice(if le { b"II*\0" } else { b"MM\0*" });
    b.put32(8);
    let ifd_count = if rng.chance(6) {
        1 + rng.below(10)
    } else {
        1 + usize::from(rng.chance(40))
    };
    let mut next_link_patch = None;
    for ifd_index in 0..ifd_count {
        let start = b.out.len();
        if let Some(at) = next_link_patch.take() {
            b.patch32(at, start as u32);
        }
        let entries = rng.below(10);
        let mut plan = Vec::new();
        for _ in 0..entries {
            let (tag, pointer) = TAG_POOL[rng.below(TAG_POOL.len())];
            plan.push((tag, pointer));
        }
        b.put16(plan.len() as u16);
        let table = b.out.len();
        b.out.extend(std::iter::repeat_n(0u8, plan.len() * 12));
        let next_at = b.out.len();
        b.put32(0);
        if ifd_index + 1 < ifd_count {
            next_link_patch = Some(next_at);
        }
        for (i, &(tag, pointer)) in plan.iter().enumerate() {
            let slot = table + i * 12;
            let (kind, count, payload) = if pointer {
                let child_start = b.out.len();
                let children = rng.below(6);
                b.put16(children as u16);
                let child_table = b.out.len();
                b.out.extend(std::iter::repeat_n(0u8, children * 12));
                b.put32(0);
                for c in 0..children {
                    let ctag = TAG_POOL[rng.below(TAG_POOL.len())].0;
                    let kind = 1 + rng.below(13) as u16;
                    let count = match kind {
                        2 => rng.below(24),
                        5 | 10 => 1 + rng.below(4),
                        _ => rng.below(5),
                    };
                    let payload = value_bytes(rng, kind, count, le);
                    let cslot = child_table + c * 12;
                    write_entry(&mut b, cslot, ctag, kind, count as u32, payload);
                }
                (4u16, 1u32, (child_start as u32).to_be_bytes().to_vec())
            } else {
                let kind = if rng.chance(8) {
                    13 + rng.below(3) as u16
                } else {
                    1 + rng.below(12) as u16
                };
                let count = match kind {
                    2 => rng.below(40),
                    5 | 10 => 1 + rng.below(4),
                    _ => rng.below(6),
                };
                (kind, count as u32, value_bytes(rng, kind, count, le))
            };
            if pointer {
                let ptr = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                let mut bytes = Vec::new();
                bytes.extend_from_slice(&if le { ptr.to_le_bytes() } else { ptr.to_be_bytes() });
                write_entry(&mut b, slot, tag, kind, count, bytes);
            } else {
                write_entry(&mut b, slot, tag, kind, count, payload);
            }
        }
    }
    b.out
}

fn write_entry(b: &mut TiffBuilder, slot: usize, tag: u16, kind: u16, count: u32, payload: Vec<u8>) {
    let le = b.little_endian;
    let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    b.out[slot..slot + 2].copy_from_slice(&w16(tag));
    b.out[slot + 2..slot + 4].copy_from_slice(&w16(kind));
    b.out[slot + 4..slot + 8].copy_from_slice(&w32(count));
    if payload.len() <= 4 {
        let mut inline = [0u8; 4];
        inline[..payload.len()].copy_from_slice(&payload);
        b.out[slot + 8..slot + 12].copy_from_slice(&inline);
    } else {
        let at = b.out.len() as u32;
        b.out.extend_from_slice(&payload);
        b.out[slot + 8..slot + 12].copy_from_slice(&w32(at));
    }
}

pub fn wrap_jpeg(rng: &mut Rng, tiff: &[u8]) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    for _ in 0..rng.below(3) {
        out.extend_from_slice(&[0xff, 0xe0, 0x00, 0x04, 0x4a, 0x46]);
    }
    let mut seg = b"Exif\0\0".to_vec();
    seg.extend_from_slice(tiff);
    out.extend_from_slice(&[0xff, 0xe1]);
    out.extend_from_slice(&((seg.len() + 2).min(0xffff) as u16).to_be_bytes());
    out.extend_from_slice(&seg);
    out.extend_from_slice(&[0xff, 0xda, 0x00, 0x02, 0x12, 0x34, 0xff, 0x00, 0xff, 0xd9]);
    out
}

pub fn wrap_png(rng: &mut Rng, tiff: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(b"IHDR");
    out.extend_from_slice(&[0u8; 13]);
    out.extend_from_slice(&[0u8; 4]);
    if rng.chance(50) {
        out.extend_from_slice(&5u32.to_be_bytes());
        out.extend_from_slice(b"tEXt");
        out.extend_from_slice(&[b'a'; 5]);
        out.extend_from_slice(&[0u8; 4]);
    }
    out.extend_from_slice(&(tiff.len() as u32).to_be_bytes());
    out.extend_from_slice(b"eXIf");
    out.extend_from_slice(tiff);
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(b"IEND");
    out.extend_from_slice(&[0u8; 4]);
    out
}

pub fn wrap_webp(rng: &mut Rng, tiff: &[u8]) -> Vec<u8> {
    let mut chunks = Vec::new();
    if rng.chance(60) {
        chunks.extend_from_slice(b"VP8X");
        chunks.extend_from_slice(&10u32.to_le_bytes());
        chunks.extend_from_slice(&[0u8; 10]);
    }
    if rng.chance(40) {
        chunks.extend_from_slice(b"JUNK");
        chunks.extend_from_slice(&3u32.to_le_bytes());
        chunks.extend_from_slice(&[1, 2, 3, 0]);
    }
    chunks.extend_from_slice(b"EXIF");
    chunks.extend_from_slice(&(tiff.len() as u32).to_le_bytes());
    chunks.extend_from_slice(tiff);
    if tiff.len() % 2 == 1 {
        chunks.push(0);
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((chunks.len() + 4) as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&chunks);
    out
}

fn heif_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

pub fn wrap_heif(rng: &mut Rng, tiff: &[u8]) -> Vec<u8> {
    let ftyp = heif_box(b"ftyp", b"heic\0\0\0\0mif1heic");
    let item_id: u16 = 1 + rng.below(40) as u16;
    let mut infe = vec![2, 0, 0, 0];
    infe.extend_from_slice(&item_id.to_be_bytes());
    infe.extend_from_slice(&[0, 0]);
    infe.extend_from_slice(b"Exif");
    infe.push(0);
    let mut iinf = vec![0, 0, 0, 0, 0, 1];
    iinf.extend_from_slice(&heif_box(b"infe", &infe));
    let iinf = heif_box(b"iinf", &iinf);
    let mut exif = 0u32.to_be_bytes().to_vec();
    exif.extend_from_slice(tiff);
    let use_idat = rng.chance(40);
    let iloc = |offset: u32| {
        let mut iloc = if use_idat {
            vec![1, 0, 0, 0, 0x44, 0x00, 0, 1]
        } else {
            vec![0, 0, 0, 0, 0x44, 0x00, 0, 1]
        };
        iloc.extend_from_slice(&item_id.to_be_bytes());
        if use_idat {
            iloc.extend_from_slice(&[0, 1]);
        }
        iloc.extend_from_slice(&[0, 0, 0, 1]);
        iloc.extend_from_slice(&offset.to_be_bytes());
        iloc.extend_from_slice(&(exif.len() as u32).to_be_bytes());
        heif_box(b"iloc", &iloc)
    };
    let idat = if use_idat { heif_box(b"idat", &exif) } else { Vec::new() };
    let meta_len = 8 + 4 + iinf.len() + iloc(0).len() + idat.len();
    let offset = if use_idat {
        0
    } else {
        (ftyp.len() + meta_len + 8) as u32
    };
    let mut meta = vec![0u8; 4];
    meta.extend_from_slice(&iinf);
    meta.extend_from_slice(&iloc(offset));
    meta.extend_from_slice(&idat);
    let mut out = ftyp;
    out.extend_from_slice(&heif_box(b"meta", &meta));
    if !use_idat {
        out.extend_from_slice(&heif_box(b"mdat", &exif));
    }
    out
}

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn walk(dir: &Path, wanted: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk(&path, wanted, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str())
            && wanted.iter().any(|w| ext.eq_ignore_ascii_case(w))
        {
            out.push(path);
        }
    }
}

/// Real files: the repository's test corpora and README assets, the sample images shipped inside the vendored
/// dependencies, and any paths listed (one per line) in the file named by `FILEID_META_CORPUS_LIST`.
pub fn corpus(wanted: &[&str]) -> Vec<PathBuf> {
    let root = repo_root();
    let mut files = Vec::new();
    for dir in [
        "shared/test-corpus",
        "shared/docs/assets",
        "website/assets",
        "platforms/windows/src",
        "platforms/windows/installer",
    ] {
        walk(&root.join(dir), wanted, &mut files);
    }
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cargo")));
    if let Some(home) = cargo_home {
        walk(&home.join("registry/src"), wanted, &mut files);
    }
    if let Some(list) = std::env::var_os("FILEID_META_CORPUS_LIST")
        && let Ok(text) = std::fs::read_to_string(list)
    {
        for line in text.lines().filter(|l| !l.is_empty()) {
            let path = PathBuf::from(line);
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| wanted.iter().any(|w| e.eq_ignore_ascii_case(w)))
            {
                files.push(path);
            }
        }
    }
    files
}

const ELEMENTS: &[&str] = &[
    "w:p",
    "w:r",
    "w:t",
    "a:t",
    "t",
    "si",
    "p",
    "h",
    "text:span",
    "br",
    "tab",
    "text:line-break",
    "x:y",
    "b",
    "root",
    "w:document",
    "a:p",
    "è",
    "",
    "T",
];

fn element(rng: &mut Rng) -> String {
    ELEMENTS[rng.below(ELEMENTS.len())].to_string()
}

fn attributes(rng: &mut Rng) -> String {
    let mut out = String::new();
    for _ in 0..rng.below(3) {
        out.push_str(match rng.below(9) {
            0 => " a=\"v\"",
            1 => " b='w'",
            2 => " c=\"x>y\"",
            3 => " d='p\"q>'",
            4 => " e",
            5 => "\tf = \"g\"\n",
            6 => " xml:space=\"preserve\"",
            7 => " h=\"1 < 2 & 3\"",
            _ => " i=\"\"",
        });
    }
    out
}

const WORDS: &[&str] = &[
    "hello",
    " world ",
    "naïve",
    "日本語",
    "a\u{a0}b",
    "\r\n",
    "tab\there",
    "emoji 😀",
    "x",
    "  ",
];

fn entity(rng: &mut Rng) -> &'static str {
    const ENTITIES: &[&str] = &[
        "&amp;",
        "&lt;",
        "&gt;",
        "&quot;",
        "&apos;",
        "&#65;",
        "&#x41;",
        "&#X41;",
        "&#0;",
        "&#xD800;",
        "&#x110000;",
        "&#-1;",
        "&#+65;",
        "&#;",
        "&#x;",
        "&foo;",
        "&;",
        "&amp",
        "&",
        "&nbsp;",
        "&#x1F600;",
        "&#4294967296;",
        "&Amp;",
    ];
    ENTITIES[rng.below(ENTITIES.len())]
}

fn construct(rng: &mut Rng) -> &'static str {
    const CONSTRUCTS: &[&str] = &[
        "<!-- a comment -->",
        "<!---->",
        "<!-->",
        "<!--->",
        "<!-- a -- b -->",
        "<![CDATA[ raw <b> & text ]]>",
        "<![CDATA[]]>",
        "<![CDATA]]>",
        "<![CDATA[ unclosed",
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
        "<?pi data?>",
        "<?>",
        "<??>",
        "<?x>",
        "<!DOCTYPE html>",
        "<!DOCTYPE>",
        "<!doctype a SYSTEM \"b>c\">",
        "<!DOCTYPE a [<!ENTITY x \"y>z\"><!-- c > --><?pi > ?><!ELEMENT a (b)>]>",
        "<!DOCTYPE a [<!ATTLIST a b CDATA 'x>y'>]>",
        "<!DOCTYPE a [<!NOTATION n SYSTEM 'u'><!FOO bar>]>",
        "<!DOCTYPE a [ unclosed",
        "<!X>",
        "<!",
        "<",
        "&",
        ">",
        "]]>",
        "<a",
        "<a b=\"unclosed>",
    ];
    CONSTRUCTS[rng.below(CONSTRUCTS.len())]
}

/// Random markup built from the constructs office documents use plus many that break the rules.
pub fn random_xml(rng: &mut Rng) -> String {
    let mut out = String::new();
    if rng.chance(8) {
        out.push('\u{feff}');
    }
    let mut open: Vec<String> = Vec::new();
    for _ in 0..3 + rng.below(60) {
        match rng.below(16) {
            0..=3 => {
                let name = element(rng);
                out.push_str(&format!("<{name}{}>", attributes(rng)));
                open.push(name);
            }
            4..=6 => {
                if let Some(name) = open.pop() {
                    let name = if rng.chance(6) { element(rng) } else { name };
                    let pad = if rng.chance(15) { " \n" } else { "" };
                    out.push_str(&format!("</{name}{pad}>"));
                } else if rng.chance(30) {
                    out.push_str("</x>");
                }
            }
            7 => out.push_str(&format!("<{}{}/>", element(rng), attributes(rng))),
            8..=10 => out.push_str(WORDS[rng.below(WORDS.len())]),
            11 | 12 => out.push_str(entity(rng)),
            13 => out.push_str(construct(rng)),
            14 => out.push_str(if rng.chance(50) { " " } else { "\n  " }),
            _ => {
                let name = element(rng);
                out.push_str(&format!(
                    "<{name}><{name}>{}</{name}></{name}>",
                    WORDS[rng.below(WORDS.len())]
                ));
            }
        }
    }
    if rng.chance(70) {
        while let Some(name) = open.pop() {
            out.push_str(&format!("</{name}>"));
        }
    }
    out
}
