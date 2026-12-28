//! Finds ffmpeg, runs it without a window, and captures its error messages.
use panggung_core::{Error, Result};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// True when the user cancelled the work. Asked several times per second.
pub type Cancelled = fn() -> bool;
pub const CANCELLED: &str = "Cancelled";
/// A single frame never takes this long; ffmpeg or the encoder driver is stuck.
const STUCK: Duration = Duration::from_secs(120);

const INSTALL: &str = "Install ffmpeg 4.4 or newer: Windows 'winget install Gyan.FFmpeg', macOS 'brew install ffmpeg', Linux 'sudo apt install ffmpeg'. Then open a new terminal, or set the PANGGUNG_FFMPEG variable to the full path of the ffmpeg file";

pub struct Ffmpeg {
    pub path: PathBuf,
    /// The first line of `ffmpeg -version`.
    pub version: String,
}

impl Ffmpeg {
    pub fn find() -> Result<Self> {
        let beside = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.to_owned()));
        let folders = std::env::var_os("PATH").unwrap_or_default();
        let path = search(
            std::env::var_os("PANGGUNG_FFMPEG").filter(|v| !v.is_empty()),
            beside.into_iter().chain(std::env::split_paths(&folders)),
        )?;
        let ffmpeg = Self {
            path,
            version: String::new(),
        };
        let text = ffmpeg.output(&["-version".into()]).map_err(|e| {
            Error::new(format!(
                "{} could not be run: {e}. {INSTALL}",
                ffmpeg.path.display()
            ))
        })?;
        let version = text.lines().next().unwrap_or_default().trim().to_owned();
        if too_old(&version) {
            return Err(Error::new(format!(
                "ffmpeg is too old ({version}). {INSTALL}"
            )));
        }
        Ok(Self { version, ..ffmpeg })
    }

    pub fn command(&self, args: &[OsString]) -> Command {
        let mut command = Command::new(&self.path);
        command.args(args).stdin(Stdio::null());
        // Ctrl+C in the terminal is only for panggung, which then stops ffmpeg cleanly.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
    }

    /// Run a long job that can be cancelled; its error is ffmpeg's message.
    pub fn run(&self, args: &[OsString], cancelled: Cancelled) -> Result<(), String> {
        Process::spawn(&mut self.command(args), cancelled)
            .map_err(|e| e.to_string())?
            .finish(None)
    }

    /// Run to completion; its error is ffmpeg's message.
    pub fn output(&self, args: &[OsString]) -> Result<String, String> {
        let out = self.command(args).output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(relevant(&String::from_utf8_lossy(&out.stderr))
                .unwrap_or_else(|| format!("ffmpeg stopped ({})", out.status)))
        }
    }
}

fn search(chosen: Option<OsString>, folders: impl Iterator<Item = PathBuf>) -> Result<PathBuf> {
    if let Some(chosen) = chosen {
        let path = PathBuf::from(chosen);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(Error::new(format!(
                "PANGGUNG_FFMPEG points to {}, but that file does not exist",
                path.display()
            )))
        };
    }
    let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    folders
        // A relative PATH entry could run a foreign file from the project folder.
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .find(|path| path.is_file())
        .ok_or_else(|| Error::new(format!("ffmpeg not found. {INSTALL}")))
}

/// Needs 4.4 for `amix=normalize`. Versions that are not numbers (daily builds) are assumed to be
/// new.
fn too_old(version: &str) -> bool {
    let number = version
        .strip_prefix("ffmpeg version ")
        .unwrap_or_default()
        .trim_start_matches('n');
    let mut parts = number
        .split(|c: char| !c.is_ascii_digit())
        .map(|p| p.parse::<u32>().ok());
    let Some(Some(major)) = parts.next() else {
        return false;
    };
    (major, parts.next().flatten().unwrap_or(0)) < (4, 4)
}

/// The first line is usually the cause, the last line the consequence; the middle is dropped when
/// long.
pub fn relevant(log: &str) -> Option<String> {
    let mut lines: Vec<&str> = log
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines.dedup();
    if lines.len() > 8 {
        lines.drain(4..lines.len() - 4);
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// A process that receives data through stdin. Killed when dropped before `finish`.
pub struct Process {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    log: Option<JoinHandle<String>>,
    cancelled: Cancelled,
    /// The start of the write in progress; `None` = the watchdog may stop.
    busy: Arc<Mutex<Option<Busy>>>,
}

#[derive(Clone, Copy)]
enum Busy {
    Idle,
    Since(Instant),
    /// The watchdog stopped the process because it was not reading stdin.
    Stuck,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Process {
    pub fn spawn(command: &mut Command, cancelled: Cancelled) -> std::io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        // Read on its own thread: a full stderr would make ffmpeg stop reading stdin.
        let log = child
            .stderr
            .take()
            .map(|pipe| std::thread::spawn(move || read_log(pipe)));
        Ok(Self {
            stdin: child.stdin.take(),
            child: Arc::new(Mutex::new(child)),
            log,
            cancelled,
            busy: Arc::new(Mutex::new(Some(Busy::Idle))),
        })
    }

    /// `write_all` to a stuck ffmpeg waits forever, so another thread watches it: when cancelled or
    /// too slow, the process is stopped and the write fails by itself.
    pub fn guard(&self) {
        let (child, busy, cancelled) = (self.child.clone(), self.busy.clone(), self.cancelled);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(100));
                let mut state = lock(&busy);
                let stuck = match *state {
                    None => return,
                    Some(Busy::Since(start)) => start.elapsed() > STUCK,
                    Some(_) => false,
                };
                if stuck {
                    *state = Some(Busy::Stuck);
                }
                if stuck || cancelled() {
                    let _ = lock(&child).kill();
                    return;
                }
            }
        });
    }

    pub fn write(&mut self, data: &[u8]) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("stdin is already closed")?;
        *lock(&self.busy) = Some(Busy::Since(Instant::now()));
        let written = stdin.write_all(data);
        let mut state = lock(&self.busy);
        if matches!(*state, Some(Busy::Stuck)) {
            return Err(format!(
                "accepted no frames for {} seconds; its encoder driver may be stuck",
                STUCK.as_secs()
            ));
        }
        *state = Some(Busy::Idle);
        written.map_err(|e| e.to_string())
    }

    /// Send all `frames` on another thread, then close stdin.
    pub fn feed(mut self, mut frames: impl Iterator<Item = Vec<u8>> + Send + 'static) -> Self {
        if let Some(mut stdin) = self.stdin.take() {
            std::thread::spawn(move || frames.try_for_each(|f| stdin.write_all(&f)));
        }
        self
    }

    /// Close stdin and wait for the process to finish its file. `limit` = how long to wait.
    pub fn finish(mut self, limit: Option<Duration>) -> Result<(), String> {
        drop(self.stdin.take());
        let start = Instant::now();
        let status = loop {
            // The lock is released between two checks.
            let done = lock(&self.child).try_wait().map_err(|e| e.to_string())?;
            if let Some(status) = done {
                break status;
            }
            if (self.cancelled)() {
                return Err(CANCELLED.into());
            }
            if limit.is_some_and(|l| start.elapsed() > l) {
                return Err(format!("did not respond for {:.0?}", start.elapsed()));
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let log = self.log.take().and_then(|l| l.join().ok());
        if status.success() {
            return Ok(());
        }
        Err(log
            .and_then(|l| relevant(&l))
            .unwrap_or_else(|| format!("ffmpeg stopped ({status})")))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        *lock(&self.busy) = None;
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn read_log(mut pipe: impl Read) -> String {
    let mut log = vec![];
    let mut chunk = [0; 4096];
    while let Ok(count @ 1..) = pipe.read(&mut chunk) {
        log.extend_from_slice(&chunk[..count]);
        if log.len() > 64 * 1024 {
            log.drain(32 * 1024..log.len() - 16 * 1024);
        }
    }
    String::from_utf8_lossy(&log).into_owned()
}

/// A temporary file in the destination folder, so that renaming never copies between disks. After a
/// successful `rename`, the removal on drop finds nothing.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(folder: &Path, extension: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let id = std::process::id();
        Self(folder.join(format!(".panggung-{id}-{number}.{extension}")))
    }
}

impl Temp {
    /// Leave the file in place.
    pub fn keep(self) -> PathBuf {
        let path = self.0.clone();
        std::mem::forget(self);
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn args<S: AsRef<OsStr>>(list: impl IntoIterator<Item = S>) -> Vec<OsString> {
    list.into_iter().map(|s| s.as_ref().to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        for old in ["ffmpeg version 4.3.1 Copyright", "ffmpeg version n3.4"] {
            assert!(too_old(old), "{old}");
        }
        for new in [
            "ffmpeg version 9.0.2-full_build-www.gyan.dev Copyright",
            "ffmpeg version 4.4.2-0ubuntu0.22.04.1",
            "ffmpeg version n7.1",
            "ffmpeg version 5 Copyright",
            "ffmpeg version N-117000-gabcdef",
            "ffmpeg version 2026-05-01-git-abc",
            "",
        ] {
            assert!(!too_old(new), "{new}");
        }
    }

    #[test]
    fn search_order_and_messages() {
        let folder =
            std::env::temp_dir().join(format!("panggung ffmpeg é's {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let exe = folder.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&exe, "").unwrap();
        let missing = folder.join("missing");

        let folders = [missing.clone(), folder.clone()];
        assert_eq!(search(None, folders.into_iter()).unwrap(), exe);
        let chosen = search(Some(exe.clone().into()), std::iter::empty());
        assert_eq!(chosen.unwrap(), exe);
        // A wrong choice by the user must be visible, not silently replaced.
        let wrong = search(Some(missing.into()), [folder.clone()].into_iter()).unwrap_err();
        assert!(wrong.0.contains("PANGGUNG_FFMPEG"));
        let none = search(None, [PathBuf::from("relative")].into_iter()).unwrap_err();
        assert!(none.0.contains("winget"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn log_keeps_cause_and_effect() {
        let log: String = (0..50).map(|i| format!("line {i}\n\n")).collect();
        let short = relevant(&log).unwrap();
        assert!(short.starts_with("line 0") && short.ends_with("line 49"));
        assert_eq!(short.lines().count(), 8);
        assert_eq!(relevant(" \n"), None);

        let long = [b"start ".as_slice(), &[b'x'; 300_000], b" end"].concat();
        let kept = read_log(long.as_slice());
        assert!(kept.starts_with("start") && kept.ends_with("end") && kept.len() < 70_000);
    }

    // The test binary itself refuses unknown arguments, so it works as a stand-in for a failing
    // ffmpeg.
    #[test]
    fn failing_process_reports_stderr_and_never_blocks() {
        let mut command = Command::new(std::env::current_exe().unwrap());
        let mut process = Process::spawn(command.arg("--bogus-option"), || false).unwrap();
        let block = vec![0; 1 << 20];
        assert!((0..64).any(|_| process.write(&block).is_err()));
        assert!(process.finish(None).unwrap_err().contains("bogus-option"));
    }

    /// Run again by the test below as a stuck ffmpeg: alive, but not reading stdin.
    #[test]
    fn helper_hangs() {
        if std::env::var_os("PANGGUNG_UJI_MACET").is_some() {
            std::thread::sleep(Duration::from_secs(20));
        }
    }

    #[test]
    fn cancelling_frees_a_blocked_write() {
        use std::sync::atomic::AtomicBool;
        static ASKED: AtomicBool = AtomicBool::new(false);
        let start = Instant::now();
        let hang = || {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["helper_hangs", "--test-threads=1"])
                .env("PANGGUNG_UJI_MACET", "1");
            Process::spawn(&mut command, || ASKED.load(Ordering::SeqCst)).unwrap()
        };
        let mut process = hang();
        process.guard();
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            ASKED.store(true, Ordering::SeqCst);
        });
        let block = vec![0; 1 << 20];
        assert!((0..64).any(|_| process.write(&block).is_err()));
        drop(process);
        assert_eq!(hang().finish(None).unwrap_err(), CANCELLED);
        ASKED.store(false, Ordering::SeqCst);
        let late = hang().finish(Some(Duration::from_millis(50)));
        assert!(late.unwrap_err().contains("did not respond"));
        assert!(start.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn temp_is_removed() {
        let temp = Temp::new(&std::env::temp_dir(), "txt");
        let path = temp.0.clone();
        std::fs::write(&path, "x").unwrap();
        drop(temp);
        assert!(!path.exists());
    }
}
