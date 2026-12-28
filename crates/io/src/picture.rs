//! Reading images with a size limit.

use panggung_core::{Error, ImageData, Result};
use std::io::Cursor;

/// The largest texture that all target GPUs still support.
const MAX_SIDE: u32 = 16384;
const MAX_MEMORY: u64 = 1 << 30;

pub fn decode(bytes: &[u8], srgb: bool, what: &str) -> Result<ImageData> {
    let fail = |e: &dyn std::fmt::Display| {
        Error::new(format!(
            "Image {what} could not be read ({e}). Use png, jpg, or webp with sides of at most {MAX_SIDE} pixels"
        ))
    };
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| fail(&e))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| fail(&e))?.into_rgba8();
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err(fail(&"its size is zero"));
    }
    Ok(ImageData {
        width,
        height,
        rgba: image.into_raw(),
        srgb,
    })
}
