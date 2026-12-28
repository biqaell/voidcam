//! Video recording and still images. The only part of `cli` that uses the GPU.

use crate::cancel;
use crate::scene::{Player, Settings, UNKNOWN_LIMIT};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use voidcam_core::{Error, FrameScene, Result, SoundCue};
use voidcam_render::{Pixels, Renderer, Samples};
use voidcam_video::{Quality, Recorder, Report};

/// Finished frames that may wait for the encoder. More would only add memory, not speed.
const QUEUE: usize = 3;

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub msaa: u32,
    pub blur: u32,
}

impl Look {
    fn samples(self) -> Samples {
        Samples { msaa: self.msaa }
    }
}

pub struct Request {
    pub scene: PathBuf,
    pub out: PathBuf,
    pub settings: Settings,
    pub from: f64,
    pub to: Option<f64>,
    pub look: Look,
    pub quality: Quality,
}

pub const RECORDING: &str = "recording";

pub struct Progress<'a> {
    /// What is being done: [`RECORDING`], or a stage before or after it.
    pub stage: &'static str,
    /// Scene frames that have been run, including those skipped before `--from`.
    pub frame: u64,
    /// Progress of this stage in frames.
    pub done: u64,
    /// Empty when the scene ends through `Stage:Finish()`.
    pub total: Option<u64>,
    /// Since this stage started.
    pub elapsed: Duration,
    pub fps: u32,
    pub gpu: &'a str,
    pub encoder: &'a str,
}

impl Progress<'_> {
    /// Multiple of playback speed: 1 = as fast as the video itself.
    pub fn speed(&self) -> f64 {
        self.done as f64 / f64::from(self.fps) / self.elapsed.as_secs_f64().max(1e-6)
    }
}

pub struct Recorded {
    pub report: Report,
    pub gpu: String,
    pub elapsed: Duration,
    pub player: Player,
}

pub fn record(request: &Request, mut progress: impl FnMut(&Progress)) -> Result<Recorded> {
    let Request { settings, look, .. } = *request;
    let (first, last) = range(request.from, request.to, settings.fps)?;
    let started = Instant::now();
    let mut now = Progress {
        stage: "loading the scene",
        frame: 0,
        done: 0,
        total: None,
        elapsed: Duration::ZERO,
        fps: settings.fps,
        gpu: "",
        encoder: "",
    };
    progress(&now);
    let mut player = open(&request.scene, settings)?;
    if player.duration().is_none() && last.is_none() {
        player.log.warn(format!(
            "Stage.Duration is not set, so the recording runs until Stage:Finish(), at most {UNKNOWN_LIMIT} seconds. Set Stage.Duration or use --to"
        ));
    }
    let mut renderer = Renderer::new(settings.size.0, settings.size.1, look.samples())?;
    let gpu = renderer.adapter();
    let mut recorder = Recorder::new(
        &request.out,
        settings.size,
        settings.fps,
        request.quality,
        cancel::asked,
    )?;
    let encoder = recorder.encoder().to_string();
    (now.gpu, now.encoder) = (&gpu, &encoder);

    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(QUEUE);
    let (give_back, spare) = mpsc::channel::<Vec<u8>>();
    let recorder = std::thread::scope(|scope| {
        let writer = scope.spawn(move || -> Result<Recorder> {
            for frame in rx {
                recorder.frame(&frame)?;
                let _ = give_back.send(frame);
            }
            Ok(recorder)
        });
        let send = |pixels: &[u8]| {
            let mut frame = spare.try_recv().unwrap_or_default();
            frame.clear();
            frame.extend_from_slice(pixels);
            // The receiver only disappears when the encoder fails; its message is taken from
            // `join`.
            tx.send(frame)
                .map_err(|_| Error::new("The encoder stopped"))
        };
        let mut produce = || -> Result<()> {
            let mut frame = 0;
            let mut began = Instant::now();
            loop {
                let end = end_frame(first, last, player.duration(), settings.fps);
                if frame >= end {
                    break;
                }
                let shown = frame >= first;
                if frame == first {
                    began = Instant::now();
                }
                let blur = player.motion_blur().unwrap_or(look.blur);
                let more = player.advance_frame(frame, blur, |p, weight| {
                    if shown {
                        draw(p, &mut renderer, weight)?;
                    }
                    Ok(())
                })?;
                if !more {
                    break;
                }
                frame += 1;
                (now.frame, now.elapsed) = (frame, began.elapsed());
                if !shown {
                    now.stage = "running the scene up to --from";
                    (now.done, now.total) = (frame, Some(first));
                    progress(&now);
                    continue;
                }
                if let Some(pixels) = renderer.finish_queued(Pixels::Nv12)? {
                    send(pixels)?;
                }
                now.stage = RECORDING;
                now.done = frame - first;
                now.total = (last.is_some() || player.duration().is_some())
                    .then(|| end.saturating_sub(first));
                progress(&now);
            }
            if frame <= first {
                return Err(Error::new(format!(
                    "Nothing was recorded: the scene finished at second {:.2}, but the recording starts at second {:.2}",
                    seconds(frame, settings.fps),
                    request.from
                )));
            }
            while let Some(pixels) = renderer.flush(Pixels::Nv12)? {
                send(pixels)?;
            }
            Ok(())
        };
        let produced = produce();
        drop(tx);
        let written = writer
            .join()
            .map_err(|_| Error::new("The video writer stopped unexpectedly"))?;
        // Cancelling stops ffmpeg too, so errors from either are only a consequence.
        cancel::check()?;
        let recorder = written?;
        produced?;
        Ok::<_, Error>(recorder)
    })?;
    for warning in renderer.warnings() {
        player.log.warn(warning);
    }
    let sounds = shifted(&player.shared.borrow().sounds, seconds(first, settings.fps));
    now.stage = "finishing video and sound";
    let began = Instant::now();
    // On another thread so that progress is still reported; `Recorder` checks for cancellation
    // itself.
    let report = std::thread::scope(|scope| {
        let work = scope.spawn(|| recorder.finish(&sounds));
        while !work.is_finished() {
            now.elapsed = began.elapsed();
            progress(&now);
            std::thread::sleep(Duration::from_millis(20));
        }
        work.join()
            .map_err(|_| Error::new("Finishing the video stopped unexpectedly"))?
    })?;
    for warning in &report.warnings {
        player.log.warn(warning.clone());
    }
    Ok(Recorded {
        report,
        gpu,
        elapsed: started.elapsed(),
        player,
    })
}

/// The name of the GPU that will be used.
pub fn gpu() -> Result<String> {
    let look = Look { msaa: 1, blur: 1 };
    Ok(Renderer::new(64, 64, look.samples())?.adapter())
}

pub struct Shot {
    pub time: f64,
    pub png: Vec<u8>,
}

/// Still images at the requested seconds, sorted by time.
pub fn shots(
    scene: &Path,
    times: &[f64],
    settings: Settings,
    look: Look,
    mut progress: impl FnMut(u64, u64),
) -> Result<(Vec<Shot>, Player)> {
    if let Some(bad) = times.iter().find(|t| !(t.is_finite() && **t >= 0.0)) {
        return Err(Error::new(format!(
            "Invalid time {bad}; use seconds starting from 0"
        )));
    }
    let mut frames: Vec<u64> = times.iter().map(|t| to_frame(*t, settings.fps)).collect();
    frames.sort_unstable();
    frames.dedup();
    let mut player = open(scene, settings)?;
    let mut renderer = Renderer::new(settings.size.0, settings.size.1, look.samples())?;
    let mut out: Vec<Shot> = vec![];
    let mut next = 0;
    let end = frames.last().map_or(0, |f| f + 1);
    progress(0, end);
    for wanted in frames {
        let mut ended = false;
        while next <= wanted {
            let shown = next == wanted;
            let blur = player.motion_blur().unwrap_or(look.blur);
            let more = player.advance_frame(next, blur, |p, weight| {
                if shown {
                    draw(p, &mut renderer, weight)?;
                }
                Ok(())
            })?;
            if !more {
                ended = true;
                break;
            }
            next += 1;
            progress(next, end);
        }
        if ended {
            let last = seconds(next.saturating_sub(1), settings.fps);
            player.log.warn(format!(
                "The scene had already finished before second {:.2}; the image shows the last state, at about second {last:.2}",
                seconds(wanted, settings.fps)
            ));
            draw(&mut player, &mut renderer, 1.0)?;
            out.push(finish(&mut renderer, last, settings.size)?);
            break;
        }
        out.push(finish(
            &mut renderer,
            seconds(wanted, settings.fps),
            settings.size,
        )?);
    }
    for warning in renderer.warnings() {
        player.log.warn(warning);
    }
    Ok((out, player))
}

fn finish(renderer: &mut Renderer, time: f64, size: (u32, u32)) -> Result<Shot> {
    let pixels = renderer.finish(Pixels::Rgba)?;
    let mut png = vec![];
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        pixels,
        size.0,
        size.1,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| Error::new(format!("The image could not be encoded: {e}")))?;
    Ok(Shot { time, png })
}

/// If the script does not run cleanly the result is certain to be wrong; better to stop before
/// using the GPU.
fn open(scene: &Path, settings: Settings) -> Result<Player> {
    let player = Player::open(scene, settings)?;
    if player.log.errors.is_empty() {
        return Ok(player);
    }
    let list: Vec<_> = player
        .log
        .errors
        .iter()
        .map(|e| e.message.as_str())
        .collect();
    Err(Error::new(format!(
        "The script failed:\n{}",
        list.join("\n")
    )))
}

fn draw(player: &mut Player, renderer: &mut Renderer, weight: f32) -> Result<()> {
    let scene: FrameScene = player.scene();
    renderer.draw(&scene, &player.shared.borrow().assets, weight)
}

pub fn to_frame(seconds: f64, fps: u32) -> u64 {
    (seconds * f64::from(fps)).round() as u64
}

pub fn seconds(frame: u64, fps: u32) -> f64 {
    frame as f64 / f64::from(fps)
}

fn range(from: f64, to: Option<f64>, fps: u32) -> Result<(u64, Option<u64>)> {
    let bad = |t: f64| !(t.is_finite() && t >= 0.0);
    if bad(from) || to.is_some_and(bad) {
        return Err(Error::new(
            "--from and --to must be seconds starting from 0",
        ));
    }
    let (first, last) = (to_frame(from, fps), to.map(|t| to_frame(t, fps)));
    if last.is_some_and(|l| l <= first) {
        return Err(Error::new("--to must be greater than --from"));
    }
    Ok((first, last))
}

/// Without `--to` and `Stage.Duration`, the limit counts from the start of the recording, not from
/// second 0.
fn end_frame(first: u64, last: Option<u64>, duration: Option<f64>, fps: u32) -> u64 {
    let unknown = first + to_frame(UNKNOWN_LIMIT, fps);
    last.unwrap_or_else(|| duration.map_or(unknown, |d| to_frame(d, fps)))
}

/// Sound times count from the start of the scene, while the video may start in the middle.
fn shifted(sounds: &[SoundCue], by: f64) -> Vec<SoundCue> {
    sounds
        .iter()
        .map(|s| SoundCue {
            start: s.start - by,
            stop: s.stop.map(|t| t - by),
            ..s.clone()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_sound_shift() {
        assert_eq!(range(0.0, None, 30).unwrap(), (0, None));
        assert_eq!(range(1.0, Some(2.5), 30).unwrap(), (30, Some(75)));
        for (from, to) in [(-1.0, None), (2.0, Some(2.0)), (0.0, Some(f64::NAN))] {
            assert!(range(from, to, 30).is_err());
        }
        assert_eq!(end_frame(2100, None, None, 30), 2100 + 1800);
        assert_eq!(end_frame(2100, None, Some(80.0), 30), 2400);
        assert_eq!(end_frame(2100, Some(2130), Some(80.0), 30), 2130);
        let cue = SoundCue {
            path: "a.wav".into(),
            start: 1.0,
            stop: Some(4.0),
            offset: 0.0,
            volume: 1.0,
            speed: 1.0,
            looped: false,
        };
        let moved = &shifted(&[cue], 2.0)[0];
        assert_eq!((moved.start, moved.stop), (-1.0, Some(2.0)));
    }
}
