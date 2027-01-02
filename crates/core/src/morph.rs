//! CPU morph evaluation shared by render extraction and precise ray queries.
use crate::glam::Vec3;
use crate::{Dom, Id, MeshData, Value, Vertex};

/// Position and normal deltas in the same space and order as the base mesh.
#[derive(Debug)]
pub struct MorphTarget {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
}

pub fn morph_weights(dom: &Dom, part: Id, targets: &[MorphTarget]) -> Vec<f32> {
    let properties = &dom.get(part).attributes;
    let controls = dom.child_of_class(part, "FaceControls");
    targets
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let name = format!("Morph{}", i + 1);
            let animated = match properties.get(&name) {
                Some(Value::Number(weight)) if weight.is_finite() => *weight,
                _ => 0.0,
            };
            let acting = controls
                .and_then(|id| {
                    let Value::String(channel) = properties.get(&format!("{name}Control"))? else {
                        return None;
                    };
                    let Value::Number(weight) = dom.prop(id, channel)? else {
                        return None;
                    };
                    weight.is_finite().then_some(weight.clamp(0.0, 1.0))
                })
                .unwrap_or(0.0);
            (animated + acting).clamp(-4.0, 4.0) as f32
        })
        .collect()
}

pub fn morph_mesh(base: &MeshData, targets: &[MorphTarget], weights: &[f32]) -> MeshData {
    let mut mesh = base.clone();
    for (target, weight) in targets.iter().zip(weights.iter().copied()) {
        if weight == 0.0 {
            continue;
        }
        for (vertex, delta) in mesh.vertices.iter_mut().zip(&target.positions) {
            vertex.position += *delta * weight;
        }
        for (vertex, delta) in mesh.vertices.iter_mut().zip(&target.normals) {
            vertex.normal += *delta * weight;
        }
    }
    for (
        Vertex {
            position, normal, ..
        },
        original,
    ) in mesh.vertices.iter_mut().zip(&base.vertices)
    {
        *normal = normal.normalize_or(original.normal);
        if !position.is_finite() {
            *position = original.position;
        }
    }
    // Keep the base fit. Render extraction fits the vertices to the original Size.
    mesh
}
