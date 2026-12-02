// SPDX-License-Identifier: Apache-2.0
use super::*;
use fileid_llm::gguf::GgmlType;
use fileid_llm::json::Json;
use fileid_llm::model::synthetic::synthetic_gguf;

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn model_file(tag: &str) -> std::path::PathBuf {
    let path =
        std::env::temp_dir().join(format!("fileid-llm-cli-{tag}-{}.gguf", std::process::id()));
    std::fs::write(&path, synthetic_gguf(GgmlType::Q8_0, 5).unwrap()).unwrap();
    path
}

#[test]
fn gen_is_deterministic_and_reports_json() {
    let path = model_file("gen");
    let model = path.to_str().unwrap();
    let run_once = || {
        run(&args(&[
            "gen",
            "--model",
            model,
            "--prompt",
            "hello",
            "--max-tokens",
            "6",
            "--threads",
            "2",
            "--ctx",
            "64",
        ]))
        .unwrap()
    };
    let (a, b) = (
        Json::parse(&run_once()).unwrap(),
        Json::parse(&run_once()).unwrap(),
    );
    assert_eq!(a.get("ids"), b.get("ids"));
    assert_eq!(a.get("ids").unwrap().as_array().unwrap().len(), 6);
    assert_eq!(a.get("prompt_tokens").unwrap().as_f64(), Some(5.0));
    assert!(a.get("decode_tok_s").unwrap().as_f64().unwrap() > 0.0);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn logits_command_writes_one_file_per_prompt() {
    let path = model_file("logits");
    let dir = std::env::temp_dir().join(format!("fileid-llm-logits-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let prompts = dir.join("p.txt");
    std::fs::write(&prompts, "first prompt\n\nsecond one\\nwith newline\n").unwrap();
    let out = run(&args(&[
        "logits",
        "--model",
        path.to_str().unwrap(),
        "--prompts",
        prompts.to_str().unwrap(),
        "--out",
        dir.join("o").to_str().unwrap(),
        "--ctx",
        "64",
    ]))
    .unwrap();
    assert_eq!(out.lines().count(), 2);
    assert_eq!(
        std::fs::metadata(dir.join("o/00.f32")).unwrap().len(),
        300 * 4
    );
    assert!(dir.join("o/01.f32").exists());
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn bench_emits_one_line_per_repetition_and_checks_the_context() {
    let path = model_file("bench");
    let model = path.to_str().unwrap();
    let out = run(&args(&[
        "bench",
        "--model",
        model,
        "--prompt-tokens",
        "16",
        "--gen-tokens",
        "8",
        "--reps",
        "2",
        "--ctx",
        "64",
    ]))
    .unwrap();
    assert_eq!(out.lines().count(), 2);
    assert!(
        Json::parse(out.lines().next().unwrap())
            .unwrap()
            .get("pp_tok_s")
            .unwrap()
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert!(
        run(&args(&[
            "bench",
            "--model",
            model,
            "--prompt-tokens",
            "60",
            "--gen-tokens",
            "8",
            "--ctx",
            "64"
        ]))
        .is_err()
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn unknown_command_and_missing_model_report_cleanly() {
    assert!(run(&args(&["nope"])).unwrap().starts_with("usage"));
    assert!(run(&[]).unwrap().starts_with("usage"));
    assert!(run(&args(&["gen", "--prompt", "x"])).is_err());
    assert!(
        run(&args(&[
            "gen",
            "--model",
            "/nonexistent.gguf",
            "--prompt",
            "x"
        ]))
        .is_err()
    );
}
