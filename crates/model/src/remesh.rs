//! Rebuilds a surface from a grid (surface nets): parts that pass through each other merge and the
//! points become even.

use crate::mesh::{Corner, EditMesh, Face, Point, positive, room};
use crate::tri;
use panggung_core::glam::{DVec2, DVec3, Vec2};
use panggung_core::{Error, Result};
use std::collections::HashMap;

const MAX_CELLS: f64 = 8_000_000.0;

/// Where grid lines cross the surface: (line number, depth, direction in +1 / out -1).
type Hits = Vec<(u32, f64, i8)>;

/// Which side of a-b point `p` is on. Computed from a fixed order of the ends so that two triangles
/// sharing an edge never both claim or both reject a point on it.
fn left(a: DVec2, b: DVec2, p: DVec2) -> bool {
    let ahead = (a.x, a.y) < (b.x, b.y);
    let (u, v) = if ahead { (a, b) } else { (b, a) };
    (tri::cross(u, v, p) >= 0.0) == ahead
}

impl EditMesh {
    /// Rebuild with cells of size `voxel`. UVs, colors, tags, and bone weights are lost.
    pub fn remesh(&mut self, voxel: f32) -> Result<()> {
        positive("voxel", voxel)?;
        if !self.is_closed() {
            return Err(Error::new(
                "remesh needs a closed solid; close it first with fill_holes or solidify, then orient",
            ));
        }
        let (lo, hi) = self.bounds();
        let (size, step) = ((hi - lo).as_dvec3(), f64::from(voxel));
        let cells = (size / step + 4.0).element_product();
        if cells > MAX_CELLS {
            let least = (size.element_product() / MAX_CELLS)
                .cbrt()
                .max(size.max_element() / 1e4)
                * 1.1;
            return Err(Error::new(format!(
                "voxel {voxel} is too small for a mesh this large; use at least about {least:.4}"
            )));
        }
        let n = (size / step).ceil().to_array().map(|v| v as usize + 3);
        // Shifted irregularly so that grid lines do not lie in flat faces.
        let origin = lo.as_dvec3() - DVec3::new(1.4137, 1.3719, 1.4591) * step;
        let tris: Vec<[DVec3; 3]> = self
            .faces
            .iter()
            .flat_map(|f| {
                let p = self.positions(f);
                tri::polygon(&p)
                    .into_iter()
                    .map(move |t| t.map(|i| (p[i as usize].as_dvec3() - origin) / step))
            })
            .collect();
        // For axis a, the lines are numbered b + c * n[b] with b, c the two axes after it.
        let hits: Vec<Hits> = (0..3).map(|a| scan(&tris, a, n)).collect();
        let index = |c: [usize; 3]| c[0] + n[0] * (c[1] + n[1] * c[2]);
        let mut inside = vec![false; n[0] * n[1] * n[2]];
        for row in hits[0].chunk_by(|a, b| a.0 == b.0) {
            let (y, z) = (row[0].0 as usize % n[1], row[0].0 as usize / n[1]);
            let (mut depth, mut k) = (0i32, 0);
            for x in 0..n[0] {
                while k < row.len() && row[k].1 <= x as f64 {
                    depth += i32::from(row[k].2);
                    k += 1;
                }
                inside[index([x, y, z])] = depth > 0;
            }
        }
        // Each grid edge that crosses the surface contributes to the four cells around it and
        // becomes one face.
        let mut slot: HashMap<usize, u32> = HashMap::new();
        let mut sums: Vec<(DVec3, f64)> = vec![];
        let mut faces: Vec<[u32; 4]> = vec![];
        for a in 0..3 {
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            for i in 0..inside.len() {
                let at = [i % n[0], i / n[0] % n[1], i / n[0] / n[1]];
                if at[a] + 1 >= n[a] || at[b] == 0 || at[c] == 0 {
                    continue;
                }
                let mut next = at;
                next[a] += 1;
                let (here, there) = (inside[i], inside[index(next)]);
                if here == there {
                    continue;
                }
                let line = (at[b] + at[c] * n[b]) as u32;
                let low = at[a] as f64;
                let from = hits[a].partition_point(|h| (h.0, h.1) < (line, low));
                let near: Vec<f64> = hits[a][from..]
                    .iter()
                    .take_while(|h| h.0 == line && h.1 <= low + 1.0)
                    .map(|h| h.1)
                    .collect();
                let mut p = DVec3::from_array(at.map(|v| v as f64));
                p[a] = if near.is_empty() {
                    low + 0.5
                } else {
                    near.iter().sum::<f64>() / near.len() as f64
                };
                let mut quad = [(1, 1), (0, 1), (0, 0), (1, 0)].map(|(db, dc)| {
                    let mut cell = at;
                    cell[b] -= db;
                    cell[c] -= dc;
                    let id = *slot.entry(index(cell)).or_insert_with(|| {
                        sums.push((DVec3::ZERO, 0.0));
                        sums.len() as u32 - 1
                    });
                    let s = &mut sums[id as usize];
                    s.0 += p;
                    s.1 += 1.0;
                    id
                });
                if !here {
                    quad.reverse();
                }
                faces.push(quad);
            }
        }
        room(faces.len())?;
        if faces.is_empty() {
            return Err(Error::new(format!(
                "voxel {voxel} is too large, so the shape disappears; make it smaller"
            )));
        }
        let mut out = Self {
            points: sums
                .iter()
                .map(|(p, k)| Point::new((*p / *k * step + origin).as_vec3()))
                .collect(),
            faces: faces
                .iter()
                .map(|q| Face {
                    corners: q.iter().map(|p| Corner::new(*p, Vec2::ZERO)).collect(),
                    tags: 0,
                })
                .collect(),
            smooth: 60.0,
            ..Self::default()
        };
        out.clean();
        out.check()?;
        *self = out;
        Ok(())
    }
}

fn scan(tris: &[[DVec3; 3]], a: usize, n: [usize; 3]) -> Hits {
    let (b, c) = ((a + 1) % 3, (a + 2) % 3);
    let mut out: Hits = vec![];
    for t in tris {
        let normal = (t[1] - t[0]).cross(t[2] - t[0]);
        if normal[a] == 0.0 {
            continue;
        }
        let mut q = t.map(|p| DVec2::new(p[b], p[c]));
        if normal[a] < 0.0 {
            q.swap(1, 2);
        }
        let lo = q[0].min(q[1]).min(q[2]).ceil().max(DVec2::ZERO);
        let hi = q[0].max(q[1]).max(q[2]).floor();
        for y in lo.y as usize..=(hi.y.max(0.0) as usize).min(n[c] - 1) {
            for x in lo.x as usize..=(hi.x.max(0.0) as usize).min(n[b] - 1) {
                let p = DVec2::new(x as f64, y as f64);
                if left(q[0], q[1], p) && left(q[1], q[2], p) && left(q[2], q[0], p) {
                    let d = t[0][a]
                        - ((p.x - t[0][b]) * normal[b] + (p.y - t[0][c]) * normal[c]) / normal[a];
                    out.push((
                        (x + y * n[b]) as u32,
                        d,
                        if normal[a] < 0.0 { 1 } else { -1 },
                    ));
                }
            }
        }
    }
    out.sort_by(|p, q| p.0.cmp(&q.0).then(p.1.total_cmp(&q.1)));
    out
}
