//! Shared by every benchmark binary. Standard library only, so it adds the same bytes to the in-house and the
//! incumbent build of a component.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

pub mod logbench;
pub mod nn;

unsafe extern "C" {
    fn getloadavg(averages: *mut f64, count: i32) -> i32;
    fn getrusage(who: i32, usage: *mut Rusage) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct Timeval {
    sec: i64,
    usec: i32,
}

#[repr(C)]
#[derive(Default)]
struct Rusage {
    utime: Timeval,
    stime: Timeval,
    maxrss: i64,
    rest: [i64; 13],
}

fn rusage() -> Rusage {
    let mut usage = Rusage::default();
    // SAFETY: `usage` matches the layout of `struct rusage` on 64-bit macOS and Linux.
    unsafe { getrusage(0, &mut usage) };
    usage
}

/// One-minute load average of the machine.
pub fn load_average() -> f64 {
    let mut averages = [0.0f64; 3];
    // SAFETY: the buffer holds the three doubles getloadavg writes.
    unsafe { getloadavg(averages.as_mut_ptr(), 3) };
    averages[0]
}

/// User plus system CPU seconds this process has used so far.
pub fn cpu_seconds() -> f64 {
    let usage = rusage();
    usage.utime.sec as f64 + usage.utime.usec as f64 * 1e-6 + usage.stime.sec as f64 + usage.stime.usec as f64 * 1e-6
}

/// Peak resident set size of this process in bytes (macOS reports bytes, Linux kilobytes).
pub fn peak_rss_bytes() -> u64 {
    let maxrss = rusage().maxrss.max(0) as u64;
    if cfg!(target_os = "macos") { maxrss } else { maxrss * 1024 }
}

/// Counts live and peak heap bytes while enabled; used to measure an index's memory exactly.
pub struct CountingAlloc;

static ENABLED: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

impl CountingAlloc {
    pub fn enable() {
        LIVE.store(0, Ordering::SeqCst);
        PEAK.store(0, Ordering::SeqCst);
        ENABLED.store(true, Ordering::SeqCst);
    }
    pub fn disable() {
        ENABLED.store(false, Ordering::SeqCst);
    }
    pub fn live() -> usize {
        LIVE.load(Ordering::SeqCst)
    }
    pub fn peak() -> usize {
        PEAK.load(Ordering::SeqCst)
    }
}

fn add(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Ordering::Relaxed) + bytes;
    PEAK.fetch_max(live, Ordering::Relaxed);
}

fn sub(bytes: usize) {
    let _ = LIVE.try_update(Ordering::Relaxed, Ordering::Relaxed, |live| Some(live.saturating_sub(bytes)));
}

// SAFETY: every call forwards to the system allocator unchanged; the counters only observe sizes.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() && ENABLED.load(Ordering::Relaxed) {
            add(layout.size());
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() && ENABLED.load(Ordering::Relaxed) {
            add(layout.size());
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        if ENABLED.load(Ordering::Relaxed) {
            sub(layout.size());
        }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        if !out.is_null() && ENABLED.load(Ordering::Relaxed) {
            sub(layout.size());
            add(new_size);
        }
        out
    }
}

pub fn seconds_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64()
}

/// Value at quantile `q` (0..=1) of an unsorted sample, by nearest rank.
pub fn quantile(samples: &[f64], q: f64) -> f64 {
    if samples.is_empty() {
        return f64::NAN;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let rank = ((sorted.len() as f64 - 1.0) * q).round() as usize;
    sorted[rank]
}

/// Deterministic generator (SplitMix64) so both sides of a comparison see identical data.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// Approximately normal, mean 0, sd 1 (sum of twelve uniforms).
    pub fn gauss(&mut self) -> f32 {
        (0..12).map(|_| self.unit()).sum::<f32>() - 6.0
    }
}

/// `count` unit vectors of `dimension` floats drawn around `sqrt(count)` cluster centres, the shape embeddings of
/// photos and faces take.
pub fn clustered_unit_vectors(count: usize, dimension: usize, seed: u64) -> Vec<f32> {
    let mut rng = Rng(seed);
    let clusters = ((count as f64).sqrt() as usize).max(1);
    let centres: Vec<f32> = (0..clusters * dimension).map(|_| rng.gauss()).collect();
    let mut out = Vec::with_capacity(count * dimension);
    for _ in 0..count {
        let centre = (rng.next_u64() as usize) % clusters;
        let start = out.len();
        for d in 0..dimension {
            out.push(centres[centre * dimension + d] + 0.6 * rng.gauss());
        }
        let norm = out[start..].iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        out[start..].iter_mut().for_each(|x| *x /= norm);
    }
    out
}

/// Ids of the `k` nearest vectors by squared Euclidean distance, nearest first, found by scanning everything.
pub fn exact_nearest(vectors: &[f32], dimension: usize, query: &[f32], k: usize) -> Vec<u32> {
    let mut scored: Vec<(f32, u32)> = vectors
        .chunks_exact(dimension)
        .enumerate()
        .map(|(id, v)| (v.iter().zip(query).map(|(a, b)| (a - b) * (a - b)).sum::<f32>(), id as u32))
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(k).map(|(_, id)| id).collect()
}

pub fn recall(found: &[u32], truth: &[u32]) -> f64 {
    if truth.is_empty() {
        return 1.0;
    }
    found.iter().filter(|id| truth.contains(id)).count() as f64 / truth.len() as f64
}

/// One result record as a JSON object on stdout. Values are numbers or strings; the harness collects these lines.
pub fn emit(fields: &[(&str, Value)]) {
    let mut line = String::from("{");
    for (index, (key, value)) in fields.iter().enumerate() {
        if index > 0 {
            line.push(',');
        }
        line.push_str(&format!("\"{key}\":"));
        match value {
            Value::Num(n) if n.is_finite() => line.push_str(&format!("{n}")),
            Value::Num(_) => line.push_str("null"),
            Value::Int(n) => line.push_str(&format!("{n}")),
            Value::Str(s) => line.push_str(&format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))),
        }
    }
    line.push('}');
    println!("{line}");
}

pub enum Value {
    Num(f64),
    Int(i64),
    Str(String),
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Num(v)
    }
}
impl From<u64> for Value {
    fn from(v: u64) -> Self {
        Value::Int(v as i64)
    }
}
impl From<usize> for Value {
    fn from(v: usize) -> Self {
        Value::Int(v as i64)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::Int(i64::from(v))
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Value::Int(i64::from(v))
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Str(v.to_owned())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Str(v)
    }
}

/// `emit(fields![ "a" => 1.0, "b" => 2usize ])` without the tuple noise.
#[macro_export]
macro_rules! record {
    ($($key:expr => $value:expr),+ $(,)?) => {
        $crate::emit(&[$(($key, $crate::Value::from($value))),+])
    };
}

pub fn args() -> Vec<String> {
    std::env::args().skip(1).collect()
}
