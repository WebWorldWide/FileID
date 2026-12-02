mod common;

#[test]
fn isobmff_index_matches_ffprobe_packets() {
    let names = common::fixtures_with_extension(&["mp4", "mov"]);
    assert!(names.len() >= 10);
    for name in names {
        let index =
            fileid_video::demux::index(&mut common::open(&name), fileid_video::demux::Stop::Never)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        common::assert_matches_ffprobe(&name, &index);
    }
}

#[test]
fn keyframe_near_returns_the_packet_ffprobe_lists_for_that_time() {
    for name in common::fixtures_with_extension(&["mp4", "mov"]) {
        let file = std::fs::File::open(common::fixture_dir().join(&name)).unwrap();
        let picked =
            fileid_video::keyframe_near(file, 0.25).unwrap_or_else(|e| panic!("{name}: {e}"));
        common::assert_picked_matches(&name, &picked, 0.25);
    }
}
