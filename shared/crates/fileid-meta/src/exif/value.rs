use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rational {
    pub num: u32,
    pub denom: u32,
}

impl Rational {
    pub fn to_f64(self) -> f64 {
        f64::from(self.num) / f64::from(self.denom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SRational {
    pub num: i32,
    pub denom: i32,
}

/// A TIFF field value. `Unknown` keeps the type code, count and value location of a field whose type this reader
/// does not decode.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(Vec<u8>),
    Ascii(Vec<Vec<u8>>),
    Short(Vec<u16>),
    Long(Vec<u32>),
    Rational(Vec<Rational>),
    SByte(Vec<i8>),
    Undefined(Vec<u8>),
    SShort(Vec<i16>),
    SLong(Vec<i32>),
    SRational(Vec<SRational>),
    Float(Vec<f32>),
    Double(Vec<f64>),
    Unknown { type_code: u16, count: u32, offset: u32 },
}

impl Value {
    /// The index-th element of an unsigned integer field (BYTE, SHORT or LONG).
    pub fn get_uint(&self, index: usize) -> Option<u32> {
        match self {
            Value::Byte(v) => v.get(index).map(|&x| u32::from(x)),
            Value::Short(v) => v.get(index).map(|&x| u32::from(x)),
            Value::Long(v) => v.get(index).copied(),
            _ => None,
        }
    }
}

fn comma<T: fmt::Display>(f: &mut fmt::Formatter<'_>, items: impl IntoIterator<Item = T>) -> fmt::Result {
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{item}")?;
    }
    Ok(())
}

struct Quoted<'a>(&'a [u8]);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"")?;
        for &c in self.0 {
            match c {
                b'\\' | b'"' => write!(f, "\\{}", c as char)?,
                0x20..=0x7e => write!(f, "{}", c as char)?,
                _ => write!(f, "\\x{c:02x}")?,
            }
        }
        f.write_str("\"")
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.num, self.denom)
    }
}

impl fmt::Display for SRational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.num < 0 { "-" } else { "" };
        write!(f, "{sign}{}/{}", self.num.wrapping_abs() as u32, self.denom)
    }
}

/// The plain rendering of a value: comma-separated numbers, ASCII strings in quotes with escapes, and undefined bytes
/// as hexadecimal.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Byte(v) => comma(f, v),
            Value::Ascii(v) => comma(f, v.iter().map(|s| Quoted(s))),
            Value::Short(v) => comma(f, v),
            Value::Long(v) => comma(f, v),
            Value::Rational(v) => comma(f, v),
            Value::SByte(v) => comma(f, v),
            Value::Undefined(v) => {
                f.write_str("0x")?;
                v.iter().try_for_each(|b| write!(f, "{b:02x}"))
            }
            Value::SShort(v) => comma(f, v),
            Value::SLong(v) => comma(f, v),
            Value::SRational(v) => comma(f, v),
            Value::Float(v) => comma(f, v),
            Value::Double(v) => comma(f, v),
            Value::Unknown {
                type_code,
                count,
                offset,
            } => {
                write!(f, "unknown value (type={type_code}, count={count}, offset={offset:#x})")
            }
        }
    }
}
