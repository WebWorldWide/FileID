//! The subset of `onnx.proto` FileID's models use: the main graph, its nodes and attributes,
//! initializers and the declared input and output types. Subgraph attributes are kept only as a
//! marker (no supported operator takes one) and external tensor data is refused.

use crate::error::{Result, bail, ensure};
use crate::proto::{Field, FileSource, Located, Reader, push_doubles, push_floats, push_ints};
use crate::tensor::{Data, Tensor, bf16_to_f32, checked_numel};

/// No tensor in a supported model comes near this; it bounds what a hostile header can ask for.
pub const MAX_ELEMENTS: usize = 1 << 31;

#[derive(Debug, Clone)]
pub struct Model {
    pub opset: i64,
    pub graph: Graph,
}

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub initializers: Vec<(String, Tensor)>,
    /// Large float initializers [`parse_model_file_lazy`] left on disk.
    pub lazy: Vec<(String, LazyTensor)>,
    pub inputs: Vec<ValueInfo>,
    pub outputs: Vec<ValueInfo>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Dim {
    Value(i64),
    Param(String),
    Unknown,
}

#[derive(Debug, Clone, Default)]
pub struct ValueInfo {
    pub name: String,
    pub elem_type: i64,
    pub dims: Option<Vec<Dim>>,
}

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub op_type: String,
    pub domain: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub attributes: Vec<Attribute>,
}

#[derive(Debug, Clone)]
pub struct Attribute {
    pub name: String,
    pub value: AttributeValue,
}

#[derive(Debug, Clone)]
pub enum AttributeValue {
    Float(f32),
    Int(i64),
    String(Vec<u8>),
    Tensor(Tensor),
    Floats(Vec<f32>),
    Ints(Vec<i64>),
    Strings(Vec<Vec<u8>>),
    Graph,
}

pub fn parse_model(bytes: &[u8]) -> Result<Model> {
    let mut reader = Reader::new(bytes);
    let mut graph = None;
    let mut opset = None;
    while let Some((number, field)) = reader.next_field()? {
        match number {
            7 => graph = Some(parse_graph(field.bytes()?)?),
            8 => opset_field(field.bytes()?, &mut opset)?,
            _ => {}
        }
    }
    let Some(graph) = graph else {
        bail!("ONNX: the model has no graph")
    };
    Ok(Model {
        opset: opset.unwrap_or(1),
        graph,
    })
}

/// [`parse_model`] reading from a file: tensor payloads are decoded straight from disk, so the
/// file is never held in memory next to its weights.
pub fn parse_model_file(path: &std::path::Path) -> Result<Model> {
    Ok(parse_model_file_lazy(path, u64::MAX)?.0)
}

/// [`parse_model_file`] leaving f32 and f16 initializers of at least `lazy_bytes` on disk (in
/// [`Graph::lazy`]), to be read through the returned file when a load pass needs them.
pub(crate) fn parse_model_file_lazy(path: &std::path::Path, lazy_bytes: u64) -> Result<(Model, FileSource)> {
    let mut src = FileSource::open(path)?;
    let (mut pos, end) = (0, src.len());
    let mut graph = None;
    let mut opset = None;
    while let Some((number, field)) = src.next_field(&mut pos, end)? {
        match (number, field) {
            (7, Located::Bytes { offset, len }) => graph = Some(parse_graph_file(&mut src, offset, len, lazy_bytes)?),
            (8, Located::Bytes { offset, len }) => opset_field(&src.read(offset, len)?, &mut opset)?,
            (7 | 8, _) => bail!("ONNX: field {number} must be a message"),
            _ => {}
        }
    }
    let Some(graph) = graph else {
        bail!("ONNX: the model has no graph")
    };
    Ok((
        Model {
            opset: opset.unwrap_or(1),
            graph,
        },
        src,
    ))
}

fn opset_field(bytes: &[u8], opset: &mut Option<i64>) -> Result<()> {
    let (domain, version) = parse_opset(bytes)?;
    if domain.is_empty() || domain == "ai.onnx" {
        *opset = Some(version);
    }
    Ok(())
}

fn parse_opset(bytes: &[u8]) -> Result<(String, i64)> {
    let mut reader = Reader::new(bytes);
    let (mut domain, mut version) = (String::new(), 0);
    while let Some((number, field)) = reader.next_field()? {
        match number {
            1 => domain = field.string()?,
            2 => version = field.int()?,
            _ => {}
        }
    }
    Ok((domain, version))
}

fn parse_graph(bytes: &[u8]) -> Result<Graph> {
    let mut reader = Reader::new(bytes);
    let mut graph = Graph::default();
    while let Some((number, field)) = reader.next_field()? {
        if number == 5 {
            graph.initializers.push(parse_tensor(field.bytes()?)?);
        } else {
            graph_field(&mut graph, number, field)?;
        }
    }
    Ok(graph)
}

fn parse_graph_file(src: &mut FileSource, offset: u64, len: u64, lazy_bytes: u64) -> Result<Graph> {
    let mut graph = Graph::default();
    let (mut pos, end) = (offset, offset + len);
    while let Some((number, field)) = src.next_field(&mut pos, end)? {
        match field {
            Located::Bytes { offset, len } if number == 5 => match parse_tensor_file(src, offset, len, lazy_bytes)? {
                (name, Initializer::Read(t)) => graph.initializers.push((name, t)),
                (name, Initializer::Lazy(t)) => graph.lazy.push((name, t)),
            },
            Located::Bytes { offset, len } if matches!(number, 1 | 11 | 12 | 15) => {
                graph_field(&mut graph, number, Field::Bytes(&src.read(offset, len)?))?
            }
            Located::Value(value) => graph_field(&mut graph, number, value)?,
            Located::Bytes { .. } => {}
        }
    }
    Ok(graph)
}

fn graph_field(graph: &mut Graph, number: u32, field: Field<'_>) -> Result<()> {
    match number {
        1 => graph.nodes.push(parse_node(field.bytes()?)?),
        11 => graph.inputs.push(parse_value_info(field.bytes()?)?),
        12 => graph.outputs.push(parse_value_info(field.bytes()?)?),
        15 => bail!("ONNX: sparse initializers are not supported"),
        _ => {}
    }
    Ok(())
}

fn parse_node(bytes: &[u8]) -> Result<Node> {
    let mut reader = Reader::new(bytes);
    let mut node = Node::default();
    while let Some((number, field)) = reader.next_field()? {
        match number {
            1 => node.inputs.push(field.string()?),
            2 => node.outputs.push(field.string()?),
            3 => node.name = field.string()?,
            4 => node.op_type = field.string()?,
            5 => node.attributes.push(parse_attribute(field.bytes()?)?),
            7 => node.domain = field.string()?,
            _ => {}
        }
    }
    Ok(node)
}

fn parse_attribute(bytes: &[u8]) -> Result<Attribute> {
    let mut reader = Reader::new(bytes);
    let mut name = String::new();
    let mut kind = 0;
    let (mut f, mut i, mut s, mut t, mut graph) = (None, None, None, None, false);
    let (mut floats, mut ints, mut strings) = (Vec::new(), Vec::new(), Vec::new());
    while let Some((number, field)) = reader.next_field()? {
        match number {
            1 => name = field.string()?,
            2 => f = Some(field.float()?),
            3 => i = Some(field.int()?),
            4 => s = Some(field.bytes()?.to_vec()),
            5 => t = Some(parse_tensor(field.bytes()?)?.1.widened()),
            6 | 11 => graph = true,
            7 => push_floats(field, &mut floats)?,
            8 => push_ints(field, &mut ints)?,
            9 => strings.push(field.bytes()?.to_vec()),
            20 => kind = field.int()?,
            _ => {}
        }
    }
    let value = match kind {
        1 => AttributeValue::Float(f.unwrap_or(0.0)),
        2 => AttributeValue::Int(i.unwrap_or(0)),
        3 => AttributeValue::String(s.unwrap_or_default()),
        4 => match t {
            Some(t) => AttributeValue::Tensor(t),
            None => bail!("ONNX: attribute {name} has no tensor"),
        },
        5 | 10 => AttributeValue::Graph,
        6 => AttributeValue::Floats(floats),
        7 => AttributeValue::Ints(ints),
        8 => AttributeValue::Strings(strings),
        _ if graph => AttributeValue::Graph,
        _ => match (f, i, s, t) {
            (Some(f), ..) => AttributeValue::Float(f),
            (_, Some(i), ..) => AttributeValue::Int(i),
            (_, _, Some(s), _) => AttributeValue::String(s),
            (_, _, _, Some(t)) => AttributeValue::Tensor(t),
            _ if !floats.is_empty() => AttributeValue::Floats(floats),
            _ if !strings.is_empty() => AttributeValue::Strings(strings),
            _ => AttributeValue::Ints(ints),
        },
    };
    Ok(Attribute { name, value })
}

fn parse_value_info(bytes: &[u8]) -> Result<ValueInfo> {
    let mut reader = Reader::new(bytes);
    let mut info = ValueInfo::default();
    while let Some((number, field)) = reader.next_field()? {
        match number {
            1 => info.name = field.string()?,
            2 => {
                let mut type_reader = Reader::new(field.bytes()?);
                while let Some((number, field)) = type_reader.next_field()? {
                    if number == 1 {
                        parse_tensor_type(field.bytes()?, &mut info)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(info)
}

fn parse_tensor_type(bytes: &[u8], info: &mut ValueInfo) -> Result<()> {
    let mut reader = Reader::new(bytes);
    while let Some((number, field)) = reader.next_field()? {
        match number {
            1 => info.elem_type = field.int()?,
            2 => {
                let mut dims = Vec::new();
                let mut shape = Reader::new(field.bytes()?);
                while let Some((number, field)) = shape.next_field()? {
                    if number != 1 {
                        continue;
                    }
                    let mut dim = Dim::Unknown;
                    let mut dim_reader = Reader::new(field.bytes()?);
                    while let Some((number, field)) = dim_reader.next_field()? {
                        match number {
                            1 => dim = Dim::Value(field.int()?),
                            2 => dim = Dim::Param(field.string()?),
                            _ => {}
                        }
                    }
                    dims.push(dim);
                }
                info.dims = Some(dims);
            }
            _ => {}
        }
    }
    Ok(())
}

pub const FLOAT: i64 = 1;
pub const UINT8: i64 = 2;
pub const INT8: i64 = 3;
pub const UINT16: i64 = 4;
pub const INT16: i64 = 5;
pub const INT32: i64 = 6;
pub const INT64: i64 = 7;
pub const BOOL: i64 = 9;
pub const FLOAT16: i64 = 10;
pub const DOUBLE: i64 = 11;
pub const UINT32: i64 = 12;
pub const UINT64: i64 = 13;
pub const BFLOAT16: i64 = 16;

/// Width in bytes of an element of `data_type` in `raw_data`.
fn element_size(data_type: i64) -> Result<usize> {
    Ok(match data_type {
        UINT8 | INT8 | BOOL => 1,
        UINT16 | INT16 | FLOAT16 | BFLOAT16 => 2,
        FLOAT | INT32 | UINT32 => 4,
        INT64 | DOUBLE | UINT64 => 8,
        other => bail!("ONNX: tensor element type {other} is not supported"),
    })
}

#[derive(Default)]
struct TensorFields {
    dims: Vec<i64>,
    data_type: i64,
    name: String,
    floats: Vec<f32>,
    ints: Vec<i64>,
    doubles: Vec<f64>,
    external: bool,
}

impl TensorFields {
    /// Every field but `raw_data` (9), which the caller locates.
    fn field(&mut self, number: u32, field: Field<'_>) -> Result<()> {
        match number {
            1 => push_ints(field, &mut self.dims)?,
            2 => self.data_type = field.int()?,
            3 => bail!("ONNX: segmented tensors are not supported"),
            4 => push_floats(field, &mut self.floats)?,
            5 | 7 | 11 => push_ints(field, &mut self.ints)?,
            8 => self.name = field.string()?,
            10 => push_doubles(field, &mut self.doubles)?,
            13 => self.external = true,
            14 => self.external |= field.int()? == 1,
            _ => {}
        }
        Ok(())
    }

    fn shape(&self) -> Result<(Vec<usize>, usize)> {
        let name = &self.name;
        ensure!(
            !self.external,
            "ONNX: tensor {name:?} keeps its data in an external file, which is not supported"
        );
        let mut shape = Vec::with_capacity(self.dims.len());
        for &d in &self.dims {
            ensure!(d >= 0, "ONNX: tensor {name:?} has a negative dimension");
            shape.push(usize::try_from(d).map_err(|_| crate::error::Error::new("ONNX: dimension overflow"))?);
        }
        let count = checked_numel(&shape, MAX_ELEMENTS)?;
        Ok((shape, count))
    }

    /// Checks that `raw_len` bytes are exactly the tensor's payload and returns an empty buffer
    /// sized for it.
    fn raw_target(&self, count: usize, raw_len: u64) -> Result<Data> {
        let size = element_size(self.data_type)?;
        ensure!(
            raw_len == (count * size) as u64,
            "ONNX: tensor {:?} has {raw_len} data bytes for {count} elements of {size} bytes",
            self.name
        );
        Ok(match self.data_type {
            FLOAT16 => Data::F16(Vec::with_capacity(count)),
            FLOAT | BFLOAT16 | DOUBLE => Data::F32(Vec::with_capacity(count)),
            BOOL => Data::Bool(Vec::with_capacity(count)),
            _ => Data::I64(Vec::with_capacity(count)),
        })
    }

    fn typed_values(self, count: usize) -> Result<Data> {
        let data = match self.data_type {
            FLOAT => Data::F32(self.floats),
            DOUBLE => Data::F32(self.doubles.iter().map(|v| *v as f32).collect()),
            FLOAT16 => Data::F16(self.ints.iter().map(|v| *v as u16).collect()),
            BFLOAT16 => Data::F32(self.ints.iter().map(|v| bf16_to_f32(*v as u16)).collect()),
            BOOL => Data::Bool(self.ints.iter().map(|v| *v != 0).collect()),
            INT32 => Data::I64(self.ints.iter().map(|v| i64::from(*v as i32)).collect()),
            INT8 => Data::I64(self.ints.iter().map(|v| i64::from(*v as i8)).collect()),
            INT16 => Data::I64(self.ints.iter().map(|v| i64::from(*v as i16)).collect()),
            UINT8 | UINT16 | UINT32 | INT64 | UINT64 => Data::I64(self.ints),
            other => bail!("ONNX: tensor element type {other} is not supported"),
        };
        ensure!(
            data.len() == count,
            "ONNX: tensor {:?} has {} values for {count} elements",
            self.name,
            data.len()
        );
        Ok(data)
    }
}

pub fn parse_tensor(bytes: &[u8]) -> Result<(String, Tensor)> {
    let mut reader = Reader::new(bytes);
    let mut fields = TensorFields::default();
    let mut raw: Option<&[u8]> = None;
    while let Some((number, field)) = reader.next_field()? {
        if number == 9 {
            raw = Some(field.bytes()?);
        } else {
            fields.field(number, field)?;
        }
    }
    let (shape, count) = fields.shape()?;
    let name = fields.name.clone();
    let data = match raw {
        Some(raw) => {
            let mut data = fields.raw_target(count, raw.len() as u64)?;
            decode_raw(fields.data_type, raw, &mut data)?;
            data
        }
        None => fields.typed_values(count)?,
    };
    Ok((name, Tensor { shape, data }))
}

/// An f32 or f16 initializer whose raw payload is still in the file.
#[derive(Debug, Clone)]
pub struct LazyTensor {
    pub shape: Vec<usize>,
    data_type: i64,
    count: usize,
    offset: u64,
    len: u64,
}

impl LazyTensor {
    pub fn is_half(&self) -> bool {
        self.data_type == FLOAT16
    }

    /// Reads the values into `buffer`, which keeps its allocation when it already holds this
    /// tensor's element type; the result equals what [`parse_model_file`] reads.
    pub(crate) fn read(&self, src: &mut FileSource, buffer: &mut Data) -> Result<()> {
        match (self.data_type, &mut *buffer) {
            (FLOAT, Data::F32(v)) => {
                v.clear();
                v.reserve_exact(self.count);
            }
            (FLOAT16, Data::F16(v)) => {
                v.clear();
                v.reserve_exact(self.count);
            }
            (FLOAT, _) => *buffer = Data::F32(Vec::with_capacity(self.count)),
            _ => *buffer = Data::F16(Vec::with_capacity(self.count)),
        }
        read_raw(src, self.data_type, self.offset, self.len, buffer)
    }
}

impl LazyTensor {
    /// Reads stored elements `start..start + out.len()` of an f32 tensor through `bytes`.
    pub(crate) fn read_f32(
        &self,
        src: &mut FileSource,
        start: usize,
        out: &mut [f32],
        bytes: &mut Vec<u8>,
    ) -> Result<()> {
        ensure!(self.data_type == FLOAT, "ONNX: tensor is not f32");
        self.read_bytes(src, start, out.len(), 4, bytes)?;
        for (v, c) in out.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *v = f32::from_le_bytes(*c);
        }
        Ok(())
    }

    /// [`LazyTensor::read_f32`] for an f16 tensor, as half bits.
    pub(crate) fn read_half(
        &self,
        src: &mut FileSource,
        start: usize,
        out: &mut [u16],
        bytes: &mut Vec<u8>,
    ) -> Result<()> {
        ensure!(self.data_type == FLOAT16, "ONNX: tensor is not f16");
        self.read_bytes(src, start, out.len(), 2, bytes)?;
        for (v, c) in out.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *v = u16::from_le_bytes(*c);
        }
        Ok(())
    }

    fn read_bytes(
        &self,
        src: &mut FileSource,
        start: usize,
        count: usize,
        size: usize,
        bytes: &mut Vec<u8>,
    ) -> Result<()> {
        ensure!(
            start.checked_add(count).is_some_and(|end| end <= self.count),
            "ONNX: read past the end of a tensor"
        );
        bytes.resize(count * size, 0);
        src.read_into(self.offset + (start * size) as u64, bytes)
    }
}

enum Initializer {
    Read(Tensor),
    Lazy(LazyTensor),
}

fn read_raw(src: &mut FileSource, data_type: i64, offset: u64, len: u64, data: &mut Data) -> Result<()> {
    let size = element_size(data_type)?;
    let mut chunk = vec![0u8; len.min(1 << 20) as usize];
    let mut done = 0u64;
    while done < len {
        let take = (len - done).min(chunk.len() as u64) as usize;
        src.read_into(offset + done, &mut chunk[..take])?;
        debug_assert_eq!(take % size, 0);
        decode_raw(data_type, &chunk[..take], data)?;
        done += take as u64;
    }
    Ok(())
}

fn parse_tensor_file(src: &mut FileSource, offset: u64, len: u64, lazy_bytes: u64) -> Result<(String, Initializer)> {
    let mut fields = TensorFields::default();
    let mut raw = None;
    let (mut pos, end) = (offset, offset + len);
    while let Some((number, field)) = src.next_field(&mut pos, end)? {
        match field {
            Located::Bytes { offset, len } if number == 9 => raw = Some((offset, len)),
            Located::Bytes { offset, len } => fields.field(number, Field::Bytes(&src.read(offset, len)?))?,
            Located::Value(value) => fields.field(number, value)?,
        }
    }
    let (shape, count) = fields.shape()?;
    let name = fields.name.clone();
    let data = match raw {
        Some((offset, len)) => {
            if len >= lazy_bytes && matches!(fields.data_type, FLOAT | FLOAT16) {
                let size = element_size(fields.data_type)?;
                ensure!(
                    len == (count * size) as u64,
                    "ONNX: tensor {name:?} has {len} data bytes for {count} elements of {size} bytes"
                );
                ensure!(
                    offset.checked_add(len).is_some_and(|end| end <= src.len()),
                    "protobuf: read past the end of the file"
                );
                let lazy = LazyTensor {
                    shape,
                    data_type: fields.data_type,
                    count,
                    offset,
                    len,
                };
                return Ok((name, Initializer::Lazy(lazy)));
            }
            let mut data = fields.raw_target(count, len)?;
            read_raw(src, fields.data_type, offset, len, &mut data)?;
            data
        }
        None => fields.typed_values(count)?,
    };
    Ok((name, Initializer::Read(Tensor { shape, data })))
}

/// Appends the little-endian `raw` elements to `out`, which [`TensorFields::raw_target`] typed.
fn decode_raw(data_type: i64, raw: &[u8], out: &mut Data) -> Result<()> {
    let u16s = || raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]]));
    match (data_type, out) {
        (FLOAT, Data::F32(v)) => v.extend(raw.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c))),
        (FLOAT16, Data::F16(v)) => v.extend(u16s()),
        (BFLOAT16, Data::F32(v)) => v.extend(u16s().map(bf16_to_f32)),
        (DOUBLE, Data::F32(v)) => v.extend(raw.as_chunks::<8>().0.iter().map(|c| f64::from_le_bytes(*c) as f32)),
        (INT64 | UINT64, Data::I64(v)) => v.extend(raw.as_chunks::<8>().0.iter().map(|c| i64::from_le_bytes(*c))),
        (INT32, Data::I64(v)) => v.extend(raw.as_chunks::<4>().0.iter().map(|c| i64::from(i32::from_le_bytes(*c)))),
        (UINT32, Data::I64(v)) => v.extend(raw.as_chunks::<4>().0.iter().map(|c| i64::from(u32::from_le_bytes(*c)))),
        (INT16, Data::I64(v)) => v.extend(
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|c| i64::from(i16::from_le_bytes([c[0], c[1]]))),
        ),
        (UINT16, Data::I64(v)) => v.extend(u16s().map(i64::from)),
        (INT8, Data::I64(v)) => v.extend(raw.iter().map(|b| i64::from(*b as i8))),
        (UINT8, Data::I64(v)) => v.extend(raw.iter().map(|b| i64::from(*b))),
        (BOOL, Data::Bool(v)) => v.extend(raw.iter().map(|b| *b != 0)),
        (other, _) => bail!("ONNX: tensor element type {other} is not supported"),
    }
    Ok(())
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&AttributeValue> {
        self.attributes.iter().find(|a| a.name == name).map(|a| &a.value)
    }

    pub fn int(&self, name: &str, default: i64) -> Result<i64> {
        match self.attr(name) {
            None => Ok(default),
            Some(AttributeValue::Int(v)) => Ok(*v),
            Some(_) => bail!("{} {:?}: attribute {name} is not an integer", self.op_type, self.name),
        }
    }

    pub fn float(&self, name: &str, default: f32) -> Result<f32> {
        match self.attr(name) {
            None => Ok(default),
            Some(AttributeValue::Float(v)) => Ok(*v),
            Some(AttributeValue::Int(v)) => Ok(*v as f32),
            Some(_) => bail!("{} {:?}: attribute {name} is not a float", self.op_type, self.name),
        }
    }

    pub fn ints(&self, name: &str) -> Result<Option<Vec<i64>>> {
        match self.attr(name) {
            None => Ok(None),
            Some(AttributeValue::Ints(v)) => Ok(Some(v.clone())),
            Some(AttributeValue::Int(v)) => Ok(Some(vec![*v])),
            Some(_) => bail!(
                "{} {:?}: attribute {name} is not a list of integers",
                self.op_type,
                self.name
            ),
        }
    }

    pub fn floats(&self, name: &str) -> Result<Option<Vec<f32>>> {
        match self.attr(name) {
            None => Ok(None),
            Some(AttributeValue::Floats(v)) => Ok(Some(v.clone())),
            Some(_) => bail!(
                "{} {:?}: attribute {name} is not a list of floats",
                self.op_type,
                self.name
            ),
        }
    }

    pub fn string(&self, name: &str) -> Result<Option<String>> {
        match self.attr(name) {
            None => Ok(None),
            Some(AttributeValue::String(v)) => Ok(Some(String::from_utf8_lossy(v).into_owned())),
            Some(_) => bail!("{} {:?}: attribute {name} is not a string", self.op_type, self.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: u32, wire: u8) -> u8 {
        ((number << 3) as u8) | wire
    }

    fn message(number: u32, body: &[u8]) -> Vec<u8> {
        let mut out = vec![key(number, 2), body.len() as u8];
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn raw_tensor_sizes_must_match_their_shape() {
        let mut ok = vec![key(1, 0), 2, key(2, 0), FLOAT as u8];
        ok.extend(message(9, &[0; 8]));
        let (_, tensor) = parse_tensor(&ok).unwrap();
        assert_eq!(tensor.shape, [2]);
        let mut short = vec![key(1, 0), 3, key(2, 0), FLOAT as u8];
        short.extend(message(9, &[0; 8]));
        assert!(parse_tensor(&short).is_err());
        let huge = [
            key(1, 0),
            0xff,
            0xff,
            0xff,
            0xff,
            0x0f,
            key(1, 0),
            0xff,
            0xff,
            0xff,
            0xff,
            0x0f,
            key(2, 0),
            1,
        ];
        assert!(
            parse_tensor(&huge).is_err(),
            "declared sizes past the cap fail before any allocation"
        );
        let negative = [
            key(1, 0),
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
            0x01,
            key(2, 0),
            1,
        ];
        assert!(parse_tensor(&negative).is_err());
    }

    #[test]
    fn half_tensors_keep_their_bits_and_widen_exactly() {
        let mut bytes = vec![key(1, 0), 2, key(2, 0), FLOAT16 as u8];
        bytes.extend(message(9, &[0x00, 0x3c, 0x00, 0xc0]));
        let (_, tensor) = parse_tensor(&bytes).unwrap();
        assert_eq!(tensor.data, Data::F16(vec![0x3c00, 0xc000]));
        assert!(tensor.as_f32().is_err(), "operators never see half storage");
        assert_eq!(tensor.widened().as_f32().unwrap(), [1.0, -2.0]);
    }

    #[test]
    fn a_model_without_a_graph_is_an_error() {
        assert!(parse_model(&[]).is_err());
        assert!(parse_model(&[key(8, 2), 2, key(2, 0), 13]).is_err());
    }
}
