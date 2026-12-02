//! Mono downmix and band-limited resampling to the 16 kHz that on-device speech models take.

use super::Pcm;

pub const SPEECH_RATE: u32 = 16_000;
const ZERO_CROSSINGS: f64 = 16.0;
const TABLE_STEPS: usize = 256;

fn kernel_table() -> Vec<f32> {
    let width = ZERO_CROSSINGS as usize;
    (0..=width * TABLE_STEPS)
        .map(|i| {
            let x = i as f64 / TABLE_STEPS as f64;
            let sinc = if x == 0.0 {
                1.0
            } else {
                (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
            };
            let window = 0.5 + 0.5 * (std::f64::consts::PI * x / ZERO_CROSSINGS).cos();
            (sinc * window) as f32
        })
        .collect()
}

fn mono(pcm: &Pcm) -> Vec<f32> {
    let channels = usize::from(pcm.channels.max(1));
    pcm.samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().map(|s| f32::from(*s)).sum::<f32>() / channels as f32)
        .collect()
}

/// Averages the channels and resamples to 16 kHz with a windowed-sinc low-pass at the lower of the two Nyquist rates.
pub fn to_mono_16k(pcm: &Pcm) -> Vec<i16> {
    let input = mono(pcm);
    let to_i16 = |v: f32| v.round().clamp(-32768.0, 32767.0) as i16;
    if pcm.sample_rate == SPEECH_RATE || pcm.sample_rate == 0 {
        return input.into_iter().map(to_i16).collect();
    }
    let step = f64::from(pcm.sample_rate) / f64::from(SPEECH_RATE);
    let cutoff = (1.0 / step).min(1.0);
    let reach = ZERO_CROSSINGS / cutoff;
    let table = kernel_table();
    let outputs = (input.len() as f64 / step).floor() as usize;
    let mut out = Vec::with_capacity(outputs);
    for n in 0..outputs {
        let centre = n as f64 * step;
        let first = (centre - reach).ceil().max(0.0) as usize;
        let last = ((centre + reach).floor() as usize).min(input.len().saturating_sub(1));
        let mut sum = 0.0f32;
        let mut weight = 0.0f32;
        for (k, sample) in input.iter().enumerate().take(last + 1).skip(first) {
            let distance = ((k as f64 - centre).abs() * cutoff) * TABLE_STEPS as f64;
            let at = distance as usize;
            let Some(&low) = table.get(at) else { continue };
            let high = table.get(at + 1).copied().unwrap_or(low);
            let tap = low + (high - low) * (distance - at as f64) as f32;
            sum += sample * tap;
            weight += tap;
        }
        out.push(to_i16(if weight.abs() > 1e-6 {
            sum / weight
        } else {
            0.0
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, seconds: f64) -> Pcm {
        let n = (f64::from(rate) * seconds) as usize;
        Pcm {
            sample_rate: rate,
            channels: 1,
            samples: (0..n)
                .map(|i| {
                    (12_000.0 * (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin())
                        as i16
                })
                .collect(),
        }
    }

    fn rms(samples: &[i16]) -> f64 {
        (samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    }

    #[test]
    fn a_tone_below_the_new_nyquist_keeps_its_level_and_length() {
        for rate in [48_000, 44_100, 22_050, 8_000] {
            let out = to_mono_16k(&tone(rate, 440.0, 1.0));
            assert!(
                (out.len() as i64 - 16_000).abs() <= 2,
                "{rate}: {}",
                out.len()
            );
            let level = rms(&out[1000..out.len() - 1000]);
            assert!(
                (level - 12_000.0 / 2f64.sqrt()).abs() < 150.0,
                "{rate}: {level}"
            );
        }
    }

    #[test]
    fn a_tone_above_the_new_nyquist_is_removed_not_folded_back() {
        let out = to_mono_16k(&tone(48_000, 12_000.0, 1.0));
        assert!(rms(&out[1000..out.len() - 1000]) < 300.0);
    }

    #[test]
    fn stereo_is_averaged_and_silence_stays_silent() {
        let pcm = Pcm {
            sample_rate: 16_000,
            channels: 2,
            samples: vec![100, 300, -50, 50, 0, 0],
        };
        assert_eq!(to_mono_16k(&pcm), [200, 0, 0]);
        assert!(
            to_mono_16k(&Pcm {
                sample_rate: 44_100,
                channels: 1,
                samples: vec![0; 4410]
            })
            .iter()
            .all(|s| *s == 0)
        );
    }
}
