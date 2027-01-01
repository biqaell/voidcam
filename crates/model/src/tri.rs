//! Splits polygons (may be concave, may have holes) into triangles.

use crate::mesh::newell;
use voidcam_core::glam::{DVec2, Vec3};

pub(crate) fn cross(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b - a).perp_dot(c - a)
}

/// Two axes perpendicular to the normal, `u x v = n`.
pub(crate) fn axes(n: Vec3) -> (Vec3, Vec3) {
    n.any_orthonormal_pair()
}

pub(crate) fn flatten(points: &[Vec3], n: Vec3) -> Vec<DVec2> {
    let (u, v) = axes(n);
    let o = points.first().copied().unwrap_or_default();
    points
        .iter()
        .map(|p| {
            let d = (*p - o).as_dvec3();
            DVec2::new(d.dot(u.as_dvec3()), d.dot(v.as_dvec3()))
        })
        .collect()
}

/// Always produces exactly `n - 2` triangles that use all corners, so the outer edge never cracks.
pub(crate) fn polygon(points: &[Vec3]) -> Vec<[u32; 3]> {
    match points.len() {
        0..3 => vec![],
        3 => vec![[0, 1, 2]],
        n => {
            let normal = newell(points).normalize_or_zero();
            if normal == Vec3::ZERO {
                return (1..n as u32 - 1).map(|i| [0, i, i + 1]).collect();
            }
            clip(&flatten(points, normal), (0..n as u32).collect())
        }
    }
}

/// The smallest angle of a triangle (as a rough sine); larger is better, <= 0 means flat or
/// inverted.
fn quality(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    let longest = a
        .distance_squared(b)
        .max(b.distance_squared(c))
        .max(c.distance_squared(a));
    if longest == 0.0 {
        return 0.0;
    }
    cross(a, b, c) / longest
}

const FLAT: f64 = 1e-9;

/// Ear clipping: `ring` holds indices into `at`, counterclockwise.
fn clip(at: &[DVec2], ring: Vec<u32>) -> Vec<[u32; 3]> {
    let n = ring.len();
    let p = |i: usize| at[ring[i] as usize];
    let mut prev: Vec<usize> = (0..n).map(|i| (i + n - 1) % n).collect();
    let mut next: Vec<usize> = (0..n).map(|i| (i + 1) % n).collect();
    let mut alive = vec![true; n];
    // Only corners that are not truly convex can be inside an ear.
    let mut dent: Vec<bool> = (0..n)
        .map(|i| quality(p(prev[i]), p(i), p(next[i])) <= FLAT)
        .collect();
    let score = |i: usize, prev: &[usize], next: &[usize], alive: &[bool], dent: &[bool]| {
        let (a, b, c) = (p(prev[i]), p(i), p(next[i]));
        let q = quality(a, b, c);
        if q <= FLAT {
            return q - 1e3;
        }
        let margin = -FLAT * a.distance_squared(c);
        let inside = |x: DVec2, slack: f64| {
            cross(a, b, x) > slack && cross(b, c, x) > slack && cross(c, a, x) > slack
        };
        let blocked = (0..n).any(|j| {
            if !alive[j] || j == i || j == prev[i] || j == next[i] {
                return false;
            }
            let x = p(j);
            // A duplicate point (left by a bridge or by two touching loops) only blocks when its
            // edge enters this ear.
            for (tip, u, v) in [(a, c, b), (b, a, c), (c, b, a)] {
                if x == tip {
                    return [prev[j], next[j]].iter().any(|k| {
                        let y = p(*k);
                        cross(u, tip, y) > -margin && cross(tip, v, y) > -margin
                    });
                }
            }
            dent[j] && inside(x, margin)
        });
        if blocked { q - 1e6 } else { q }
    };
    let mut scores: Vec<f64> = (0..n)
        .map(|i| score(i, &prev, &next, &alive, &dent))
        .collect();
    let mut out = Vec::with_capacity(n - 2);
    for left in (3..=n).rev() {
        let pick = |scores: &[f64]| {
            (0..n)
                .filter(|i| alive[*i])
                .max_by(|a, b| scores[*a].total_cmp(&scores[*b]).then(b.cmp(a)))
        };
        let mut best = pick(&scores);
        // The old scores of other ears may be stale because what blocked them is gone; recompute
        // before forcing one.
        if best.is_some_and(|b| scores[b] <= 0.0) && left > 3 {
            for i in (0..n).filter(|i| alive[*i]) {
                scores[i] = score(i, &prev, &next, &alive, &dent);
            }
            best = pick(&scores);
        }
        let Some(i) = best else { break };
        let (a, c) = (prev[i], next[i]);
        out.push([ring[a], ring[i], ring[c]]);
        alive[i] = false;
        next[a] = c;
        prev[c] = a;
        if left > 3 {
            for k in [a, c] {
                dent[k] = quality(p(prev[k]), p(k), p(next[k])) <= FLAT;
                scores[k] = score(k, &prev, &next, &alive, &dent);
            }
        }
    }
    out
}

/// Fill one plane bounded by several nested loops (outlines and holes, any direction). The result
/// is counterclockwise; each element is a polygon without holes or a triangle.
pub(crate) fn fill(loops: &[Vec<DVec2>]) -> Vec<Vec<(usize, usize)>> {
    let area = |l: &[DVec2]| {
        (0..l.len())
            .map(|i| l[i].perp_dot(l[(i + 1) % l.len()]))
            .sum::<f64>()
    };
    let depth: Vec<usize> = (0..loops.len())
        .map(|i| {
            (0..loops.len())
                .filter(|j| *j != i && contains(&loops[*j], &loops[i]))
                .count()
        })
        .collect();
    let oriented = |i: usize, ccw: bool| {
        let mut l: Vec<(usize, usize)> = (0..loops[i].len()).map(|k| (i, k)).collect();
        if (area(&loops[i]) > 0.0) != ccw {
            l.reverse();
        }
        l
    };
    let at = |c: &(usize, usize)| loops[c.0][c.1];
    let mut out = vec![];
    for outer in (0..loops.len()).filter(|i| depth[*i].is_multiple_of(2)) {
        let mut holes: Vec<usize> = (0..loops.len())
            .filter(|h| depth[*h] == depth[outer] + 1 && contains(&loops[outer], &loops[*h]))
            .collect();
        let mut ring = oriented(outer, true);
        if holes.is_empty() {
            out.push(ring);
            continue;
        }
        let right = |h: usize| loops[h].iter().map(|p| p.x).fold(f64::MIN, f64::max);
        holes.sort_by(|a, b| right(*b).total_cmp(&right(*a)));
        for h in holes {
            let mut hole = oriented(h, false);
            // The shortest bridge that does not cross any line.
            let mut pairs: Vec<(f64, usize, usize)> = vec![];
            for (i, a) in ring.iter().enumerate() {
                for (j, b) in hole.iter().enumerate() {
                    pairs.push((at(a).distance_squared(at(b)), i, j));
                }
            }
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let clear = |i: usize, j: usize| {
                let (a, b) = (at(&ring[i]), at(&hole[j]));
                let hits = |l: &[(usize, usize)]| {
                    (0..l.len()).any(|k| {
                        let (c, d) = (at(&l[k]), at(&l[(k + 1) % l.len()]));
                        c != a
                            && c != b
                            && d != a
                            && d != b
                            && cross(a, b, c) * cross(a, b, d) <= 0.0
                            && cross(c, d, a) * cross(c, d, b) <= 0.0
                    })
                };
                let m = ring.len();
                let (before, after) = (at(&ring[(i + m - 1) % m]), at(&ring[(i + 1) % m]));
                // The bridge must leave toward the inside of the ring's corner; this matters for
                // points another bridge already uses.
                let inside = if cross(before, a, after) > 0.0 {
                    cross(before, a, b) > 0.0 && cross(a, after, b) > 0.0
                } else {
                    cross(before, a, b) > 0.0 || cross(a, after, b) > 0.0
                };
                inside && !hits(&ring) && !hits(&hole)
            };
            let (i, j) = pairs
                .iter()
                .find(|(_, i, j)| clear(*i, *j))
                .or(pairs.first())
                .map_or((0, 0), |p| (p.1, p.2));
            hole.rotate_left(j);
            hole.push(hole[0]);
            hole.push(ring[i]);
            let tail = ring.split_off(i + 1);
            ring.extend(hole);
            ring.extend(tail);
        }
        let flat: Vec<DVec2> = ring.iter().map(at).collect();
        out.extend(
            clip(&flat, (0..flat.len() as u32).collect())
                .into_iter()
                .map(|t| t.map(|i| ring[i as usize]).to_vec()),
        );
    }
    out
}

/// Most points of `inner` lie inside `outer` (tolerates loops that touch at one point).
pub(crate) fn contains(outer: &[DVec2], inner: &[DVec2]) -> bool {
    let inside = |p: DVec2| {
        let mut odd = false;
        for i in 0..outer.len() {
            let (a, b) = (outer[i], outer[(i + 1) % outer.len()]);
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                odd = !odd;
            }
        }
        odd
    };
    let hits = (0..inner.len())
        .filter(|i| inside((inner[*i] + inner[(i + 1) % inner.len()]) * 0.5))
        .count();
    hits * 2 > inner.len()
}
