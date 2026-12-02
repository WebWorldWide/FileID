// SPDX-License-Identifier: Apache-2.0
use std::io::Write;

use super::types::{GgmlType, MetaValue};
use super::{DEFAULT_ALIGNMENT, MAGIC};
use crate::error::{LlmError, Result};

#[derive(Debug, Clone)]
pub struct TensorDesc {
    pub name: String,
    pub dims: Vec<u64>,
    pub dtype: GgmlType,
}

fn put_string<W: Write>(w: &mut W, s: &str) -> Result<()> {
    w.write_all(&(s.len() as u64).to_le_bytes())?;
    w.write_all(s.as_bytes())?;
    Ok(())
}

fn type_id(v: &MetaValue) -> u32 {
    match v {
        MetaValue::U8(_) => 0,
        MetaValue::I8(_) => 1,
        MetaValue::U16(_) => 2,
        MetaValue::I16(_) => 3,
        MetaValue::U32(_) => 4,
        MetaValue::I32(_) => 5,
        MetaValue::F32(_) => 6,
        MetaValue::Bool(_) => 7,
        MetaValue::Str(_) => 8,
        MetaValue::Array(_) => 9,
        MetaValue::U64(_) => 10,
        MetaValue::I64(_) => 11,
        MetaValue::F64(_) => 12,
    }
}

fn put_value<W: Write>(w: &mut W, v: &MetaValue) -> Result<()> {
    match v {
        MetaValue::U8(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::I8(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::U16(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::I16(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::U32(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::I32(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::F32(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::Bool(x) => w.write_all(&[u8::from(*x)])?,
        MetaValue::Str(s) => put_string(w, s)?,
        MetaValue::U64(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::I64(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::F64(x) => w.write_all(&x.to_le_bytes())?,
        MetaValue::Array(items) => {
            let element = items.first().map_or(4, type_id);
            if items.iter().any(|i| type_id(i) != element) {
                return Err(LlmError::format("array elements must share one type"));
            }
            w.write_all(&element.to_le_bytes())?;
            w.write_all(&(items.len() as u64).to_le_bytes())?;
            for item in items {
                put_value(w, item)?;
            }
        }
    }
    Ok(())
}

/// Writes a GGUF v3 file, pulling each tensor's bytes from `data` in order so that
/// large models never have to be held in memory at once.
pub fn write_gguf<W: Write>(
    mut w: W,
    metadata: &[(String, MetaValue)],
    tensors: &[TensorDesc],
    mut data: impl FnMut(usize) -> Result<Vec<u8>>,
) -> Result<()> {
    let alignment = DEFAULT_ALIGNMENT;
    let mut header_len = 4u64 + 4 + 8 + 8;
    let mut header = Vec::new();
    for (key, value) in metadata {
        put_string(&mut header, key)?;
        header.extend_from_slice(&type_id(value).to_le_bytes());
        put_value(&mut header, value)?;
    }
    let mut offset = 0u64;
    let mut offsets = Vec::with_capacity(tensors.len());
    for t in tensors {
        put_string(&mut header, &t.name)?;
        header.extend_from_slice(&(t.dims.len() as u32).to_le_bytes());
        for d in &t.dims {
            header.extend_from_slice(&d.to_le_bytes());
        }
        header.extend_from_slice(&t.dtype.id().to_le_bytes());
        header.extend_from_slice(&offset.to_le_bytes());
        offsets.push(offset);
        let info = super::TensorInfo {
            name: t.name.clone(),
            dims: t.dims.clone(),
            dtype: t.dtype,
            offset,
        };
        offset = (offset + info.byte_len()?).div_ceil(alignment) * alignment;
    }
    header_len += header.len() as u64;

    w.write_all(&MAGIC)?;
    w.write_all(&3u32.to_le_bytes())?;
    w.write_all(&(tensors.len() as u64).to_le_bytes())?;
    w.write_all(&(metadata.len() as u64).to_le_bytes())?;
    w.write_all(&header)?;
    write_padding(&mut w, header_len, alignment)?;

    for (index, t) in tensors.iter().enumerate() {
        let bytes = data(index)?;
        let expected = super::TensorInfo {
            name: t.name.clone(),
            dims: t.dims.clone(),
            dtype: t.dtype,
            offset: offsets[index],
        }
        .byte_len()?;
        if bytes.len() as u64 != expected {
            return Err(LlmError::Shape(format!(
                "tensor {} supplied {} bytes, expected {expected}",
                t.name,
                bytes.len()
            )));
        }
        w.write_all(&bytes)?;
        write_padding(&mut w, expected, alignment)?;
    }
    Ok(())
}

fn write_padding<W: Write>(w: &mut W, written: u64, alignment: u64) -> Result<()> {
    let pad = written.div_ceil(alignment) * alignment - written;
    w.write_all(&vec![0u8; pad as usize])?;
    Ok(())
}
