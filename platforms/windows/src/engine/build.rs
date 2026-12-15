#[path = "../../../../shared/crates/fileid-image/src/deflate.rs"]
#[allow(dead_code)]
mod deflate;

fn minify_json(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    for &byte in text {
        let keep = if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            true
        } else if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
            false
        } else {
            in_string = byte == b'"';
            true
        };
        if keep {
            out.push(byte);
        }
    }
    out
}

fn compress_json(src_rel: &str, dst_name: &str) {
    println!("cargo:rerun-if-changed={src_rel}");
    let raw = std::fs::read(src_rel).unwrap_or_else(|err| panic!("failed to read {src_rel}: {err}"));
    let minified = minify_json(&raw);
    let mut out = Vec::with_capacity(4 + minified.len() / 2);
    let len = u32::try_from(minified.len()).expect("catalog size fits in u32");
    out.extend_from_slice(&len.to_le_bytes());
    deflate::deflate_to(&minified, &mut |chunk| out.extend_from_slice(chunk));
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR set by Cargo");
    let dst = std::path::Path::new(&out_dir).join(dst_name);
    std::fs::write(&dst, out).unwrap_or_else(|err| panic!("failed to write {}: {err}", dst.display()));
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../../../shared/crates/fileid-image/src/deflate.rs");

    if std::env::var_os("CARGO_FEATURE_MODEL_CATALOG").is_some() {
        compress_json("../../../../shared/models/catalog.json", "catalog.json.deflate");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        compress_json(
            "../../../apple/shared/Sources/FileIDModelInfo/Resources/model-catalog.json",
            "mlx-catalog.json.deflate",
        );
    }
}
