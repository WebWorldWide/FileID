mod common;

use common::{Rng, payload, reference, zip_crate_archive};
use fileid_zip::writer::{Builder, Method};
use fileid_zip::{Archive, Limits};
use std::io::{Cursor, Read};

fn seeds(rng: &mut Rng) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for count in [1usize, 3, 8] {
        let mut entries = Vec::new();
        for index in 0..count {
            let len = rng.below(5000);
            entries.push((
                format!("d/f{index}.xml"),
                payload(rng.below(5), len, rng),
                rng.below(3) != 0,
            ));
        }
        out.push(zip_crate_archive(&entries));
    }
    let mut builder = Builder::new().zip64();
    builder.file("a", &payload(2, 3000, rng), Method::Deflate);
    builder.file("b", b"stored", Method::Stored);
    out.push(builder.finish());
    out
}

fn mutate(bytes: &mut Vec<u8>, rng: &mut Rng) {
    for _ in 0..(1 + rng.below(6)) {
        let end = bytes.len();
        match rng.below(7) {
            0 => bytes[rng.below(end)] ^= 1 << rng.below(8),
            1 => bytes[rng.below(end)] = rng.next() as u8,
            2 => bytes.truncate(rng.below(end).max(1)),
            3 => bytes.insert(rng.below(end), rng.next() as u8),
            4 => {
                let at = end.saturating_sub(22 + rng.below(80));
                bytes[at.min(end - 1)] = rng.next() as u8;
            }
            5 => {
                let at = rng.below(end);
                let stop = (at + 1 + rng.below(16)).min(end);
                bytes.drain(at..stop);
                if bytes.is_empty() {
                    bytes.push(0);
                }
            }
            _ => {
                let at = rng.below(end.min(64));
                bytes[at] = 0xFF;
            }
        }
    }
}

fn exercise(bytes: &[u8]) -> Option<Vec<Option<Vec<u8>>>> {
    let limits = Limits {
        max_entries: 5000,
        max_central_directory_bytes: 1 << 20,
        allow_zip64: true,
    };
    let mut archive = Archive::new(Cursor::new(bytes), &limits).ok()?;
    let mut all = Vec::new();
    for index in 0..archive.len() {
        let info = archive.get(index).unwrap();
        let _ = (info.name(), info.enclosed_name(), info.unix_mode(), info.is_dir());
        let whole = archive.read_entry(index, 1 << 24).ok();
        let streamed = archive.open(index).ok().and_then(|mut reader| {
            let mut out = Vec::new();
            reader.by_ref().take(1 << 24).read_to_end(&mut out).ok().map(|_| out)
        });
        assert_eq!(
            whole.is_some(),
            streamed.is_some(),
            "whole and streamed reads must agree on success"
        );
        if let (Some(a), Some(b)) = (&whole, &streamed) {
            assert!(a == b, "whole and streamed bytes differ");
        }
        all.push(whole);
    }
    Some(all)
}

#[test]
fn mutated_archives_never_panic_and_agree_with_the_zip_crate_when_both_succeed() {
    let rounds: usize = std::env::var("FILEID_ZIP_FUZZ_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000);
    let mut rng = Rng(0xC0FF_EE00_1234_5678);
    let seeds = seeds(&mut rng);
    let mut opened = 0;
    let mut both_equal = 0;
    for round in 0..rounds {
        let mut bytes = seeds[rng.below(seeds.len())].clone();
        mutate(&mut bytes, &mut rng);
        let ours = exercise(&bytes);
        if ours.is_some() {
            opened += 1;
        }
        if let (Some(ours), Ok(theirs)) = (ours, reference(&bytes))
            && ours.len() == theirs.len()
        {
            for (index, (mine, want)) in ours.iter().zip(&theirs).enumerate() {
                if let (Some(mine), Ok(want)) = (mine, &want.data) {
                    assert!(mine == want, "round {round} entry {index}: both read it, bytes differ");
                    both_equal += 1;
                }
            }
        }
    }
    assert!(opened > rounds / 20, "too few mutated archives opened: {opened}");
    assert!(both_equal > 0);
}

#[test]
fn garbage_and_tiny_inputs_are_refused_without_panicking() {
    let mut rng = Rng(77);
    for len in 0..300 {
        let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        assert!(exercise(&bytes).is_none());
    }
    let mut eocd = vec![0u8; 22];
    eocd[..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
    assert!(exercise(&eocd).unwrap().is_empty());
    for tail in 0..22 {
        let _ = exercise(&eocd[..tail]);
    }
}
