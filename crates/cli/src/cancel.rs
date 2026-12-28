//! Shared cancellation for Ctrl+C and MCP. Work stops at the next frame boundary, so `Recorder` is
//! dropped cleanly: ffmpeg stops and its temporary files are removed.

use panggung_core::{Error, Result};
use std::sync::atomic::{AtomicBool, Ordering};

static ASKED: AtomicBool = AtomicBool::new(false);

pub fn ask(on: bool) {
    ASKED.store(on, Ordering::SeqCst);
}

pub fn asked() -> bool {
    ASKED.load(Ordering::SeqCst)
}

pub fn check() -> Result<()> {
    if asked() {
        Err(Error::new("Cancelled"))
    } else {
        Ok(())
    }
}

/// Handle Ctrl+C and closing the terminal window.
pub fn on_interrupt(mut also: impl FnMut() + Send + 'static) -> Result<()> {
    ctrlc::set_handler(move || {
        ask(true);
        also();
    })
    .map_err(|e| Error::new(format!("Ctrl+C cannot be handled: {e}")))?;
    #[cfg(windows)]
    // SAFETY: `closing` matches PHANDLER_ROUTINE and lives as long as the program runs.
    unsafe {
        console::SetConsoleCtrlHandler(Some(console::closing), 1);
    }
    Ok(())
}

/// Windows kills the process as soon as the CTRL_CLOSE handler returns, and `ctrlc` returns
/// immediately. This handler is called first and blocks so that the main thread can stop at a frame
/// boundary, drop `Recorder`, and end the process itself.
#[cfg(windows)]
mod console {
    use std::time::Duration;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    pub unsafe extern "system" fn closing(event: u32) -> i32 {
        const CTRL_CLOSE: u32 = 2;
        if event < CTRL_CLOSE {
            return 0;
        }
        super::ask(true);
        // Windows itself only allows about 5 seconds.
        std::thread::sleep(Duration::from_secs(10));
        1
    }
}
