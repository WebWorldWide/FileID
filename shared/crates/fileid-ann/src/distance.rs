//! Eight independent accumulators vectorise; the fixed lane order keeps results identical across runs and platforms.

const LANES: usize = 8;

#[inline]
pub(crate) fn squared_l2(a: &[f32], b: &[f32]) -> f32 {
    #[cfg(feature = "count-evaluations")]
    crate::EVALUATIONS.with(|count| count.set(count.get() + 1));
    let len = a.len().min(b.len());
    let (a, b) = (&a[..len], &b[..len]);
    let mut lanes = [0.0f32; LANES];
    let (a_chunks, a_tail) = a.as_chunks::<LANES>();
    let (b_chunks, b_tail) = b.as_chunks::<LANES>();
    for (x, y) in a_chunks.iter().zip(b_chunks) {
        for lane in 0..LANES {
            let d = x[lane] - y[lane];
            lanes[lane] += d * d;
        }
    }
    let tail: f32 = a_tail.iter().zip(b_tail).map(|(x, y)| (x - y) * (x - y)).sum();
    lanes.iter().sum::<f32>() + tail
}
