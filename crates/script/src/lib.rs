//! A Luau runtime with a Roblox-style API. `Dom` is the single source of truth; the `Instance`
//! userdata only holds an `Id`.

mod anim;
mod assets;
mod cframe;
mod constructors;
mod ease;
mod errors;
mod instance;
mod mesh;
mod meta;
mod raycast;
mod region;
mod scale;
mod sched;
mod sound;
mod stage;
mod synth;
mod tree;
mod triangle_cast;
mod types;
mod virtuals;
mod watch;

#[cfg(test)]
mod tests;

use instance::{I, Member};
use mlua::{IntoLuaMulti, Lua, LuaOptions, MultiValue, StdLib, Table};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use voidcam_core::glam::Vec2;
use voidcam_core::{Assets, Dom, Error, Id, Result, SoundCue, Value};

/// The scene state other crates read between two `step` calls.
pub struct Shared {
    pub dom: Dom,
    pub assets: Assets,
    pub sounds: Vec<SoundCue>,
    /// The project folder; scripts cannot read anything outside it.
    pub folder: PathBuf,
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub fps: u32,
    pub size: (u32, u32),
}

const MEMORY_LIMIT: usize = 512 << 20;
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// The contents of `Dom` are outside Luau's memory limit, so their number is limited separately.
const MAX_INSTANCES: usize = if cfg!(test) { 5_000 } else { 500_000 };
const MAX_OUTPUT: usize = 5_000;
const MAX_LINE: usize = 10_000;
const MAX_ERRORS: usize = 50;
/// Warnings from this tool itself; separate from `MAX_OUTPUT` so they are not drowned out by print.
const MAX_WARNINGS: usize = 1_000;
/// How many times the time limit may be exceeded before the scene is stopped.
const MAX_TIMEOUTS: u32 = 3;
/// Meshes made by scripts are outside Luau's GC accounting; garbage is cleaned up every so many
/// bytes.
const MESH_GROWTH: usize = if cfg!(test) { 4 } else { 64 } << 20;
/// 1 January 2024 UTC: the fixed date on which every scene starts.
const EPOCH: f64 = 1_704_067_200.0;

pub(crate) struct State {
    shared: Rc<RefCell<Shared>>,
    options: Options,
    time: Cell<f64>,
    /// `Stage.Duration`; empty means waiting for `Stage:Finish()`.
    duration: Cell<Option<f64>>,
    finished: Cell<bool>,
    watch: watch::Watch,
    queue: RefCell<sched::Queue>,
    motion: RefCell<anim::Motion>,
    sounds: RefCell<sound::Sounds>,
    ray_skin: RefCell<voidcam_sim::Skinning>,
    synth: synth::Made,
    debris: RefCell<Vec<(f64, Id)>>,
    /// A weak table id -> userdata, so that the same instance is always the same object.
    instances: Table,
    trash: Rc<RefCell<Vec<Id>>>,
    dying: RefCell<HashSet<Id>>,
    members: RefCell<HashMap<String, HashMap<String, Member>>>,
    enums: RefCell<HashMap<String, HashMap<String, mlua::AnyUserData>>>,
    methods: RefCell<Table>,
    helpers: RefCell<Table>,
    output: RefCell<Vec<String>>,
    /// print and warn lines since the start of the scene.
    printed: Cell<usize>,
    /// Instances made by scripts that are still in `Dom`.
    live: Cell<usize>,
    /// The number of the next `edit:` asset key.
    edits: Cell<u32>,
    /// Mesh bytes created since the last GC.
    grown: Cell<usize>,
    timeouts: Cell<u32>,
    /// Scripts and Sounds that were started automatically; each only once.
    started: RefCell<HashSet<Id>>,
    errors: RefCell<Vec<String>>,
    warned: RefCell<HashSet<String>>,
}

pub(crate) fn state(lua: &Lua) -> Rc<State> {
    lua.app_data_ref::<Rc<State>>()
        .expect("State is installed in Runtime::new")
        .clone()
}

pub(crate) fn fail(message: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(message)
}

impl State {
    /// Count `count` new instances from a script, or refuse when there are too many.
    fn count_new(&self, count: usize) -> mlua::Result<()> {
        let live = self.live.get() + count;
        if live > MAX_INSTANCES {
            return Err(fail(format!(
                "Too many instances (more than {MAX_INSTANCES}). Call Destroy on the ones you no longer use"
            )));
        }
        self.live.set(live);
        Ok(())
    }

    fn print(&self, mut line: String) {
        if let Some((cut, _)) = line.char_indices().nth(MAX_LINE) {
            line.truncate(cut);
            line.push_str("...");
        }
        let count = self.printed.replace(self.printed.get().saturating_add(1));
        let mut out = self.output.borrow_mut();
        match count.cmp(&MAX_OUTPUT) {
            std::cmp::Ordering::Less => out.push(line),
            std::cmp::Ordering::Equal => out.push(format!(
                "(output cut off after {MAX_OUTPUT} lines for the whole scene)"
            )),
            std::cmp::Ordering::Greater => {}
        }
    }

    fn warn_once(&self, message: String) {
        let mut warned = self.warned.borrow_mut();
        if warned.len() < MAX_WARNINGS && !warned.contains(&message) {
            self.output
                .borrow_mut()
                .push(format!("[warning] {message}"));
            warned.insert(message);
        }
    }

    /// Record a new mesh of `bytes`, and drop meshes no longer held once there are many.
    fn grew(&self, lua: &Lua, bytes: usize) -> mlua::Result<()> {
        let total = self.grown.get() + bytes;
        if total < MESH_GROWTH {
            self.grown.set(total);
            return Ok(());
        }
        self.grown.set(0);
        lua.gc_collect()
    }

    /// Start active Scripts and `Playing` Sounds as soon as they are inside the scene, as in
    /// Roblox.
    fn activate(&self, lua: &Lua, ids: &[Id]) {
        let mut scripts = vec![];
        let mut sounds = vec![];
        {
            let dom = &self.shared.borrow().dom;
            // The contents of storage never run by themselves in Roblox.
            let stored = |id: Id| {
                std::iter::successors(Some(id), |i| dom.get(*i).parent).any(|i| {
                    matches!(
                        dom.get(i).class.as_str(),
                        "ReplicatedStorage" | "ServerStorage" | "StarterPack" | "MaterialService"
                    )
                })
            };
            for id in ids.iter().copied() {
                let Some(i) = dom.try_get(id) else { continue };
                let list = match i.class.as_str() {
                    "Script" | "LocalScript"
                        if !dom.bool(id, "Disabled", false)
                            && dom.bool(id, "Enabled", true)
                            && !dom.text(id, "Source").is_empty() =>
                    {
                        &mut scripts
                    }
                    "Sound" if dom.bool(id, "Playing", false) => &mut sounds,
                    _ => continue,
                };
                if dom.is_descendant(id, dom.root())
                    && !stored(id)
                    && self.started.borrow_mut().insert(id)
                {
                    list.push((id, dom.full_name(id), dom.text(id, "Source").to_string()));
                }
            }
        }
        for (id, ..) in sounds {
            if let Err(e) = self.play_sound(id, false) {
                self.warn_once(format!(
                    "{} makes no sound: {}",
                    self.label(id),
                    errors::message(&e)
                ));
            }
        }
        for (id, name, source) in scripts {
            let thread = stage::load_chunk(lua, &name, &source, id, PathBuf::new())
                .and_then(|f| lua.create_thread(f));
            match thread {
                Ok(thread) => self.defer(thread, MultiValue::new()),
                Err(e) => self.report(&e),
            }
        }
    }

    /// Warn about properties set in a file that have no effect in this tool.
    fn check_ignored(&self, ids: &[Id]) {
        let mut lists: HashMap<String, Vec<(&'static str, &'static str)>> = HashMap::new();
        let mut found = vec![];
        {
            let dom = &self.shared.borrow().dom;
            for i in ids.iter().filter_map(|id| dom.try_get(*id)) {
                if !lists.contains_key(&i.class) {
                    lists.insert(i.class.clone(), meta::ignored(&i.class).collect());
                }
                for (name, hint) in &lists[&i.class] {
                    let Some(value) = i.props.get(*name) else {
                        continue;
                    };
                    let empty = matches!(value, Value::String(s) if s.is_empty());
                    if !empty && meta::prop(&i.class, name).is_none_or(|p| p.default != *value) {
                        found.push(meta::ignored_message(&i.class, name, hint));
                    }
                }
            }
        }
        found.into_iter().for_each(|m| self.warn_once(m));
    }

    fn report(&self, e: &mlua::Error) {
        self.report_text(errors::describe(e));
    }

    fn report_text(&self, message: String) {
        let mut list = self.errors.borrow_mut();
        if list.len() < MAX_ERRORS && !list.contains(&message) {
            list.push(message);
        }
    }

    fn take_errors(&self) -> Result<()> {
        let list = std::mem::take(&mut *self.errors.borrow_mut());
        if list.is_empty() {
            Ok(())
        } else {
            Err(Error::new(list.join("\n")))
        }
    }
}

pub struct Runtime {
    lua: Lua,
    state: Rc<State>,
}

impl Runtime {
    pub fn new(shared: Rc<RefCell<Shared>>, options: Options) -> Result<Self> {
        Self::build(shared, options).map_err(|e| Error::new(errors::describe(&e)))
    }

    fn build(shared: Rc<RefCell<Shared>>, options: Options) -> mlua::Result<Self> {
        if options.fps == 0 || options.size.0 == 0 || options.size.1 == 0 {
            return Err(fail("Video size and fps must be greater than 0"));
        }
        // Any other value for `catch_rust_panics` replaces pcall with a version that cannot yield.
        let lua = Lua::new_with(StdLib::ALL_SAFE, LuaOptions::new().catch_rust_panics(true))?;
        lua.set_memory_limit(MEMORY_LIMIT)?;
        // The compiler freezes chains such as `workspace.Gravity` at their value when the code is
        // loaded, except for the globals named here: all those whose contents can change.
        lua.set_compiler(mlua::chunk::Compiler::new().set_mutable_globals([
            "game",
            "Game",
            "workspace",
            "Workspace",
            "script",
            "shared",
            "_G",
            "Stage",
        ]));
        let instances = lua.create_table()?;
        let weak = lua.create_table()?;
        weak.set("__mode", "v")?;
        instances.set_metatable(Some(weak))?;
        let state = Rc::new(State {
            shared,
            options,
            time: Cell::new(0.0),
            duration: Cell::new(None),
            finished: Cell::new(false),
            watch: watch::Watch::new(&lua, TIME_LIMIT),
            queue: RefCell::default(),
            motion: RefCell::default(),
            sounds: RefCell::default(),
            ray_skin: RefCell::default(),
            synth: synth::Made::default(),
            debris: RefCell::default(),
            instances,
            trash: Rc::default(),
            dying: RefCell::default(),
            members: RefCell::default(),
            enums: RefCell::default(),
            methods: RefCell::new(lua.create_table()?),
            helpers: RefCell::new(lua.create_table()?),
            output: RefCell::default(),
            printed: Cell::new(0),
            live: Cell::new(0),
            edits: Cell::new(0),
            grown: Cell::new(0),
            timeouts: Cell::new(0),
            started: RefCell::default(),
            errors: RefCell::default(),
            warned: RefCell::default(),
        });
        lua.set_app_data(state.clone());

        let r = lua.create_table()?;
        constructors::install(&lua)?;
        cframe::install(&lua)?;
        region::install(&lua)?;
        ease::install(&lua, &r)?;
        tree::install(&lua, &r)?;
        raycast::install(&lua, &r)?;
        virtuals::install(&lua, &r)?;
        sched::install(&lua, &r)?;
        anim::install(&lua, &r)?;
        sound::install(&lua, &r)?;
        mesh::install(&lua)?;
        synth::install(&lua)?;
        stage::install(&lua, &r)?;
        r.set(
            "inputPrelude",
            lua.load(include_str!("input.luau")).into_function()?,
        )?;
        r.set(
            "playersPrelude",
            lua.load(include_str!("players.luau")).into_function()?,
        )?;

        r.set(
            "vectorMeta",
            lua.create_function(|lua, meta: Table| {
                lua.set_type_metatable::<mlua::Vector>(Some(meta));
                Ok(())
            })?,
        )?;

        // The camera always exists, as in Roblox.
        let workspace = {
            let dom = &mut state.shared.borrow_mut().dom;
            let workspace = dom.service("Workspace");
            let terrain = if let Some(id) = dom.child_of_class(workspace, "Terrain") {
                id
            } else {
                let id = dom.create("Terrain");
                dom.set_parent(id, Some(workspace)).map_err(fail)?;
                id
            };
            dom.set(workspace, "Terrain", Value::Ref(Some(terrain)));
            if dom.reference(workspace, "CurrentCamera").is_none() {
                let camera = dom.child_of_class(workspace, "Camera").unwrap_or_else(|| {
                    let camera = dom.create("Camera");
                    virtuals::seed(dom, camera, "Camera");
                    camera
                });
                dom.set_parent(camera, Some(workspace)).map_err(fail)?;
                dom.set(workspace, "CurrentCamera", Value::Ref(Some(camera)));
            }
            workspace
        };
        let root = state.shared.borrow().dom.root();
        let g = lua.globals();
        for name in ["game", "Game"] {
            g.set(name, I(root))?;
        }
        for name in ["workspace", "Workspace"] {
            g.set(name, I(workspace))?;
        }
        let (methods, helpers): (Table, Table) = lua
            .load(include_str!("prelude.luau"))
            .set_name(format!("={}", errors::PRELUDE))
            .call(&r)?;
        let chunks: Table = lua.load(include_str!("voxel_field.luau")).eval()?;
        let terrain: mlua::Function = lua.load(include_str!("terrain.luau")).eval()?;
        let expanded: mlua::Function = lua.load(include_str!("expanded_terrain.luau")).eval()?;
        let (terrain, import_grid): (Table, mlua::Function) =
            terrain.call((chunks.clone(), expanded))?;
        methods.set("Terrain", terrain)?;
        g.set("TerrainChunks", chunks)?;
        *state.methods.borrow_mut() = methods;
        *state.helpers.borrow_mut() = helpers;
        let timeline: mlua::Value = lua
            .load(include_str!("timeline.luau"))
            .set_name(format!("={}", errors::PRELUDE))
            .call(&r)?;
        g.set("Timeline", timeline)?;
        let terrain_id = state.shared.borrow().dom.reference(workspace, "Terrain");
        if let Some(id) = terrain_id {
            let grid = {
                let assets = &mut state.shared.borrow_mut().assets;
                if let Some(blobs) = assets.expanded_grids.remove(&id) {
                    let entries = lua.create_table()?;
                    for (key, data) in blobs {
                        entries.set(key, lua.create_string(data)?)?;
                    }
                    mlua::Value::Table(entries)
                } else if let Some(bytes) = assets.smooth_grids.remove(&id) {
                    mlua::Value::String(lua.create_string(bytes)?)
                } else {
                    mlua::Value::Nil
                }
            };
            if !grid.is_nil()
                && let Err(error) = import_grid.call::<()>((I(id), grid))
            {
                state.warn_once(format!(
                    "Terrain voxels could not be loaded: {}",
                    errors::describe(&error)
                ));
            }
        }
        lua.sandbox(true)?;
        // Created after the sandbox so they stay writable, like `_G` and `shared` in Roblox.
        for name in ["_G", "shared"] {
            lua.globals().set(name, lua.create_table()?)?;
        }
        Ok(Self { lua, state })
    }

    /// Run a script up to its first yield. `name` is its path relative to the project folder.
    pub fn run(&mut self, name: &str, source: &str) -> Result<()> {
        let folder = std::path::Path::new(name)
            .parent()
            .unwrap_or(std::path::Path::new(""))
            .to_path_buf();
        let script = {
            let dom = &mut self.state.shared.borrow_mut().dom;
            let id = dom.create("LocalScript");
            if let Some(i) = dom.get_mut(id) {
                i.name = std::path::Path::new(name)
                    .file_stem()
                    .map_or_else(|| name.into(), |s| s.to_string_lossy().into_owned());
            }
            id
        };
        let thread = stage::load_chunk(&self.lua, name, source, script, folder)
            .and_then(|f| self.lua.create_thread(f));
        match thread {
            Ok(thread) => {
                self.state.resume(&thread, MultiValue::new());
            }
            Err(e) => self.state.report(&e),
        }
        self.finish_run()
    }

    /// Run the active Scripts and LocalScripts of a loaded place, and play its `Playing` Sounds.
    /// One failing script does not stop the others; all errors are reported together.
    pub fn run_dom_scripts(&mut self) -> Result<()> {
        let all = {
            let dom = &self.state.shared.borrow().dom;
            dom.descendants(dom.root())
        };
        self.state.check_ignored(&all);
        self.state.activate(&self.lua, &all);
        self.finish_run()
    }

    fn finish_run(&self) -> Result<()> {
        self.state.drain(&self.lua);
        if let Err(e) = self.state.step_sounds() {
            self.state.report(&e);
        }
        self.state.take_errors()
    }

    /// Advance the scene to second `time`. `false` = the scene has finished and this frame need not
    /// be drawn. `Err` holds all script errors in this frame; the scene may still continue.
    pub fn step(&mut self, time: f64, dt: f64) -> Result<bool> {
        if !(time.is_finite() && time >= 0.0 && dt.is_finite() && dt >= 0.0) {
            return Err(Error::new(format!("Invalid frame time: {time}, {dt}")));
        }
        let st = &self.state;
        let over =
            |st: &State| st.finished.get() || st.duration.get().is_some_and(|d| time >= d - 1e-6);
        // Animations advance by the time that has really passed: 0 for the first frame at second 0.
        let passed = (time - st.time.replace(time)).max(0.0);
        if over(st) {
            return Ok(false);
        }
        if let Err(e) = self.frame(dt, passed) {
            st.report(&e);
        }
        st.take_errors()?;
        Ok(!over(st))
    }

    fn frame(&self, dt: f64, passed: f64) -> mlua::Result<()> {
        let (st, lua) = (&self.state, &self.lua);
        st.sweep()?;
        st.settle_loading()?;
        let due: Vec<Id> = {
            let mut list = st.debris.borrow_mut();
            let due = list
                .iter()
                .filter(|(at, _)| *at <= st.time.get() + 1e-6)
                .map(|d| d.1)
                .collect();
            list.retain(|(at, _)| *at > st.time.get() + 1e-6);
            due
        };
        for id in due {
            st.destroy(lua, id)?;
        }
        st.step_motion(lua, passed);
        st.drain(lua);
        let service = st.find_service("RunService");
        let emit = |name: &str, with_time: bool| -> mlua::Result<()> {
            if let Some(id) = service {
                st.fire(id, name, || {
                    if with_time {
                        (st.time.get(), dt).into_lua_multi(lua)
                    } else {
                        dt.into_lua_multi(lua)
                    }
                })?;
                st.drain(lua);
            }
            Ok(())
        };
        emit("PreAnimation", false)?;
        emit("PreSimulation", false)?;
        emit("Stepped", true)?;
        st.wake_timers();
        st.drain(lua);
        emit("PostSimulation", false)?;
        emit("Heartbeat", false)?;
        // Render last, so that a camera following an object does not lag one frame behind.
        st.run_bindings(lua, dt);
        emit("PreRender", false)?;
        emit("RenderStepped", false)?;
        st.step_sounds()?;
        st.drain(lua);
        Ok(())
    }

    /// The `Stage.Duration` a script set; `None` = the scene waits for `Stage:Finish()`.
    pub fn duration(&self) -> Option<f64> {
        self.state.duration.get()
    }

    /// print/warn output since the last call.
    pub fn take_output(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.state.output.borrow_mut())
    }

    #[cfg(test)]
    fn set_time_limit(&self, limit: Duration) {
        self.state.watch.set_limit(limit);
    }
}

pub(crate) fn screen(options: &Options) -> Vec2 {
    Vec2::new(options.size.0 as f32, options.size.1 as f32)
}
