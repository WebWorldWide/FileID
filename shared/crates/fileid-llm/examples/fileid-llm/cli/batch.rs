// SPDX-License-Identifier: Apache-2.0
//! `describe-batch`: many images with one prompt, one at a time (`--sequential`) or through the
//! continuous-batching path (`--batch N`), with per-phase totals for throughput comparisons.

use std::fs;
use std::path::Path;
use std::time::Instant;

use super::args::Args;
use super::describe::options;
use super::json_out::{Object, escape};
use super::session::{cpu_seconds, load_average};
use fileid_llm::batch::DescribeRequest;
use fileid_llm::error::Result;
use fileid_llm::runtime::Runtime;
use fileid_llm::vision::RgbImage;
use fileid_llm::vlm::{Description, ImagePlacement};

pub fn describe_batch(args: &Args) -> Result<String> {
    let started = Instant::now();
    let mut runtime = Runtime::load(
        Path::new(args.required("model")?),
        Path::new(args.required("mmproj")?),
        options(args)?,
    )?;
    let load_seconds = started.elapsed().as_secs_f64();
    let prompt = match args.optional("prompt-file") {
        Some(path) => fs::read_to_string(path)?,
        None => args.required("prompt")?.to_string(),
    };
    let max_tokens = args.number("max-tokens", 120)?;
    let placement = if args.flag("image-last") {
        ImagePlacement::AfterText
    } else {
        ImagePlacement::BeforeText
    };
    let pictures = args
        .required("images")?
        .split(',')
        .map(|path| RgbImage::from_ppm(&fs::read(path)?))
        .collect::<Result<Vec<_>>>()?;
    runtime.set_prefix_cache(!args.flag("no-prefix-cache"));
    let limit = args.number("batch", 1usize)?;
    let load_before = load_average();
    let cpu_before = cpu_seconds();
    let started = Instant::now();
    let results: Vec<Result<Description>> = if args.flag("sequential") {
        pictures
            .iter()
            .map(|picture| runtime.describe(picture, &prompt, max_tokens, placement))
            .collect()
    } else {
        let requests = pictures
            .into_iter()
            .map(|image| DescribeRequest {
                image,
                prompt: prompt.clone(),
                max_tokens,
                placement,
                cancelled: None,
            })
            .collect();
        runtime.describe_batch(requests, limit)
    };
    let wall = started.elapsed().as_secs_f64();
    let cpu = cpu_seconds() - cpu_before;
    let descriptions = results.into_iter().collect::<Result<Vec<_>>>()?;
    let sum = |f: fn(&Description) -> f64| descriptions.iter().map(f).sum::<f64>();
    let encode = sum(|d| d.timings.encode_seconds);
    let prefill = sum(|d| d.timings.prefill_seconds);
    let count = |f: fn(&Description) -> usize| descriptions.iter().map(f).sum::<usize>();
    let generated = count(|d| d.ids.len());
    let ids = descriptions
        .iter()
        .map(|d| {
            let list: Vec<String> = d.ids.iter().map(u32::to_string).collect();
            format!("[{}]", list.join(","))
        })
        .collect::<Vec<_>>()
        .join(",");
    let texts = descriptions
        .iter()
        .map(|d| escape(&d.text))
        .collect::<Vec<_>>()
        .join(",");
    Ok(Object::default()
        .raw("images", descriptions.len())
        .raw("batch", if args.flag("sequential") { 0 } else { limit })
        .raw("prefix_cache", !args.flag("no-prefix-cache"))
        .raw("prompt_tokens", count(|d| d.prompt_tokens))
        .raw("cached_tokens", count(|d| d.cached_tokens))
        .raw("generated_tokens", generated)
        .number("load_s", load_seconds)
        .number("wall_s", wall)
        .number("files_per_s", descriptions.len() as f64 / wall)
        .number("cpu_s", cpu)
        .number("encode_s", encode)
        .number("prefill_s", prefill)
        .number("decode_s", wall - encode - prefill)
        .number(
            "decode_tok_s",
            generated as f64 / (wall - encode - prefill).max(f64::EPSILON),
        )
        .number("load_average_before", load_before)
        .number("load_average_after", load_average())
        .raw("ids", format!("[{ids}]"))
        .raw("texts", format!("[{texts}]"))
        .finish())
}
