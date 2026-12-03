//! Choosing the packets of a keyframe-aligned time window for a lossless trim.

use crate::demux::matroska::streams::PacketRef;
use crate::{Error, Result};

#[derive(Debug)]
pub struct Window {
    pub packets: Vec<PacketRef>,
    pub origin_ns: i64,
    pub start_ns: i64,
}

/// Packets of `[start, end)` seconds, in the order given. Video starts at the last keyframe at or before `start`
/// and stops at the first packet at or after `end`. Pictures that sort before that keyframe are dropped because they
/// refer to frames the copy does not contain. Other tracks keep the packets from the keyframe's time to `end`.
/// Timestamps in the result are not shifted; subtract `origin_ns`.
pub fn select(
    packets: &[PacketRef],
    video: Option<u64>,
    start_ns: i64,
    end_ns: i64,
) -> Result<Window> {
    if end_ns <= start_ns || start_ns < 0 {
        return Err(Error::Refused("trim range"));
    }
    let origin = match video {
        Some(track) => {
            let mut keyframe = None;
            for p in packets.iter().filter(|p| p.track == track && p.key) {
                if p.pts_ns <= start_ns && keyframe.is_none_or(|k: i64| p.pts_ns >= k) {
                    keyframe = Some(p.pts_ns);
                }
            }
            match keyframe {
                Some(k) => k,
                None => packets
                    .iter()
                    .filter(|p| p.track == track && p.key)
                    .map(|p| p.pts_ns)
                    .min()
                    .ok_or(Error::Refused("the video has no keyframe"))?,
            }
        }
        None => start_ns,
    };
    let mut video_open = true;
    let mut selected = Vec::new();
    let mut started = video.is_none();
    for p in packets {
        if Some(p.track) == video {
            if !video_open {
                continue;
            }
            if !started {
                if p.key && p.pts_ns == origin {
                    started = true;
                } else {
                    continue;
                }
            }
            if p.pts_ns >= end_ns {
                video_open = false;
                continue;
            }
            if p.pts_ns < origin {
                continue;
            }
            selected.push(*p);
        } else if p.pts_ns >= origin && p.pts_ns < end_ns {
            selected.push(*p);
        }
    }
    if selected.is_empty() {
        return Err(Error::Refused("the trim range holds no packets"));
    }
    Ok(Window {
        packets: selected,
        origin_ns: origin,
        start_ns,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(track: u64, pts_ns: i64, key: bool) -> PacketRef {
        PacketRef {
            track,
            pts_ns,
            duration_ns: None,
            key,
            offset: 0,
            size: 1,
        }
    }

    #[test]
    fn video_starts_at_the_keyframe_before_the_start_and_drops_leading_pictures() {
        let packets = [
            p(1, 0, true),
            p(1, 3, false),
            p(1, 10, true),
            p(1, 8, false),
            p(1, 12, false),
            p(2, 9, true),
            p(2, 11, true),
        ];
        let w = select(&packets, Some(1), 11, 100).unwrap();
        assert_eq!(w.origin_ns, 10);
        let kept: Vec<_> = w.packets.iter().map(|p| (p.track, p.pts_ns)).collect();
        assert_eq!(kept, [(1, 10), (1, 12), (2, 11)]);
    }

    #[test]
    fn video_stops_at_the_first_packet_past_the_end() {
        let packets = [
            p(1, 0, true),
            p(1, 5, false),
            p(1, 12, false),
            p(1, 8, false),
            p(2, 9, true),
        ];
        let w = select(&packets, Some(1), 0, 10).unwrap();
        let kept: Vec<_> = w.packets.iter().map(|p| p.pts_ns).collect();
        assert_eq!(kept, [0, 5, 9]);
    }

    #[test]
    fn empty_and_inverted_ranges_are_refused() {
        assert!(select(&[p(1, 0, true)], Some(1), 5, 5).is_err());
        assert!(select(&[p(1, 0, true)], Some(1), 5, 1).is_err());
        assert!(select(&[p(1, 0, false)], Some(1), 0, 5).is_err());
    }
}
