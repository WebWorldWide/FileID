//! Ogg page and packet reader (RFC 3533) over a byte slice, with CRC checks and resynchronisation after damage.

use crate::{Error, Result};

const CAPTURE: &[u8; 4] = b"OggS";
const HEADER_LEN: usize = 27;
const MAX_PACKET: usize = 16 * 1024 * 1024;

const CONTINUED: u8 = 1;
const FIRST_PAGE: u8 = 2;
const LAST_PAGE: u8 = 4;

fn crc_table() -> &'static [u32; 256] {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [0u32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let mut crc = (i as u32) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04C1_1DB7
                } else {
                    crc << 1
                };
            }
            *slot = crc;
        }
        table
    })
}

fn crc(page: &[u8]) -> u32 {
    let table = crc_table();
    let mut crc = 0u32;
    for (i, &byte) in page.iter().enumerate() {
        let byte = if (22..26).contains(&i) { 0 } else { byte };
        crc = (crc << 8) ^ table[((crc >> 24) as u8 ^ byte) as usize];
    }
    crc
}

#[derive(Clone, Copy, Debug)]
pub struct Page<'a> {
    pub offset: usize,
    pub first: bool,
    pub last: bool,
    pub continued: bool,
    pub granule: i64,
    pub serial: u32,
    lacing: &'a [u8],
    pub body: &'a [u8],
}

impl Page<'_> {
    /// The page's granule position, or `None` when no packet ends on it.
    pub fn position(&self) -> Option<i64> {
        (self.granule != -1).then_some(self.granule)
    }
}

fn parse_at(data: &[u8], at: usize, verify: bool) -> Option<(Page<'_>, usize)> {
    let head = data.get(at..at.checked_add(HEADER_LEN)?)?;
    if &head[..4] != CAPTURE || head[4] != 0 {
        return None;
    }
    let segments = usize::from(head[26]);
    let lacing = data.get(at + HEADER_LEN..at + HEADER_LEN + segments)?;
    let body_len: usize = lacing.iter().map(|&l| usize::from(l)).sum();
    let end = at + HEADER_LEN + segments + body_len;
    let whole = data.get(at..end)?;
    if verify && crc(whole) != u32::from_le_bytes(head[22..26].try_into().unwrap()) {
        return None;
    }
    let page = Page {
        offset: at,
        first: head[5] & FIRST_PAGE != 0,
        last: head[5] & LAST_PAGE != 0,
        continued: head[5] & CONTINUED != 0,
        granule: i64::from_le_bytes(head[6..14].try_into().unwrap()),
        serial: u32::from_le_bytes(head[14..18].try_into().unwrap()),
        lacing,
        body: &whole[HEADER_LEN + segments..],
    };
    Some((page, end))
}

/// Pages in file order. Bytes that are not a valid page (garbage, a failed CRC) are skipped.
pub struct Pages<'a> {
    data: &'a [u8],
    at: usize,
    verify: bool,
}

impl<'a> Pages<'a> {
    pub fn new(data: &'a [u8], start: usize, verify: bool) -> Self {
        Self {
            data,
            at: start,
            verify,
        }
    }
}

impl<'a> Iterator for Pages<'a> {
    type Item = Page<'a>;

    fn next(&mut self) -> Option<Page<'a>> {
        while self.at + HEADER_LEN <= self.data.len() {
            if let Some((page, end)) = parse_at(self.data, self.at, self.verify) {
                self.at = end;
                return Some(page);
            }
            let skip = self.data[self.at + 1..]
                .windows(4)
                .position(|w| w == CAPTURE)?;
            self.at += 1 + skip;
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub data: Vec<u8>,
    /// Granule position of the page this packet ends, when it is the last packet ending there.
    pub granule: Option<i64>,
    pub page_offset: usize,
    pub last_of_stream: bool,
}

/// Packets of one logical stream, reassembled across pages. A packet whose start was lost is dropped.
pub struct Packets<'a> {
    pages: Pages<'a>,
    serial: u32,
    partial: Vec<u8>,
    spanning: bool,
    dropping: bool,
    ready: std::collections::VecDeque<Packet>,
}

impl<'a> Packets<'a> {
    pub fn new(data: &'a [u8], start: usize, serial: u32) -> Self {
        Self {
            pages: Pages::new(data, start, true),
            serial,
            partial: Vec::new(),
            spanning: false,
            dropping: false,
            ready: Default::default(),
        }
    }

    fn take_page(&mut self, page: &Page<'_>) -> Result<()> {
        if !page.continued {
            self.partial.clear();
            self.spanning = false;
            self.dropping = false;
        } else if !self.spanning {
            self.dropping = true;
        }
        let first_new = self.ready.len();
        let mut at = 0;
        for &lace in page.lacing {
            let lace = usize::from(lace);
            let segment = &page.body[at..at + lace];
            at += lace;
            if !self.dropping {
                if self.partial.len() + lace > MAX_PACKET {
                    return Err(Error::LimitExceeded("ogg packet size"));
                }
                self.partial.extend_from_slice(segment);
            }
            if lace == 255 {
                self.spanning = true;
                continue;
            }
            self.spanning = false;
            if self.dropping {
                self.dropping = false;
            } else {
                let data = std::mem::take(&mut self.partial);
                self.ready.push_back(Packet {
                    data,
                    granule: None,
                    page_offset: page.offset,
                    last_of_stream: false,
                });
            }
        }
        if self.ready.len() > first_new
            && let Some(last) = self.ready.back_mut()
        {
            last.granule = page.position();
            last.last_of_stream = page.last;
        }
        Ok(())
    }
}

impl Iterator for Packets<'_> {
    type Item = Result<Packet>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(packet) = self.ready.pop_front() {
                return Some(Ok(packet));
            }
            let page = loop {
                let page = self.pages.next()?;
                if page.serial == self.serial {
                    break page;
                }
            };
            if let Err(error) = self.take_page(&page) {
                return Some(Err(error));
            }
        }
    }
}
