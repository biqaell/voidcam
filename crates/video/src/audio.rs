//! Validates `SoundCue`s and builds the ffmpeg arguments for reading sound files and joining the
//! mix with the video. The mixing itself is in `mix.rs`.
use crate::ffmpeg::args;
use std::ffi::OsString;
use std::ops::Range;
use std::path::{Path, PathBuf};
use voidcam_core::SoundCue;

pub const RATE: u32 = 48000;
const QUIET: [&str; 6] = [
    "-hide_banner",
    "-loglevel",
    "error",
    "-nostats",
    "-nostdin",
    "-y",
];
/// The data format between ffmpeg and `mix.rs`.
const PCM: [&str; 6] = ["-f", "f32le", "-ar", "48000", "-ac", "2"];

/// A `SoundCue` that has been validated and trimmed to the length of the video.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub path: PathBuf,
    pub looped: bool,
    /// The second in the original file that is heard at second `start` of the video.
    pub from: f64,
    pub start: f64,
    /// The sample range in the video. Connected pieces share exactly the same boundary.
    pub samples: Range<u64>,
    pub volume: f32,
    pub pan: f32,
    /// Playback speed; changes tempo and pitch together, like PlaybackSpeed in Roblox.
    pub speed: f64,
}

impl Clip {
    /// The last second needed from the original file, with a little slack.
    pub fn reach(&self) -> f64 {
        let end = self.samples.end as f64 / f64::from(RATE);
        self.from + (end - self.start) * self.speed + 1.0
    }
}

/// `Ok(None)` = not audible in this video; `Err` = a warning for the user.
pub fn clip(cue: &SoundCue, duration: f64) -> Result<Option<Clip>, String> {
    let name = cue.path.display();
    let times = [cue.start, cue.offset, cue.stop.unwrap_or(0.0)];
    if times.iter().any(|n| !n.is_finite())
        || !cue.pan.is_finite()
        || !cue.volume.is_finite()
        || !cue.speed.is_finite()
    {
        return Err(format!(
            "Sound {name} skipped: its time, volume, or speed is not a number"
        ));
    }
    if cue.volume <= 0.0 || cue.speed <= 0.0 {
        return Ok(None);
    }
    let speed = f64::from(cue.speed.clamp(0.01, 100.0));
    let start = cue.start.max(0.0);
    let sample = |seconds: f64| (seconds * f64::from(RATE)).round() as u64;
    let samples = sample(start)..sample(cue.stop.unwrap_or(duration).clamp(0.0, duration));
    if samples.is_empty() {
        return Ok(None);
    }
    // A sound that started before the recording (record --from) is entered in the middle.
    let from = cue.offset.max(0.0) + (start - cue.start) * speed;
    let path = std::path::absolute(&cue.path).map_err(|e| format!("Sound {name} skipped: {e}"))?;
    if !path.is_file() {
        return Err(format!(
            "Sound {} skipped: the file does not exist",
            path.display()
        ));
    }
    Ok(Some(Clip {
        path,
        looped: cue.looped,
        from,
        start,
        samples,
        volume: cue.volume.min(10.0),
        pan: cue.pan.clamp(-1.0, 1.0),
        speed,
    }))
}

/// Arguments for opening the user's sound files. Only ordinary audio containers are accepted: a
/// playlist could point to other files or the internet.
pub fn sound_input(path: &Path) -> Vec<OsString> {
    let mut out = args([
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "wav,w64,mp3,ogg,flac,aac,aiff,caf,matroska,mov",
        "-i",
    ]);
    out.push(path.into());
    out
}

/// Convert one file to stereo f32 PCM, only as long as the part that is used.
pub fn decode_args(path: &Path, seconds: f64) -> Vec<OsString> {
    let mut out = args(QUIET);
    out.extend(sound_input(path));
    let limit = format!("{seconds:.3}");
    out.extend(args(["-map", "0:a:0", "-t", &limit]));
    out.extend(args(PCM));
    out
}

/// Copy the picture and add the mix, whose length already matches exactly; limited so it does not
/// clip.
pub fn join_args(video: &Path, mixed: &Path) -> Vec<OsString> {
    let mut out = args(QUIET);
    out.extend(["-i".into(), video.into()]);
    out.extend(args(PCM));
    out.extend(["-i".into(), mixed.into()]);
    out.extend(args([
        "-filter_complex",
        "[1:a:0]alimiter=limit=0.95:attack=5:release=60:level=0[out]",
    ]));
    let output = "-map 0:v:0 -map [out] -c:v copy -c:a aac -b:a 256k -movflags +faststart -f mp4";
    out.extend(args(output.split(' ')));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("voidcam {name} {}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn cue(&self, name: &str) -> SoundCue {
            let path = self.0.join(name);
            std::fs::write(&path, "x").unwrap();
            SoundCue {
                path,
                start: 1.0,
                stop: None,
                offset: 0.0,
                volume: 0.5,
                pan: 0.0,
                speed: 1.0,
                looped: false,
            }
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn one(cue: SoundCue) -> Clip {
        clip(&cue, 10.0).unwrap().unwrap()
    }

    fn value<'a>(list: &'a [OsString], flag: &str) -> &'a str {
        let at = list.iter().position(|a| a == flag).unwrap();
        list[at + 1].to_str().unwrap()
    }

    #[test]
    fn cutting() {
        let folder = Folder::new("trim");
        let base = || folder.cue("a.wav");
        let c = one(base());
        assert_eq!((c.from, c.speed, c.reach()), (0.0, 1.0, 10.0));
        assert_eq!(c.samples, 48_000..480_000);

        let c = one(SoundCue {
            stop: Some(3.0),
            offset: 2.0,
            speed: 2.0,
            ..base()
        });
        assert_eq!((c.from, c.speed, c.reach()), (2.0, 2.0, 7.0));

        // Started before the recording: entered in the middle of the sound.
        let c = one(SoundCue {
            start: -2.0,
            speed: 0.5,
            ..base()
        });
        assert_eq!((c.from, c.start, c.reach()), (1.0, 0.0, 7.0));

        for (start, stop, volume, speed) in [
            (10.0, None, 1.0, 1.0),
            (1.0, Some(1.0), 1.0, 1.0),
            (-3.0, Some(-1.0), 1.0, 1.0),
            (0.0, None, 0.0, 1.0),
            (0.0, None, 1.0, 0.0),
        ] {
            let silent = SoundCue {
                start,
                stop,
                volume,
                speed,
                ..base()
            };
            assert_eq!(clip(&silent, 10.0), Ok(None));
        }
        let missing = SoundCue {
            path: "http://example/a.mp3".into(),
            ..base()
        };
        assert!(clip(&missing, 10.0).unwrap_err().contains("does not exist"));
        let broken = SoundCue {
            start: f64::NAN,
            ..base()
        };
        assert!(clip(&broken, 10.0).is_err());
    }

    #[test]
    fn arguments() {
        let path = Path::new("/sound/graph, [odd]; 'é'.wav");
        let list = decode_args(path, 2.5);
        // The path is sent whole as a single argument, after the limit on file types.
        let at = list.iter().position(|a| *a == *path.as_os_str()).unwrap();
        assert_eq!(list[at - 1], "-i");
        assert!(value(&list, "-format_whitelist").contains("wav"));
        assert_eq!((value(&list, "-t"), value(&list, "-f")), ("2.500", "f32le"));

        let list = join_args(Path::new("/v.mp4"), Path::new("/m.pcm"));
        assert_eq!(list.iter().filter(|a| *a == "-i").count(), 2);
        assert_eq!(value(&list, "-c:v"), "copy");
        assert_eq!(value(&list, "-movflags"), "+faststart");
        assert_eq!(list.last().unwrap(), "mp4");
        assert_eq!(value(&list, "-ar"), RATE.to_string());
    }
}
