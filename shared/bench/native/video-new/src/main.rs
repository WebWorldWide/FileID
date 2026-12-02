//! `video-new <runs> <file>...`: median header-probe, key-frame-sample and (MJPEG) key-frame decode time per file.

use bench_util::{load_average, quantile, record};
use fileid_video::{decode_keyframe, keyframe_near, probe};
use std::fs::File;
use std::time::Instant;

fn main() {
    let mut args = bench_util::args().into_iter();
    let runs: usize = args.next().unwrap().parse().unwrap();
    for path in args {
        let load = load_average();
        let (mut probe_ms, mut sample_ms, mut decode_ms) = (Vec::new(), Vec::new(), Vec::new());
        let mut decoded = false;
        for _ in 0..runs {
            let start = Instant::now();
            let info = probe(File::open(&path).unwrap()).unwrap();
            probe_ms.push(start.elapsed().as_secs_f64() * 1e3);
            std::hint::black_box(info);
            let start = Instant::now();
            let sample = keyframe_near(File::open(&path).unwrap(), 0.25).unwrap();
            sample_ms.push(start.elapsed().as_secs_f64() * 1e3);
            let start = Instant::now();
            if decode_keyframe(&sample).is_ok() {
                decoded = true;
                decode_ms.push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        let name = std::path::Path::new(&path).file_name().unwrap().to_string_lossy().into_owned();
        record!("impl" => "fileid-video", "file" => name, "probe_ms" => quantile(&probe_ms, 0.5), "keyframe_sample_ms" => quantile(&sample_ms, 0.5),
            "keyframe_decode_ms" => if decoded { quantile(&decode_ms, 0.5) } else { f64::NAN }, "runs" => runs, "load_start" => load, "load_end" => load_average());
    }
}
