//! Mutation fuzzing of the response head parser and the chunked decoder. Every mutated input must return `Ok` or `Err` without panicking, stay within the documented limits, and never allocate more than a small multiple of the input.

// The only unsafe code in the crate: a pass-through allocator that records the largest request.
#![allow(unsafe_code)]

use fileid_http::{BodyFraming, ChunkDecoder, MAX_HEAD_BYTES, MAX_HEADERS, parse_head};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TrackingAllocator;

static LARGEST_ALLOCATION: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST_ALLOCATION.fetch_max(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LARGEST_ALLOCATION.fetch_max(new_size, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator;

#[cfg(debug_assertions)]
const HEAD_CASES: usize = 20_000;
#[cfg(not(debug_assertions))]
const HEAD_CASES: usize = 150_000;

#[cfg(debug_assertions)]
const CHUNK_CASES: usize = 20_000;
#[cfg(not(debug_assertions))]
const CHUNK_CASES: usize = 150_000;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const INTERESTING: &[&[u8]] = &[
    b"\r\n",
    b"\r",
    b"\n",
    b"\0",
    b": ",
    b":",
    b" ",
    b"\t",
    b"HTTP/1.1 ",
    b"Content-Length: ",
    b"Transfer-Encoding: chunked\r\n",
    b"99999999999999999999",
    b"-1",
    b"ffffffffffffffff",
    b"10000000000000000",
    b";",
    b"\r\n\r\n",
    b"\xff\xfe",
    b"0\r\n\r\n",
];

fn mutate(rng: &mut Rng, seed: &[u8], corpus: &[Vec<u8>]) -> Vec<u8> {
    let mut data = seed.to_vec();
    for _ in 0..1 + rng.below(6) {
        match rng.below(8) {
            0 if !data.is_empty() => {
                let i = rng.below(data.len());
                data[i] = rng.next() as u8;
            }
            1 if !data.is_empty() => {
                let i = rng.below(data.len());
                data[i] ^= 1 << rng.below(8);
            }
            2 => {
                let i = rng.below(data.len() + 1);
                let piece = INTERESTING[rng.below(INTERESTING.len())];
                data.splice(i..i, piece.iter().copied());
            }
            3 if !data.is_empty() => {
                let i = rng.below(data.len());
                let j = (i + 1 + rng.below(16)).min(data.len());
                data.drain(i..j);
            }
            4 => {
                let keep = rng.below(data.len() + 1);
                data.truncate(keep);
            }
            5 if !data.is_empty() => {
                let i = rng.below(data.len());
                let j = (i + 1 + rng.below(64)).min(data.len());
                let copy = data[i..j].to_vec();
                let times = 1 + rng.below(40);
                for _ in 0..times {
                    data.splice(j..j, copy.iter().copied());
                }
            }
            6 => {
                let other = &corpus[rng.below(corpus.len())];
                let cut = rng.below(other.len() + 1);
                let at = rng.below(data.len() + 1);
                data.truncate(at);
                data.extend_from_slice(&other[cut..]);
            }
            _ => {
                let i = rng.below(data.len() + 1);
                let filler = rng.next() as u8;
                data.splice(i..i, std::iter::repeat_n(filler, rng.below(300)));
            }
        }
        data.truncate(200_000);
    }
    data
}

fn head_corpus() -> Vec<Vec<u8>> {
    [
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello",
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-9/100\r\nAccept-Ranges: bytes\r\nContent-Length: 10\r\nETag: \"abc\"\r\n\r\n",
        "HTTP/1.1 302 Found\r\nLocation: https://cdn.example/file?sig=abc\r\nContent-Length: 0\r\n\r\n",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
        "HTTP/1.0 200 OK\r\nConnection: keep-alive\r\n\r\n",
        "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 204 No Content\r\n\r\n",
        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */100\r\n\r\n",
        "HTTP/1.1 200 OK\r\nX-A: 1\r\nX-B: 2\r\nX-C: 3\r\nSet-Cookie: a=b\r\nSet-Cookie: c=d\r\n\r\n",
    ]
    .iter()
    .map(|s| s.as_bytes().to_vec())
    .collect()
}

fn chunk_corpus() -> Vec<Vec<u8>> {
    [
        &b"5\r\nhello\r\n0\r\n\r\n"[..],
        b"a;name=value\r\n0123456789\r\n0\r\nTrailer: v\r\n\r\n",
        b"1\r\nx\r\n1\r\ny\r\n1\r\nz\r\n0\r\n\r\n",
        b"FF\r\n",
        b"0\r\n\r\n",
    ]
    .iter()
    .map(|s| s.to_vec())
    .collect()
}

/// One test function so the two campaigns never run concurrently: the allocation counter is process-wide.
#[test]
fn mutated_inputs_never_panic_or_over_allocate() {
    fuzz_response_heads();
    fuzz_chunked_bodies();
}

fn fuzz_response_heads() {
    let corpus = head_corpus();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut parsed, mut rejected, mut incomplete) = (0usize, 0usize, 0usize);
    for case in 0..HEAD_CASES {
        let input = mutate(&mut rng, &corpus[case % corpus.len()], &corpus);
        LARGEST_ALLOCATION.store(0, Ordering::Relaxed);
        match parse_head(&input) {
            Ok(Some((head, used))) => {
                parsed += 1;
                assert!(
                    used <= input.len() && used <= MAX_HEAD_BYTES,
                    "used {used} of {}",
                    input.len()
                );
                assert!(head.headers.len() <= MAX_HEADERS);
                if let Ok(BodyFraming::Length(_)) = head.framing(false) {
                    assert!(head.content_length().unwrap().is_some());
                }
                let _ = head.keeps_connection_alive();
            }
            Ok(None) => {
                incomplete += 1;
                assert!(input.len() < MAX_HEAD_BYTES);
            }
            Err(_) => rejected += 1,
        }
        let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
        assert!(
            largest <= 4 * input.len().min(MAX_HEAD_BYTES) + 4096,
            "allocated {largest} bytes for a {} byte input",
            input.len()
        );
    }
    assert!(
        parsed > 1000 && rejected > 1000 && incomplete > 100,
        "corpus does not cover all outcomes: {parsed} parsed, {rejected} rejected, {incomplete} incomplete"
    );
}

fn fuzz_chunked_bodies() {
    let corpus = chunk_corpus();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let (mut finished, mut rejected) = (0usize, 0usize);
    for case in 0..CHUNK_CASES {
        let input = mutate(&mut rng, &corpus[case % corpus.len()], &corpus);
        LARGEST_ALLOCATION.store(0, Ordering::Relaxed);
        let mut decoder = ChunkDecoder::new();
        let mut out = Vec::new();
        let mut consumed = 0;
        let mut failed = false;
        let step = 1 + rng.below(40);
        for piece in input.chunks(step) {
            match decoder.decode(piece, &mut out) {
                Ok(used) => {
                    assert!(used <= piece.len());
                    consumed += used;
                    if decoder.is_done() {
                        break;
                    }
                }
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        if failed {
            rejected += 1;
        } else {
            assert!(out.len() <= consumed && consumed <= input.len());
            finished += usize::from(decoder.is_done());
        }
        let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
        assert!(
            largest <= 4 * input.len() + 4096,
            "allocated {largest} bytes for a {} byte input",
            input.len()
        );
    }
    assert!(
        finished > 1000 && rejected > 1000,
        "corpus does not cover all outcomes: {finished} finished, {rejected} rejected"
    );
}
