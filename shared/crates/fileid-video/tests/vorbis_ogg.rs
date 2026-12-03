//! Ogg page and packet reading: reassembly across pages, CRC checks, resynchronisation and stream selection.

mod common;

use common::vorbis_gen::{ogg_packet_pages, ogg_page};
use fileid_video::audio::ogg::{Packets, Pages};

fn packets(data: &[u8], serial: u32) -> Vec<(Vec<u8>, Option<i64>, bool)> {
    Packets::new(data, 0, serial)
        .map(|p| p.unwrap())
        .map(|p| (p.data, p.granule, p.last_of_stream))
        .collect()
}

#[test]
fn a_packet_larger_than_a_page_is_reassembled_and_carries_the_final_granule() {
    let big: Vec<u8> = (0..100_000u32).map(|i| (i * 7) as u8).collect();
    let mut file = ogg_page(5, 0, 2, 0, &[b"head"]);
    for page in ogg_packet_pages(5, 1, 0, 777, &big) {
        file.extend(page);
    }
    file.extend(ogg_page(5, 9, 4, 900, &[b"tail"]));
    assert!(Pages::new(&file, 0, true).count() >= 4);
    let all = packets(&file, 5);
    assert_eq!(all.len(), 3);
    assert_eq!(all[1], (big, Some(777), false));
    assert_eq!(all[2], (b"tail".to_vec(), Some(900), true));
}

#[test]
fn a_page_with_a_bad_checksum_is_skipped() {
    let mut file = ogg_page(1, 0, 2, 0, &[b"one"]);
    let damaged_at = file.len();
    file.extend(ogg_page(1, 1, 0, 10, &[b"two"]));
    file.extend(ogg_page(1, 2, 4, 20, &[b"three"]));
    file[damaged_at + 30] ^= 0x40;
    let all: Vec<_> = packets(&file, 1).into_iter().map(|p| p.0).collect();
    assert_eq!(all, vec![b"one".to_vec(), b"three".to_vec()]);
}

#[test]
fn garbage_between_pages_is_skipped() {
    let mut file = ogg_page(1, 0, 2, 0, &[b"one"]);
    file.extend_from_slice(b"OggS junk that is not a page at all");
    file.extend(ogg_page(1, 1, 4, 5, &[b"two"]));
    let all: Vec<_> = packets(&file, 1).into_iter().map(|p| p.0).collect();
    assert_eq!(all, vec![b"one".to_vec(), b"two".to_vec()]);
}

#[test]
fn the_start_of_a_packet_lost_with_its_page_drops_the_whole_packet() {
    let big = vec![9u8; 70_000];
    let pages = ogg_packet_pages(3, 1, 0, 50, &big);
    assert!(pages.len() >= 2);
    let mut file = ogg_page(3, 0, 2, 0, &[b"head"]);
    file.extend(&pages[1]);
    file.extend(ogg_page(3, 5, 4, 60, &[b"after"]));
    let all: Vec<_> = packets(&file, 3).into_iter().map(|p| p.0).collect();
    assert_eq!(all, vec![b"head".to_vec(), b"after".to_vec()]);
}

#[test]
fn other_logical_streams_are_ignored() {
    let mut file = ogg_page(1, 0, 2, 0, &[b"a1"]);
    file.extend(ogg_page(2, 0, 2, 0, &[b"b1"]));
    file.extend(ogg_page(1, 1, 4, 3, &[b"a2"]));
    file.extend(ogg_page(2, 1, 4, 3, &[b"b2"]));
    let a: Vec<_> = packets(&file, 1).into_iter().map(|p| p.0).collect();
    let b: Vec<_> = packets(&file, 2).into_iter().map(|p| p.0).collect();
    assert_eq!(
        (a, b),
        (
            vec![b"a1".to_vec(), b"a2".to_vec()],
            vec![b"b1".to_vec(), b"b2".to_vec()]
        )
    );
}

#[test]
fn an_empty_packet_between_two_others_is_kept() {
    let file = ogg_page(1, 0, 2, 0, &[b"x", b"", b"y"]);
    let all: Vec<_> = packets(&file, 1).into_iter().map(|p| p.0).collect();
    assert_eq!(all, vec![b"x".to_vec(), Vec::new(), b"y".to_vec()]);
}
