mod common;

use fileid_video::Codec;
use fileid_video::codec::vp8::header::{parse_dimensions, parse_key_frame_header, parse_tag};

const FIXTURES: [&str; 5] = [
    "vp8.mkv",
    "vp8.webm",
    "vp8_audio.webm",
    "vp8_odd.webm",
    "vp8_live.webm",
];

#[test]
fn libvpx_key_frames_parse_to_the_container_dimensions_and_a_sane_header() {
    for name in FIXTURES {
        let file = std::fs::File::open(common::fixture_dir().join(name)).unwrap();
        let sample = fileid_video::keyframe_near(file, 0.25).unwrap();
        assert_eq!(sample.track.codec, Codec::Vp8, "{name}");
        let tag = parse_tag(&sample.data).unwrap();
        assert!(tag.key_frame && tag.show_frame, "{name}");
        let dims = parse_dimensions(&sample.data).unwrap();
        assert_eq!(
            (dims.width, dims.height),
            (sample.track.width, sample.track.height),
            "{name}"
        );
        let first = &sample.data[10..10 + tag.first_partition_size];
        let header = parse_key_frame_header(first).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!((1..=8).contains(&header.partition_count), "{name}");
        assert!(header.quantizers.y_ac <= 127, "{name}");
        assert!(header.loop_filter.level <= 63, "{name}");
    }
}

#[test]
fn libvpx_default_loop_filter_deltas_are_read_back_from_every_key_frame() {
    for name in FIXTURES {
        let file = std::fs::File::open(common::fixture_dir().join(name)).unwrap();
        let sample = fileid_video::keyframe_near(file, 0.25).unwrap();
        let tag = parse_tag(&sample.data).unwrap();
        let first = &sample.data[10..10 + tag.first_partition_size];
        let header = parse_key_frame_header(first).unwrap();
        assert_eq!(header.loop_filter.ref_deltas, [2, 0, -2, -2], "{name}");
        assert_eq!(header.loop_filter.mode_deltas, [4, -2, 2, 4], "{name}");
    }
}
