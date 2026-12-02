#![allow(dead_code)]

use std::io::{Cursor, Read, Write};

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

pub fn payload(kind: usize, len: usize, rng: &mut Rng) -> Vec<u8> {
    match kind % 5 {
        0 => (0..len).map(|_| rng.next() as u8).collect(),
        1 => vec![rng.next() as u8; len],
        2 => {
            let words: [&[u8]; 8] = [
                b"<w:t>", b"</w:t>", b"the ", b"quick ", b"brown ", b"fox ", b"<w:p>", b"&amp; ",
            ];
            let mut out = Vec::new();
            while out.len() < len {
                out.extend_from_slice(words[rng.below(words.len())]);
            }
            out.truncate(len);
            out
        }
        3 => (0..len).map(|i| (i % 251) as u8).collect(),
        _ => {
            let mut out = Vec::new();
            while out.len() < len {
                if rng.below(3) == 0 {
                    out.push(rng.next() as u8);
                } else if !out.is_empty() {
                    let start = rng.below(out.len());
                    let count = 3 + rng.below(40);
                    for i in 0..count {
                        out.push(out[start + i % (out.len() - start)]);
                    }
                }
            }
            out.truncate(len);
            out
        }
    }
}

pub fn zip_crate_archive(entries: &[(String, Vec<u8>, bool)]) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut writer = zip::ZipWriter::new(Cursor::new(&mut buffer));
    for (name, data, deflate) in entries {
        let method = if *deflate {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(method)
            .unix_permissions(0o644);
        if name.ends_with('/') {
            writer.add_directory(name.as_str(), options).unwrap();
        } else {
            writer.start_file(name.as_str(), options).unwrap();
            writer.write_all(data).unwrap();
        }
    }
    writer.finish().unwrap();
    buffer
}

pub struct Reference {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub unix_mode: Option<u32>,
    pub enclosed: Option<std::path::PathBuf>,
    pub data: Result<Vec<u8>, String>,
}

pub fn reference(bytes: &[u8]) -> Result<Vec<Reference>, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for index in 0..archive.len() {
        let mut file = match archive.by_index(index) {
            Ok(file) => file,
            Err(error) => {
                return Err(error.to_string());
            }
        };
        let mut data = Vec::new();
        let result = file.read_to_end(&mut data).map(|_| data).map_err(|e| e.to_string());
        out.push(Reference {
            name: file.name().unwrap().to_string(),
            size: file.size(),
            is_dir: file.is_dir(),
            unix_mode: file.unix_mode(),
            enclosed: file.enclosed_name(),
            data: result,
        });
    }
    Ok(out)
}
