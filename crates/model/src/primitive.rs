//! Parametric primitives and the shapes for Part.

use crate::curve::{all_finite, flat3, grid, signed_area};
use crate::mesh::{
    Corner, EditMesh, Face, MAX_POINTS, Point, cluster, count, number, positive, tidy,
};
use crate::{tri, uv};
use panggung_core::glam::{Affine3A, DVec2, Vec2, Vec3};
use panggung_core::{Error, MeshData, Result};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const NAMES: [&str; 9] = [
    "Block",
    "Ball",
    "Cylinder",
    "Wedge",
    "CornerWedge",
    "Cone",
    "Torus",
    "Plane",
    "Capsule",
];

/// All names [`shape`] knows.
pub fn shape_names() -> &'static [&'static str] {
    &NAMES
}

/// A basic shape that fills the box -0.5..0.5 (Plane is flat at Y = 0), for the asset key
/// `shape:<name>`.
pub fn shape(name: &str) -> Option<MeshData> {
    let one = Vec3::ONE;
    let mesh = match name {
        "Block" => EditMesh::block(one, [1; 3]),
        "Ball" => EditMesh::ball(0.5, 48, 24),
        // A Roblox cylinder lies along the X axis.
        "Cylinder" => EditMesh::cylinder(0.5, 1.0, 48).map(|m| m.moved(turn_to_x())),
        "Wedge" => EditMesh::wedge(one),
        "CornerWedge" => EditMesh::corner_wedge(one),
        "Cone" => EditMesh::cone(0.5, 0.0, 1.0, 48),
        "Torus" => EditMesh::torus(0.35, 0.15, 48, 24)
            .map(|m| m.moved(Affine3A::from_scale(Vec3::new(1.0, 1.0 / 0.3, 1.0)))),
        "Plane" => EditMesh::plane(Vec2::ONE, [1; 2]),
        // Exactly round when its Size is twice as tall as it is wide.
        "Capsule" => EditMesh::capsule(0.5, 2.0, 48, 12)
            .map(|m| m.moved(Affine3A::from_scale(Vec3::new(1.0, 0.5, 1.0)))),
        _ => return None,
    }
    .ok()?;
    let mut data = mesh.build();
    if name == "Ball" {
        for v in &mut data.vertices {
            v.normal = v.position.normalize_or(Vec3::Y);
        }
    }
    // The sine is not exactly 1 in f32; the ends are snapped so the bounds are exact.
    for v in &mut data.vertices {
        for i in 0..3 {
            if (v.position[i].abs() - 0.5).abs() < 1e-5 {
                v.position[i] = 0.5f32.copysign(v.position[i]);
            }
        }
    }
    (data.min, data.max) = crate::mesh::bounds(data.vertices.iter().map(|v| v.position));
    Some(data)
}

fn turn_to_x() -> Affine3A {
    Affine3A::from_mat3(panggung_core::glam::Mat3::from_cols(
        Vec3::NEG_Y,
        Vec3::X,
        Vec3::Z,
    ))
}

fn sizes(name: &str, v: Vec3) -> Result<()> {
    v.to_array().into_iter().try_for_each(|s| positive(name, s))
}

fn circle(radius: f32, y: f32, segments: u32) -> Vec<Vec3> {
    (0..segments)
        .map(|i| {
            let (s, c) = (i as f32 / segments as f32 * TAU).sin_cos();
            Vec3::new(radius * s, y, radius * c)
        })
        .collect()
}

impl EditMesh {
    fn moved(mut self, by: Affine3A) -> Self {
        for p in &mut self.points {
            p.at = by.transform_point3(p.at);
        }
        self
    }

    pub fn block(size: Vec3, segments: [u32; 3]) -> Result<Self> {
        sizes("size", size)?;
        for s in segments {
            count("segments", s, 1, 500)?;
        }
        let along = |axis: Vec3| {
            (axis.abs().dot(Vec3::new(
                segments[0] as f32,
                segments[1] as f32,
                segments[2] as f32,
            )))
            .round() as u32
        };
        let mut mesh = Self::default();
        for n in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ] {
            let up = if n.y != 0.0 { Vec3::NEG_Z } else { Vec3::Y };
            let right = up.cross(n);
            mesh.sheet(n * 0.5, right, up, [along(right), along(up)], size);
        }
        let at: Vec<Vec3> = mesh.points.iter().map(|p| p.at).collect();
        let cell = (0..3)
            .map(|i| size[i] / segments[i] as f32)
            .fold(f32::MAX, f32::min);
        mesh.merge(&mut cluster(&at, cell * 1e-3));
        mesh.finish()
    }

    fn sheet(&mut self, center: Vec3, right: Vec3, up: Vec3, n: [u32; 2], size: Vec3) {
        let base = self.points.len() as u32;
        for j in 0..=n[1] {
            for i in 0..=n[0] {
                let (u, v) = (i as f32 / n[0] as f32, j as f32 / n[1] as f32);
                self.points.push(Point::new(
                    (center + right * (u - 0.5) + up * (v - 0.5)) * size,
                ));
            }
        }
        for j in 0..n[1] {
            for i in 0..n[0] {
                let corner = |i: u32, j: u32| {
                    Corner::new(
                        base + j * (n[0] + 1) + i,
                        Vec2::new(i as f32 / n[0] as f32, 1.0 - j as f32 / n[1] as f32),
                    )
                };
                self.faces.push(Face {
                    corners: vec![
                        corner(i, j),
                        corner(i + 1, j),
                        corner(i + 1, j + 1),
                        corner(i, j + 1),
                    ],
                    tags: 0,
                });
            }
        }
    }

    /// A flat sheet facing up.
    pub fn plane(size: Vec2, segments: [u32; 2]) -> Result<Self> {
        sizes("size", Vec3::new(size.x, size.y, 1.0))?;
        for s in segments {
            count("segments", s, 1, 700)?;
        }
        let mut mesh = Self::default();
        mesh.sheet(
            Vec3::ZERO,
            Vec3::X,
            Vec3::NEG_Z,
            segments,
            Vec3::new(size.x, 1.0, size.y),
        );
        mesh.finish()
    }

    fn solid(size: Vec3, points: &[[f32; 3]], faces: &[&[u32]]) -> Result<Self> {
        sizes("size", size)?;
        let mut mesh = Self {
            points: points
                .iter()
                .map(|p| Point::new(Vec3::from_array(*p) * 0.5))
                .collect(),
            ..Self::default()
        };
        for f in faces {
            let at: Vec<Vec3> = f.iter().map(|i| mesh.at(*i)).collect();
            let n = crate::mesh::newell(&at).normalize();
            mesh.faces.push(Face {
                corners: f
                    .iter()
                    .zip(at)
                    .map(|(i, p)| Corner::new(*i, uv::box_uv(n, p) + 0.5))
                    .collect(),
                tags: 0,
            });
        }
        for p in &mut mesh.points {
            p.at *= size;
        }
        mesh.finish()
    }

    /// A Roblox-style wedge: the tall side at +Z.
    pub fn wedge(size: Vec3) -> Result<Self> {
        Self::solid(
            size,
            &[
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
            ],
            &[
                &[0, 1, 3, 2],
                &[2, 3, 5, 4],
                &[0, 4, 5, 1],
                &[0, 2, 4],
                &[1, 5, 3],
            ],
        )
    }

    /// A Roblox-style corner wedge: the peak at +X +Y -Z.
    pub fn corner_wedge(size: Vec3) -> Result<Self> {
        Self::solid(
            size,
            &[
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, -1.0],
            ],
            &[
                &[0, 1, 3, 2],
                &[0, 4, 1],
                &[1, 4, 3],
                &[2, 3, 4],
                &[0, 2, 4],
            ],
        )
    }

    pub fn ball(radius: f32, segments: u32, rings: u32) -> Result<Self> {
        positive("radius", radius)?;
        count("segments", segments, 3, 1024)?;
        count("rings", rings, 2, 512)?;
        let rows: Vec<Vec<Vec3>> = (0..=rings)
            .map(|i| {
                let a = i as f32 / rings as f32 * PI;
                let r = if i == 0 || i == rings { 0.0 } else { a.sin() };
                circle(radius * r, -radius * a.cos(), segments)
            })
            .collect();
        grid(&rows, true, false, [false; 2])?.0.finish()
    }

    /// A sphere of nearly equal triangles; good for sculpting.
    pub fn icosphere(radius: f32, levels: u32) -> Result<Self> {
        positive("radius", radius)?;
        count("levels", levels, 0, 7)?;
        let g = (1.0 + 5f32.sqrt()) / 2.0;
        let points = [
            [-1.0, g, 0.0],
            [1.0, g, 0.0],
            [-1.0, -g, 0.0],
            [1.0, -g, 0.0],
            [0.0, -1.0, g],
            [0.0, 1.0, g],
            [0.0, -1.0, -g],
            [0.0, 1.0, -g],
            [g, 0.0, -1.0],
            [g, 0.0, 1.0],
            [-g, 0.0, -1.0],
            [-g, 0.0, 1.0],
        ];
        let faces: [[u32; 3]; 20] = [
            [0, 11, 5],
            [0, 5, 1],
            [0, 1, 7],
            [0, 7, 10],
            [0, 10, 11],
            [1, 5, 9],
            [5, 11, 4],
            [11, 10, 2],
            [10, 7, 6],
            [7, 1, 8],
            [3, 9, 4],
            [3, 4, 2],
            [3, 2, 6],
            [3, 6, 8],
            [3, 8, 9],
            [4, 9, 5],
            [2, 4, 11],
            [6, 2, 10],
            [8, 6, 7],
            [9, 8, 1],
        ];
        let mut mesh = Self {
            points: points
                .iter()
                .map(|p| Point::new(Vec3::from_array(*p)))
                .collect(),
            faces: faces
                .iter()
                .map(|f| Face {
                    corners: f.iter().map(|i| Corner::new(*i, Vec2::ZERO)).collect(),
                    tags: 0,
                })
                .collect(),
            ..Self::default()
        };
        for _ in 0..levels {
            mesh.subdivide(None, 1)?;
            // Rounded at each level so the triangles stay even.
            for p in &mut mesh.points {
                p.at = p.at.normalize();
            }
        }
        for p in &mut mesh.points {
            p.at = p.at.normalize() * radius;
        }
        mesh.uv_ball(None, crate::Axis::Y)?;
        mesh.finish()
    }

    pub fn cylinder(radius: f32, height: f32, segments: u32) -> Result<Self> {
        Self::cone(radius, radius, height, segments)
    }

    /// A cone or truncated cone; one of the radii may be 0.
    pub fn cone(bottom: f32, top: f32, height: f32, segments: u32) -> Result<Self> {
        number("bottom", bottom, 0.0, f32::MAX)?;
        number("top", top, 0.0, f32::MAX)?;
        positive("largest radius", bottom.max(top))?;
        positive("height", height)?;
        count("segments", segments, 3, 4096)?;
        let rows = [
            circle(bottom, -height * 0.5, segments),
            circle(top, height * 0.5, segments),
        ];
        grid(&rows, true, false, [true; 2])?.0.finish()
    }

    pub fn tube(outer: f32, inner: f32, height: f32, segments: u32) -> Result<Self> {
        positive("inner", inner)?;
        positive("height", height)?;
        if !outer.is_finite() || outer <= inner {
            return Err(Error::new(format!(
                "outer ({outer}) must be greater than inner ({inner})"
            )));
        }
        let h = height * 0.5;
        Self::lathe(
            &[
                Vec2::new(inner, -h),
                Vec2::new(outer, -h),
                Vec2::new(outer, h),
                Vec2::new(inner, h),
            ],
            segments,
            360.0,
            true,
        )
    }

    /// A ring lying in the XZ plane.
    pub fn torus(radius: f32, thickness: f32, segments: u32, sides: u32) -> Result<Self> {
        positive("thickness", thickness)?;
        count("sides", sides, 3, 512)?;
        if !radius.is_finite() || radius <= thickness {
            return Err(Error::new(format!(
                "the ring radius ({radius}) must be greater than thickness ({thickness})"
            )));
        }
        let profile: Vec<Vec2> = (0..sides)
            .map(|i| {
                Vec2::new(radius, 0.0) + Vec2::from_angle(i as f32 / sides as f32 * TAU) * thickness
            })
            .collect();
        Self::lathe(&profile, segments, 360.0, true)
    }

    pub fn capsule(radius: f32, height: f32, segments: u32, rings: u32) -> Result<Self> {
        positive("radius", radius)?;
        count("segments", segments, 3, 1024)?;
        count("rings", rings, 1, 256)?;
        if !height.is_finite() || height < radius * 2.0 {
            return Err(Error::new(format!(
                "height ({height}) is the total height and must be at least twice the radius ({})",
                radius * 2.0
            )));
        }
        let straight = height * 0.5 - radius;
        let mut rows = vec![];
        for (sign, order) in [(-1.0, false), (1.0, true)] {
            for k in 0..=rings {
                let i = if order { k } else { rings - k };
                // Without a straight part, one row at the equator is enough.
                if order && i == 0 && straight <= height * 1e-6 {
                    continue;
                }
                let a = i as f32 / rings as f32 * FRAC_PI_2;
                let r = if i == rings { 0.0 } else { a.cos() };
                rows.push(circle(
                    radius * r,
                    sign * (straight + radius * a.sin()),
                    segments,
                ));
            }
        }
        grid(&rows, true, false, [false; 2])?.0.finish()
    }

    /// A single face; may be concave.
    pub fn polygon(points: &[Vec3]) -> Result<Self> {
        Self::from_polygons(points, &[(0..points.len() as u32).collect()])
    }

    /// A flat shape (may have holes) in the XZ plane, thickened along Y.
    pub fn prism(outline: &[Vec2], holes: &[Vec<Vec2>], height: f32) -> Result<Self> {
        positive("height", height)?;
        let mut loops = vec![];
        for (i, l) in std::iter::once(outline)
            .chain(holes.iter().map(Vec::as_slice))
            .enumerate()
        {
            all_finite("outline or hole", &flat3(l))?;
            let mut l = l.to_vec();
            tidy(&mut l, |p| p.to_array().map(f32::to_bits));
            let area = signed_area(&l);
            if l.len() < 3 || area == 0.0 {
                return Err(Error::new(if i == 0 {
                    "outline needs at least 3 points that are not collinear".into()
                } else {
                    format!(
                        "Hole {} needs at least 3 points that are not collinear",
                        i - 1
                    )
                }));
            }
            // Outline counterclockwise, holes the same way, matching the result of `tri::fill`.
            if (area > 0.0) != (i == 0) {
                l.reverse();
            }
            loops.push(l);
        }
        let total: usize = loops.iter().map(Vec::len).sum();
        if total > 5000 {
            return Err(Error::new(format!(
                "outline and holes contain {total} points; the limit is 5000"
            )));
        }
        let flat: Vec<Vec<DVec2>> = loops
            .iter()
            .map(|l| l.iter().map(|p| p.as_dvec2()).collect())
            .collect();
        for (i, h) in flat.iter().enumerate().skip(1) {
            if !tri::contains(&flat[0], h) {
                return Err(Error::new(format!("Hole {} is outside the outline", i - 1)));
            }
            if (1..flat.len()).any(|j| j != i && tri::contains(&flat[j], h)) {
                return Err(Error::new(format!("Hole {} is inside another hole", i - 1)));
            }
        }
        let mut mesh = Self::default();
        let mut ids = vec![];
        for l in &loops {
            ids.push(
                l.iter()
                    .map(|p| {
                        [-0.5, 0.5].map(|y| mesh.add(Point::new(Vec3::new(p.x, height * y, p.y))))
                    })
                    .collect::<Vec<_>>(),
            );
        }
        let (lo, hi) = loops[0]
            .iter()
            .fold((loops[0][0], loops[0][0]), |(a, b), p| {
                (a.min(*p), b.max(*p))
            });
        let span = (hi - lo).max_element();
        for piece in tri::fill(&flat) {
            for top in [0, 1] {
                let mut corners: Vec<Corner> = piece
                    .iter()
                    .map(|(l, k)| {
                        let p = (loops[*l][*k] - (lo + hi) * 0.5) / span;
                        let v = if top == 1 { p.y } else { -p.y };
                        Corner::new(ids[*l][*k][top], Vec2::new(p.x, v) + 0.5)
                    })
                    .collect();
                // X x Z points down.
                if top == 1 {
                    corners.reverse();
                }
                mesh.faces.push(Face { corners, tags: 0 });
            }
        }
        for (l, id) in loops.iter().zip(&ids) {
            let n = l.len();
            let length: f32 = (0..n).map(|i| l[i].distance(l[(i + 1) % n])).sum();
            let mut u = 0.0;
            for i in 0..n {
                let j = (i + 1) % n;
                let next = u + l[i].distance(l[j]) / length;
                mesh.faces.push(Face {
                    corners: vec![
                        Corner::new(id[j][0], Vec2::new(1.0 - next, 1.0)),
                        Corner::new(id[i][0], Vec2::new(1.0 - u, 1.0)),
                        Corner::new(id[i][1], Vec2::new(1.0 - u, 0.0)),
                        Corner::new(id[j][1], Vec2::new(1.0 - next, 0.0)),
                    ],
                    tags: 0,
                });
                u = next;
            }
        }
        mesh.finish()
    }

    /// A mesh from raw data; initial UVs come from box projection, 1 repeat per stud.
    pub fn from_polygons(points: &[Vec3], faces: &[Vec<u32>]) -> Result<Self> {
        all_finite("points", points)?;
        if points.len().max(faces.len()) > MAX_POINTS {
            return Err(Error::new(format!(
                "Too many points or faces; the limit is {MAX_POINTS}"
            )));
        }
        let mut mesh = Self {
            points: points.iter().map(|p| Point::new(*p)).collect(),
            ..Self::default()
        };
        for (i, f) in faces.iter().enumerate() {
            if f.len() < 3 {
                return Err(Error::new(format!(
                    "Face {i} has only {} points; at least 3 are needed",
                    f.len()
                )));
            }
            if let Some(p) = f.iter().find(|p| **p as usize >= points.len()) {
                return Err(Error::new(format!(
                    "Face {i} uses point {p}, but there are only {} points (indices start at 0)",
                    points.len()
                )));
            }
            mesh.faces.push(Face {
                corners: f.iter().map(|p| Corner::new(*p, Vec2::ZERO)).collect(),
                tags: 0,
            });
        }
        let mut mesh = mesh.finish()?;
        mesh.uv_box(None, 1.0)?;
        Ok(mesh)
    }
}
