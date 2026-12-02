//! EXIF fields from JPEG, TIFF (and the RAW formats built on it), PNG, WebP and HEIF/AVIF files.

mod container;
mod tiff;
mod value;

use std::borrow::Cow;
use std::fmt;

pub use value::{Rational, SRational, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    Tiff,
    Exif,
    Gps,
    Interop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tag {
    pub context: Context,
    pub number: u16,
}

impl Tag {
    pub const fn new(context: Context, number: u16) -> Self {
        Self { context, number }
    }

    pub const MODEL: Tag = Tag::new(Context::Tiff, 0x110);
    pub const ORIENTATION: Tag = Tag::new(Context::Tiff, 0x112);
    pub const DATE_TIME_ORIGINAL: Tag = Tag::new(Context::Exif, 0x9003);
    pub const DATE_TIME_DIGITIZED: Tag = Tag::new(Context::Exif, 0x9004);
    pub const OFFSET_TIME_ORIGINAL: Tag = Tag::new(Context::Exif, 0x9011);
    pub const OFFSET_TIME_DIGITIZED: Tag = Tag::new(Context::Exif, 0x9012);
    pub const SUB_SEC_TIME_ORIGINAL: Tag = Tag::new(Context::Exif, 0x9291);
    pub const SUB_SEC_TIME_DIGITIZED: Tag = Tag::new(Context::Exif, 0x9292);
    pub const COLOR_SPACE: Tag = Tag::new(Context::Exif, 0xa001);
    pub const GPS_LATITUDE_REF: Tag = Tag::new(Context::Gps, 0x1);
    pub const GPS_LATITUDE: Tag = Tag::new(Context::Gps, 0x2);
    pub const GPS_LONGITUDE_REF: Tag = Tag::new(Context::Gps, 0x3);
    pub const GPS_LONGITUDE: Tag = Tag::new(Context::Gps, 0x4);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Error {}

/// One decoded field, as listed by [`Exif::fields`].
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub ifd: u16,
    pub tag: Tag,
    pub value: Value,
}

/// The fields of one TIFF structure. Values are decoded on request, so reading a few tags from a large block costs
/// little.
pub struct Exif<'a> {
    data: Cow<'a, [u8]>,
    parsed: tiff::Parsed,
}

impl<'a> Exif<'a> {
    fn from_tiff(data: Cow<'a, [u8]>, lenient: bool) -> Result<Self, Error> {
        let parsed = tiff::parse(&data, lenient)?;
        Ok(Self { data, parsed })
    }

    /// The field in the primary image's IFD (and the Exif, GPS and interoperability IFDs below it). When a tag
    /// appears more than once the last one wins.
    pub fn get(&self, tag: Tag) -> Option<Value> {
        self.get_in(0, tag)
    }

    pub fn get_in(&self, ifd: u16, tag: Tag) -> Option<Value> {
        let entry = self
            .parsed
            .entries
            .iter()
            .rev()
            .find(|entry| entry.ifd == ifd && entry.tag == tag)?;
        Some(tiff::read_value(&self.data, self.parsed.little_endian, entry))
    }

    pub fn fields(&self) -> impl Iterator<Item = Field> + '_ {
        self.parsed.entries.iter().map(|entry| Field {
            ifd: entry.ifd,
            tag: entry.tag,
            value: tiff::read_value(&self.data, self.parsed.little_endian, entry),
        })
    }

    pub fn is_little_endian(&self) -> bool {
        self.parsed.little_endian
    }
}

/// Reads the EXIF block of a TIFF, JPEG, PNG, WebP or HEIF/AVIF file held in memory. Any malformed IFD is an error.
pub fn read(bytes: &[u8]) -> Result<Exif<'_>, Error> {
    let tiff = container::locate(bytes)?;
    Exif::from_tiff(tiff, false)
}

/// Reads a bare TIFF structure, such as the EXIF blocks inside RAW containers. A malformed IFD ends the parse and the
/// fields read before it are kept; only a bad header is an error.
pub fn read_tiff_lenient(data: &[u8]) -> Result<Exif<'_>, Error> {
    Exif::from_tiff(Cow::Borrowed(data), true)
}
