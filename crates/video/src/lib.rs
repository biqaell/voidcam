//! Records raw NV12 frames and `SoundCue`s to MP4 (H.264 + AAC) through an ffmpeg process.
//!
//! The picture is encoded while frames arrive. The sound is only known at the end, so it is mixed
//! in a second step that copies the picture without re-encoding. The destination file is only
//! touched when the picture is whole; a failed sound mix becomes a warning. Dropping [`Recorder`]
//! without `finish` stops ffmpeg and removes the temporary files.

mod audio;
mod encoder;
mod ffmpeg;
mod mix;
mod recorder;
pub mod synth;

pub use ffmpeg::Cancelled;
pub use recorder::{Recorder, Report};

/// (ffmpeg version, the encoder that will be used) for a recording like this. Tries the encoders
/// without making a video file.
pub fn probe(
    size: (u32, u32),
    fps: u32,
    quality: Quality,
) -> panggung_core::Result<(String, &'static str)> {
    let ffmpeg = ffmpeg::Ffmpeg::find()?;
    let format = encoder::Format { size, fps, quality };
    let (encoder, _) = encoder::choose(&ffmpeg, format, || false)?;
    Ok((ffmpeg.version, encoder))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    /// Fast and small, for checking the result.
    Draft,
    #[default]
    High,
    /// Nearly without quality loss; large files.
    Max,
}
