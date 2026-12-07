// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::path::Path;
use std::time::Instant;

use super::args::Args;
use super::json_out::Object;
use super::session::{Session, cpu_seconds, load_average};
use fileid_llm::error::{LlmError, Result};
use fileid_llm::model::Arch;
use fileid_llm::sampler::{Sampler, SamplerConfig, argmax};
use fileid_llm::tokenizer::{ChatMessage, Role, render_chatml, render_gemma};

pub const USAGE: &str = "usage: fileid-llm <gen|tokenize|logits|bench|describe|describe-batch|embed-image> [--model FILE] [--threads N] [--ctx N] [--isa scalar|neon]
  gen    --prompt TEXT [--chat] [--max-tokens N] [--temperature T] [--top-k K] [--top-p P] [--seed S]
  logits --prompts FILE --out DIR [--chat] [--fast-attention|--llama-attention]
  bench  [--prompt-tokens N] [--gen-tokens N] [--reps N]
  describe     --mmproj FILE --image FILE.ppm --prompt TEXT [--max-tokens N] [--image-last] [--fast-attention|--llama-attention] [--image-min-tokens N] [--image-max-tokens N] [--vulkan]
  describe-batch --mmproj FILE --images A.ppm,B.ppm,... (--prompt TEXT|--prompt-file FILE) [--batch N|--sequential] [--no-prefix-cache] [--max-tokens N] [--image-last]
  embed-image  (no --model) --mmproj FILE --image FILE.ppm --out FILE [--image-min-tokens N] [--image-max-tokens N] [--vulkan]";

fn prompt_ids(session: &Session, text: &str, chat: bool) -> Vec<u32> {
    if chat {
        let message = ChatMessage {
            role: Role::User,
            content: text.to_string(),
        };
        let rendered = match session.model.config().arch {
            Arch::Qwen3 => render_chatml(&[message]),
            Arch::Gemma3 => render_gemma(&[message]),
        };
        session.tokenizer.encode(&rendered)
    } else {
        session.tokenizer.encode_prompt(text)
    }
}

fn top_ids(logits: &[f32], count: usize) -> Vec<u32> {
    let mut order: Vec<u32> = (0..logits.len() as u32).collect();
    order.sort_by(|a, b| {
        logits[*b as usize]
            .total_cmp(&logits[*a as usize])
            .then(a.cmp(b))
    });
    order.truncate(count);
    order
}

pub fn tokenize(args: &Args) -> Result<String> {
    let session = Session::open(args)?;
    let ids = prompt_ids(&session, args.required("prompt")?, args.flag("chat"));
    Ok(Object::default().ids("ids", &ids).finish())
}

pub fn generate(args: &Args) -> Result<String> {
    let mut session = Session::open(args)?;
    let ids = prompt_ids(&session, args.required("prompt")?, args.flag("chat"));
    let max_tokens: usize = args.number("max-tokens", 64)?;
    let mut sampler = Sampler::new(SamplerConfig {
        temperature: args.number("temperature", 0.0)?,
        top_k: args.number("top-k", 0)?,
        top_p: args.number("top-p", 1.0)?,
        seed: args.number("seed", 0)?,
    });
    let started = Instant::now();
    let mut logits = session.model.forward(&ids)?.to_vec();
    let prefill = started.elapsed().as_secs_f64();
    let mut generated = Vec::new();
    let decode_started = Instant::now();
    while generated.len() < max_tokens {
        let next = sampler.sample(&logits);
        generated.push(next);
        if session.stop_tokens.contains(&next)
            || session.model.position() >= session.model.context_capacity()
        {
            break;
        }
        logits = session.model.forward(&[next])?.to_vec();
    }
    let decode = decode_started.elapsed().as_secs_f64();
    Ok(Object::default()
        .raw("prompt_tokens", ids.len())
        .ids("ids", &generated)
        .string("text", &session.tokenizer.decode(&generated))
        .number("load_s", session.load_seconds)
        .number("prefill_tok_s", ids.len() as f64 / prefill)
        .number(
            "decode_tok_s",
            generated.len().saturating_sub(1) as f64 / decode,
        )
        .number("load_average", load_average())
        .finish())
}

pub fn dump_logits(args: &Args) -> Result<String> {
    let mut session = Session::open(args)?;
    let out = Path::new(args.required("out")?);
    fs::create_dir_all(out)?;
    let prompts = fs::read_to_string(args.required("prompts")?)?;
    let mut lines = Vec::new();
    for (index, line) in prompts.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let text = line.replace("\\n", "\n");
        let ids = prompt_ids(&session, &text, args.flag("chat"));
        session.model.reset();
        let logits = session.model.forward(&ids)?;
        let bytes: Vec<u8> = logits.iter().flat_map(|v| v.to_le_bytes()).collect();
        fs::write(out.join(format!("{index:02}.f32")), bytes)?;
        let top = top_ids(logits, 5);
        lines.push(
            Object::default()
                .raw("prompt", index)
                .raw("tokens", ids.len())
                .ids("top5", &top)
                .finish(),
        );
    }
    Ok(lines.join("\n"))
}

pub fn bench(args: &Args) -> Result<String> {
    let mut session = Session::open(args)?;
    let prompt_len: usize = args.number("prompt-tokens", 512)?;
    let gen_len: usize = args.number("gen-tokens", 128)?;
    let reps: usize = args.number("reps", 3)?;
    if prompt_len + gen_len > session.model.context_capacity() {
        return Err(LlmError::Shape(
            "--ctx is smaller than prompt-tokens + gen-tokens".into(),
        ));
    }
    let vocab = session.model.config().vocab as u32;
    let prompt: Vec<u32> = (0..prompt_len as u32)
        .map(|i| (i * 7919 + 13) % vocab.min(100_000))
        .collect();
    let mut lines = Vec::new();
    for rep in 0..reps {
        let load_before = load_average();
        session.model.reset();
        let cpu_start = cpu_seconds();
        let started = Instant::now();
        let mut logits = session.model.forward(&prompt)?.to_vec();
        let prefill = started.elapsed().as_secs_f64();
        let cpu_prefill = cpu_seconds() - cpu_start;
        let decode_started = Instant::now();
        for _ in 0..gen_len {
            let next = argmax(&logits);
            logits = session.model.forward(&[next])?.to_vec();
        }
        let decode = decode_started.elapsed().as_secs_f64();
        let cpu_decode = cpu_seconds() - cpu_start - cpu_prefill;
        lines.push(
            Object::default()
                .raw("rep", rep)
                .raw("threads", session.model.threads())
                .string("isa", &format!("{:?}", session.model.isa()))
                .number("pp_tok_s", prompt_len as f64 / prefill)
                .number("tg_tok_s", gen_len as f64 / decode)
                .number("pp_cpu_s", cpu_prefill)
                .number("tg_cpu_s", cpu_decode)
                .number("load_before", load_before)
                .number("load_after", load_average())
                .finish(),
        );
    }
    Ok(lines.join("\n"))
}
