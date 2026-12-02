mod common;

use fileid_video::demux::Stop;

#[test]
fn transport_stream_index_matches_ffprobe_packets() {
    let names = common::fixtures_with_extension(&["ts", "mpg"]);
    assert!(names.len() >= 6);
    for name in names {
        let index = fileid_video::demux::index(&mut common::open(&name), Stop::Never)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        common::assert_matches_ffprobe(&name, &index);
    }
}

#[test]
fn keyframe_near_returns_the_packet_ffprobe_lists_for_that_time() {
    for name in common::fixtures_with_extension(&["ts", "mpg"]) {
        let file = std::fs::File::open(common::fixture_dir().join(&name)).unwrap();
        let picked =
            fileid_video::keyframe_near(file, 0.25).unwrap_or_else(|e| panic!("{name}: {e}"));
        common::assert_picked_matches(&name, &picked, 0.25);
    }
}

#[test]
fn a_transport_stream_without_a_program_table_is_malformed() {
    let mut data = Vec::new();
    for _ in 0..40 {
        let mut packet = [0xFFu8; 188];
        packet[..4].copy_from_slice(&[0x47, 0x01, 0x00, 0x10]);
        data.extend_from_slice(&packet);
    }
    let result = fileid_video::probe(std::io::Cursor::new(data));
    assert!(matches!(result, Err(fileid_video::Error::Malformed(_))));
}
