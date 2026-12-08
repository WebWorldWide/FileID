// SPDX-License-Identifier: Apache-2.0
//! Reader for the safetensors container: 8-byte header length, JSON header, raw tensor bytes.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::error::{LlmError, Result};
use crate::json::Json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DType {
    F32,
    F16,
    Bf16,
    U32,
}

#[derive(Debug, Clone)]
pub struct TensorEntry {
    pub dtype: DType,
    pub shape: Vec<usize>,
    start: u64,
    end: u64,
}

pub struct Safetensors {
    file: File,
    base: u64,
    entries: Vec<(String, TensorEntry)>,
}

impl Safetensors {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let file_len = file.metadata()?.len();
        let mut len_bytes = [0u8; 8];
        file.read_exact(&mut len_bytes)?;
        let header_len = u64::from_le_bytes(len_bytes);
        if header_len > file_len.saturating_sub(8) || header_len > 1 << 28 {
            return Err(LlmError::format(
                "safetensors header length is out of range",
            ));
        }
        let mut header = vec![0u8; header_len as usize];
        file.read_exact(&mut header)?;
        let text = String::from_utf8(header)
            .map_err(|_| LlmError::format("safetensors header is not UTF-8"))?;
        let base = 8 + header_len;
        let entries = parse_header(&Json::parse(&text)?, file_len - base)?;
        Ok(Self {
            file,
            base,
            entries,
        })
    }

    pub fn entry(&self, name: &str) -> Result<&TensorEntry> {
        self.entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, e)| e)
            .ok_or_else(|| LlmError::Missing(format!("tensor {name}")))
    }

    pub fn read(&mut self, name: &str) -> Result<(TensorEntry, Vec<u8>)> {
        let entry = self.entry(name)?.clone();
        self.file.seek(SeekFrom::Start(self.base + entry.start))?;
        let mut bytes = vec![0u8; (entry.end - entry.start) as usize];
        self.file.read_exact(&mut bytes)?;
        Ok((entry, bytes))
    }

    /// Reads a floating-point tensor as f32 regardless of its stored precision.
    pub fn read_f32(&mut self, name: &str) -> Result<(Vec<usize>, Vec<f32>)> {
        let (entry, bytes) = self.read(name)?;
        let values = match entry.dtype {
            DType::F32 => bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect(),
            DType::F16 => bytes
                .chunks_exact(2)
                .map(|c| crate::quant::f16::f16_to_f32(u16::from_le_bytes([c[0], c[1]])))
                .collect(),
            DType::Bf16 => bytes
                .chunks_exact(2)
                .map(|c| bf16_to_f32(u16::from_le_bytes([c[0], c[1]])))
                .collect(),
            DType::U32 => return Err(LlmError::Unsupported(format!("{name} is integer data"))),
        };
        Ok((entry.shape, values))
    }
}

pub fn bf16_to_f32(bits: u16) -> f32 {
    f32::from_bits(u32::from(bits) << 16)
}

fn parse_header(json: &Json, data_len: u64) -> Result<Vec<(String, TensorEntry)>> {
    let mut entries = Vec::new();
    for (name, value) in json
        .as_object()
        .ok_or_else(|| LlmError::format("safetensors header is not an object"))?
    {
        if name == "__metadata__" {
            continue;
        }
        let dtype = match value.get("dtype").and_then(Json::as_str) {
            Some("F32") => DType::F32,
            Some("F16") => DType::F16,
            Some("BF16") => DType::Bf16,
            Some("U32") => DType::U32,
            other => {
                return Err(LlmError::Unsupported(format!(
                    "safetensors dtype {other:?} for {name}"
                )));
            }
        };
        let shape = value
            .get("shape")
            .and_then(Json::as_array)
            .ok_or_else(|| LlmError::format(format!("{name} has no shape")))?
            .iter()
            .map(|d| {
                d.as_f64()
                    .map(|d| d as usize)
                    .ok_or_else(|| LlmError::format("bad dimension"))
            })
            .collect::<Result<Vec<_>>>()?;
        let offsets = value
            .get("data_offsets")
            .and_then(Json::as_array)
            .filter(|o| o.len() == 2)
            .ok_or_else(|| LlmError::format(format!("{name} has no data_offsets")))?;
        let (start, end) = (
            offsets[0].as_f64().unwrap_or(-1.0),
            offsets[1].as_f64().unwrap_or(-1.0),
        );
        if start < 0.0 || end < start || end as u64 > data_len {
            return Err(LlmError::format(format!("{name} offsets are out of range")));
        }
        entries.push((
            name.clone(),
            TensorEntry {
                dtype,
                shape,
                start: start as u64,
                end: end as u64,
            },
        ));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::testing::write_file;

    #[test]
    fn reads_tensors_of_every_supported_precision() {
        let dir = std::env::temp_dir().join(format!("fileid-llm-st-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.safetensors");
        let f32s: Vec<u8> = [1.5f32, -2.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let bf16: Vec<u8> = [0x3fc0u16, 0xc000]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let f16: Vec<u8> = [0x3c00u16].iter().flat_map(|v| v.to_le_bytes()).collect();
        write_file(
            &path,
            &[
                ("a", "F32", vec![2], f32s),
                ("b", "BF16", vec![2], bf16),
                ("c", "F16", vec![1], f16),
                ("d", "U32", vec![1], vec![1, 0, 0, 0]),
            ],
        );
        let mut st = Safetensors::open(&path).unwrap();
        assert_eq!(st.read_f32("a").unwrap().1, [1.5, -2.0]);
        assert_eq!(st.read_f32("b").unwrap().1, [1.5, -2.0]);
        assert_eq!(st.read_f32("c").unwrap().1, [1.0]);
        assert!(st.read_f32("d").is_err());
        assert!(st.read_f32("missing").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn truncated_or_lying_headers_are_rejected() {
        let dir = std::env::temp_dir().join(format!("fileid-llm-st2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.safetensors");
        std::fs::write(&path, u64::MAX.to_le_bytes()).unwrap();
        assert!(Safetensors::open(&path).is_err());
        write_file(&path, &[("a", "F32", vec![2], vec![0u8; 8])]);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.truncate(bytes.len() - 4);
        std::fs::write(&path, bytes).unwrap();
        assert!(Safetensors::open(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
