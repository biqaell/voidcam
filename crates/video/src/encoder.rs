//! Picks an H.264 encoder that really works on this computer, and its settings.
use crate::Quality;
use crate::ffmpeg::{CANCELLED, Cancelled, Ffmpeg, Process, Temp, args};
use panggung_core::{Error, Result};
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

/// The order of attempts: GPU first so the CPU stays free, libx264 as the fallback.
const ENCODERS: [&str; 7] = [
    "h264_nvenc",
    "h264_qsv",
    "h264_amf",
    "h264_videotoolbox",
    "h264_mf",
    "h264_vaapi",
    "libx264",
];
/// Scrambled frames only appear after a dozen or more frames.
const TRY_FRAMES: usize = 96;
const TRY_BYTES: usize = 256 << 20;
const TRY_LIMIT: Duration = Duration::from_secs(20);
/// A forced CPU choice is retried after this many seconds: GPUs often fail only temporarily.
const RETRY: u64 = 3600;
const CPU: &str = "libx264";

#[derive(Debug, Clone, Copy)]
pub struct Format {
    pub size: (u32, u32),
    pub fps: u32,
    pub quality: Quality,
}

impl Format {
    /// Tightly packed NV12 without row padding, the same as the output of `panggung-render`.
    pub fn frame_bytes(&self) -> usize {
        self.size.0 as usize * self.size.1 as usize * 3 / 2
    }
}

/// The arguments up to just before the output file. The trial and the recording use exactly the
/// same arguments.
pub fn encode_args(encoder: &str, format: Format) -> Vec<OsString> {
    let Format { size, fps, quality } = format;
    let pick = |draft: u32, high: u32, max: u32| {
        match quality {
            Quality::Draft => draft,
            Quality::High => high,
            Quality::Max => max,
        }
        .to_string()
    };
    let words = |line: &str| args(line.split(' '));
    let q = pick(27, 19, 14);
    let vaapi = encoder == "h264_vaapi";

    let mut out = words("-hide_banner -loglevel error -nostats -y");
    if vaapi {
        out.extend(words("-init_hw_device vaapi=gpu -filter_hw_device gpu"));
    }
    out.extend(words(&format!(
        "-f rawvideo -pixel_format nv12 -video_size {}x{} -framerate {fps} -i pipe:0",
        size.0, size.1
    )));
    // Without setparams, newer ffmpeg treats the input as "unknown" and then changes its colors.
    // Intel QSV is still reading a frame when ffmpeg has already refilled its buffer, which
    // scrambles the picture. `copy` gives each frame its own buffer.
    let upload = match encoder {
        "h264_vaapi" => ",hwupload",
        "h264_qsv" => ",copy",
        _ => "",
    };
    out.extend(words(&format!(
        "-vf setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709{upload} \
         -an -c:v {encoder}"
    )));
    out.extend(words(&match encoder {
        "h264_nvenc" => {
            format!("-preset p5 -tune hq -profile:v high -rc vbr -cq {q} -b:v 0 -spatial-aq 1")
        }
        "h264_qsv" => format!("-preset slow -profile:v high -global_quality {q}"),
        "h264_amf" => format!(
            "-usage transcoding -quality quality -profile:v high -rc cqp -qp_i {q} -qp_p {q}"
        ),
        "h264_videotoolbox" => format!("-profile:v high -q:v {}", pick(45, 65, 80)),
        "h264_mf" => format!(
            "-hw_encoding 1 -rate_control quality -quality {}",
            pick(50, 75, 90)
        ),
        "h264_vaapi" => format!("-profile:v high -rc_mode CQP -qp {q}"),
        _ => {
            let preset = match quality {
                Quality::Draft => "veryfast",
                Quality::High => "fast",
                Quality::Max => "slow",
            };
            format!("-preset {preset} -crf {}", pick(26, 18, 13))
        }
    }));
    out.extend(words(&format!(
        "-g {} -color_range tv -colorspace bt709 -color_primaries bt709 -color_trc bt709",
        fps.saturating_mul(2).min(600)
    )));
    out
}

/// (encoder, a note for the user when the GPU failed and the CPU is used).
pub fn choose(
    ffmpeg: &Ffmpeg,
    format: Format,
    cancelled: Cancelled,
) -> Result<(&'static str, Option<String>)> {
    let cache = cache_file(|name| std::env::var_os(name));
    let key = key(&ffmpeg.version, format);
    let old = cache
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let now = std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .map_or(0, |t| t.as_secs());
    if let Some(encoder) = cached(&old, &key, now) {
        return Ok((encoder, None));
    }
    let list = ffmpeg
        .output(&args(["-hide_banner", "-encoders"]))
        .map_err(|e| Error::new(format!("The ffmpeg encoder list could not be read: {e}")))?;
    let picked = pick(&list, |encoder| attempt(ffmpeg, encoder, format, cancelled));
    if cancelled() {
        return Err(Error::new(CANCELLED));
    }
    let (encoder, failures) = picked?;
    // The cache only speeds things up; failing to write it is not a problem.
    if let Some(path) = cache {
        let _ = path.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(path, remember(&old, &key, encoder, now));
    }
    let note = (encoder == CPU && !failures.is_empty()).then(|| {
        format!(
            "The GPU encoder failed, so the video is encoded on the CPU, which is slower:{failures}"
        )
    });
    Ok((encoder, note))
}

/// Called when a recording fails: the GPU or its driver may have changed.
pub fn forget() {
    if let Some(path) = cache_file(|name| std::env::var_os(name)) {
        let _ = std::fs::remove_file(path);
    }
}

fn pick(
    list: &str,
    mut attempt: impl FnMut(&'static str) -> Result<(), String>,
) -> Result<(&'static str, String)> {
    let available: Vec<_> = list
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    let mut failures = String::new();
    for encoder in ENCODERS.into_iter().filter(|e| available.contains(e)) {
        match attempt(encoder) {
            Ok(()) => return Ok((encoder, failures)),
            Err(e) => {
                let first = e.lines().next().unwrap_or_default();
                failures += &format!("\n- {encoder}: {first}");
            }
        }
    }
    if failures.is_empty() {
        failures = "\n- this ffmpeg was built without an H.264 encoder".into();
    }
    Err(Error::new(format!(
        "No H.264 encoder works for this size. Use a full ffmpeg build (with libx264).{failures}"
    )))
}

/// Encode numbered frames and read them back: an encoder that scrambles frames is rejected, because
/// its videos are broken without any error. A stuck driver is stopped after `TRY_LIMIT`.
fn attempt(
    ffmpeg: &Ffmpeg,
    encoder: &str,
    format: Format,
    cancelled: Cancelled,
) -> Result<(), String> {
    if cancelled() {
        return Err(CANCELLED.into());
    }
    let count = (TRY_BYTES / format.frame_bytes()).clamp(24, TRY_FRAMES);
    let video = Temp::new(&std::env::temp_dir(), "mp4");
    let mut all = encode_args(encoder, format);
    all.push(video.0.clone().into());
    let process =
        Process::spawn(&mut ffmpeg.command(&all), cancelled).map_err(|e| e.to_string())?;
    process
        .feed((0..count).map(move |i| numbered(i, format)))
        .finish(Some(TRY_LIMIT))?;

    let mut read = args(["-v", "error", "-i"]);
    read.push(video.0.clone().into());
    read.extend(args(
        "-vf scale=8:1:flags=area,format=gray -f rawvideo -".split(' '),
    ));
    let out = ffmpeg.command(&read).output().map_err(|e| e.to_string())?;
    in_order(&out.stdout, count)
}

/// Eight vertical lanes, light or dark according to the bits of the frame number.
fn numbered(i: usize, format: Format) -> Vec<u8> {
    let (width, height) = (format.size.0 as usize, format.size.1 as usize);
    let row: Vec<u8> = (0..width)
        .map(|x| {
            if i >> (x * 8 / width) & 1 == 1 {
                200
            } else {
                40
            }
        })
        .collect();
    let mut frame = row.repeat(height);
    frame.resize(format.frame_bytes(), 128);
    frame
}

fn in_order(pixels: &[u8], count: usize) -> Result<(), String> {
    let frames = pixels.as_chunks::<8>().0;
    let number = |f: &[u8; 8]| {
        (0..8)
            .filter(|b| f[*b] > 120)
            .map(|b| 1 << b)
            .sum::<usize>()
    };
    let wrong = frames.iter().enumerate().filter(|(i, f)| number(f) != *i);
    match (frames.len(), wrong.count()) {
        (n, 0) if n == count => Ok(()),
        (n, 0) => Err(format!("{n} of {count} test frames were stored")),
        (_, wrong) => Err(format!("{wrong} of {count} test frames are scrambled")),
    }
}

/// Size and quality are part of the key because GPU encoders have size limits of their own.
fn key(version: &str, format: Format) -> String {
    let Format { size, fps, quality } = format;
    let version = version.replace('\t', " ");
    // "ordered": older choices were made before the frame order was checked.
    format!("{version} {}x{}@{fps} {quality:?} ordered", size.0, size.1)
}

/// Each line: key, encoder, Unix second when it was chosen.
fn cached(text: &str, key: &str, now: u64) -> Option<&'static str> {
    let rest = text
        .lines()
        .find_map(|line| line.split_once('\t').filter(|(k, _)| *k == key))?
        .1;
    let (name, at) = rest.split_once('\t').unwrap_or((rest, ""));
    let fresh = at
        .parse()
        .is_ok_and(|at: u64| now.checked_sub(at).is_some_and(|age| age < RETRY));
    ENCODERS
        .into_iter()
        .find(|e| *e == name && (*e != CPU || fresh))
}

fn remember(text: &str, key: &str, encoder: &str, now: u64) -> String {
    let old = text
        .lines()
        .filter(|line| line.split_once('\t').is_some_and(|(k, _)| k != key))
        .take(31);
    let mut out = format!("{key}\t{encoder}\t{now}\n");
    for line in old {
        out += line;
        out.push('\n');
    }
    out
}

fn cache_file(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let folder = |name: &str| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = |rest: &str| folder("HOME").map(|h| h.join(rest));
    let base = if cfg!(windows) {
        folder("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home("Library/Caches")
    } else {
        folder("XDG_CACHE_HOME").or_else(|| home(".cache"))
    }?;
    Some(base.join("panggung").join("encoder.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMAT: Format = Format {
        size: (1280, 720),
        fps: 30,
        quality: Quality::High,
    };
    const LIST: &str = "Encoders:
 V..... = Video
 ------
 V....D libx264              x (codec h264)
 V....D h264_nvenc           NVIDIA
 V..... h264_qsv             Intel
 A....D aac                  AAC";

    fn text(encoder: &str, format: Format) -> String {
        let list = encode_args(encoder, format);
        let list: Vec<_> = list.iter().map(|a| a.to_str().unwrap()).collect();
        assert!(list.iter().all(|a| !a.is_empty()));
        list.join(" ")
    }

    #[test]
    fn arguments() {
        for encoder in ENCODERS {
            let line = text(encoder, FORMAT);
            let input =
                "-f rawvideo -pixel_format nv12 -video_size 1280x720 -framerate 30 -i pipe:0";
            assert!(line.contains(input), "{line}");
            assert!(line.contains(&format!("-c:v {encoder} ")));
            assert!(line.contains("setparams=range=tv") && line.ends_with("-color_trc bt709"));
            assert_eq!(line.contains("hwupload"), encoder == "h264_vaapi");
            assert_eq!(line.contains(",copy "), encoder == "h264_qsv");
            let draft = Format {
                quality: Quality::Draft,
                ..FORMAT
            };
            assert_ne!(line, text(encoder, draft), "quality must have an effect");
        }
        assert!(text("libx264", FORMAT).contains("-preset fast -crf 18 -g 60"));
        assert_eq!(FORMAT.frame_bytes(), 1_382_400);
    }

    #[test]
    fn scrambled_frames_are_rejected() {
        let small = Format {
            size: (16, 2),
            ..FORMAT
        };
        // Each lane is two pixels wide; take one pixel from each.
        let read = |i: usize| {
            numbered(i, small)[..16]
                .iter()
                .step_by(2)
                .copied()
                .collect()
        };
        let frames: Vec<Vec<u8>> = (0..96).map(read).collect();
        assert_eq!(in_order(&frames.concat(), 96), Ok(()));
        assert!(
            in_order(&frames[..90].concat(), 96)
                .unwrap_err()
                .contains("90 of 96")
        );
        let mut mixed = frames.clone();
        mixed[20] = frames[1].clone();
        assert!(
            in_order(&mixed.concat(), 96)
                .unwrap_err()
                .contains("1 of 96")
        );
    }

    #[test]
    fn picks_first_working() {
        let mut tried = vec![];
        let chosen = pick(LIST, |e| {
            tried.push(e);
            if e == "h264_nvenc" {
                Err("Cannot load nvcuda.dll\nmore".into())
            } else {
                Ok(())
            }
        });
        let (encoder, failures) = chosen.unwrap();
        assert_eq!(encoder, "h264_qsv");
        assert!(failures.contains("nvcuda") && !failures.contains("more"));
        assert_eq!(tried, ["h264_nvenc", "h264_qsv"]);

        let error = pick(LIST, |_| Err("broken".into())).unwrap_err().0;
        assert!(error.contains("- h264_nvenc: broken") && error.contains("- libx264: broken"));
        assert!(
            pick("", |_| Ok(()))
                .unwrap_err()
                .0
                .contains("without an H.264 encoder")
        );
    }

    #[test]
    fn cache_is_keyed_and_bounded() {
        let first = key("ffmpeg version 9", FORMAT);
        let other = key("ffmpeg version 8", FORMAT);
        let mut text = remember("junk without a tab\n", &first, "h264_qsv", 100);
        text = remember(&text, &other, "libx264", 100);
        assert_eq!(cached(&text, &first, 200), Some("h264_qsv"));
        assert_eq!(cached(&text, &other, 200), Some("libx264"));
        // A GPU is remembered forever, a CPU only briefly; a clock that went backwards counts as
        // stale.
        assert_eq!(cached(&text, &first, 9_999_999), Some("h264_qsv"));
        assert_eq!(cached(&text, &other, 100 + RETRY), None);
        assert_eq!(cached(&text, &other, 50), None);
        assert_eq!(cached("k\tlibx264\nq\th264_qsv", "k", 0), None);
        text = remember(&text, &first, "h264_mf", 100);
        assert_eq!(cached(&text, &first, 200), Some("h264_mf"));
        assert_eq!(text.lines().count(), 2);
        assert_eq!(cached("k\trm -rf", "k", 0), None);
        for i in 0..100 {
            text = remember(&text, &i.to_string(), "libx264", 100);
        }
        assert_eq!(text.lines().count(), 32);
    }

    #[test]
    fn cache_folder() {
        let root = std::env::temp_dir();
        let path = cache_file(|_| Some(root.clone().into())).unwrap();
        assert!(path.starts_with(&root) && path.ends_with("panggung/encoder.txt"));
        assert_eq!(cache_file(|_| None), None);
        assert_eq!(cache_file(|_| Some("relative".into())), None);
    }
}
