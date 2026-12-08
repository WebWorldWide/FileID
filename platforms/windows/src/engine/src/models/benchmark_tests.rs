use crate::util::error::format_err;
use super::*;

#[test]
fn answers_normalize_to_comparable_tokens() {
    assert_eq!(normalize_answer("3"), "3");
    assert_eq!(normalize_answer("Three."), "3");
    assert_eq!(normalize_answer("There are 5 circles"), "5");
    assert_eq!(normalize_answer("Blue."), "blue");
    assert_eq!(normalize_answer("The answer is green"), "green");
    assert_eq!(normalize_answer("12345"), "12345");
    assert_eq!(normalize_answer("  "), "");
}

#[test]
fn median_handles_even_odd_and_empty() {
    assert_eq!(median(&[]), None);
    assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
    assert_eq!(median(&[f64::NAN, 1.0]), Some(1.0));
}

#[test]
fn probes_render_deterministically_with_expected_answers() {
    let directory = std::env::temp_dir().join(format!("fileid-bench-probes-{}", crate::util::uuid::Uuid::new_v4()));
    let probes = write_probes(&directory).unwrap();
    assert_eq!(probes.iter().map(|p| p.expected).collect::<Vec<_>>(), ["3", "blue", "5", "green", "12345"]);
    for probe in &probes {
        let image = fileid_image::open(&probe.image, &fileid_image::Limits::default()).unwrap();
        assert!(image.width() >= 400 && image.height() >= 100, "{}", probe.name);
    }
    let first = std::fs::read(&probes[0].image).unwrap();
    let again = write_probes(&directory).unwrap();
    assert_eq!(first, std::fs::read(&again[0].image).unwrap());
    let square = fileid_image::open(&probes[1].image, &fileid_image::Limits::default())
        .unwrap()
        .into_layout(fileid_image::Layout::Rgb);
    assert_eq!(square.pixel(224, 224), &BLUE);
    assert_eq!(square.pixel(10, 10), &WHITE);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn summary_reports_rates_and_omits_unmeasured_fields() {
    let measurement = Measurement {
        load_seconds: 3.456,
        prompt_rates: vec![800.0, 1000.0],
        generated_rates: vec![40.0, 50.0, 60.0],
        caption_seconds: vec![1.0, 2.0, 3.0],
        correct: 4,
        probes: 5,
        json_valid: 1,
        json_total: 2,
        peak_resident_bytes: 0,
    };
    let summary = summarize(&measurement, "test-hardware", Some(vec!["-ngl".into(), "0".into()]));
    assert!((summary.load_seconds - 3.46).abs() < 1e-9);
    assert_eq!(summary.prompt_tokens_per_second, Some(900.0));
    assert_eq!(summary.generated_tokens_per_second, Some(50.0));
    assert_eq!(summary.seconds_per_image, Some(2.0));
    assert_eq!(summary.probe_accuracy, Some(0.8));
    assert_eq!(summary.json_valid_rate, Some(0.5));
    assert_eq!(summary.peak_resident_gb, None);
    let empty = summarize(&Measurement::default(), "h", None);
    assert!(empty.probe_accuracy.is_none() && empty.json_valid_rate.is_none() && empty.generated_tokens_per_second.is_none());
}

#[test]
fn peak_memory_is_reported_in_decimal_gigabytes() {
    let measurement = Measurement { peak_resident_bytes: 2_700_000_000, ..Measurement::default() };
    assert_eq!(summarize(&measurement, "h", None).peak_resident_gb, Some(2.7));
    let binary = Measurement { peak_resident_bytes: 1 << 30, ..Measurement::default() };
    assert_eq!(summarize(&binary, "h", None).peak_resident_gb, Some(1.07));
}

#[fileid_rt::test]
async fn tuning_keeps_fastest_identical_output_only() {
    let baseline = ("a caption".to_owned(), 20.0);
    let flags = |n: &str| vec!["-t".to_owned(), n.to_owned()];
    let outcomes = std::collections::HashMap::from([
        ("2", Ok(("a caption".to_owned(), 25.0))),
        ("4", Ok(("a different caption".to_owned(), 90.0))),
        ("8", Ok(("a caption".to_owned(), 30.0))),
        ("16", Err(format_err!("did not start"))),
    ]);
    let outcomes = std::sync::Mutex::new(outcomes);
    let launch = |args: Vec<String>| {
        let result = outcomes.lock().unwrap().remove(args[1].as_str()).unwrap();
        async move { result }
    };
    let winner = tune(&baseline, vec![flags("2"), flags("4"), flags("8"), flags("16")], launch).await;
    assert_eq!(winner, Some((flags("8"), 30.0)), "faster but different output is rejected");
    let slow = tune(&baseline, vec![flags("2")], |_| async { Ok(("a caption".to_owned(), 20.5)) }).await;
    assert_eq!(slow, None, "a gain under 5% keeps the defaults");
}

#[test]
fn stored_results_round_trip_in_the_swift_format() {
    let directory = std::env::temp_dir().join(format!("fileid-bench-store-{}", crate::util::uuid::Uuid::new_v4()));
    let path = directory.join("first-run").join("model-benchmarks.json");
    let benchmark = summarize(&Measurement { load_seconds: 1.0, ..Measurement::default() }, "h1", None);
    save_in(&path, "m", benchmark.clone(), "h1").unwrap();
    let other = ModelBenchmark { hardware: "h2".into(), ..benchmark.clone() };
    save_in(&path, "n", other, "h2").unwrap();
    assert!(load_in(&path, "h1").is_empty(), "other hardware's save replaces the rest, as in Swift");
    let newer = ModelBenchmark { load_seconds: 2.0, hardware: "h2".into(), ..benchmark.clone() };
    save_in(&path, "n", newer.clone(), "h2").unwrap();
    assert_eq!(load_in(&path, "h2").get("n"), Some(&newer));
    let raw: fileid_json::Value = fileid_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(raw["n"]["loadSeconds"], 2.0, "a plain object keyed by model id");
    std::fs::write(&path, b"not json").unwrap();
    assert!(load_in(&path, "h2").is_empty());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn rust_format_file_is_imported_once() {
    let directory = std::env::temp_dir().join(format!("fileid-bench-import-{}", crate::util::uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("model-benchmarks.json");
    let benchmark = summarize(&Measurement { load_seconds: 1.0, ..Measurement::default() }, "h1", None);
    let old = fileid_json::json!({"results": [
        {"model": "m", "hardware": "h1", "benchmark": benchmark},
        {"model": "m", "hardware": "h2", "benchmark": ModelBenchmark { hardware: "h2".into(), ..benchmark.clone() }},
    ]});
    std::fs::write(&path, fileid_json::to_vec(&old).unwrap()).unwrap();
    assert_eq!(load_in(&path, "h1").get("m"), Some(&benchmark));
    let raw: fileid_json::Value = fileid_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(raw.get("results").is_none() && raw["m"]["hardware"] == "h1", "rewritten in the Swift format");
    assert!(directory.join("model-benchmarks.json.rust-v1").exists());
    assert_eq!(load_in(&path, "h1").get("m"), Some(&benchmark), "second read changes nothing");
    std::fs::remove_dir_all(directory).unwrap();
}
