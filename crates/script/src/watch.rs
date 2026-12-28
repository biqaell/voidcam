//! A real-time watchdog: stops scripts that loop endlessly. Only for safety; scene content never
//! depends on this clock.

use crate::fail;
use mlua::{InterruptHandle, Lua, VmState};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

struct Clock {
    base: Instant,
    /// Milliseconds + 1 since `base` when a script started; 0 = no script is running.
    since: AtomicU64,
    limit: AtomicU64,
}

impl Clock {
    fn now(&self) -> u64 {
        self.base.elapsed().as_millis() as u64 + 1
    }
    fn expired(&self) -> bool {
        let since = self.since.load(Ordering::Relaxed);
        since != 0 && self.now().saturating_sub(since) > self.limit.load(Ordering::Relaxed)
    }
}

pub struct Watch {
    clock: Arc<Clock>,
    handle: InterruptHandle,
    inside: Cell<bool>,
    /// The time limit was exceeded since `enter`.
    tripped: Rc<Cell<bool>>,
    /// When dropped, the watchdog thread stops too.
    _stop: Sender<()>,
}

impl Watch {
    pub fn new(lua: &Lua, limit: Duration) -> Self {
        let clock = Arc::new(Clock {
            base: Instant::now(),
            since: AtomicU64::new(0),
            limit: AtomicU64::new(limit.as_millis() as u64),
        });
        let again: Rc<OnceCell<InterruptHandle>> = Rc::default();
        let (c, rearm) = (clock.clone(), again.clone());
        let tripped = Rc::new(Cell::new(false));
        let trip = tripped.clone();
        let handle = lua.set_interrupt_oneshot(move |lua| {
            if !c.expired() {
                return Ok(VmState::Continue);
            }
            trip.set(true);
            // Raised again so that `while true do pcall(f) end` cannot swallow this error.
            if let Some(h) = rearm.get() {
                h.arm();
            }
            // The built-in traceback skips the function that is looping, so its line is read
            // directly.
            let place = (0..64)
                .map_while(|level| {
                    lua.inspect_stack(level, |d| {
                        let source = d.source().short_src.unwrap_or_default().into_owned();
                        d.current_line().filter(|_| source != crate::errors::PRELUDE).map(|l| format!("{source}:{l}: "))
                    })
                })
                .flatten()
                .next()
                .unwrap_or_default();
            let seconds = c.limit.load(Ordering::Relaxed) as f64 / 1000.0;
            Err(fail(format!(
                "{place}The script ran for more than {seconds} seconds without a pause, probably an endless loop. Add task.wait() inside the loop"
            )))
        });
        let _ = again.set(handle.clone());
        let (stop, wait) = channel::<()>();
        let (c, h) = (clock.clone(), handle.clone());
        std::thread::spawn(move || {
            while wait.recv_timeout(Duration::from_millis(50)) == Err(RecvTimeoutError::Timeout) {
                if c.expired() {
                    h.arm();
                }
            }
        });
        Self {
            clock,
            handle,
            inside: Cell::new(false),
            tripped,
            _stop: stop,
        }
    }

    /// True when this is the outermost caller; only that one may call `leave`.
    pub fn enter(&self) -> bool {
        if self.inside.replace(true) {
            return false;
        }
        self.clock.since.store(self.clock.now(), Ordering::Relaxed);
        true
    }

    /// True when the script was stopped for exceeding the time limit.
    pub fn leave(&self) -> bool {
        self.inside.set(false);
        self.clock.since.store(0, Ordering::Relaxed);
        self.handle.disarm();
        self.tripped.replace(false)
    }

    #[cfg(test)]
    pub fn set_limit(&self, limit: Duration) {
        self.clock
            .limit
            .store(limit.as_millis() as u64, Ordering::Relaxed);
    }
}
