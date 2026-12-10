use super::*;
use crate::object::Stream;

fn padded(password: &[u8]) -> [u8; 32] {
    let mut out = PAD;
    let n = password.len().min(32);
    out[..n].copy_from_slice(&password[..n]);
    out[n..].copy_from_slice(&PAD[..32 - n]);
    out
}

/// Algorithm 3 for revision 3: `/O` from the owner and user passwords.
fn owner_entry(owner: &[u8], user: &[u8], len: usize) -> Vec<u8> {
    let mut hash = md5(&padded(owner));
    for _ in 0..50 {
        hash = md5(&hash);
    }
    let mut out = padded(user).to_vec();
    for i in 0..20u8 {
        let key: Vec<u8> = hash[..len].iter().map(|b| b ^ i).collect();
        rc4::rc4(&key, &mut out);
    }
    out
}

struct Revision3File {
    encrypt: Dict,
    first_id: Vec<u8>,
    key: Vec<u8>,
}

/// A revision 3, 128-bit RC4 encryption dictionary whose passwords are given.
fn revision3(owner: &[u8], user: &[u8], extra: &[(&str, Object)]) -> Revision3File {
    let first_id = b"0123456789abcdef".to_vec();
    let o = owner_entry(owner, user, 16);
    let mut zero_u = [0u8; 32];
    let handler = Revision4 {
        revision: 3,
        len: 16,
        o: &o,
        u: &zero_u,
        permissions: -4i32 as u32,
        first_id: &first_id,
        encrypt_metadata: true,
    };
    let key = handler.key_for(&padded(user));
    let mut check = md5(&[PAD.as_slice(), &first_id].concat());
    for i in 0..20u8 {
        let round: Vec<u8> = key.iter().map(|b| b ^ i).collect();
        rc4::rc4(&round, &mut check);
    }
    zero_u[..16].copy_from_slice(&check);
    let mut encrypt = Dict::default();
    for (k, v) in [
        ("Filter", Object::Name(b"Standard".to_vec())),
        ("V", Object::Int(2)),
        ("R", Object::Int(3)),
        ("Length", Object::Int(128)),
        ("P", Object::Int(-4)),
        ("O", Object::Str(o.clone())),
        ("U", Object::Str(zero_u.to_vec())),
    ] {
        encrypt.insert(k.as_bytes().to_vec(), v);
    }
    for (k, v) in extra {
        encrypt.insert(k.as_bytes().to_vec(), v.clone());
    }
    Revision3File {
        encrypt,
        first_id,
        key,
    }
}

fn decryptor(file: &Revision3File) -> Result<Decryptor> {
    Decryptor::new(&Params {
        encrypt: &file.encrypt,
        resolve: &|o| o.clone(),
        first_id: &file.first_id,
        dict_object: Some(9),
    })
}

fn rc4_for_object(key: &[u8], num: u32, data: &[u8]) -> Vec<u8> {
    let mut h = Md5::default();
    h.update(key);
    h.update(&num.to_le_bytes()[..3]);
    h.update(&[0, 0]);
    let object_key = h.finish();
    let mut out = data.to_vec();
    rc4::rc4(&object_key, &mut out);
    out
}

#[test]
fn an_empty_user_password_opens_the_file_and_decrypts_its_strings() {
    let file = revision3(b"owner", b"", &[]);
    let crypt = decryptor(&file).unwrap();
    let mut object = Object::Array(vec![Object::Str(rc4_for_object(&file.key, 4, b"Title"))]);
    crypt.decrypt_object(4, 0, &mut object);
    assert_eq!(object, Object::Array(vec![Object::Str(b"Title".to_vec())]));
}

#[test]
fn an_empty_owner_password_recovers_the_user_password() {
    let file = revision3(b"", b"secret", &[]);
    let crypt = decryptor(&file).unwrap();
    assert_eq!(crypt.key, file.key);
}

#[test]
fn a_user_password_that_is_not_empty_is_refused() {
    let file = revision3(b"owner", b"secret", &[]);
    assert_eq!(decryptor(&file).err(), Some(PdfError::Encrypted));
}

#[test]
fn the_encryption_dictionary_itself_and_cross_reference_streams_stay_as_written() {
    let file = revision3(b"owner", b"", &[]);
    let crypt = decryptor(&file).unwrap();
    let mut object = Object::Str(b"raw".to_vec());
    crypt.decrypt_object(9, 0, &mut object);
    assert_eq!(object, Object::Str(b"raw".to_vec()));
    let mut dict = Dict::default();
    dict.insert(b"Type".to_vec(), Object::Name(b"XRef".to_vec()));
    let mut xref = Object::Stream(Box::new(Stream {
        dict,
        start: 0,
        end: 0,
        crypt_id: None,
    }));
    crypt.decrypt_object(5, 0, &mut xref);
    assert_eq!(xref.as_stream().unwrap().crypt_id, None);
}

#[test]
fn identity_crypt_filters_and_clear_metadata_skip_decryption() {
    let file = revision3(
        b"owner",
        b"",
        &[("EncryptMetadata", Object::Bool(false))],
    );
    let crypt = decryptor(&file).unwrap();
    let mut metadata = Dict::default();
    metadata.insert(b"Type".to_vec(), Object::Name(b"Metadata".to_vec()));
    assert_eq!(
        crypt.decrypt_stream((3, 0), &metadata, &|o| o.clone(), b"<x/>"),
        None
    );
    let mut identity = Dict::default();
    identity.insert(b"Filter".to_vec(), Object::Name(b"Crypt".to_vec()));
    assert_eq!(
        crypt.decrypt_stream((3, 0), &identity, &|o| o.clone(), b"abc"),
        None
    );
    assert!(
        crypt
            .decrypt_stream((3, 0), &Dict::default(), &|o| o.clone(), b"abc")
            .is_some()
    );
}

#[test]
fn other_handlers_and_unknown_revisions_are_refused() {
    let mut file = revision3(b"owner", b"", &[]);
    file.encrypt
        .insert(b"Filter".to_vec(), Object::Name(b"Adobe.PubSec".to_vec()));
    assert_eq!(decryptor(&file).err(), Some(PdfError::Encrypted));
    let mut file = revision3(b"owner", b"", &[]);
    file.encrypt.insert(b"R".to_vec(), Object::Int(7));
    assert_eq!(decryptor(&file).err(), Some(PdfError::Encrypted));
    let mut file = revision3(b"owner", b"", &[]);
    file.encrypt.insert(b"V".to_vec(), Object::Int(4));
    file.encrypt
        .insert(b"StmF".to_vec(), Object::Name(b"Missing".to_vec()));
    assert_eq!(decryptor(&file).err(), Some(PdfError::Encrypted));
}

#[test]
fn version_4_identity_filters_leave_strings_and_streams_alone() {
    let mut file = revision3(b"owner", b"", &[]);
    file.encrypt.insert(b"V".to_vec(), Object::Int(4));
    let crypt = decryptor(&file).unwrap();
    let mut object = Object::Str(b"clear".to_vec());
    crypt.decrypt_object(4, 0, &mut object);
    assert_eq!(object, Object::Str(b"clear".to_vec()));
    assert_eq!(
        crypt.decrypt_stream((4, 0), &Dict::default(), &|o| o.clone(), b"x"),
        None
    );
}
