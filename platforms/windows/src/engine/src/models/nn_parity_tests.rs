//! Runtime parity harness: every ONNX wrapper over real photos and texts, recorded to JSON so two inference backends
//! can be compared output for output. Ignored by default; needs `FILEID_TEST_MODELS_DIR` and a photo folder.
//!
//! `FILEID_NN_PARITY_OUT=<file>` writes this build's outputs; adding `FILEID_NN_PARITY_BASELINE=<file>` also compares
//! them with an earlier recording and fails past the acceptance bars (cosine ≥ 0.99999, identical RAM++ tag sets and
//! YuNet detections). Photos come from `FILEID_NN_PARITY_PHOTOS` (read only), the first 24 JPEGs in name order.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::bge_text::BgeText;
use super::clip_text::ClipText;
use super::clip_tokenizer::ClipTokenizer;
use super::face_align::align_112;
use super::face_mesh::FaceMesh;
use super::golden::model_file;
use super::mobileclip::MobileClipImage;
use super::ram_plus::RamPlusTagger;
use super::sface::SFace;
use super::yunet::YuNet;

const PHOTOS: usize = 24;

const TEXTS: [&str; 24] = [
    "a dog playing in the snow",
    "birthday cake with candles",
    "kids playing baseball on a sunny afternoon",
    "a red car parked on the street",
    "sunset over the ocean",
    "a family dinner at the kitchen table",
    "receipt from a grocery store",
    "screenshot of a spreadsheet",
    "mountains covered in fog",
    "a cat sleeping on a couch",
    "wedding ceremony in a church",
    "close-up of a flower",
    "people hiking a trail",
    "a newborn baby",
    "christmas tree with presents",
    "a city skyline at night",
    "football stadium crowd",
    "a page of handwritten notes",
    "boats in a harbor",
    "a plate of pasta",
    "graduation caps in the air",
    "a dark blurry photo",
    "the quarterly tax return",
    "school photo of a smiling child",
];

#[derive(Default)]
struct Recording {
    clip_image: BTreeMap<String, Vec<f32>>,
    ram_plus_logits: BTreeMap<String, Vec<f32>>,
    ram_plus_tags: BTreeMap<String, Vec<String>>,
    yunet: BTreeMap<String, Vec<Vec<f32>>>,
    sface: BTreeMap<String, Vec<f32>>,
    face_mesh: BTreeMap<String, Option<f64>>,
    clip_text: BTreeMap<String, Vec<f32>>,
    bge: BTreeMap<String, Vec<f32>>,
}

fileid_json::object!(Recording {
    clip_image: "clip_image",
    ram_plus_logits: "ram_plus_logits",
    ram_plus_tags: "ram_plus_tags",
    yunet: "yunet",
    sface: "sface",
    face_mesh: "face_mesh",
    clip_text: "clip_text",
    bge: "bge",
});

fn photos(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if out.len() >= PHOTOS {
                return;
            }
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg")) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

fn record(photo_root: &Path) -> Recording {
    let mut rec = Recording::default();
    let mut clip = model_file("mobileclip/mobileclip_s2_image.onnx").map(|p| MobileClipImage::load(&p).unwrap());
    let mut ram = match (model_file("ram_plus/ram_plus.onnx"), model_file("ram_plus/ram_plus_tags.txt")) {
        (Some(onnx), Some(tags)) => Some(RamPlusTagger::load(&onnx, &tags).unwrap()),
        _ => None,
    };
    let mut yunet = model_file("yunet/face_detection_yunet_2023mar.onnx").map(|p| YuNet::load(&p).unwrap());
    let mut sface = model_file("sface/face_recognition_sface_2021dec.onnx").map(|p| SFace::load(&p).unwrap());
    let mut mesh = model_file("face_mesh/face_landmarks.onnx").map(|p| FaceMesh::load(&p).unwrap());
    for path in photos(photo_root) {
        let key = path.strip_prefix(photo_root).unwrap_or(&path).display().to_string();
        let Ok((rgb, w, h)) = crate::pipeline::decode::decode_image_sync(&path, None) else {
            eprintln!("skip undecodable {key}");
            continue;
        };
        if let Some(clip) = clip.as_mut() {
            let resized = crate::pipeline::decode::resize_rgb_quality(&rgb, w as usize, h as usize, 224, 224);
            rec.clip_image.insert(key.clone(), clip.embed(&resized).unwrap());
        }
        if let Some(ram) = ram.as_mut() {
            let chw = RamPlusTagger::preprocess_tensor(&rgb, w, h).unwrap();
            rec.ram_plus_logits.insert(key.clone(), ram.logits(chw).unwrap());
            let mut tags: Vec<String> = ram.tag(&rgb, w, h).unwrap().into_iter().map(|(tag, _)| tag).collect();
            tags.sort();
            rec.ram_plus_tags.insert(key.clone(), tags);
        }
        let Some(yunet) = yunet.as_mut() else { continue };
        let faces = yunet.detect(&rgb, w, h).unwrap();
        rec.yunet.insert(
            key.clone(),
            faces.iter().map(|f| f.bbox.iter().copied().chain([f.score]).chain(f.landmarks.iter().flatten().copied()).collect()).collect(),
        );
        for (i, face) in faces.iter().enumerate() {
            let face_key = format!("{key}#{i}");
            if let (Some(sface), Some(crop)) = (sface.as_mut(), align_112(&rgb, w, h, &face.landmarks)) {
                rec.sface.insert(face_key.clone(), sface.embed(&crop).unwrap());
            }
            if let Some(mesh) = mesh.as_mut() {
                rec.face_mesh.insert(face_key, mesh.eye_ratio(&rgb, w, h, face).unwrap());
            }
        }
    }
    if let Some(path) = model_file("clip_text/clip_text.onnx") {
        let dir = path.parent().unwrap();
        let tokenizer = ClipTokenizer::new(
            &std::fs::read_to_string(dir.join("vocab.json")).unwrap(),
            &std::fs::read_to_string(dir.join("merges.txt")).unwrap(),
        )
        .unwrap();
        let mut model = ClipText::load(&path, tokenizer).unwrap();
        for text in TEXTS {
            rec.clip_text.insert(text.to_owned(), model.embed(text).unwrap());
        }
    }
    if let (Some(path), Some(vocab)) = (model_file("bge_text/bge_small.onnx"), model_file("bge_text/vocab.txt")) {
        let mut model = BgeText::load(&path, &vocab).unwrap();
        for text in TEXTS {
            rec.bge.insert(text.to_owned(), model.embed(text).unwrap());
        }
    }
    rec
}

/// (minimum cosine, maximum absolute difference, count) over vectors present in both recordings.
fn vectors(a: &BTreeMap<String, Vec<f32>>, b: &BTreeMap<String, Vec<f32>>) -> (f64, f64, usize) {
    let (mut min_cos, mut max_abs, mut n) = (1f64, 0f64, 0);
    for (key, x) in a {
        let Some(y) = b.get(key) else { continue };
        assert_eq!(x.len(), y.len(), "{key}: length");
        let (mut dot, mut nx, mut ny) = (0f64, 0f64, 0f64);
        for (p, q) in x.iter().zip(y) {
            let (p, q) = (f64::from(*p), f64::from(*q));
            dot += p * q;
            nx += p * p;
            ny += q * q;
            max_abs = max_abs.max((p - q).abs());
        }
        let cos = if nx == 0.0 && ny == 0.0 { 1.0 } else { dot / (nx.sqrt() * ny.sqrt()) };
        min_cos = min_cos.min(cos);
        n += 1;
    }
    (min_cos, max_abs, n)
}

fn compare(now: &Recording, base: &Recording) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, a, b) in [
        ("clip_image", &now.clip_image, &base.clip_image),
        ("ram_plus_logits", &now.ram_plus_logits, &base.ram_plus_logits),
        ("sface", &now.sface, &base.sface),
        ("clip_text", &now.clip_text, &base.clip_text),
        ("bge", &now.bge, &base.bge),
    ] {
        let (cos, max_abs, n) = vectors(a, b);
        eprintln!("parity {name:16} n={n:3} min_cos={cos:.9} max_abs={max_abs:.3e}");
        if cos < 0.99999 {
            failures.push(format!("{name}: cosine {cos}"));
        }
    }
    let same_tags = now.ram_plus_tags.iter().filter(|(k, v)| base.ram_plus_tags.get(*k) == Some(v)).count();
    eprintln!("parity ram_plus_tags     identical {same_tags}/{}", now.ram_plus_tags.len());
    if same_tags != now.ram_plus_tags.len() {
        failures.push("RAM++ tag sets differ".to_owned());
    }
    let (mut same_faces, mut faces, mut max_dev) = (0, 0, 0f32);
    for (key, dets) in &now.yunet {
        let Some(other) = base.yunet.get(key) else { continue };
        faces += 1;
        if dets.len() == other.len() {
            same_faces += 1;
            for (x, y) in dets.iter().zip(other) {
                for (p, q) in x.iter().zip(y) {
                    max_dev = max_dev.max((p - q).abs());
                }
            }
        }
    }
    eprintln!("parity yunet             same detections {same_faces}/{faces} photos, max coordinate/score deviation {max_dev:.3e}");
    if same_faces != faces || max_dev > 1e-2 {
        failures.push(format!("YuNet detections differ (max deviation {max_dev})"));
    }
    let mut ratio_dev = 0f64;
    let mut ratio_mismatch = 0;
    for (key, r) in &now.face_mesh {
        match (r, base.face_mesh.get(key)) {
            (Some(a), Some(Some(b))) => ratio_dev = ratio_dev.max((a - b).abs()),
            (None, Some(None)) | (_, None) => {}
            _ => ratio_mismatch += 1,
        }
    }
    eprintln!("parity face_mesh         n={} max eye-ratio deviation {ratio_dev:.3e}, presence mismatches {ratio_mismatch}", now.face_mesh.len());
    if ratio_mismatch > 0 || ratio_dev > 1e-3 {
        failures.push(format!("face mesh ratios differ ({ratio_dev}, {ratio_mismatch} mismatches)"));
    }
    failures
}

#[test]
#[ignore = "needs FILEID_TEST_MODELS_DIR, a photo folder and FILEID_NN_PARITY_OUT"]
fn record_and_compare_backends() {
    let Some(out) = std::env::var_os("FILEID_NN_PARITY_OUT") else {
        eprintln!("skip: FILEID_NN_PARITY_OUT is not set");
        return;
    };
    let photo_root = PathBuf::from(std::env::var_os("FILEID_NN_PARITY_PHOTOS").expect("FILEID_NN_PARITY_PHOTOS"));
    let rec = record(&photo_root);
    eprintln!(
        "recorded {} photos, {} faces, {} texts",
        rec.yunet.len().max(rec.clip_image.len()),
        rec.sface.len(),
        rec.clip_text.len()
    );
    std::fs::write(&out, fileid_json::to_vec(&rec).unwrap()).unwrap();
    if let Some(base) = std::env::var_os("FILEID_NN_PARITY_BASELINE") {
        let base: Recording = fileid_json::from_slice(&std::fs::read(base).unwrap()).unwrap();
        let failures = compare(&rec, &base);
        assert!(failures.is_empty(), "{failures:?}");
    }
}
