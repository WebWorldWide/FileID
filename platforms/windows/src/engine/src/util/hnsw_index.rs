//! Approximate-nearest-neighbour index over `fileid-ann` (HNSW) replacing brute-force cosine past ~5 k vectors: face
//! clustering, restructure clustering, CLIP search. Approximate retrieval can still miss true neighbours.

use fileid_ann::{Index, Params, Scratch};

/// Vectors must be **L2-normalized**: squared Euclidean distance is then monotonic in `1 − cosine`.
pub(crate) struct Graph<V> {
    pub(crate) index: Index,
    pub(crate) values: Vec<V>,
    ef: usize,
}

impl<V> Graph<V> {
    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    pub(crate) fn vector(&self, position: usize) -> &[f32] {
        self.index.vector(position)
    }

    pub(crate) fn from_parts(index: Index, values: Vec<V>, ef: usize) -> Self {
        Self { index, values, ef }
    }
}

const DEFAULT_EF: usize = 100;

pub(crate) fn build<V>(points: Vec<(Vec<f32>, V)>) -> Graph<V> {
    build_with_ef(points, DEFAULT_EF)
}

/// `ef` is the candidate list size of every search on the graph. The build is single-threaded and seeded, so the same
/// points in the same order give the same graph and the same neighbour sets, which face clustering derives cluster IDs
/// and inherited People names from.
pub(crate) fn build_with_ef<V>(points: Vec<(Vec<f32>, V)>, ef: usize) -> Graph<V> {
    let dimension = points.first().map_or(1, |(vector, _)| vector.len().max(1));
    let mut flat = Vec::with_capacity(points.len() * dimension);
    let mut values = Vec::with_capacity(points.len());
    for (mut vector, value) in points {
        vector.resize(dimension, 0.0);
        flat.extend_from_slice(&vector);
        values.push(value);
    }
    Graph { index: Index::build(dimension, flat, Params::default()), values, ef }
}

#[derive(Default)]
pub(crate) struct Searcher {
    scratch: Scratch,
}

impl Searcher {
    /// Ascending squared-L2 distance; for unit vectors cosine = `1 − d/2`.
    pub(crate) fn top_k<V: Clone>(&mut self, graph: &Graph<V>, query: &[f32], k: usize) -> Vec<(V, f32)> {
        graph
            .index
            .search(query, k, graph.ef, &mut self.scratch)
            .into_iter()
            .map(|(position, distance)| (graph.values[position as usize].clone(), distance))
            .collect()
    }
}

/// byte-identical files give identical vectors, and a graph over thousands of tied points spends its edges on copies. Identical vectors share one graph node and are
/// expanded at query time.
pub(crate) struct DedupIndex {
    members: Vec<Vec<usize>>,
    group_of: Vec<usize>,
    index: Graph<usize>,
}

impl DedupIndex {
    pub(crate) fn build(vectors: &[Vec<f32>]) -> Self {
        let mut ids: std::collections::HashMap<Vec<u32>, usize> = std::collections::HashMap::new();
        let mut members: Vec<Vec<usize>> = Vec::new();
        let mut group_of = Vec::with_capacity(vectors.len());
        let mut points = Vec::new();
        for (i, v) in vectors.iter().enumerate() {
            let key: Vec<u32> = v.iter().map(|x| x.to_bits()).collect();
            let g = *ids.entry(key).or_insert_with(|| {
                members.push(Vec::new());
                points.push((v.clone(), members.len() - 1));
                members.len() - 1
            });
            members[g].push(i);
            group_of.push(g);
        }
        Self { members, group_of, index: build(points) }
    }

    /// `(member, squared L2)` excluding `i`: identical ones first, then whole groups by ascending distance until at
    /// least `k` (whole groups, so ties stay the caller's to break).
    pub(crate) fn neighbours(&self, searcher: &mut Searcher, vectors: &[Vec<f32>], i: usize, k: usize) -> Vec<(usize, f32)> {
        let own = self.group_of[i];
        let mut out: Vec<(usize, f32)> = self.members[own].iter().filter(|&&j| j != i).map(|&j| (j, 0.0)).collect();
        if out.len() >= k {
            return out;
        }
        for (g, d) in searcher.top_k(&self.index, &vectors[i], k + 1) {
            if g == own {
                continue;
            }
            out.extend(self.members[g].iter().map(|&j| (j, d)));
            if out.len() >= k {
                break;
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const COUNTED_DIM: usize = 37;
    pub(crate) static COUNTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn norm(mut v: Vec<f32>) -> Vec<f32> {
        let n: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-8);
        for x in &mut v {
            *x /= n;
        }
        v
    }

    fn random_unit(state: &mut u64) -> Vec<f32> {
        norm((0..COUNTED_DIM)
            .map(|_| {
                *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((*state >> 33) as f32 / (1u64 << 31) as f32) - 0.5
            })
            .collect())
    }

    pub(crate) fn evaluations_for<R>(work: impl FnOnce() -> R) -> u64 {
        fileid_ann::take_evaluations();
        let _ = work();
        fileid_ann::take_evaluations()
    }

    /// Counts distance evaluations instead of time so the result does not depend on machine load.
    #[test]
    fn copies_of_a_vector_add_no_graph_work() {
        let _counting = COUNTING.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = 11u64;
        let distinct: Vec<Vec<f32>> = (0..3_500).map(|_| random_unit(&mut state)).collect();
        let mut with_copies = distinct.clone();
        for i in 0..1_700 {
            with_copies.push(distinct[i % 40].clone());
        }
        let plain = |vectors: &[Vec<f32>]| evaluations_for(|| build(vectors.iter().cloned().enumerate().map(|(i, v)| (v, i)).collect()));
        let base = plain(&distinct);
        let naive = plain(&with_copies);
        let deduped = evaluations_for(|| DedupIndex::build(&with_copies));
        eprintln!("EVALS distinct={base} naive-with-copies={naive} deduped-with-copies={deduped}");
        assert!(deduped <= base + base / 20, "copies cost {deduped} evaluations against {base} for the distinct vectors alone");
        let mut searcher = Searcher::default();
        let index = DedupIndex::build(&with_copies);
        let near = index.neighbours(&mut searcher, &with_copies, 3_500, 10);
        assert!(near.len() >= 10 && near.iter().filter(|(_, d)| *d == 0.0).count() >= 10, "a copy's nearest are its identical members");
    }

    /// 16,000 vectors in 64 tight clusters, the graph search must
    /// still reach a query's exact ten nearest, or near matches silently drop out of search.
    #[test]
    fn dense_clusters_keep_routes_to_the_exact_nearest_neighbours() {
        let mut state = 0xF11_E1D1_2345_u64;
        let mut sample = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        let centers: Vec<Vec<f32>> = (0..64).map(|_| norm((0..128).map(|_| sample()).collect())).collect();
        let vectors: Vec<Vec<f32>> = (0..16_000).map(|id| norm(centers[id % 64].iter().map(|c| c + sample() * 0.08).collect())).collect();
        let index = build_with_ef(vectors.iter().cloned().enumerate().map(|(id, v)| (v, id)).collect(), 64);
        let mut searcher = Searcher::default();
        let recalls: Vec<f64> = (0..20)
            .map(|query| {
                let target = &vectors[query * 797];
                let found: Vec<usize> = searcher.top_k(&index, target, 10).into_iter().map(|(id, _)| id).collect();
                let mut exact: Vec<(f32, usize)> =
                    vectors.iter().enumerate().map(|(id, v)| (v.iter().zip(target).map(|(a, b)| (a - b) * (a - b)).sum(), id)).collect();
                exact.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let expected: std::collections::HashSet<usize> = exact[..10].iter().map(|(_, id)| *id).collect();
                found.iter().filter(|id| expected.contains(id)).count() as f64 / 10.0
            })
            .collect();
        let worst = recalls.iter().copied().fold(1.0, f64::min);
        let mean = recalls.iter().sum::<f64>() / recalls.len() as f64;
        assert!(worst >= 0.9 && mean >= 0.98, "recall worst {worst}, mean {mean}");
    }

    #[test]
    fn nearest_neighbor_recovers_itself() {
        let points = vec![
            (norm(vec![1.0, 0.0, 0.0]), "x"),
            (norm(vec![0.0, 1.0, 0.0]), "y"),
            (norm(vec![0.0, 0.0, 1.0]), "z"),
        ];
        let idx = build(points);
        let hits = Searcher::default().top_k(&idx, &norm(vec![1.0, 0.0, 0.0]), 1);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "x");
        assert!(hits[0].1 < 1e-3, "self-distance should be ~0, got {}", hits[0].1);
    }

    #[test]
    fn ranking_matches_cosine_similarity() {
        let points = vec![
            (norm(vec![1.0, 0.0]), "x"),
            (norm(vec![1.0, 1.0]), "xy"),
            (norm(vec![0.0, 1.0]), "y"),
        ];
        let idx = build(points);
        let hits = Searcher::default().top_k(&idx, &norm(vec![1.0, 0.0]), 3);
        let labels: Vec<&str> = hits.iter().map(|h| h.0).collect();
        assert_eq!(labels, vec!["x", "xy", "y"]);
    }

    #[test]
    fn empty_index_search_yields_no_hits() {
        let idx: Graph<&str> = build(Vec::<(Vec<f32>, &str)>::new());
        let hits = Searcher::default().top_k(&idx, &norm(vec![1.0, 0.0]), 5);
        assert!(hits.is_empty());
    }

    #[test]
    fn build_is_deterministic_across_runs() {
        // Guards the fixed seed: near-collinear vectors make the neighbour set seed-sensitive, and two builds must
        // return identical orderings.
        let mk = || -> Vec<(Vec<f32>, usize)> {
            (0..256usize)
                .map(|i| {
                    let a = (i as f32) * 0.013;
                    (norm(vec![a.cos(), a.sin(), (a * 0.5).cos(), (a * 0.5).sin()]), i)
                })
                .collect()
        };
        let idx_a = build(mk());
        let q = norm(vec![1.0, 0.05, 0.9, 0.1]);
        let ha: Vec<usize> = Searcher::default().top_k(&idx_a, &q, 16).into_iter().map(|h| h.0).collect();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let mk = &mk;
                let q = &q;
                let ha = &ha;
                scope.spawn(move || {
                    let idx_b = build(mk());
                    let hb: Vec<usize> = Searcher::default().top_k(&idx_b, q, 16).into_iter().map(|h| h.0).collect();
                    assert_eq!(*ha, hb, "HNSW kNN ordering must be deterministic across builds");
                });
            }
        });
    }
}
