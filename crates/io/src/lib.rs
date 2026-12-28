//! Reads and writes files: Roblox places/models, GLB/glTF, and images.
//!
//! # Roblox (`.rbxlx` `.rbxl` `.rbxm` `.rbxmx`)
//! - Property names in `Dom` always use the public spelling (`Size`, `Color`, `MeshId`, `Font`),
//!   whatever the name in the file.
//! - Properties Roblox cannot store (`Roughness`, `Emissive`, `_Emit`, `Transform`, ...) are saved
//!   as attributes prefixed with `Panggung_` and restored to properties when read.
//! - Tags are stored as the String property `Tags`, one tag per line.
//! - Meshes, images, and clips from a GLB are not copied into the Roblox file. Their keys are
//!   written relative to the output file, and the GLB is loaded again when that file is read.
//!
//! # GLB/glTF
//! - 1 meter = 1 stud, unless `asset.extras` or the scene's `extras` holds a `StudsPerMeter`
//!   number.
//! - glTF's front is +Z and Roblox's front is -Z: the whole content of the file is turned 180
//!   degrees around the Y axis. The turn is applied to the space of every node, point, bone, and
//!   clip, so the `LookVector` of every part is also right and there is no extra rotation node.
//! - The result is one `Model` named after the file. Still nodes become an Anchored `Model` or
//!   `MeshPart`.
//! - Bones and nodes moved by a clip become `Bone`s under an invisible part `RootPart`
//!   (`PrimaryPart`, located at the file's origin). Meshes that follow bones are welded to that
//!   part.
//! - Clips become `Animation`s inside an `AnimationController`:
//!   `model.AnimationController.Animator:LoadAnimation(model.AnimationController.ClipName)`.
//! - Asset keys: `glb:<path>#mesh0.1`, `#image2`, `#anim0`.

mod glb;
mod picture;
mod props;
mod rbx;
#[cfg(test)]
mod tests;

use panggung_core::{AssetKey, Assets, Dom, Error, Id, Result};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// The limit for one input file.
const MAX_FILE: u64 = 1 << 30;

/// The result of loading. `roots` have no parent yet. For a place, the contents of the services
/// (`Workspace`, `Lighting`, ...) have already been merged into the services in `Dom`, so `roots`
/// is usually empty.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    pub roots: Vec<Id>,
    pub warnings: Vec<String>,
}

pub fn load(path: &Path, dom: &mut Dom, assets: &mut Assets) -> Result<Loaded> {
    match extension(path).as_str() {
        "glb" | "gltf" => glb::load(path, dom, assets),
        "rbxlx" | "rbxl" | "rbxm" | "rbxmx" => rbx::load(path, dom, assets),
        other => Err(unknown(path, other, ".rbxlx .rbxl .rbxm .rbxmx .glb .gltf")),
    }
}

/// Save `roots` and their contents. For a place, `roots` may contain `dom.root()`, services, or
/// ordinary instances (put into Workspace). An existing file is replaced only after the result is
/// proven intact. The returned values are warnings.
pub fn save(path: &Path, dom: &Dom, roots: &[Id]) -> Result<Vec<String>> {
    match extension(path).as_str() {
        "rbxlx" | "rbxl" | "rbxm" | "rbxmx" => rbx::save(path, dom, roots),
        other => Err(unknown(path, other, ".rbxlx .rbxl .rbxm .rbxmx")),
    }
}

/// Load a png, jpg, or webp. `srgb` is true for color, false for normal maps and the like. The key
/// is the file path, plus `#data` for images that are not color.
pub fn load_image(path: &Path, srgb: bool, assets: &mut Assets) -> Result<AssetKey> {
    let key: AssetKey = format!("{}{}", key_path(path), if srgb { "" } else { "#data" }).into();
    if !assets.images.contains_key(&key) {
        let image = picture::decode(&read(path)?, srgb, &path.display().to_string())?;
        assets.images.insert(key.clone(), image.into());
    }
    Ok(key)
}

fn unknown(path: &Path, extension: &str, known: &str) -> Error {
    Error::new(format!(
        "{}: file type \".{extension}\" is not supported here. Supported: {known}",
        path.display()
    ))
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn key_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The folder a file is in.
fn folder(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let fail = |e: std::io::Error| {
        Error::new(if e.kind() == std::io::ErrorKind::NotFound {
            format!("File {} not found", path.display())
        } else {
            format!("File {} could not be read: {e}", path.display())
        })
    };
    let meta = std::fs::metadata(path).map_err(fail)?;
    if !meta.is_file() {
        return Err(Error::new(format!("{} is not a file", path.display())));
    }
    if meta.len() > MAX_FILE {
        return Err(Error::new(format!(
            "File {} is too large ({} MB, the limit is 1024 MB)",
            path.display(),
            meta.len() >> 20
        )));
    }
    std::fs::read(path).map_err(fail)
}

/// The path of a file mentioned inside another file. Its content is not trusted, so the path must
/// stay inside `folder`, also after following symbolic links.
fn inside(folder: &Path, text: &str) -> Result<PathBuf> {
    let outside = || {
        Error::new(format!(
            "The path \"{text}\" leaves the folder {}; put the file inside that folder",
            folder.display()
        ))
    };
    let relative = PathBuf::from(text.replace('\\', "/"));
    let plain = |c: Component| matches!(c, Component::Normal(_) | Component::CurDir);
    // ':' rules out drive paths and NTFS data streams.
    if text.is_empty() || text.contains([':', '\0']) || !relative.components().all(plain) {
        return Err(outside());
    }
    let path = folder.join(relative);
    let real = path.canonicalize().map_err(|_| {
        Error::new(format!(
            "File \"{text}\" does not exist in the folder {}",
            folder.display()
        ))
    })?;
    let root = folder.canonicalize().map_err(|_| outside())?;
    if real.starts_with(root) {
        Ok(path)
    } else {
        Err(outside())
    }
}

/// Warnings without repetition: one message per `kind`.
#[derive(Default)]
struct Warnings {
    seen: HashSet<String>,
    list: Vec<String>,
}

impl Warnings {
    fn once(&mut self, kind: &str, message: impl FnOnce() -> String) {
        if self.seen.insert(kind.into()) {
            self.list.push(message());
        }
    }
}
