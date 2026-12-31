// BGE-small-en-v1.5 document embeddings: 384-d, L2-normalized, stored in `text_embeddings` (a different vector space
// from CLIP). Some exports drop token_type_ids, so it is bound only when advertised.

use crate::util::vector_math::l2_normalize;
use std::path::{Path, PathBuf};

use crate::util::error::{Context, Result, bail, ensure, format_err};
use super::inference::{Array2, Dim, Dtype, InferenceSession, Input, InputSpec};
use super::wordpiece_tokenizer::WordPieceTokenizer;

const HIDDEN: usize = 384;
const MAX_SEQ: usize = 256;

pub struct BgeText {
    session: InferenceSession,
    input_names: Vec<String>,
    tokenizer: WordPieceTokenizer,
}

impl BgeText {
    pub fn load<P: AsRef<Path>>(weights: P, vocab_txt: P) -> Result<Self> {
        let weights = weights.as_ref();
        if !weights.exists() {
            bail!("BGE weights missing at {}", weights.display());
        }
        let tokenizer = WordPieceTokenizer::from_vocab_file(vocab_txt.as_ref(), true)
            .context("loading BGE vocab.txt")?;

        // Tiny encoder over short strings: must not contend on the accelerator queue at scan start.
        let sequence = [Dim::Fixed(1), Dim::Symbol("S")];
        let session = InferenceSession::load(
            "BGE",
            weights,
            &["input_ids", "attention_mask", "token_type_ids"].map(|name| InputSpec::named(name, Dtype::I64, &sequence)),
        )?;
        fileid_log::info!(model = "BGE-small-en-v1.5", backend = super::inference::NN_CPU, "loaded");
        let input_names: Vec<String> = session.input_names().to_vec();

        let mut model = Self { session, input_names, tokenizer };
        let _ = model.embed("warmup")?;
        fileid_log::info!(model = "BGE-small-en-v1.5", "warmup complete");
        Ok(model)
    }

    /// An empty/whitespace string still yields a deterministic vector (the `[CLS]`/`[SEP]` pair alone).
    pub fn embed(&mut self, text: &str) -> Result<Vec<f32>> {
        let enc = self.tokenizer.encode(text, MAX_SEQ);
        let n = enc.ids.len();
        let mut ids = Array2::<i64>::zeros([1, n]);
        let mut mask = Array2::<i64>::zeros([1, n]);
        let mut type_ids = Array2::<i64>::zeros([1, n]);
        for i in 0..n {
            ids[[0, i]] = enc.ids[i];
            mask[[0, i]] = enc.attention_mask[i];
            type_ids[[0, i]] = enc.type_ids[i];
        }
        let mut ids_opt = Some(Input::from(ids));
        let mut mask_opt = Some(Input::from(mask));
        let mut type_opt = Some(Input::from(type_ids));
        let inputs: Vec<(&str, Input)> = self
            .input_names
            .iter()
            .filter_map(|name| match name.as_str() {
                "input_ids" => ids_opt.take().map(|v| (name.as_str(), v)),
                "attention_mask" => mask_opt.take().map(|v| (name.as_str(), v)),
                "token_type_ids" => type_opt.take().map(|v| (name.as_str(), v)),
                _ => None,
            })
            .collect();

        // Several sessions of one model are a pool already spreading documents over the cores; each keeps its run on its
        // own thread (4 single-threaded sessions: 62 docs/s, 4 sharing the worker pool: 43-48, DECISIONS 2026-12-08).
        let pooled = self.session.sessions_of_model() > 1;
        let session = &mut self.session;
        let output = if pooled { super::inference::single_threaded(|| session.run(inputs)) } else { session.run(inputs) }
            .context("BGE session.run")?
            .into_iter()
            .next()
            .ok_or_else(|| format_err!("BGE produced no outputs"))?;
        let (shape, data) = (&output.shape, &output.data);
        if shape.len() != 3 || shape[2] != HIDDEN {
            bail!("BGE output shape {:?} != (1, seq, {HIDDEN})", shape);
        }
        // A malformed or wrong-variant ONNX can report a sequence length that disagrees with the tokens fed; validate
        // so it is a per-file error, not an index-OOB panic that kills the scan worker.
        let seq = shape[1];
        if shape[0] != 1 || seq != enc.attention_mask.len() || data.len() < seq * HIDDEN {
            bail!(
                "BGE output shape {:?} inconsistent with {} input tokens (HIDDEN={HIDDEN})",
                shape,
                enc.attention_mask.len()
            );
        }

        let mut emb = vec![0f32; HIDDEN];
        let mut total: f32 = 0.0;
        for t in 0..seq {
            let m = enc.attention_mask[t] as f32;
            if m == 0.0 {
                continue;
            }
            total += m;
            for h in 0..HIDDEN {
                emb[h] += data[t * HIDDEN + h] * m;
            }
        }
        if total > 0.0 {
            for x in &mut emb {
                *x /= total;
            }
        }
        l2_normalize(&mut emb);
        // l2_normalize's max(1e-8) floor passes NaN through; never persist one.
        ensure!(emb.iter().all(|v| v.is_finite()), "BGE produced a non-finite embedding");
        Ok(emb)
    }
}

pub fn default_weights_path() -> Result<PathBuf> {
    super::weights::bge_text()
}

pub fn default_vocab_path() -> Result<PathBuf> {
    super::weights::model_artifact("bge_text", "vocab.txt", "bge_text/vocab.txt")
}

#[cfg(test)]
mod golden_tests {
    use super::*;
    use crate::models::golden::{check, model_file, Probe, Tolerance};

    const PATH: &str = "bge_text/bge_small.onnx";

    #[test]
    fn embeddings_match_the_golden_vectors() {
        let (Some(path), Some(vocab)) = (model_file(PATH), model_file("bge_text/vocab.txt")) else { return };
        let mut model = BgeText::load(&path, &vocab).unwrap();
        let short = model.embed("invoice").unwrap();
        let long = model.embed("Quarterly invoice for the office printer, paid by bank transfer on 3 March").unwrap();
        check(
            "bge_text",
            PATH,
            "the texts \"invoice\" and \"Quarterly invoice for the office printer, paid by bank transfer on 3 March\" through the BGE WordPiece tokenizer; mean-pooled L2-normalized 384-d embeddings",
            Tolerance { max_abs: 1e-4, rel_norm: 1e-4 },
            &[
                Probe { name: "short", shape: vec![384], values: &short },
                Probe { name: "long", shape: vec![384], values: &long },
            ],
        );
    }

    #[test]
    fn concurrent_sessions_share_one_model_and_embed_like_one_session() {
        let (Some(path), Some(vocab)) = (model_file(PATH), model_file("bge_text/vocab.txt")) else { return };
        let texts: Vec<String> = (0..24).map(|i| "invoice for the office printer ".repeat(1 + i * 3)).collect();
        let mut serial = BgeText::load(&path, &vocab).unwrap();
        let expected: Vec<Vec<f32>> = texts.iter().map(|text| serial.embed(text).unwrap()).collect();
        let pool: Vec<_> = (0..4).map(|_| crate::util::sync::Mutex::new(BgeText::load(&path, &vocab).unwrap())).collect();
        assert!(pool.iter().all(|session| session.lock().session.shares_weights_with(&serial.session)));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let results: Vec<(usize, Vec<f32>)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..4)
                .map(|worker| {
                    let (pool, texts, next) = (&pool, &texts, &next);
                    scope.spawn(move || {
                        let mut done = Vec::new();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(text) = texts.get(i) else { break };
                            done.push((i, crate::models::checkout(pool, worker).embed(text).unwrap()));
                        }
                        done
                    })
                })
                .collect();
            workers.into_iter().flat_map(|worker| worker.join().unwrap()).collect()
        });
        assert_eq!(results.len(), texts.len());
        for (i, embedding) in results {
            assert_eq!(embedding, expected[i], "text {i}");
        }
    }
}
