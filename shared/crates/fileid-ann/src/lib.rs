//! Approximate nearest-neighbour search over fixed-width `f32` vectors by squared Euclidean distance (for unit vectors
//! the order is the cosine order). A hierarchical navigable small-world graph: build is deterministic for a given seed,
//! vector order and parameters, and a snapshot read back is validated completely before it is returned.

mod distance;
mod search;
mod snapshot;

use std::cmp::Reverse;

pub use search::Scratch;

/// Neighbours per node on the upper layers of an index built with default parameters.
pub const DEFAULT_M: usize = 32;
const NONE: u32 = u32::MAX;
const MAX_LEVEL: usize = 15;

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Neighbours kept per node on the upper layers; the base layer keeps twice as many.
    pub m: usize,
    /// Candidate list size while inserting; larger builds a better graph more slowly.
    pub ef_construction: usize,
    pub seed: u64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            m: DEFAULT_M,
            ef_construction: 100,
            seed: 0xF11E_1D00,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Index {
    dimension: usize,
    m: usize,
    vectors: Vec<f32>,
    levels: Vec<u8>,
    base: Vec<u32>,
    upper_start: Vec<usize>,
    upper: Vec<u32>,
    entry: u32,
}

#[cfg(feature = "count-evaluations")]
thread_local! {
    static EVALUATIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Distance evaluations made by this thread since it last called this.
#[cfg(feature = "count-evaluations")]
pub fn take_evaluations() -> u64 {
    EVALUATIONS.with(|count| count.replace(0))
}

impl Index {
    /// `vectors` holds `dimension` floats per point, back to back.
    pub fn build(dimension: usize, vectors: Vec<f32>, params: Params) -> Self {
        assert!(
            dimension > 0 && vectors.len().is_multiple_of(dimension),
            "vector length is not a multiple of the dimension"
        );
        assert!(
            params.m >= 2 && params.ef_construction >= 1,
            "degenerate index parameters"
        );
        let count = vectors.len() / dimension;
        assert!(count < NONE as usize, "too many points");
        let levels = assign_levels(count, params.m, params.seed);
        let mut upper_start = Vec::with_capacity(count + 1);
        let mut total = 0;
        for &level in &levels {
            upper_start.push(total);
            total += level as usize * params.m;
        }
        upper_start.push(total);
        let mut index = Self {
            dimension,
            m: params.m,
            vectors,
            levels,
            base: vec![NONE; count * 2 * params.m],
            upper_start,
            upper: vec![NONE; total],
            entry: NONE,
        };
        index.insert_all(params.ef_construction);
        index
    }

    pub fn len(&self) -> usize {
        self.levels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    pub fn dimension(&self) -> usize {
        self.dimension
    }

    pub fn vector(&self, id: usize) -> &[f32] {
        &self.vectors[id * self.dimension..(id + 1) * self.dimension]
    }

    /// The `k` nearest points as `(id, squared distance)`, nearest first, ties by id; a query of the wrong width has none. `ef` is the candidate list size:
    /// larger finds more of the true neighbours and costs more; below `k` it is raised to `k`.
    pub fn search(&self, query: &[f32], k: usize, ef: usize, scratch: &mut Scratch) -> Vec<(u32, f32)> {
        if self.entry == NONE || k == 0 || query.len() != self.dimension {
            return Vec::new();
        }
        let mut nearest = Vec::with_capacity(ef.max(k));
        self.descend_into(query, 1, scratch, &mut nearest);
        self.search_layer(query, &mut nearest, ef.max(k), 0, scratch);
        nearest.truncate(k);
        nearest.into_iter().map(|(distance, id)| (id, distance)).collect()
    }

    fn neighbours(&self, node: u32, layer: usize) -> &[u32] {
        let node = node as usize;
        if layer == 0 {
            &self.base[node * 2 * self.m..(node + 1) * 2 * self.m]
        } else {
            let start = self.upper_start[node] + (layer - 1) * self.m;
            &self.upper[start..start + self.m]
        }
    }

    fn neighbours_mut(&mut self, node: u32, layer: usize) -> &mut [u32] {
        let node = node as usize;
        if layer == 0 {
            &mut self.base[node * 2 * self.m..(node + 1) * 2 * self.m]
        } else {
            let start = self.upper_start[node] + (layer - 1) * self.m;
            &mut self.upper[start..start + self.m]
        }
    }

    fn capacity(&self, layer: usize) -> usize {
        if layer == 0 { 2 * self.m } else { self.m }
    }

    fn top_level(&self) -> usize {
        self.levels[self.entry as usize] as usize
    }

    fn insert_all(&mut self, ef_construction: usize) {
        let mut scratch = Scratch::default();
        let mut query = Vec::with_capacity(self.dimension);
        let mut nearest = Vec::with_capacity(ef_construction.max(1));
        let mut chosen = Vec::with_capacity(self.m);
        let mut candidates = Vec::with_capacity(2 * self.m + 1);
        let mut kept = Vec::with_capacity(2 * self.m);
        for node in 0..self.len() as u32 {
            if self.entry == NONE {
                self.entry = node;
                continue;
            }
            let level = self.levels[node as usize] as usize;
            query.clear();
            query.extend_from_slice(self.vector(node as usize));
            let top = self.top_level();
            self.descend_into(&query, level + 1, &mut scratch, &mut nearest);
            for layer in (0..=level.min(top)).rev() {
                self.search_layer(&query, &mut nearest, ef_construction, layer, &mut scratch);
                self.select_into(&nearest, self.m, &mut chosen);
                self.connect(node, layer, &chosen, &mut candidates, &mut kept);
            }
            if level > top {
                self.entry = node;
            }
        }
    }

    /// Greedy walk from the entry point down to layer `stop`, writing the best node found there into `nearest`.
    fn descend_into(&self, query: &[f32], stop: usize, scratch: &mut Scratch, nearest: &mut Vec<(f32, u32)>) {
        let entry = self.entry;
        nearest.clear();
        nearest.push((self.distance_to(query, entry), entry));
        for layer in (stop..=self.top_level()).rev() {
            self.search_layer(query, nearest, 1, layer, scratch);
        }
    }

    fn distance_to(&self, query: &[f32], node: u32) -> f32 {
        distance::squared_l2(query, self.vector(node as usize))
    }

    /// The diversity heuristic: walking candidates nearest first, keep one only if it is closer to the new point than to
    /// every neighbour already kept, so edges fan out in different directions instead of all pointing into one cluster.
    fn select_into(&self, candidates: &[(f32, u32)], limit: usize, kept: &mut Vec<(f32, u32)>) {
        kept.clear();
        for &(distance, id) in candidates {
            if kept.len() == limit {
                break;
            }
            let other = self.vector(id as usize);
            if kept
                .iter()
                .all(|&(_, near)| distance::squared_l2(other, self.vector(near as usize)) > distance)
            {
                kept.push((distance, id));
            }
        }
    }

    fn connect(
        &mut self,
        node: u32,
        layer: usize,
        chosen: &[(f32, u32)],
        candidates: &mut Vec<(f32, u32)>,
        kept: &mut Vec<(f32, u32)>,
    ) {
        let slots = self.neighbours_mut(node, layer);
        for (slot, &(_, id)) in slots.iter_mut().zip(chosen) {
            *slot = id;
        }
        for &(distance, id) in chosen {
            self.link(id, layer, node, distance, candidates, kept);
        }
    }

    /// Adds `node` to `owner`'s list; a full list is re-selected from its members plus the newcomer.
    fn link(
        &mut self,
        owner: u32,
        layer: usize,
        node: u32,
        distance: f32,
        candidates: &mut Vec<(f32, u32)>,
        kept: &mut Vec<(f32, u32)>,
    ) {
        let capacity = self.capacity(layer);
        let list = self.neighbours(owner, layer);
        if let Some(free) = list.iter().position(|&id| id == NONE) {
            self.neighbours_mut(owner, layer)[free] = node;
            return;
        }
        let from = self.vector(owner as usize);
        candidates.clear();
        candidates.extend(
            list.iter()
                .map(|&id| (distance::squared_l2(from, self.vector(id as usize)), id)),
        );
        candidates.push((distance, node));
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        self.select_into(candidates, capacity, kept);
        let slots = self.neighbours_mut(owner, layer);
        slots.fill(NONE);
        for (slot, &(_, id)) in slots.iter_mut().zip(kept.iter()) {
            *slot = id;
        }
    }
}

/// Each level is reached with probability `1/m`, drawn from a seeded generator so a build repeats exactly.
fn assign_levels(count: usize, m: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    (0..count)
        .map(|_| {
            let mut level = 0;
            while level < MAX_LEVEL && next() % m as u64 == 0 {
                level += 1;
            }
            level as u8
        })
        .collect()
}

fn pack(distance: f32, id: u32) -> u64 {
    (u64::from(distance.to_bits()) << 32) | u64::from(id)
}

fn unpack(key: u64) -> (f32, u32) {
    (f32::from_bits((key >> 32) as u32), key as u32)
}

type MinHeap = std::collections::BinaryHeap<Reverse<u64>>;
