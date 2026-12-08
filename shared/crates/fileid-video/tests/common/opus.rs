//! Generated Opus clips and the libopus reference decode (through ffmpeg) shared by the Opus tests.

use std::path::{Path, PathBuf};
use std::process::Command;

use fileid_video::audio::opus::Decoder;
use fileid_video::audio::opus::stream::read_ogg;

pub fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn ffmpeg(args: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .status()
        .expect("ffmpeg");
    assert!(status.success(), "ffmpeg {args:?}");
}

/// A voiced source with a gliding pitch, formant-like partials and bursts of noise, one expression per channel.
pub fn speech() -> [String; 2] {
    let voiced = "(0.5+0.5*sin(2*PI*3*t))*(sin(2*PI*(120*t+8*sin(2*PI*0.7*t)))+0.5*sin(2*PI*(240*t+16*sin(2*PI*0.7*t)))+0.3*sin(2*PI*(360*t+24*sin(2*PI*0.7*t)))+0.2*sin(2*PI*(720*t+48*sin(2*PI*0.7*t)))+0.15*sin(2*PI*(2400*t+150*sin(2*PI*0.7*t))))";
    let noise = "0.4*gt(sin(2*PI*1.3*t),0.8)*(random(0)-0.5)";
    [
        format!("0.18*({voiced})+0.6*{noise}"),
        format!("0.15*({voiced})+0.3*{noise}"),
    ]
}

/// A chord with a slow swell, high partials and decaying noise bursts, one expression per channel.
pub fn music() -> [String; 2] {
    let chord = "0.12*sin(2*PI*220*t)+0.09*sin(2*PI*277.18*t)+0.08*sin(2*PI*329.63*t)+0.04*sin(2*PI*5000*t)+0.03*sin(2*PI*11000*t)";
    let drums = "0.35*exp(-30*mod(t,0.5))*(random(1)-0.5)";
    [
        format!("({chord})*(0.6+0.4*sin(2*PI*0.5*t))+{drums}"),
        format!("({chord})*0.8+0.7*{drums}"),
    ]
}

/// Speech for the first half of every three seconds, music for the second half.
pub fn mixed() -> [String; 2] {
    let (s, m) = (speech(), music());
    [0, 1].map(|c| format!("if(lt(mod(t,3),1.5),{},{})", s[c], m[c]))
}

/// Speech that stops for a second and a half out of every two, so the encoder goes discontinuous.
pub fn gapped() -> [String; 2] {
    let s = speech();
    [0, 1].map(|c| format!("if(lt(mod(t,2),0.5),{},0)", s[c]))
}

pub fn signal(kind: &str, channels: u32) -> String {
    let expressions = match kind {
        "speech" => speech(),
        "music" => music(),
        "gapped" => gapped(),
        _ => mixed(),
    };
    if channels == 1 {
        expressions[0].clone()
    } else {
        expressions.join("|")
    }
}

/// Encodes `seconds` of the named signal with libopus; `codec_args` carry bitrate, application and frame duration.
pub fn make(name: &str, kind: &str, channels: u32, seconds: f32, codec_args: &[&str]) -> PathBuf {
    let path = scratch("opus-clips").join(name);
    let layout = if channels == 1 { "mono" } else { "stereo" };
    let source = format!(
        "aevalsrc=exprs='{}':s=48000:d={seconds}:c={layout}",
        signal(kind, channels)
    );
    let mut args = vec!["-f", "lavfi", "-i", &source, "-c:a", "libopus"];
    args.extend_from_slice(codec_args);
    args.push(path.to_str().unwrap());
    ffmpeg(&args);
    path
}

/// libopus's own decode as ffmpeg writes it: 48 kHz, 16-bit samples scaled to +-1.
pub fn libopus_decode(path: &Path, channels: u32) -> Vec<f32> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-c:a", "libopus", "-i"])
        .arg(path)
        .args([
            "-f",
            "f32le",
            "-ac",
            &channels.to_string(),
            "-ar",
            "48000",
            "-",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    out.stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

/// Our decode of an Ogg Opus file, with the pre-skip and end trimming applied and rounded to 16 bits like ffmpeg's.
pub fn our_decode(path: &Path) -> Vec<f32> {
    let data = std::fs::read(path).unwrap();
    let ogg = read_ogg(&data).unwrap();
    let channels = usize::from(ogg.head.channels);
    let mut decoder = Decoder::new(channels).unwrap();
    decoder.set_gain_q8(i32::from(ogg.head.gain_q8));
    let mut samples = Vec::new();
    for packet in &ogg.packets {
        decoder.decode(packet, &mut samples).unwrap();
    }
    let skip = usize::from(ogg.head.pre_skip) * channels;
    let end = ogg.total_samples.map_or(samples.len(), |t| {
        (skip + t as usize * channels).min(samples.len())
    });
    samples[skip.min(end)..end]
        .iter()
        .map(|v| (v * 32768.0).round().clamp(-32768.0, 32767.0) / 32768.0)
        .collect()
}

pub fn snr_db(reference: &[f32], ours: &[f32]) -> f64 {
    let n = reference.len().min(ours.len());
    let (mut signal, mut noise) = (0f64, 0f64);
    for i in 0..n {
        let r = f64::from(reference[i]);
        let d = r - f64::from(ours[i]);
        signal += r * r;
        noise += d * d;
    }
    10.0 * (signal / noise.max(1e-30)).log10()
}

/// SNR of our decode against libopus's for one clip, after checking both have the same length.
pub fn compare(path: &Path, channels: u32) -> f64 {
    let reference = libopus_decode(path, channels);
    let ours = our_decode(path);
    assert_eq!(
        ours.len(),
        reference.len(),
        "{}: sample count",
        path.display()
    );
    snr_db(&reference, &ours)
}

/// The packet kinds in a clip: how many times the mode changes and which of S(ILK), H(ybrid) and C(ELT) appear.
pub fn modes(path: &Path) -> (usize, String) {
    let ogg = read_ogg(&std::fs::read(path).unwrap()).unwrap();
    let kind = |p: &Vec<u8>| {
        if p[0] & 0x80 != 0 {
            'C'
        } else if p[0] & 0x60 == 0x60 {
            'H'
        } else {
            'S'
        }
    };
    let kinds: Vec<char> = ogg.packets.iter().map(kind).collect();
    let changes = kinds.windows(2).filter(|w| w[0] != w[1]).count();
    let mut seen = kinds;
    seen.sort_unstable();
    seen.dedup();
    (changes, seen.into_iter().collect())
}
