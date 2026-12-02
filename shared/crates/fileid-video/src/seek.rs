//! Key-frame choice: the last key frame at or before the target time.

use crate::SampleRef;

pub fn pick_keyframe(samples: &[SampleRef], target_ns: i64) -> Option<usize> {
    let mut before: Option<(usize, i64)> = None;
    let mut earliest: Option<(usize, i64)> = None;
    for (i, s) in samples.iter().enumerate().filter(|(_, s)| s.is_key) {
        if earliest.is_none_or(|(_, pts)| s.pts_ns < pts) {
            earliest = Some((i, s.pts_ns));
        }
        if s.pts_ns <= target_ns && before.is_none_or(|(_, pts)| s.pts_ns > pts) {
            before = Some((i, s.pts_ns));
        }
    }
    before
        .or(earliest)
        .map(|(i, _)| i)
        .or_else(|| (!samples.is_empty()).then_some(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(pts_ns: i64, is_key: bool) -> SampleRef {
        SampleRef {
            offset: 0,
            size: 1,
            pts_ns,
            is_key,
        }
    }

    #[test]
    fn picks_last_key_frame_at_or_before_target() {
        let samples = [
            s(0, true),
            s(10, false),
            s(20, true),
            s(30, false),
            s(40, true),
        ];
        assert_eq!(pick_keyframe(&samples, 25), Some(2));
        assert_eq!(pick_keyframe(&samples, 20), Some(2));
        assert_eq!(pick_keyframe(&samples, 1_000), Some(4));
    }

    #[test]
    fn falls_back_to_earliest_key_frame_when_target_precedes_all() {
        let samples = [s(50, true), s(60, true)];
        assert_eq!(pick_keyframe(&samples, 0), Some(0));
    }

    #[test]
    fn reordered_samples_use_presentation_time() {
        let samples = [s(40, true), s(0, true), s(20, true)];
        assert_eq!(pick_keyframe(&samples, 25), Some(2));
    }

    #[test]
    fn without_key_flags_the_first_sample_is_used_and_empty_is_none() {
        assert_eq!(pick_keyframe(&[s(0, false), s(9, false)], 5), Some(0));
        assert_eq!(pick_keyframe(&[], 5), None);
    }
}
