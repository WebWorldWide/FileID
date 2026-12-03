// SPDX-License-Identifier: Apache-2.0
//! The prefix cache and continuous batching on real weights, against the plain path. Runs only
//! when `FILEID_LLM_VLM_GGUF`, `FILEID_LLM_VLM_MMPROJ` and `FILEID_LLM_VLM_IMAGES` (comma-separated
//! PPM files, at least two) are set; `FILEID_LLM_VLM_VULKAN=1` loads the language model on a Vulkan
//! device instead.

use std::path::Path;

use fileid_llm::batch::DescribeRequest;
use fileid_llm::runtime::Runtime;
use fileid_llm::vision::{ImageLimits, RgbImage};
use fileid_llm::vlm::{ImagePlacement, VlmOptions};

const PROMPT: &str = "Analyze this image once and reply with exactly these labeled lines:\nDESCRIPTION: one specific factual sentence\nTAGS: 1 or 2 specific lowercase noun tags, comma-separated\nBe concrete and definite.";

fn setup() -> Option<(Runtime, Vec<RgbImage>)> {
    let var = |name: &str| std::env::var(name).ok();
    let (Some(gguf), Some(mmproj), Some(images)) = (
        var("FILEID_LLM_VLM_GGUF"),
        var("FILEID_LLM_VLM_MMPROJ"),
        var("FILEID_LLM_VLM_IMAGES"),
    ) else {
        eprintln!(
            "skipped: set FILEID_LLM_VLM_GGUF, FILEID_LLM_VLM_MMPROJ and FILEID_LLM_VLM_IMAGES"
        );
        return None;
    };
    let images: Vec<RgbImage> = images
        .split(',')
        .map(|p| RgbImage::from_ppm(&std::fs::read(p).unwrap()).unwrap())
        .collect();
    assert!(images.len() >= 2, "FILEID_LLM_VLM_IMAGES needs two images");
    let options = VlmOptions {
        limits: ImageLimits {
            min_tokens: 16,
            max_tokens: 64,
        },
        vulkan: var("FILEID_LLM_VLM_VULKAN").as_deref() == Some("1"),
        ..VlmOptions::default()
    };
    match Runtime::load(Path::new(&gguf), Path::new(&mmproj), options) {
        Ok(runtime) => Some((runtime, images)),
        Err(e) if options.vulkan => {
            eprintln!("skipped: {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn real_model_prefix_cache_and_batches_keep_every_token() {
    let Some((mut runtime, images)) = setup() else {
        return;
    };
    let budgets = [40, 12, 30, 5];
    let pick = |i: usize| &images[i % images.len()];
    runtime.set_prefix_cache(false);
    let plain: Vec<_> = budgets
        .iter()
        .enumerate()
        .map(|(i, budget)| {
            runtime
                .describe(pick(i), PROMPT, *budget, ImagePlacement::AfterText)
                .unwrap()
        })
        .collect();
    assert!(plain.iter().all(|d| d.cached_tokens == 0));

    runtime.set_prefix_cache(true);
    let mut head = 0;
    for (i, budget) in budgets.iter().enumerate() {
        let cached = runtime
            .describe(pick(i), PROMPT, *budget, ImagePlacement::AfterText)
            .unwrap();
        assert_eq!(
            cached.ids, plain[i].ids,
            "request {i} with the prefix cache"
        );
        if i == 0 {
            assert_eq!(cached.cached_tokens, 0);
        } else {
            assert!(cached.cached_tokens > 0, "request {i} reused nothing");
            assert!(cached.cached_tokens < cached.prompt_tokens - cached.image_tokens);
            head = cached.cached_tokens;
        }
    }
    eprintln!(
        "opening run of {head} tokens reused; {} prompt tokens per request",
        plain[0].prompt_tokens
    );

    for limit in 1..=4 {
        let requests = budgets
            .iter()
            .enumerate()
            .map(|(i, budget)| DescribeRequest {
                image: pick(i).clone(),
                prompt: PROMPT.into(),
                max_tokens: *budget,
                placement: ImagePlacement::AfterText,
                cancelled: None,
            })
            .collect();
        let batched = runtime.describe_batch(requests, limit);
        for (i, result) in batched.into_iter().enumerate() {
            let description = result.unwrap();
            assert_eq!(
                description.ids, plain[i].ids,
                "request {i} in batches of {limit}"
            );
            assert_eq!(description.text, plain[i].text);
        }
    }
}

#[test]
fn real_model_cancelled_requests_leave_the_batch() {
    let Some((mut runtime, images)) = setup() else {
        return;
    };
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = flag.clone();
    let plain = runtime
        .describe(&images[1], PROMPT, 20, ImagePlacement::AfterText)
        .unwrap();
    let mut batch = fileid_llm::batch::Batch::default();
    let request = |image: &RgbImage, cancelled| DescribeRequest {
        image: image.clone(),
        prompt: PROMPT.into(),
        max_tokens: 20,
        placement: ImagePlacement::AfterText,
        cancelled,
    };
    let first = runtime.admit(
        &mut batch,
        0,
        request(
            &images[0],
            Some(std::sync::Arc::new(move || {
                seen.load(std::sync::atomic::Ordering::Relaxed)
            })),
        ),
    );
    let second = runtime.admit(&mut batch, 1, request(&images[1], None));
    if !runtime.supports_batch() {
        assert_eq!(second.unwrap().unwrap().ids, plain.ids);
        return;
    }
    assert!(first.unwrap().is_none() && second.unwrap().is_none());
    flag.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut finished = Vec::new();
    while !batch.is_empty() {
        finished.extend(runtime.step(&mut batch));
    }
    finished.sort_by_key(|(key, _)| *key);
    assert!(matches!(
        finished[0].1,
        Err(fileid_llm::LlmError::Cancelled)
    ));
    assert_eq!(finished[1].1.as_ref().unwrap().ids, plain.ids);
}
