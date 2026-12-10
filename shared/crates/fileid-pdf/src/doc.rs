//! The document: file bytes, object lookup with caching, and stream decoding.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::crypt::{Decryptor, Params};
use crate::error::{PdfError, Result};
use crate::filters::{self, Decoded};
use crate::limits::{Budget, Limits};
use crate::object::{Dict, Object, Stream, find, parse_indirect};
use crate::objstm::ObjStm;
use crate::pages::{self, Page};
use crate::recover;
use crate::xref::{self, XrefEntry, XrefMap};

const MAX_CACHED_OBJECTS: usize = 4_096;
const MAX_LENGTH_DEPTH: usize = 6;

pub struct Document {
    data: Vec<u8>,
    xref: XrefMap,
    trailer: Dict,
    limits: Limits,
    budget: Budget,
    cache: RefCell<HashMap<u32, Rc<Object>>>,
    object_streams: RefCell<HashMap<u32, Option<Rc<ObjStm>>>>,
    object_stream_bytes: Cell<usize>,
    scanned: OnceCell<XrefMap>,
    length_depth: Cell<usize>,
    pages: OnceCell<Result<Vec<Page>>>,
    recovered: bool,
    crypt: Option<Decryptor>,
}

impl Document {
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        Self::open_with(bytes, Limits::default())
    }

    pub fn open_with(mut bytes: Vec<u8>, limits: Limits) -> Result<Self> {
        if bytes.len() > limits.max_file_bytes {
            return Err(PdfError::LimitExceeded("file size"));
        }
        let head = bytes.len().min(1024);
        let header_at =
            find(&bytes[..head], b"%PDF-").ok_or(PdfError::Malformed("missing %PDF- header"))?;
        if header_at > 0 {
            bytes.drain(..header_at);
        }
        let budget = Budget::new(&limits);
        let mut doc = Self {
            data: bytes,
            xref: XrefMap::new(),
            trailer: Dict::default(),
            limits,
            budget,
            cache: RefCell::default(),
            object_streams: RefCell::default(),
            object_stream_bytes: Cell::new(0),
            scanned: OnceCell::new(),
            length_depth: Cell::new(0),
            pages: OnceCell::new(),
            recovered: false,
            crypt: None,
        };
        match xref::read_chain(&doc.data, &doc.limits) {
            Ok((map, trailer)) => {
                doc.xref = map;
                doc.trailer = trailer;
            }
            Err(PdfError::LimitExceeded(what)) => return Err(PdfError::LimitExceeded(what)),
            Err(_) => doc.recover()?,
        }
        if !doc.recovered {
            doc.set_up_decryption()?;
        }
        if !doc.root_is_usable() {
            doc.cache.borrow_mut().clear();
            doc.recover()?;
            if !doc.root_is_usable() {
                return Err(PdfError::Malformed("no page tree"));
            }
        }
        Ok(doc)
    }

    fn root_is_usable(&self) -> bool {
        self.catalog().is_some_and(|catalog| {
            let pages = self.resolve(catalog.get("Pages").unwrap_or(&Object::Null));
            pages.as_dict().is_some()
        })
    }

    fn recover(&mut self) -> Result<()> {
        let found = recover::scan(&self.data, &self.limits)?;
        self.xref = found.entries;
        self.trailer = found.trailer;
        self.recovered = true;
        self.set_up_decryption()?;
        for stream_num in found.object_streams {
            if let Some(stm) = self.object_stream(stream_num) {
                recover::add_stream_members(&mut self.xref, stream_num, stm.numbers());
            }
        }
        Ok(())
    }

    /// Reads the trailer's `/Encrypt` dictionary, if any, and derives the key for the empty password. Clears the caches, which may hold objects read before the key was known.
    fn set_up_decryption(&mut self) -> Result<()> {
        self.crypt = None;
        self.cache.borrow_mut().clear();
        self.object_streams.borrow_mut().clear();
        self.object_stream_bytes.set(0);
        let Some(entry) = self.trailer.get("Encrypt").cloned() else {
            return Ok(());
        };
        let encrypt = self.resolve_dict(&entry).ok_or(PdfError::Encrypted)?;
        let ids = self.resolve(self.trailer.get("ID").unwrap_or(&Object::Null));
        let first_id = ids
            .as_array()
            .and_then(|a| a.first())
            .map(|o| self.resolve(o))
            .and_then(|o| o.as_str().map(<[u8]>::to_vec))
            .unwrap_or_default();
        let crypt = Decryptor::new(&Params {
            encrypt: &encrypt,
            resolve: &|o| self.resolve(o),
            first_id: &first_id,
            dict_object: entry.as_ref().map(|(num, _)| num),
        })?;
        self.cache.borrow_mut().clear();
        self.crypt = Some(crypt);
        Ok(())
    }

    pub fn is_encrypted(&self) -> bool {
        self.crypt.is_some()
    }

    pub fn was_recovered(&self) -> bool {
        self.recovered
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    pub fn trailer(&self) -> &Dict {
        &self.trailer
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn catalog(&self) -> Option<Dict> {
        let root = self.resolve(self.trailer.get("Root")?);
        root.as_dict().cloned()
    }

    pub(crate) fn page_list(&self) -> &Result<Vec<Page>> {
        self.pages.get_or_init(|| pages::collect(self))
    }

    pub fn page_count(&self) -> Result<usize> {
        self.page_list()
            .as_ref()
            .map(Vec::len)
            .map_err(Clone::clone)
    }

    /// Follows references until a direct object appears. Unresolvable references become `Null`.
    pub fn resolve(&self, object: &Object) -> Object {
        let mut current = object.clone();
        for _ in 0..8 {
            match current {
                Object::Ref(num, _) => {
                    current = match self.load(num) {
                        Ok(rc) => (*rc).clone(),
                        Err(_) => Object::Null,
                    }
                }
                other => return other,
            }
        }
        Object::Null
    }

    pub fn resolve_dict(&self, object: &Object) -> Option<Dict> {
        self.resolve(object).as_dict().cloned()
    }

    /// Like `resolve_dict`, but a dictionary read from the file is not kept in the object cache. The page tree walk uses it so thousands of page dictionaries do not stay resident.
    pub(crate) fn resolve_dict_uncached(&self, object: &Object) -> Option<Dict> {
        let Object::Ref(num, _) = object else {
            return self.resolve_dict(object);
        };
        if let Some(hit) = self.cache.borrow().get(num) {
            return hit.as_dict().cloned();
        }
        self.budget.check_time().ok()?;
        self.read_object(*num).ok()?.as_dict().cloned()
    }

    pub fn load(&self, num: u32) -> Result<Rc<Object>> {
        if let Some(hit) = self.cache.borrow().get(&num) {
            return Ok(hit.clone());
        }
        self.budget.check_time()?;
        let object = Rc::new(self.read_object(num)?);
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= MAX_CACHED_OBJECTS {
            cache.clear();
        }
        cache.insert(num, object.clone());
        Ok(object)
    }

    fn read_object(&self, num: u32) -> Result<Object> {
        match self.xref.get(&num).copied() {
            None | Some(XrefEntry::Free) => Ok(Object::Null),
            Some(XrefEntry::Offset { offset, .. }) => match self.parse_at(offset, num) {
                Ok(object) => Ok(object),
                Err(PdfError::LimitExceeded(what)) => Err(PdfError::LimitExceeded(what)),
                Err(_) => self.read_from_scan(num),
            },
            Some(XrefEntry::InStream { stream, index }) => {
                let stm = self
                    .object_stream(stream)
                    .ok_or(PdfError::Malformed("object stream unreadable"))?;
                stm.object(index as usize, num, self.limits.max_object_depth)
            }
        }
    }

    fn parse_at(&self, offset: usize, num: u32) -> Result<Object> {
        let found = parse_indirect(&self.data, offset, self.limits.max_object_depth, &|d| {
            self.stream_length(d)
        })?;
        if found.num != num {
            return Err(PdfError::Malformed("object number mismatch"));
        }
        let mut object = found.object;
        if let Some(crypt) = &self.crypt {
            crypt.decrypt_object(num, found.generation, &mut object);
        }
        Ok(object)
    }

    fn read_from_scan(&self, num: u32) -> Result<Object> {
        if self.recovered {
            return Err(PdfError::Malformed("object unreadable"));
        }
        let scanned = self
            .scanned
            .get_or_init(|| match recover::scan(&self.data, &self.limits) {
                Ok(found) => found.entries,
                Err(_) => XrefMap::new(),
            });
        match scanned.get(&num) {
            Some(&XrefEntry::Offset { offset, .. }) => self.parse_at(offset, num),
            _ => Err(PdfError::Malformed("object not found")),
        }
    }

    fn stream_length(&self, dict: &Dict) -> Option<usize> {
        let value = match dict.get("Length")? {
            Object::Ref(num, _) => {
                let depth = self.length_depth.get();
                if depth >= MAX_LENGTH_DEPTH {
                    return None;
                }
                self.length_depth.set(depth + 1);
                let loaded = self.load(*num);
                self.length_depth.set(depth);
                (*loaded.ok()?).clone()
            }
            other => other.clone(),
        };
        usize::try_from(value.as_i64()?).ok()
    }

    fn object_stream(&self, stream_num: u32) -> Option<Rc<ObjStm>> {
        if let Some(entry) = self.object_streams.borrow().get(&stream_num) {
            return entry.clone();
        }
        let built = self.build_object_stream(stream_num).ok().map(Rc::new);
        let size = built.as_ref().map_or(0, |s| s.byte_len());
        let mut cache = self.object_streams.borrow_mut();
        if self.object_stream_bytes.get() + size > self.limits.max_objstm_cache {
            cache.clear();
            self.object_stream_bytes.set(0);
        }
        if size <= self.limits.max_objstm_cache {
            cache.insert(stream_num, built.clone());
            self.object_stream_bytes
                .set(self.object_stream_bytes.get() + size);
        }
        built
    }

    fn build_object_stream(&self, stream_num: u32) -> Result<ObjStm> {
        if !matches!(self.xref.get(&stream_num), Some(XrefEntry::Offset { .. })) {
            return Err(PdfError::Malformed("object stream is not a direct object"));
        }
        let object = self.load(stream_num)?;
        let stream = object
            .as_stream()
            .ok_or(PdfError::Malformed("object stream is not a stream"))?;
        let count = self
            .resolve(stream.dict.get("N").unwrap_or(&Object::Null))
            .as_i64()
            .unwrap_or(0);
        let first = self
            .resolve(stream.dict.get("First").unwrap_or(&Object::Null))
            .as_i64()
            .unwrap_or(0);
        let data = self.stream_data(stream)?;
        ObjStm::new(
            data,
            usize::try_from(count).map_err(|_| PdfError::Malformed("object stream N"))?,
            usize::try_from(first).map_err(|_| PdfError::Malformed("object stream First"))?,
        )
    }

    pub fn raw_stream_bytes(&self, stream: &Stream) -> &[u8] {
        self.data.get(stream.start..stream.end).unwrap_or_default()
    }

    /// The stream's bytes after decryption, before its filters.
    pub fn stored_stream_bytes(&self, stream: &Stream) -> Cow<'_, [u8]> {
        let raw = self.raw_stream_bytes(stream);
        match (&self.crypt, stream.crypt_id) {
            (Some(crypt), Some(id)) => crypt
                .decrypt_stream(id, &stream.dict, &|o| self.resolve(o), raw)
                .map_or(Cow::Borrowed(raw), Cow::Owned),
            _ => Cow::Borrowed(raw),
        }
    }

    /// Runs the stream's filter chain. Image codecs this crate does not decode come back as `Decoded::Image`.
    pub fn decode_stream(&self, stream: &Stream) -> Result<Decoded> {
        self.budget.check_time()?;
        let chain = filters::chain_from_dict(&stream.dict, &|o| self.resolve(o));
        let decoded = filters::decode_chain(
            &self.stored_stream_bytes(stream),
            &chain,
            self.limits.max_stream_out,
        )?;
        if let Decoded::Data(bytes) = &decoded {
            self.budget.charge_decoded(bytes.len())?;
        }
        Ok(decoded)
    }

    pub fn stream_data(&self, stream: &Stream) -> Result<Vec<u8>> {
        match self.decode_stream(stream)? {
            Decoded::Data(bytes) => Ok(bytes),
            Decoded::Image { .. } => Err(PdfError::Unsupported("image codec in a data stream")),
        }
    }

    #[cfg(test)]
    pub(crate) fn cached_objects(&self) -> usize {
        self.cache.borrow().len()
    }

    #[cfg(test)]
    pub(crate) fn object_stream_cache_bytes(&self) -> usize {
        self.object_stream_bytes.get()
    }

    pub fn object_count(&self) -> usize {
        self.xref.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{PdfBuilder, text_pdf};

    #[test]
    fn opens_and_counts_pages() {
        let doc = Document::open(text_pdf(&["a", "b", "c"])).unwrap();
        assert_eq!(doc.page_count(), Ok(3));
        assert!(!doc.was_recovered());
    }

    #[test]
    fn junk_before_the_header_shifts_nothing() {
        let mut pdf = b"JUNKJUNK\n".to_vec();
        pdf.extend_from_slice(&text_pdf(&["a"]));
        let doc = Document::open(pdf).unwrap();
        assert_eq!(doc.page_count(), Ok(1));
    }

    #[test]
    fn stream_with_indirect_length_is_read() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        let _pages = b.add("<< /Type /Pages /Kids [] /Count 0 >>");
        let len = b.add("5");
        let stm = b.add(format!("<< /Length {len} 0 R >>\nstream\nhello\nendstream"));
        let doc = Document::open(b.classic(cat)).unwrap();
        let object = doc.load(stm).unwrap();
        assert_eq!(
            doc.stream_data(object.as_stream().unwrap()).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn object_stream_listed_inside_itself_does_not_recurse() {
        let data = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/regressions/stack_overflow_1.pdf"
        ))
        .unwrap();
        let _ = Document::open(data).and_then(|d| d.text(1000));
    }

    #[test]
    fn not_a_pdf_is_malformed() {
        assert!(matches!(
            Document::open(b"hello world".to_vec()),
            Err(PdfError::Malformed(_))
        ));
        assert!(Document::open(Vec::new()).is_err());
    }

    #[test]
    fn oversized_files_are_refused() {
        let limits = Limits {
            max_file_bytes: 10,
            ..Limits::default()
        };
        assert_eq!(
            Document::open_with(text_pdf(&["a"]), limits).err(),
            Some(PdfError::LimitExceeded("file size"))
        );
    }

    #[test]
    fn encryption_is_refused_politely() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [] /Count 0 >>");
        let enc = b.add("<< /Filter /Standard /V 1 /R 2 /O (x) /U (y) /P -4 >>");
        let pdf = b.classic_with_trailer(cat, &format!("/Encrypt {enc} 0 R"));
        assert_eq!(Document::open(pdf).err(), Some(PdfError::Encrypted));
    }

    #[test]
    fn missing_objects_resolve_to_null() {
        let doc = Document::open(text_pdf(&["a"])).unwrap();
        assert_eq!(doc.resolve(&Object::Ref(9999, 0)), Object::Null);
    }

    #[test]
    fn decoded_object_streams_are_kept_only_within_the_cache_budget() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
        let page = b.add("<< /Type /Page /MediaBox [0 0 10 10] >>");
        let pdf = b.with_object_stream(cat, &[2, page]);
        let tight = Limits {
            max_objstm_cache: 0,
            ..Limits::default()
        };
        let doc = Document::open_with(pdf.clone(), tight).unwrap();
        assert_eq!(doc.page_count(), Ok(1));
        assert_eq!(doc.object_stream_cache_bytes(), 0);
        let doc = Document::open(pdf).unwrap();
        assert_eq!(doc.page_count(), Ok(1));
        assert!(doc.object_stream_cache_bytes() > 0);
    }
}
