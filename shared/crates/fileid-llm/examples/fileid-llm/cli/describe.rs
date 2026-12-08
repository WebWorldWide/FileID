// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::io::BufReader;
use std::path::Path;
use std::time::Instant;

use super::args::Args;
use super::json_out::Object;
use super::session::load_average;
use fileid_llm::error::{LlmError, Result};
use fileid_llm::gemma_vlm::GemmaVlm;
use fileid_llm::gguf::Gguf;
use fileid_llm::kernel::Isa;
use fileid_llm::runtime::Runtime;
use fileid_llm::vision::{ImageEmbeddings, ImageLimits, RgbImage, VisionEncoder, preprocess};
use fileid_llm::vlm::{ImagePlacement, Vlm, VlmOptions};
use fileid_llm::vulkan::{Context, DeviceInfo};

pub(super) fn options(args: &Args) -> Result<VlmOptions> {
    let isa = match args.optional("isa") {
        None => None,
        Some("scalar") => Some(Isa::Scalar),
        #[cfg(target_arch = "aarch64")]
        Some("neon") => Some(Isa::Neon),
        #[cfg(target_arch = "x86_64")]
        Some("avx2") => Some(Isa::Avx2),
        #[cfg(target_arch = "x86_64")]
        Some("avxvnni") => Some(Isa::AvxVnni),
        #[cfg(target_arch = "x86_64")]
        Some("avx512vnni") => Some(Isa::Avx512Vnni),
        Some(other) => return Err(LlmError::Unsupported(format!("--isa {other}"))),
    };
    let defaults = ImageLimits::default();
    Ok(VlmOptions {
        threads: args.number("threads", 4)?,
        isa,
        limits: ImageLimits {
            min_tokens: args.number("image-min-tokens", defaults.min_tokens)?,
            max_tokens: args.number("image-max-tokens", defaults.max_tokens)?,
        },
        llama_attention: !args.flag("fast-attention")
            && (args.flag("llama-attention") || fileid_llm::vlm::llama_arithmetic_is_native()),
        vulkan: args.flag("vulkan"),
        metal: args.flag("metal"),
    })
}

fn load(args: &Args) -> Result<(Vlm, f64)> {
    let started = Instant::now();
    let vlm = Vlm::load(
        Path::new(args.required("model")?),
        Path::new(args.required("mmproj")?),
        options(args)?,
    )?;
    Ok((vlm, started.elapsed().as_secs_f64()))
}

fn image(args: &Args) -> Result<RgbImage> {
    RgbImage::from_ppm(&fs::read(args.required("image")?)?)
}

pub fn embed(args: &Args) -> Result<String> {
    let options = options(args)?;
    let started = Instant::now();
    let path = Path::new(args.required("mmproj")?);
    let file = fs::File::open(path)?;
    let gguf = Gguf::read(BufReader::new(&file), file.metadata()?.len())?;
    let mut source = BufReader::with_capacity(1 << 20, fs::File::open(path)?);
    let encoder = if options.vulkan {
        let context = Context::open(std::env::var_os("FILEID_VULKAN_SOFTWARE").is_some())?;
        VisionEncoder::load_vulkan(&gguf, &mut source, context, options.threads)?
    } else if options.llama_attention {
        VisionEncoder::load_llama_compatible(&gguf, &mut source, options.threads, options.isa)?
    } else {
        VisionEncoder::load_with(
            &gguf,
            &mut source,
            options.threads,
            options.isa,
            args.flag("exact"),
        )?
    };
    let load_seconds = started.elapsed().as_secs_f64();
    let picture = image(args)?;
    let started = Instant::now();
    let prepared = preprocess(
        &picture,
        encoder.config(),
        options.limits.for_projector(encoder.config().projector),
    )?;
    let mut trace = Vec::new();
    let embeddings =
        encoder.encode_traced(&prepared, args.optional("trace-dir").map(|_| &mut trace))?;
    if let Some(dir) = args.optional("trace-dir") {
        fs::create_dir_all(dir)?;
        let width = encoder.config().hidden;
        for (name, data) in trace {
            let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
            fs::write(
                Path::new(dir).join(format!("v_{name}_{width}x{}.f32", data.len() / width)),
                bytes,
            )?;
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let bytes: Vec<u8> = embeddings
        .interleaved()
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    fs::write(args.required("out")?, bytes)?;
    Ok(Object::default()
        .raw("tokens", embeddings.tokens())
        .raw("grid_w", embeddings.grid_w)
        .raw("grid_h", embeddings.grid_h)
        .raw(
            "floats_per_token",
            embeddings.width * (1 + embeddings.deepstack.len()),
        )
        .raw("threads", encoder.threads())
        .string("vision_device", &device_name(encoder.vulkan_device()))
        .number("load_s", load_seconds)
        .number("encode_s", seconds)
        .number("load_average", load_average())
        .finish())
}

fn describe_gemma(args: &Args) -> Result<String> {
    let started = Instant::now();
    let options = options(args)?;
    let mut vlm = GemmaVlm::load_with(
        Path::new(args.required("model")?),
        Path::new(args.required("mmproj")?),
        options.threads,
        options.isa,
        options.vulkan,
    )?;
    let load_seconds = started.elapsed().as_secs_f64();
    let placement = if args.flag("image-last") {
        ImagePlacement::AfterText
    } else {
        ImagePlacement::BeforeText
    };
    let prompt = args.required("prompt")?;
    let max_tokens = args.number("max-tokens", 80)?;
    let load_before = load_average();
    let encode_started = Instant::now();
    let embeddings = match args.optional("embeddings") {
        None => vlm.embed(&image(args)?)?,
        Some(path) => fs::read(path)?
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect(),
    };
    let encode_seconds = encode_started.elapsed().as_secs_f64();
    if let Some(path) = args.optional("save-embeddings") {
        let bytes: Vec<u8> = embeddings.iter().flat_map(|v| v.to_le_bytes()).collect();
        fs::write(path, bytes)?;
    }
    let forced = match args.optional("force-text") {
        None => Vec::new(),
        Some(text) => vlm.tokenizer().encode(text),
    };
    let result = vlm.describe_embeddings(&embeddings, prompt, max_tokens, placement, &forced)?;
    let t = &result.timings;
    Ok(Object::default()
        .raw("image_tokens", result.image_tokens)
        .raw("prompt_tokens", result.prompt_tokens)
        .raw("generated_tokens", result.ids.len())
        .number("first_margin", f64::from(result.first_margin))
        .ids("ids", &result.ids)
        .string("text", &result.text)
        .string("vision_device", &device_name(vlm.vision().vulkan_device()))
        .number("load_s", load_seconds)
        .number("encode_s", encode_seconds)
        .number("prefill_s", t.prefill_seconds)
        .number("decode_s", t.decode_seconds)
        .number(
            "decode_tok_s",
            result.ids.len().saturating_sub(1) as f64 / t.decode_seconds,
        )
        .number("load_average_before", load_before)
        .number("load_average_after", load_average())
        .finish())
}

pub fn describe(args: &Args) -> Result<String> {
    if GemmaVlm::supports(Path::new(args.required("model")?)) {
        return describe_gemma(args);
    }
    let (mut vlm, load_seconds) = load(args)?;
    if let Some(dir) = args.optional("trace-dir") {
        fs::create_dir_all(dir)?;
        vlm.trace_to(dir.into());
    }
    let placement = if args.flag("image-last") {
        ImagePlacement::AfterText
    } else {
        ImagePlacement::BeforeText
    };
    let load_before = load_average();
    let prompt = args.required("prompt")?;
    let max_tokens = args.number("max-tokens", 80)?;
    let result = match args.optional("embeddings") {
        None => vlm.describe(&image(args)?, prompt, max_tokens, placement)?,
        Some(path) => {
            let embeddings = read_embeddings(path, args, vlm.model().config().hidden)?;
            let forced = match args.optional("force-text") {
                None => Vec::new(),
                Some(text) => vlm.encode_text(text),
            };
            vlm.describe_forced(&embeddings, prompt, max_tokens, placement, &forced)?
        }
    };
    let t = &result.timings;
    Ok(Object::default()
        .raw("image_tokens", result.image_tokens)
        .raw("prompt_tokens", result.prompt_tokens)
        .raw("generated_tokens", result.ids.len())
        .number("first_margin", f64::from(result.first_margin))
        .raw(
            "forced_agreement",
            format!(
                "[{}]",
                result
                    .forced_agreement
                    .iter()
                    .map(|(ok, gap)| format!("[{},{gap:.3}]", u8::from(*ok)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        )
        .ids("ids", &result.ids)
        .string("text", &result.text)
        .string("vision_device", &device_name(vlm.vision().vulkan_device()))
        .string("text_device", &device_name(vlm.model().vulkan_device()))
        .raw("threads", vlm.model().threads())
        .number("load_s", load_seconds)
        .number("encode_s", t.encode_seconds)
        .number("prefill_s", t.prefill_seconds)
        .number("decode_s", t.decode_seconds)
        .number(
            "decode_tok_s",
            result.ids.len().saturating_sub(1) as f64 / t.decode_seconds,
        )
        .number("load_average_before", load_before)
        .number("load_average_after", load_average())
        .finish())
}

fn device_name(device: Option<&DeviceInfo>) -> String {
    device.map_or_else(|| "cpu".to_string(), |d| d.name.clone())
}

/// Reads features written by `embed-image` (or by a reference runtime in the same layout).
fn read_embeddings(path: &str, args: &Args, width: usize) -> Result<ImageEmbeddings> {
    let (grid_w, grid_h): (usize, usize) = (args.number("grid-w", 0)?, args.number("grid-h", 0)?);
    let bytes = fs::read(path)?;
    let floats: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let tokens = grid_w * grid_h;
    let per_token = floats.len().checked_div(tokens).unwrap_or(0);
    if tokens == 0 || per_token == 0 || per_token % width != 0 || floats.len() != tokens * per_token
    {
        return Err(LlmError::Shape(
            "--grid-w/--grid-h do not match the embeddings file".into(),
        ));
    }
    let parts = per_token / width;
    let slice = |k: usize| -> Vec<f32> {
        floats
            .chunks_exact(per_token)
            .flat_map(|row| row[k * width..(k + 1) * width].iter().copied())
            .collect()
    };
    Ok(ImageEmbeddings {
        grid_w,
        grid_h,
        width,
        main: slice(0),
        deepstack: (1..parts).map(slice).collect(),
    })
}

/// `describe-many --images a.ppm,b.ppm`: several images in one user turn through `Runtime`.
pub fn describe_many(args: &Args) -> Result<String> {
    let started = Instant::now();
    let mut runtime = Runtime::load(
        Path::new(args.required("model")?),
        Path::new(args.required("mmproj")?),
        options(args)?,
    )?;
    let load_seconds = started.elapsed().as_secs_f64();
    let pictures = args
        .required("images")?
        .split(',')
        .map(|path| RgbImage::from_ppm(&fs::read(path)?))
        .collect::<Result<Vec<_>>>()?;
    let placement = if args.flag("image-last") {
        ImagePlacement::AfterText
    } else {
        ImagePlacement::BeforeText
    };
    let result = runtime.describe_many(
        &pictures,
        args.required("prompt")?,
        args.number("max-tokens", 80)?,
        placement,
    )?;
    let t = &result.timings;
    Ok(Object::default()
        .raw("images", pictures.len())
        .raw("image_tokens", result.image_tokens)
        .raw("prompt_tokens", result.prompt_tokens)
        .raw("generated_tokens", result.ids.len())
        .ids("ids", &result.ids)
        .string("text", &result.text)
        .number("load_s", load_seconds)
        .number("encode_s", t.encode_seconds)
        .number("prefill_s", t.prefill_seconds)
        .number("decode_s", t.decode_seconds)
        .finish())
}
