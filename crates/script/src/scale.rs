//! `Model:ScaleTo`: parts, joints, bones, and clips in use all grow together.

use crate::cframe::{build, parts};
use crate::virtuals::pivot;
use crate::{State, fail, meta};
use mlua::Lua;
use panggung_core::glam::{Affine3A, Vec3};
use panggung_core::{Channel, Clip, Dom, Id, Value};
use std::sync::Arc;

/// A bone's rest position relative to its owning part, the same as `sim` computes.
pub fn rest(dom: &Dom, bone: Id) -> Affine3A {
    let mut m = Affine3A::IDENTITY;
    let mut at = Some(bone);
    while let Some((id, i)) = at
        .and_then(|id| Some((id, dom.try_get(id)?)))
        .filter(|(_, i)| i.class == "Bone")
    {
        m = dom.cframe(id, "CFrame") * m;
        at = i.parent;
    }
    m
}

/// The combined scale of all Models that enclose this instance.
fn scale_of(dom: &Dom, id: Id) -> f32 {
    std::iter::successors(Some(id), |i| dom.try_get(*i).and_then(|i| i.parent))
        .map(|i| dom.number(i, "Scale", 1.0))
        .product()
}

/// The clip key without the scale suffix from `State::fit_clip`.
fn original(key: &str) -> &str {
    match key.rsplit_once("@x") {
        Some((base, scale)) if scale.parse::<f32>().is_ok() => base,
        _ => key,
    }
}

impl State {
    /// The key of a clip whose offsets match the scale of the model `owner` is in. Without this,
    /// bones return to their original distances as soon as an animation plays.
    // shortcut: each scale stores one copy of the clip; ScaleTo per frame on an animated character
    // piles up copies. Move the scale to `sim` when its memory use becomes noticeable.
    pub fn fit_clip(&self, key: &str, owner: Id) -> String {
        let base = original(key);
        let shared = &mut *self.shared.borrow_mut();
        let scale = scale_of(&shared.dom, owner);
        let Some(clip) = shared.assets.clips.get(base) else {
            return key.into();
        };
        if (scale - 1.0).abs() < 1e-5 {
            return base.into();
        }
        let new = format!("{base}@x{scale}");
        if !shared.assets.clips.contains_key(new.as_str()) {
            let mut clip = Clip::clone(clip);
            for t in &mut clip.tracks {
                if t.channel == Channel::Translation {
                    t.values.iter_mut().for_each(|v| *v *= scale);
                }
            }
            shared
                .assets
                .clips
                .insert(Arc::from(new.as_str()), Arc::new(clip));
            let markers = &mut self.motion.borrow_mut().markers;
            if let Some(list) = markers.get(base).cloned() {
                markers.insert(new.clone(), list);
            }
        }
        new
    }
}

pub fn scale_model(st: &State, lua: &Lua, id: Id, scale: f64) -> mlua::Result<()> {
    if !(scale.is_finite() && scale > 0.0) {
        return Err(fail("Model:ScaleTo needs a number greater than 0"));
    }
    let (k, origin, all, binds) = {
        let dom = &st.shared.borrow().dom;
        let mut all = dom.descendants(id);
        all.push(id);
        let k = scale as f32 / dom.number(id, "Scale", 1.0);
        // The vertices of a skinned mesh are not scaled, so its enlargement goes through the bind
        // pose.
        let binds: Vec<(Id, Affine3A)> = all
            .iter()
            .filter(|d| dom.get(**d).class == "Bone")
            .map(|d| {
                let bind = match dom.get(*d).attributes.get("InverseBind") {
                    Some(Value::CFrame(m)) => *m,
                    _ => rest(dom, *d).inverse(),
                };
                (*d, Affine3A::from_scale(Vec3::splat(k)) * bind)
            })
            .collect();
        (k, parts(pivot(dom, id)).1, all, binds)
    };
    if k == 1.0 {
        return Ok(());
    }
    for (bone, bind) in binds {
        if let Some(i) = st.shared.borrow_mut().dom.get_mut(bone) {
            i.attributes
                .insert("InverseBind".into(), Value::CFrame(bind));
        }
    }
    let shrink = |c: Affine3A| build(parts(c).0, parts(c).1 * k);
    let spread = |c: Affine3A| build(parts(c).0, origin + (parts(c).1 - origin) * k);
    let mut tracks = vec![];
    for d in all {
        let (class, props) = {
            let shared = st.shared.borrow();
            let i = shared.dom.get(d);
            (i.class.clone(), i.props.clone())
        };
        if class == "AnimationTrack" {
            tracks.push(d);
            continue;
        }
        if class == "WeldConstraint" {
            let dom = &mut st.shared.borrow_mut().dom;
            let lock = dom.number(d, "_Lock", 0.0) + 1.0;
            dom.set(d, "_Lock", Value::Number(lock.into()));
        }
        let part = meta::is_a(&class, "BasePart");
        for (name, v) in props {
            let new = match (name.as_str(), &v) {
                ("CFrame", Value::CFrame(c)) if part => Value::CFrame(spread(*c)),
                ("WorldPivot", Value::CFrame(c)) => Value::CFrame(spread(*c)),
                ("CFrame" | "PivotOffset" | "C0" | "C1" | "Transform", Value::CFrame(c))
                    if class != "Camera" =>
                {
                    Value::CFrame(shrink(*c))
                }
                ("Size", Value::Vector3(s)) if part => Value::Vector3(*s * k),
                ("Offset", Value::Vector3(s)) => Value::Vector3(*s * k),
                ("Scale", Value::Vector3(s)) if class == "SpecialMesh" => {
                    // Meshes from files use an absolute scale; other shapes already follow the
                    // part's Size.
                    if st.shared.borrow().dom.enum_name(d, "MeshType") != "FileMesh" {
                        continue;
                    }
                    Value::Vector3(*s * k)
                }
                _ => continue,
            };
            st.write(lua, d, &name, new, &Value::Nil)?;
        }
    }
    st.write(lua, id, "Scale", Value::Number(scale), &Value::Number(1.0))?;
    for t in tracks {
        let key = st.shared.borrow().dom.text(t, "AnimationId").to_string();
        let key = st.fit_clip(&key, t);
        st.shared
            .borrow_mut()
            .dom
            .set(t, "AnimationId", Value::String(key));
    }
    Ok(())
}
