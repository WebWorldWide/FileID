use super::super::vlm_server::VlmServer;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

const KIND: &str = "qwen3_vl_2b_instruct_gguf_q8_0";

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Dev comparison of the in-process runtime and llama-server on one folder of images, greedy, same prompt.
/// FILEID_OWN_COMPARE_MODE is `own`, `llama` or `fallback` (two images in one request; the in-process runtime answers them since it reads several images).
#[fileid_rt::test(flavor = "multi_thread")]
#[ignore = "needs a staged model: FILEID_OWN_COMPARE_IMAGES, FILEID_OWN_COMPARE_OUT and FILEID_MODELS_DIR in scratch"]
async fn compare_in_process_runtime_with_llama_server() {
    let images = PathBuf::from(env("FILEID_OWN_COMPARE_IMAGES").expect("FILEID_OWN_COMPARE_IMAGES"));
    let out = PathBuf::from(env("FILEID_OWN_COMPARE_OUT").expect("FILEID_OWN_COMPARE_OUT"));
    let mode = env("FILEID_OWN_COMPARE_MODE").unwrap_or_else(|| "own".into());
    let prompt = env("FILEID_OWN_COMPARE_PROMPT").unwrap_or_else(|| "Describe this image in two sentences.".into());
    let max_tokens: u32 = env("FILEID_OWN_COMPARE_TOKENS").and_then(|v| v.parse().ok()).unwrap_or(80);
    let threads = env("FILEID_OWN_LLM_THREADS").unwrap_or_else(|| "4".into());
    let cancel = Arc::new(AtomicBool::new(false));
    let verified = super::super::model_provenance::verify_installed(KIND, cancel.clone()).await.expect("staged model verifies");
    let (gguf, mmproj) = verified.paths();
    let loading = Instant::now();
    let server = if mode == "llama" {
        let flags: Vec<String> = ["-ngl", "0", "-t", &threads].iter().map(ToString::to_string).collect();
        VlmServer::start_with_arguments(gguf, mmproj, &cancel, Some(&flags)).await.expect("llama-server starts")
    } else {
        VlmServer::start(gguf, mmproj, &cancel).await.expect("server starts")
    };
    let load_seconds = loading.elapsed().as_secs_f64();
    assert_eq!(server.pid().is_some(), mode == "llama", "own mode must not spawn a process");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&images).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "jpg" || x == "png")).collect();
    files.sort();
    let mut rows = Vec::new();
    if mode == "fallback" {
        let pair: Vec<&std::path::Path> = files.iter().take(2).map(PathBuf::as_path).collect();
        let started = Instant::now();
        let text = server.complete_sequence_with_cancel(&pair, "Say what changed between the two pictures.", max_tokens, cancel.clone()).await.expect("fallback answers");
        rows.push(fileid_json::json!({"case": "two-images", "seconds": started.elapsed().as_secs_f64(), "text": text}));
    } else {
        for file in &files {
            let started = Instant::now();
            let text = server.complete_with_cancel(file, &prompt, max_tokens, cancel.clone()).await.expect("describe");
            let seconds = started.elapsed().as_secs_f64();
            let timings = server.last_timings().map(|t| fileid_json::json!({"prompt_tokens": t.prompt_tokens, "prompt_per_second": t.prompt_per_second, "predicted_tokens": t.predicted_tokens, "predicted_per_second": t.predicted_per_second}));
            rows.push(fileid_json::json!({"case": file.file_name().unwrap().to_string_lossy(), "seconds": seconds, "text": text, "timings": timings}));
        }
        let started = Instant::now();
        let text = server.complete_text_with_cancel("Name three colours of the rainbow.", 40, cancel.clone()).await.expect("chat");
        rows.push(fileid_json::json!({"case": "text-chat", "seconds": started.elapsed().as_secs_f64(), "text": text}));
    }
    let rss_kb = server.pid().and_then(|pid| std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output().ok()).and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<u64>().ok());
    let load_average = std::process::Command::new("sysctl").args(["-n", "vm.loadavg"]).output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).unwrap_or_default();
    std::fs::write(&out, fileid_json::to_vec_pretty(&fileid_json::json!({"mode": mode, "threads": threads, "load_seconds": load_seconds, "server_rss_kb": rss_kb, "load_average": load_average.trim(), "rows": rows})).unwrap()).unwrap();
    server.shutdown().await.unwrap();
}

#[test]
fn batch_size_follows_free_memory_and_the_override() {
    use super::enabled::batch_limit;
    let qwen3_vl_2b = 28 * 8 * 128 * 4;
    assert_eq!(batch_limit(qwen3_vl_2b, 16_384, None), 4);
    assert_eq!(batch_limit(qwen3_vl_2b, 2_600, None), 2);
    assert_eq!(batch_limit(qwen3_vl_2b, 1_000, None), 1);
    assert_eq!(batch_limit(qwen3_vl_2b, 1_000, Some("3")), 3);
    assert_eq!(batch_limit(qwen3_vl_2b, 16_384, Some("0")), 4);
    assert_eq!(batch_limit(qwen3_vl_2b, 16_384, Some("many")), 4);
}
