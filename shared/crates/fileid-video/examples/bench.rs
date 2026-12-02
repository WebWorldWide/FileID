//! Median time to demux (and, for MJPEG, decode) the key frame near 25% of each file.
//! Usage: bench RUNS FILE...

use std::fs::File;
use std::time::{Duration, Instant};

use fileid_video::{Codec, decode_keyframe, keyframe_near, probe};

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

fn main() {
    let mut args = std::env::args().skip(1);
    let runs: usize = args
        .next()
        .and_then(|r| r.parse().ok())
        .expect("RUNS must be a number");
    println!("file\tcodec\tprobe_ms\tdemux_ms\tdecode_ms");
    for path in args {
        let mut probe_times = Vec::new();
        let mut demux_times = Vec::new();
        let mut decode_times = Vec::new();
        let mut codec = Codec::Other([0; 4]);
        for _ in 0..runs {
            let started = Instant::now();
            probe(File::open(&path).unwrap()).unwrap();
            probe_times.push(started.elapsed());
            let started = Instant::now();
            let sample = keyframe_near(File::open(&path).unwrap(), 0.25).unwrap();
            demux_times.push(started.elapsed());
            codec = sample.track.codec;
            if codec == Codec::Mjpeg {
                let started = Instant::now();
                decode_keyframe(&sample).unwrap();
                decode_times.push(started.elapsed());
            }
        }
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let decode = if decode_times.is_empty() {
            "-".to_string()
        } else {
            format!("{:.2}", ms(median(decode_times)))
        };
        println!(
            "{path}\t{codec:?}\t{:.3}\t{:.3}\t{decode}",
            ms(median(probe_times)),
            ms(median(demux_times))
        );
    }
}
