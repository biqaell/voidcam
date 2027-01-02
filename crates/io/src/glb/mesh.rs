//! glTF primitives -> `MeshData`.

use super::{MAX_COUNT, Source, direction, material};
use crate::Warnings;
use gltf::Semantic;
use gltf::mesh::Mode;
use std::collections::HashMap;
use voidcam_core::glam::{Affine3A, Mat3, Vec2, Vec3, Vec4};
use voidcam_core::{AssetKey, Assets, Error, MeshData, MorphTarget, Result, Vertex};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Plain,
    /// The whole mesh is attached to a single bone.
    Rigid,
    /// Number of bones in the skin.
    Skin(usize),
}

type Made = Option<(AssetKey, Vec3, Vec3)>;
type Variant = (usize, usize, Kind, [u32; 12], bool);

#[derive(Default)]
pub struct Meshes {
    made: HashMap<Variant, Made>,
    /// Number of variants per primitive, so that keys are always the same for the same file.
    variants: HashMap<(usize, usize), usize>,
    total: usize,
    morph_total: usize,
}

impl Meshes {
    /// Key and bounding box of the mesh after `bake` is baked in; `None` when it has no triangles.
    #[allow(clippy::too_many_arguments)]
    pub fn get(
        &mut self,
        source: &Source,
        mesh: usize,
        prim: &gltf::Primitive,
        kind: Kind,
        bake: Affine3A,
        flip: bool,
        assets: &mut Assets,
        warn: &mut Warnings,
    ) -> Result<Made> {
        // `+ 0.0` makes negative zero equal to zero.
        let bits = bake.to_cols_array().map(|v| (v + 0.0).to_bits());
        let variant = (mesh, prim.index(), kind, bits, flip);
        if let Some(made) = self.made.get(&variant) {
            return Ok(made.clone());
        }
        let made = match read(source, prim, kind, warn)? {
            Some((mut data, mut morphs)) => {
                self.total += data.vertices.len();
                if self.total > MAX_COUNT {
                    return Err(Error::new("this file has too many vertices"));
                }
                transform(&mut data, bake, flip)
                    .map_err(|e| Error::new(format!("mesh {mesh}: {e}")))?;
                self.morph_total += data.vertices.len() * morphs.len();
                if self.morph_total > 4_000_000 {
                    return Err(Error::new("this file has too many morph deltas"));
                }
                transform_deltas(&mut morphs, bake);
                let count = self.variants.entry((mesh, prim.index())).or_default();
                let suffix = if *count == 0 {
                    String::new()
                } else {
                    format!(":v{count}")
                };
                *count += 1;
                let key: AssetKey =
                    format!("{}#mesh{mesh}.{}{suffix}", source.key, prim.index()).into();
                let (min, max) = (data.min, data.max);
                if !morphs.is_empty() {
                    assets.morphs.insert(key.clone(), morphs.into());
                }
                assets
                    .meshes
                    .entry(key.clone())
                    .or_insert_with(|| data.into());
                Some((key, min, max))
            }
            None => None,
        };
        self.made.insert(variant, made.clone());
        Ok(made)
    }
}

fn transform(data: &mut MeshData, bake: Affine3A, flip: bool) -> Result<()> {
    let m = Mat3::from(bake.matrix3);
    let normal = if m.determinant().abs() > 1e-30 {
        m.inverse().transpose()
    } else {
        m
    };
    (data.min, data.max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    // Mirrored normals follow the triangle winding, which is flipped as well.
    for v in &mut data.vertices {
        v.position = bake.transform_point3(v.position);
        v.normal = (normal * v.normal).normalize_or(Vec3::Y);
        if !v.position.is_finite() || !v.uv.is_finite() || !v.color.is_finite() {
            return Err(Error::new("some vertices contain invalid numbers"));
        }
        data.min = data.min.min(v.position);
        data.max = data.max.max(v.position);
    }
    if flip {
        for t in data.indices.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
    }
    Ok(())
}

fn transform_deltas(targets: &mut [MorphTarget], bake: Affine3A) {
    let m = Mat3::from(bake.matrix3);
    let normal = if m.determinant().abs() > 1e-30 {
        m.inverse().transpose()
    } else {
        m
    };
    for target in targets {
        for v in &mut target.positions {
            *v = m * *v;
        }
        for v in &mut target.normals {
            *v = normal * *v;
        }
    }
}

fn read_targets(
    source: &Source,
    prim: &gltf::Primitive,
    count: usize,
    order: Option<&[u32]>,
) -> Result<Vec<MorphTarget>> {
    let targets = prim.morph_targets();
    if targets.len() > 64 || order.map_or(count, <[u32]>::len) * targets.len() > 4_000_000 {
        return Err(Error::new("primitive has too many morph deltas"));
    }
    let read = |accessor: Option<gltf::Accessor>, positions| {
        let Some(a) = accessor else { return Ok(vec![]) };
        if a.count() != count {
            return Err(Error::new("morph target does not match base vertex count"));
        }
        let raw = source.read(&a, &[3])?;
        let points: Vec<_> = raw
            .as_chunks::<3>()
            .0
            .iter()
            .map(|v| {
                let v = Vec3::from(*v);
                if positions {
                    source.point(v)
                } else {
                    direction(v)
                }
            })
            .collect();
        if !points.iter().all(|v| v.is_finite()) {
            return Err(Error::new("morph target contains invalid numbers"));
        }
        Ok(match order {
            Some(indices) => indices.iter().map(|i| points[*i as usize]).collect(),
            None => points,
        })
    };
    targets
        .map(|target| {
            Ok(MorphTarget {
                positions: read(target.positions(), true)?,
                normals: read(target.normals(), false)?,
            })
        })
        .collect()
}

fn read(
    source: &Source,
    prim: &gltf::Primitive,
    kind: Kind,
    warn: &mut Warnings,
) -> Result<Option<(MeshData, Vec<MorphTarget>)>> {
    let Some(position) = prim.get(&Semantic::Positions) else {
        return Ok(None);
    };
    let position = source.read(&position, &[3])?;
    let count = position.len() / 3;
    if count == 0 {
        return Ok(None);
    }
    let flat = |semantic: Semantic, dims: &[usize]| -> Result<Option<Vec<f32>>> {
        let Some(a) = prim.get(&semantic) else {
            return Ok(None);
        };
        if a.count() != count {
            return Err(Error::new(format!(
                "the number of {semantic:?} does not match the number of vertices"
            )));
        }
        source.read(&a, dims).map(Some)
    };
    let normal = flat(Semantic::Normals, &[3])?;
    let (set, place) = material::uv(source, &prim.material(), warn);
    let uv = flat(Semantic::TexCoords(set), &[2])?;
    let color = flat(Semantic::Colors(0), &[3, 4])?;
    let mut vertices: Vec<Vertex> = position
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| Vertex {
            position: source.point(Vec3::from(*p)),
            color: Vec4::ONE,
            ..Vertex::default()
        })
        .collect();
    if let Some(list) = &normal {
        for (v, n) in vertices.iter_mut().zip(list.as_chunks::<3>().0) {
            v.normal = direction(Vec3::from(*n));
        }
    }
    if let Some(list) = &uv {
        for (v, t) in vertices.iter_mut().zip(list.as_chunks::<2>().0) {
            v.uv = place.transform_point2(Vec2::from(*t));
        }
        material::check_wrap(&prim.material(), &vertices, warn);
    }
    if let Some(list) = &color {
        for (v, c) in vertices
            .iter_mut()
            .zip(list.chunks_exact(list.len() / count))
        {
            v.color = Vec4::new(c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.0));
        }
    }
    match kind {
        Kind::Plain => {}
        Kind::Rigid => vertices.iter_mut().for_each(|v| v.weights = Vec4::X),
        Kind::Skin(joints) => weights(source, prim, joints, &mut vertices, warn)?,
    }

    let order = match prim.indices() {
        Some(a) => source.indices(&a)?,
        None => (0..count as u32).collect(),
    };
    if let Some(bad) = order.iter().find(|i| **i as usize >= count) {
        return Err(Error::new(format!(
            "triangle index {bad} exceeds the vertex count {count}"
        )));
    }
    let mut indices = match prim.mode() {
        Mode::Triangles => {
            let mut order = order;
            order.truncate(order.len() / 3 * 3);
            order
        }
        Mode::TriangleStrip => order
            .windows(3)
            .enumerate()
            .flat_map(|(i, t)| {
                if i % 2 == 0 {
                    [t[0], t[1], t[2]]
                } else {
                    [t[1], t[0], t[2]]
                }
            })
            .collect(),
        Mode::TriangleFan => order
            .windows(2)
            .skip(1)
            .flat_map(|t| [order[0], t[0], t[1]])
            .collect(),
        _ => {
            warn.once("mode", || {
                "Lines and points (non-triangle primitives) are not supported yet and are skipped"
                    .into()
            });
            return Ok(None);
        }
    };
    if indices.is_empty() {
        return Ok(None);
    }
    let morphs = read_targets(
        source,
        prim,
        count,
        normal.is_none().then_some(indices.as_slice()),
    )?;
    if normal.is_none() {
        // glTF rule: no normals means every triangle is flat.
        vertices = indices.iter().map(|i| vertices[*i as usize]).collect();
        for t in vertices.as_chunks_mut::<3>().0 {
            let [a, b, c] = [t[0].position, t[1].position, t[2].position];
            let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
            t.iter_mut().for_each(|v| v.normal = n);
        }
        indices = (0..vertices.len() as u32).collect();
    }
    Ok(Some((
        MeshData {
            vertices,
            indices,
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        },
        morphs,
    )))
}

/// The four largest influences per vertex, summing to 1.
fn weights(
    source: &Source,
    prim: &gltf::Primitive,
    joints: usize,
    vertices: &mut [Vertex],
    warn: &mut Warnings,
) -> Result<()> {
    let mut sets = vec![];
    for set in 0.. {
        let pair = prim
            .get(&Semantic::Joints(set))
            .zip(prim.get(&Semantic::Weights(set)));
        let Some((j, w)) = pair else { break };
        let (j, w) = (source.read(&j, &[4])?, source.read(&w, &[4])?);
        if j.len() != vertices.len() * 4 || w.len() != j.len() {
            return Err(Error::new(
                "the number of bone weights does not match the number of vertices",
            ));
        }
        sets.push((j, w));
    }
    if sets.len() > 1 {
        warn.once("weights", || {
            "Vertices with more than 4 bones are reduced to the 4 largest influences".into()
        });
    }
    let mut all: Vec<(f32, u16)> = vec![];
    for (i, v) in vertices.iter_mut().enumerate() {
        all.clear();
        for (j, w) in &sets {
            for k in i * 4..i * 4 + 4 {
                if w[k].is_nan() || w[k] <= 0.0 {
                    continue;
                }
                if j[k] as usize >= joints {
                    return Err(Error::new(format!(
                        "vertex {i} uses bone {} but the skin only has {joints}",
                        j[k]
                    )));
                }
                all.push((w[k], j[k] as u16));
            }
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.truncate(4);
        let sum: f32 = all.iter().map(|a| a.0).sum();
        if !(sum.is_normal() && sum > 0.0) {
            v.weights = Vec4::X;
            continue;
        }
        for (k, (w, j)) in all.iter().enumerate() {
            v.weights[k] = w / sum;
            v.joints[k] = *j;
        }
    }
    Ok(())
}
