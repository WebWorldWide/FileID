//! Personal face adapter: a small residual map `y = normalize(x + W·x)` over frozen face embeddings, trained on the
//! user's own confirmations (named people, accepted faces, "not the same person" verdicts). `W` starts at zero, so an
//! untrained adapter is the identity, and weight decay keeps it near the identity. A trained adapter is only adopted
//! when a held-out set of identities shows higher recall at no more than a small precision loss.

use std::collections::BTreeMap;

pub const MAGIC: &[u8; 4] = b"FAD1";

/// Cosines the clustering passes accept an edge at; precision and recall are measured at both.
pub const EVAL_THRESHOLDS: [f32; 2] = [0.54, 0.66];

const MIN_IDENTITIES: usize = 4;
const MIN_FACES_PER_IDENTITY: usize = 2;
const MIN_POSITIVE_PAIRS: usize = 40;
const VALIDATION_FRACTION: f64 = 0.3;
const MAX_PRECISION_LOSS: f64 = 0.005;
const MIN_SEPARATION_GAIN: f64 = 0.02;

#[derive(Debug, Clone, PartialEq)]
pub struct Adapter {
    dim: usize,
    weights: Vec<f32>,
}

impl Adapter {
    pub fn identity(dim: usize) -> Self {
        Self { dim, weights: vec![0.0; dim * dim] }
    }

    pub fn dim(&self) -> usize {
        self.dim
    }

    pub fn is_identity(&self) -> bool {
        self.weights.iter().all(|w| *w == 0.0)
    }

    fn residual(&self, x: &[f32]) -> Vec<f32> {
        let mut out = x.to_vec();
        for (row, weights) in self.weights.chunks_exact(self.dim).enumerate() {
            out[row] += weights.iter().zip(x).map(|(w, v)| w * v).sum::<f32>();
        }
        out
    }

    /// Returns the input unchanged when its length is not the adapter's dimension or the result is degenerate.
    pub fn apply(&self, x: &[f32]) -> Vec<f32> {
        if x.len() != self.dim {
            return x.to_vec();
        }
        let mut out = self.residual(x);
        let norm = out.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !norm.is_finite() || norm <= f32::MIN_POSITIVE {
            return x.to_vec();
        }
        for v in &mut out {
            *v /= norm;
        }
        out
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(8 + self.weights.len() * 4);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&(self.dim as u32).to_le_bytes());
        for w in &self.weights {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (header, body) = bytes.split_at_checked(8)?;
        if &header[..4] != MAGIC {
            return None;
        }
        let dim = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
        if dim == 0 || dim > 1024 || body.len() != dim * dim * 4 {
            return None;
        }
        let weights: Vec<f32> = body.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        weights.iter().all(|w| w.is_finite()).then_some(Self { dim, weights })
    }
}

/// Unit vectors with a group per face. `confirmed` groups hold faces the user said are one person; faces in different
/// groups are different people when both groups are confirmed or the pair is listed in `apart`.
#[derive(Debug, Clone, Default)]
pub struct TrainingSet {
    pub faces: Vec<Vec<f32>>,
    pub group: Vec<u32>,
    pub confirmed: BTreeMap<u32, bool>,
    pub apart: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub epochs: usize,
    pub learning_rate: f32,
    pub positive_margin: f32,
    pub negative_margin: f32,
    pub negative_weight: f32,
    pub decay: f32,
    pub pairs_per_epoch: usize,
    pub seed: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            epochs: 300,
            learning_rate: 0.5,
            positive_margin: 0.80,
            negative_margin: 0.15,
            negative_weight: 1.0,
            decay: 0.0005,
            pairs_per_epoch: 1024,
            seed: 0x5eed_face,
        }
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn members_by_group(set: &TrainingSet) -> BTreeMap<u32, Vec<usize>> {
    let mut members: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (index, group) in set.group.iter().enumerate() {
        members.entry(*group).or_default().push(index);
    }
    members
}

/// Pairs the user has asserted: `true` means the same person.
fn sample_pairs(set: &TrainingSet, members: &BTreeMap<u32, Vec<usize>>, count: usize, rng: &mut Rng) -> Vec<(usize, usize, bool)> {
    let positive_groups: Vec<&Vec<usize>> = members
        .iter()
        .filter(|(group, faces)| set.confirmed.get(group).copied().unwrap_or(false) && faces.len() >= MIN_FACES_PER_IDENTITY)
        .map(|(_, faces)| faces)
        .collect();
    let negative_groups: Vec<u32> = members.keys().copied().collect();
    let apart: std::collections::HashSet<(u32, u32)> = set.apart.iter().flat_map(|&(a, b)| [(a, b), (b, a)]).collect();
    let confirmed = |g: u32| set.confirmed.get(&g).copied().unwrap_or(false);
    let mut pairs = Vec::with_capacity(count);
    let mut attempts = 0;
    while pairs.len() < count && attempts < count * 6 {
        attempts += 1;
        if attempts % 2 == 0 && !positive_groups.is_empty() {
            let faces = positive_groups[rng.below(positive_groups.len())];
            let a = faces[rng.below(faces.len())];
            let b = faces[rng.below(faces.len())];
            if a != b {
                pairs.push((a, b, true));
            }
        } else if attempts % 4 == 1 && !set.apart.is_empty() {
            let (ga, gb) = set.apart[rng.below(set.apart.len())];
            if let (Some(faces_a), Some(faces_b)) = (members.get(&ga), members.get(&gb)) {
                pairs.push((faces_a[rng.below(faces_a.len())], faces_b[rng.below(faces_b.len())], false));
            }
        } else if negative_groups.len() >= 2 {
            let a = rng.below(set.faces.len());
            let b = rng.below(set.faces.len());
            let (ga, gb) = (set.group[a], set.group[b]);
            if ga != gb && ((confirmed(ga) && confirmed(gb)) || apart.contains(&(ga, gb))) {
                pairs.push((a, b, false));
            }
        }
    }
    pairs
}

fn gradient_step(adapter: &mut Adapter, set: &TrainingSet, pairs: &[(usize, usize, bool)], config: &Config) {
    let dim = adapter.dim;
    let mut gradient = vec![0.0f32; dim * dim];
    let mut used = 0usize;
    for &(a, b, same) in pairs {
        let (xa, xb) = (&set.faces[a], &set.faces[b]);
        let (ua, ub) = (adapter.residual(xa), adapter.residual(xb));
        let (na, nb) = (dot(&ua, &ua).sqrt(), dot(&ub, &ub).sqrt());
        if na <= f32::MIN_POSITIVE || nb <= f32::MIN_POSITIVE {
            continue;
        }
        let ya: Vec<f32> = ua.iter().map(|v| v / na).collect();
        let yb: Vec<f32> = ub.iter().map(|v| v / nb).collect();
        let cosine = dot(&ya, &yb);
        let slope = if same {
            if cosine < config.positive_margin { -1.0 } else { continue }
        } else if cosine > config.negative_margin {
            config.negative_weight
        } else {
            continue;
        };
        used += 1;
        for row in 0..dim {
            let ga = slope * (yb[row] - cosine * ya[row]) / na;
            let gb = slope * (ya[row] - cosine * yb[row]) / nb;
            let target = &mut gradient[row * dim..(row + 1) * dim];
            for (column, g) in target.iter_mut().enumerate() {
                *g += ga * xa[column] + gb * xb[column];
            }
        }
    }
    let scale = config.learning_rate / used.max(1) as f32;
    for (w, g) in adapter.weights.iter_mut().zip(&gradient) {
        *w -= scale * g + config.learning_rate * config.decay * *w;
    }
}

/// Pairwise precision and recall of `cosine >= threshold` against identity labels.
pub fn pairwise(vectors: &[Vec<f32>], identity: &[u32], threshold: f32) -> (f64, f64) {
    let (mut true_positive, mut predicted, mut actual) = (0u64, 0u64, 0u64);
    for a in 0..vectors.len() {
        for b in (a + 1)..vectors.len() {
            let same = identity[a] == identity[b];
            let near = dot(&vectors[a], &vectors[b]) >= threshold;
            actual += u64::from(same);
            predicted += u64::from(near);
            true_positive += u64::from(same && near);
        }
    }
    let precision = if predicted == 0 { 1.0 } else { true_positive as f64 / predicted as f64 };
    let recall = if actual == 0 { 1.0 } else { true_positive as f64 / actual as f64 };
    (precision, recall)
}

/// Mean cosine of same-person pairs minus mean cosine of different-person pairs.
pub fn separation(vectors: &[Vec<f32>], identity: &[u32]) -> f64 {
    let (mut same, mut same_count, mut apart, mut apart_count) = (0.0f64, 0u64, 0.0f64, 0u64);
    for a in 0..vectors.len() {
        for b in (a + 1)..vectors.len() {
            let cosine = f64::from(dot(&vectors[a], &vectors[b]));
            if identity[a] == identity[b] {
                same += cosine;
                same_count += 1;
            } else {
                apart += cosine;
                apart_count += 1;
            }
        }
    }
    if same_count == 0 || apart_count == 0 {
        return 0.0;
    }
    same / same_count as f64 - apart / apart_count as f64
}

/// Splits identities (not faces) so no person is in both halves: returns `(train, held_out)` identity lists.
pub fn split_identities(identities: &[u32], held_out_fraction: f64, seed: u64) -> (Vec<u32>, Vec<u32>) {
    let mut unique: Vec<u32> = identities.to_vec();
    unique.sort_unstable();
    unique.dedup();
    Rng(seed | 1).shuffle(&mut unique);
    let held = ((unique.len() as f64 * held_out_fraction).round() as usize).clamp(1.min(unique.len()), unique.len());
    let train = unique.split_off(held);
    (train, unique)
}

fn subset(set: &TrainingSet, groups: &[u32]) -> TrainingSet {
    let keep: std::collections::HashSet<u32> = groups.iter().copied().collect();
    let mut out = TrainingSet::default();
    for (face, group) in set.faces.iter().zip(&set.group) {
        if keep.contains(group) {
            out.faces.push(face.clone());
            out.group.push(*group);
        }
    }
    out.confirmed = set.confirmed.iter().filter(|(g, _)| keep.contains(g)).map(|(g, c)| (*g, *c)).collect();
    out.apart = set.apart.iter().copied().filter(|(a, b)| keep.contains(a) && keep.contains(b)).collect();
    out
}

fn positive_pair_count(set: &TrainingSet) -> usize {
    members_by_group(set)
        .iter()
        .filter(|(group, _)| set.confirmed.get(group).copied().unwrap_or(false))
        .map(|(_, faces)| faces.len() * faces.len().saturating_sub(1) / 2)
        .sum()
}

fn fit(set: &TrainingSet, config: &Config) -> Adapter {
    let mut adapter = Adapter::identity(set.faces[0].len());
    let members = members_by_group(set);
    let mut rng = Rng(config.seed | 1);
    for _ in 0..config.epochs {
        let pairs = sample_pairs(set, &members, config.pairs_per_epoch, &mut rng);
        if pairs.is_empty() {
            break;
        }
        gradient_step(&mut adapter, set, &pairs, config);
    }
    adapter
}

#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    pub threshold: f32,
    pub base: (f64, f64),
    pub adapted: (f64, f64),
    pub base_separation: f64,
    pub adapted_separation: f64,
}

/// Held-out precision and recall before and after the adapter, for each clustering threshold.
pub fn evaluate(adapter: &Adapter, vectors: &[Vec<f32>], identity: &[u32]) -> Vec<Evaluation> {
    let adapted: Vec<Vec<f32>> = vectors.iter().map(|v| adapter.apply(v)).collect();
    let (base_separation, adapted_separation) = (separation(vectors, identity), separation(&adapted, identity));
    EVAL_THRESHOLDS
        .iter()
        .map(|&threshold| Evaluation {
            threshold,
            base: pairwise(vectors, identity, threshold),
            adapted: pairwise(&adapted, identity, threshold),
            base_separation,
            adapted_separation,
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Trained {
    pub adapter: Adapter,
    pub positive_pairs: usize,
    pub validation: Vec<Evaluation>,
}

/// Fits on every confirmed identity but adopts the result only if an adapter fitted on 70% of the identities raises
/// recall and same-versus-different separation on the other 30% without losing more than half a point of precision at
/// both clustering thresholds. Returns `None` when the evidence is too thin or the adapter does not pass.
pub fn train(set: &TrainingSet, config: &Config) -> Option<Trained> {
    train_with_report(set, config).1
}

/// `train`, plus the held-out evaluation of the adapter fitted on the identity split (empty when the evidence is too
/// thin to split).
pub fn train_with_report(set: &TrainingSet, config: &Config) -> (Vec<Evaluation>, Option<Trained>) {
    let Some(first) = set.faces.first() else { return (Vec::new(), None) };
    if set.faces.iter().any(|f| f.len() != first.len()) || set.faces.len() != set.group.len() {
        return (Vec::new(), None);
    }
    let confirmed: Vec<u32> = members_by_group(set)
        .into_iter()
        .filter(|(group, faces)| set.confirmed.get(group).copied().unwrap_or(false) && faces.len() >= MIN_FACES_PER_IDENTITY)
        .map(|(group, _)| group)
        .collect();
    if confirmed.len() < MIN_IDENTITIES || positive_pair_count(&subset(set, &confirmed)) < MIN_POSITIVE_PAIRS {
        return (Vec::new(), None);
    }
    let (train_groups, held_groups) = split_identities(&confirmed, VALIDATION_FRACTION, config.seed);
    let probe = fit(&subset(set, &train_groups), config);
    let held = subset(set, &held_groups);
    let validation = evaluate(&probe, &held.faces, &held.group);
    let passes = validation.iter().all(|e| e.adapted.0 + MAX_PRECISION_LOSS >= e.base.0)
        && validation.iter().any(|e| e.adapted.1 > e.base.1)
        && validation.iter().all(|e| e.adapted_separation >= e.base_separation + MIN_SEPARATION_GAIN);
    if !passes {
        return (validation, None);
    }
    let adapter = fit(set, config);
    let trained = Trained { adapter, positive_pairs: positive_pair_count(set), validation: validation.clone() };
    (validation, Some(trained))
}

#[cfg(test)]
#[path = "face_adapter_tests.rs"]
pub(crate) mod tests;
