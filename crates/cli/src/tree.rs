//! Shows the contents of Roblox files, GLB files, or scenes, and converts between formats.

use crate::scene::{Player, Settings, extension};
use panggung_core::{Assets, Dom, Error, Id, Result, Value};
use serde_json::{Value as Json, json};
use std::fmt::Write;
use std::path::Path;

/// The contents of a file that has been loaded.
struct Opened {
    dom: Dom,
    roots: Vec<Id>,
    warnings: Vec<String>,
}

fn open(path: &Path) -> Result<Opened> {
    if matches!(extension(path).as_str(), "luau" | "lua") {
        let mut player = Player::open(path, Settings::default())?;
        player.advance(0.0);
        if let Some(e) = player.log.errors.first() {
            return Err(Error::new(format!("The script failed: {}", e.message)));
        }
        let dom = std::mem::take(&mut player.shared.borrow_mut().dom);
        return Ok(Opened {
            roots: vec![dom.root()],
            dom,
            warnings: player.log.warnings,
        });
    }
    let mut dom = Dom::default();
    let loaded = panggung_io::load(path, &mut dom, &mut Assets::default())?;
    let mut roots = loaded.roots;
    if !dom.get(dom.root()).children.is_empty() {
        roots.insert(0, dom.root());
    }
    Ok(Opened {
        dom,
        roots,
        warnings: loaded.warnings,
    })
}

#[derive(Clone, Copy)]
pub struct Shape {
    pub depth: usize,
    pub props: bool,
}

pub fn text(path: &Path, shape: Shape) -> Result<(String, Vec<String>)> {
    let opened = open(path)?;
    let mut out = String::new();
    // Our own stack: the depth of the tree is decided by the file, not by us.
    let mut stack: Vec<(Id, usize)> = opened.roots.iter().rev().map(|r| (*r, 0)).collect();
    while let Some((id, level)) = stack.pop() {
        let item = opened.dom.get(id);
        let pad = "  ".repeat(level);
        let _ = write!(out, "{pad}{} ({})", item.name, item.class);
        if let (Some(Value::CFrame(c)), Some(Value::Vector3(size))) =
            (item.props.get("CFrame"), item.props.get("Size"))
        {
            let _ = write!(
                out,
                " at {} size {}",
                numbers(&c.translation.to_array()),
                numbers(&size.to_array())
            );
        }
        if level == shape.depth && !item.children.is_empty() {
            let count = opened.dom.descendants(id).len();
            let _ = write!(out, " ... {count} instances inside");
        }
        out.push('\n');
        if shape.props {
            for (name, value) in listed(&opened.dom, id) {
                let _ = writeln!(out, "{pad}    {name} = {value}");
            }
        }
        if level < shape.depth {
            stack.extend(item.children.iter().rev().map(|c| (*c, level + 1)));
        }
    }
    Ok((out, opened.warnings))
}

pub fn json(path: &Path, shape: Shape) -> Result<Json> {
    let opened = open(path)?;
    let tree: Vec<_> = opened
        .roots
        .iter()
        .map(|r| node(&opened.dom, *r, shape, 0))
        .collect();
    Ok(json!({ "tree": tree, "warnings": opened.warnings }))
}

/// serde_json itself is recursive, so `io` limits the depth beforehand (400 levels).
fn node(dom: &Dom, id: Id, shape: Shape, level: usize) -> Json {
    let item = dom.get(id);
    let mut out = json!({ "name": item.name, "class": item.class });
    if shape.props {
        out["props"] = listed(dom, id)
            .into_iter()
            .map(|(k, v)| (k, Json::String(v)))
            .collect::<serde_json::Map<_, _>>()
            .into();
    }
    if level < shape.depth {
        let children: Vec<_> = item
            .children
            .iter()
            .map(|c| node(dom, *c, shape, level + 1))
            .collect();
        if !children.is_empty() {
            out["children"] = children.into();
        }
    } else if !item.children.is_empty() {
        out["hidden"] = dom.descendants(id).len().into();
    }
    out
}

fn listed(dom: &Dom, id: Id) -> Vec<(String, String)> {
    let item = dom.get(id);
    let mut out: Vec<_> = item
        .props
        .iter()
        .map(|(k, v)| (k.clone(), show(dom, v)))
        .collect();
    out.sort();
    out.extend(
        item.attributes
            .iter()
            .map(|(k, v)| (format!("@{k}"), show(dom, v))),
    );
    out
}

fn numbers(list: &[f32]) -> String {
    let list: Vec<_> = list
        .iter()
        .map(|n| ((f64::from(*n) * 1000.0).round() / 1000.0 + 0.0).to_string())
        .collect();
    list.join(", ")
}

fn show(dom: &Dom, value: &Value) -> String {
    const LONG: usize = 200;
    match value {
        Value::Nil | Value::Ref(None) => "nil".into(),
        Value::Bool(v) => v.to_string(),
        Value::Number(v) => v.to_string(),
        Value::String(v) => match v.char_indices().nth(LONG) {
            Some((cut, _)) => format!("{:?}... ({} characters)", &v[..cut], v.chars().count()),
            None => format!("{v:?}"),
        },
        Value::Vector2(v) => numbers(&v.to_array()),
        Value::Vector3(v) => numbers(&v.to_array()),
        Value::CFrame(c) => {
            let (x, y, z) = panggung_core::glam::Mat3::from(c.matrix3)
                .to_euler(panggung_core::glam::EulerRot::YXZ);
            format!(
                "{} rotated {}",
                numbers(&c.translation.to_array()),
                numbers(&[y, x, z].map(f32::to_degrees))
            )
        }
        Value::Color3(c) => {
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            format!("#{:02X}{:02X}{:02X}", byte(c.r), byte(c.g), byte(c.b))
        }
        Value::UDim(u) => numbers(&[u.scale, u.offset]),
        Value::UDim2(u) => format!(
            "{{{}}}, {{{}}}",
            numbers(&[u.x.scale, u.x.offset]),
            numbers(&[u.y.scale, u.y.offset])
        ),
        Value::NumberRange(a, b) => numbers(&[*a, *b]),
        Value::NumberSequence(keys) => {
            let keys: Vec<_> = keys
                .iter()
                .map(|k| format!("({})", numbers(&[k.time, k.value])))
                .collect();
            keys.join(" ")
        }
        Value::ColorSequence(keys) => {
            let keys: Vec<_> = keys
                .iter()
                .map(|k| {
                    let color = show(dom, &Value::Color3(k.color));
                    format!("({} {color})", numbers(&[k.time]))
                })
                .collect();
            keys.join(" ")
        }
        Value::Enum(e) => format!("Enum.{}.{}", e.ty, e.name),
        Value::Ref(Some(id)) => dom.full_name(*id),
    }
}

/// Save the contents of `from` as `to`. Returns the warnings.
pub fn convert(from: &Path, to: &Path) -> Result<Vec<String>> {
    if !matches!(extension(to).as_str(), "rbxlx" | "rbxl" | "rbxm" | "rbxmx") {
        return Err(Error::new(format!(
            "The output must end in .rbxlx, .rbxl, .rbxm, or .rbxmx, not {}",
            to.display()
        )));
    }
    let opened = open(from)?;
    if let Some(folder) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(|e| {
            Error::new(format!(
                "The folder {} could not be created: {e}",
                folder.display()
            ))
        })?;
    }
    let mut warnings = opened.warnings;
    warnings.extend(panggung_io::save(to, &opened.dom, &opened.roots)?);
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Temp;

    #[test]
    fn scene_converts_and_shows_as_tree() {
        let temp = Temp::new();
        let scene = temp.scene(
            "local m = Instance.new('Model', workspace) m.Name = 'Table' local p = Instance.new('Part', m) p.Position = Vector3.new(1, 2, 3)",
        );
        let place = temp.0.join("out/a.rbxlx");
        convert(&scene, &place).unwrap();
        let shape = Shape {
            depth: 9,
            props: true,
        };
        let (tree, _) = text(&place, shape).unwrap();
        assert!(
            tree.contains("Part (Part) at 1, 2, 3 size 4, 1.2, 2"),
            "{tree}"
        );
        let shallow = Shape {
            depth: 1,
            props: false,
        };
        let found = json(&place, shallow).unwrap();
        let text = found.to_string();
        assert!(
            text.contains("\"hidden\":") && !text.contains("Table"),
            "{text}"
        );
        // Place to model: only the contents of the services.
        let model = temp.0.join("b.rbxm");
        assert!(!convert(&place, &model).unwrap().is_empty());
        assert!(json(&model, shape).unwrap().to_string().contains("Table"));
        assert!(convert(&place, &temp.0.join("x.glb")).is_err());
    }
}
