//! Hostile input: no panic, and live memory per read stays within a small multiple of the input.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{Rng, corpus, mutants_per_run, mutate, random_tiff, wrap_heif, wrap_jpeg, wrap_png, wrap_webp};
use fileid_meta::exif;

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(live, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > layout.size() {
            let live = LIVE.fetch_add(new_size - layout.size(), Ordering::Relaxed) + new_size - layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        } else {
            LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn read_everything(data: &[u8]) -> usize {
    let mut fields = 0;
    if let Ok(exif) = exif::read(data) {
        fields += exif.fields().count();
    }
    if let Ok(exif) = exif::read_tiff_lenient(data) {
        fields += exif.fields().count();
    }
    fields
}

/// Fields hold at most the bytes of their own values, but every field is decoded on request, so overlapping
/// out-of-line values can multiply the input; the reader bounds that by the number of entries it will examine.
const ENTRY_BUDGET_BYTES: usize = (1 << 18) * 96;

fn assert_bounded(data: &[u8], label: &str) {
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    read_everything(data);
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(before);
    let allowed = 4 * data.len() + 64 * 1024 + ENTRY_BUDGET_BYTES;
    assert!(
        peak <= allowed,
        "{label}: peaked at {peak} bytes for a {} byte input",
        data.len()
    );
}

#[test]
fn mutants_never_panic_and_stay_within_memory_bounds() {
    let _serial = ONE_AT_A_TIME.lock().unwrap();
    let mut rng = Rng(0xdead_beef_0bad_f00d);
    let mut seeds: Vec<Vec<u8>> = vec![
        b"II*\0\x08\0\0\0\xff\xff".to_vec(),
        b"MM\0*\0\0\0\x08\xff\xff".to_vec(),
        b"MM\0*\0\0\0\x08\0\x01\x87\x69\0\x04\0\0\0\x01\0\0\0\x08\0\0\0\0".to_vec(),
        b"II*\0\x08\0\0\0\xff\xff\x10\x01\x04\0\xff\xff\xff\xff\x10\0\0\0".to_vec(),
    ];
    for _ in 0..300 {
        let tiff = random_tiff(&mut rng);
        seeds.push(wrap_jpeg(&mut rng, &tiff));
        seeds.push(wrap_png(&mut rng, &tiff));
        seeds.push(wrap_webp(&mut rng, &tiff));
        seeds.push(wrap_heif(&mut rng, &tiff));
        seeds.push(tiff);
    }
    for path in corpus(&["jpg", "jpeg", "png", "webp", "heic", "avif", "tif", "tiff"])
        .iter()
        .take(400)
    {
        if let Ok(data) = std::fs::read(path) {
            seeds.push(data[..data.len().min(64 * 1024)].to_vec());
        }
    }
    for i in 0..mutants_per_run() {
        let base = &seeds[rng.below(seeds.len())];
        let mutant = mutate(&mut rng, base);
        assert_bounded(&mutant, &format!("mutant {i}"));
    }
}

#[test]
fn a_tiff_of_overlapping_pointer_entries_is_cut_off_by_the_entry_budget() {
    let _serial = ONE_AT_A_TIME.lock().unwrap();
    let entries: u16 = 0xffff;
    let mut data = b"II*\0\x08\0\0\0".to_vec();
    data.extend_from_slice(&entries.to_le_bytes());
    for i in 0..entries {
        data.extend_from_slice(&0x8769u16.to_le_bytes());
        data.extend_from_slice(&4u16.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&u32::from(10 + i % 7 * 12).to_le_bytes());
    }
    data.extend_from_slice(&0u32.to_le_bytes());
    let started = std::time::Instant::now();
    assert_bounded(&data, "pointer storm");
    assert!(exif::read(&data).is_err(), "the strict reader rejects an IFD storm");
    assert!(
        exif::read_tiff_lenient(&data).is_ok(),
        "the lenient reader keeps what it read"
    );
    assert!(started.elapsed().as_secs() < 5, "the entry budget must bound the work");
}

#[test]
fn a_huge_ascii_value_of_separators_does_not_multiply_the_input() {
    let _serial = ONE_AT_A_TIME.lock().unwrap();
    let len: usize = 8 << 20;
    let mut data = b"II*\0\x08\0\0\0\x01\0".to_vec();
    data.extend_from_slice(&0x0110u16.to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&(len as u32).to_le_bytes());
    data.extend_from_slice(&18u32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.resize(18 + len, 0);
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let exif = exif::read(&data).expect("readable");
    let model = exif.get(exif::Tag::MODEL).expect("model").to_string();
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(before);
    assert!(model.len() < 1 << 20, "{} rendered bytes", model.len());
    assert!(peak < len, "peaked at {peak} bytes for a {len} byte string value");
}
