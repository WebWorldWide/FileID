//! Hostile markup: no panic, bounded memory, and linear time on the inputs that cost quadratic time in naive scanners.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{Rng, corpus, mutants_per_run, mutate, random_xml};
use fileid_meta::xml::{Event, MAX_DEPTH, Reader};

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

fn drain(source: &str) -> usize {
    let mut reader = Reader::new(source);
    let mut events = 0;
    while let Ok(event) = reader.next_event() {
        events += 1;
        if event == Event::Eof {
            break;
        }
    }
    events
}

fn assert_bounded(source: &str, label: &str) {
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let events = drain(source);
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(before);
    assert!(
        events <= source.len() + 1,
        "{label}: {events} events from {} bytes",
        source.len()
    );
    assert!(
        peak <= 16 * MAX_DEPTH + 4096,
        "{label}: peaked at {peak} bytes for a {} byte input",
        source.len()
    );
}

#[test]
fn mutants_never_panic_and_hold_no_more_than_the_element_stack() {
    let _serial = ONE_AT_A_TIME.lock().unwrap();
    let mut rng = Rng(0xbad_c0de_f00d_cafe);
    let mut bases: Vec<String> = (0..500).map(|_| random_xml(&mut rng)).collect();
    for path in corpus(&["xml", "svg", "html"]).iter().take(300) {
        if let Ok(bytes) = std::fs::read(path) {
            bases.push(String::from_utf8_lossy(&bytes[..bytes.len().min(16 * 1024)]).into_owned());
        }
    }
    for i in 0..mutants_per_run() {
        let base = &bases[rng.below(bases.len())];
        let mutant = mutate(&mut rng, base.as_bytes());
        assert_bounded(&String::from_utf8_lossy(&mutant), &format!("mutant {i}"));
    }
}

#[test]
fn scanning_does_not_go_quadratic_on_unterminated_constructs() {
    let _serial = ONE_AT_A_TIME.lock().unwrap();
    let size = 4 << 20;
    let cases = [
        format!("<a b=\"{}", "x>".repeat(size / 2)),
        format!("<!--{}", "- ".repeat(size / 2)),
        format!("<![CDATA[{}", "]".repeat(size)),
        format!("<!DOCTYPE a [{}", "<!ENTITY x \"".repeat(size / 12)),
        format!("<?pi {}", "?".repeat(size)),
        "&".repeat(size),
        "<".repeat(size),
        "<a>".repeat(size / 3),
        format!("<a>{}", "&amp".repeat(size / 4)),
    ];
    for (i, case) in cases.iter().enumerate() {
        let started = std::time::Instant::now();
        assert_bounded(case, &format!("case {i}"));
        assert!(started.elapsed().as_secs() < 5, "case {i} took {:?}", started.elapsed());
    }
}

#[test]
fn nesting_past_the_limit_ends_the_stream() {
    let deep = "<a>".repeat(MAX_DEPTH + 1);
    let mut reader = Reader::new(&deep);
    let mut starts = 0;
    while let Ok(Event::Start(_)) = reader.next_event() {
        starts += 1;
    }
    assert_eq!(starts, MAX_DEPTH);
    assert_eq!(reader.next_event(), Ok(Event::Eof));
}
