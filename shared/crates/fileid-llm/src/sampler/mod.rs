// SPDX-License-Identifier: Apache-2.0
//! Token sampling: greedy, or temperature with optional top-k and top-p (nucleus).

use crate::rng::Rng;

#[derive(Debug, Clone, Copy)]
pub struct SamplerConfig {
    /// At or below zero the sampler is greedy.
    pub temperature: f32,
    /// Zero keeps every token.
    pub top_k: usize,
    pub top_p: f32,
    pub seed: u64,
}

impl Default for SamplerConfig {
    fn default() -> Self {
        Self {
            temperature: 0.0,
            top_k: 0,
            top_p: 1.0,
            seed: 0,
        }
    }
}

pub struct Sampler {
    config: SamplerConfig,
    rng: Rng,
}

/// Logits more than this many nats below the best are dropped before sorting.
const NEGLIGIBLE: f32 = 25.0;

/// Index of the largest value, preferring the lowest index on ties.
pub fn argmax(logits: &[f32]) -> u32 {
    let mut best = 0;
    for (i, v) in logits.iter().enumerate() {
        if *v > logits[best] {
            best = i;
        }
    }
    best as u32
}

impl Sampler {
    pub fn new(config: SamplerConfig) -> Self {
        Self {
            rng: Rng::new(config.seed),
            config,
        }
    }

    pub fn sample(&mut self, logits: &[f32]) -> u32 {
        if self.config.temperature <= 0.0 {
            return argmax(logits);
        }
        let best = logits[argmax(logits) as usize];
        let temperature = self.config.temperature;
        let mut candidates: Vec<(u32, f32)> = logits
            .iter()
            .enumerate()
            .filter(|(_, l)| (**l - best) / temperature > -NEGLIGIBLE)
            .map(|(i, l)| (i as u32, *l))
            .collect();
        if candidates.is_empty() {
            // Non-finite logits can leave nothing inside the window; the greedy choice stands in.
            return argmax(logits);
        }
        let by_logit = |a: &(u32, f32), b: &(u32, f32)| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0));
        let keep = self.config.top_k;
        if keep > 0 && keep < candidates.len() {
            candidates.select_nth_unstable_by(keep - 1, by_logit);
            candidates.truncate(keep);
        }
        candidates.sort_by(by_logit);

        let top = candidates[0].1;
        let mut weights: Vec<f32> = candidates
            .iter()
            .map(|(_, l)| ((l - top) / temperature).exp())
            .collect();
        let total: f32 = weights.iter().sum();
        weights.iter_mut().for_each(|w| *w /= total);

        let mut cumulative = 0.0;
        let mut cut = weights.len();
        for (i, w) in weights.iter().enumerate() {
            cumulative += w;
            if cumulative >= self.config.top_p {
                cut = i + 1;
                break;
            }
        }
        let mass: f32 = weights[..cut].iter().sum();
        let mut target = self.rng.next_f32() * mass;
        for (i, w) in weights[..cut].iter().enumerate() {
            if target < *w {
                return candidates[i].0;
            }
            target -= w;
        }
        candidates[cut - 1].0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(temperature: f32, top_k: usize, top_p: f32, seed: u64) -> SamplerConfig {
        SamplerConfig {
            temperature,
            top_k,
            top_p,
            seed,
        }
    }

    #[test]
    fn greedy_picks_the_lowest_index_among_ties() {
        assert_eq!(argmax(&[1.0, 5.0, 5.0, 2.0]), 1);
        assert_eq!(
            Sampler::new(SamplerConfig::default()).sample(&[0.0, 0.0, 0.0]),
            0
        );
    }

    #[test]
    fn temperature_zero_equals_greedy_for_every_seed() {
        let logits = [0.1, 2.0, -1.0, 1.9];
        for seed in 0..20 {
            assert_eq!(Sampler::new(config(0.0, 5, 0.5, seed)).sample(&logits), 1);
        }
    }

    #[test]
    fn same_seed_gives_the_same_sequence() {
        let logits: Vec<f32> = (0..50).map(|i| (i as f32 * 0.37).sin()).collect();
        let run = |seed| {
            let mut s = Sampler::new(config(1.0, 0, 1.0, seed));
            (0..30).map(|_| s.sample(&logits)).collect::<Vec<_>>()
        };
        assert_eq!(run(5), run(5));
        assert_ne!(run(5), run(6));
    }

    #[test]
    fn top_k_never_leaves_the_k_best() {
        let logits = [0.0, 3.0, 2.0, 2.5, -1.0, 1.0];
        let mut s = Sampler::new(config(2.0, 3, 1.0, 1));
        for _ in 0..500 {
            assert!([1, 2, 3].contains(&s.sample(&logits)));
        }
    }

    #[test]
    fn top_p_keeps_only_the_nucleus() {
        let logits = [10.0, 9.0, 0.0, 0.0, 0.0];
        let mut s = Sampler::new(config(1.0, 0, 0.5, 2));
        for _ in 0..300 {
            assert_eq!(s.sample(&logits), 0);
        }
        let mut s = Sampler::new(config(1.0, 0, 0.9, 2));
        let picks: Vec<u32> = (0..300).map(|_| s.sample(&logits)).collect();
        assert!(picks.iter().all(|p| *p <= 1) && picks.contains(&1));
    }

    #[test]
    fn sampled_frequencies_follow_the_softmax() {
        let logits = [0.0f32, 1.0, 2.0];
        let mut s = Sampler::new(config(1.0, 0, 1.0, 9));
        let mut counts = [0usize; 3];
        for _ in 0..20000 {
            counts[s.sample(&logits) as usize] += 1;
        }
        let total: f32 = logits.iter().map(|l| l.exp()).sum();
        for (c, l) in counts.iter().zip(&logits) {
            let want = l.exp() / total;
            assert!((*c as f32 / 20000.0 - want).abs() < 0.02);
        }
    }

    #[test]
    fn a_positive_infinite_logit_wins_at_any_temperature() {
        let logits = [0.0, f32::INFINITY, 1.0];
        for temperature in [0.5, 1.0, 3.0] {
            let mut s = Sampler::new(config(temperature, 0, 1.0, 4));
            assert_eq!(s.sample(&logits), 1, "temperature {temperature}");
        }
    }

    #[test]
    fn all_nan_logits_return_an_index_without_panicking() {
        let logits = [f32::NAN; 4];
        let mut s = Sampler::new(config(1.0, 2, 0.9, 4));
        assert!(s.sample(&logits) < 4);
    }

    #[test]
    fn top_p_zero_keeps_only_the_best_token() {
        let logits = [0.5, 2.0, 1.0];
        let mut s = Sampler::new(config(1.0, 0, 0.0, 3));
        assert!((0..100).all(|_| s.sample(&logits) == 1));
    }

    #[test]
    fn top_k_larger_than_the_vocabulary_keeps_everything() {
        let logits = [0.0, 0.0, 0.0];
        let mut s = Sampler::new(config(1.0, 50, 1.0, 1));
        let picks: Vec<u32> = (0..300).map(|_| s.sample(&logits)).collect();
        assert!(picks.iter().all(|p| *p < 3));
        assert!((0..3).all(|i| picks.contains(&i)));
    }
}
