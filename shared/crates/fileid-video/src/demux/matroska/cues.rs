//! Cue points: jump targets for key frames.

use super::ebml::{elements, find, uint};
use crate::Result;

const CUE_POINT: u32 = 0xBB;
const CUE_TIME: u32 = 0xB3;
const CUE_TRACK_POSITIONS: u32 = 0xB7;
const CUE_TRACK: u32 = 0xF7;
const CUE_CLUSTER_POSITION: u32 = 0xF1;

pub struct Cue {
    pub time_ticks: u64,
    pub track: u64,
    pub cluster_position: u64,
}

pub fn parse(payload: &[u8]) -> Result<Vec<Cue>> {
    let mut out = Vec::new();
    for point in elements(payload)?.iter().filter(|e| e.id == CUE_POINT) {
        let fields = elements(point.payload)?;
        let Some(time) = find(&fields, CUE_TIME) else {
            continue;
        };
        for pos in fields.iter().filter(|e| e.id == CUE_TRACK_POSITIONS) {
            let inner = elements(pos.payload)?;
            if let Some(cluster) = find(&inner, CUE_CLUSTER_POSITION) {
                out.push(Cue {
                    time_ticks: uint(time),
                    track: find(&inner, CUE_TRACK).map_or(0, uint),
                    cluster_position: uint(cluster),
                });
            }
        }
    }
    Ok(out)
}

pub fn cluster_before(cues: &[Cue], track: u64, target_ticks: u64) -> Option<u64> {
    cues.iter()
        .filter(|c| c.track == track && c.time_ticks <= target_ticks)
        .max_by_key(|c| c.time_ticks)
        .map(|c| c.cluster_position)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(time: u8, track: u8, pos: u8) -> Vec<u8> {
        vec![
            0xBB, 0x8B, 0xB3, 0x81, time, 0xB7, 0x86, 0xF7, 0x81, track, 0xF1, 0x81, pos,
        ]
    }

    #[test]
    fn picks_latest_cue_at_or_before_target_for_the_track() {
        let mut data = cue(0, 1, 10);
        data.extend(cue(50, 1, 20));
        data.extend(cue(60, 2, 30));
        data.extend(cue(90, 1, 40));
        let cues = parse(&data).unwrap();
        assert_eq!(cues.len(), 4);
        assert_eq!(cluster_before(&cues, 1, 70), Some(20));
        assert_eq!(cluster_before(&cues, 2, 70), Some(30));
        assert_eq!(cluster_before(&cues, 3, 70), None);
    }
}
