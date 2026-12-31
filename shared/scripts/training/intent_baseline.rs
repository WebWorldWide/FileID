//! Small search intent baseline. Build with rustc. No crates, model downloads or catalog access.
//! The predictions are labels only. This program performs no file operations.
use std::collections::{BTreeMap, BTreeSet};

const LABELS: [&str; 5] = ["image", "audio", "largest", "newest", "other"];
const OTHER: usize = 4;
type Scores = [f64; 5];
type Features = BTreeSet<String>;
type Example = (usize, Features);

fn features(text: &str) -> Features {
    let mut set = Features::new();
    let text = text.to_ascii_lowercase();
    for word in text
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|s| !s.is_empty())
    {
        set.insert(format!("word={word}"));
        let padded = format!("^{word}$");
        for n in 3..=5 {
            for gram in padded.as_bytes().windows(n) {
                set.insert(std::str::from_utf8(gram).unwrap().to_owned());
            }
        }
    }
    set
}

fn examples(split: usize) -> Vec<Example> {
    let mut rows = Vec::new();
    for line in include_str!("intent_groups.tsv").lines() {
        let mut cols = line.split('\t');
        if cols.next().unwrap().parse::<usize>().unwrap() != split {
            continue;
        }
        let name = cols.next().unwrap();
        let label = LABELS.iter().position(|s| *s == name).unwrap();
        for raw in cols.next().unwrap().split('|') {
            rows.push((label, features(raw)));
            if split == 0 {
                for query in [
                    format!("Please {raw}."),
                    format!("In my folder, {raw}?"),
                    format!("Could you {raw} for me?"),
                ] {
                    rows.push((label, features(&query)));
                }
            } else if split == 1 {
                rows.push((label, features(&format!("Can you {raw}?"))));
            }
        }
    }
    rows
}

#[derive(Default, Clone)]
struct Model(BTreeMap<String, Scores>);

impl Model {
    fn probabilities(&self, x: &Features) -> Scores {
        let mut scores = [0.0; 5];
        for weights in x.iter().filter_map(|key| self.0.get(key)) {
            for (value, weight) in scores.iter_mut().zip(weights) {
                *value += weight;
            }
        }
        let max = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let exps = scores.map(|v| (v - max).exp());
        let sum: f64 = exps.iter().sum();
        exps.map(|p| p / sum)
    }

    fn predict(&self, x: &Features) -> usize {
        let scores = self.probabilities(x);
        let best = scores.iter().position(|&p| p > 0.5);
        best.unwrap_or(OTHER)
    }

    fn train(rows: &[Example], dev: &[Example]) -> Self {
        let mut model = Self::default();
        let mut best = (f64::INFINITY, Self::default());
        for epoch in 0..40 {
            // Cycle the starting row so the same label doesn't always end the epoch.
            for i in 0..rows.len() {
                let (label, x) = &rows[(i + 31 * epoch) % rows.len()];
                let probs = model.probabilities(x);
                let rate = 0.6 / (x.len().max(1) as f64).sqrt();
                for key in x {
                    let weights = model.0.entry(key.clone()).or_default();
                    for (k, weight) in weights.iter_mut().enumerate() {
                        *weight += rate * (f64::from(*label == k) - probs[k]);
                    }
                }
            }
            let loss = dev
                .iter()
                .map(|(y, x)| -model.probabilities(x)[*y].ln())
                .sum::<f64>();
            if loss < best.0 {
                best = (loss, model.clone());
            }
        }
        best.1
    }
}

fn main() {
    let model = Model::train(&examples(0), &examples(1));
    if let Some(query) = std::env::args().nth(1) {
        println!("{}", LABELS[model.predict(&features(&query))]);
        return;
    }
    let mut correct = [0usize; 5];
    let test = examples(2);
    for (y, x) in &test {
        correct[*y] += usize::from(model.predict(x) == *y);
    }
    println!("{} / {} correct", correct.iter().sum::<usize>(), test.len());
    for (name, count) in LABELS.iter().zip(correct) {
        println!("{name}: {count}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balanced_and_separate() {
        let mut seen = BTreeSet::new();
        for (split, count) in [48, 8, 10].into_iter().enumerate() {
            let mut per_class = [0; 5];
            for (label, x) in examples(split) {
                assert!(seen.insert(x));
                per_class[label] += 1;
            }
            assert_eq!(per_class, [count; 5]);
        }
    }

    #[test]
    fn abstains_on_empty_unknown_or_tied_scores() {
        let model = Model::train(&examples(0), &examples(1));
        for query in ["", "123", "☃", "zzzzz"] {
            assert_eq!(model.predict(&features(query)), OTHER);
        }
        assert_eq!(Model::default().predict(&features("photos")), OTHER);
        assert_eq!(model.predict(&features("SHOW MY PHOTOS")), 0);
    }
}
