use crate::*;
use panggung_core::MeshData;
use panggung_core::glam::{Affine3A, Quat, Vec2, Vec3, Vec4};

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}
fn cube(size: f32) -> EditMesh {
    EditMesh::block(Vec3::splat(size), [1; 3]).unwrap()
}
fn at(m: &EditMesh, p: Vec3) -> EditMesh {
    let mut m = m.clone();
    m.transform(None, Affine3A::from_translation(p)).unwrap();
    m
}
fn near(a: f32, b: f32, slack: f32) {
    assert!((a - b).abs() <= slack, "{a} should be {b}");
}
fn facing(m: &EditMesh, n: Vec3) -> Vec<u32> {
    let q = Query {
        normal: Some(n),
        angle: 5.0,
        ..Query::default()
    };
    m.faces(&q).unwrap()
}

/// Valid: correct indices, no NaN, unit normals, triangles in the direction of their normals.
fn sound(d: &MeshData) {
    assert!(!d.indices.is_empty());
    for x in &d.vertices {
        assert!(x.position.is_finite() && x.uv.is_finite() && x.color.is_finite());
        near(x.normal.length(), 1.0, 1e-3);
    }
    for t in d.indices.as_chunks::<3>().0 {
        let p = t.map(|i| d.vertices[i as usize]);
        let n = (p[1].position - p[0].position).cross(p[2].position - p[0].position);
        if n.length() > 1e-7 {
            assert!(
                n.normalize()
                    .dot((p[0].normal + p[1].normal + p[2].normal).normalize_or_zero())
                    > 0.0,
                "inverted triangle at {}",
                p[0].position
            );
        }
    }
}

fn solid(m: &EditMesh, euler: i64) {
    assert!(m.is_closed(), "not closed");
    assert_eq!(m.euler(), euler);
    assert!(m.volume() > 0.0);
    sound(&m.build());
}

#[test]
fn part_shapes_fill_the_unit_box() {
    for name in shape_names() {
        let d = shape(name).unwrap();
        sound(&d);
        let flat = *name == "Plane";
        let y = if flat { 0.0 } else { 0.5 };
        assert_eq!(
            (d.min, d.max),
            (v(-0.5, -y, -0.5), v(0.5, y, 0.5)),
            "{name}"
        );
        let m = EditMesh::from_mesh(&d);
        if !flat {
            assert!(m.is_closed() && m.volume() > 0.0, "{name}");
            assert_eq!(m.euler(), if *name == "Torus" { 0 } else { 2 }, "{name}");
        }
        assert!(
            d.vertices
                .iter()
                .all(|x| x.color == Vec4::ONE && x.weights == Vec4::ZERO)
        );
    }
    assert!(shape("Chair").is_none());
    assert_eq!(shape("Block").unwrap().vertices.len(), 24);
    let volume = |n| EditMesh::from_mesh(&shape(n).unwrap()).volume();
    near(volume("Wedge"), 0.5, 1e-5);
    near(volume("CornerWedge"), 1.0 / 3.0, 1e-5);
    near(volume("Ball"), std::f32::consts::FRAC_PI_6, 0.01);
    // A cylinder lying along X: its caps face X.
    let c = shape("Cylinder").unwrap();
    assert!(c.vertices.iter().any(|x| x.normal.distance(Vec3::X) < 1e-3));
    // Same as the sim crate: Wedge tall at +Z, the peak of CornerWedge at +X +Y -Z.
    let high = |n: &str| -> Vec<Vec3> {
        let d = shape(n).unwrap();
        d.vertices
            .iter()
            .map(|x| x.position)
            .filter(|p| p.y > 0.4)
            .collect()
    };
    assert!(high("Wedge").iter().all(|p| p.z == 0.5));
    assert!(high("CornerWedge").iter().all(|p| *p == v(0.5, 0.5, -0.5)));
    // The side of a cone near its tip still faces sideways.
    let cone = shape("Cone").unwrap();
    assert!(
        cone.vertices
            .iter()
            .filter(|x| x.position.y > 0.4)
            .all(|x| x.normal.y < 0.7)
    );
}

#[test]
fn primitives_are_closed_with_right_volume() {
    let pi = std::f32::consts::PI;
    let list = [
        (EditMesh::block(v(1.0, 2.0, 3.0), [2, 3, 4]), 6.0, 2),
        (EditMesh::wedge(v(1.0, 2.0, 3.0)), 3.0, 2),
        (EditMesh::corner_wedge(v(3.0, 2.0, 1.0)), 2.0, 2),
        (EditMesh::ball(1.0, 64, 32), 4.0 / 3.0 * pi, 2),
        (EditMesh::icosphere(1.0, 4), 4.0 / 3.0 * pi, 2),
        (EditMesh::cylinder(1.0, 2.0, 96), 2.0 * pi, 2),
        (EditMesh::cone(1.0, 0.0, 3.0, 96), pi, 2),
        (EditMesh::cone(0.0, 1.0, 3.0, 96), pi, 2),
        (EditMesh::tube(2.0, 1.0, 1.0, 96), 3.0 * pi, 0),
        (EditMesh::torus(2.0, 0.5, 96, 48), pi * pi, 0),
        (
            EditMesh::capsule(1.0, 4.0, 64, 16),
            2.0 * pi + 4.0 / 3.0 * pi,
            2,
        ),
        (EditMesh::capsule(1.0, 2.0, 64, 16), 4.0 / 3.0 * pi, 2),
    ];
    for (i, (m, volume, euler)) in list.into_iter().enumerate() {
        let m = m.unwrap();
        println!("{i}");
        solid(&m, euler);
        near(m.volume(), volume, volume * 0.01);
    }
}

#[test]
fn lathe_sweep_loft_prism() {
    let square = [
        Vec2::new(-0.5, -0.5),
        Vec2::new(0.5, -0.5),
        Vec2::new(0.5, 0.5),
        Vec2::new(-0.5, 0.5),
    ];
    // A quarter ring with flat sides.
    let ring: Vec<Vec2> = square.iter().map(|p| *p + Vec2::X * 3.0).collect();
    for profile in [ring.clone(), ring.iter().rev().copied().collect()] {
        let m = EditMesh::lathe(&profile, 32, 90.0, true).unwrap();
        solid(&m, 2);
        near(m.volume(), std::f32::consts::TAU * 3.0 / 4.0, 0.02);
    }
    let half = [
        Vec2::new(0.0, -1.0),
        Vec2::new(1.0, -1.0),
        Vec2::new(1.0, 1.0),
        Vec2::new(0.0, 1.0),
    ];
    solid(&EditMesh::lathe(&half, 16, 180.0, false).unwrap(), 2);

    // A right-angled path corner: its thickness stays, so its volume = area x axis length.
    let path = [v(0.0, 0.0, 0.0), v(0.0, 0.0, -4.0), v(4.0, 0.0, -4.0)];
    for square in [square.to_vec(), square.iter().rev().copied().collect()] {
        let m = EditMesh::sweep(&square, &path, &Sweep::default()).unwrap();
        solid(&m, 2);
        near(m.volume(), 8.0, 1e-3);
    }
    let round: Vec<Vec3> = (0..24)
        .map(|i| Quat::from_rotation_y(i as f32 * 0.261_799_4) * v(3.0, (i % 3) as f32 * 0.1, 0.0))
        .collect();
    let closed = Sweep {
        closed_path: true,
        twist: 360.0,
        ..Sweep::default()
    };
    solid(&EditMesh::sweep(&square, &round, &closed).unwrap(), 0);
    let horn = Sweep {
        scale: vec![1.0, 0.0],
        ..Sweep::default()
    };
    let m = EditMesh::sweep(&square, &[Vec3::ZERO, Vec3::Y * 3.0], &horn).unwrap();
    solid(&m, 2);
    near(m.volume(), 1.0, 1e-4);

    let hoop = |y: f32, r: f32, n: u32| -> Vec<Vec3> {
        (0..n)
            .map(|i| Quat::from_rotation_y(i as f32 / n as f32 * 6.283_185_5) * v(r, y, 0.0))
            .collect()
    };
    let smooth = Loft {
        segments: 8,
        ..Loft::default()
    };
    for list in [
        [hoop(0.0, 1.0, 12), hoop(1.0, 2.0, 20), hoop(3.0, 0.5, 12)],
        [hoop(3.0, 1.0, 12), hoop(1.0, 2.0, 20), hoop(0.0, 0.5, 12)],
    ] {
        solid(&EditMesh::loft(&list, &smooth).unwrap(), 2);
    }
    solid(
        &EditMesh::loft(&[hoop(0.0, 1.0, 12), vec![Vec3::Y]], &Loft::default()).unwrap(),
        2,
    );

    let big: Vec<Vec2> = square.iter().map(|p| *p * 4.0).collect();
    let hole = |x: f32| -> Vec<Vec2> { square.iter().map(|p| *p + Vec2::new(x, 0.2)).collect() };
    let m = EditMesh::prism(&big, &[hole(-1.0), hole(1.0)], 0.5).unwrap();
    solid(&m, -2);
    near(m.volume(), 7.0, 1e-3);
    assert!(EditMesh::prism(&big, &[hole(9.0)], 0.5).is_err());
    let star: Vec<Vec2> = (0..10)
        .map(|i| Vec2::from_angle(i as f32 * 0.628_318_5) * if i % 2 == 0 { 2.0 } else { 0.7 })
        .collect();
    let m = EditMesh::prism(&star, &[], 1.0).unwrap();
    solid(&m, 2);
    near(
        m.volume(),
        0.5 * 10.0 * 2.0 * 0.7 * 0.628_318_5f32.sin(),
        1e-3,
    );
}

#[test]
fn curves_hit_their_points() {
    let p = [Vec3::ZERO, Vec3::X, v(1.0, 1.0, 0.0), v(2.0, 1.0, 0.0)];
    let b = bezier(&p, 8).unwrap();
    assert_eq!((b.len(), b[0], b[8]), (9, p[0], p[3]));
    let c = catmull_rom(&p, false, 4).unwrap();
    assert_eq!((c.len(), c[4], c[12]), (13, p[1], p[3]));
    assert_eq!(catmull_rom(&p, true, 4).unwrap().len(), 16);
    let r = resample(&[Vec3::ZERO, Vec3::X, Vec3::X * 4.0], false, 5).unwrap();
    for (i, p) in r.iter().enumerate() {
        near(p.x, i as f32, 1e-5);
    }
    assert!(bezier(&p[..3], 4).is_err() && resample(&[Vec3::ZERO], false, 4).is_err());
}

#[test]
fn queries_and_tags() {
    let mut m = EditMesh::block(Vec3::splat(2.0), [2; 3]).unwrap();
    let top = facing(&m, Vec3::Y);
    assert_eq!(top.len(), 4);
    m.tag_faces("roof", &top).unwrap();
    let tag = |t: &str| Query {
        tag: Some(t.into()),
        ..Query::default()
    };
    assert_eq!(m.points(&tag("roof")).unwrap().len(), 9);
    assert_eq!(m.edges(&tag("roof")).unwrap().len(), 12);
    m.subdivide(None, 1).unwrap();
    assert_eq!(m.faces(&tag("roof")).unwrap().len(), 16);
    assert!(m.faces(&tag("floor")).is_err());
    m.untag("roof");
    assert!(m.faces(&tag("roof")).is_err());
    let sharp = Query {
        sharper: Some(45.0),
        ..Query::default()
    };
    let one = cube(1.0);
    assert_eq!(one.edges(&sharp).unwrap().len(), 12);
    let above = Query {
        min: Some(v(-9.0, 0.4, -9.0)),
        ..Query::default()
    };
    assert_eq!(one.points(&above).unwrap().len(), 4);
    let rest = Query {
        invert: true,
        ..above
    };
    assert_eq!(one.faces(&rest).unwrap().len(), 5);
    let tube = EditMesh::cylinder(1.0, 2.0, 12).unwrap();
    let up = tube
        .edges(&Query::default())
        .unwrap()
        .into_iter()
        .find(|e| tube.point(e[0]).unwrap().y != tube.point(e[1]).unwrap().y)
        .unwrap();
    assert_eq!(tube.edge_ring(up).unwrap().len(), 12);
    let grid = EditMesh::plane(Vec2::ONE, [4, 3]).unwrap();
    assert_eq!(grid.boundary_loops()[0].len(), 14);
    assert!(m.extrude(&[], 1.0).is_err() && m.extrude(&[99_999], 1.0).is_err());
}

#[test]
fn extrudes_and_insets() {
    let mut m = cube(1.0);
    let top = facing(&m, Vec3::Y);
    let end = m.extrude(&top, 2.0).unwrap();
    assert_eq!(end.len(), 1);
    near(m.face(end[0]).unwrap().center.y, 2.5, 1e-5);
    near(m.volume(), 3.0, 1e-5);
    solid(&m, 2);
    let end = m.inset(&end, 0.25, -1.0).unwrap();
    near(m.face(end[0]).unwrap().area, 0.25, 1e-5);
    solid(&m, 2);
    let before = m.clone();
    let e = m.inset(&end, 0.3, 0.0).unwrap_err();
    assert!(e.0.contains("is too large"), "{e}");
    assert_eq!(m.face_count(), before.face_count());

    let mut m = EditMesh::block(Vec3::splat(3.0), [3; 3]).unwrap();
    let all = facing(&m, Vec3::Y);
    m.extrude_faces(&all, 1.0).unwrap();
    solid(&m, 2);
    near(m.volume(), 36.0, 1e-3);
    let mut m = EditMesh::block(Vec3::splat(3.0), [3; 3]).unwrap();
    let all = facing(&m, Vec3::Y);
    m.inset_faces(&all, 0.2, -0.5).unwrap();
    solid(&m, 2);
    let mut m = EditMesh::block(Vec3::splat(3.0), [3; 3]).unwrap();
    m.inset(&all, 0.2, 0.0).unwrap();
    solid(&m, 2);
    near(m.volume(), 27.0, 1e-3);

    // A sheet becomes solid in both directions.
    for amount in [0.5, -0.5] {
        let mut m = EditMesh::plane(Vec2::new(2.0, 1.0), [3, 2]).unwrap();
        let all: Vec<u32> = (0..6).collect();
        m.extrude(&all, amount).unwrap();
        solid(&m, 2);
        near(m.volume(), 1.0, 1e-4);
    }
    let mut m = cube(1.0);
    let top = facing(&m, Vec3::Y);
    m.extrude_along(
        &top,
        &[v(0.0, 1.0, 0.0), v(0.0, 1.9, 1.0), v(0.0, 2.0, 3.0)],
        0.5,
        45.0,
    )
    .unwrap();
    solid(&m, 2);
    let mut m = cube(1.0);
    let top = facing(&m, Vec3::Y);
    // The axis on the edge of a face: a hinge.
    m.spin(&top, v(0.5, 0.5, 0.0), Vec3::NEG_Z, 90.0, 12)
        .unwrap();
    solid(&m, 2);
    near(m.volume(), 1.0 + std::f32::consts::FRAC_PI_4, 0.01);
    assert!(
        m.extrude(&(0..m.face_count() as u32).collect::<Vec<_>>(), 1.0)
            .is_err()
    );
}

#[test]
fn bevels_stay_closed() {
    for segments in [1, 2, 3, 6] {
        let mut m = cube(2.0);
        let all = m.edges(&Query::default()).unwrap();
        m.bevel(&all, 0.5, segments).unwrap();
        solid(&m, 2);
        if segments == 6 {
            // A rounded cube: 1 + 6 sides + 12 quarter cylinders + a sphere.
            let pi = std::f32::consts::PI;
            near(
                m.volume(),
                1.0 + 3.0 + 3.0 * pi * 0.25 + 4.0 / 3.0 * pi * 0.125,
                0.05,
            );
        }
        let mut m = cube(2.0);
        m.bevel(&all[..1], 0.5, segments).unwrap();
        solid(&m, 2);
        // The top loop of a cylinder: two edges per point.
        let mut m = EditMesh::cylinder(1.0, 2.0, 16).unwrap();
        let rim = m.face_edges(&facing(&m, Vec3::Y)).unwrap();
        m.bevel(&rim, 0.2, segments).unwrap();
        solid(&m, 2);
        let mut m = cube(2.0);
        m.bevel_points(&(0..8).collect::<Vec<_>>(), 0.6, segments)
            .unwrap();
        solid(&m, 2);
        // An L shape has concave edges and mixed points.
        let l = [
            (0.0, 0.0),
            (3.0, 0.0),
            (3.0, 1.0),
            (1.0, 1.0),
            (1.0, 3.0),
            (0.0, 3.0),
        ]
        .map(|(x, y)| Vec2::new(x, y));
        let mut m = EditMesh::prism(&l, &[], 1.0).unwrap();
        let all = m.edges(&Query::default()).unwrap();
        m.bevel(&all, 0.2, segments).unwrap();
        solid(&m, 2);
        // A point with many neighbors, only one edge.
        let mut m = EditMesh::icosphere(1.0, 1).unwrap();
        let e = m.edges(&Query::default()).unwrap();
        m.bevel(&e[..1], 0.05, segments).unwrap();
        solid(&m, 2);
        m = EditMesh::icosphere(1.0, 1).unwrap();
        m.bevel(&e, 0.04, segments).unwrap();
        solid(&m, 2);
        let mut sheet = EditMesh::plane(Vec2::splat(4.0), [4, 4]).unwrap();
        let inner = Query {
            boundary: Some(false),
            ..Query::default()
        };
        let e = sheet.edges(&inner).unwrap();
        sheet.bevel(&e, 0.1, segments).unwrap();
        sound(&sheet.build());
        assert_eq!(sheet.boundary_loops().len(), 1);
        near(sheet.area(), 16.0, 1e-3);
    }
    let mut m = cube(1.0);
    let all = m.edges(&Query::default()).unwrap();
    assert!(m.bevel(&all, 0.5, 1).unwrap_err().0.contains("at most"));
}

#[test]
fn subdivision() {
    let mut m = cube(1.0);
    m.subdivide(Some(&facing(&m, Vec3::Y)), 2).unwrap();
    solid(&m, 2);
    near(m.volume(), 1.0, 1e-5);
    let mut m = cube(2.0);
    m.smooth_subdivide(3).unwrap();
    solid(&m, 2);
    assert_eq!(m.face_count(), 384);
    assert!(m.volume() < 5.0);
    // A full crease preserves the cube.
    let mut m = cube(2.0);
    m.crease(&m.edges(&Query::default()).unwrap(), 10.0)
        .unwrap();
    m.smooth_subdivide(3).unwrap();
    near(m.volume(), 8.0, 1e-4);
    let mut m = EditMesh::cylinder(1.0, 2.0, 12).unwrap();
    let up = m
        .edges(&Query::default())
        .unwrap()
        .into_iter()
        .find(|e| m.point(e[0]).unwrap().y != m.point(e[1]).unwrap().y)
        .unwrap();
    let cut = m.loop_cut(up, 3, 0.0).unwrap();
    assert_eq!(cut.len(), 36);
    m.pick_edges(&cut, &m.edges_map()).unwrap();
    assert_eq!(m.edge_loop(cut[0]).unwrap().len(), 12);
    solid(&m, 2);
    let mut m = cube(1.0);
    let bottom_up = m
        .edges(&Query::default())
        .unwrap()
        .into_iter()
        .map(|[a, b]| {
            if m.at(a).y < m.at(b).y {
                [a, b]
            } else {
                [b, a]
            }
        })
        .find(|e| m.at(e[0]).y < m.at(e[1]).y)
        .unwrap();
    let cut = m.loop_cut(bottom_up, 1, 0.5).unwrap();
    assert!(
        cut.iter()
            .flatten()
            .all(|p| (m.at(*p).y - 0.25).abs() < 1e-5)
    );
}

#[test]
fn boolean_volumes() {
    let a = cube(2.0);
    let run = |a: &EditMesh, b: &EditMesh, op| {
        let mut m = a.clone();
        m.boolean(b, op).unwrap();
        assert!(m.is_closed());
        sound(&m.build());
        m
    };
    use Boolean::{Difference, Intersect, Union};
    // (second solid, volume of the intersection)
    let list = [
        (at(&a, v(1.0, 0.5, 0.3)), 1.0 * 1.5 * 1.7),
        // Coplanar faces on several sides.
        (at(&a, v(1.0, 0.0, 0.0)), 4.0),
        (at(&a, v(1.0, 1.0, 0.0)), 2.0),
        (
            at(
                &EditMesh::block(v(1.0, 2.0, 1.0), [2, 3, 1]).unwrap(),
                v(0.0, 0.0, 0.0),
            ),
            2.0,
        ),
        (at(&cube(1.0), v(0.5, 0.5, 0.5)), 1.0),
        (EditMesh::block(v(1.0, 4.0, 1.0), [1; 3]).unwrap(), 2.0),
        (at(&cube(1.0), v(0.3, 1.0, 0.2)), 0.5),
    ];
    for (i, (b, both)) in list.iter().enumerate() {
        println!("case {i}");
        let (va, vb) = (a.volume(), b.volume());
        near(run(&a, b, Union).volume(), va + vb - both, 1e-3);
        if va - both > 0.0 {
            near(run(&a, b, Difference).volume(), va - both, 1e-3);
        }
        near(run(&a, b, Intersect).volume(), *both, 1e-3);
    }
    // A clean result: a square through hole = genus 1, adjacent cubes = one block.
    let hole = run(&a, &list[5].0, Difference);
    assert!(hole.volume() > 0.0);
    let side = run(&a, &at(&a, v(2.0, 0.0, 0.0)), Union);
    near(side.volume(), 16.0, 1e-3);
    assert_eq!(side.euler(), 2);
    assert_eq!(side.point_count(), 12);
    let corner = run(&a, &at(&a, v(1.0, 1.0, 1.0)), Difference);
    assert_eq!(
        (corner.euler(), corner.point_count(), corner.face_count()),
        (2, 14, 9)
    );
    // Exactly identical solids, and ones that do not touch.
    near(run(&a, &a, Union).volume(), 8.0, 1e-4);
    let mut m = a.clone();
    assert!(m.boolean(&a, Difference).is_err());
    assert!(m.boolean(&at(&a, v(9.0, 0.0, 0.0)), Intersect).is_err());
    near(m.volume(), 8.0, 0.0);
    near(
        run(&a, &at(&a, v(9.0, 0.0, 0.0)), Union).volume(),
        16.0,
        1e-3,
    );
    // A cavity inside.
    let hollow = run(&a, &cube(1.0), Difference);
    near(hollow.volume(), 7.0, 1e-4);
    let sheet = EditMesh::plane(Vec2::splat(4.0), [1, 1]).unwrap();
    assert!(a.clone().boolean(&sheet, Difference).is_err());
    let mut cut = sheet.clone();
    cut.boolean(&a, Difference).unwrap();
    near(cut.area(), 12.0, 1e-3);
}

#[test]
fn boolean_survives_round_and_turned_shapes() {
    let ball = EditMesh::ball(1.0, 20, 10).unwrap();
    let tube = EditMesh::cylinder(0.4, 3.0, 16).unwrap();
    let ico = EditMesh::icosphere(0.9, 2).unwrap();
    let gear = EditMesh::torus(1.0, 0.3, 20, 8).unwrap();
    let shapes = [cube(1.4), ball, tube, ico, gear];
    for (i, a) in shapes.iter().enumerate() {
        for (j, b) in shapes.iter().enumerate().skip(i) {
            for turn in 0..2 {
                let q = Quat::from_euler(
                    panggung_core::glam::EulerRot::XYZ,
                    turn as f32 * 0.7,
                    turn as f32 * 0.5,
                    turn as f32 * 0.25,
                );
                let mut b = b.clone();
                let shift = v(0.31, 0.17, 0.05) * turn as f32;
                b.transform(None, Affine3A::from_rotation_translation(q, shift))
                    .unwrap();
                let volume = |op| {
                    let mut m = a.clone();
                    match m.boolean(&b, op) {
                        Ok(()) => {
                            assert!(m.is_closed());
                            m.volume()
                        }
                        Err(e) => {
                            assert!(e.0.contains("empty"), "{i} {j} {turn} {op:?}: {e}");
                            0.0
                        }
                    }
                };
                let both = volume(Boolean::Intersect);
                near(volume(Boolean::Union), a.volume() + b.volume() - both, 0.01);
                near(volume(Boolean::Difference), a.volume() - both, 0.01);
            }
        }
    }
}

#[test]
fn slicing_and_mirroring() {
    let mut m = cube(2.0);
    let cap = m
        .slice(v(0.0, 0.5, 0.0), Vec3::Y, Keep::Below, true)
        .unwrap();
    assert_eq!(cap.len(), 1);
    near(m.face(cap[0]).unwrap().normal.y, 1.0, 1e-5);
    near(m.volume(), 6.0, 1e-4);
    solid(&m, 2);
    let mut m = cube(2.0);
    m.slice(Vec3::ZERO, v(1.0, 1.0, 1.0), Keep::Both, false)
        .unwrap();
    solid(&m, 2);
    near(m.volume(), 8.0, 1e-4);
    // A hollow section is closed as a ring, and a concave face is cut many times.
    let mut m = EditMesh::tube(2.0, 1.0, 2.0, 32).unwrap();
    m.slice(Vec3::ZERO, Vec3::Y, Keep::Above, true).unwrap();
    solid(&m, 0);
    let mut m = EditMesh::tube(2.0, 1.0, 2.0, 32).unwrap();
    m.slice(v(0.0, 0.0, 0.1), Vec3::Z, Keep::Above, true)
        .unwrap();
    solid(&m, 2);
    let u = [
        (0.0, 0.0),
        (3.0, 0.0),
        (3.0, 3.0),
        (2.0, 3.0),
        (2.0, 1.0),
        (1.0, 1.0),
        (1.0, 3.0),
        (0.0, 3.0),
    ]
    .map(|(x, y)| Vec2::new(x, y));
    let mut m = EditMesh::prism(&u, &[], 1.0).unwrap();
    m.slice(v(0.0, 0.0, 2.0), Vec3::Z, Keep::Above, true)
        .unwrap();
    assert!(m.is_closed());
    near(m.volume(), 2.0, 1e-4);
    assert!(
        cube(1.0)
            .slice(Vec3::Y * 9.0, Vec3::Y, Keep::Above, true)
            .is_err()
    );
    assert!(
        EditMesh::plane(Vec2::ONE, [1, 1])
            .unwrap()
            .slice(Vec3::ZERO, Vec3::X, Keep::Above, true)
            .is_err()
    );

    let mut m = at(&cube(1.0), v(0.5, 0.0, 0.0));
    m.mirror(Vec3::ZERO, Vec3::X, 1e-4).unwrap();
    solid(&m, 2);
    near(m.volume(), 2.0, 1e-5);
    let p: Vec<Vec3> = (0..m.point_count() as u32)
        .map(|i| m.point(i).unwrap())
        .collect();
    assert!(
        p.iter()
            .all(|a| p.iter().any(|b| b.distance(*a * v(-1.0, 1.0, 1.0)) < 1e-5))
    );
}

#[test]
fn joining_and_cleaning() {
    let mut m = cube(1.0);
    m.array(4, Vec3::X).unwrap();
    m.weld(None, 1e-4).unwrap();
    solid(&m, 2);
    assert_eq!(m.point_count(), 20);
    let mut m = at(&cube(1.0), Vec3::X * 3.0);
    m.array_radial(6, Vec3::ZERO, Vec3::Y, 360.0).unwrap();
    assert_eq!(m.islands().len(), 6);
    near(m.volume(), 6.0, 1e-3);
    let part = m.separate(&m.islands()[2]).unwrap();
    near(part.volume(), 1.0, 1e-4);
    assert_eq!(m.islands().len(), 5);
    let mut m = cube(1.0);
    m.join(
        &EditMesh::ball(0.2, 8, 6).unwrap(),
        Affine3A::from_scale(v(-1.0, 1.0, 1.0)),
    )
    .unwrap();
    assert!(m.is_closed());

    let mut m = cube(1.0);
    m.flip(Some(&[0, 3])).unwrap();
    assert!(!m.is_closed());
    m.orient().unwrap();
    solid(&m, 2);
    // The inner shell must face the cavity.
    let mut m = cube(3.0);
    m.join(&cube(1.0), Affine3A::IDENTITY).unwrap();
    m.orient().unwrap();
    near(m.volume(), 26.0, 1e-3);

    let mut m = cube(1.0);
    m.delete_faces(&facing(&m, Vec3::Y)).unwrap();
    assert!(!m.is_closed());
    let mut thick = m.clone();
    thick.solidify(0.1).unwrap();
    solid(&thick, 2);
    near(thick.volume(), 1.0 - 0.8 * 0.8 * 0.9, 1e-4);
    thick = m.clone();
    thick.solidify(-0.1).unwrap();
    solid(&thick, 2);
    assert_eq!(m.fill_holes(0).unwrap().len(), 1);
    solid(&m, 2);

    let mut m = cube(1.0);
    m.join(&cube(1.0), Affine3A::from_translation(Vec3::Y * 3.0))
        .unwrap();
    let up: Vec<u32> = facing(&m, Vec3::Y);
    let down = facing(&m, Vec3::NEG_Y);
    let (a, b) = (
        *up.iter()
            .min_by(|a, b| m.center(**a).y.total_cmp(&m.center(**b).y))
            .unwrap(),
        *down
            .iter()
            .max_by(|a, b| m.center(**a).y.total_cmp(&m.center(**b).y))
            .unwrap(),
    );
    m.bridge(a, b, 3).unwrap();
    solid(&m, 2);
    near(m.volume(), 4.0, 1e-4);
    let mut m = EditMesh::cylinder(1.0, 1.0, 12).unwrap();
    m.join(
        &EditMesh::cylinder(1.0, 1.0, 7).unwrap(),
        Affine3A::from_translation(Vec3::Y * 3.0),
    )
    .unwrap();
    let caps: Vec<u32> = [facing(&m, Vec3::Y), facing(&m, Vec3::NEG_Y)]
        .concat()
        .into_iter()
        .filter(|f| (m.center(*f).y - 1.5).abs() < 1.2)
        .collect();
    m.delete_faces(&caps).unwrap();
    let l = m.boundary_loops();
    m.bridge_loops(&l[0], &l[1], 1).unwrap();
    solid(&m, 2);

    let mut m = cube(1.0);
    m.triangulate(None).unwrap();
    assert_eq!(m.face_count(), 12);
    m.quads(1.0).unwrap();
    assert_eq!(m.face_count(), 6);
    m.poke(&[0], 0.5).unwrap();
    solid(&m, 2);
}

#[test]
fn deforming_keeps_mesh_valid() {
    let rod = EditMesh::block(v(1.0, 6.0, 1.0), [2, 12, 2]).unwrap();
    let mut m = rod.clone();
    m.bend(Axis::Y, Axis::X, 90.0).unwrap();
    solid(&m, 2);
    near(m.volume(), 6.0, 0.1);
    let mut m = rod.clone();
    m.twist(Axis::Y, 90.0).unwrap();
    solid(&m, 2);
    let mut m = rod.clone();
    m.taper(Axis::Y, 0.0).unwrap();
    near(m.volume(), 2.0, 0.05);
    assert!(rod.clone().bend(Axis::Y, Axis::Y, 9.0).is_err());

    let ball = EditMesh::icosphere(1.0, 4).unwrap();
    let mut m = ball.clone();
    m.displace(None, 0.2, 0.7, 4, 7).unwrap();
    solid(&m, 2);
    let mut same = ball.clone();
    same.displace(None, 0.2, 0.7, 4, 7).unwrap();
    assert_eq!(m.build().vertices, same.build().vertices);
    let rough = m.area();
    let mut flat = m.clone();
    flat.smooth(None, 10, 0.5, false).unwrap();
    m.smooth(None, 10, 0.5, true).unwrap();
    assert!(m.area() < rough);
    assert!(flat.volume() < m.volume());
    near(m.volume(), ball.volume(), 0.25);

    let mut m = ball.clone();
    let top = Query {
        min: Some(v(-9.0, 0.99, -9.0)),
        ..Query::default()
    };
    let p = m.points(&top).unwrap();
    m.move_soft(&p, Vec3::Y, 0.5, Falloff::Smooth).unwrap();
    near(m.bounds().1.y, 2.0, 1e-3);
    near(m.bounds().0.y, -1.0, 1e-3);
    for brush in [
        Brush::Inflate,
        Brush::Grab,
        Brush::Smooth,
        Brush::Pinch,
        Brush::Flatten,
    ] {
        let mut m = ball.clone();
        m.sculpt(brush, Vec3::Y, 0.5, 0.3, Vec3::X, Falloff::Sphere)
            .unwrap();
        solid(&m, 2);
        assert!((0..m.point_count() as u32).any(|i| m.at(i) != ball.at(i)));
        near(m.bounds().0.y, -1.0, 1e-3);
    }
    assert!(
        m.sculpt(
            Brush::Grab,
            Vec3::Y * 9.0,
            0.5,
            1.0,
            Vec3::X,
            Falloff::Linear
        )
        .is_err()
    );
}

#[test]
fn simplifying_and_remeshing() {
    let mut m = EditMesh::icosphere(1.0, 4).unwrap();
    let v0 = m.volume();
    m.decimate(0.1).unwrap();
    solid(&m, 2);
    assert!(m.face_count() <= 512);
    near(m.volume(), v0, 0.08);
    let mut m = EditMesh::block(Vec3::splat(2.0), [8; 3]).unwrap();
    m.decimate(0.03).unwrap();
    solid(&m, 2);
    near(m.volume(), 8.0, 1e-3);
    let mut sheet = EditMesh::plane(Vec2::splat(4.0), [10, 10]).unwrap();
    sheet.decimate(0.05).unwrap();
    near(sheet.area(), 16.0, 1e-3);

    let mut m = cube(2.0);
    m.join(&cube(2.0), Affine3A::from_translation(v(1.0, 1.0, 1.0)))
        .unwrap();
    m.remesh(0.1).unwrap();
    assert!(m.is_closed());
    near(m.volume(), 15.0, 0.4);
    sound(&m.build());
    assert!(m.remesh(1e-5).unwrap_err().0.contains("at least about"));
}

#[test]
fn uv_color_weights() {
    let mut m = cube(1.0);
    m.uv_unwrap(66.0, 0.01).unwrap();
    let uv: Vec<Vec2> = m.build().vertices.iter().map(|x| x.uv).collect();
    assert!(
        uv.iter()
            .all(|p| p.cmpge(Vec2::ZERO).all() && p.cmple(Vec2::ONE).all())
    );
    // The six islands do not overlap: the center point of each face lies in only one box.
    let boxes: Vec<(Vec2, Vec2)> = m
        .faces
        .iter()
        .map(|f| {
            f.corners.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), c| {
                (a.min(c.uv), b.max(c.uv))
            })
        })
        .collect();
    for (i, a) in boxes.iter().enumerate() {
        let c = (a.0 + a.1) * 0.5;
        assert!(
            boxes
                .iter()
                .enumerate()
                .all(|(j, b)| i == j || !(c.cmpge(b.0).all() && c.cmple(b.1).all()))
        );
    }
    let mut ball = EditMesh::ball(1.0, 16, 8).unwrap();
    ball.uv_ball(None, Axis::Y).unwrap();
    for f in &ball.faces {
        let (lo, hi) = f.corners.iter().fold((f32::MAX, f32::MIN), |(a, b), c| {
            (a.min(c.uv.x), b.max(c.uv.x))
        });
        assert!(hi - lo < 0.2);
    }
    m.uv_cylinder(None, Axis::Y).unwrap();
    m.uv_planar(None, Vec3::Z, 2.0).unwrap();
    m.uv_transform(None, Vec2::splat(2.0), 90.0, Vec2::X)
        .unwrap();
    m.paint_faces(Some(&[0]), panggung_core::Color3::new(1.0, 0.0, 0.0), 1.0)
        .unwrap();
    m.paint_points(None, panggung_core::Color3::WHITE, 0.5)
        .unwrap();
    sound(&m.build());

    let mut m = EditMesh::block(v(1.0, 4.0, 1.0), [1, 8, 1]).unwrap();
    m.weights_by_distance(
        None,
        &[
            (v(0.0, -2.0, 0.0), Vec3::ZERO),
            (Vec3::ZERO, v(0.0, 2.0, 0.0)),
        ],
        4.0,
    )
    .unwrap();
    for x in m.build().vertices {
        near(x.weights.element_sum(), 1.0, 1e-5);
        let main = usize::from(x.weights.y > x.weights.x);
        if x.position.y.abs() > 0.4 {
            assert_eq!(x.joints[main], u16::from(x.position.y > 0.0));
        }
    }
    m.set_weight(&[0], 5, 0.25).unwrap();
    m.subdivide(None, 1).unwrap();
    m.smooth_subdivide(1).unwrap();
    assert!(
        m.build()
            .vertices
            .iter()
            .all(|x| (x.weights.element_sum() - 1.0).abs() < 1e-4)
    );
    m.clear_weights();
    assert!(m.build().vertices.iter().all(|x| x.weights == Vec4::ZERO));
}

#[test]
fn normals_follow_the_smoothing_angle() {
    let mut m = cube(1.0);
    assert_eq!(m.build().vertices.len(), 24);
    m.shade(180.0).unwrap();
    m.uv_planar(None, Vec3::Y, 1.0).unwrap();
    assert_eq!(m.build().vertices.len(), 8);
    let e = m.edges(&Query::default()).unwrap();
    m.sharp(&e, true).unwrap();
    assert_eq!(m.build().vertices.len(), 24);
    let mut m = cube(1.0);
    m.sharp(&e[..1], false).unwrap();
    assert!(
        m.build()
            .vertices
            .iter()
            .any(|x| x.normal.max_element() < 0.8)
    );
    // A round trip through MeshData preserves both sharp and smooth edges.
    for d in [
        shape("Block").unwrap(),
        shape("Ball").unwrap(),
        shape("Cylinder").unwrap(),
    ] {
        let again = EditMesh::from_mesh(&d).build();
        assert_eq!(again.vertices.len(), d.vertices.len());
        for x in &again.vertices {
            assert!(
                d.vertices.iter().any(
                    |y| x.position.distance(y.position) < 1e-5 && x.normal.dot(y.normal) > 0.99
                )
            );
        }
    }
}

#[test]
fn bad_input_is_an_error_and_changes_nothing() {
    let nan = f32::NAN;
    assert!(EditMesh::block(v(0.0, 1.0, 1.0), [1; 3]).is_err());
    assert!(EditMesh::ball(nan, 8, 8).is_err());
    assert!(EditMesh::ball(1.0, 1, 8).is_err());
    assert!(EditMesh::torus(0.1, 0.5, 8, 8).is_err());
    assert!(EditMesh::polygon(&[Vec3::ZERO, Vec3::X]).is_err());
    assert!(EditMesh::from_polygons(&[Vec3::ZERO; 3], &[vec![0, 1, 7]]).is_err());
    assert!(EditMesh::lathe(&[Vec2::new(-1.0, 0.0), Vec2::ONE], 8, 360.0, false).is_err());
    assert!(EditMesh::sweep(&[Vec2::ZERO; 4], &[Vec3::ZERO, Vec3::X], &Sweep::default()).is_err());
    assert!(EditMesh::sweep(&[], &[], &Sweep::default()).is_err());
    assert!(EditMesh::loft(&[], &Loft::default()).is_err());
    assert!(EditMesh::prism(&[], &[], 1.0).is_err());
    let huge: Vec<Vec3> = (0..20_000)
        .map(|i| Quat::from_rotation_z(i as f32 * 3e-4) * Vec3::X)
        .collect();
    assert!(EditMesh::polygon(&huge).unwrap_err().0.contains("limit"));
    let mut m = cube(1.0);
    let before = m.build();
    assert!(m.extrude(&[0], nan).is_err());
    assert!(m.extrude_by(&[0], Vec3::splat(f32::MAX)).is_err());
    assert!(m.bevel(&[[0, 7], [0, 6], [1, 5]], 0.1, 1).is_err());
    assert!(m.smooth_subdivide(9).is_err());
    assert!(m.array(100_000, Vec3::X).is_err());
    assert!(m.transform(None, Affine3A::from_scale(Vec3::ZERO)).is_err());
    assert!(m.uv_box(None, 0.0).is_err());
    assert!(m.delete_faces(&[0, 1, 2, 3, 4, 5]).is_err());
    assert!(m.bridge(1, 1, 1).is_err());
    assert_eq!(m.build().vertices, before.vertices);
    assert!(Axis::from_name("W").unwrap_err().0.contains("X, Y, Z"));
    // Corrupt MeshData does not cause a panic.
    let mut d = before.clone();
    d.indices.extend([0, 1, 999, 2, 2, 2, 5]);
    d.vertices[3].position.x = nan;
    let m = EditMesh::from_mesh(&d);
    m.build();
    EditMesh::default().build();
    assert!(!EditMesh::default().is_closed());
}

/// Repeated booleans followed by other operations; the volume must match its slices at every step.
#[test]
fn boolean_chains_stay_usable() {
    let mut m = cube(3.0);
    let steps = [
        (
            EditMesh::cylinder(0.8, 4.0, 24),
            v(0.0, 0.0, 0.0),
            Boolean::Difference,
        ),
        (
            EditMesh::block(v(1.0, 1.0, 4.0), [1; 3]),
            v(1.5, 0.5, 0.0),
            Boolean::Difference,
        ),
        (
            EditMesh::ball(1.0, 16, 10),
            v(-1.5, 1.5, 0.3),
            Boolean::Union,
        ),
        (
            EditMesh::wedge(v(1.0, 1.0, 1.0)),
            v(0.0, 1.9, 1.0),
            Boolean::Union,
        ),
    ];
    for (i, (b, p, op)) in steps.into_iter().enumerate() {
        let b = at(&b.unwrap(), p);
        let mut both = m.clone();
        both.boolean(&b, Boolean::Intersect).unwrap();
        let add = if op == Boolean::Union {
            b.volume()
        } else {
            0.0
        };
        let want = m.volume() + add - both.volume();
        m.boolean(&b, op).unwrap();
        near(m.volume(), want, 0.01);
        if i == 0 {
            assert_eq!(m.euler(), 0);
            let sharp = Query {
                sharper: Some(50.0),
                ..Query::default()
            };
            let mut round = m.clone();
            round.bevel(&m.edges(&sharp).unwrap(), 0.1, 3).unwrap();
            assert!(round.is_closed() && round.volume() < m.volume());
            sound(&round.build());
        }
    }
    let mut c = m.clone();
    c.smooth_subdivide(1).unwrap();
    assert!(c.is_closed());
    c = m.clone();
    c.decimate(0.5).unwrap();
    assert!(c.is_closed());
    assert!(EditMesh::from_mesh(&m.build()).is_closed());
    m.slice(Vec3::splat(0.1), v(0.3, 1.0, 0.2), Keep::Above, true)
        .unwrap();
    assert!(m.is_closed());
}
