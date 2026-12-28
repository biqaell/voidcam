//! Test helpers: temporary folders and scenes from text.

use crate::scene::{Player, Settings};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("panggung cli {} {n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn scene(&self, source: &str) -> PathBuf {
        let path = self.0.join("main.luau");
        std::fs::write(&path, source).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn play(source: &str) -> (Temp, Player) {
    let temp = Temp::new();
    let player = Player::open(&temp.scene(source), Settings::default()).unwrap();
    (temp, player)
}
