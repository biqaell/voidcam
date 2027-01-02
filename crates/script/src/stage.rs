//! Script loading, `require`, virtual time, output, and the `Stage` global.

use crate::instance::I;
use crate::types::{V2, V3};
use crate::{EPOCH, State, errors, fail, state};
use mlua::chunk::ChunkMode;
use mlua::{Function, Lua, Table};
use std::path::{Path, PathBuf};
use voidcam_core::Id;
use voidcam_core::Value;

const MAX_SOURCE: u64 = 8 << 20;

/// Load code with its own globals: `script`, `require`, and global variables do not leak between
/// scripts.
pub fn load_chunk(
    lua: &Lua,
    name: &str,
    source: &str,
    script: Id,
    folder: PathBuf,
) -> mlua::Result<Function> {
    // Editors on Windows often save UTF-8 with a BOM.
    let source = source.trim_start_matches('\u{feff}');
    // The Luau compiler calls the built-in pcall directly and bypasses the version in the prelude,
    // unless the code itself appears to assign that global. Written on the first line: line numbers
    // stay the same.
    let source = format!("if false then pcall, xpcall = pcall, xpcall end {source}");
    let name = format!("@{name}");
    let loader = lua.create_function(move |lua, ()| {
        let g = lua.globals();
        g.set("script", I(script))?;
        let make: Function = state(lua).helpers.borrow().get("makeRequire")?;
        g.set(
            "require",
            make.call::<Function>(folder.to_string_lossy().into_owned())?,
        )?;
        lua.load(source.as_str())
            .set_name(name.as_str())
            .set_mode(ChunkMode::Text)
            .into_function()
    })?;
    // A chunk is bound to the global table of the thread that loads it.
    let thread = lua.create_thread(loader)?;
    thread.sandbox()?;
    thread.resume(())
}

/// Find a module: (cache key, name for messages, function). The function is empty when it is
/// already loaded.
type Module = (String, String, Function);

fn find_module(lua: &Lua, (folder, target): (String, mlua::Value)) -> mlua::Result<Module> {
    let st = state(lua);
    if let mlua::Value::String(path) = &target {
        let (base, path) = (PathBuf::from(folder), path.to_string_lossy());
        let (file, clean) = locate_module(&st, &base, &path)?;
        if file.metadata().is_ok_and(|m| m.len() > MAX_SOURCE) {
            return Err(fail(format!("Module '{path}' is too large")));
        }
        let source = std::fs::read_to_string(&file)
            .map_err(|e| fail(format!("Module '{path}' could not be read: {e}")))?;
        let name = clean.to_string_lossy().replace('\\', "/");
        let script = st.shared.borrow_mut().dom.create("ModuleScript");
        if let Some(i) = st.shared.borrow_mut().dom.get_mut(script) {
            i.name = clean
                .file_stem()
                .map_or_else(|| name.clone(), |s| s.to_string_lossy().into_owned());
        }
        let parent = clean.parent().unwrap_or(Path::new("")).to_path_buf();
        let f = load_chunk(lua, &name, &source, script, parent)?;
        return Ok((format!("file:{}", name.to_lowercase()), name, f));
    }
    let id = <I as mlua::FromLua>::from_lua(target.clone(), lua)
        .map_err(|_| crate::types::wrong(&target, "ModuleScript or a file path"))?
        .0;
    if st.class_of(id)? != "ModuleScript" {
        return Err(fail(format!(
            "require needs a ModuleScript, got {}",
            st.label(id)
        )));
    }
    let (name, source) = {
        let dom = &st.shared.borrow().dom;
        (dom.full_name(id), dom.text(id, "Source").to_string())
    };
    let f = load_chunk(lua, &name, &source, id, PathBuf::new())?;
    Ok((format!("id:{}", id.0), name, f))
}

/// The cache key without loading the code, so that repeated `require` calls stay cheap.
fn module_key(lua: &Lua, (folder, target): (String, mlua::Value)) -> mlua::Result<Option<String>> {
    match &target {
        mlua::Value::String(path) => {
            let (_, clean) =
                locate_module(&state(lua), Path::new(&folder), &path.to_string_lossy())?;
            Ok(Some(format!(
                "file:{}",
                clean.to_string_lossy().replace('\\', "/").to_lowercase()
            )))
        }
        mlua::Value::UserData(_) => Ok(Some(format!(
            "id:{}",
            <I as mlua::FromLua>::from_lua(target, lua)?.0.0
        ))),
        _ => Ok(None),
    }
}

fn locate_module(st: &State, base: &Path, path: &str) -> mlua::Result<(PathBuf, PathBuf)> {
    let mut first = None;
    for suffix in ["", ".luau", ".lua", "/init.luau", "/init.lua"] {
        let text = format!("{path}{suffix}");
        if suffix.is_empty() && !(path.ends_with(".luau") || path.ends_with(".lua")) {
            continue;
        }
        match st.resolve_in(base, &text) {
            Ok(file) => return Ok((file, crate::assets::clean_path(base, &text).map_err(fail)?)),
            Err(e) => first = first.or(Some(e)),
        }
    }
    Err(first.unwrap_or_else(|| fail(format!("Module '{path}' not found"))))
}

fn import(lua: &Lua, path: String) -> mlua::Result<I> {
    let st = state(lua);
    let file = st.resolve_file(&path)?;
    let kind = file
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match kind.as_str() {
        "glb" | "gltf" | "rbxm" | "rbxmx" => {}
        "rbxl" | "rbxlx" => {
            return Err(fail(format!(
                "'{path}' is a place, not a model. Open it directly as a scene (voidcam check {path}), or save the model from Studio as .rbxm"
            )));
        }
        _ => {
            return Err(fail(format!(
                "Stage:Import does not recognize '{path}'. Supported: .glb .gltf .rbxm .rbxmx"
            )));
        }
    }
    let loaded = {
        let shared = &mut *st.shared.borrow_mut();
        voidcam_io::load(&file, &mut shared.dom, &mut shared.assets).map_err(fail)?
    };
    for w in loaded.warnings {
        st.warn_once(w);
    }
    let all: Vec<_> = {
        let dom = &st.shared.borrow().dom;
        let inside = |r: &Id| [vec![*r], dom.descendants(*r)].concat();
        loaded.roots.iter().flat_map(inside).collect()
    };
    st.check_ignored(&all);
    let dom = &mut st.shared.borrow_mut().dom;
    if let [only] = loaded.roots[..]
        && dom.try_get(only).is_some_and(|i| i.class == "Model")
    {
        return Ok(I(only));
    }
    let model = dom.create("Model");
    if let Some(i) = dom.get_mut(model) {
        i.name = file
            .file_stem()
            .map_or_else(|| "Model".into(), |s| s.to_string_lossy().into_owned());
    }
    for root in loaded.roots {
        dom.set_parent(root, Some(model)).map_err(fail)?;
    }
    Ok(I(model))
}

pub fn install(lua: &Lua, r: &Table) -> mlua::Result<()> {
    r.set("findModule", lua.create_function(find_module)?)?;
    r.set("moduleKey", lua.create_function(module_key)?)?;
    r.set("import", lua.create_function(import)?)?;
    r.set(
        "inputObject",
        lua.create_function(
            |lua,
             (device, key, phase, V3(position), V3(delta)): (
                mlua::Value,
                mlua::Value,
                mlua::Value,
                V3,
                V3,
            )| {
                let device = crate::types::enum_from(&device, "UserInputType")?;
                let key = crate::types::enum_from(&key, "KeyCode")?;
                let phase = crate::types::enum_from(&phase, "UserInputState")?;
                let st = state(lua);
                st.count_new(1)?;
                let id = {
                    let dom = &mut st.shared.borrow_mut().dom;
                    let id = dom.create("InputObject");
                    dom.set(id, "UserInputType", Value::Enum(device));
                    dom.set(id, "KeyCode", Value::Enum(key));
                    dom.set(id, "UserInputState", Value::Enum(phase));
                    dom.set(id, "Position", Value::Vector3(position));
                    dom.set(id, "Delta", Value::Vector3(delta));
                    id
                };
                let input = st.instance(lua, id)?;
                // Unparented input snapshots are only retained by the event queue or scripts.
                st.dying.borrow_mut().insert(id);
                Ok(input)
            },
        )?,
    )?;
    r.set(
        "time",
        lua.create_function(|lua, ()| Ok(state(lua).time.get()))?,
    )?;
    r.set("epoch", EPOCH)?;
    r.set(
        "makePlayer",
        lua.create_function(
            |lua, (I(service), name, user_id, local): (I, String, i32, bool)| {
                let st = state(lua);
                st.count_new(1)?;
                let id = {
                    let dom = &mut st.shared.borrow_mut().dom;
                    let id = dom.create("Player");
                    dom.get_mut(id).expect("new instance").name = name;
                    dom.set(id, "UserId", Value::Number(f64::from(user_id)));
                    if local {
                        dom.set(service, "LocalPlayer", Value::Ref(Some(id)));
                    }
                    id
                };
                st.reparent(lua, id, Some(service))?;
                st.instance(lua, id)
            },
        )?,
    )?;
    r.set(
        "clearLocalPlayer",
        lua.create_function(|lua, I(service): I| {
            state(lua)
                .shared
                .borrow_mut()
                .dom
                .set(service, "LocalPlayer", Value::Ref(None));
            Ok(())
        })?,
    )?;
    r.set("fps", state(lua).options.fps)?;
    r.set("size", V2(crate::screen(&state(lua).options)))?;
    r.set(
        "getDuration",
        lua.create_function(|lua, ()| Ok(state(lua).duration.get()))?,
    )?;
    r.set(
        "setDuration",
        lua.create_function(|lua, seconds: Option<f64>| {
            if seconds.is_some_and(|s| !(s.is_finite() && s > 0.0)) {
                return Err(fail(
                    "Stage.Duration must be a number of seconds greater than 0, or nil",
                ));
            }
            state(lua).duration.set(seconds);
            Ok(())
        })?,
    )?;
    r.set(
        "finish",
        lua.create_function(|lua, ()| {
            state(lua).finished.set(true);
            Ok(())
        })?,
    )?;
    r.set(
        "print",
        lua.create_function(|lua, line: mlua::LuaString| {
            state(lua).print(line.to_string_lossy());
            Ok(())
        })?,
    )?;
    r.set(
        "warnOnce",
        lua.create_function(|lua, line: String| {
            state(lua).warn_once(line);
            Ok(())
        })?,
    )?;
    r.set(
        "debris",
        lua.create_function(|lua, (i, seconds): (I, f64)| {
            let st = state(lua);
            st.debris
                .borrow_mut()
                .push((st.time.get() + seconds.max(0.0), i.0));
            Ok(())
        })?,
    )?;
    // Errors from Rust are userdata; Roblox scripts expect text that can be joined with "..".
    r.set(
        "fixError",
        lua.create_function(|lua, (e, trace): (mlua::Value, String)| match &e {
            mlua::Value::Error(inner) => Ok(mlua::Value::String(
                lua.create_string(errors::describe(inner))?,
            )),
            mlua::Value::String(s) if s.to_string_lossy().starts_with(errors::PRELUDE) => Ok(
                mlua::Value::String(
                    lua.create_string(errors::locate(&s.to_string_lossy(), &trace))?,
                ),
            ),
            _ => Ok(e),
        })?,
    )?;
    r.set(
        "report",
        lua.create_function(|lua, message: String| {
            state(lua).report_text(message);
            Ok(())
        })?,
    )?;
    Ok(())
}
