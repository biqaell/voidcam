//! Bevels edges and points.
//!
//! Around each point the faces are divided into sectors separated by the beveled edges. Each sector
//! gets one new point, each edge becomes a row of quads with a curved profile, and a meeting of
//! three or more edges is closed with a small dome.

use crate::extrude::{room_along, too_wide};
use crate::mesh::{Corner, EditMesh, Face, Point, count, key, positive, room};
use panggung_core::glam::{DMat3, DVec3, Vec3};
use panggung_core::{Error, Result};
use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;

/// The face corners around one point, counterclockwise when seen from outside.
struct Fan {
    /// (face, corner)
    corners: Vec<(u32, usize)>,
    /// The opposite point of each edge: `spokes[i]` lies between corners i-1 and i. An open fan has
    /// one more.
    spokes: Vec<u32>,
    closed: bool,
}

/// A quarter-ellipse arc from `a` to `b` that is tangent to both sides of corner `c`.
fn arc(c: Vec3, a: Vec3, b: Vec3, t: f32) -> Vec3 {
    let (s, k) = (t * FRAC_PI_2).sin_cos();
    c + (a - c) * (1.0 - s) + (b - c) * (1.0 - k)
}

type Lists = HashMap<(u32, usize), Vec<Corner>>;

impl EditMesh {
    fn around(&self) -> Vec<Vec<(u32, usize)>> {
        let mut out = vec![vec![]; self.points.len()];
        for (f, face) in self.faces.iter().enumerate() {
            for (k, c) in face.corners.iter().enumerate() {
                out[c.point as usize].push((f as u32, k));
            }
        }
        out
    }

    fn side_points(&self, (f, k): (u32, usize)) -> (u32, u32) {
        let c = &self.faces[f as usize].corners;
        let n = c.len();
        (c[(k + 1) % n].point, c[(k + n - 1) % n].point)
    }

    fn fan(&self, v: u32, corners: &[(u32, usize)]) -> Result<Fan> {
        let odd = || {
            Error::new(format!(
                "Point {v} is shared by surfaces that only touch there, so it cannot be beveled. Try weld or orient first"
            ))
        };
        let mut starts: HashMap<u32, (u32, usize)> = HashMap::new();
        let mut ends = HashSet::new();
        for c in corners {
            let (next, prev) = self.side_points(*c);
            if starts.insert(next, *c).is_some() || !ends.insert(prev) {
                return Err(odd());
            }
        }
        let open = corners
            .iter()
            .find(|c| !ends.contains(&self.side_points(**c).0));
        let first = *open.unwrap_or(&corners[0]);
        let mut fan = Fan {
            corners: vec![],
            spokes: vec![self.side_points(first).0],
            closed: open.is_none(),
        };
        let mut at = Some(first);
        while let Some(c) = at {
            fan.corners.push(c);
            let (_, prev) = self.side_points(c);
            if prev == fan.spokes[0] {
                break;
            }
            fan.spokes.push(prev);
            at = starts.get(&prev).copied();
        }
        if fan.corners.len() != corners.len() {
            return Err(odd());
        }
        Ok(fan)
    }

    fn way(&self, v: u32, to: u32) -> Vec3 {
        (self.at(to) - self.at(v)).normalize_or_zero()
    }

    /// The point at distance `width` from both sides of a face corner.
    fn meet(&self, v: u32, (f, k): (u32, usize), width: f32) -> Vec3 {
        let (next, prev) = self.side_points((f, k));
        let (a, b) = (self.way(v, next), self.way(v, prev));
        let n = self.normal(f);
        let s = a.cross(b).dot(n);
        let o = self.at(v);
        if s.abs() < 0.05 {
            return o + n.cross(a).normalize_or_zero() * width;
        }
        o + (a + b) * (width / s)
    }

    /// Chamfer or round edges. `width` = the distance from the original edge on each face.
    pub fn bevel(&mut self, edges: &[[u32; 2]], width: f32, segments: u32) -> Result<Vec<u32>> {
        positive("width", width)?;
        count("segments", segments, 1, 64)?;
        let map = self.edges_map();
        let edges = self.pick_edges(edges, &map)?;
        for [a, b] in &edges {
            let g = map.at(*a, *b);
            let from = |s: &crate::mesh::Side| {
                self.faces[s.face as usize].corners[s.corner as usize].point
            };
            if g.len() != 2 || from(&g[0]) == from(&g[1]) {
                return Err(Error::new(format!(
                    "Edge {a}-{b} is not between exactly two faces with matching directions, so it cannot be beveled. Select with boundary = false or run orient"
                )));
            }
        }
        room(self.faces.len() + edges.len() * (segments * segments) as usize)?;
        self.edit(|m| m.bevel_edges(&edges, width, segments as usize))
    }

    fn bevel_edges(&mut self, edges: &[[u32; 2]], width: f32, segments: usize) -> Result<Vec<u32>> {
        let cut: HashSet<[u32; 2]> = edges.iter().copied().collect();
        let mut touched: Vec<u32> = edges.iter().flatten().copied().collect();
        touched.sort_unstable();
        touched.dedup();
        let around = self.around();
        let mut lists: Lists = HashMap::new();
        // The arc at end v of edge v-u, from the side of the face that holds u->v to the side of
        // the face that holds v->u.
        let mut arcs: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
        let mut caps: Vec<(Vec<u32>, (u32, usize), bool)> = vec![];
        for v in touched {
            let mut fan = self.fan(v, &around[v as usize])?;
            let is_cut = |s: u32| cut.contains(&key(v, s));
            if fan.closed {
                let turn = fan.spokes.iter().position(|s| is_cut(*s)).unwrap_or(0);
                fan.corners.rotate_left(turn);
                fan.spokes.rotate_left(turn);
            }
            let m = fan.corners.len();
            let o = self.at(v);
            let base = self.points[v as usize];
            let spoke = |i: usize| fan.spokes[i % fan.spokes.len()];
            let cuts: Vec<usize> = (0..fan.spokes.len())
                .filter(|i| is_cut(spoke(*i)))
                .collect();
            // Slide along edge `along` until at distance `width` from the beveled edges.
            let slide = |m: &Self, along: u32, from: &[u32]| {
                let d = m.way(v, along);
                let far: f32 = from
                    .iter()
                    .map(|f| width / d.cross(m.way(v, *f)).length().max(0.2))
                    .sum::<f32>()
                    / from.len() as f32;
                o + d * far
            };
            if fan.closed && cuts.len() == 1 {
                let e = spoke(0);
                let first = slide(self, spoke(1), &[e]);
                let first_id = self.add(base.moved(first));
                let last_id = if m == 2 {
                    first_id
                } else {
                    let last = slide(self, spoke(m - 1), &[e]);
                    self.add(base.moved(last))
                };
                let row = self.arc_row(v, e, last_id, first_id, segments, None);
                lists.insert(
                    fan.corners[0],
                    vec![self.slide_corner(fan.corners[0], first_id)],
                );
                let end = fan.corners[m - 1];
                lists.insert(end, vec![self.slide_corner(end, last_id)]);
                if m == 3 {
                    let c = fan.corners[1];
                    lists.insert(c, row.iter().map(|p| self.slide_corner(c, *p)).collect());
                } else if m > 3 {
                    let keep = |m: &Self, (f, k): (u32, usize)| m.faces[f as usize].corners[k];
                    let (a, b) = (fan.corners[1], fan.corners[m - 2]);
                    lists.insert(a, vec![keep(self, a), self.slide_corner(a, first_id)]);
                    lists.insert(b, vec![self.slide_corner(b, last_id), keep(self, b)]);
                    let mut ring = vec![v];
                    ring.extend(&row);
                    caps.push((ring, a, false));
                }
                arcs.insert((v, e), row);
                continue;
            }
            // Sector boundaries in units of edges; an open fan has extra sectors at both ends.
            let mut bounds = cuts.clone();
            if fan.closed {
                bounds.push(m);
            } else {
                bounds.insert(0, 0);
                bounds.push(m);
            }
            let mut corners = vec![];
            for w in bounds.windows(2) {
                let (s, t) = (w[0], w[1]);
                let at = if !fan.closed && s == 0 {
                    slide(self, spoke(0), &[spoke(t)])
                } else if !fan.closed && t == m {
                    slide(self, spoke(m), &[spoke(s)])
                } else if t - s == 1 {
                    self.meet(v, fan.corners[s], width)
                } else {
                    slide(self, spoke((s + t) / 2), &[spoke(s), spoke(t)])
                };
                let id = self.add(base.moved(at));
                corners.push(id);
                for c in &fan.corners[s..t] {
                    lists.insert(*c, vec![self.slide_corner(*c, id)]);
                }
            }
            let n = corners.len();
            let mut rim: Vec<u32> = vec![];
            for (i, c) in cuts.iter().enumerate() {
                let e = spoke(*c);
                let (before, after) = if fan.closed {
                    (corners[(i + n - 1) % n], corners[i])
                } else {
                    (corners[i], corners[i + 1])
                };
                let row = if fan.closed && cuts.len() == 2 && i == 1 {
                    // Two connected edges use the same arc.
                    let mut r = arcs[&(v, spoke(cuts[0]))].clone();
                    r.reverse();
                    r
                } else {
                    let elbow = (fan.closed && cuts.len() == 2).then_some(o);
                    self.arc_row(v, e, before, after, segments, elbow)
                };
                rim.extend(&row[..segments]);
                if !fan.closed && i + 1 == cuts.len() {
                    rim.push(after);
                }
                arcs.insert((v, e), row);
            }
            if fan.closed && cuts.len() > 2 {
                caps.push((rim, fan.corners[0], true));
            } else if !fan.closed && cuts.len() > 1 {
                caps.push((rim, fan.corners[0], false));
            }
        }
        self.check_room(&lists, "width", width)?;
        let first = self.faces.len();
        let mut strips = vec![];
        for &[a, b] in edges {
            strips.push(self.strip(a, b, &arcs, &around, &lists));
        }
        for s in strips {
            self.faces.extend(s);
        }
        for (ring, source, round) in caps {
            self.dome(&ring, source, if round { segments } else { 1 });
        }
        let made = (first as u32..self.faces.len() as u32).collect();
        self.apply(&lists, &cut);
        Ok(made)
    }

    fn slide_corner(&self, (f, k): (u32, usize), id: u32) -> Corner {
        self.slide(f, k, id)
    }

    /// The arc points at point `v` across the edge toward `e`.
    fn arc_row(
        &mut self,
        v: u32,
        e: u32,
        from: u32,
        to: u32,
        segments: usize,
        elbow: Option<Vec3>,
    ) -> Vec<u32> {
        let (a, b, o) = (self.at(from), self.at(to), self.at(v));
        let d = self.way(v, e);
        let c = elbow.unwrap_or_else(|| o + d * (((a - o).dot(d) + (b - o).dot(d)) * 0.5));
        let base = self.points[v as usize];
        let mut row = vec![from];
        for i in 1..segments {
            row.push(if from == to {
                from
            } else {
                self.add(base.moved(arc(c, a, b, i as f32 / segments as f32)))
            });
        }
        row.push(to);
        row
    }

    fn check_room(&self, lists: &Lists, name: &str, value: f32) -> Result<()> {
        let mut most = f32::MAX;
        let mut faces: Vec<u32> = lists.keys().map(|k| k.0).collect();
        faces.sort_unstable();
        faces.dedup();
        for f in faces {
            let c = &self.faces[f as usize].corners;
            for i in 0..c.len() {
                let j = (i + 1) % c.len();
                let (a, b) = (self.at(c[i].point), self.at(c[j].point));
                let moved = |k: usize, last: bool, o: Vec3| {
                    lists.get(&(f, k)).map_or(Vec3::ZERO, |l| {
                        self.at(if last { l[l.len() - 1] } else { l[0] }.point) - o
                    })
                };
                most = most.min(room_along(b - a, moved(i, true, a), moved(j, false, b)));
            }
        }
        if most <= 1.0 {
            return Err(too_wide(name, value, most));
        }
        Ok(())
    }

    /// Replace the old corners with their new list.
    fn apply(&mut self, lists: &Lists, cut: &HashSet<[u32; 2]>) {
        let mut faces: Vec<u32> = lists.keys().map(|k| k.0).collect();
        faces.sort_unstable();
        faces.dedup();
        for f in faces {
            let old = std::mem::take(&mut self.faces[f as usize].corners);
            let new: Vec<Vec<Corner>> = old
                .iter()
                .enumerate()
                .map(|(k, c)| lists.get(&(f, k)).cloned().unwrap_or_else(|| vec![*c]))
                .collect();
            for i in 0..old.len() {
                let j = (i + 1) % old.len();
                let edge = [old[i].point, old[j].point];
                if !cut.contains(&key(edge[0], edge[1])) {
                    self.copy_edge(edge, [new[i][new[i].len() - 1].point, new[j][0].point]);
                }
            }
            self.faces[f as usize].corners = new.concat();
        }
    }

    /// The row of quads that replaces edge a-b.
    fn strip(
        &self,
        a: u32,
        b: u32,
        arcs: &HashMap<(u32, u32), Vec<u32>>,
        around: &[Vec<(u32, usize)>],
        lists: &Lists,
    ) -> Vec<Face> {
        let (low, high) = (&arcs[&(a, b)], &arcs[&(b, a)]);
        let segments = low.len() - 1;
        // Face `from` holds b->a, face `to` holds a->b.
        let find = |v: u32, other: u32, next: bool| {
            around[v as usize].iter().copied().find(|c| {
                let (n, p) = self.side_points(*c);
                if next { n == other } else { p == other }
            })
        };
        let (Some(fa), Some(ta), Some(fb), Some(tb)) = (
            find(a, b, false),
            find(a, b, true),
            find(b, a, true),
            find(b, a, false),
        ) else {
            return vec![];
        };
        let old = |(f, k): (u32, usize)| self.faces[f as usize].corners[k];
        let new = |c: (u32, usize), point: u32| {
            lists[&c]
                .iter()
                .find(|x| x.point == point)
                .copied()
                .unwrap_or_else(|| old(c))
        };
        // UVs follow the nearest face up to the original edge in the middle of the arc.
        let corner = |from: (u32, usize), to: (u32, usize), row: &[u32], j: usize, left: bool| {
            let t = j as f32 / segments as f32;
            let (f0, t0) = (old(from), old(to));
            let joined = f0.uv.distance_squared(t0.uv) < 1e-10;
            let ends = (row[0], row[row.len() - 1]);
            if t <= 0.5 && (left || joined) {
                new(from, ends.0).lerp(&f0, t * 2.0, row[j])
            } else if t >= 0.5 && (!left || joined) {
                t0.lerp(&new(to, ends.1), t * 2.0 - 1.0, row[j])
            } else if left {
                f0.on(row[j])
            } else {
                t0.on(row[j])
            }
        };
        let back: Vec<u32> = high.iter().rev().copied().collect();
        let tags = self.faces[fa.0 as usize].tags & self.faces[ta.0 as usize].tags;
        (0..segments)
            .map(|j| {
                let left = 2 * j < segments;
                Face {
                    corners: vec![
                        corner(fa, ta, low, j, left),
                        corner(fb, tb, &back, j, left),
                        corner(fb, tb, &back, j + 1, left),
                        corner(fa, ta, low, j + 1, left),
                    ],
                    tags,
                }
            })
            .collect()
    }

    /// Close the loop `rim`: one polygon, or a smooth dome when `segments` is more than 1.
    fn dome(&mut self, rim: &[u32], source: (u32, usize), segments: usize) {
        let corner = |m: &Self, id: u32| m.slide_corner(source, id);
        let mut ring: Vec<Corner> = rim.iter().map(|p| corner(self, *p)).collect();
        if segments == 1 {
            self.faces.push(Face {
                corners: ring,
                tags: 0,
            });
            return;
        }
        let at: Vec<Vec3> = rim.iter().map(|p| self.at(*p)).collect();
        let n = at.len();
        let mean = at.iter().sum::<Vec3>() / n as f32;
        let ball = fit_ball(&at, mean);
        let w = 1.0 / n as f32;
        let base: Point = self.blend(&rim.iter().map(|p| (*p, w)).collect::<Vec<_>>());
        let place = |b: Vec3, t: f32| match ball {
            Some((o, pole)) => {
                let (from, to) = (
                    (b - o).length(),
                    at.iter().map(|p| p.distance(o)).sum::<f32>() * w,
                );
                let d = (b - o) / from;
                let angle = d.angle_between(pole);
                let turn = panggung_core::glam::Quat::from_axis_angle(
                    d.cross(pole).normalize_or(Vec3::Y),
                    angle * t,
                );
                o + turn * d * (from + (to - from) * t)
            }
            None => b.lerp(mean, t),
        };
        let rings = (segments / 2).max(1);
        for r in 1..rings {
            let t = r as f32 / rings as f32;
            let next: Vec<Corner> = at
                .iter()
                .map(|b| {
                    let id = self.add(base.moved(place(*b, t)));
                    corner(self, id)
                })
                .collect();
            for i in 0..n {
                let j = (i + 1) % n;
                self.faces.push(Face {
                    corners: vec![ring[i], ring[j], next[j], next[i]],
                    tags: 0,
                });
            }
            ring = next;
        }
        let id = self.add(base.moved(place(at[0], 1.0)));
        let middle = corner(self, id);
        for i in 0..n {
            self.faces.push(Face {
                corners: vec![ring[i], ring[(i + 1) % n], middle],
                tags: 0,
            });
        }
    }

    /// Cut the corner at the selected points; `segments` above 1 rounds it.
    pub fn bevel_points(&mut self, points: &[u32], width: f32, segments: u32) -> Result<Vec<u32>> {
        positive("width", width)?;
        count("segments", segments, 1, 64)?;
        let points = self.pick_points(points)?;
        room(self.faces.len() + points.len() * (4 * segments * segments) as usize)?;
        let segments = segments as usize;
        self.edit(|m| {
            let around = m.around();
            let mut lists: Lists = HashMap::new();
            let mut caps = vec![];
            for v in points {
                let fan = m.fan(v, &around[v as usize])?;
                let base = m.points[v as usize];
                let ends: Vec<u32> = fan
                    .spokes
                    .iter()
                    .map(|s| {
                        let at = base.at + m.way(v, *s) * width;
                        m.add(base.moved(at))
                    })
                    .collect();
                let mut rim = vec![];
                let mut last: Vec<u32> = vec![];
                for (i, c) in fan.corners.iter().enumerate() {
                    let (a, b) = (ends[i], ends[(i + 1) % ends.len()]);
                    let row = if fan.corners.len() == 2 && fan.closed && i == 1 {
                        last.iter().rev().copied().collect()
                    } else {
                        m.arc_row(v, v, a, b, segments, Some(base.at))
                    };
                    lists.insert(
                        *c,
                        row.iter().rev().map(|p| m.slide_corner(*c, *p)).collect(),
                    );
                    rim.extend(&row[..segments]);
                    last = row;
                }
                if fan.closed && fan.corners.len() > 2 {
                    caps.push((rim, fan.corners[0]));
                }
            }
            m.check_room(&lists, "width", width)?;
            let first = m.faces.len() as u32;
            for (rim, source) in caps {
                m.dome(&rim, source, segments);
            }
            let made = (first..m.faces.len() as u32).collect();
            m.apply(&lists, &HashSet::new());
            Ok(made)
        })
    }
}

/// The sphere that best passes through the points, as (center, pole direction). `None` when the
/// shape is not like a sphere.
fn fit_ball(at: &[Vec3], mean: Vec3) -> Option<(Vec3, Vec3)> {
    let (mut m, mut r) = (DMat3::ZERO, DVec3::ZERO);
    let square: f64 = at
        .iter()
        .map(|p| (*p - mean).as_dvec3().length_squared())
        .sum::<f64>()
        / at.len() as f64;
    for p in at {
        let d = (*p - mean).as_dvec3();
        m += DMat3::from_cols(d * d.x, d * d.y, d * d.z);
        r += d * ((d.length_squared() - square) * 0.5);
    }
    // Points that are nearly coplanar do not determine a sphere.
    if m.determinant().abs() < (square * at.len() as f64).powi(3) * 1e-6 {
        return None;
    }
    let o = mean + (m.inverse() * r).as_vec3();
    let radius = at.iter().map(|p| p.distance(o)).sum::<f32>() / at.len() as f32;
    let pole = at
        .iter()
        .map(|p| (*p - o).normalize_or_zero())
        .sum::<Vec3>()
        .try_normalize()?;
    let good = at.iter().all(|p| {
        let d = *p - o;
        (d.length() - radius).abs() < radius * 0.25 && d.dot(pole) > 0.0
    });
    (o.is_finite() && good).then_some((o, pole))
}
