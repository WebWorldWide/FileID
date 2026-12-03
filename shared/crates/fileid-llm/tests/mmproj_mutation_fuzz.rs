// SPDX-License-Identifier: Apache-2.0
//! Mutation fuzzing of the projector (mmproj) loader and the vision encoder behind it.
//!
//! Every mutant must either load or fail with an error. A panic fails the test, and each
//! load may allocate in proportion to the bytes it was given, never to a count it declares.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

use fileid_llm::gguf::Gguf;
use fileid_llm::rng::Rng;
use fileid_llm::vision::synthetic::synthetic_mmproj;
use fileid_llm::vision::{ImageLimits, RgbImage, VisionConfig, VisionEncoder, preprocess};

struct CountingAllocator;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

fn count(bytes: usize) {
    let _ = ALLOCATED.try_with(|total| total.set(total.get() + bytes));
}

// SAFETY: each method forwards its arguments unchanged to the system allocator. The only
// addition is a thread-local counter, which allocates nothing itself.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size.saturating_sub(layout.size()));
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Generous enough for the vector headers and string copies a valid file of this size implies.
const BYTES_PER_INPUT_BYTE: usize = 64;
const SLACK: usize = 1 << 20;

const OVERWRITES: [(usize, u64); 6] = [
    (4, 0),
    (4, 0xffff_ffff),
    (4, 0x8000_0000),
    (8, 0),
    (8, u64::MAX),
    (8, 1 << 63),
];

fn load_pipeline(bytes: &[u8]) {
    let Ok(gguf) = Gguf::read(bytes, bytes.len() as u64) else {
        return;
    };
    let _ = VisionConfig::from_gguf(&gguf);
    let Ok(encoder) = VisionEncoder::load(&gguf, &mut Cursor::new(bytes), 2, None) else {
        return;
    };
    let image = RgbImage::new(24, 16, vec![90; 24 * 16 * 3]).unwrap();
    if let Ok(prepared) = preprocess(&image, encoder.config(), ImageLimits::default()) {
        let _ = encoder.encode(&prepared);
    }
}

struct Checker {
    inputs: usize,
}

impl Checker {
    fn check(&mut self, label: &str, bytes: &[u8]) {
        ALLOCATED.with(|total| total.set(0));
        let outcome = catch_unwind(AssertUnwindSafe(|| load_pipeline(bytes)));
        let allocated = ALLOCATED.with(Cell::get);
        assert!(outcome.is_ok(), "panic while loading {label}");
        let limit = BYTES_PER_INPUT_BYTE * bytes.len() + SLACK;
        assert!(
            allocated <= limit,
            "{label}: allocated {allocated} bytes from a {} byte file",
            bytes.len()
        );
        self.inputs += 1;
    }
}

fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("mmproj-a", synthetic_mmproj(1).unwrap()),
        ("mmproj-b", synthetic_mmproj(2).unwrap()),
    ]
}

fn header_len(seed: &[u8]) -> usize {
    Gguf::read(seed, seed.len() as u64).unwrap().data_offset as usize
}

#[test]
fn every_truncation_of_the_header_is_handled() {
    let mut checker = Checker { inputs: 0 };
    for (name, seed) in seeds() {
        let header = header_len(&seed);
        for cut in 0..=(header + 32).min(seed.len()) {
            checker.check(&format!("{name} cut at {cut}"), &seed[..cut]);
        }
    }
    assert!(checker.inputs > 2 * 1500);
}

#[test]
fn every_field_overwritten_with_an_extreme_value_is_handled() {
    let mut checker = Checker { inputs: 0 };
    for (name, seed) in seeds() {
        let header = header_len(&seed);
        for at in 0..header {
            for (width, value) in OVERWRITES {
                if at + width > seed.len() {
                    continue;
                }
                let mut bytes = seed.clone();
                bytes[at..at + width].copy_from_slice(&value.to_le_bytes()[..width]);
                checker.check(&format!("{name} {width}-byte {value:#x} at {at}"), &bytes);
            }
        }
    }
    assert!(checker.inputs > 2 * 1500);
}

#[test]
fn random_structural_mutations_are_handled() {
    let mut checker = Checker { inputs: 0 };
    for (index, (name, seed)) in seeds().into_iter().enumerate() {
        let header = header_len(&seed);
        let mut rng = Rng::new(0x5eed + index as u64);
        for round in 0..3000 {
            let mut bytes = seed.clone();
            let op = rng.next_u64() % 5;
            let at = rng.next_u64() as usize % header;
            match op {
                0 => {
                    for _ in 0..=rng.next_u64() % 8 {
                        let pos = rng.next_u64() as usize % bytes.len();
                        bytes[pos] ^= 1 << (rng.next_u64() % 8);
                    }
                }
                1 => bytes.truncate(at.max(1)),
                2 => {
                    let end = (at + 1 + rng.next_u64() as usize % 64).min(header);
                    bytes.drain(at..end);
                }
                3 => {
                    let end = (at + 1 + rng.next_u64() as usize % 64).min(header);
                    let copy = bytes[at..end].to_vec();
                    let dst = rng.next_u64() as usize % header;
                    bytes.splice(dst..dst, copy);
                }
                _ => {
                    let at = at.min(bytes.len().saturating_sub(8));
                    let word = rng.next_u64() ^ (u64::MAX >> (rng.next_u64() % 64));
                    bytes[at..at + 8].copy_from_slice(&word.to_le_bytes());
                }
            }
            checker.check(&format!("{name} random round {round} op {op}"), &bytes);
        }
    }
    assert_eq!(checker.inputs, 6000);
}
