//! Spatial search: a box tree, and the test for inside or outside.

use crate::mesh::EditMesh;
use crate::tri;
use panggung_core::glam::DVec3;

struct Node {
    lo: DVec3,
    hi: DVec3,
    /// Leaf: a slice of `items`; branch: the left child right after it, the right child at `right`.
    right: usize,
    items: std::ops::Range<usize>,
}

/// A box tree for finding pairs that are close together.
pub(crate) struct Tree {
    nodes: Vec<Node>,
    items: Vec<u32>,
    boxes: Vec<(DVec3, DVec3)>,
}

impl Tree {
    pub fn new(boxes: Vec<(DVec3, DVec3)>) -> Self {
        let mut tree = Self {
            nodes: vec![],
            items: (0..boxes.len() as u32).collect(),
            boxes,
        };
        tree.build(0..tree.items.len());
        tree
    }

    fn build(&mut self, range: std::ops::Range<usize>) {
        let (lo, hi) = self.items[range.clone()].iter().fold(
            (DVec3::INFINITY, DVec3::NEG_INFINITY),
            |(lo, hi), i| {
                let b = &self.boxes[*i as usize];
                (lo.min(b.0), hi.max(b.1))
            },
        );
        let at = self.nodes.len();
        self.nodes.push(Node {
            lo,
            hi,
            right: 0,
            items: range.clone(),
        });
        if range.len() <= 6 {
            return;
        }
        let axis = (hi - lo).max_position();
        let boxes = &self.boxes;
        let middle = range.len() / 2;
        self.items[range.clone()].select_nth_unstable_by(middle, |a, b| {
            let c = |i: &u32| boxes[*i as usize].0[axis] + boxes[*i as usize].1[axis];
            c(a).total_cmp(&c(b)).then(a.cmp(b))
        });
        let middle = range.start + middle;
        self.build(range.start..middle);
        self.nodes[at].right = self.nodes.len();
        self.build(middle..range.end);
    }

    pub fn visit(&self, hit: impl Fn(DVec3, DVec3) -> bool, mut f: impl FnMut(u32)) {
        let mut stack = vec![0];
        while let Some(i) = stack.pop() {
            let n = &self.nodes[i];
            if !hit(n.lo, n.hi) {
                continue;
            }
            if n.right == 0 {
                for item in &self.items[n.items.clone()] {
                    let b = &self.boxes[*item as usize];
                    if hit(b.0, b.1) {
                        f(*item);
                    }
                }
            } else {
                stack.push(n.right);
                stack.push(i + 1);
            }
        }
    }
}

pub(crate) type Tri = [DVec3; 3];

pub(crate) fn box_of(t: &Tri) -> (DVec3, DVec3) {
    (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]))
}

/// Decides whether something is inside or outside a solid.
pub(crate) struct Caster {
    pub tris: Vec<Tri>,
    pub tree: Tree,
}

const RAYS: [DVec3; 6] = [
    DVec3::new(0.301_511, 0.904_534, 0.301_519),
    DVec3::new(-0.577_351, 0.211_325, 0.788_671),
    DVec3::new(0.872_872, -0.218_218, 0.436_437),
    DVec3::new(-0.123_091, -0.861_640, -0.492_366),
    DVec3::new(0.408_249, 0.408_247, -0.816_498),
    DVec3::new(-0.923_077, 0.230_769, -0.307_693),
];

impl Caster {
    pub fn new(tris: Vec<Tri>) -> Self {
        let tree = Tree::new(tris.iter().map(box_of).collect());
        Self { tris, tree }
    }

    pub fn of(m: &EditMesh) -> Self {
        Self::new(
            m.faces
                .iter()
                .flat_map(|f| {
                    let p = m.positions(f);
                    tri::polygon(&p)
                        .into_iter()
                        .map(move |t| t.map(|i| p[i as usize].as_dvec3()))
                })
                .collect(),
        )
    }

    /// How many times the surface wraps around this point: 0 outside, 1 inside.
    pub fn winding(&self, p: DVec3) -> f64 {
        RAYS.iter()
            .find_map(|d| self.cast(p, *d))
            .unwrap_or_else(|| {
                // Every ray hits an edge: sum up solid angles, slow but always successful.
                self.tris
                    .iter()
                    .map(|t| {
                        let [a, b, c] = t.map(|v| v - p);
                        let (x, y, z) = (a.length(), b.length(), c.length());
                        let up = a.dot(b.cross(c));
                        let down = x * y * z + a.dot(b) * z + b.dot(c) * x + c.dot(a) * y;
                        up.atan2(down) / (2.0 * std::f64::consts::PI)
                    })
                    .sum()
            })
    }

    /// `None` when the ray is too close to a triangle edge to be trusted.
    fn cast(&self, p: DVec3, d: DVec3) -> Option<f64> {
        let mut sum = 0.0;
        let mut sure = true;
        let slab = |lo: DVec3, hi: DVec3| {
            let (a, b) = ((lo - p) / d, (hi - p) / d);
            let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
            far >= 0.0 && near <= far + far.abs() * 1e-9
        };
        self.tree.visit(slab, |i| {
            let [a, b, c] = self.tris[i as usize];
            let (e, f, o) = (b - a, c - a, p - a);
            let n = e.cross(f);
            let size = n.length();
            let det = -d.dot(n);
            if size == 0.0 {
                return;
            }
            if det.abs() < size * 1e-9 {
                // Parallel to the triangle's plane: a problem only when the ray really lies in that
                // plane.
                sure &= o.dot(n).abs() > size * size.sqrt() * 1e-9;
                return;
            }
            let q = o.cross(d);
            let (u, v, t) = (f.dot(q) / det, -e.dot(q) / det, o.dot(n) / det);
            let edge = u.min(v).min(1.0 - u - v);
            if t < 0.0 || edge < -1e-9 {
                return;
            }
            sure &= edge > 1e-9;
            sum += if det < 0.0 { 1.0 } else { -1.0 };
        });
        sure.then_some(sum)
    }
}
