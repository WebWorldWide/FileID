//! Stream filter chains (ISO 32000-1 section 7.4).

pub mod ascii;
pub mod inflate;
pub mod lzw;
pub mod predictor;

use crate::error::{PdfError, Result};
use crate::object::{Dict, Object};

/// One entry of a stream's `/Filter` array with its resolved `/DecodeParms`.
#[derive(Debug, Clone, PartialEq)]
pub struct FilterSpec {
    pub name: Vec<u8>,
    pub params: Option<Dict>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decoded {
    Data(Vec<u8>),
    /// The chain reached an image codec this crate does not decode; the caller may hand the bytes on.
    Image {
        filter: Vec<u8>,
        bytes: Vec<u8>,
    },
}

pub fn decode_chain(raw: &[u8], chain: &[FilterSpec], max_out: usize) -> Result<Decoded> {
    if chain.is_empty() {
        return Ok(Decoded::Data(raw.to_vec()));
    }
    let mut owned: Vec<u8> = Vec::new();
    for (idx, spec) in chain.iter().enumerate() {
        let input: &[u8] = if idx == 0 { raw } else { &owned };
        owned = match spec.name.as_slice() {
            b"FlateDecode" | b"Fl" => with_predictor(inflate::inflate(input, max_out)?.data, spec)?,
            b"LZWDecode" | b"LZW" => {
                let early = spec
                    .params
                    .as_ref()
                    .and_then(|p| p.int("EarlyChange"))
                    .unwrap_or(1)
                    != 0;
                with_predictor(lzw::decode(input, early, max_out)?, spec)?
            }
            b"ASCII85Decode" | b"A85" => ascii::ascii85(input)?,
            b"ASCIIHexDecode" | b"AHx" => ascii::ascii_hex(input),
            b"RunLengthDecode" | b"RL" => ascii::run_length(input, max_out)?,
            b"Crypt" => input.to_vec(),
            b"DCTDecode" | b"DCT" | b"JPXDecode" | b"CCITTFaxDecode" | b"CCF" | b"JBIG2Decode" => {
                return Ok(Decoded::Image {
                    filter: spec.name.clone(),
                    bytes: input.to_vec(),
                });
            }
            _ => return Err(PdfError::Unsupported("unknown stream filter")),
        };
        if owned.len() > max_out {
            return Err(PdfError::LimitExceeded("decoded stream size"));
        }
    }
    Ok(Decoded::Data(owned))
}

fn with_predictor(data: Vec<u8>, spec: &FilterSpec) -> Result<Vec<u8>> {
    let Some(params) = &spec.params else {
        return Ok(data);
    };
    let get = |key: &str, default: usize| {
        params
            .int(key)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(default)
    };
    let p = predictor::Params {
        predictor: params.int("Predictor").unwrap_or(1),
        colors: get("Colors", 1),
        bits_per_component: get("BitsPerComponent", 8),
        columns: get("Columns", 1),
    };
    predictor::apply(data, p)
}

/// Reads `/Filter` and `/DecodeParms` from a stream dictionary. `resolve` follows indirect references.
pub fn chain_from_dict(dict: &Dict, resolve: &dyn Fn(&Object) -> Object) -> Vec<FilterSpec> {
    let filter = dict
        .get("Filter")
        .or_else(|| dict.get("F"))
        .map(resolve)
        .unwrap_or_default();
    let parms = dict
        .get("DecodeParms")
        .or_else(|| dict.get("DP"))
        .map(resolve)
        .unwrap_or_default();
    let names: Vec<Object> = match filter {
        Object::Name(n) => vec![Object::Name(n)],
        Object::Array(items) => items.iter().map(resolve).collect(),
        _ => Vec::new(),
    };
    let parm_list: Vec<Object> = match parms {
        Object::Array(items) => items.iter().map(resolve).collect(),
        d @ Object::Dict(_) => vec![d],
        _ => Vec::new(),
    };
    names
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let name = n.as_name()?.to_vec();
            let params = parm_list.get(i).and_then(Object::as_dict).cloned();
            Some(FilterSpec { name, params })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::deflate::compress_to_vec_zlib;

    fn spec(name: &str) -> FilterSpec {
        FilterSpec {
            name: name.as_bytes().to_vec(),
            params: None,
        }
    }

    #[test]
    fn chains_apply_in_listed_order() {
        let flate = compress_to_vec_zlib(b"hello chain", 6);
        let hex: String = flate.iter().map(|b| format!("{b:02x}")).collect();
        let got = decode_chain(
            hex.as_bytes(),
            &[spec("ASCIIHexDecode"), spec("FlateDecode")],
            1000,
        )
        .unwrap();
        assert_eq!(got, Decoded::Data(b"hello chain".to_vec()));
    }

    #[test]
    fn dct_is_handed_back_not_decoded() {
        let got = decode_chain(&[0xFF, 0xD8], &[spec("DCTDecode")], 100).unwrap();
        assert_eq!(
            got,
            Decoded::Image {
                filter: b"DCTDecode".to_vec(),
                bytes: vec![0xFF, 0xD8]
            }
        );
    }

    #[test]
    fn unknown_filters_are_unsupported() {
        assert!(matches!(
            decode_chain(b"x", &[spec("Nope")], 100),
            Err(PdfError::Unsupported(_))
        ));
    }

    #[test]
    fn ascii85_group_above_the_32_bit_range_is_an_error() {
        assert_eq!(
            decode_chain(b"s8W-!~>", &[spec("ASCII85Decode")], 100).unwrap(),
            Decoded::Data(vec![0xFF; 4])
        );
        assert!(decode_chain(b"s8W-\"~>", &[spec("ASCII85Decode")], 100).is_err());
        assert!(decode_chain(b"uuuuu~>", &[spec("ASCII85Decode")], 100).is_err());
    }

    #[test]
    fn size_cap_applies_to_each_stage() {
        let bomb = compress_to_vec_zlib(&vec![0u8; 1 << 20], 9);
        assert!(decode_chain(&bomb, &[spec("FlateDecode")], 1000).is_err());
    }

    #[test]
    fn chain_reads_names_and_parameters() {
        let mut parms = Dict::default();
        parms.insert(b"Predictor".to_vec(), Object::Int(12));
        let mut dict = Dict::default();
        dict.insert(
            b"Filter".to_vec(),
            Object::Array(vec![Object::Name(b"FlateDecode".to_vec())]),
        );
        dict.insert(
            b"DecodeParms".to_vec(),
            Object::Array(vec![Object::Dict(parms)]),
        );
        let chain = chain_from_dict(&dict, &|o| o.clone());
        assert_eq!(chain.len(), 1);
        assert_eq!(
            chain[0].params.as_ref().and_then(|p| p.int("Predictor")),
            Some(12)
        );
    }

    #[test]
    fn flate_with_png_predictor_round_trips() {
        let raw = [2u8, 1, 1, 1, 2, 1, 1, 1];
        let packed = compress_to_vec_zlib(&raw, 6);
        let mut params = Dict::default();
        params.insert(b"Predictor".to_vec(), Object::Int(15));
        params.insert(b"Columns".to_vec(), Object::Int(3));
        let chain = [FilterSpec {
            name: b"FlateDecode".to_vec(),
            params: Some(params),
        }];
        assert_eq!(
            decode_chain(&packed, &chain, 100).unwrap(),
            Decoded::Data(vec![1, 1, 1, 2, 2, 2])
        );
    }
}
