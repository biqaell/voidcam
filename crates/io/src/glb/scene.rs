//! Node hierarchy -> Model, MeshPart, and Bone.

use super::mesh::{Kind, Meshes};
use super::{Source, anim, attributes, material, rotation};
use crate::Warnings;
use std::collections::{HashMap, HashSet};
use voidcam_core::glam::{Affine3A, Mat3, Mat4, Vec2, Vec3, Vec4};
use voidcam_core::{Assets, Dom, Error, Id, Result, Value};

const MAX_DEPTH: usize = 500;

pub struct Node {
    pub parent: Option<usize>,
    pub local: Affine3A,
    global: Affine3A,
    /// Bone name; unique among all Bones.
    pub name: String,
    pub bone: bool,
    /// Moves along with a bone or a clip.
    moving: bool,
}

pub struct Nodes {
    /// Same index as the glTF node index; `None` = outside the scene.
    pub list: Vec<Option<Node>>,
    /// Parents always come first.
    order: Vec<usize>,
}

/// One skeleton. A second one is made only when the bind poses of two skins conflict.
struct Rig {
    model: Id,
    root: Id,
    bones: HashMap<usize, Id>,
    /// The matrix from mesh space to bone space.
    binds: HashMap<usize, Affine3A>,
}

struct Builder<'a> {
    source: &'a Source,
    nodes: Nodes,
    dom: &'a mut Dom,
    assets: &'a mut Assets,
    warn: &'a mut Warnings,
    meshes: Meshes,
    rigs: Vec<Rig>,
    top: Id,
}

/// Fill `top`, an empty Model.
pub fn build(
    source: &Source,
    top: Id,
    dom: &mut Dom,
    assets: &mut Assets,
    warn: &mut Warnings,
) -> Result<()> {
    if source.doc.scenes().len() > 1 {
        warn.once("scenes", || {
            "The file has several scenes; only the main scene is loaded".into()
        });
    }
    let nodes = nodes(source, warn)?;
    dom.set(top, "WorldPivot", Value::CFrame(Affine3A::IDENTITY));
    let mut b = Builder {
        source,
        nodes,
        dom,
        assets,
        warn,
        meshes: Meshes::default(),
        rigs: vec![],
        top,
    };
    if b.nodes.list.iter().flatten().any(|n| n.bone) {
        let rig = b.rig(top)?;
        b.dom.set(top, "PrimaryPart", Value::Ref(Some(rig.root)));
        b.rigs.push(rig);
    }
    b.place()?;
    b.finish_rigs();
    anim::clips(source, &b.nodes, b.top, b.dom, b.assets, b.warn)
}

pub fn rename(dom: &mut Dom, id: Id, name: &str) {
    if let Some(i) = dom.get_mut(id) {
        i.name = name.into();
    }
}

fn clean(name: &str) -> String {
    // The `Joints` attribute separates names with newlines.
    name.replace(char::is_control, " ").trim().into()
}

fn nodes(source: &Source, warn: &mut Warnings) -> Result<Nodes> {
    let doc = &source.doc;
    let mut list: Vec<Option<Node>> = (0..doc.nodes().len()).map(|_| None).collect();
    let mut order = vec![];
    let mut stack: Vec<(gltf::Node, Option<usize>, usize)> = vec![];
    match source.scene() {
        Some(scene) => stack.extend(scene.nodes().map(|n| (n, None, 0))),
        None => {
            let children: HashSet<usize> = doc
                .nodes()
                .flat_map(|n| n.children().map(|c| c.index()))
                .collect();
            stack.extend(
                doc.nodes()
                    .filter(|n| !children.contains(&n.index()))
                    .map(|n| (n, None, 0)),
            );
        }
    }
    stack.reverse();
    while let Some((node, parent, depth)) = stack.pop() {
        let index = node.index();
        if list[index].is_some() {
            return Err(Error::new(format!(
                "node {index} appears more than once in the hierarchy"
            )));
        }
        if depth > MAX_DEPTH {
            return Err(Error::new(format!(
                "nodes nested more than {MAX_DEPTH} levels deep"
            )));
        }
        let local = local(source, &node)?;
        let global = parent
            .and_then(|p| list[p].as_ref())
            .map_or(local, |p: &Node| p.global * local);
        if !global.is_finite() {
            return Err(Error::new(format!(
                "the position of node {index} is too large"
            )));
        }
        if node.camera().is_some() {
            warn.once("camera", || {
                "Cameras in the file are not loaded; set workspace.CurrentCamera from a script"
                    .into()
            });
        }
        let name = clean(node.name().unwrap_or_default());
        list[index] = Some(Node {
            parent,
            local,
            global,
            name: if name.is_empty() {
                format!("Node{index}")
            } else {
                name
            },
            bone: false,
            moving: false,
        });
        order.push(index);
        let mut children: Vec<_> = node
            .children()
            .map(|c| (c, Some(index), depth + 1))
            .collect();
        children.reverse();
        stack.extend(children);
    }
    if doc.extensions_used().any(|e| e == "KHR_lights_punctual") {
        warn.once("light", || {
            "Lights in the file are not loaded; use PointLight or SpotLight from a script".into()
        });
    }

    let skins = doc
        .nodes()
        .filter(|n| list[n.index()].is_some())
        .filter_map(|n| n.skin());
    let joints: Vec<usize> = skins.flat_map(|s| s.joints()).map(|j| j.index()).collect();
    let animated = doc.animations().flat_map(|a| a.channels()).filter_map(|c| {
        let weights = c.target().property() == gltf::animation::Property::MorphTargetWeights;
        (!weights).then(|| c.target().node().index())
    });
    for index in joints.into_iter().chain(animated) {
        if let Some(n) = &mut list[index] {
            (n.bone, n.moving) = (true, true);
        }
    }
    let has_mesh: Vec<bool> = doc.nodes().map(|n| n.mesh().is_some()).collect();
    for i in &order {
        let above = list[*i].as_ref().and_then(|n| n.parent);
        let moved = above
            .and_then(|p| list[p].as_ref())
            .is_some_and(|p| p.moving);
        if let Some(n) = list[*i].as_mut().filter(|_| moved) {
            n.moving = true;
            // An empty node under a bone is useful as an attachment point.
            n.bone |= !has_mesh[*i];
        }
    }
    for i in order.iter().rev() {
        if let Some(p) = list[*i].as_ref().filter(|n| n.bone).and_then(|n| n.parent)
            && let Some(p) = &mut list[p]
        {
            p.bone = true;
        }
    }
    let mut used = HashSet::new();
    for i in &order {
        if let Some(n) = list[*i].as_mut().filter(|n| n.bone) {
            let base = n.name.clone();
            let mut count = 1;
            while !used.insert(n.name.clone()) {
                count += 1;
                n.name = format!("{base}_{count}");
            }
        }
    }
    Ok(Nodes { list, order })
}

/// A zero scale would leave the bone without an inverse; a value this small is still invisible.
pub fn solid(scale: Vec3) -> Vec3 {
    Vec3::select(
        scale.abs().cmplt(Vec3::splat(1e-3)),
        Vec3::splat(1e-3),
        scale,
    )
}

fn local(source: &Source, node: &gltf::Node) -> Result<Affine3A> {
    let m = match node.transform() {
        gltf::scene::Transform::Matrix { matrix } => {
            source.matrix(&Mat4::from_cols_array_2d(&matrix))?
        }
        gltf::scene::Transform::Decomposed {
            translation,
            rotation: r,
            scale,
        } => Affine3A::from_scale_rotation_translation(
            solid(scale.into()),
            rotation(Vec4::from(r)),
            source.point(translation.into()),
        ),
    };
    if m.is_finite() {
        Ok(m)
    } else {
        Err(Error::new(format!(
            "node {} has an invalid transform",
            node.index()
        )))
    }
}

fn invertible(m: &Affine3A) -> bool {
    let d = m.matrix3.determinant();
    d.is_finite() && d.abs() > 1e-20 && m.inverse().is_finite()
}

fn close(a: &Affine3A, b: &Affine3A) -> bool {
    let (a, b) = (a.to_cols_array(), b.to_cols_array());
    let near = |range: std::ops::Range<usize>| {
        let most = a[range.clone()].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        range
            .into_iter()
            .all(|i| (a[i] - b[i]).abs() <= 1e-3 * most.max(1e-6))
    };
    near(0..9) && {
        let most = a[9..].iter().fold(1.0f32, |m, v| m.max(v.abs()));
        (9..12).all(|i| (a[i] - b[i]).abs() <= 1e-3 * most)
    }
}

impl Rig {
    /// Match a skin's bind pose with this skeleton. The result is the matrix to bake into the mesh
    /// vertices; `None` when the poses conflict.
    fn fit(&mut self, skin: &[(usize, Affine3A)], start: Affine3A) -> Option<Affine3A> {
        let known = skin.iter().find_map(|(j, m)| {
            let bind = self.binds.get(j).filter(|b| invertible(b))?;
            Some(bind.inverse() * *m)
        });
        for bake in [known.unwrap_or(start), Affine3A::IDENTITY] {
            let fits = |(j, m): &(usize, Affine3A)| match self.binds.get(j) {
                Some(b) => close(m, &(*b * bake)),
                None => invertible(&bake),
            };
            if skin.iter().all(fits) {
                for (j, m) in skin {
                    self.binds.entry(*j).or_insert_with(|| *m * bake.inverse());
                }
                return Some(bake);
            }
        }
        None
    }
}

impl Builder<'_> {
    fn rig(&mut self, model: Id) -> Result<Rig> {
        let root = self.dom.create("Part");
        rename(self.dom, root, "RootPart");
        for (name, value) in [
            ("CFrame", Value::CFrame(Affine3A::IDENTITY)),
            ("Size", Value::Vector3(Vec3::ONE)),
            ("Transparency", Value::Number(1.0)),
            ("Anchored", Value::Bool(true)),
            ("CanCollide", Value::Bool(false)),
            ("CastShadow", Value::Bool(false)),
        ] {
            self.dom.set(root, name, value);
        }
        self.dom.set_parent(root, Some(model))?;
        let mut bones = HashMap::new();
        for i in &self.nodes.order {
            let Some(n) = self.nodes.list[*i].as_ref().filter(|n| n.bone) else {
                continue;
            };
            let bone = self.dom.create("Bone");
            rename(self.dom, bone, &n.name);
            self.dom.set(bone, "CFrame", Value::CFrame(n.local));
            let above = n.parent.and_then(|p| bones.get(&p)).copied();
            self.dom.set_parent(bone, Some(above.unwrap_or(root)))?;
            bones.insert(*i, bone);
        }
        Ok(Rig {
            model,
            root,
            bones,
            binds: HashMap::new(),
        })
    }

    fn finish_rigs(&mut self) {
        for rig in &self.rigs {
            for (i, bone) in &rig.bones {
                let rest = self.nodes.list[*i].as_ref().map(|n| n.global);
                let bind = rig.binds.get(i).copied();
                let bind = bind.or(rest.filter(invertible).map(|g| g.inverse()));
                if let (Some(m), Some(b)) = (bind, self.dom.get_mut(*bone)) {
                    b.attributes.insert("InverseBind".into(), Value::CFrame(m));
                }
            }
        }
    }

    fn place(&mut self) -> Result<()> {
        let doc = &self.source.doc;
        let gltf: Vec<_> = doc.nodes().collect();
        // Containers are made only for nodes that really hold something still.
        let mut wanted = vec![false; gltf.len()];
        for i in self.nodes.order.iter().rev() {
            let Some(n) = &self.nodes.list[*i] else {
                continue;
            };
            let still = !n.moving && gltf[*i].skin().is_none();
            wanted[*i] |= still && (gltf[*i].mesh().is_some() || !n.bone);
            if let Some(p) = n.parent {
                wanted[p] |= wanted[*i];
            }
        }
        let mut made: HashMap<usize, Id> = HashMap::new();
        for at in 0..self.nodes.order.len() {
            let i = self.nodes.order[at];
            let Some((n_parent, name, global)) = self.nodes.list[i]
                .as_ref()
                .map(|n| (n.parent, n.name.clone(), n.global))
            else {
                continue;
            };
            let node = &gltf[i];
            let parent = n_parent
                .and_then(|p| made.get(&p))
                .copied()
                .unwrap_or(self.top);
            let moving = self.nodes.list[i].as_ref().is_some_and(|n| n.moving);
            let mut owner = self.rigs.first().and_then(|r| r.bones.get(&i)).copied();
            let skinned = node.mesh().zip(node.skin());
            if let Some((mesh, skin)) = &skinned {
                let model = self.skinned(mesh, skin, &name, i)?;
                owner = owner.or(model);
            } else if let Some(mesh) = node.mesh().filter(|_| moving) {
                let part = self.carried(&mesh, i, &name)?;
                owner = owner.or(part);
            }
            if wanted[i] {
                let mesh = node.mesh().filter(|_| skinned.is_none() && !moving);
                let id = self.still(mesh, &name, global, parent, i)?;
                made.insert(i, id);
                owner = Some(id);
            }
            if let Some(owner) = owner {
                self.extras(owner, node.extras());
            }
        }
        Ok(())
    }

    fn still(
        &mut self,
        mesh: Option<gltf::Mesh>,
        name: &str,
        global: Affine3A,
        parent: Id,
        node: usize,
    ) -> Result<Id> {
        let count = mesh.as_ref().map_or(0, |m| m.primitives().len());
        if let Some(prim) = mesh
            .as_ref()
            .filter(|_| count == 1)
            .and_then(|m| m.primitives().next())
            && let Some(id) = self.still_part(&prim, name, global, parent, mesh.as_ref(), node)?
        {
            return Ok(id);
        }
        let model = self.dom.create("Model");
        rename(self.dom, model, name);
        let (turn, _) = split(&global);
        let pivot = Affine3A::from_mat3_translation(turn, global.translation.into());
        self.dom.set(model, "WorldPivot", Value::CFrame(pivot));
        self.dom.set_parent(model, Some(parent))?;
        if let Some(mesh) = mesh.as_ref().filter(|_| count > 1) {
            for prim in mesh.primitives() {
                let name = part_name(&prim, name, count);
                self.still_part(&prim, &name, global, model, Some(mesh), node)?;
            }
        }
        Ok(model)
    }

    fn still_part(
        &mut self,
        prim: &gltf::Primitive,
        name: &str,
        global: Affine3A,
        parent: Id,
        mesh: Option<&gltf::Mesh>,
        node: usize,
    ) -> Result<Option<Id>> {
        let weights = mesh.and_then(|m| m.weights()).unwrap_or_default();
        let mesh = mesh.map_or(0, |m| m.index());
        let (turn, rest) = split(&global);
        // An axis-aligned scale can go through `Size` alone, so copies of different sizes still
        // share one mesh.
        let scale = Vec3::new(rest.x_axis.x, rest.y_axis.y, rest.z_axis.z);
        let skew = (rest - Mat3::from_diagonal(scale)).to_cols_array();
        let straight = scale.cmpgt(Vec3::ZERO).all()
            && skew.iter().all(|v| v.abs() <= 1e-4 * scale.max_element());
        let bake = if straight { Mat3::IDENTITY } else { rest };
        let kind = Kind::Plain;
        let bake = Affine3A::from_mat3(bake);
        let flip = bake.matrix3.determinant() < 0.0;
        let made = self.meshes.get(
            self.source,
            mesh,
            prim,
            kind,
            bake,
            flip,
            self.assets,
            self.warn,
        )?;
        let Some((key, min, max)) = made else {
            return Ok(None);
        };
        let scale = if straight { scale } else { Vec3::ONE };
        let center = Vec3::from(global.translation) + turn * (scale * (min + max) * 0.5);
        let place = Affine3A::from_mat3_translation(turn, center);
        let part = self.part(prim, name, &key, (max - min) * scale, place, parent)?;
        self.dom.set(part, "Anchored", Value::Bool(true));
        self.morph_controls(part, &key, weights, node)?;
        Ok(Some(part))
    }

    fn morph_controls(&mut self, part: Id, key: &str, weights: &[f32], node: usize) -> Result<()> {
        let Some(targets) = self.assets.morphs.get(key) else {
            return Ok(());
        };
        let source = self.source.doc.nodes().nth(node);
        let names = source.as_ref().and_then(|n| n.mesh()).and_then(|m| {
            super::attributes(m.extras())
                .find_map(|(name, value)| (name == "targetNames").then_some(value))
        });
        let names = names.as_ref().and_then(serde_json::Value::as_array);
        let node_weights = source.and_then(|n| n.weights());
        let weights = node_weights.unwrap_or(weights);
        let mesh = self.dom.get_mut(part).expect("new MeshPart");
        mesh.attributes.insert(
            "MorphBinding".into(),
            Value::String(format!("{}#morph{node}", self.source.key)),
        );
        mesh.attributes
            .insert("MorphCount".into(), Value::Number(targets.len() as f64));
        let mut has_controls = false;
        for i in 0..targets.len() {
            if let Some(name) = names
                .and_then(|n| n.get(i))
                .and_then(serde_json::Value::as_str)
                .filter(|name| !name.is_empty() && name.len() <= 80)
            {
                mesh.attributes.insert(
                    format!("Morph{}Control", i + 1),
                    Value::String(name.to_owned()),
                );
                has_controls = true;
            }
            let weight = weights
                .get(i)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
            mesh.attributes
                .insert(format!("Morph{}", i + 1), Value::Number(f64::from(weight)));
        }
        if has_controls {
            let controls = self.dom.create("FaceControls");
            self.dom.set_parent(controls, Some(part))?;
        }
        Ok(())
    }

    fn part(
        &mut self,
        prim: &gltf::Primitive,
        name: &str,
        key: &str,
        size: Vec3,
        place: Affine3A,
        parent: Id,
    ) -> Result<Id> {
        let part = self.dom.create("MeshPart");
        rename(self.dom, part, name);
        self.dom.set(part, "MeshId", Value::String(key.into()));
        self.dom
            .set(part, "Size", Value::Vector3(size.max(Vec3::splat(0.001))));
        self.dom.set(part, "CFrame", Value::CFrame(place));
        self.dom.set_parent(part, Some(parent))?;
        material::apply(
            self.source,
            &prim.material(),
            part,
            self.dom,
            self.assets,
            self.warn,
        )?;
        Ok(part)
    }

    fn skinned(
        &mut self,
        mesh: &gltf::Mesh,
        skin: &gltf::Skin,
        name: &str,
        node: usize,
    ) -> Result<Option<Id>> {
        let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        let binds: Vec<Affine3A> = match skin.inverse_bind_matrices() {
            Some(a) => {
                let flat = self.source.read(&a, &[16])?;
                let all = flat.as_chunks::<16>().0.iter();
                all.map(|m| self.source.matrix(&Mat4::from_cols_array(m)))
                    .collect::<Result<_>>()?
            }
            None => vec![Affine3A::IDENTITY; joints.len()],
        };
        if joints.is_empty() || binds.len() < joints.len() {
            return Err(Error::new(format!(
                "skin {} has {} bones but {} bind matrices",
                skin.index(),
                joints.len(),
                binds.len()
            )));
        }
        if joints.iter().any(|j| self.nodes.list[*j].is_none()) {
            return Err(Error::new(format!(
                "skin {} uses a bone that is not in the scene",
                skin.index()
            )));
        }
        let skin: Vec<_> = joints.into_iter().zip(binds).collect();
        self.bound(
            mesh,
            &skin,
            Affine3A::IDENTITY,
            Kind::Skin(skin.len()),
            name,
            node,
        )
    }

    /// A mesh without a skin that follows a moving node: all its vertices are attached to one Bone.
    fn carried(&mut self, mesh: &gltf::Mesh, node: usize, name: &str) -> Result<Option<Id>> {
        let mut below = Affine3A::IDENTITY;
        let mut at = node;
        while let Some(n) = self.nodes.list[at].as_ref().filter(|n| !n.bone) {
            below = n.local * below;
            at = n
                .parent
                .ok_or_else(|| Error::new("moving node without a bone"))?;
        }
        let global = self.nodes.list[at].as_ref().map(|n| n.global);
        // Where possible the mesh stays in model space, so that its bounding box is meaningful.
        let start = global.filter(invertible).map_or(below, |g| g * below);
        self.bound(mesh, &[(at, below)], start, Kind::Rigid, name, node)
    }

    fn bound(
        &mut self,
        mesh: &gltf::Mesh,
        skin: &[(usize, Affine3A)],
        start: Affine3A,
        kind: Kind,
        name: &str,
        node: usize,
    ) -> Result<Option<Id>> {
        let fit = |rigs: &mut Vec<Rig>| {
            rigs.iter_mut()
                .enumerate()
                .find_map(|(i, r)| Some((i, r.fit(skin, start)?)))
        };
        let (rig, bake) = match fit(&mut self.rigs) {
            Some(found) => found,
            None => {
                // Bones are searched in the nearest Model first, so this skeleton is not mixed up
                // with another.
                let model = self.dom.create("Model");
                rename(self.dom, model, name);
                self.dom.set_parent(model, Some(self.top))?;
                let mut rig = self.rig(model)?;
                self.dom
                    .set(model, "PrimaryPart", Value::Ref(Some(rig.root)));
                let bake = rig.fit(skin, start).ok_or_else(|| {
                    Error::new(format!("the bind pose of mesh {name} is invalid"))
                })?;
                self.rigs.push(rig);
                (self.rigs.len() - 1, bake)
            }
        };
        let (model, root) = (self.rigs[rig].model, self.rigs[rig].root);
        let rest = |j: usize| {
            self.nodes.list[j]
                .as_ref()
                .map_or(Affine3A::IDENTITY, |n| n.global)
        };
        let flip = (rest(skin[0].0) * skin[0].1).matrix3.determinant() < 0.0;
        let names: Vec<&str> = skin
            .iter()
            .filter_map(|(j, _)| self.nodes.list[*j].as_ref().map(|n| n.name.as_str()))
            .collect();
        let names = names.join("\n");
        let pose: Vec<Affine3A> = skin
            .iter()
            .map(|(j, _)| rest(*j) * self.rigs[rig].binds[j])
            .collect();
        let count = mesh.primitives().len();
        let mut first = None;
        for prim in mesh.primitives() {
            let made = self.meshes.get(
                self.source,
                mesh.index(),
                &prim,
                kind,
                bake,
                flip,
                self.assets,
                self.warn,
            )?;
            let Some((key, ..)) = made else { continue };
            // `Size` and `CFrame` are not used to draw a skinned mesh, but they must enclose the
            // rest pose for position checks to make sense.
            let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            for v in &self.assets.meshes[&key].vertices {
                let mut p = Vec3::ZERO;
                for (j, w) in v.joints.iter().zip(v.weights.to_array()) {
                    p += pose[*j as usize].transform_point3(v.position) * w;
                }
                (min, max) = (min.min(p), max.max(p));
            }
            let place = Affine3A::from_translation((min + max) * 0.5);
            let name = part_name(&prim, name, count);
            let part = self.part(&prim, &name, &key, max - min, place, model)?;
            self.morph_controls(part, &key, mesh.weights().unwrap_or_default(), node)?;
            for name in ["CanCollide", "Anchored"] {
                self.dom.set(part, name, Value::Bool(false));
            }
            if let Some(i) = self.dom.get_mut(part) {
                i.attributes
                    .insert("Joints".into(), Value::String(names.clone()));
            }
            let weld = self.dom.create("Weld");
            self.dom.set(weld, "Part0", Value::Ref(Some(root)));
            self.dom.set(weld, "Part1", Value::Ref(Some(part)));
            self.dom.set(weld, "C0", Value::CFrame(place));
            self.dom.set_parent(weld, Some(part))?;
            first = first.or(Some(part));
        }
        Ok(first)
    }

    fn extras(&mut self, owner: Id, extras: &gltf::json::Extras) {
        for (name, value) in attributes(extras) {
            let numbers: Option<Vec<f32>> = value
                .as_array()
                .and_then(|a| a.iter().map(|v| v.as_f64().map(|v| v as f32)).collect());
            let value = match (&value, numbers.as_deref()) {
                (serde_json::Value::Bool(b), _) => Value::Bool(*b),
                (serde_json::Value::String(s), _) => Value::String(s.clone()),
                (serde_json::Value::Number(n), _) => Value::Number(n.as_f64().unwrap_or(0.0)),
                (_, Some([x, y])) => Value::Vector2(Vec2::new(*x, *y)),
                (_, Some([x, y, z])) => Value::Vector3(Vec3::new(*x, *y, *z)),
                _ => {
                    self.warn.once("extras", || {
                        format!("extras \"{name}\" is not a simple value and is skipped")
                    });
                    continue;
                }
            };
            // These two names belong to the skinned mesh convention.
            if !matches!(name.as_str(), "InverseBind" | "Joints")
                && let Some(i) = self.dom.get_mut(owner)
            {
                i.attributes.insert(name, value);
            }
        }
    }
}

fn part_name(prim: &gltf::Primitive, node: &str, count: usize) -> String {
    if count == 1 {
        return node.into();
    }
    let material = clean(prim.material().name().unwrap_or_default());
    if material.is_empty() {
        format!("{node}_{}", prim.index() + 1)
    } else {
        material
    }
}

/// Separate the pure rotation from the rest (scale, mirroring, shear): `m = rotation * rest`.
fn split(m: &Affine3A) -> (Mat3, Mat3) {
    let m = Mat3::from(m.matrix3);
    let x = m.x_axis.normalize_or(Vec3::X);
    let y = (m.y_axis - x * x.dot(m.y_axis))
        .try_normalize()
        .unwrap_or_else(|| x.any_orthonormal_vector());
    let turn = Mat3::from_cols(x, y, x.cross(y));
    (turn, turn.transpose() * m)
}
