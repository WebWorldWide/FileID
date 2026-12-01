use super::*;

const DIM: usize = 128;
const NUISANCE_DIMS: usize = 24;

struct Gen(u64);

impl Gen {
    fn uniform(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) as f32
    }

    fn gauss(&mut self) -> f32 {
        let (a, b) = (self.uniform().max(1e-7), self.uniform());
        (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
    }
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    for x in &mut v {
        *x /= norm;
    }
    v
}

/// Identities live in the later dimensions; the first dimensions carry a pose and lighting offset shared by everyone
/// plus per-photo swings, the kind of variation a frozen embedder leaves in.
pub(crate) fn synthetic(identities: u32, faces_each: usize, seed: u64) -> TrainingSet {
    let mut noise = Gen(seed);
    let mut set = TrainingSet::default();
    for identity in 0..identities {
        let centre: Vec<f32> = (0..DIM).map(|d| if d < NUISANCE_DIMS { 0.0 } else { noise.gauss() }).collect();
        let centre = unit(centre);
        for _ in 0..faces_each {
            let face: Vec<f32> = (0..DIM)
                .map(|d| {
                    if d < NUISANCE_DIMS {
                        0.25 + 0.25 * noise.gauss()
                    } else {
                        1.4 * centre[d] + 0.09 * noise.gauss()
                    }
                })
                .collect();
            set.faces.push(unit(face));
            set.group.push(identity);
        }
        set.confirmed.insert(identity, true);
    }
    set
}

#[test]
fn an_untrained_adapter_returns_the_vector_it_was_given() {
    let adapter = Adapter::identity(4);
    assert!(adapter.is_identity());
    let v = unit(vec![1.0, 2.0, 3.0, 4.0]);
    for (a, b) in adapter.apply(&v).iter().zip(&v) {
        assert!((a - b).abs() < 1e-6);
    }
}

#[test]
fn a_vector_of_the_wrong_length_passes_through_unchanged() {
    let adapter = Adapter::identity(4);
    assert_eq!(adapter.apply(&[1.0, 0.0]), vec![1.0, 0.0]);
}

#[test]
fn adapter_bytes_round_trip_and_reject_damage() {
    let set = synthetic(30, 8, 7);
    let trained = train(&set, &Config::default()).expect("synthetic identities train");
    let bytes = trained.adapter.to_bytes();
    assert_eq!(Adapter::from_bytes(&bytes), Some(trained.adapter));
    assert!(Adapter::from_bytes(&bytes[..bytes.len() - 1]).is_none());
    let mut wrong_magic = bytes.clone();
    wrong_magic[0] = b'X';
    assert!(Adapter::from_bytes(&wrong_magic).is_none());
    let mut not_finite = bytes;
    not_finite[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(Adapter::from_bytes(&not_finite).is_none());
}

#[test]
fn too_few_confirmed_people_produce_no_adapter() {
    let set = synthetic(3, 20, 11);
    assert!(train(&set, &Config::default()).is_none());
}

#[test]
fn people_with_one_face_each_produce_no_adapter() {
    let set = synthetic(30, 1, 13);
    assert!(train(&set, &Config::default()).is_none());
}

#[test]
fn unconfirmed_groups_are_never_used_as_positives() {
    let mut set = synthetic(10, 8, 17);
    for confirmed in set.confirmed.values_mut() {
        *confirmed = false;
    }
    assert!(train(&set, &Config::default()).is_none());
}

#[test]
fn identity_split_keeps_every_person_on_one_side() {
    let identities: Vec<u32> = (0..50).flat_map(|i| [i, i, i]).collect();
    let (train, held) = split_identities(&identities, 0.3, 99);
    assert_eq!(held.len(), 15);
    assert_eq!(train.len(), 35);
    assert!(train.iter().all(|t| !held.contains(t)));
}

#[test]
fn adapter_trained_on_seventy_percent_of_people_raises_recall_on_the_other_thirty_without_losing_precision() {
    let set = synthetic(60, 10, 21);
    let people: Vec<u32> = (0..60).collect();
    let (train_people, held_people) = split_identities(&people, 0.3, 5);
    let trained = train(&subset(&set, &train_people), &Config::default()).expect("adapter passes its own validation");
    let held = subset(&set, &held_people);
    for evaluation in evaluate(&trained.adapter, &held.faces, &held.group) {
        assert!(
            evaluation.adapted.0 >= 0.98,
            "precision at {}: {:?}",
            evaluation.threshold,
            evaluation
        );
        assert!(
            evaluation.adapted.1 > evaluation.base.1,
            "recall at {} did not rise: {:?}",
            evaluation.threshold,
            evaluation
        );
    }
}

#[test]
fn labels_with_no_relation_to_the_vectors_produce_no_adapter() {
    let mut set = synthetic(30, 8, 31);
    let mut rng = Gen(77);
    for group in &mut set.group {
        *group = (rng.uniform() * 30.0) as u32 % 30;
    }
    assert!(train(&set, &Config::default()).is_none());
}

#[test]
fn explicit_not_the_same_person_pairs_become_negatives_between_unconfirmed_groups() {
    let mut set = synthetic(8, 6, 41);
    for confirmed in set.confirmed.values_mut() {
        *confirmed = false;
    }
    set.apart.push((0, 1));
    let members = members_by_group(&set);
    let mut rng = Rng(3);
    let pairs = sample_pairs(&set, &members, 50, &mut rng);
    assert!(!pairs.is_empty());
    assert!(pairs.iter().all(|&(a, b, same)| !same && [set.group[a], set.group[b]].iter().all(|g| *g <= 1)));
}

#[test]
fn a_not_the_same_person_verdict_is_sampled_even_among_many_confirmed_faces() {
    let mut set = synthetic(40, 10, 43);
    let verdict_groups = [1000, 1001];
    for group in verdict_groups {
        set.faces.push(set.faces[0].clone());
        set.group.push(group);
        set.confirmed.insert(group, false);
    }
    set.apart.push((1000, 1001));
    let members = members_by_group(&set);
    let mut rng = Rng(9);
    let pairs = sample_pairs(&set, &members, 1024, &mut rng);
    let from_verdict = pairs.iter().filter(|&&(a, b, _)| set.group[a] == 1000 && set.group[b] == 1001).count();
    assert!(from_verdict >= 50, "only {from_verdict} verdict pairs in {}", pairs.len());
}

#[test]
fn training_is_deterministic_for_the_same_evidence() {
    let set = synthetic(30, 8, 51);
    let a = train(&set, &Config::default()).expect("trains");
    let b = train(&set, &Config::default()).expect("trains");
    assert_eq!(a.adapter, b.adapter);
}
