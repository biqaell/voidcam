use crate::Quality;
use crate::audio::{self, Clip, RATE};
use crate::encoder::{self, Format};
use crate::ffmpeg::{CANCELLED, Cancelled, Ffmpeg, Process, Temp, args};
use crate::mix::{Source, mix};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Duration;
use voidcam_core::{Error, Result, SoundCue};

/// The finished recording.
#[derive(Debug, Clone)]
pub struct Report {
    /// Usually the same as the destination; see `warnings` when the destination is locked by
    /// another program.
    pub path: PathBuf,
    pub encoder: String,
    pub frames: u64,
    /// Seconds.
    pub duration: f64,
    pub bytes: u64,
    /// For example, sounds that were skipped because their file is missing or corrupt.
    pub warnings: Vec<String>,
}

pub struct Recorder {
    // The order matters: the process is stopped first, only then can its temporary file be removed
    // on Windows.
    process: Option<Process>,
    video: Temp,
    ffmpeg: Ffmpeg,
    encoder: &'static str,
    format: Format,
    out: PathBuf,
    frames: u64,
    cancelled: Cancelled,
    /// Notes from the start, for example a GPU encoder that failed.
    warnings: Vec<String>,
}

impl Recorder {
    /// Finds ffmpeg and a working encoder, and is then ready to receive frames. The destination
    /// folder is created if needed. `cancelled` is asked during recording and finishing; once it is
    /// true, ffmpeg is stopped and the destination file is not touched.
    pub fn new(
        out: &Path,
        size: (u32, u32),
        fps: u32,
        quality: Quality,
        cancelled: Cancelled,
    ) -> Result<Self> {
        let format = Format { size, fps, quality };
        let out = check(out, format)?;
        let ffmpeg = Ffmpeg::find()?;
        let (encoder, note) = encoder::choose(&ffmpeg, format, cancelled)?;
        let folder = folder(&out);
        std::fs::create_dir_all(folder).map_err(|e| {
            Error::new(format!(
                "The folder {} could not be created: {e}",
                folder.display()
            ))
        })?;
        let video = Temp::new(folder, "mp4");
        let mut all = encoder::encode_args(encoder, format);
        all.extend(args(["-movflags", "+faststart", "-f", "mp4"]));
        all.push(video.0.clone().into());
        let process = Process::spawn(&mut ffmpeg.command(&all), cancelled)
            .map_err(|e| Error::new(format!("ffmpeg could not be run: {e}")))?;
        process.guard();
        Ok(Self {
            process: Some(process),
            video,
            ffmpeg,
            encoder,
            format,
            out,
            frames: 0,
            cancelled,
            warnings: note.into_iter().collect(),
        })
    }

    /// The encoder in use, for example `h264_qsv`.
    pub fn encoder(&self) -> &str {
        self.encoder
    }

    /// Send one frame: a Y plane followed by interleaved UV, tightly packed without row padding
    /// (width x height x 1.5 bytes), BT.709 limited. Waits when the encoder has not had time to
    /// read.
    pub fn frame(&mut self, nv12: &[u8]) -> Result<()> {
        let expected = self.format.frame_bytes();
        if nv12.len() != expected {
            return Err(Error::new(format!(
                "The NV12 frame holds {} bytes, expected {expected} for {}x{}",
                nv12.len(),
                self.format.size.0,
                self.format.size.1
            )));
        }
        let Some(process) = &mut self.process else {
            return Err(stopped());
        };
        if let Err(e) = process.write(nv12) {
            // A broken pipe means ffmpeg has already stopped; the real cause is usually in stderr.
            let reason = match self.stop() {
                Err(log) => format!("{e}\n{log}"),
                Ok(()) => e,
            };
            return Err(self.failure(&reason));
        }
        self.frames += 1;
        Ok(())
    }

    /// Finish the video, mix the sound, then move it to the destination. An existing file there is
    /// replaced only when the picture is whole. A failed sound mix becomes a warning: the picture
    /// is not thrown away.
    pub fn finish(mut self, sounds: &[SoundCue]) -> Result<Report> {
        if self.process.is_none() {
            return Err(stopped());
        }
        if self.frames == 0 {
            return Err(Error::new("No frames were recorded, so no video was made"));
        }
        if let Err(reason) = self.stop() {
            return Err(self.failure(&reason));
        }
        let duration = self.frames as f64 / f64::from(self.format.fps);
        let mut warnings = std::mem::take(&mut self.warnings);
        let clips = clips(sounds, duration, &mut warnings);
        let mixed = self.mix(&clips, &mut warnings);
        if (self.cancelled)() {
            return Err(Error::new(CANCELLED));
        }
        let done = match mixed {
            Ok(mixed) => mixed.unwrap_or(self.video),
            Err(reason) => {
                warnings.push(format!(
                    "The sound could not be mixed, so the video is saved without sound: {reason}"
                ));
                self.video
            }
        };
        let path = match publish(&done.0, &self.out, &mut warnings) {
            Ok(path) => path,
            Err(e) => {
                return Err(Error::new(format!(
                    "{e}. The result is still at {}",
                    done.keep().display()
                )));
            }
        };
        Ok(Report {
            bytes: std::fs::metadata(&path).map_or(0, |m| m.len()),
            path,
            encoder: self.encoder.into(),
            frames: self.frames,
            duration,
            warnings,
        })
    }

    fn stop(&mut self) -> Result<(), String> {
        // `faststart` moves large files around again; the limit allows for slow disks.
        let bytes = std::fs::metadata(&self.video.0).map_or(0, |m| m.len());
        let limit = Duration::from_secs(120 + bytes / 5_000_000);
        self.process
            .take()
            .map_or(Ok(()), |p| p.finish(Some(limit)))
    }

    fn failure(&self, reason: &str) -> Error {
        if (self.cancelled)() {
            return Error::new(CANCELLED);
        }
        encoder::forget();
        Error::new(format!(
            "ffmpeg ({}) failed at frame {}: {reason}\nThe encoder choice will be checked again on the next recording",
            self.encoder, self.frames
        ))
    }

    /// `None` = there is no sound. Corrupt sound files are skipped with a warning.
    fn mix(&self, clips: &[Clip], warnings: &mut Vec<String>) -> Result<Option<Temp>, String> {
        let mut paths: BTreeMap<&Path, f64> = BTreeMap::new();
        for clip in clips {
            let reach = paths.entry(&clip.path).or_default();
            *reach = reach.max(clip.reach());
        }
        let temp = |extension| Temp::new(folder(&self.out), extension);
        // The order matters: files are closed (`sources`) before they are removed (`decoded`).
        let mut decoded = vec![];
        let mut sources = HashMap::new();
        for (path, seconds) in paths {
            let pcm = temp("pcm");
            let mut all = audio::decode_args(path, seconds);
            all.push(pcm.0.clone().into());
            let source = self.ffmpeg.run(&all, self.cancelled).and_then(|()| {
                File::open(&pcm.0)
                    .and_then(Source::new)
                    .map_err(|e| e.to_string())
            });
            match source {
                Ok(source) => {
                    sources.insert(path.to_path_buf(), source);
                    decoded.push(pcm);
                }
                Err(_) if (self.cancelled)() => return Err(CANCELLED.into()),
                Err(e) => warnings.push(format!(
                    "Sound {} skipped: it could not be read. {e}",
                    path.display()
                )),
            }
        }
        if sources.is_empty() {
            return Ok(None);
        }
        let samples = (self.frames * u64::from(RATE)).div_ceil(u64::from(self.format.fps));
        let mixed = temp("pcm");
        {
            let file = File::create(&mixed.0).map_err(|e| e.to_string())?;
            let mut file = BufWriter::new(file);
            mix(clips, &mut sources, samples, &mut file, self.cancelled)?;
        }
        drop(sources);
        // The decoded result can be large; it is removed first so there is enough disk space for
        // the final video.
        drop(decoded);
        let target = temp("mp4");
        let mut all = audio::join_args(&self.video.0, &mixed.0);
        all.push(target.0.clone().into());
        self.ffmpeg.run(&all, self.cancelled)?;
        Ok(Some(target))
    }
}

fn stopped() -> Error {
    Error::new("The recording already stopped because of an earlier error")
}

fn check(out: &Path, format: Format) -> Result<PathBuf> {
    let Format { size, fps, .. } = format;
    let bad = |n: u32| n == 0 || !n.is_multiple_of(2) || n > 16384;
    if bad(size.0) || bad(size.1) {
        return Err(Error::new(format!(
            "The video size must be even, 2 to 16384 pixels per side, not {}x{}",
            size.0, size.1
        )));
    }
    if !(1..=1000).contains(&fps) {
        return Err(Error::new(format!("FPS must be 1 to 1000, not {fps}")));
    }
    if !out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return Err(Error::new(format!(
            "The video file name must end in .mp4, not {}",
            out.display()
        )));
    }
    // ffmpeg cannot read an absolute path as an option (-x.mp4) or a protocol (http:).
    let path = std::path::absolute(out)
        .map_err(|e| Error::new(format!("Invalid path {}: {e}", out.display())))?;
    if path.is_dir() {
        return Err(Error::new(format!("{} is a folder", path.display())));
    }
    Ok(path)
}

fn folder(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

fn clips(sounds: &[SoundCue], duration: f64, warnings: &mut Vec<String>) -> Vec<Clip> {
    let mut out = vec![];
    for cue in sounds {
        match audio::clip(cue, duration) {
            Ok(clip) => out.extend(clip),
            Err(warning) if warnings.contains(&warning) => {}
            Err(warning) => warnings.push(warning),
        }
    }
    out
}

/// If the destination is open in a video player, the recording is saved under another name rather
/// than lost.
fn publish(from: &Path, out: &Path, warnings: &mut Vec<String>) -> Result<PathBuf> {
    let Err(first) = std::fs::rename(from, out) else {
        return Ok(out.into());
    };
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    for i in 2..100 {
        let other = out.with_file_name(format!("{stem}-{i}.mp4"));
        if !other.exists() && std::fs::rename(from, &other).is_ok() {
            warnings.push(format!(
                "{} could not be replaced ({first}), so the video is saved as {}",
                out.display(),
                other.display()
            ));
            return Ok(other);
        }
    }
    Err(Error::new(format!(
        "The video could not be saved to {}: {first}",
        out.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMAT: Format = Format {
        size: (1280, 720),
        fps: 30,
        quality: Quality::High,
    };

    #[test]
    fn rejects_bad_requests() {
        let ok = check(Path::new("-final result é.MP4"), FORMAT).unwrap();
        assert!(ok.is_absolute() && ok.ends_with("-final result é.MP4"));
        assert!(check(Path::new("a.avi"), FORMAT).is_err());
        assert!(check(Path::new("a.mp4"), Format { fps: 0, ..FORMAT }).is_err());
        for size in [(0, 720), (1281, 720), (1280, 721), (20000, 720)] {
            assert!(check(Path::new("a.mp4"), Format { size, ..FORMAT }).is_err());
        }
    }

    #[test]
    fn same_warning_once() {
        let cue = SoundCue {
            path: "missing.wav".into(),
            start: 0.0,
            stop: None,
            offset: 0.0,
            volume: 1.0,
            pan: 0.0,
            speed: 1.0,
            looped: false,
        };
        let mut warnings = vec![];
        assert!(clips(&[cue.clone(), cue], 1.0, &mut warnings).is_empty());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn publish_replaces_or_renames() {
        let root = std::env::temp_dir().join(format!("voidcam publish {}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (from, out) = (root.join("new"), root.join("v.mp4"));
        let mut warnings = vec![];
        std::fs::write(&from, "new").unwrap();
        std::fs::write(&out, "old").unwrap();
        assert_eq!(publish(&from, &out, &mut warnings).unwrap(), out);
        assert_eq!(std::fs::read(&out).unwrap(), b"new");
        assert!(warnings.is_empty());

        // A folder at the destination makes rename fail on every platform.
        std::fs::remove_file(&out).unwrap();
        std::fs::create_dir_all(out.join("content")).unwrap();
        std::fs::write(&from, "new").unwrap();
        let other = publish(&from, &out, &mut warnings).unwrap();
        assert_eq!(other, root.join("v-2.mp4"));
        assert_eq!(warnings.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
