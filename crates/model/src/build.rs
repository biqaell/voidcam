//! Conversion from and to `MeshData`, including normal computation.

use crate::mesh::{
    Corner, EditMesh, Face, Point, Side, Union, bounds, cluster, degrees_between, newell,
};
use crate::tri;
use panggung_core::glam::{Vec2, Vec3, Vec4};
use panggung_core::{MeshData, Vertex};
use std::collections::HashMap;

impl EditMesh {
    /// Coincident points are merged. An edge whose normals are split at both ends becomes a sharp
    /// edge. Triangles with invalid indices or numbers are skipped.
    pub fn from_mesh(data: &MeshData) -> Self {
        let at: Vec<Vec3> = data
            .vertices
            .iter()
            .map(|v| {
                if v.position.is_finite() {
                    v.position
                } else {
                    Vec3::ZERO
                }
            })
            .collect();
        let (min, max) = bounds(at.iter().copied());
        let mut set = cluster(&at, (max - min).length() * 1e-6);
        let mut mesh = Self::default();
        let mut slot = vec![u32::MAX; at.len()];
        for (i, v) in data.vertices.iter().enumerate() {
            let r = set.root(i as u32) as usize;
            if r == i {
                slot[i] = mesh.points.len() as u32;
                let weighted = v.weights.is_finite() && v.weights.min_element() >= 0.0;
                mesh.points.push(Point {
                    at: at[i],
                    joints: v.joints,
                    weights: if weighted { v.weights } else { Vec4::ZERO },
                    tags: 0,
                });
            } else {
                slot[i] = slot[r];
            }
        }
        let mut normals = vec![];
        for t in data.indices.as_chunks::<3>().0 {
            let Some(v) = t
                .iter()
                .map(|i| data.vertices.get(*i as usize))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let p = t.map(|i| slot[i as usize]);
            if p[0] == p[1]
                || p[1] == p[2]
                || p[0] == p[2]
                || v.iter().any(|v| !v.position.is_finite())
            {
                continue;
            }
            let corners = (0..3)
                .map(|i| Corner {
                    point: p[i],
                    uv: if v[i].uv.is_finite() {
                        v[i].uv
                    } else {
                        Vec2::ZERO
                    },
                    color: if v[i].color.is_finite() {
                        v[i].color
                    } else {
                        Vec4::ONE
                    },
                })
                .collect();
            mesh.faces.push(Face { corners, tags: 0 });
            normals.push([v[0].normal, v[1].normal, v[2].normal]);
        }
        if !normals.is_empty() && normals.iter().flatten().all(|n| n.length_squared() > 0.25) {
            mesh.smooth = 180.0;
            let differ = |a: Vec3, b: Vec3| a.normalize().dot(b.normalize()) < 0.9995;
            for g in mesh.edges_map().groups() {
                let [a, b] = g else { continue };
                let n = |s: &Side, next: u32| {
                    normals[s.face as usize][((s.corner + next) % 3) as usize]
                };
                if differ(n(a, 0), n(b, 1)) && differ(n(a, 1), n(b, 0)) {
                    mesh.sharp.insert(a.key);
                }
            }
        }
        mesh.clean();
        mesh
    }

    /// The final drawable form: normals are computed from the folds, polygons are split into
    /// triangles.
    pub fn build(&self) -> MeshData {
        let normals = self.corner_normals();
        let skinned = self.points.iter().any(|p| p.weights != Vec4::ZERO);
        let mut out = MeshData::default();
        let mut seen: HashMap<[u32; 10], u32> = HashMap::new();
        let mut at = 0;
        for f in &self.faces {
            let ids: Vec<u32> = f
                .corners
                .iter()
                .zip(&normals[at..])
                .map(|(c, n)| {
                    let mut k = [0; 10];
                    k[0] = c.point;
                    k[1..4].copy_from_slice(&n.to_array().map(f32::to_bits));
                    k[4..6].copy_from_slice(&c.uv.to_array().map(f32::to_bits));
                    k[6..].copy_from_slice(&c.color.to_array().map(f32::to_bits));
                    *seen.entry(k).or_insert_with(|| {
                        let p = &self.points[c.point as usize];
                        let sum = p.weights.element_sum();
                        out.vertices.push(Vertex {
                            position: p.at,
                            normal: *n,
                            uv: c.uv,
                            color: c.color,
                            joints: p.joints,
                            weights: match (skinned, sum > 0.0) {
                                (true, true) => p.weights / sum,
                                (true, false) => Vec4::X,
                                _ => Vec4::ZERO,
                            },
                        });
                        out.vertices.len() as u32 - 1
                    })
                })
                .collect();
            at += f.corners.len();
            for t in tri::polygon(&self.positions(f)) {
                out.indices.extend(t.map(|i| ids[i as usize]));
            }
        }
        if skinned {
            for v in &mut out.vertices {
                if v.weights == Vec4::X {
                    v.joints = [v.joints[0], 0, 0, 0];
                }
            }
        }
        (out.min, out.max) = bounds(out.vertices.iter().map(|v| v.position));
        out
    }

    /// Normals per face corner, in order. Weighted by area so that large faces next to a bevel
    /// still look flat.
    fn corner_normals(&self) -> Vec<Vec3> {
        let mut start = Vec::with_capacity(self.faces.len());
        let mut total = 0u32;
        for f in &self.faces {
            start.push(total);
            total += f.corners.len() as u32;
        }
        let area: Vec<Vec3> = self
            .faces
            .iter()
            .map(|f| newell(&self.positions(f)))
            .collect();
        let unit: Vec<Vec3> = area.iter().map(|a| a.normalize_or_zero()).collect();
        let mut set = Union::new(total as usize);
        for g in self.edges_map().groups() {
            let [a, b] = g else { continue };
            let (fa, fb) = (a.face as usize, b.face as usize);
            let same_way = self.faces[fa].corners[a.corner as usize].point
                == self.faces[fb].corners[b.corner as usize].point;
            if same_way
                || self.sharp.contains(&a.key)
                || degrees_between(unit[fa], unit[fb]) > self.smooth
            {
                continue;
            }
            let id = |s: &Side, next: u32| {
                start[s.face as usize]
                    + (s.corner + next) % self.faces[s.face as usize].corners.len() as u32
            };
            set.join(id(a, 0), id(b, 1));
            set.join(id(a, 1), id(b, 0));
        }
        let mut weighted = Vec::with_capacity(total as usize);
        let mut owner = Vec::with_capacity(total as usize);
        for (i, f) in self.faces.iter().enumerate() {
            let p = self.positions(f);
            for k in 0..p.len() {
                let (a, b) = (
                    p[(k + p.len() - 1) % p.len()] - p[k],
                    p[(k + 1) % p.len()] - p[k],
                );
                weighted.push(area[i] * a.cross(b).length().atan2(a.dot(b)));
                owner.push(i);
            }
        }
        let mut sum = vec![Vec3::ZERO; total as usize];
        for (i, w) in weighted.iter().enumerate() {
            sum[set.root(i as u32) as usize] += *w;
        }
        // At the tip of a cone the average of a whole fan points upward and ruins the shading; use
        // only the nearest neighbors.
        let mut fans: HashMap<u32, Vec<u32>> = HashMap::new();
        for i in 0..total {
            let r = set.root(i);
            if degrees_between(sum[r as usize], unit[owner[i as usize]]) > self.smooth {
                fans.entry(r).or_default();
            }
        }
        if !fans.is_empty() {
            for i in 0..total {
                if let Some(list) = fans.get_mut(&set.root(i)) {
                    list.push(i);
                }
            }
        }
        (0..total)
            .map(|i| {
                let r = set.root(i);
                let own = unit[owner[i as usize]];
                let mut n = sum[r as usize];
                if let Some(fan) = fans.get(&r)
                    && degrees_between(n, own) > self.smooth
                {
                    n = fan
                        .iter()
                        .filter(|j| degrees_between(unit[owner[**j as usize]], own) <= self.smooth)
                        .map(|j| weighted[*j as usize])
                        .sum();
                }
                n.try_normalize()
                    .or_else(|| own.try_normalize())
                    .unwrap_or(Vec3::Y)
            })
            .collect()
    }
}
