//! Project folder: creates new ones, and keeps paths from MCP inside it.

use panggung_core::{Error, Result};
use std::path::{Component, Path, PathBuf};

const EMPTY: &str = "\
-- Empty scene. API reference: panggung docs
Stage.Duration = 5

local camera = workspace.CurrentCamera
camera.CFrame = CFrame.lookAt(Vector3.new(0, 5, 15), Vector3.new(0, 0, 0))
";
const MAX_TEXT: u64 = 4 << 20;

fn fail(path: &Path, what: &str, e: std::io::Error) -> Error {
    Error::new(format!("Could not {what} {}: {e}", path.display()))
}

/// Never overwrites: a folder that already contains `main.luau` is refused.
pub fn create(folder: &Path) -> Result<PathBuf> {
    let main = folder.join("main.luau");
    if main.exists() {
        return Err(Error::new(format!(
            "{} already exists; choose another folder",
            main.display()
        )));
    }
    let assets = folder.join("assets");
    std::fs::create_dir_all(&assets).map_err(|e| fail(&assets, "create", e))?;
    std::fs::write(&main, EMPTY).map_err(|e| fail(&main, "write", e))?;
    Ok(main)
}

/// The project folder the user gave when the MCP server was started.
pub struct Project {
    root: PathBuf,
}

impl Project {
    pub fn open(folder: &Path) -> Result<Self> {
        let root = folder.canonicalize().map_err(|e| {
            Error::new(format!(
                "The project folder {} could not be opened: {e}",
                folder.display()
            ))
        })?;
        if !root.is_dir() {
            return Err(Error::new(format!("{} is not a folder", folder.display())));
        }
        Ok(Self { root: plain(root) })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// A path inside the project, also after following symbolic links. The file may not exist yet.
    pub fn path(&self, text: &str) -> Result<PathBuf> {
        self.locate(text).map(|found| found.0)
    }

    /// (path as written, real path on disk). The real path has followed links and turned Windows
    /// short names (`GIT~1`) back into the actual name.
    fn locate(&self, text: &str) -> Result<(PathBuf, PathBuf)> {
        let outside = || {
            Error::new(format!(
                "The path \"{text}\" is not allowed; use a relative path inside the project folder, for example main.luau"
            ))
        };
        // ':' rules out drive paths and NTFS data streams.
        if text.contains([':', '\0']) {
            return Err(outside());
        }
        let mut clean = PathBuf::new();
        for part in Path::new(&text.replace('\\', "/")).components() {
            match part {
                Component::Normal(name) => clean.push(name),
                Component::CurDir => {}
                _ => return Err(outside()),
            }
        }
        let path = self.root.join(clean);
        for near in path.ancestors() {
            if let Ok(real) = near.canonicalize() {
                let mut real = plain(real);
                if !real.starts_with(&self.root) {
                    break;
                }
                // `join` with an empty path adds a trailing slash to the file name.
                if let Ok(rest) = path.strip_prefix(near)
                    && !rest.as_os_str().is_empty()
                {
                    real.push(rest);
                }
                return Ok((path, real));
            }
            // Exists but cannot be followed: a link whose target does not exist yet may point
            // outside.
            if near.symlink_metadata().is_ok() {
                break;
            }
        }
        Err(outside())
    }

    /// For writing. Names that start with a dot are refused: that is where settings that can run
    /// programs live (`.git/hooks`, `.vscode`, `.claude`).
    pub fn output(&self, text: &str) -> Result<PathBuf> {
        let (path, real) = self.locate(text)?;
        let inner = real.strip_prefix(&self.root).unwrap_or(&real);
        if inner.as_os_str().is_empty() {
            return Err(Error::new("Empty file name"));
        }
        let hidden = |c: Component| c.as_os_str().to_string_lossy().starts_with('.');
        let asked = path.strip_prefix(&self.root).unwrap_or(&path);
        if inner.components().chain(asked.components()).any(hidden) {
            return Err(Error::new(format!(
                "\"{text}\" refused: files and folders that start with a dot cannot be written"
            )));
        }
        Ok(path)
    }

    /// The contents of a text file, or a listing when `text` points to a folder.
    pub fn read(&self, text: &str) -> Result<String> {
        let path = self.path(text)?;
        let meta = std::fs::metadata(&path).map_err(|e| fail(&path, "read", e))?;
        if meta.is_dir() {
            let list = std::fs::read_dir(&path).map_err(|e| fail(&path, "read", e))?;
            let mut names: Vec<String> = list
                .flatten()
                .map(|item| {
                    let name = item.file_name().to_string_lossy().into_owned();
                    match item.metadata() {
                        Ok(m) if m.is_dir() => format!("{name}/"),
                        Ok(m) => format!("{name} ({} bytes)", m.len()),
                        Err(_) => name,
                    }
                })
                .collect();
            names.sort();
            return Ok(if names.is_empty() {
                "(empty folder)".into()
            } else {
                names.join("\n")
            });
        }
        if meta.len() > MAX_TEXT {
            return Err(Error::new(format!(
                "{text} is too large to read as text ({} MB)",
                meta.len() >> 20
            )));
        }
        let bytes = std::fs::read(&path).map_err(|e| fail(&path, "read", e))?;
        String::from_utf8(bytes).map_err(|_| Error::new(format!("{text} is not a UTF-8 text file")))
    }

    pub fn write(&self, text: &str, content: &str) -> Result<()> {
        let path = self.output(text)?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| fail(folder, "create", e))?;
        }
        std::fs::write(&path, content).map_err(|e| fail(&path, "write", e))
    }
}

/// On Windows `canonicalize` adds a `\\?\` prefix that is confusing in messages and to ffmpeg.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Temp;

    #[test]
    fn new_project_never_overwrites() {
        let temp = Temp::new();
        let folder = temp.0.join("new film");
        let main = create(&folder).unwrap();
        assert!(folder.join("assets").is_dir());
        std::fs::write(&main, "mine").unwrap();
        assert!(create(&folder).is_err());
        assert_eq!(std::fs::read_to_string(main).unwrap(), "mine");
    }

    #[test]
    fn paths_stay_inside() {
        let temp = Temp::new();
        let root = temp.0.join("project");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(temp.0.join("rahasia.txt"), "x").unwrap();
        let p = Project::open(&root).unwrap();
        p.write("a/b.luau", "print(1)").unwrap();
        assert_eq!(p.read("a\\b.luau").unwrap(), "print(1)");
        assert_eq!(p.read("").unwrap(), "a/");
        assert_eq!(p.read("a").unwrap(), "b.luau (8 bytes)");
        let absolute = temp.0.join("rahasia.txt").display().to_string();
        for bad in [
            "../rahasia.txt",
            "a/../../rahasia.txt",
            "/etc/passwd",
            "C:x",
            &absolute,
        ] {
            assert!(p.read(bad).is_err() && p.write(bad, "").is_err(), "{bad}");
        }
        for bad in ["", ".", ".git/hooks/pre-commit", "a/.env"] {
            assert!(p.write(bad, "").is_err(), "{bad}");
        }
        assert!(!root.join(".git").exists());
    }

    #[cfg(unix)]
    fn link(to: &Path, at: &Path) -> bool {
        std::os::unix::fs::symlink(to, at).is_ok()
    }
    /// On Windows this needs Developer Mode or admin rights; without them the link part is skipped.
    #[cfg(windows)]
    fn link(to: &Path, at: &Path) -> bool {
        std::os::windows::fs::symlink_file(to, at).is_ok()
    }

    #[test]
    fn links_and_short_names_cannot_escape() {
        let temp = Temp::new();
        let root = temp.0.join("project");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let p = Project::open(&root).unwrap();
        let target = temp.0.join("luar.txt");
        if link(&target, &root.join("catatan.txt")) {
            assert!(p.write("catatan.txt", "x").is_err() && !target.exists());
        }
        if link(&p.root().join(".git").join("new"), &root.join("inside.txt")) {
            assert!(p.write("inside.txt", "x").is_err());
        }
        // Volumes that create 8.3 short names.
        if root.join("GIT~1").exists() {
            assert!(p.write("GIT~1/hooks/pre-commit", "x").is_err());
        }
        assert!(p.write("biasa~1/a.txt", "x").is_ok());
    }
}
