//! The standard security handler (ISO 32000-2 section 7.6.4) for files that open without a password:
//! RC4 and AES-128 (revisions 2 to 4) and AES-256 (revisions 5 and 6). A file whose user password
//! is not empty, or that uses another handler, stays [`PdfError::Encrypted`].

pub mod aes;
pub mod md5;
pub mod rc4;
pub mod sha2;

use crate::error::{PdfError, Result};
use crate::object::{Dict, Object};
use aes::Aes;
use md5::{Md5, md5};

const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Identity,
    Rc4,
    Aes,
}

/// Decrypts the strings and streams of one document.
pub struct Decryptor {
    key: Vec<u8>,
    aes: Option<Aes>,
    strings: Method,
    streams: Method,
    per_object_keys: bool,
    encrypt_metadata: bool,
    dict_object: Option<u32>,
}

impl std::fmt::Debug for Decryptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Decryptor")
            .field("strings", &self.strings)
            .field("streams", &self.streams)
            .finish_non_exhaustive()
    }
}

/// The parts of the encryption dictionary and trailer the handler reads, resolved to direct values.
pub struct Params<'a> {
    pub encrypt: &'a Dict,
    pub resolve: &'a dyn Fn(&Object) -> Object,
    pub first_id: &'a [u8],
    pub dict_object: Option<u32>,
}

impl Decryptor {
    pub fn new(p: &Params<'_>) -> Result<Self> {
        let get = |key: &str| p.encrypt.get(key).map(p.resolve);
        let int = |key: &str| get(key).and_then(|o| o.as_i64());
        let bytes = |key: &str| get(key).and_then(|o| o.as_str().map(<[u8]>::to_vec));
        if get("Filter").as_ref().and_then(Object::as_name) != Some(b"Standard") {
            return Err(PdfError::Encrypted);
        }
        let version = int("V").unwrap_or(0);
        let revision = int("R").unwrap_or(0);
        let o = bytes("O").ok_or(PdfError::Encrypted)?;
        let u = bytes("U").ok_or(PdfError::Encrypted)?;
        let encrypt_metadata = !matches!(get("EncryptMetadata"), Some(Object::Bool(false)));
        let (strings, streams) = match version {
            1 | 2 => (Method::Rc4, Method::Rc4),
            4 | 5 => {
                let cf = get("CF")
                    .and_then(|o| o.as_dict().cloned())
                    .unwrap_or_default();
                let method = |key: &str| crypt_filter(&cf, get(key).as_ref(), p.resolve);
                (method("StrF")?, method("StmF")?)
            }
            _ => return Err(PdfError::Encrypted),
        };
        let key = match revision {
            2..=4 => {
                let bits = match version {
                    1 => 40,
                    _ => int("Length").unwrap_or(if version == 4 { 128 } else { 40 }),
                };
                let len = usize::try_from(bits / 8).unwrap_or(0);
                if !(5..=16).contains(&len) || o.len() < 32 || u.len() < 32 {
                    return Err(PdfError::Encrypted);
                }
                let handler = Revision4 {
                    revision,
                    len,
                    o: &o[..32],
                    u: &u[..32],
                    permissions: int("P").unwrap_or(0) as u32,
                    first_id: p.first_id,
                    encrypt_metadata,
                };
                handler.file_key().ok_or(PdfError::Encrypted)?
            }
            5 | 6 => {
                let oe = bytes("OE").ok_or(PdfError::Encrypted)?;
                let ue = bytes("UE").ok_or(PdfError::Encrypted)?;
                aes256_file_key(revision, &o, &u, &oe, &ue).ok_or(PdfError::Encrypted)?
            }
            _ => return Err(PdfError::Encrypted),
        };
        let per_object_keys = revision <= 4;
        let aes = if per_object_keys {
            None
        } else {
            Aes::new(&key)
        };
        Ok(Self {
            key,
            aes,
            strings,
            streams,
            per_object_keys,
            encrypt_metadata,
            dict_object: p.dict_object,
        })
    }

    fn cipher(&self, method: Method, num: u32, generation: u16, data: &[u8]) -> Vec<u8> {
        match method {
            Method::Identity => data.to_vec(),
            Method::Rc4 => {
                let mut out = data.to_vec();
                rc4::rc4(&self.object_key(num, generation, false), &mut out);
                out
            }
            Method::Aes => match &self.aes {
                Some(aes) => aes::decrypt_pdf(aes, data),
                None => Aes::new(&self.object_key(num, generation, true))
                    .map(|aes| aes::decrypt_pdf(&aes, data))
                    .unwrap_or_default(),
            },
        }
    }

    /// Algorithm 1: the file key extended with the object number and generation, hashed.
    fn object_key(&self, num: u32, generation: u16, aes: bool) -> Vec<u8> {
        if !self.per_object_keys {
            return self.key.clone();
        }
        let mut h = Md5::default();
        h.update(&self.key);
        h.update(&num.to_le_bytes()[..3]);
        h.update(&generation.to_le_bytes());
        if aes {
            h.update(b"sAlT");
        }
        let full = h.finish();
        full[..(self.key.len() + 5).min(16)].to_vec()
    }

    /// Decrypts every string of a top-level object read from the file and marks its stream, if any, for decryption when decoded.
    pub fn decrypt_object(&self, num: u32, generation: u16, object: &mut Object) {
        if self.dict_object == Some(num) {
            return;
        }
        if let Object::Stream(stream) = object {
            if stream.dict.name("Type") == Some(b"XRef") {
                return;
            }
            self.decrypt_strings(num, generation, &mut stream.dict, 0);
            stream.crypt_id = Some((num, generation));
        } else {
            self.decrypt_in(num, generation, object, 0);
        }
    }

    fn decrypt_strings(&self, num: u32, generation: u16, dict: &mut Dict, depth: usize) {
        for value in dict.values_mut() {
            self.decrypt_in(num, generation, value, depth + 1);
        }
    }

    fn decrypt_in(&self, num: u32, generation: u16, object: &mut Object, depth: usize) {
        if depth > 64 || self.strings == Method::Identity {
            return;
        }
        match object {
            Object::Str(s) => *s = self.cipher(self.strings, num, generation, s),
            Object::Array(items) => {
                for item in items {
                    self.decrypt_in(num, generation, item, depth + 1);
                }
            }
            Object::Dict(d) => self.decrypt_strings(num, generation, d, depth),
            _ => {}
        }
    }

    /// The stream's bytes as its filters expect them, or `None` when they are stored in the clear.
    pub fn decrypt_stream(
        &self,
        id: (u32, u16),
        dict: &Dict,
        resolve: &dyn Fn(&Object) -> Object,
        data: &[u8],
    ) -> Option<Vec<u8>> {
        if !self.encrypt_metadata && dict.name("Type") == Some(b"Metadata") {
            return None;
        }
        if has_identity_crypt_filter(dict, resolve) {
            return None;
        }
        match self.streams {
            Method::Identity => None,
            method => Some(self.cipher(method, id.0, id.1, data)),
        }
    }
}

fn crypt_filter(
    cf: &Dict,
    name: Option<&Object>,
    resolve: &dyn Fn(&Object) -> Object,
) -> Result<Method> {
    let Some(name) = name.and_then(Object::as_name) else {
        return Ok(Method::Identity);
    };
    if name == b"Identity" {
        return Ok(Method::Identity);
    }
    let key = std::str::from_utf8(name).map_err(|_| PdfError::Encrypted)?;
    let filter = cf
        .get(key)
        .map(resolve)
        .and_then(|o| o.as_dict().cloned())
        .ok_or(PdfError::Encrypted)?;
    match filter
        .get("CFM")
        .map(resolve)
        .as_ref()
        .and_then(Object::as_name)
    {
        None | Some(b"None") => Ok(Method::Identity),
        Some(b"V2") => Ok(Method::Rc4),
        Some(b"AESV2" | b"AESV3") => Ok(Method::Aes),
        Some(_) => Err(PdfError::Encrypted),
    }
}

/// A stream whose own filter list starts with `/Crypt` and names no filter, or `/Identity`, is not encrypted.
fn has_identity_crypt_filter(dict: &Dict, resolve: &dyn Fn(&Object) -> Object) -> bool {
    let filters = dict.get("Filter").map(resolve);
    let first = match &filters {
        Some(Object::Name(n)) => Some(n.as_slice()),
        Some(Object::Array(a)) => a.first().and_then(Object::as_name),
        _ => None,
    };
    if first != Some(b"Crypt") {
        return false;
    }
    let parms = dict.get("DecodeParms").map(resolve);
    let parms = match &parms {
        Some(Object::Array(a)) => a.first().map(resolve),
        other => other.clone(),
    };
    let name = parms
        .as_ref()
        .and_then(Object::as_dict)
        .and_then(|d| d.get("Name").map(resolve));
    matches!(
        name.as_ref().and_then(Object::as_name),
        None | Some(b"Identity")
    )
}

struct Revision4<'a> {
    revision: i64,
    len: usize,
    o: &'a [u8],
    u: &'a [u8],
    permissions: u32,
    first_id: &'a [u8],
    encrypt_metadata: bool,
}

impl Revision4<'_> {
    /// The key for the empty user password, or for the user password the empty owner password unlocks.
    fn file_key(&self) -> Option<Vec<u8>> {
        let empty = self.key_for(&PAD);
        if self.user_matches(&empty) {
            return Some(empty);
        }
        let user = self.user_password_from_owner(&PAD);
        let key = self.key_for(&user);
        self.user_matches(&key).then_some(key)
    }

    /// Algorithm 2.
    fn key_for(&self, padded: &[u8; 32]) -> Vec<u8> {
        let mut h = Md5::default();
        h.update(padded);
        h.update(self.o);
        h.update(&self.permissions.to_le_bytes());
        h.update(self.first_id);
        if self.revision >= 4 && !self.encrypt_metadata {
            h.update(&[0xff; 4]);
        }
        let mut hash = h.finish();
        if self.revision >= 3 {
            for _ in 0..50 {
                hash = md5(&hash[..self.len]);
            }
        }
        hash[..self.len].to_vec()
    }

    /// Algorithms 4 and 5.
    fn user_matches(&self, key: &[u8]) -> bool {
        if self.revision == 2 {
            let mut check = PAD;
            rc4::rc4(key, &mut check);
            return check == self.u;
        }
        let mut h = Md5::default();
        h.update(&PAD);
        h.update(self.first_id);
        let mut check = h.finish();
        for i in 0..20u8 {
            let round: Vec<u8> = key.iter().map(|b| b ^ i).collect();
            rc4::rc4(&round, &mut check);
        }
        check == self.u[..16]
    }

    /// Algorithm 7 run backwards: the owner key decrypts `/O` into the padded user password.
    fn user_password_from_owner(&self, owner: &[u8; 32]) -> [u8; 32] {
        let mut hash = md5(owner);
        if self.revision >= 3 {
            for _ in 0..50 {
                hash = md5(&hash);
            }
        }
        let key = &hash[..self.len];
        let mut out = [0u8; 32];
        out.copy_from_slice(self.o);
        if self.revision == 2 {
            rc4::rc4(key, &mut out);
        } else {
            for i in (0..20u8).rev() {
                let round: Vec<u8> = key.iter().map(|b| b ^ i).collect();
                rc4::rc4(&round, &mut out);
            }
        }
        out
    }
}

/// Algorithms 2.A and 11/12 for the empty password: the user entry first, then the owner entry.
fn aes256_file_key(revision: i64, o: &[u8], u: &[u8], oe: &[u8], ue: &[u8]) -> Option<Vec<u8>> {
    if o.len() < 48 || u.len() < 48 || oe.len() < 32 || ue.len() < 32 {
        return None;
    }
    let hash = |salt: &[u8], udata: &[u8]| -> [u8; 32] {
        if revision == 5 {
            let mut input = salt.to_vec();
            input.extend_from_slice(udata);
            sha2::sha256(&input)
        } else {
            hash_2b(b"", salt, udata)
        }
    };
    let (salt_key, wrapped) = if hash(&u[32..40], &[]) == u[..32] {
        (hash(&u[40..48], &[]), ue)
    } else if hash(&o[32..40], &u[..48]) == o[..32] {
        (hash(&o[40..48], &u[..48]), oe)
    } else {
        return None;
    };
    let aes = Aes::new(&salt_key)?;
    let mut key = wrapped[..32].to_vec();
    aes.cbc_decrypt(&[0; 16], &mut key);
    Some(key)
}

/// Algorithm 2.B (ISO 32000-2): the revision 6 password hash.
fn hash_2b(password: &[u8], salt: &[u8], udata: &[u8]) -> [u8; 32] {
    let mut input = password.to_vec();
    input.extend_from_slice(salt);
    input.extend_from_slice(udata);
    let mut k = sha2::sha256(&input).to_vec();
    let mut round = 0u32;
    loop {
        let mut block = Vec::with_capacity(password.len() + k.len() + udata.len());
        block.extend_from_slice(password);
        block.extend_from_slice(&k);
        block.extend_from_slice(udata);
        let mut e = block.repeat(64);
        let Some(aes) = Aes::new(&k[..16]) else {
            break;
        };
        let mut iv = [0u8; 16];
        iv.copy_from_slice(&k[16..32]);
        aes.cbc_encrypt(&iv, &mut e);
        let selector = e[..16].iter().map(|&b| u32::from(b)).sum::<u32>() % 3;
        k = match selector {
            0 => sha2::sha256(&e).to_vec(),
            1 => sha2::sha384(&e).to_vec(),
            _ => sha2::sha512(&e).to_vec(),
        };
        round += 1;
        if round >= 64 && u32::from(*e.last().unwrap_or(&0)) <= round - 32 {
            break;
        }
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&k[..32]);
    out
}

#[cfg(test)]
mod tests;
