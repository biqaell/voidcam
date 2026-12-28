//! Reduces the number of triangles with quadric error (Garland-Heckbert).

use crate::mesh::{Corner, EditMesh, newell, number};
use panggung_core::Result;
use panggung_core::glam::{DMat3, DVec3, Vec3};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// The sum of squared distances to a set of planes: p'Ap + 2b'p + c.
#[derive(Clone, Copy, Default)]
struct Quadric {
    a: DMat3,
    b: DVec3,
    c: f64,
}

impl Quadric {
    const NONE: Self = Self {
        a: DMat3::ZERO,
        b: DVec3::ZERO,
        c: 0.0,
    };
    fn plane(n: DVec3, o: DVec3, w: f64) -> Self {
        let d = -n.dot(o);
        Self {
            a: DMat3::from_cols(n * n.x, n * n.y, n * n.z) * w,
            b: n * (d * w),
            c: d * d * w,
        }
    }
    fn add(&mut self, q: &Self) {
        self.a += q.a;
        self.b += q.b;
        self.c += q.c;
    }
    fn cost(&self, p: DVec3) -> f64 {
        (p.dot(self.a * p) + 2.0 * self.b.dot(p) + self.c).max(0.0)
    }
}

struct Candidate {
    cost: f64,
    a: u32,
    b: u32,
    versions: (u32, u32),
    at: Vec3,
}
impl PartialEq for Candidate {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Candidate {
    /// Reversed: the heap yields the cheapest first.
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost
            .total_cmp(&self.cost)
            .then((o.a, o.b).cmp(&(self.a, self.b)))
    }
}

struct Work {
    mesh: EditMesh,
    around: Vec<Vec<u32>>,
    quadrics: Vec<Quadric>,
    versions: Vec<u32>,
    rim: Vec<bool>,
}

impl EditMesh {
    /// Keep roughly the fraction `ratio` of the triangles. Hole edges, sharp edges, and UV seams
    /// keep their shape.
    pub fn decimate(&mut self, ratio: f32) -> Result<()> {
        number("ratio", ratio, 0.0, 1.0)?;
        let mut next = self.clone();
        next.triangulate(None)?;
        let total = next.faces.len();
        let target = ((total as f64 * f64::from(ratio)).ceil() as usize).max(4);
        if target >= total {
            return Ok(());
        }
        let mut w = Work::new(next);
        w.run(total, target);
        w.mesh.clean();
        w.mesh.check()?;
        *self = w.mesh;
        Ok(())
    }
}

impl Work {
    fn new(mesh: EditMesh) -> Self {
        let n = mesh.points.len();
        let mut w = Self {
            around: vec![vec![]; n],
            quadrics: vec![Quadric::NONE; n],
            versions: vec![0; n],
            rim: vec![false; n],
            mesh,
        };
        for (i, f) in w.mesh.faces.iter().enumerate() {
            let p = w.mesh.positions(f);
            let area = newell(&p).as_dvec3();
            let q = Quadric::plane(area.normalize_or_zero(), p[0].as_dvec3(), area.length());
            for c in &f.corners {
                w.around[c.point as usize].push(i as u32);
                w.quadrics[c.point as usize].add(&q);
            }
        }
        for g in w.mesh.edges_map().groups() {
            let open = g.len() != 2;
            let hard = open
                || w.mesh.sharp.contains(&g[0].key)
                || w.mesh.uv_split(g[0], g[1])
                || w.mesh.fold(g).is_some_and(|a| a > w.mesh.smooth);
            if !hard {
                continue;
            }
            let [a, b] = g[0].key;
            let (p, q) = (w.mesh.at(a).as_dvec3(), w.mesh.at(b).as_dvec3());
            let edge = q - p;
            for s in g {
                // A perpendicular plane along the edge: moving sideways becomes expensive.
                let n = edge
                    .cross(w.mesh.normal(s.face).as_dvec3())
                    .normalize_or_zero();
                let wall = Quadric::plane(n, p, edge.length_squared() * 10.0);
                w.quadrics[a as usize].add(&wall);
                w.quadrics[b as usize].add(&wall);
            }
            if open {
                w.rim[a as usize] = true;
                w.rim[b as usize] = true;
            }
        }
        w
    }

    fn candidate(&self, a: u32, b: u32) -> Candidate {
        let mut q = self.quadrics[a as usize];
        q.add(&self.quadrics[b as usize]);
        let (p, r) = (self.mesh.at(a).as_dvec3(), self.mesh.at(b).as_dvec3());
        let middle = (p + r) * 0.5;
        let mut options = vec![middle, p, r];
        let size = q.a.x_axis.length() + q.a.y_axis.length() + q.a.z_axis.length();
        if q.a.determinant().abs() > size.powi(3) * 1e-6 {
            let best = q.a.inverse() * -q.b;
            if best.distance(middle) < p.distance(r) {
                options.insert(0, best);
            }
        }
        let (at, cost) = options
            .into_iter()
            .map(|p| (p, q.cost(p)))
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .unwrap_or((middle, 0.0));
        Candidate {
            // On a flat plane every cost is zero; edge length breaks ties so that the triangles
            // stay reasonable.
            cost: cost + p.distance_squared(r) * size * 1e-9,
            a,
            b,
            versions: (self.versions[a as usize], self.versions[b as usize]),
            at: at.as_vec3(),
        }
    }

    fn ring(&self, p: u32) -> Vec<u32> {
        let mut out: Vec<u32> = self.around[p as usize]
            .iter()
            .flat_map(|f| self.mesh.faces[*f as usize].corners.iter().map(|c| c.point))
            .filter(|q| *q != p)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    fn run(&mut self, mut left: usize, target: usize) {
        let mut heap: BinaryHeap<Candidate> = self
            .mesh
            .edges_map()
            .groups()
            .map(|g| self.candidate(g[0].key[0], g[0].key[1]))
            .collect();
        while left > target {
            let Some(c) = heap.pop() else { break };
            if c.versions != (self.versions[c.a as usize], self.versions[c.b as usize]) {
                continue;
            }
            let Some(gone) = self.collapse(&c) else {
                continue;
            };
            left -= gone;
            for q in self.ring(c.a) {
                heap.push(self.candidate(c.a.min(q), c.a.max(q)));
            }
        }
    }

    /// Merge `b` into `a`. `None` when that would damage the surface.
    fn collapse(&mut self, c: &Candidate) -> Option<usize> {
        let (a, b) = (c.a, c.b);
        let has = |f: u32, p: u32| {
            self.mesh.faces[f as usize]
                .corners
                .iter()
                .any(|c| c.point == p)
        };
        let shared: Vec<u32> = self.around[a as usize]
            .iter()
            .copied()
            .filter(|f| has(*f, b))
            .collect();
        if shared.is_empty() || shared.len() > 2 {
            return None;
        }
        if self.rim[a as usize] && self.rim[b as usize] && shared.len() == 2 {
            return None;
        }
        let (ra, rb) = (self.ring(a), self.ring(b));
        let common = ra.iter().filter(|p| rb.binary_search(p).is_ok()).count();
        if common != shared.len() || (ra.len() == 3 && rb.len() == 3) {
            return None;
        }
        for p in [a, b] {
            for f in &self.around[p as usize] {
                if shared.contains(f) {
                    continue;
                }
                let corners = &self.mesh.faces[*f as usize].corners;
                let old: Vec<Vec3> = corners.iter().map(|c| self.mesh.at(c.point)).collect();
                let new: Vec<Vec3> = corners
                    .iter()
                    .zip(&old)
                    .map(|(x, o)| if x.point == p { c.at } else { *o })
                    .collect();
                let (n, m) = (newell(&old), newell(&new));
                let longest = (0..3)
                    .map(|i| new[i].distance_squared(new[(i + 1) % 3]))
                    .fold(0.0, f32::max);
                if m.length() < longest * 1e-3
                    || n.normalize_or_zero().dot(m.normalize_or_zero()) < 0.2
                {
                    return None;
                }
            }
        }
        let (pa, pb) = (self.mesh.at(a), self.mesh.at(b));
        let d = pb - pa;
        let t = ((c.at - pa).dot(d) / d.length_squared().max(1e-30)).clamp(0.0, 1.0);
        // Corners whose UV equals that of one of the vanishing faces move along with it.
        let pairs: Vec<(Corner, Corner)> = shared
            .iter()
            .filter_map(|f| {
                let l = &self.mesh.faces[*f as usize].corners;
                let get = |p: u32| l.iter().find(|c| c.point == p).copied();
                Some((get(a)?, get(b)?))
            })
            .collect();
        let near = |x: &Corner, y: &Corner| {
            x.uv.distance_squared(y.uv) < 1e-10 && x.color.distance_squared(y.color) < 1e-8
        };
        for f in self.around[a as usize].clone() {
            for x in &mut self.mesh.faces[f as usize].corners {
                if x.point == a
                    && let Some((u, v)) = pairs.iter().find(|p| near(&p.0, x))
                {
                    *x = u.lerp(v, t, a);
                }
            }
        }
        let moving = std::mem::take(&mut self.around[b as usize]);
        for f in &moving {
            if shared.contains(f) {
                continue;
            }
            for x in &mut self.mesh.faces[*f as usize].corners {
                if x.point == b {
                    *x = match pairs.iter().find(|p| near(&p.1, x)) {
                        Some((u, v)) => u.lerp(v, t, a),
                        None => x.on(a),
                    };
                }
            }
            self.around[a as usize].push(*f);
        }
        for q in rb.into_iter().filter(|q| *q != a) {
            self.mesh.copy_edge([b, q], [a, q]);
        }
        for f in &shared {
            for x in std::mem::take(&mut self.mesh.faces[*f as usize].corners) {
                self.around[x.point as usize].retain(|g| g != f);
            }
        }
        let mixed = self.mesh.blend(&[(a, 1.0 - t), (b, t)]);
        self.mesh.points[a as usize] = mixed.moved(c.at);
        let q = self.quadrics[b as usize];
        self.quadrics[a as usize].add(&q);
        self.rim[a as usize] |= self.rim[b as usize];
        self.versions[a as usize] += 1;
        self.versions[b as usize] += 1;
        Some(shared.len())
    }
}
