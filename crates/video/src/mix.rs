//! Adds up all the sound pieces into one stereo PCM as long as the video.
//!
//! Done in blocks, so memory use is constant whatever the length of the video, and the cost follows
//! the duration of audible sound rather than the number of pieces: a tweened volume produces
//! thousands of short pieces.
use crate::audio::{Clip, RATE};
use crate::ffmpeg::{CANCELLED, Cancelled};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

/// Samples per block (10 seconds).
const BLOCK: u64 = RATE as u64 * 10;
/// Half the width of the resampling filter, in samples at the original rate.
const HALF: usize = 12;
/// Filter table density per sample.
const STEPS: usize = 256;
/// The bytes of one frame: two f32 channels.
const FRAME: u64 = 8;

/// Decoded stereo f32 PCM.
pub struct Source<R> {
    data: R,
    frames: u64,
}

impl<R: Read + Seek> Source<R> {
    pub fn new(mut data: R) -> std::io::Result<Self> {
        let frames = data.seek(SeekFrom::End(0))? / FRAME;
        Ok(Self { data, frames })
    }

    /// `count` frames starting at `from`; silent outside the file, or wrapping around when
    /// `looped`.
    fn read(&mut self, mut from: i64, count: usize, looped: bool) -> std::io::Result<Vec<f32>> {
        let mut out = Vec::with_capacity(count * 2);
        let total = self.frames as i64;
        while out.len() < count * 2 {
            let left = (count - out.len() / 2) as i64;
            let at = if looped && total > 0 {
                from.rem_euclid(total)
            } else {
                from
            };
            let silent = if at < 0 {
                left.min(at.saturating_neg())
            } else if at >= total {
                left
            } else {
                0
            };
            let step = if silent > 0 {
                out.resize(out.len() + silent as usize * 2, 0.0);
                silent
            } else {
                let step = left.min(total - at);
                let mut bytes = vec![0; step as usize * FRAME as usize];
                self.data.seek(SeekFrom::Start(at as u64 * FRAME))?;
                self.data.read_exact(&mut bytes)?;
                out.extend(
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_le_bytes(*b)),
                );
                step
            };
            from = from.saturating_add(step);
        }
        Ok(out)
    }
}

/// A Blackman-windowed sinc; one half is enough because it is symmetric.
fn kernel() -> Vec<f32> {
    (0..=HALF * STEPS + 1)
        .map(|i| {
            let x = i as f64 / STEPS as f64;
            let w = (x / HALF as f64).min(1.0) * std::f64::consts::PI;
            let window = 0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
            let p = x * std::f64::consts::PI;
            let sinc = if p < 1e-9 { 1.0 } else { p.sin() / p };
            (sinc * window) as f32
        })
        .collect()
}

/// Add the part of the clip that falls in this block. `out` starts at sample `first`.
fn add<R: Read + Seek>(
    clip: &Clip,
    source: &mut Source<R>,
    kernel: &[f32],
    first: u64,
    out: &mut [f32],
) -> std::io::Result<()> {
    let rate = f64::from(RATE);
    let begin = clip.samples.start.max(first);
    let mut end = clip.samples.end.min(first + out.len() as u64 / 2);
    // The position in the file is computed from the clip's original time, so connected pieces do
    // not drift.
    let place = |n: u64| (clip.from + (n as f64 / rate - clip.start) * clip.speed) * rate;
    if !clip.looped {
        let left = (source.frames as f64 - place(begin)) / clip.speed;
        end = end.min(begin + (left.max(0.0) as u64).saturating_add(HALF as u64));
    }
    if begin >= end {
        return Ok(());
    }
    let count = (end - begin) as usize;
    let out = &mut out[(begin - first) as usize * 2..][..count * 2];
    // Keep the original stereo image at centre. Balance without crossfeeding.
    let gains = [
        clip.volume * (1.0 - clip.pan.max(0.0)).sqrt(),
        clip.volume * (1.0 + clip.pan.min(0.0)).sqrt(),
    ];
    if clip.speed == 1.0 {
        let data = source.read(place(begin).round() as i64, count, clip.looped)?;
        for (i, (o, v)) in out.iter_mut().zip(data).enumerate() {
            *o += v * gains[i % 2];
        }
        return Ok(());
    }
    // When sped up, the filter widens so that tones above the hearing limit do not fold back down.
    let shrink = 1.0 / clip.speed.max(1.0);
    let half = (HALF as f64 / shrink).ceil() as i64;
    let low = place(begin).floor() as i64 - half;
    let high = place(end - 1).floor() as i64 + half + 1;
    let data = source.read(low, (high - low + 1) as usize, clip.looped)?;
    for (i, o) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let at = place(begin + i as u64) - low as f64;
        let middle = at.floor() as i64;
        let (mut sum, mut total) = ([0.0f32; 2], 0.0f32);
        for k in middle - half + 1..=middle + half {
            let x = (at - k as f64).abs() * shrink * STEPS as f64;
            let slot = x as usize;
            let (Some(a), Some(b)) = (kernel.get(slot), kernel.get(slot + 1)) else {
                continue;
            };
            let w = a + (b - a) * (x - slot as f64) as f32;
            let k = k as usize * 2;
            sum[0] += data[k] * w;
            sum[1] += data[k + 1] * w;
            total += w;
        }
        o[0] += sum[0] / total * gains[0];
        o[1] += sum[1] / total * gains[1];
    }
    Ok(())
}

/// Write exactly `samples` frames. Clips whose file is not in `sources` are skipped.
pub fn mix<R: Read + Seek>(
    clips: &[Clip],
    sources: &mut HashMap<PathBuf, Source<R>>,
    samples: u64,
    out: &mut impl Write,
    cancelled: Cancelled,
) -> Result<(), String> {
    let kernel = kernel();
    let mut first = 0;
    while first < samples {
        if cancelled() {
            return Err(CANCELLED.into());
        }
        let count = BLOCK.min(samples - first);
        let mut block = vec![0.0f32; count as usize * 2];
        for clip in clips {
            if clip.samples.start < first + count
                && clip.samples.end > first
                && let Some(source) = sources.get_mut(&clip.path)
            {
                add(clip, source, &kernel, first, &mut block).map_err(|e| e.to_string())?;
            }
        }
        let bytes: Vec<u8> = block.iter().flat_map(|v| v.to_le_bytes()).collect();
        out.write_all(&bytes).map_err(|e| e.to_string())?;
        first += count;
    }
    out.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Left channel = `wave(second)`, right = its negation.
    fn sources(seconds: f64, wave: fn(f64) -> f64) -> HashMap<PathBuf, Source<Cursor<Vec<u8>>>> {
        let count = (seconds * f64::from(RATE)) as usize;
        let bytes = (0..count)
            .flat_map(|i| {
                let v = wave(i as f64 / f64::from(RATE)) as f32;
                [v, -v]
            })
            .flat_map(f32::to_le_bytes)
            .collect();
        HashMap::from([("a".into(), Source::new(Cursor::new(bytes)).unwrap())])
    }

    fn clip(start: f64, stop: f64, from: f64) -> Clip {
        let sample = |t: f64| (t * f64::from(RATE)).round() as u64;
        Clip {
            path: "a".into(),
            looped: false,
            from,
            start,
            samples: sample(start)..sample(stop),
            volume: 1.0,
            pan: 0.0,
            speed: 1.0,
        }
    }

    fn run(clips: &[Clip], seconds: f64, wave: fn(f64) -> f64, samples: u64) -> Vec<[f32; 2]> {
        let mut out = vec![];
        mix(
            clips,
            &mut sources(seconds, wave),
            samples,
            &mut out,
            || false,
        )
        .unwrap();
        let all: Vec<f32> = out
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        assert_eq!(all.len() as u64, samples * 2);
        all.as_chunks::<2>().0.to_vec()
    }

    fn tone(t: f64) -> f64 {
        (t * 440.0 * std::f64::consts::TAU).sin()
    }

    #[test]
    fn places_sums_and_ends() {
        let mut quiet = clip(0.5, 2.0, 0.25);
        quiet.volume = 0.5;
        let out = run(&[clip(0.0, 2.0, 0.0), quiet], 1.0, |t| t, 96_000);
        let at = |t: f64| out[(t * 48_000.0) as usize];
        assert!((at(0.25)[0] - 0.25).abs() < 1e-3 && (at(0.25)[1] + 0.25).abs() < 1e-3);
        // 0.75 from the first clip, and half of 0.5 from the second clip.
        assert!((at(0.75)[0] - 1.0).abs() < 1e-3);
        assert!((at(1.1)[0] - 0.425).abs() < 1e-3);
        assert_eq!(at(1.5), [0.0; 2]);
    }

    #[test]
    fn loops_cross_blocks() {
        let mut c = clip(0.0, 21.0, 0.5);
        c.looped = true;
        let out = run(&[c], 1.0, |t| t, 21 * 48_000);
        for t in [0.1, 0.7, 9.99, 10.01, 20.2] {
            let want = (t + 0.5f64).fract() as f32;
            let got = out[(t * 48_000.0) as usize][0];
            assert!((got - want).abs() < 1e-3, "{t}: {got} {want}");
        }
    }

    #[test]
    fn speed_changes_pitch_without_folding() {
        for speed in [0.5, 1.5, 2.0] {
            let mut c = clip(0.0, 0.5, 0.0);
            c.speed = speed;
            let out = run(&[c], 2.0, tone, 24_000);
            for (i, got) in out.iter().enumerate().take(20_000).skip(2_000) {
                let want = tone(i as f64 / 48_000.0 * speed) as f32;
                assert!((got[0] - want).abs() < 2e-3, "{speed} {i}");
            }
        }
        // 20 kHz sped up twice cannot be reproduced, so it must vanish.
        let mut c = clip(0.0, 0.5, 0.0);
        c.speed = 2.0;
        let high = |t: f64| (t * 20_000.0 * std::f64::consts::TAU).sin();
        let out = run(&[c], 2.0, high, 24_000);
        assert!(out[2_000..20_000].iter().all(|v| v[0].abs() < 0.02));
    }

    /// A tweened volume splits the sound every frame; the joins must not be audible.
    #[test]
    fn many_pieces_equal_one() {
        for speed in [1.0, 1.25] {
            let mut whole = clip(0.0, 3.0, 0.0);
            whole.speed = speed;
            let pieces: Vec<Clip> = (0..90)
                .map(|i| {
                    let (a, b) = (f64::from(i) / 30.0, f64::from(i + 1) / 30.0);
                    let mut c = clip(a, b, a * speed);
                    c.speed = speed;
                    c
                })
                .collect();
            let one = run(&[whole], 4.0, tone, 144_000);
            let many = run(&pieces, 4.0, tone, 144_000);
            for (a, b) in one.iter().zip(&many) {
                assert!((a[0] - b[0]).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn empty_sources_and_cancel() {
        let mut c = clip(0.0, 1.0, 5.0);
        c.looped = true;
        assert!(
            run(&[c.clone()], 0.0, tone, 100)
                .iter()
                .all(|v| *v == [0.0; 2])
        );
        let stopped = mix(&[c], &mut sources(1.0, tone), 100, &mut vec![], || true);
        assert_eq!(stopped.unwrap_err(), CANCELLED);
    }
}
