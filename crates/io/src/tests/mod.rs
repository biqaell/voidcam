mod glb;
mod roblox;

use panggung_core::glam::{Affine3A, Vec3};
use panggung_core::{Dom, Id};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A temporary folder that is removed when done.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("panggung io {} {n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn named(dom: &Dom, top: Id, name: &str) -> Id {
    let mut all = dom.descendants(top).into_iter();
    all.find(|i| dom.get(*i).name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

fn near(a: Vec3, b: Vec3) {
    assert!((a - b).length() < 1e-3, "{a} != {b}");
}

fn near_matrix(a: Affine3A, b: Affine3A) {
    assert!(a.abs_diff_eq(b, 1e-3), "{a} != {b}");
}

/// A small single-color PNG.
fn png(rgba: [u8; 4]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(vec![]);
    image::RgbaImage::from_pixel(2, 2, image::Rgba(rgba))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}
