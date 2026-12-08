//! Opus streams: the identification header, Ogg page reading and whole-stream decoding to 16-bit PCM.

use super::{Decoder, SAMPLE_RATE};
use crate::audio::{MAX_SAMPLES, Pcm};
use crate::{Error, Result};

const MAX_PACKET_BYTES: usize = 61_440;
const OPUS_HEAD_MIN: usize = 19;

/// The identification header (RFC 7845 section 5.1) of a channel-mapping-family-0 stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub channels: u8,
    pub pre_skip: u16,
    pub input_rate: u32,
    pub gain_q8: i16,
}

impl Head {
    /// Accepts mono and stereo streams; multichannel mappings are left to other decoders.
    pub fn parse(bytes: &[u8]) -> Result<Head> {
        if bytes.len() < OPUS_HEAD_MIN || &bytes[..8] != b"OpusHead" {
            return Err(Error::Malformed("opus head"));
        }
        if bytes[8] >> 4 != 0 {
            return Err(Error::Malformed("opus head version"));
        }
        let channels = bytes[9];
        if !(1..=2).contains(&channels) || bytes[18] != 0 {
            return Err(Error::Refused(
                "only mono and stereo Opus is decoded in process",
            ));
        }
        Ok(Head {
            channels,
            pre_skip: u16::from_le_bytes([bytes[10], bytes[11]]),
            input_rate: u32::from_le_bytes(bytes[12..16].try_into().unwrap()),
            gain_q8: i16::from_le_bytes([bytes[16], bytes[17]]),
        })
    }
}

/// The packets of the first Opus stream in an Ogg file.
pub struct OggOpus {
    pub head: Head,
    pub packets: Vec<Vec<u8>>,
    /// Samples per channel at 48 kHz the encoder says the stream holds after the pre-skip, from the last page.
    pub total_samples: Option<u64>,
}

pub fn is_ogg(data: &[u8]) -> bool {
    data.starts_with(b"OggS")
}

/// Reads the first Opus stream; a file cut short yields the packets before the cut.
pub fn read_ogg(data: &[u8]) -> Result<OggOpus> {
    let mut at = 0usize;
    let mut serial: Option<u32> = None;
    let mut current: Vec<u8> = Vec::new();
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut last_granule: Option<i64> = None;
    while at + 27 <= data.len() {
        if &data[at..at + 4] != b"OggS" || data[at + 4] != 0 {
            return Err(Error::Malformed("ogg page"));
        }
        let header_type = data[at + 5];
        let granule = i64::from_le_bytes(data[at + 6..at + 14].try_into().unwrap());
        let page_serial = u32::from_le_bytes(data[at + 14..at + 18].try_into().unwrap());
        let segments = usize::from(data[at + 26]);
        let Some(table) = data.get(at + 27..at + 27 + segments) else {
            break;
        };
        let body_len: usize = table.iter().map(|&s| usize::from(s)).sum();
        let Some(body) = data.get(at + 27 + segments..at + 27 + segments + body_len) else {
            break;
        };
        at += 27 + segments + body_len;

        if serial.is_none() && header_type & 2 != 0 && body.starts_with(b"OpusHead") {
            serial = Some(page_serial);
        }
        if serial != Some(page_serial) {
            continue;
        }
        if header_type & 1 == 0 && !current.is_empty() {
            current.clear();
        }
        let mut offset = 0;
        for &lace in table {
            let lace = usize::from(lace);
            current.extend_from_slice(&body[offset..offset + lace]);
            offset += lace;
            if current.len() > MAX_PACKET_BYTES {
                return Err(Error::LimitExceeded("opus packet"));
            }
            if lace < 255 {
                packets.push(std::mem::take(&mut current));
            }
        }
        if granule >= 0 {
            last_granule = Some(granule);
        }
        if header_type & 4 != 0 {
            break;
        }
    }
    if packets.len() < 2 {
        return Err(Error::Malformed("ogg opus stream has no audio"));
    }
    let head = Head::parse(&packets[0])?;
    packets.drain(..2);
    let total_samples = last_granule
        .and_then(|g| u64::try_from(g).ok())
        .map(|g| g.saturating_sub(u64::from(head.pre_skip)));
    Ok(OggOpus {
        head,
        packets,
        total_samples,
    })
}

/// Samples per channel at 48 kHz a packet decodes to, from its table of contents and frame count.
pub fn packet_samples(packet: &[u8]) -> Option<usize> {
    let toc = *packet.first()?;
    let per_frame = super::parse_toc(toc).frame_size;
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => usize::from(*packet.get(1)? & 0x3F),
    };
    Some(per_frame * frames)
}

/// Decodes packets to 48 kHz 16-bit PCM, keeping the pre-skip samples at the front.
pub fn decode_packets<'a>(head: &Head, packets: impl IntoIterator<Item = &'a [u8]>) -> Result<Pcm> {
    let channels = usize::from(head.channels);
    let mut decoder = Decoder::new(channels).ok_or(Error::Malformed("opus channels"))?;
    decoder.set_gain_q8(i32::from(head.gain_q8));
    let mut samples: Vec<i16> = Vec::new();
    let mut scratch: Vec<f32> = Vec::new();
    for packet in packets {
        scratch.clear();
        decoder
            .decode(packet, &mut scratch)
            .map_err(|_| Error::Malformed("opus packet"))?;
        samples.extend(
            scratch
                .iter()
                .map(|&v| (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16),
        );
        if samples.len() > MAX_SAMPLES {
            return Err(Error::LimitExceeded("decoded audio length"));
        }
    }
    Ok(Pcm {
        sample_rate: SAMPLE_RATE,
        channels: u16::from(head.channels),
        samples,
    })
}

/// Decodes a whole stream to 48 kHz 16-bit PCM, dropping the pre-skip and anything past `total` samples per channel.
pub fn decode<'a>(
    head: &Head,
    packets: impl IntoIterator<Item = &'a [u8]>,
    total: Option<u64>,
) -> Result<Pcm> {
    let mut pcm = decode_packets(head, packets)?;
    let channels = usize::from(head.channels);
    let skip = (usize::from(head.pre_skip) * channels).min(pcm.samples.len());
    pcm.samples.drain(..skip);
    if let Some(total) = total {
        pcm.samples.truncate(
            usize::try_from(total)
                .unwrap_or(usize::MAX)
                .saturating_mul(channels),
        );
    }
    Ok(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(serial: u32, kind: u8, granule: i64, lacing: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = b"OggS".to_vec();
        out.push(0);
        out.push(kind);
        out.extend_from_slice(&granule.to_le_bytes());
        out.extend_from_slice(&serial.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.push(lacing.len() as u8);
        out.extend_from_slice(lacing);
        out.extend_from_slice(body);
        out
    }

    fn head(channels: u8, pre_skip: u16) -> Vec<u8> {
        let mut h = b"OpusHead\x01".to_vec();
        h.push(channels);
        h.extend_from_slice(&pre_skip.to_le_bytes());
        h.extend_from_slice(&48_000u32.to_le_bytes());
        h.extend_from_slice(&[0, 0, 0]);
        h
    }

    fn file(audio: &[u8]) -> Vec<u8> {
        let head = head(2, 312);
        let mut data = page(7, 2, 0, &[head.len() as u8], &head);
        data.extend(page(7, 0, 0, &[8], b"OpusTags"));
        data.extend_from_slice(audio);
        data
    }

    #[test]
    fn packets_pages_and_the_stream_length_are_read() {
        let mut data = file(&page(7, 0, 960, &[3, 2], &[0xF8, 1, 2, 0xF8, 9]));
        data.extend(page(7, 4, 2 * 960, &[4], &[0xF8, 5, 6, 7]));
        let ogg = read_ogg(&data).unwrap();
        assert_eq!(
            ogg.head,
            Head {
                channels: 2,
                pre_skip: 312,
                input_rate: 48_000,
                gain_q8: 0
            }
        );
        assert_eq!(
            ogg.packets,
            [vec![0xF8, 1, 2], vec![0xF8, 9], vec![0xF8, 5, 6, 7]]
        );
        assert_eq!(ogg.total_samples, Some(2 * 960 - 312));
    }

    #[test]
    fn a_packet_continued_over_a_page_boundary_is_joined() {
        let long: Vec<u8> = (0..300u32).map(|v| v as u8).collect();
        let mut data = file(&page(7, 0, -1, &[255], &long[..255]));
        data.extend(page(7, 1, 960, &[45], &long[255..]));
        let ogg = read_ogg(&data).unwrap();
        assert_eq!(ogg.packets, [long]);
    }

    #[test]
    fn other_logical_streams_are_ignored() {
        let mut data = file(&[]);
        data.extend(page(9, 0, 960, &[2], &[0xFC, 0]));
        data.extend(page(7, 4, 960, &[2], &[0xF8, 1]));
        assert_eq!(read_ogg(&data).unwrap().packets, [vec![0xF8, 1]]);
    }

    #[test]
    fn files_that_are_not_ogg_opus_or_are_cut_short_are_refused() {
        assert!(read_ogg(b"RIFF....WAVE").is_err());
        let vorbis = page(1, 2, 0, &[7], b"\x01vorbis");
        assert!(read_ogg(&vorbis).is_err());
        let data = file(&page(7, 0, 960, &[3], &[0xF8, 1, 2]));
        for cut in [10, 30] {
            assert!(read_ogg(&data[..cut]).is_err(), "cut at {cut}");
        }
        let cut = read_ogg(&data[..data.len() - 2]).unwrap();
        assert!(cut.packets.is_empty());
    }

    #[test]
    fn a_stream_decodes_to_pcm_without_its_pre_skip() {
        let head = Head::parse(&head(1, 120)).unwrap();
        let packets = [[0xF8u8, 0xFF, 0xFF]];
        let pcm = decode(&head, packets.iter().map(|p| p.as_slice()), Some(500)).unwrap();
        assert_eq!(
            (pcm.sample_rate, pcm.channels, pcm.samples.len()),
            (48_000, 1, 500)
        );
        let whole = decode(&head, packets.iter().map(|p| p.as_slice()), None).unwrap();
        assert_eq!(whole.samples.len(), 960 - 120);
    }
}
