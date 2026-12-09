use crate::error::{Error, Result};
use crate::read::{Num, Parser};
use crate::value::Value;
use crate::write;
use crate::{FromJson, ToJson};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{BuildHasher, Hash};
use std::rc::Rc;
use std::sync::Arc;

impl ToJson for bool {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(if *self { b"true" } else { b"false" });
    }
    fn to_json_value(&self) -> Value {
        Value::Bool(*self)
    }
}

impl FromJson for bool {
    #[inline]
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        p.bool()
    }
}

macro_rules! unsigned {
    ($($t:ty => $name:literal),*) => {$(
        impl ToJson for $t {
            #[inline]
            fn write_json(&self, out: &mut Vec<u8>) {
                write::write_u64(out, *self as u64);
            }
            fn to_json_value(&self) -> Value {
                Value::from(*self)
            }
        }
        impl FromJson for $t {
            #[inline]
            fn from_json(p: &mut Parser<'_>) -> Result<Self> {
                let num = p.number($name)?;
                let fits = match num {
                    Num::U(n) => <$t>::try_from(n).ok(),
                    Num::I(_) => None,
                    Num::F(_) => return Err(p.place(Error::custom(format_args!("invalid type: {num}, expected {}", $name)))),
                };
                fits.ok_or_else(|| p.place(Error::invalid_value(num, $name)))
            }
        }
    )*};
}
unsigned!(u8 => "u8", u16 => "u16", u32 => "u32", u64 => "u64", usize => "usize");

macro_rules! signed {
    ($($t:ty => $name:literal),*) => {$(
        impl ToJson for $t {
            #[inline]
            fn write_json(&self, out: &mut Vec<u8>) {
                write::write_i64(out, *self as i64);
            }
            fn to_json_value(&self) -> Value {
                Value::from(*self)
            }
        }
        impl FromJson for $t {
            #[inline]
            fn from_json(p: &mut Parser<'_>) -> Result<Self> {
                let num = p.number($name)?;
                let fits = match num {
                    Num::U(n) => <$t>::try_from(n).ok(),
                    Num::I(n) => <$t>::try_from(n).ok(),
                    Num::F(_) => return Err(p.place(Error::custom(format_args!("invalid type: {num}, expected {}", $name)))),
                };
                fits.ok_or_else(|| p.place(Error::invalid_value(num, $name)))
            }
        }
    )*};
}
signed!(i8 => "i8", i16 => "i16", i32 => "i32", i64 => "i64", isize => "isize");

impl ToJson for f64 {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        write::write_f64(out, *self);
    }
    fn to_json_value(&self) -> Value {
        Value::from(*self)
    }
}

impl FromJson for f64 {
    #[inline]
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        Ok(match p.number("f64")? {
            Num::U(n) => n as f64,
            Num::I(n) => n as f64,
            Num::F(f) => f,
        })
    }
}

impl ToJson for f32 {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        write::write_f32(out, *self);
    }
    /// Widened to `f64` (`0.1f32` becomes `0.10000000149011612`), as serde_json's `to_value` does.
    fn to_json_value(&self) -> Value {
        Value::from(f64::from(*self))
    }
}

impl FromJson for f32 {
    #[inline]
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        Ok(match p.number("f32")? {
            Num::U(n) => n as f32,
            Num::I(n) => n as f32,
            Num::F(f) => f as f32,
        })
    }
}

impl ToJson for str {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        write::write_str(out, self);
    }
    fn to_json_value(&self) -> Value {
        Value::String(self.to_owned())
    }
}

impl ToJson for String {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        write::write_str(out, self);
    }
    fn to_json_value(&self) -> Value {
        Value::String(self.clone())
    }
}

impl FromJson for String {
    #[inline]
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        p.str("a string").map(Cow::into_owned)
    }
}

impl ToJson for char {
    fn write_json(&self, out: &mut Vec<u8>) {
        write::write_str(out, self.encode_utf8(&mut [0; 4]));
    }
    fn to_json_value(&self) -> Value {
        Value::String(self.to_string())
    }
}

impl FromJson for char {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        let text = p.str("a character")?;
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Ok(c),
            _ => Err(p.place(Error::invalid_value(format_args!("string {text:?}"), "a character"))),
        }
    }
}

impl ToJson for () {
    fn write_json(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"null");
    }
    fn to_json_value(&self) -> Value {
        Value::Null
    }
}

impl FromJson for () {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        if p.null()? { Ok(()) } else { Err(p.invalid_type("unit")) }
    }
}

impl ToJson for Cow<'_, str> {
    fn write_json(&self, out: &mut Vec<u8>) {
        write::write_str(out, self);
    }
    fn to_json_value(&self) -> Value {
        Value::String(self.to_string())
    }
}

impl FromJson for Cow<'_, str> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        String::from_json(p).map(Cow::Owned)
    }
}

impl FromJson for Box<str> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        String::from_json(p).map(String::into_boxed_str)
    }
}

impl FromJson for Arc<str> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        String::from_json(p).map(Arc::from)
    }
}

impl<T: ToJson + ?Sized> ToJson for &T {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        (**self).write_json(out);
    }
    fn to_json_value(&self) -> Value {
        (**self).to_json_value()
    }
}

impl<T: ToJson + ?Sized> ToJson for &mut T {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        (**self).write_json(out);
    }
    fn to_json_value(&self) -> Value {
        (**self).to_json_value()
    }
}

macro_rules! pointer {
    ($($p:ident),*) => {$(
        impl<T: ToJson + ?Sized> ToJson for $p<T> {
            #[inline]
            fn write_json(&self, out: &mut Vec<u8>) {
                (**self).write_json(out);
            }
            fn to_json_value(&self) -> Value {
                (**self).to_json_value()
            }
        }
    )*};
}
pointer!(Box, Rc, Arc);

impl<T: FromJson> FromJson for Box<T> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        T::from_json(p).map(Box::new)
    }
}

impl<T: FromJson> FromJson for Arc<T> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        T::from_json(p).map(Arc::new)
    }
}

impl<T: ToJson> ToJson for Option<T> {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        match self {
            Some(value) => value.write_json(out),
            None => out.extend_from_slice(b"null"),
        }
    }
    fn to_json_value(&self) -> Value {
        self.as_ref().map_or(Value::Null, ToJson::to_json_value)
    }
}

/// `null` is `None`; a missing struct field is `None` too, as with serde.
impl<T: FromJson> FromJson for Option<T> {
    #[inline]
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        if p.null()? { Ok(None) } else { T::from_json(p).map(Some) }
    }
    fn absent(_: &'static str) -> Result<Self> {
        Ok(None)
    }
}

fn write_seq<'a, T: ToJson + 'a>(out: &mut Vec<u8>, items: impl IntoIterator<Item = &'a T>) {
    out.push(b'[');
    let start = out.len();
    for item in items {
        if out.len() != start {
            out.push(b',');
        }
        item.write_json(out);
    }
    out.push(b']');
}

fn value_seq<'a, T: ToJson + 'a>(items: impl IntoIterator<Item = &'a T>) -> Value {
    Value::Array(items.into_iter().map(ToJson::to_json_value).collect())
}

impl<T: ToJson> ToJson for [T] {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        write_seq(out, self);
    }
    fn to_json_value(&self) -> Value {
        value_seq(self)
    }
}

impl<T: ToJson> ToJson for Vec<T> {
    #[inline]
    fn write_json(&self, out: &mut Vec<u8>) {
        write_seq(out, self);
    }
    fn to_json_value(&self) -> Value {
        value_seq(self)
    }
}

impl<T: ToJson, const N: usize> ToJson for [T; N] {
    fn write_json(&self, out: &mut Vec<u8>) {
        write_seq(out, self);
    }
    fn to_json_value(&self) -> Value {
        value_seq(self)
    }
}

impl<T: ToJson> ToJson for VecDeque<T> {
    fn write_json(&self, out: &mut Vec<u8>) {
        write_seq(out, self);
    }
    fn to_json_value(&self) -> Value {
        value_seq(self)
    }
}

impl<T: ToJson> ToJson for BTreeSet<T> {
    fn write_json(&self, out: &mut Vec<u8>) {
        write_seq(out, self);
    }
    fn to_json_value(&self) -> Value {
        value_seq(self)
    }
}

impl<T: ToJson, S> ToJson for HashSet<T, S> {
    fn write_json(&self, out: &mut Vec<u8>) {
        write_seq(out, self);
    }
    fn to_json_value(&self) -> Value {
        value_seq(self)
    }
}

/// Elements of a JSON array, one at a time.
fn read_seq<T: FromJson>(p: &mut Parser<'_>, mut push: impl FnMut(T)) -> Result<()> {
    p.begin_array("a sequence")?;
    while p.next_element()? {
        push(T::from_json(p)?);
    }
    Ok(())
}

impl<T: FromJson> FromJson for Vec<T> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        let mut items = Vec::new();
        read_seq(p, |item| items.push(item))?;
        Ok(items)
    }
}

impl<T: FromJson> FromJson for VecDeque<T> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        let mut items = VecDeque::new();
        read_seq(p, |item| items.push_back(item))?;
        Ok(items)
    }
}

impl<T: FromJson + Ord> FromJson for BTreeSet<T> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        let mut items = BTreeSet::new();
        read_seq(p, |item| {
            items.insert(item);
        })?;
        Ok(items)
    }
}

impl<T: FromJson + Eq + Hash, S: BuildHasher + Default> FromJson for HashSet<T, S> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        let mut items = HashSet::default();
        read_seq(p, |item| {
            items.insert(item);
        })?;
        Ok(items)
    }
}

impl<T: FromJson, const N: usize> FromJson for [T; N] {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        let mut items = Vec::with_capacity(N);
        p.begin_array("an array")?;
        while p.next_element()? {
            if items.len() == N {
                return Err(p.trailing_error());
            }
            items.push(T::from_json(p)?);
        }
        let len = items.len();
        items
            .try_into()
            .map_err(|_| p.place(Error::invalid_length(len, &format!("an array of length {N}"))))
    }
}

macro_rules! tuple {
    ($len:literal: $($name:ident $index:tt),+) => {
        impl<$($name: ToJson),+> ToJson for ($($name,)+) {
            fn write_json(&self, out: &mut Vec<u8>) {
                out.push(b'[');
                $(
                    if $index > 0 {
                        out.push(b',');
                    }
                    self.$index.write_json(out);
                )+
                out.push(b']');
            }
            fn to_json_value(&self) -> Value {
                Value::Array(vec![$(self.$index.to_json_value()),+])
            }
        }
        impl<$($name: FromJson),+> FromJson for ($($name,)+) {
            fn from_json(p: &mut Parser<'_>) -> Result<Self> {
                let expected = concat!("a tuple of size ", $len);
                p.begin_array(expected)?;
                let value = ($(
                    {
                        let _ = $index;
                        if !p.next_element()? {
                            return Err(p.place(Error::invalid_length($index, expected)));
                        }
                        $name::from_json(p)?
                    },
                )+);
                if p.next_element()? {
                    return Err(p.trailing_error());
                }
                Ok(value)
            }
        }
    };
}
tuple!(1: A 0);
tuple!(2: A 0, B 1);
tuple!(3: A 0, B 1, C 2);
tuple!(4: A 0, B 1, C 2, D 3);

/// Map keys: strings, or integers written as decimal strings (as serde_json does).
pub trait JsonKey: Sized {
    fn write_key(&self, out: &mut Vec<u8>);
    fn key_value(&self) -> String;
    fn from_key(key: Cow<'_, str>) -> Result<Self>;
}

impl JsonKey for String {
    fn write_key(&self, out: &mut Vec<u8>) {
        write::write_str(out, self);
    }
    fn key_value(&self) -> String {
        self.clone()
    }
    fn from_key(key: Cow<'_, str>) -> Result<Self> {
        Ok(key.into_owned())
    }
}

impl JsonKey for &str {
    fn write_key(&self, out: &mut Vec<u8>) {
        write::write_str(out, self);
    }
    fn key_value(&self) -> String {
        (*self).to_owned()
    }
    fn from_key(_: Cow<'_, str>) -> Result<Self> {
        Err(Error::custom("borrowed keys cannot be decoded"))
    }
}

macro_rules! int_key {
    ($($t:ty),*) => {$(
        impl JsonKey for $t {
            fn write_key(&self, out: &mut Vec<u8>) {
                out.push(b'"');
                <$t as ToJson>::write_json(self, out);
                out.push(b'"');
            }
            fn key_value(&self) -> String {
                self.to_string()
            }
            fn from_key(key: Cow<'_, str>) -> Result<Self> {
                key.parse().map_err(|_| Error::custom("invalid value: expected key to be a number in quotes"))
            }
        }
    )*};
}
int_key!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);

fn write_map<'a, K: JsonKey + 'a, V: ToJson + 'a>(
    out: &mut Vec<u8>,
    entries: impl IntoIterator<Item = (&'a K, &'a V)>,
) {
    out.push(b'{');
    let start = out.len();
    for (key, value) in entries {
        if out.len() != start {
            out.push(b',');
        }
        key.write_key(out);
        out.push(b':');
        value.write_json(out);
    }
    out.push(b'}');
}

fn read_map<K: JsonKey, V: FromJson>(p: &mut Parser<'_>, mut insert: impl FnMut(K, V)) -> Result<()> {
    p.begin_object("a map")?;
    while let Some(key) = p.next_key()? {
        let key = K::from_key(key).map_err(|error| p.key_error(error))?;
        insert(key, V::from_json(p)?);
    }
    Ok(())
}

impl<K: JsonKey, V: ToJson> ToJson for BTreeMap<K, V> {
    fn write_json(&self, out: &mut Vec<u8>) {
        write_map(out, self);
    }
    fn to_json_value(&self) -> Value {
        Value::Object(self.iter().map(|(k, v)| (k.key_value(), v.to_json_value())).collect())
    }
}

impl<K: JsonKey, V: ToJson, S> ToJson for HashMap<K, V, S> {
    fn write_json(&self, out: &mut Vec<u8>) {
        write_map(out, self);
    }
    fn to_json_value(&self) -> Value {
        Value::Object(self.iter().map(|(k, v)| (k.key_value(), v.to_json_value())).collect())
    }
}

impl<K: JsonKey + Ord, V: FromJson> FromJson for BTreeMap<K, V> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        let mut map = BTreeMap::new();
        read_map(p, |k, v| {
            map.insert(k, v);
        })?;
        Ok(map)
    }
}

impl<K: JsonKey + Eq + Hash, V: FromJson, S: BuildHasher + Default> FromJson for HashMap<K, V, S> {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        let mut map = HashMap::default();
        read_map(p, |k, v| {
            map.insert(k, v);
        })?;
        Ok(map)
    }
}

/// Lossy for a path that is not UTF-8 (serde_json refuses one); the engine's wire paths are always UTF-8.
impl ToJson for std::path::Path {
    fn write_json(&self, out: &mut Vec<u8>) {
        write::write_str(out, &self.to_string_lossy());
    }
}

impl ToJson for std::path::PathBuf {
    fn write_json(&self, out: &mut Vec<u8>) {
        self.as_path().write_json(out);
    }
}

impl FromJson for std::path::PathBuf {
    fn from_json(p: &mut Parser<'_>) -> Result<Self> {
        Ok(Self::from(&*p.str("path string")?))
    }
}
