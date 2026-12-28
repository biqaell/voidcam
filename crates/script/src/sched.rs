//! Signals, queues, and the virtual time scheduler. Like Deferred mode in Roblox: signal listeners
//! run after the code that fired them finishes or waits.

use crate::instance::I;
use crate::{MAX_TIMEOUTS, State, state};
use mlua::{
    Function, Lua, MetaMethod, MultiValue, Table, Thread, UserData, UserDataFields, UserDataMethods,
};
use panggung_core::Id;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

enum Target {
    Call(Function),
    /// A coroutine in `Signal:Wait()`.
    Wake(Thread),
}

pub struct Conn {
    connected: Cell<bool>,
    /// Disconnected by the script itself: even events already queued are not run.
    cancelled: Cell<bool>,
    once: bool,
    target: Target,
    source: (Id, String),
}

enum Job {
    Event(Rc<Conn>, MultiValue),
    Resume(Thread, MultiValue),
}

struct Timer {
    thread: Thread,
    started: f64,
    /// `Some` for task.delay; `None` for task.wait, which receives how long it waited.
    args: Option<MultiValue>,
}

struct Binding {
    priority: f64,
    name: String,
    callback: Function,
}

#[derive(Default)]
pub struct Queue {
    jobs: VecDeque<Job>,
    /// Key: (time bits, order). The bits of non-negative f64 values sort the same as the numbers.
    timers: BTreeMap<(u64, u64), Timer>,
    serial: u64,
    conns: HashMap<Id, HashMap<String, Vec<Rc<Conn>>>>,
    bindings: Vec<Binding>,
}

/// The limit on work within one frame, for signals or task.defer calls that trigger themselves.
const MAX_JOBS: usize = 200_000;

impl State {
    pub fn has_listener(&self, id: Id, event: &str) -> bool {
        self.queue
            .borrow()
            .conns
            .get(&id)
            .is_some_and(|m| m.contains_key(event))
    }

    pub fn queue_has(&self, id: Id) -> bool {
        self.queue.borrow().conns.contains_key(&id)
    }

    /// `args` is computed only when someone is listening.
    pub fn fire(
        &self,
        id: Id,
        event: &str,
        args: impl FnOnce() -> mlua::Result<MultiValue>,
    ) -> mlua::Result<()> {
        if !self.has_listener(id, event) {
            return Ok(());
        }
        let args = args()?;
        let mut q = self.queue.borrow_mut();
        let q = &mut *q;
        if let Some(events) = q.conns.get_mut(&id)
            && let Some(list) = events.get_mut(event)
        {
            for conn in list.iter() {
                q.jobs.push_back(Job::Event(conn.clone(), args.clone()));
                if conn.once {
                    conn.connected.set(false);
                }
            }
            list.retain(|c| !c.once);
            if list.is_empty() {
                events.remove(event);
            }
            if events.is_empty() {
                q.conns.remove(&id);
            }
        }
        Ok(())
    }

    pub fn disconnect_all(&self, id: Id) {
        let gone = self.queue.borrow_mut().conns.remove(&id);
        gone.iter()
            .flat_map(|m| m.values().flatten())
            .for_each(|c| c.connected.set(false));
    }

    fn connect(&self, source: (Id, String), target: Target, once: bool) -> Rc<Conn> {
        let conn = Rc::new(Conn {
            connected: Cell::new(true),
            cancelled: Cell::new(false),
            once,
            target,
            source,
        });
        // A destroyed instance never triggers anything again.
        if self.dying.borrow().contains(&conn.source.0) {
            conn.connected.set(false);
            return conn;
        }
        if conn.source.1 == "Loaded" {
            self.expect_loaded(conn.source.0);
        }
        self.queue
            .borrow_mut()
            .conns
            .entry(conn.source.0)
            .or_default()
            .entry(conn.source.1.clone())
            .or_default()
            .push(conn.clone());
        conn
    }

    fn disconnect(&self, conn: &Rc<Conn>) {
        conn.connected.set(false);
        conn.cancelled.set(true);
        let mut q = self.queue.borrow_mut();
        if let Some(events) = q.conns.get_mut(&conn.source.0)
            && let Some(list) = events.get_mut(&conn.source.1)
        {
            list.retain(|c| !Rc::ptr_eq(c, conn));
            if list.is_empty() {
                events.remove(&conn.source.1);
            }
            if events.is_empty() {
                q.conns.remove(&conn.source.0);
            }
        }
    }

    pub fn defer(&self, thread: Thread, args: MultiValue) {
        self.queue
            .borrow_mut()
            .jobs
            .push_back(Job::Resume(thread, args));
    }

    /// Resume a coroutine; its error is recorded and never spreads to the caller. True when it was
    /// stopped for being stuck.
    pub fn resume(&self, thread: &Thread, args: MultiValue) -> bool {
        if !thread.is_resumable() {
            return false;
        }
        let outermost = self.watch.enter();
        let result = thread.resume::<MultiValue>(args);
        let stuck = outermost && self.watch.leave();
        if let Err(e) = result {
            self.report(&e);
        }
        if stuck {
            let count = self.timeouts.get() + 1;
            self.timeouts.set(count);
            if count == MAX_TIMEOUTS {
                self.report_text(format!(
                    "Scene stopped: scripts got stuck {MAX_TIMEOUTS} times. Fix the endless loop above"
                ));
                self.finished.set(true);
            }
        }
        stuck
    }

    fn call(&self, lua: &Lua, f: &Function, args: MultiValue) -> bool {
        match lua.create_thread(f.clone()) {
            Ok(thread) => self.resume(&thread, args),
            Err(e) => {
                self.report(&e);
                false
            }
        }
    }

    /// Run everything queued until nothing is left.
    pub fn drain(&self, lua: &Lua) {
        for count in 0.. {
            let Some(job) = self.queue.borrow_mut().jobs.pop_front() else {
                return;
            };
            if count == MAX_JOBS {
                self.queue.borrow_mut().jobs.clear();
                self.report(&mlua::Error::runtime(
                    "Too many signals or task.defer calls in one frame; they are probably triggering each other endlessly",
                ));
                return;
            }
            match job {
                Job::Event(conn, _) if conn.cancelled.get() => {}
                Job::Event(conn, args) => match &conn.target {
                    Target::Call(f) => {
                        // A listener that got stuck would get stuck again in every frame.
                        if self.call(lua, f, args) {
                            self.disconnect(&conn);
                        }
                    }
                    Target::Wake(t) => {
                        self.resume(t, args);
                    }
                },
                Job::Resume(t, args) => {
                    self.resume(&t, args);
                }
            }
        }
    }

    /// Wake the task.wait and task.delay calls whose time has come.
    pub fn wake_timers(&self) {
        let now = self.time.get();
        let mut q = self.queue.borrow_mut();
        let q = &mut *q;
        // Tolerance: 0.1 and 3 * (1/30) are not exactly equal in binary.
        let limit = (now + 1e-6).to_bits();
        while let Some(entry) = q.timers.first_entry()
            && entry.key().0 <= limit
        {
            let t = entry.remove();
            let args = t.args.unwrap_or_else(|| {
                MultiValue::from_vec(vec![mlua::Value::Number(now - t.started)])
            });
            q.jobs.push_back(Job::Resume(t.thread, args));
        }
    }

    pub fn run_bindings(&self, lua: &Lua, dt: f64) {
        let list: Vec<Function> = self
            .queue
            .borrow()
            .bindings
            .iter()
            .map(|b| b.callback.clone())
            .collect();
        for f in list {
            let args = MultiValue::from_vec(vec![mlua::Value::Number(dt)]);
            if self.call(lua, &f, args) {
                let bindings = &mut self.queue.borrow_mut().bindings;
                bindings.retain(|b| b.callback != f);
            }
            self.drain(lua);
        }
    }
}

pub struct Signal {
    source: Id,
    event: String,
}

pub fn signal(lua: &Lua, source: Id, event: impl Into<String>) -> mlua::Result<mlua::Value> {
    Ok(mlua::Value::UserData(lua.create_userdata(Signal {
        source,
        event: event.into(),
    })?))
}

struct Connection(Rc<Conn>);

impl UserData for Signal {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "RBXScriptSignal");
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        for (name, once) in [
            ("Connect", false),
            ("connect", false),
            ("ConnectParallel", false),
            ("Once", true),
        ] {
            m.add_method(name, move |lua, s, f: mlua::Value| {
                let mlua::Value::Function(f) = f else {
                    return Err(crate::types::wrong(&f, "function"));
                };
                let source = (s.source, s.event.clone());
                Ok(Connection(state(lua).connect(
                    source,
                    Target::Call(f),
                    once,
                )))
            });
        }
        // Called from the `Wait` wrapper in the prelude, which then yields.
        m.add_method("_wake", |lua, s, t: Thread| {
            let source = (s.source, s.event.clone());
            state(lua).connect(source, Target::Wake(t), true);
            Ok(())
        });
        m.add_meta_method(MetaMethod::Index, |lua, s, key: String| {
            match key.as_str() {
                "Wait" | "wait" => state(lua).helpers.borrow().get::<mlua::Value>("signalWait"),
                _ => Err(mlua::Error::runtime(format!(
                    "'{key}' is not a member of the signal {}. Available: Connect, Once, Wait",
                    s.event
                ))),
            }
        });
        m.add_meta_method(MetaMethod::ToString, |_, s, ()| {
            Ok(format!("Signal {}", s.event))
        });
    }
}

impl UserData for Connection {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "RBXScriptConnection");
        f.add_field_method_get("Connected", |_, c| Ok(c.0.connected.get()));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        for name in ["Disconnect", "disconnect"] {
            m.add_method(name, |lua, c, ()| {
                state(lua).disconnect(&c.0);
                Ok(())
            });
        }
    }
}

pub fn install(lua: &Lua, r: &Table) -> mlua::Result<()> {
    r.set(
        "resume",
        lua.create_function(|lua, (t, args): (Thread, MultiValue)| {
            state(lua).resume(&t, args);
            Ok(())
        })?,
    )?;
    r.set(
        "defer",
        lua.create_function(|lua, (t, args): (Thread, MultiValue)| {
            state(lua).defer(t, args);
            Ok(())
        })?,
    )?;
    r.set(
        "timer",
        lua.create_function(
            |lua, (thread, seconds, delay, args): (Thread, f64, bool, MultiValue)| {
                let st = state(lua);
                let started = st.time.get();
                // max also turns NaN into 0.
                let at = started + seconds.max(0.0);
                let mut q = st.queue.borrow_mut();
                q.serial += 1;
                let key = (at.to_bits(), q.serial);
                q.timers.insert(
                    key,
                    Timer {
                        thread,
                        started,
                        args: delay.then_some(args),
                    },
                );
                Ok(())
            },
        )?,
    )?;
    r.set(
        "fire",
        lua.create_function(|lua, (id, event, args): (I, String, MultiValue)| {
            state(lua).fire(id.0, &event, || Ok(args))
        })?,
    )?;
    r.set(
        "signal",
        lua.create_function(|lua, (id, event): (I, String)| signal(lua, id.0, event))?,
    )?;
    r.set(
        "bind",
        lua.create_function(
            |lua, (_, name, priority, callback): (I, String, mlua::Value, Function)| {
                let priority = match &priority {
                    mlua::Value::UserData(u) => u.borrow::<crate::types::E>()?.0.value as f64,
                    v => crate::types::number(v).ok_or_else(|| crate::types::wrong(v, "number"))?,
                };
                let st = state(lua);
                let mut q = st.queue.borrow_mut();
                let at = q.bindings.partition_point(|b| b.priority <= priority);
                q.bindings.insert(
                    at,
                    Binding {
                        priority,
                        name,
                        callback,
                    },
                );
                Ok(())
            },
        )?,
    )?;
    r.set(
        "unbind",
        lua.create_function(|lua, (_, name): (I, String)| {
            state(lua)
                .queue
                .borrow_mut()
                .bindings
                .retain(|b| b.name != name);
            Ok(())
        })?,
    )?;
    Ok(())
}
