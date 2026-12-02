use fileid_ann::{Index, Params, Scratch};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unit_float(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    }
}

fn normalise(mut vector: Vec<f32>) -> Vec<f32> {
    let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-8);
    vector.iter_mut().for_each(|x| *x /= norm);
    vector
}

fn clustered(count: usize, dimension: usize, clusters: usize, noise: f32, seed: u64) -> Vec<Vec<f32>> {
    let mut rng = Rng(seed);
    let centres: Vec<Vec<f32>> = (0..clusters)
        .map(|_| normalise((0..dimension).map(|_| rng.unit_float()).collect()))
        .collect();
    (0..count)
        .map(|i| {
            normalise(
                centres[i % clusters]
                    .iter()
                    .map(|c| c + rng.unit_float() * noise)
                    .collect(),
            )
        })
        .collect()
}

fn distance(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}

fn exact(points: &[Vec<f32>], query: &[f32], k: usize) -> Vec<u32> {
    let mut all: Vec<(f32, u32)> = points
        .iter()
        .enumerate()
        .map(|(i, p)| (distance(p, query), i as u32))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    all[..k].iter().map(|&(_, id)| id).collect()
}

fn build(points: &[Vec<f32>]) -> Index {
    Index::build(
        points[0].len(),
        points.iter().flatten().copied().collect(),
        Params::default(),
    )
}

fn recall(index: &Index, points: &[Vec<f32>], queries: &[Vec<f32>], ef: usize) -> f64 {
    let mut scratch = Scratch::default();
    let hits: usize = queries
        .iter()
        .map(|query| {
            let want = exact(points, query, 10);
            index
                .search(query, 10, ef, &mut scratch)
                .iter()
                .filter(|(id, _)| want.contains(id))
                .count()
        })
        .sum();
    hits as f64 / (10 * queries.len()) as f64
}

#[test]
fn recall_at_ten_is_high_on_face_and_clip_shaped_vectors() {
    for (count, dimension, clusters, ef, floor) in [
        (1_000, 128, 40, 100, 0.99),
        (4_000, 128, 150, 100, 0.98),
        (2_000, 512, 100, 200, 0.98),
    ] {
        let all = clustered(count + 100, dimension, clusters, 0.2, 7);
        let (points, queries) = all.split_at(count);
        let index = build(points);
        let found = recall(&index, points, queries, ef);
        assert!(found >= floor, "recall {found} for {count} x {dimension}");
    }
}

#[test]
fn a_large_candidate_list_returns_the_exact_neighbours() {
    let all = clustered(2_100, 64, 2_100, 0.0, 3);
    let (points, queries) = all.split_at(2_000);
    let index = build(points);
    assert!(recall(&index, points, queries, 2_000) >= 0.999);
}

#[test]
fn results_are_nearest_first_and_a_stored_point_finds_itself() {
    let points = clustered(500, 32, 10, 0.3, 11);
    let index = build(&points);
    let mut scratch = Scratch::default();
    for id in [0usize, 123, 499] {
        let hits = index.search(&points[id], 10, 50, &mut scratch);
        assert_eq!(hits[0].0 as usize, id);
        assert!(hits.windows(2).all(|pair| pair[0].1 <= pair[1].1));
    }
}

#[test]
fn the_same_input_builds_the_same_index_and_a_new_seed_a_different_one() {
    let points = clustered(800, 16, 8, 0.25, 5);
    let flat: Vec<f32> = points.iter().flatten().copied().collect();
    let write = |seed| {
        let mut bytes = Vec::new();
        Index::build(
            16,
            flat.clone(),
            Params {
                seed,
                ..Params::default()
            },
        )
        .write(&mut bytes)
        .unwrap();
        bytes
    };
    assert_eq!(write(1), write(1));
    assert_ne!(write(1), write(2));
}

#[test]
fn degenerate_inputs_do_not_panic() {
    let empty = Index::build(4, Vec::new(), Params::default());
    assert!(empty.is_empty());
    assert!(empty.search(&[0.0; 4], 5, 10, &mut Scratch::default()).is_empty());
    let one = Index::build(2, vec![1.0, 0.0], Params::default());
    assert_eq!(one.search(&[1.0, 0.0], 5, 10, &mut Scratch::default()), vec![(0, 0.0)]);
    assert!(one.search(&[1.0], 5, 10, &mut Scratch::default()).is_empty());
    let same = Index::build(3, [0.5f32, 0.5, 0.5].repeat(300), Params::default());
    assert_eq!(same.search(&[0.5, 0.5, 0.5], 10, 40, &mut Scratch::default()).len(), 10);
}

fn snapshot(index: &Index) -> Vec<u8> {
    let mut bytes = Vec::new();
    index.write(&mut bytes).unwrap();
    bytes
}

#[test]
fn a_snapshot_round_trips_to_identical_answers() {
    let points = clustered(1_500, 64, 30, 0.2, 9);
    let index = build(&points);
    let bytes = snapshot(&index);
    let restored = Index::read(&mut &bytes[..], 64, 10_000).unwrap();
    assert_eq!(snapshot(&restored), bytes);
    let mut scratch = Scratch::default();
    for query in points.iter().step_by(97) {
        assert_eq!(
            index.search(query, 10, 80, &mut scratch),
            restored.search(query, 10, 80, &mut scratch)
        );
    }
}

#[test]
fn a_snapshot_of_the_wrong_shape_is_refused() {
    let bytes = snapshot(&build(&clustered(300, 8, 5, 0.2, 1)));
    assert!(Index::read(&mut &bytes[..], 9, 10_000).is_err());
    assert!(Index::read(&mut &bytes[..], 8, 299).is_err());
    for cut in [0, 3, 19, 20, bytes.len() / 2, bytes.len() - 1] {
        assert!(Index::read(&mut &bytes[..cut], 8, 10_000).is_err(), "cut at {cut}");
    }
}

/// Searching a read index must never leave bounds whatever the file held, so flip bytes everywhere and search each
/// survivor.
#[test]
fn damaged_snapshots_are_refused_or_searched_safely() {
    let points = clustered(400, 8, 6, 0.2, 2);
    let bytes = snapshot(&build(&points));
    let mut rng = Rng(77);
    let mut refused = 0;
    for _ in 0..1_000 {
        let mut damaged = bytes.clone();
        for _ in 0..1 + rng.next() % 4 {
            let at = (rng.next() % damaged.len() as u64) as usize;
            damaged[at] = rng.next() as u8;
        }
        match Index::read(&mut &damaged[..], 8, 10_000) {
            Ok(index) => {
                let mut scratch = Scratch::default();
                for query in points.iter().step_by(37) {
                    let _ = index.search(query, 10, 30, &mut scratch);
                }
            }
            Err(_) => refused += 1,
        }
    }
    assert!(refused > 0);
}
