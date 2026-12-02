// SPDX-License-Identifier: Apache-2.0
use std::io::{Read, Seek, SeekFrom};

use super::types::{GgmlType, MetaValue, TensorInfo};
use super::{DEFAULT_ALIGNMENT, MAGIC};
use crate::error::{LlmError, Result};

const MAX_DEPTH: u32 = 4;
const MAX_DIMS: u32 = 8;

struct Cursor<R> {
    inner: R,
    remaining: u64,
    position: u64,
}

impl<R: Read> Cursor<R> {
    fn take(&mut self, len: u64) -> Result<()> {
        if len > self.remaining {
            return Err(LlmError::format("header runs past the end of the file"));
        }
        self.remaining -= len;
        self.position += len;
        Ok(())
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N as u64)?;
        let mut buf = [0u8; N];
        self.inner.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }

    fn string(&mut self) -> Result<String> {
        let len = self.u64()?;
        self.take(len)?;
        let mut buf = vec![0u8; len as usize];
        self.inner.read_exact(&mut buf)?;
        String::from_utf8(buf).map_err(|_| LlmError::format("string is not valid UTF-8"))
    }

    fn value(&mut self, type_id: u32, depth: u32) -> Result<MetaValue> {
        Ok(match type_id {
            0 => MetaValue::U8(u8::from_le_bytes(self.bytes()?)),
            1 => MetaValue::I8(i8::from_le_bytes(self.bytes()?)),
            2 => MetaValue::U16(u16::from_le_bytes(self.bytes()?)),
            3 => MetaValue::I16(i16::from_le_bytes(self.bytes()?)),
            4 => MetaValue::U32(u32::from_le_bytes(self.bytes()?)),
            5 => MetaValue::I32(i32::from_le_bytes(self.bytes()?)),
            6 => MetaValue::F32(f32::from_le_bytes(self.bytes()?)),
            7 => match u8::from_le_bytes(self.bytes()?) {
                0 => MetaValue::Bool(false),
                1 => MetaValue::Bool(true),
                other => return Err(LlmError::format(format!("bool byte {other}"))),
            },
            8 => MetaValue::Str(self.string()?),
            9 => self.array(depth)?,
            10 => MetaValue::U64(self.u64()?),
            11 => MetaValue::I64(i64::from_le_bytes(self.bytes()?)),
            12 => MetaValue::F64(f64::from_le_bytes(self.bytes()?)),
            other => return Err(LlmError::format(format!("metadata type {other}"))),
        })
    }

    fn array(&mut self, depth: u32) -> Result<MetaValue> {
        if depth >= MAX_DEPTH {
            return Err(LlmError::format("metadata arrays nest too deeply"));
        }
        let element_type = self.u32()?;
        let count = self.u64()?;
        if count > self.remaining {
            return Err(LlmError::format("array is longer than the file"));
        }
        let mut items = Vec::with_capacity(count.min(1 << 16) as usize);
        for _ in 0..count {
            items.push(self.value(element_type, depth + 1)?);
        }
        Ok(MetaValue::Array(items))
    }
}

#[derive(Debug, Clone)]
pub struct Gguf {
    pub version: u32,
    pub metadata: Vec<(String, MetaValue)>,
    pub tensors: Vec<TensorInfo>,
    pub alignment: u64,
    /// Absolute file offset of the tensor data section.
    pub data_offset: u64,
}

impl Gguf {
    pub fn read<R: Read>(reader: R, file_len: u64) -> Result<Self> {
        let mut c = Cursor {
            inner: reader,
            remaining: file_len,
            position: 0,
        };
        if c.bytes::<4>()? != MAGIC {
            return Err(LlmError::format("missing GGUF magic"));
        }
        let version = c.u32()?;
        if !(2..=3).contains(&version) {
            return Err(LlmError::Unsupported(format!("GGUF version {version}")));
        }
        let tensor_count = c.u64()?;
        let kv_count = c.u64()?;
        if tensor_count.saturating_mul(24) > c.remaining
            || kv_count.saturating_mul(13) > c.remaining
        {
            return Err(LlmError::format("declared counts exceed the file size"));
        }

        let mut metadata = Vec::with_capacity(kv_count as usize);
        for _ in 0..kv_count {
            let key = c.string()?;
            let type_id = c.u32()?;
            metadata.push((key, c.value(type_id, 0)?));
        }
        let alignment = metadata
            .iter()
            .find(|(k, _)| k == "general.alignment")
            .and_then(|(_, v)| v.as_u64())
            .unwrap_or(DEFAULT_ALIGNMENT);
        if alignment == 0 || !alignment.is_power_of_two() {
            return Err(LlmError::format("alignment is not a power of two"));
        }

        let mut tensors = Vec::with_capacity(tensor_count as usize);
        for _ in 0..tensor_count {
            tensors.push(read_tensor_info(&mut c)?);
        }
        let data_offset = c.position.div_ceil(alignment) * alignment;
        if data_offset > file_len {
            return Err(LlmError::format(
                "tensor data section starts past the end of the file",
            ));
        }
        let gguf = Self {
            version,
            metadata,
            tensors,
            alignment,
            data_offset,
        };
        gguf.validate_extents(file_len)?;
        Ok(gguf)
    }

    fn validate_extents(&self, file_len: u64) -> Result<()> {
        let available = file_len - self.data_offset;
        for t in &self.tensors {
            if !t.offset.is_multiple_of(self.alignment) {
                return Err(LlmError::format(format!("tensor {} is misaligned", t.name)));
            }
            if matches!(t.dtype, GgmlType::Other(_)) {
                continue;
            }
            let end = t
                .offset
                .checked_add(t.byte_len()?)
                .ok_or_else(|| LlmError::format("tensor extent overflows"))?;
            if end > available {
                return Err(LlmError::format(format!(
                    "tensor {} runs past the end of the file",
                    t.name
                )));
            }
        }
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Option<&MetaValue> {
        self.metadata.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn tensor(&self, name: &str) -> Option<&TensorInfo> {
        self.tensors.iter().find(|t| t.name == name)
    }

    pub fn read_tensor<R: Read + Seek>(
        &self,
        source: &mut R,
        info: &TensorInfo,
    ) -> Result<Vec<u8>> {
        let len =
            usize::try_from(info.byte_len()?).map_err(|_| LlmError::format("tensor too large"))?;
        source.seek(SeekFrom::Start(self.data_offset + info.offset))?;
        let mut buf = vec![0u8; len];
        source.read_exact(&mut buf)?;
        Ok(buf)
    }
}

fn read_tensor_info<R: Read>(c: &mut Cursor<R>) -> Result<TensorInfo> {
    let name = c.string()?;
    let n_dims = c.u32()?;
    if n_dims == 0 || n_dims > MAX_DIMS {
        return Err(LlmError::format(format!(
            "tensor {name} has {n_dims} dimensions"
        )));
    }
    let dims = (0..n_dims).map(|_| c.u64()).collect::<Result<Vec<_>>>()?;
    let dtype = GgmlType::from_id(c.u32()?);
    let offset = c.u64()?;
    Ok(TensorInfo {
        name,
        dims,
        dtype,
        offset,
    })
}
