//! A sound effect generator from scratch: a [`Sound`] holds oscillator or noise layers, each with a
//! pitch sweep, envelope, filter, and left-right position, plus a shared reverb. The result is a 48
//! kHz 16-bit stereo WAV that can be used as a `SoundCue`. The same input always gives the same
//! result.
use crate::ffmpeg::Temp;
use panggung_core::{Error, Result};
use std::f32::consts::{FRAC_PI_4, PI, SQRT_2, TAU};
use std::path::Path;

pub const RATE: u32 = 48000;
const RATE_F: f32 = RATE as f32;
const MAX_SECONDS: f32 = 300.0;
const MAX_LAYERS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wave {
    #[default]
    Sine,
    Triangle,
    Square,
    Saw,
    /// Flat hiss; `frequency` is ignored, shape its color with `filter`.
    Noise,
}

/// Seconds, except `sustain` (0..1). `release` is the final part within `Layer::duration`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Envelope {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Default for Envelope {
    /// No shaping, only smooth enough at both ends to avoid a click.
    fn default() -> Self {
        Self {
            attack: 0.002,
            decay: 0.0,
            sustain: 1.0,
            release: 0.01,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Low,
    High,
    Band,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filter {
    pub pass: Pass,
    /// Cutoff frequency in Hz at the start and end of the layer.
    pub cutoff: (f32, f32),
    /// 0.707 = flat; the larger, the more it rings at the cutoff frequency.
    pub resonance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layer {
    pub wave: Wave,
    /// Hz at the start and end of the layer; the change sounds even (exponential).
    pub frequency: (f32, f32),
    /// Seconds since the start of the sound.
    pub start: f32,
    pub duration: f32,
    /// Linear amplitude; 1 = full.
    pub volume: f32,
    /// -1 left, 0 center, 1 right.
    pub pan: f32,
    pub envelope: Envelope,
    pub filter: Option<Filter>,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            wave: Wave::Sine,
            frequency: (440.0, 440.0),
            start: 0.0,
            duration: 0.5,
            volume: 0.5,
            pan: 0.0,
            envelope: Envelope::default(),
            filter: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reverb {
    /// 0 = dry, 1 = reverb only.
    pub mix: f32,
    /// Seconds until the reverb has dropped by 60 dB; this tail is added to the length of the
    /// sound.
    pub decay: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sound {
    pub layers: Vec<Layer>,
    pub reverb: Option<Reverb>,
    /// Noise seed.
    pub seed: u64,
}

impl Sound {
    /// Left-right samples. When the peak exceeds the limit, the whole sound is turned down so it
    /// does not clip.
    pub fn render(&self) -> Result<Vec<[f32; 2]>> {
        let length = self.check()?;
        let mut out = vec![[0.0; 2]; (length * RATE_F).ceil() as usize];
        for (i, layer) in self.layers.iter().enumerate() {
            add_layer(&mut out, layer, self.seed.wrapping_add(i as u64));
        }
        if let Some(reverb) = self.reverb {
            add_reverb(&mut out, reverb);
        }
        let peak = out.iter().flatten().fold(0.0f32, |m, s| m.max(s.abs()));
        if peak > 0.98 {
            out.iter_mut().flatten().for_each(|s| *s *= 0.98 / peak);
        }
        Ok(out)
    }

    /// Write to `path` (.wav). An existing file is replaced only when the write succeeds.
    pub fn save(&self, path: &Path) -> Result<()> {
        let fail = |e| {
            Error::new(format!(
                "Sound {} could not be written: {e}",
                path.display()
            ))
        };
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        {
            return Err(fail(std::io::Error::other("the name must end in .wav")));
        }
        let bytes = wav(&self.render()?);
        let path = std::path::absolute(path).map_err(fail)?;
        let temp = Temp::new(path.parent().unwrap_or(&path), "wav");
        std::fs::write(&temp.0, bytes).map_err(fail)?;
        std::fs::rename(&temp.0, &path).map_err(fail)
    }

    /// Check all numbers; the result is the length of the sound in seconds.
    fn check(&self) -> Result<f32> {
        if self.layers.is_empty() || self.layers.len() > MAX_LAYERS {
            return Err(Error::new(format!(
                "A sound needs 1 to {MAX_LAYERS} layers, not {}",
                self.layers.len()
            )));
        }
        let mut length = 0.0f32;
        for (i, layer) in self.layers.iter().enumerate() {
            let range = |name: &str, value: f32, low: f32, high: f32| {
                // NaN belongs to no range, so it is refused as well.
                if (low..=high).contains(&value) {
                    return Ok(());
                }
                Err(Error::new(format!(
                    "Layer {}: {name} must be {low} to {high}, not {value}",
                    i + 1
                )))
            };
            range("start", layer.start, 0.0, MAX_SECONDS)?;
            range("duration", layer.duration, 0.001, MAX_SECONDS)?;
            range("volume", layer.volume, 0.0, 10.0)?;
            range("pan", layer.pan, -1.0, 1.0)?;
            range("attack", layer.envelope.attack, 0.0, MAX_SECONDS)?;
            range("decay", layer.envelope.decay, 0.0, MAX_SECONDS)?;
            range("sustain", layer.envelope.sustain, 0.0, 1.0)?;
            range("release", layer.envelope.release, 0.0, MAX_SECONDS)?;
            if layer.wave != Wave::Noise {
                range("start frequency", layer.frequency.0, 1.0, 20000.0)?;
                range("end frequency", layer.frequency.1, 1.0, 20000.0)?;
            }
            if let Some(filter) = layer.filter {
                range("start cutoff", filter.cutoff.0, 10.0, 20000.0)?;
                range("end cutoff", filter.cutoff.1, 10.0, 20000.0)?;
                range("resonance", filter.resonance, 0.1, 50.0)?;
            }
            length = length.max(layer.start + layer.duration);
        }
        if let Some(Reverb { mix, decay }) = self.reverb {
            if !(0.0..=1.0).contains(&mix) || !(0.05..=30.0).contains(&decay) {
                return Err(Error::new(format!(
                    "Reverb: mix must be 0 to 1 and decay 0.05 to 30 seconds, not {mix} and {decay}"
                )));
            }
            length += decay;
        }
        if length > MAX_SECONDS {
            return Err(Error::new(format!(
                "A sound of {length:.1} seconds exceeds the limit of {MAX_SECONDS} seconds"
            )));
        }
        Ok(length)
    }
}

fn add_layer(out: &mut [[f32; 2]], layer: &Layer, seed: u64) {
    let from = (layer.start * RATE_F) as usize;
    let count = (layer.duration * RATE_F) as usize;
    // Constant-power pan: the total power of both sides does not change when the sound is moved.
    let angle = (layer.pan + 1.0) * FRAC_PI_4;
    let gain = [angle.cos(), angle.sin()].map(|g| g * layer.volume * SQRT_2);
    let sweep = |(a, b): (f32, f32), k: f32| a * (b / a).powf(k);
    let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    let mut phase = 0.0f32;
    let mut state = [0.0f32; 2];
    for (i, sample) in out.iter_mut().skip(from).take(count).enumerate() {
        let k = i as f32 / count as f32;
        let mut value = if layer.wave == Wave::Noise {
            noise(&mut random)
        } else {
            let step = sweep(layer.frequency, k) / RATE_F;
            let value = oscillate(layer.wave, phase, step);
            phase = (phase + step).fract();
            value
        };
        if let Some(filter) = layer.filter {
            value = run_filter(&mut state, filter, sweep(filter.cutoff, k), value);
        }
        value *= level(layer.envelope, i as f32 / RATE_F, layer.duration);
        sample[0] += value * gain[0];
        sample[1] += value * gain[1];
    }
}

fn oscillate(wave: Wave, phase: f32, step: f32) -> f32 {
    match wave {
        Wave::Triangle => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
        Wave::Saw => 2.0 * phase - 1.0 - corner(phase, step),
        Wave::Square => {
            let level = if phase < 0.5 { 1.0 } else { -1.0 };
            level + corner(phase, step) - corner((phase + 0.5).fract(), step)
        }
        Wave::Sine | Wave::Noise => (phase * TAU).sin(),
    }
}

/// PolyBLEP: smooths the jumps in a wave so that high notes do not hiss (aliasing).
fn corner(phase: f32, step: f32) -> f32 {
    if phase < step {
        let t = phase / step;
        2.0 * t - t * t - 1.0
    } else if phase > 1.0 - step {
        let t = (phase - 1.0) / step;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

/// SplitMix64, -1..1.
fn noise(state: &mut u64) -> f32 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

fn level(envelope: Envelope, time: f32, duration: f32) -> f32 {
    let Envelope {
        attack,
        decay,
        sustain,
        release,
    } = envelope;
    let body = if time < attack {
        time / attack
    } else if time < attack + decay {
        1.0 + (sustain - 1.0) * (time - attack) / decay
    } else {
        sustain
    };
    let left = duration - time;
    if left < release {
        body * left.max(0.0) / release
    } else {
        body
    }
}

/// A state variable filter in TPT form; stays stable while its cutoff frequency is swept.
fn run_filter(state: &mut [f32; 2], filter: Filter, cutoff: f32, input: f32) -> f32 {
    let g = (PI * cutoff / RATE_F).tan();
    let k = 1.0 / filter.resonance;
    let band = (state[0] + g * (input - state[1])) / (1.0 + g * (g + k));
    let low = state[1] + g * band;
    state[0] = 2.0 * band - state[0];
    state[1] = 2.0 * low - state[1];
    match filter.pass {
        Pass::Low => low,
        Pass::Band => band * k,
        Pass::High => input - k * band - low,
    }
}

/// Schroeder reverb: four damped combs in parallel and then two allpasses, slightly different on
/// each side.
fn add_reverb(out: &mut [[f32; 2]], reverb: Reverb) {
    for side in 0..2 {
        let dry: Vec<f32> = out.iter().map(|s| s[side]).collect();
        let mut wet = vec![0.0; dry.len()];
        for delay in [1687, 1931, 2053, 2251].map(|d| d + side * 37) {
            // Each pass loses power in proportion to its length, so all of them drop 60 dB in
            // `decay`.
            let feedback = 10f32.powf(-3.0 * delay as f32 / RATE_F / reverb.decay);
            let mut line = vec![0.0f32; delay];
            let mut soft = 0.0;
            for (i, (input, wet)) in dry.iter().zip(&mut wet).enumerate() {
                let slot = &mut line[i % delay];
                let old = *slot;
                soft = old * 0.7 + soft * 0.3;
                *slot = input + soft * feedback;
                *wet += old * 0.25;
            }
        }
        for delay in [241, 83].map(|d| d + side * 11) {
            let mut line = vec![0.0f32; delay];
            for (i, wet) in wet.iter_mut().enumerate() {
                let slot = &mut line[i % delay];
                let old = *slot;
                *slot = *wet + old * 0.5;
                *wet = old - *slot * 0.5;
            }
        }
        for (sample, wet) in out.iter_mut().zip(wet) {
            sample[side] += (wet - sample[side]) * reverb.mix;
        }
    }
}

/// 16-bit stereo PCM WAV.
fn wav(samples: &[[f32; 2]]) -> Vec<u8> {
    let data = samples.len() as u32 * 4; // MAX_SECONDS keeps this far below 4 GB
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(2u16.to_le_bytes()); // channels
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 4).to_le_bytes());
    out.extend(4u16.to_le_bytes()); // bytes per stereo sample
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for sample in samples.iter().flatten() {
        out.extend(((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(layer: Layer) -> Sound {
        Sound {
            layers: vec![layer],
            ..Sound::default()
        }
    }

    fn loudness(samples: &[[f32; 2]]) -> f32 {
        (samples.iter().map(|s| s[0] * s[0]).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn crossings(samples: &[[f32; 2]]) -> usize {
        samples
            .windows(2)
            .filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0)
            .count()
    }

    #[test]
    fn waves_have_right_pitch_and_level() {
        for wave in [Wave::Sine, Wave::Triangle, Wave::Square, Wave::Saw] {
            let layer = Layer {
                wave,
                duration: 1.0,
                ..Layer::default()
            };
            let out = sound(layer).render().unwrap();
            assert_eq!(out.len(), 48000);
            let count = crossings(&out);
            assert!(count.abs_diff(440) <= 2, "{wave:?} {count}");
            let peak = out.iter().fold(0.0f32, |m, s| m.max(s[0].abs()));
            assert!((0.45..0.56).contains(&peak), "{wave:?} {peak}");
        }
    }

    #[test]
    fn sweep_pan_and_envelope() {
        let layer = Layer {
            frequency: (100.0, 1600.0),
            duration: 1.0,
            pan: -1.0,
            envelope: Envelope {
                attack: 0.1,
                decay: 0.1,
                sustain: 0.5,
                release: 0.2,
            },
            ..Layer::default()
        };
        let out = sound(layer).render().unwrap();
        assert!(crossings(&out[24000..]) > 3 * crossings(&out[..24000]));
        assert!(out.iter().all(|s| s[1].abs() < 1e-6));
        let e = layer.envelope;
        for (time, expected) in [
            (0.05, 0.5),
            (0.1, 1.0),
            (0.15, 0.75),
            (0.5, 0.5),
            (0.9, 0.25),
        ] {
            assert!((level(e, time, 1.0) - expected).abs() < 1e-4, "{time}");
        }
    }

    #[test]
    fn filters_remove_the_right_side() {
        let run = |pass, frequency| {
            let layer = Layer {
                frequency: (frequency, frequency),
                filter: Some(Filter {
                    pass,
                    cutoff: (1000.0, 1000.0),
                    resonance: 0.707,
                }),
                ..Layer::default()
            };
            loudness(&sound(layer).render().unwrap())
        };
        assert!(run(Pass::Low, 100.0) > 50.0 * run(Pass::Low, 10000.0));
        assert!(run(Pass::High, 10000.0) > 50.0 * run(Pass::High, 100.0));
        assert!(run(Pass::Band, 1000.0) > 5.0 * run(Pass::Band, 100.0));
    }

    #[test]
    fn reverb_tail_decays_and_noise_is_deterministic() {
        let mut s = sound(Layer {
            wave: Wave::Noise,
            duration: 0.1,
            ..Layer::default()
        });
        s.reverb = Some(Reverb {
            mix: 0.5,
            decay: 1.0,
        });
        let out = s.render().unwrap();
        assert_eq!(out, s.render().unwrap());
        assert!(out.len().abs_diff(52800) <= 1);
        let (early, late) = (loudness(&out[7200..12000]), loudness(&out[48000..]));
        assert!(early > 0.001 && late < early * 0.05, "{early} {late}");
        s.seed = 9;
        assert_ne!(out, s.render().unwrap());
    }

    #[test]
    fn loud_layers_do_not_clip_and_bad_input_is_rejected() {
        let mut loud = sound(Layer {
            volume: 5.0,
            ..Layer::default()
        });
        loud.layers = vec![loud.layers[0]; 8];
        let out = loud.render().unwrap();
        let peak = out.iter().flatten().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((0.97..0.981).contains(&peak), "{peak}");
        assert!(Sound::default().render().is_err());
        for (start, duration, frequency) in [
            (0.0, f32::NAN, 100.0),
            (0.0, 1e9, 100.0),
            (0.0, 1.0, 0.0),
            (299.0, 200.0, 100.0),
        ] {
            let bad = Layer {
                start,
                duration,
                frequency: (frequency, 100.0),
                ..Layer::default()
            };
            assert!(sound(bad).render().is_err());
        }
    }

    #[test]
    fn wav_file() {
        let bytes = wav(&[[1.0, -1.0], [0.0, 2.0]]);
        assert_eq!(bytes.len(), 52);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes[4..8], 44u32.to_le_bytes());
        assert_eq!(bytes[24..28], 48000u32.to_le_bytes());
        assert_eq!(bytes[40..44], 8u32.to_le_bytes());
        assert_eq!(bytes[44..48], [0xff, 0x7f, 0x01, 0x80]);

        let path =
            std::env::temp_dir().join(format!("panggung sound é {}.wav", std::process::id()));
        let short = Layer {
            duration: 0.01,
            ..Layer::default()
        };
        sound(short).save(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 44 + 480 * 4);
        std::fs::remove_file(&path).unwrap();
        assert!(Sound::default().save(&path).is_err());
        assert!(sound(short).save(Path::new("a.mp3")).is_err());
    }
}
