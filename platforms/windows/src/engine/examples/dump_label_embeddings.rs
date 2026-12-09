//! Prompt-ensembled CLIP text embeddings for a label list (one per line) as raw little-endian f32 rows: the matrix
//! behind the RAM++ x CLIP agreement experiment and `--matrix` of `shared/scripts/eval/tag_eval.py`. Reads the CLIP
//! text model from `FILEID_MODELS_DIR`.
//!   cargo run --example dump_label_embeddings -- <labels.txt> <out.f32>

use fileid_engine::util::error::{bail, Result};
use fileid_engine::models::clip_text::{self, ClipText};
use fileid_engine::models::scene_vocab::PROMPT_TEMPLATES;
use fileid_engine::models::ClipTokenizer;

const BATCH: usize = 64;

fn main() -> Result<()> {
    use fileid_engine::logging::{self, Logger, Stdout};
    logging::install(Logger::new(logging::log_filter(Some("info"))).text(Stdout, fileid_log::level_filters::LevelFilter::TRACE, true))?;
    let args: Vec<String> = std::env::args().collect();
    let [_, labels_path, out_path] = args.as_slice() else {
        bail!("usage: dump_label_embeddings <labels.txt> <out.f32>");
    };
    let labels: Vec<String> = std::fs::read_to_string(labels_path)?
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let weights = clip_text::default_weights_path()?;
    let dir = weights.parent().expect("clip_text weights have a parent dir");
    let vocab = std::fs::read_to_string(dir.join("vocab.json"))?;
    let merges = std::fs::read_to_string(dir.join("merges.txt"))?;
    let mut model = ClipText::load(&weights, ClipTokenizer::new(&vocab, &merges)?)?;

    let started = std::time::Instant::now();
    let prompts: Vec<String> = labels
        .iter()
        .flat_map(|label| PROMPT_TEMPLATES.iter().map(move |t| t.replace("{}", label)))
        .collect();
    let mut embeddings: Vec<Vec<f32>> = Vec::with_capacity(prompts.len());
    for chunk in prompts.chunks(BATCH) {
        match model.embed_batch(chunk) {
            Ok(embs) => embeddings.extend(embs),
            Err(_) => {
                for prompt in chunk {
                    embeddings.push(model.embed(prompt)?);
                }
            }
        }
    }
    let mut bytes = Vec::with_capacity(labels.len() * 512 * 4);
    for group in embeddings.chunks(PROMPT_TEMPLATES.len()) {
        let dim = group[0].len();
        let mut acc = vec![0f32; dim];
        for emb in group {
            for (a, v) in acc.iter_mut().zip(emb) {
                *a += *v;
            }
        }
        let norm = acc.iter().map(|v| v * v).sum::<f32>().sqrt().max(f32::EPSILON);
        for v in acc {
            bytes.extend_from_slice(&(v / norm).to_le_bytes());
        }
    }
    std::fs::write(out_path, &bytes)?;
    println!("wrote {} rows to {out_path} in {:.1} s", labels.len(), started.elapsed().as_secs_f64());
    Ok(())
}
