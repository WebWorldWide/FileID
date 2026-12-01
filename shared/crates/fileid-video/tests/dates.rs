use std::io::Cursor;

use fileid_video::dates::{
    ContainerDate, WallClock, asf_creation, avi_creation, container_date, matroska_creation,
};

const ASF_HEADER_GUID: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];
const ASF_FILE_PROPERTIES_GUID: [u8; 16] = [
    0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];

fn asf_with_creation(unix: u64) -> Vec<u8> {
    let mut properties = ASF_FILE_PROPERTIES_GUID.to_vec();
    properties.extend_from_slice(&104u64.to_le_bytes());
    properties.extend_from_slice(&[0; 16]);
    properties.extend_from_slice(&4096u64.to_le_bytes());
    properties.extend_from_slice(&((unix + 11_644_473_600) * 10_000_000).to_le_bytes());
    properties.extend_from_slice(&[0; 48]);
    let mut bytes = ASF_HEADER_GUID.to_vec();
    bytes.extend_from_slice(&(30 + properties.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&[1, 2]);
    bytes.extend(properties);
    bytes
}

fn riff_chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn avi_with(chunks: Vec<u8>) -> Vec<u8> {
    let movi = riff_chunk(b"LIST", &[b"movi".as_slice(), &[0; 64]].concat());
    riff_chunk(b"RIFF", &[b"AVI ".to_vec(), chunks, movi].concat())
}

fn list(kind: &[u8; 4], children: Vec<u8>) -> Vec<u8> {
    riff_chunk(b"LIST", &[kind.as_slice(), &children].concat())
}

fn ebml_element(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x80 | payload.len() as u8);
    out.extend_from_slice(payload);
    out
}

fn matroska_with(nanoseconds_since_2001: i64) -> Vec<u8> {
    let header = ebml_element(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &ebml_element(&[0x42, 0x82], b"matroska"),
    );
    let date = ebml_element(&[0x44, 0x61], &nanoseconds_since_2001.to_be_bytes());
    let info = ebml_element(
        &[0x15, 0x49, 0xA9, 0x66],
        &[ebml_element(&[0xEC], &[0; 3]), date].concat(),
    );
    let segment = [
        vec![
            0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ],
        info,
    ]
    .concat();
    [header, segment].concat()
}

fn wall(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> WallClock {
    WallClock {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }
}

fn asf(bytes: &[u8]) -> Option<f64> {
    asf_creation(&mut Cursor::new(bytes), bytes.len() as u64)
}

fn avi(bytes: &[u8]) -> Option<WallClock> {
    avi_creation(&mut Cursor::new(bytes), bytes.len() as u64)
}

fn matroska(bytes: &[u8]) -> Option<f64> {
    matroska_creation(&mut Cursor::new(bytes), bytes.len() as u64)
}

#[test]
fn a_windows_media_header_gives_its_file_creation_date() {
    assert_eq!(
        asf(&asf_with_creation(1_245_000_000)),
        Some(1_245_000_000.0)
    );
}

#[test]
fn a_windows_media_header_cut_short_has_no_date() {
    let bytes = asf_with_creation(1_245_000_000);
    assert_eq!(asf(&bytes[..60]), None);
    assert_eq!(asf(b"not asf at all, only text here...."), None);
}

#[test]
fn an_avi_gives_the_ctime_string_of_its_idit_chunk() {
    let header = list(b"hdrl", riff_chunk(b"avih", &[0; 56]));
    let bytes = avi_with([header, riff_chunk(b"IDIT", b"Mon Mar 10 15:04:05 2008\n\0")].concat());
    assert_eq!(avi(&bytes), Some(wall(2008, 3, 10, 15, 4, 5)));
}

#[test]
fn an_avi_gives_the_icrd_entry_of_its_info_list_with_or_without_a_time() {
    let day = avi_with(list(b"INFO", riff_chunk(b"ICRD", b"2008-03-10\0\0")));
    assert_eq!(avi(&day), Some(wall(2008, 3, 10, 0, 0, 0)));
    let stamped = avi_with(list(b"INFO", riff_chunk(b"ICRD", b"2010-06-29T01:02:03\0")));
    assert_eq!(avi(&stamped), Some(wall(2010, 6, 29, 1, 2, 3)));
}

#[test]
fn an_avi_ctime_whose_weekday_contradicts_its_date_is_refused() {
    let bytes = avi_with(riff_chunk(b"IDIT", b"Tue Mar 10 15:04:05 2008\n\0"));
    assert_eq!(avi(&bytes), None);
}

#[test]
fn an_avi_without_a_readable_date_has_none() {
    assert_eq!(avi(&avi_with(riff_chunk(b"IDIT", b"garbage\0"))), None);
    assert_eq!(
        avi(&avi_with(riff_chunk(
            b"IDIT",
            b"Mon Feb 30 15:04:05 2008\0"
        ))),
        None
    );
    assert_eq!(avi(&avi_with(Vec::new())), None);
}

#[test]
fn a_matroska_date_counts_nanoseconds_from_2001() {
    assert_eq!(
        matroska(&matroska_with(630_000_000 * 1_000_000_000)),
        Some(1_608_307_200.0)
    );
    assert_eq!(
        matroska(&matroska_with(-86_400 * 1_000_000_000)),
        Some(978_220_800.0)
    );
}

#[test]
fn a_matroska_file_without_a_date_or_cut_short_has_none() {
    let bytes = matroska_with(1);
    assert_eq!(matroska(&bytes[..bytes.len() - 6]), None);
    assert_eq!(matroska(b"RIFF....AVI "), None);
}

#[test]
fn each_container_kind_is_recognised_from_its_header() {
    let date = |bytes: Vec<u8>| container_date(&mut Cursor::new(&bytes), bytes.len() as u64);
    assert_eq!(
        date(asf_with_creation(1_245_000_000)),
        Some(ContainerDate::Unix(1_245_000_000.0))
    );
    let avi = avi_with(riff_chunk(b"IDIT", b"Mon Mar 10 15:04:05 2008\n\0"));
    assert_eq!(
        date(avi),
        Some(ContainerDate::WallClock(wall(2008, 3, 10, 15, 4, 5)))
    );
    assert_eq!(
        date(matroska_with(630_000_000 * 1_000_000_000)),
        Some(ContainerDate::Unix(1_608_307_200.0))
    );
    assert_eq!(
        date(vec![0, 0, 1, 0xBA, 0x44, 0, 4, 0, 4, 1, 0, 0, 3, 0xF8]),
        None
    );
}
