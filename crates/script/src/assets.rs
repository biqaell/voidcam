//! Project file paths and loading of the assets that properties mention.

use crate::{State, fail};
use panggung_core::{AssetKey, Value, is_data_map};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

pub fn is_online(text: &str) -> bool {
    text.contains("://")
}

/// Normalize a relative path. Scripts are not trusted, so anything that leaves the project folder
/// is refused.
pub fn clean_path(base: &Path, text: &str) -> Result<PathBuf, String> {
    let outside = || {
        format!(
            "The path '{text}' is outside the project folder; use a relative path inside the project folder"
        )
    };
    // ':' also rules out drive paths ("C:x") and hidden NTFS data streams.
    if text.is_empty() || text.contains([':', '\0']) {
        return Err(if text.is_empty() {
            "Empty file path".into()
        } else {
            outside()
        });
    }
    let mut out = PathBuf::new();
    let joined = base.join(text.replace('\\', "/"));
    for part in joined.components() {
        match part {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            Component::ParentDir if out.pop() => {}
            _ => return Err(outside()),
        }
    }
    if text.starts_with(['/', '\\']) {
        Err(outside())
    } else {
        Ok(out)
    }
}

impl State {
    /// An existing file inside the project folder, also after following symbolic links.
    pub fn resolve_file(&self, text: &str) -> mlua::Result<PathBuf> {
        self.resolve_in(Path::new(""), text)
    }

    pub fn resolve_in(&self, base: &Path, text: &str) -> mlua::Result<PathBuf> {
        let relative = clean_path(base, text).map_err(fail)?;
        let folder = self.shared.borrow().folder.clone();
        let folder = if folder.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            folder
        };
        let path = folder.join(&relative);
        let real = path.canonicalize().map_err(|_| {
            fail(format!(
                "File '{}' was not found in the project folder {}",
                relative.display(),
                folder.display()
            ))
        })?;
        let root = folder
            .canonicalize()
            .map_err(|e| fail(format!("The project folder could not be opened: {e}")))?;
        if !real.starts_with(&root) {
            return Err(fail(format!("'{text}' points outside the project folder")));
        }
        if !real.is_file() {
            return Err(fail(format!("'{text}' is a folder, not a file")));
        }
        Ok(path)
    }

    /// Drop the `edit:` meshes in `keys` that no instance refers to anymore.
    pub fn drop_meshes(&self, mut keys: HashSet<String>) {
        if keys.is_empty() {
            return;
        }
        let shared = &mut *self.shared.borrow_mut();
        for value in shared.dom.iter().flat_map(|(_, i)| i.props.values()) {
            if let Value::String(text) = value {
                keys.remove(text);
            }
        }
        for key in keys {
            shared.assets.meshes.remove(key.as_str());
        }
    }

    /// Check and load an asset before its name is stored in `Dom`, so a wrong path is noticed
    /// immediately.
    pub fn load_content(&self, name: &str, text: &str) -> mlua::Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let data = is_data_map(name);
        // `Dom` stores the text the script wrote, so the image is registered under that name.
        let shown = format!("{text}{}", if data { "#data" } else { "" });
        let known = {
            let a = &self.shared.borrow().assets;
            // Made-up keys such as `glb:` always contain ':' and already have their own color
            // space.
            let made = text.contains(':') && a.images.contains_key(text);
            made || a.meshes.contains_key(text)
                || a.images.contains_key(shown.as_str())
                || a.clips.contains_key(text)
        };
        if known || text.starts_with("shape:") {
            return Ok(());
        }
        if is_online(text) {
            self.warn_once(format!("The online asset '{text}' is not downloaded by this tool; save the file in the project folder and set its path"));
            return Ok(());
        }
        match name {
            "MeshId" => Err(fail(format!(
                "mesh '{text}' is not loaded. Use Stage:Import(\"file.glb\") to bring in a model, or Mesh to build one"
            ))),
            "AnimationId" => Err(fail(format!(
                "clip '{text}' is not loaded. Use Stage:Import, Timeline:ToAnimation, or KeyframeSequenceProvider"
            ))),
            "SoundId" => self.resolve_file(text).map(|_| ()),
            _ => {
                let path = self.resolve_file(text)?;
                let assets = &mut self.shared.borrow_mut().assets;
                let key = panggung_io::load_image(&path, !data, assets).map_err(fail)?;
                if let Some(image) = assets.images.get(&key).cloned() {
                    assets.images.insert(AssetKey::from(shown), image);
                }
                Ok(())
            }
        }
    }
}
