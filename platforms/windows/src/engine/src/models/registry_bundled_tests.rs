use super::*;

fn root() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    std::env::temp_dir().join(format!("fileid-bundled-model-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)))
}

#[test]
fn bundled_resolution_requires_every_pinned_file_and_never_changes_download_destinations() {
    let root = root();
    let downloads = root.join("user/Models");
    let bundle = root.join("app/Models");
    std::fs::create_dir_all(bundle.join("clip_text")).unwrap();
    let make = |name: &str, bytes: &[u8]| FileEntry {
        url: format!("https://huggingface.co/org/model/resolve/rev/{name}"),
        dest: downloads.join(name), sha256: Some(crate::util::hex::encode(crate::util::sha256::Sha256::digest(bytes))), approx_bytes: bytes.len() as u64,
    };
    let weights = b"model weights";
    let vocab = b"tokenizer vocab";
    let mut first = FileEntry { dest: downloads.join("clip_text/clip_text.onnx"), ..make("clip_text.onnx", weights) };
    first.approx_bytes += 10_000;
    let second = FileEntry { dest: downloads.join("clip_text/vocab.json"), ..make("vocab.json", vocab) };
    let model = Model { id: "clip_text", display_name: "CLIP text", files: vec![first.clone(), second.clone()] };
    std::fs::write(bundle.join("clip_text/clip_text.onnx"), weights).unwrap();
    std::fs::write(bundle.join("clip_text/vocab.json"), vocab).unwrap();

    let resolved = bundled_model(model.clone(), &downloads, &bundle).unwrap();
    assert_eq!(resolved.files[0].dest, bundle.join("clip_text/clip_text.onnx"));
    assert_eq!(resolved.files[1].dest, bundle.join("clip_text/vocab.json"));
    assert_eq!(model.files[0].dest, first.dest, "the download model remains rooted in the user store");
    assert_eq!(model.files[1].dest, second.dest);
    let download_model = download_destinations_at(&resolved, &downloads, &bundle);
    assert_eq!(download_model.files[0].dest, model.files[0].dest);
    assert_eq!(download_model.files[1].dest, model.files[1].dest);

    let _ = std::fs::remove_file(bundle.join("clip_text/vocab.json"));
    assert!(bundled_model(model, &downloads, &bundle).is_none(), "partial bundle falls back to user downloads");
    let _ = std::fs::remove_dir_all(root);
}
