//! Roblox places and models, both XML and binary.

use crate::{Loaded, Warnings, extension, folder, glb, inside, key_path, load_image, props, read};
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_reflection::DataType;
use rbx_types::{Attributes, Ref, Tags, Variant};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use voidcam_core::{Assets, Dom, Error, Id, Result, Value, is_data_map};

/// The XML reader and writer recurse once per level; see `roomy`.
const MAX_DEPTH: usize = 400;
const MAX_CHUNK: usize = 512 << 20;

fn is_place(path: &Path) -> bool {
    matches!(extension(path).as_str(), "rbxl" | "rbxlx")
}

pub fn load(path: &Path, dom: &mut Dom, assets: &mut Assets) -> Result<Loaded> {
    let file = decode(&read(path)?)
        .map_err(|e| Error::new(format!("{} could not be read: {e}", path.display())))?;
    let mut warn = Warnings::default();
    let mut roots = vec![];
    let mut ids: HashMap<Ref, Id> = HashMap::new();
    let mut order = vec![];
    let mut stack: Vec<(Ref, Option<Id>)> = vec![];
    stack.extend(file.root().children().iter().rev().map(|c| (*c, None)));
    while let Some((at, parent)) = stack.pop() {
        let Some(item) = file.get_by_ref(at) else {
            continue;
        };
        let service = parent.is_none() && is_place(path) && props::is_service(&item.class);
        let id = if service {
            dom.service(&item.class)
        } else {
            let id = dom.create(&item.class);
            dom.set_parent(id, parent)?;
            if parent.is_none() {
                roots.push(id);
            }
            id
        };
        if let Some(i) = dom.get_mut(id) {
            i.name.clone_from(&item.name);
        }
        ids.insert(at, id);
        order.push((at, id));
        stack.extend(item.children().iter().rev().map(|c| (*c, Some(id))));
    }
    for (at, id) in order {
        if let Some(item) = file.get_by_ref(at) {
            if item.class == "Terrain" {
                load_grid(assets, id, item, &mut warn);
            }
            let has_voxels =
                assets.smooth_grids.contains_key(&id) || assets.expanded_grids.contains_key(&id);
            fill(dom, id, item, &ids, &mut warn, has_voxels);
        }
    }
    relink(path, dom, assets, ids.values().copied(), &mut warn);
    Ok(Loaded {
        roots,
        warnings: warn.list,
    })
}

fn load_grid(assets: &mut Assets, id: Id, item: &rbx_dom_weak::Instance, warn: &mut Warnings) {
    const MAX_GRID: usize = 64 << 20;
    if let Some(Variant::AssetContentMap(map)) =
        item.properties.get(&"VoxelGridAssetContentMap".into())
    {
        if map.bundle_asset_id().is_some() {
            warn.once("terrain-bundle", || {
                "Terrain bundle references are not loaded. Export a local place with inline terrain"
                    .into()
            });
        }
        if !map.is_empty() {
            let total = map
                .iter()
                .map(|(_, blob)| AsRef::<[u8]>::as_ref(blob).len())
                .sum::<usize>();
            if total <= MAX_GRID {
                assets.expanded_grids.insert(
                    id,
                    map.iter()
                        .map(|(key, blob)| (key.clone(), AsRef::<[u8]>::as_ref(blob).to_vec()))
                        .collect(),
                );
            } else {
                warn.once("grid-limit", || {
                    "Expanded Terrain exceeds the 64 MiB import budget".into()
                });
            }
            return;
        }
    }
    if let Some(Variant::BinaryString(grid)) = item.properties.get(&"SmoothGrid".into()) {
        let grid: &[u8] = grid.as_ref();
        if (3..=MAX_GRID).contains(&grid.len()) {
            assets.smooth_grids.insert(id, grid.to_vec());
        } else if grid.len() > MAX_GRID {
            warn.once("grid-limit", || {
                "Terrain SmoothGrid exceeds the 64 MiB import budget".into()
            });
        }
    }
}

fn fill(
    dom: &mut Dom,
    id: Id,
    item: &rbx_dom_weak::Instance,
    ids: &HashMap<Ref, Id>,
    warn: &mut Warnings,
    has_voxels: bool,
) {
    let class = item.class.as_str();
    let mut sorted: Vec<_> = item.properties.iter().collect();
    sorted.sort_by_key(|(name, _)| name.as_str());
    let mut corner = None;
    for (name, value) in sorted {
        let name = name.as_str();
        match (name, value) {
            // Collision columns are regenerated from imported cells at runtime.
            ("PhysicsGrid", Variant::BinaryString(_)) if class == "Terrain" && has_voxels => {
                continue;
            }
            ("SmoothGrid", Variant::BinaryString(_))
            | ("VoxelGridAssetContentMap", Variant::AssetContentMap(_))
                if class == "Terrain" =>
            {
                continue;
            }
            ("Attributes", Variant::Attributes(list)) => {
                for (key, value) in list {
                    let Some(v) = props::from_attribute(value) else {
                        skipped(warn, value, class, key);
                        continue;
                    };
                    if let Some(prop) = key.strip_prefix(props::PREFIX) {
                        dom.set(id, prop, v);
                    } else if let Some(i) = dom.get_mut(id) {
                        i.attributes.insert(key.clone(), v);
                    }
                }
                continue;
            }
            ("Tags", Variant::Tags(tags)) => {
                if !tags.is_empty() {
                    let text = tags.iter().collect::<Vec<_>>().join("\n");
                    dom.set(id, name, Value::String(text));
                }
                continue;
            }
            ("WorldPivotData", Variant::OptionalCFrame(_)) => {
                if let Some(v @ Value::CFrame(_)) = props::from_variant(value, None) {
                    dom.set(id, "WorldPivot", v);
                }
                continue;
            }
            (_, Variant::Ref(to)) => {
                dom.set(id, name, Value::Ref(ids.get(to).copied()));
                continue;
            }
            _ => {}
        }
        if let Some((old, v)) = props::unmigrate(class, name, value) {
            if old == "CornerRadius" && corner.replace(value).is_some_and(|c| c != value) {
                warn.once("corner", || {
                    format!("Different UICorner radii per corner are not supported yet; a single radius is used ({})", dom.full_name(id))
                });
            }
            dom.set(id, old, v);
            continue;
        }
        let enum_type = match props::property(class, name).map(|p| &p.data_type) {
            Some(DataType::Enum(ty)) => Some(*ty),
            _ => None,
        };
        match props::from_variant(value, enum_type) {
            Some(Value::Nil) => {}
            Some(v) => dom.set(id, name, v),
            None if props::is_default(class, name, value) => {}
            None => skipped(warn, value, class, name),
        }
    }
}

fn skipped(warn: &mut Warnings, value: &Variant, class: &str, name: &str) {
    // Internal Studio bookkeeping that never affects how things look.
    let empty = match value {
        Variant::UniqueId(_) | Variant::SecurityCapabilities(_) => true,
        Variant::BinaryString(b) => AsRef::<[u8]>::as_ref(b).is_empty(),
        Variant::SharedString(s) => s.data().is_empty(),
        _ => false,
    };
    if !empty {
        let ty = format!("{:?}", value.ty());
        warn.once(&ty, || {
            format!("Properties of type {ty} are not supported yet and are skipped (for example {class}.{name})")
        });
    }
}

fn decode(bytes: &[u8]) -> Result<WeakDom> {
    let binary = bytes.starts_with(b"<roblox!");
    if binary {
        check_chunks(bytes)?;
    } else {
        let depth = xml_depth(bytes);
        if depth > MAX_DEPTH {
            return Err(Error::new(format!(
                "instances nested more than {MAX_DEPTH} levels deep"
            )));
        }
    }
    let parsed = roomy(|| {
        if binary {
            rbx_binary::from_reader(bytes).map_err(|e| e.to_string())
        } else {
            rbx_xml::from_reader_default(bytes).map_err(|e| e.to_string())
        }
    });
    parsed.map_err(|e| Error::new(format!("its content is not a valid Roblox file ({e})")))
}

/// The XML library recurses deeper than the main Windows stack (1 MB) allows, and the binary
/// library still uses `unwrap` on corrupt files. A thread of its own solves both.
fn roomy<T: Send>(work: impl FnOnce() -> Result<T, String> + Send) -> Result<T, String> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(s, work)
            .map_err(|e| e.to_string())?
            .join()
            .unwrap_or_else(|_| Err("its content is corrupt".into()))
    })
}

fn xml_depth(bytes: &[u8]) -> usize {
    let (mut depth, mut most) = (0usize, 0);
    for (i, _) in bytes.iter().enumerate().filter(|(_, b)| **b == b'<') {
        if bytes[i..].starts_with(b"<Item") {
            depth += 1;
            most = most.max(depth);
        } else if bytes[i..].starts_with(b"</Item>") {
            depth = depth.saturating_sub(1);
        }
    }
    most
}

/// The library allocates as much memory as the numbers in the file header say, so those are checked
/// first.
fn check_chunks(bytes: &[u8]) -> Result<()> {
    let broken = || Error::new("its content is corrupt or truncated");
    let number = |at: usize| -> Result<usize> {
        let b = bytes.get(at..at + 4).ok_or_else(broken)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let (types, instances) = (number(16)?, number(20)?);
    let (mut at, mut total) = (32, 0usize);
    while at < bytes.len() {
        let (packed, full) = (number(at + 4)?, number(at + 8)?);
        let stored = if packed == 0 { full } else { packed };
        at += 16 + stored;
        if at > bytes.len() || full > MAX_CHUNK || (1..4).contains(&packed) {
            return Err(broken());
        }
        total += full;
        if bytes[at - 16 - stored..].starts_with(b"END\0") {
            break;
        }
    }
    // Every instance takes at least 4 bytes.
    if types > total || instances > total / 4 {
        return Err(broken());
    }
    Ok(())
}

/// Load the assets this file mentions: GLB files whose keys were written by `save`, and images next
/// to it.
fn relink(
    path: &Path,
    dom: &mut Dom,
    assets: &mut Assets,
    ids: impl Iterator<Item = Id>,
    warn: &mut Warnings,
) {
    let base = folder(path);
    let mut found = vec![];
    for id in ids {
        let item = dom.get(id);
        for (name, value) in &item.props {
            if let Value::String(text) = value
                && !text.is_empty()
                && props::is_content(&item.class, name)
            {
                found.push((id, name.clone(), text.clone()));
            }
        }
    }
    // A fixed order so that warnings are always the same.
    found.sort();
    let mut opened: HashSet<String> = HashSet::new();
    for (id, name, text) in found {
        if let Some((file, part)) = text.strip_prefix("glb:").and_then(|t| t.rsplit_once('#')) {
            let has = |a: &Assets, k: &str| {
                a.meshes.contains_key(k) || a.images.contains_key(k) || a.clips.contains_key(k)
            };
            if has(assets, &text) {
                continue;
            }
            let real = match inside(base, file) {
                Ok(real) => real,
                Err(e) => {
                    warn.once(file, || {
                        format!("Asset \"{text}\" could not be loaded: {e}")
                    });
                    continue;
                }
            };
            if opened.insert(file.into())
                && let Err(e) = glb::load(&real, &mut Dom::default(), assets)
            {
                warn.once(file, || {
                    format!("Asset \"{text}\" could not be loaded: {e}")
                });
            }
            let key = format!("glb:{}#{part}", key_path(&real));
            if has(assets, &key) {
                dom.set(id, &name, Value::String(key));
            } else {
                warn.once(file, || format!("\"{part}\" no longer exists in {file}"));
            }
        } else if matches!(
            extension(Path::new(&text)).as_str(),
            "png" | "jpg" | "jpeg" | "webp"
        ) && let Ok(real) = inside(base, &text)
        {
            let data = is_data_map(&name);
            let shown = format!("{text}{}", if data { "#data" } else { "" });
            if assets.images.contains_key(shown.as_str()) {
                continue;
            }
            match load_image(&real, !data, assets) {
                Ok(key) => {
                    if let Some(image) = assets.images.get(&key).cloned() {
                        assets.images.insert(shown.into(), image);
                    }
                }
                Err(e) => warn.once(&text, || e.0),
            }
        }
    }
}

pub fn save(path: &Path, dom: &Dom, roots: &[Id]) -> Result<Vec<String>> {
    let mut warn = Warnings::default();
    let tops = tops(dom, roots, is_place(path), &mut warn)?;
    let mut file = WeakDom::new(InstanceBuilder::new("DataModel"));
    let top = file.root_ref();

    let mut refs: HashMap<Id, Ref> = HashMap::new();
    let mut order = vec![];
    let mut stack: Vec<(Id, Ref, usize)> = vec![];
    let is_workspace = |id: &Id| dom.get(*id).class == "Workspace";
    let mut workspace = tops.iter().copied().find(is_workspace).map(|_| Ref::new());
    for id in tops.iter().rev() {
        let service = props::is_service(&dom.get(*id).class);
        let parent = if is_place(path) && !service {
            *workspace.get_or_insert_with(|| file.insert(top, InstanceBuilder::new("Workspace")))
        } else {
            top
        };
        stack.push((*id, parent, 1));
    }
    // Workspace must exist before its contents.
    stack.sort_by_key(|(id, ..)| is_workspace(id));
    while let Some((id, parent, depth)) = stack.pop() {
        let item = dom.get(id);
        // Playback state, not scene content.
        if item.class == "AnimationTrack" {
            continue;
        }
        if depth > MAX_DEPTH {
            return Err(Error::new(format!(
                "Instances are nested more than {MAX_DEPTH} levels deep and cannot be saved: {}",
                item.name
            )));
        }
        let mut builder = InstanceBuilder::new(item.class.as_str()).with_name(item.name.as_str());
        if depth == 1 && parent == top && is_workspace(&id) {
            builder = builder.with_referent(workspace.unwrap_or_else(Ref::new));
        }
        let made = file.insert(parent, builder);
        refs.insert(id, made);
        order.push((id, made));
        stack.extend(item.children.iter().rev().map(|c| (*c, made, depth + 1)));
    }

    let base = folder(path);
    for (id, made) in order {
        let list = properties(dom, id, base, &refs, &mut warn);
        if let Some(item) = file.get_by_ref_mut(made) {
            for (name, value) in list {
                item.properties.insert(name.into(), value);
            }
        }
    }

    let tops = file.root().children().to_vec();
    let fail = |e: String| Error::new(format!("{} could not be saved: {e}", path.display()));
    let xml = matches!(extension(path).as_str(), "rbxlx" | "rbxmx");
    let bytes = roomy(|| {
        let mut bytes = vec![];
        if xml {
            rbx_xml::to_writer_default(&mut bytes, &file, &tops).map_err(|e| e.to_string())?;
        } else {
            rbx_binary::to_writer(&mut bytes, &file, &tops).map_err(|e| e.to_string())?;
        }
        Ok(bytes)
    })
    .map_err(fail)?;
    drop(file);
    // For example, control characters in text produce XML that cannot be read back.
    decode(&bytes).map_err(|e| fail(format!("the result could not be read back, {e}")))?;
    replace(path, &bytes)?;
    Ok(warn.list)
}

/// The topmost instances in the file, without those already contained in another instance.
fn tops(dom: &Dom, roots: &[Id], place: bool, warn: &mut Warnings) -> Result<Vec<Id>> {
    let mut list = vec![];
    for id in roots {
        let item = dom
            .try_get(*id)
            .ok_or_else(|| Error::new("The instance to save has been destroyed"))?;
        if *id == dom.root() {
            list.extend(&item.children);
        } else {
            list.push(*id);
        }
    }
    if !place {
        list = list
            .into_iter()
            .flat_map(|id| {
                let item = dom.get(id);
                if !props::is_service(&item.class) {
                    return vec![id];
                }
                warn.once("service", || {
                    format!("A model file cannot contain services; only the contents of {} are saved. Use .rbxl or .rbxlx to save everything", item.class)
                });
                item.children.clone()
            })
            .collect();
    }
    let all: HashSet<Id> = list.iter().copied().collect();
    let mut seen = HashSet::new();
    list.retain(|id| {
        let mut above = std::iter::successors(dom.get(*id).parent, |p| dom.get(*p).parent);
        seen.insert(*id) && !above.any(|p| all.contains(&p))
    });
    Ok(list)
}

fn properties(
    dom: &Dom,
    id: Id,
    base: &Path,
    refs: &HashMap<Id, Ref>,
    warn: &mut Warnings,
) -> Vec<(String, Variant)> {
    let item = dom.get(id);
    let mut out = vec![];
    let mut attributes = Attributes::new();
    for (name, value) in &item.attributes {
        match props::to_attribute(value) {
            Some(v) => {
                attributes.insert(name.clone(), v);
            }
            None => warn.once("attribute", || {
                format!(
                    "Attribute {name} on {} holds an instance reference and is not saved",
                    dom.full_name(id)
                )
            }),
        }
    }
    let mut sorted: Vec<_> = item.props.iter().collect();
    sorted.sort_by_key(|(name, _)| name.as_str());
    for (name, value) in sorted {
        let relinked = match value {
            Value::String(text) if props::is_content(&item.class, name) => {
                Some(Value::String(portable(text, base, warn)))
            }
            _ => None,
        };
        let value = relinked.as_ref().unwrap_or(value);
        let (name, value) = match (name.as_str(), value) {
            (_, Value::Nil) => continue,
            ("Tags", Value::String(text)) => {
                let tags: Vec<String> = text.lines().map(Into::into).collect();
                out.push(("Tags".into(), Tags::from(tags).into()));
                continue;
            }
            ("WorldPivot", v) => ("WorldPivotData", v),
            (name, v) => (name, v),
        };
        if let Value::Ref(Some(to)) = value
            && !refs.contains_key(to)
        {
            warn.once("ref", || {
                format!(
                    "{}.{name} points to an instance outside what is saved, so it is cleared",
                    dom.full_name(id)
                )
            });
        }
        let refer = |to: Id| refs.get(&to).copied().unwrap_or(Ref::none());
        let stored = props::property(&item.class, name)
            .and_then(|p| Some((p.name, props::to_property(&item.class, p, value, refer)?)));
        if let Some((name, v)) = stored {
            out.push((name.into(), v));
        } else if let Some(v) = props::to_attribute(value) {
            attributes.insert(format!("{}{name}", props::PREFIX), v);
        } else if !matches!(value, Value::Ref(None)) {
            warn.once("extra-ref", || {
                format!(
                    "{}.{name} cannot be saved in a Roblox file",
                    dom.full_name(id)
                )
            });
        }
    }
    if !attributes.is_empty() {
        out.push(("Attributes".into(), attributes.into()));
    }
    out
}

/// GLB keys are made relative to the output file so that its folder can be moved.
fn portable(text: &str, base: &Path, warn: &mut Warnings) -> String {
    if let Some((file, part)) = text.strip_prefix("glb:").and_then(|t| t.rsplit_once('#')) {
        let real = Path::new(file).canonicalize();
        if let (Ok(real), Ok(base)) = (real, base.canonicalize())
            && let Ok(relative) = real.strip_prefix(base)
        {
            return format!("glb:{}#{part}", key_path(relative));
        }
        warn.once(file, || {
            format!("{file} is outside the folder of the output file; its meshes and clips will not load when this file is opened again")
        });
    } else if text.split('/').next().is_some_and(|t| t.contains(':'))
        && !text.starts_with("rbx")
        && !text.starts_with("http")
        && !text.starts_with("shape:")
    {
        let kind = text.split(':').next().unwrap_or(text);
        warn.once(kind, || {
            format!("Asset \"{text}\" exists only in memory and is not saved")
        });
    }
    text.into()
}

/// Write to a temporary file in the same folder and then replace, so an existing file is never left
/// half written.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        Error::new(format!("{} could not be written: {e}", path.display()))
    })
}
