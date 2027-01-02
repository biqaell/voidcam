//! The same bone matrices for rendering and CPU triangle queries.
use crate::space::{part_place, world};
use std::collections::HashMap;
use std::sync::Arc;
use voidcam_core::glam::{Affine3A, Mat4, Vec3, Vec4};
use voidcam_core::{Dom, Id, MeshData, Value, Vertex};

type Bones = (String, Vec<Option<(Id, Affine3A)>>);

#[derive(Default)]
pub struct Skinning {
    bindings: HashMap<Id, Bones>,
}

impl Skinning {
    pub fn sweep(&mut self, dom: &Dom) {
        self.bindings.retain(|id, _| dom.try_get(*id).is_some());
    }

    pub fn matrices(
        &mut self,
        dom: &Dom,
        part: Id,
        data: &MeshData,
    ) -> Option<(Arc<Vec<Mat4>>, Option<String>)> {
        let Some(Value::String(names)) = dom.get(part).attributes.get("Joints") else {
            return None;
        };
        if data.vertices.iter().all(|v| v.weights == Vec4::ZERO) {
            return None;
        }
        let alive = |b: &(Id, Affine3A)| dom.try_get(b.0).is_some_and(|i| i.parent.is_some());
        let old = self.bindings.get(&part).filter(|s| s.0 == *names);
        let old: Vec<_> = old.map_or(vec![], |s| {
            s.1.iter().map(|b| b.filter(|b| alive(b))).collect()
        });
        // Bones not found yet are searched again: scripts may add them later.
        if old.is_empty() || old.iter().any(Option::is_none) {
            let mut bones = bones(dom, part, names);
            // Those already found keep their first bind pose.
            for (new, old) in bones.iter_mut().zip(old) {
                *new = old.or(*new);
            }
            self.bindings.insert(part, (names.clone(), bones));
        }
        let still = Mat4::from(part_place(dom, part));
        let bindings = &self.bindings[&part].1;
        let missing = bindings
            .iter()
            .position(Option::is_none)
            .map(|i| names.lines().nth(i).unwrap_or("").to_owned());
        let list = bindings
            .iter()
            .map(|b| {
                let (bone, inverse) = (*b)?;
                let inverse = match dom.get(bone).attributes.get("InverseBind") {
                    Some(Value::CFrame(m)) => *m,
                    _ => inverse,
                };
                Some(Mat4::from(world(dom, bone)? * inverse)).filter(Mat4::is_finite)
            })
            .map(|m| m.unwrap_or(still))
            .collect();
        Some((Arc::new(list), missing))
    }
}

/// Find bones by name: inside the part first, then in the enclosing model. Without the
/// `InverseBind` attribute, the current rest pose is taken as the bind pose.
fn bones(dom: &Dom, part: Id, names: &str) -> Vec<Option<(Id, Affine3A)>> {
    let names: Vec<&str> = names.lines().collect();
    let mut out: Vec<Option<(Id, Affine3A)>> = vec![None; names.len()];
    let mut around = Some(part);
    while let Some(top) =
        around.filter(|t| !matches!(dom.get(*t).class.as_str(), "Workspace" | "DataModel"))
    {
        let mut by_name: HashMap<&str, Id> = HashMap::new();
        for id in dom.descendants(top) {
            let i = dom.get(id);
            if i.class == "Bone" {
                by_name.entry(&i.name).or_insert(id);
            }
        }
        for (slot, name) in out.iter_mut().zip(&names) {
            if slot.is_none()
                && let Some(id) = by_name.get(name)
            {
                *slot = Some((*id, rest(dom, *id).inverse()));
            }
        }
        if out.iter().all(Option::is_some) {
            break;
        }
        around = dom.get(top).parent;
    }
    out
}

/// The bone's rest position relative to its owning part.
fn rest(dom: &Dom, bone: Id) -> Affine3A {
    let mut m = Affine3A::IDENTITY;
    let mut at = Some(bone);
    while let Some(id) = at.filter(|i| dom.get(*i).class == "Bone") {
        m = dom.cframe(id, "CFrame") * m;
        at = dom.get(id).parent;
    }
    m
}

/// Match the shader's normalization and fallback on vertices without weights.
pub fn skin_position(vertex: &Vertex, matrices: &[Mat4]) -> Vec3 {
    let total = vertex.weights.element_sum();
    let weights = if total < 1e-4 {
        Vec4::X
    } else {
        vertex.weights / total
    };
    vertex
        .joints
        .iter()
        .zip(weights.to_array())
        .filter(|(_, w)| *w != 0.0)
        .map(|(&joint, weight)| {
            matrices
                .get(joint as usize)
                .unwrap_or(&Mat4::IDENTITY)
                .transform_point3(vertex.position)
                * weight
        })
        .sum()
}
