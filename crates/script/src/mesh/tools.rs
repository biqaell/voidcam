//! The `Mesh` methods: thin wrappers around each tool in `EditMesh`.

use super::*;

/// For typo suggestions.
pub const METHODS: &[&str] = &[
    "Array",
    "ArrayRadial",
    "Bend",
    "Bevel",
    "BevelPoints",
    "Boolean",
    "BoundaryLoops",
    "Bounds",
    "Bridge",
    "BridgeLoops",
    "ClearWeights",
    "Clone",
    "Crease",
    "Decimate",
    "DeleteFaces",
    "Displace",
    "EdgeLoop",
    "EdgeRing",
    "Edges",
    "Extrude",
    "ExtrudeAlong",
    "ExtrudeBy",
    "ExtrudeFaces",
    "Face",
    "FaceEdges",
    "FacePoints",
    "Faces",
    "FillHoles",
    "Flip",
    "Grow",
    "Inset",
    "InsetFaces",
    "Islands",
    "Join",
    "LoopCut",
    "Mirror",
    "MoveSoft",
    "Orient",
    "PaintFaces",
    "PaintPoints",
    "Point",
    "Points",
    "Poke",
    "Quads",
    "Remesh",
    "Sculpt",
    "Separate",
    "SetPoint",
    "SetWeight",
    "Shade",
    "Sharp",
    "Slice",
    "Smooth",
    "SmoothSubdivide",
    "Solidify",
    "Spin",
    "Subdivide",
    "TagFaces",
    "TagPoints",
    "Taper",
    "ToPart",
    "Transform",
    "Triangulate",
    "Twist",
    "Untag",
    "UpdatePart",
    "UvBall",
    "UvBox",
    "UvCylinder",
    "UvPlanar",
    "UvTransform",
    "UvUnwrap",
    "WeightsByDistance",
    "Weld",
];

pub fn selecting<T: UserDataMethods<M>>(m: &mut T) {
    let everything = |v: Any, lua: &Lua| -> mlua::Result<Any> {
        if v.is_nil() { query_all(lua) } else { Ok(v) }
    };
    m.add_method("Faces", move |lua, m, q: Any| m.faces(&everything(q, lua)?));
    m.add_method("Points", move |lua, m, q: Any| {
        m.points(&everything(q, lua)?)
    });
    m.add_method("Edges", move |lua, m, q: Any| m.edges(&everything(q, lua)?));
    m.add_method_mut("TagFaces", |_, m, (name, f): (String, Any)| {
        let f = m.faces(&f)?;
        ok(m.0.tag_faces(&name, &f))
    });
    m.add_method_mut("TagPoints", |_, m, (name, p): (String, Any)| {
        let p = m.points(&p)?;
        ok(m.0.tag_points(&name, &p))
    });
    m.add_method_mut("Untag", |_, m, name: String| {
        m.0.untag(&name);
        Ok(())
    });
    m.add_method("EdgeLoop", |_, m, e: [u32; 2]| ok(m.0.edge_loop(e)));
    m.add_method("EdgeRing", |_, m, e: [u32; 2]| ok(m.0.edge_ring(e)));
    m.add_method("FacePoints", |_, m, f: Any| {
        ok(m.0.face_points(&m.faces(&f)?))
    });
    m.add_method("FaceEdges", |_, m, f: Any| {
        ok(m.0.face_edges(&m.faces(&f)?))
    });
    m.add_method("Grow", |_, m, f: Any| ok(m.0.grow(&m.faces(&f)?)));
    m.add_method("Islands", |_, m, ()| Ok(m.0.islands()));
    m.add_method("BoundaryLoops", |_, m, ()| Ok(m.0.boundary_loops()));
}

/// A condition that always holds.
fn query_all(lua: &Lua) -> mlua::Result<Any> {
    let t = lua.create_table()?;
    t.set("Invert", false)?;
    Ok(Any::Table(t))
}

pub fn shaping<T: UserDataMethods<M>>(m: &mut T) {
    m.add_method_mut("Extrude", |_, m, (f, amount): (Any, f32)| {
        let f = m.faces(&f)?;
        ok(m.0.extrude(&f, amount))
    });
    m.add_method_mut("ExtrudeBy", |_, m, (f, offset): (Any, V3)| {
        let f = m.faces(&f)?;
        ok(m.0.extrude_by(&f, offset.0))
    });
    m.add_method_mut("ExtrudeFaces", |_, m, (f, amount): (Any, f32)| {
        let f = m.faces(&f)?;
        ok(m.0.extrude_faces(&f, amount))
    });
    type Along = (Any, Vec<V3>, Option<f32>, Option<f32>);
    m.add_method_mut("ExtrudeAlong", |_, m, (f, path, scale, twist): Along| {
        let f = m.faces(&f)?;
        ok(m.0.extrude_along(&f, &v3s(path), scale.unwrap_or(1.0), twist.unwrap_or(0.0)))
    });
    type Spin = (Any, V3, V3, f32, Option<u32>);
    m.add_method_mut("Spin", |_, m, (f, center, axis, degrees, s): Spin| {
        let f = m.faces(&f)?;
        ok(m.0.spin(&f, center.0, axis.0, degrees, s.unwrap_or(16)))
    });
    m.add_method_mut(
        "Inset",
        |_, m, (f, amount, depth): (Any, f32, Option<f32>)| {
            let f = m.faces(&f)?;
            ok(m.0.inset(&f, amount, depth.unwrap_or(0.0)))
        },
    );
    m.add_method_mut(
        "InsetFaces",
        |_, m, (f, amount, depth): (Any, f32, Option<f32>)| {
            let f = m.faces(&f)?;
            ok(m.0.inset_faces(&f, amount, depth.unwrap_or(0.0)))
        },
    );
    m.add_method_mut("Bevel", |_, m, (e, width, s): (Any, f32, Option<u32>)| {
        let e = m.edges(&e)?;
        ok(m.0.bevel(&e, width, s.unwrap_or(1)))
    });
    m.add_method_mut(
        "BevelPoints",
        |_, m, (p, width, s): (Any, f32, Option<u32>)| {
            let p = m.points(&p)?;
            ok(m.0.bevel_points(&p, width, s.unwrap_or(1)))
        },
    );
    m.add_method_mut(
        "LoopCut",
        |_, m, (e, cuts, slide): ([u32; 2], Option<u32>, Option<f32>)| {
            ok(m.0.loop_cut(e, cuts.unwrap_or(1), slide.unwrap_or(0.0)))
        },
    );
    m.add_method_mut("Bridge", |_, m, (a, b, s): (u32, u32, Option<u32>)| {
        ok(m.0.bridge(a, b, s.unwrap_or(1)))
    });
    m.add_method_mut(
        "BridgeLoops",
        |_, m, (a, b, s): (Vec<u32>, Vec<u32>, Option<u32>)| {
            ok(m.0.bridge_loops(&a, &b, s.unwrap_or(1)))
        },
    );
    m.add_method_mut("FillHoles", |_, m, sides: Option<u32>| {
        ok(m.0.fill_holes(sides.unwrap_or(0)))
    });
    m.add_method_mut("Solidify", |_, m, thickness: f32| {
        ok(m.0.solidify(thickness))
    });
    m.add_method_mut("Subdivide", |_, m, (f, levels): (Any, Option<u32>)| {
        let f = m.some_faces(&f)?;
        ok(m.0.subdivide(f.as_deref(), levels.unwrap_or(1)))
    });
    m.add_method_mut(
        "Slice",
        |_, m, (point, normal, keep, fill): (V3, V3, Any, Option<bool>)| {
            ok(m.0.slice(
                point.0,
                normal.0,
                named(keep, "Both", Keep::from_name)?,
                fill.unwrap_or(true),
            ))
        },
    );
    m.add_method_mut("Triangulate", |_, m, f: Any| {
        let f = m.some_faces(&f)?;
        ok(m.0.triangulate(f.as_deref()))
    });
    m.add_method_mut("Quads", |_, m, angle: Option<f32>| {
        ok(m.0.quads(angle.unwrap_or(5.0)))
    });
    m.add_method_mut("Poke", |_, m, (f, depth): (Any, Option<f32>)| {
        let f = m.faces(&f)?;
        ok(m.0.poke(&f, depth.unwrap_or(0.0)))
    });
}

pub fn whole<T: UserDataMethods<M>>(m: &mut T) {
    m.add_method_mut("SmoothSubdivide", |_, m, levels: Option<u32>| {
        ok(m.0.smooth_subdivide(levels.unwrap_or(1)))
    });
    m.add_method_mut("Crease", |_, m, (e, amount): (Any, f32)| {
        let e = m.edges(&e)?;
        ok(m.0.crease(&e, amount))
    });
    m.add_method_mut("Boolean", |_, m, (other, op): (UserDataRef<M>, Any)| {
        ok(m.0.boolean(&other.0, named(op, "Union", Boolean::from_name)?))
    });
    m.add_method_mut(
        "Mirror",
        |_, m, (point, normal, weld): (V3, V3, Option<f32>)| {
            ok(m.0.mirror(point.0, normal.0, weld.unwrap_or(0.001)))
        },
    );
    m.add_method_mut("Array", |_, m, (count, offset): (u32, V3)| {
        ok(m.0.array(count, offset.0))
    });
    type Radial = (u32, Option<V3>, Option<V3>, Option<f32>);
    m.add_method_mut(
        "ArrayRadial",
        |_, m, (count, center, axis, degrees): Radial| {
            let center = center.map_or(Vec3::ZERO, |v| v.0);
            ok(m.0.array_radial(
                count,
                center,
                axis.map_or(Vec3::Y, |v| v.0),
                degrees.unwrap_or(360.0),
            ))
        },
    );
    m.add_method_mut("Join", |_, m, (other, at): (UserDataRef<M>, Option<CF>)| {
        ok(m.0.join(&other.0, at.map_or(Affine3A::IDENTITY, |c| c.0)))
    });
    m.add_method_mut("Separate", |_, m, f: Any| {
        let f = m.faces(&f)?;
        made(m.0.separate(&f))
    });
    m.add_method_mut("DeleteFaces", |_, m, f: Any| {
        let f = m.faces(&f)?;
        ok(m.0.delete_faces(&f))
    });
    m.add_method_mut("Weld", |_, m, (p, distance): (Any, Option<f32>)| {
        let p = m.some_points(&p)?;
        ok(m.0.weld(p.as_deref(), distance.unwrap_or(0.001)))
    });
    m.add_method_mut("Decimate", |_, m, ratio: f32| ok(m.0.decimate(ratio)));
    m.add_method_mut("Remesh", |_, m, voxel: f32| ok(m.0.remesh(voxel)));
    m.add_method_mut("Flip", |_, m, f: Any| {
        let f = m.some_faces(&f)?;
        ok(m.0.flip(f.as_deref()))
    });
    m.add_method_mut("Orient", |_, m, ()| ok(m.0.orient()));
    m.add_method_mut("Shade", |_, m, degrees: f32| ok(m.0.shade(degrees)));
    m.add_method_mut("Sharp", |_, m, (e, on): (Any, Option<bool>)| {
        let e = m.edges(&e)?;
        ok(m.0.sharp(&e, on.unwrap_or(true)))
    });
}

pub fn moving<T: UserDataMethods<M>>(m: &mut T) {
    // Transform(CFrame or Vector3 offset, scale?, points?)
    m.add_method_mut("Transform", |lua, m, (at, scale, p): (Any, Any, Any)| {
        let at = match &at {
            Any::Vector(v) => place(Mat3::IDENTITY, Vec3::new(v.x(), v.y(), v.z())),
            at => {
                CF::from_lua(at.clone(), lua)
                    .map_err(|_| wrong(at, "CFrame or Vector3"))?
                    .0
            }
        };
        let scale = match &scale {
            Any::Nil => Vec3::ONE,
            Any::Vector(v) => Vec3::new(v.x(), v.y(), v.z()),
            v => Vec3::splat(number(v).ok_or_else(|| wrong(v, "number or Vector3"))? as f32),
        };
        let p = m.some_points(&p)?;
        ok(m.0.transform(p.as_deref(), at * Affine3A::from_scale(scale)))
    });
    m.add_method_mut("SetPoint", |_, m, (i, at): (u32, V3)| {
        ok(m.0.set_point(i, at.0))
    });
    m.add_method_mut(
        "MoveSoft",
        |_, m, (p, offset, radius, falloff): (Any, V3, f32, Any)| {
            let p = m.points(&p)?;
            ok(m.0.move_soft(
                &p,
                offset.0,
                radius,
                named(falloff, "Smooth", Falloff::from_name)?,
            ))
        },
    );
    type Smooth = (Any, Option<u32>, Option<f32>, Option<bool>);
    m.add_method_mut("Smooth", |_, m, (p, times, strength, keep): Smooth| {
        let p = m.some_points(&p)?;
        ok(m.0.smooth(
            p.as_deref(),
            times.unwrap_or(1),
            strength.unwrap_or(0.5),
            keep.unwrap_or(true),
        ))
    });
    type Displace = (Any, f32, Option<f32>, Option<u32>, Option<u32>);
    m.add_method_mut(
        "Displace",
        |_, m, (p, amount, scale, octaves, seed): Displace| {
            let p = m.some_points(&p)?;
            let (scale, octaves) = (scale.unwrap_or(1.0), octaves.unwrap_or(3));
            ok(m.0.displace(p.as_deref(), amount, scale, octaves, seed.unwrap_or(0)))
        },
    );
    m.add_method_mut("Bend", |_, m, (axis, toward, degrees): (Any, Any, f32)| {
        let (axis, toward) = (
            named(axis, "Y", Axis::from_name)?,
            named(toward, "X", Axis::from_name)?,
        );
        ok(m.0.bend(axis, toward, degrees))
    });
    m.add_method_mut("Twist", |_, m, (axis, degrees): (Any, f32)| {
        ok(m.0.twist(named(axis, "Y", Axis::from_name)?, degrees))
    });
    m.add_method_mut("Taper", |_, m, (axis, scale): (Any, f32)| {
        ok(m.0.taper(named(axis, "Y", Axis::from_name)?, scale))
    });
    type Sculpt = (Any, V3, f32, f32, Option<V3>, Any);
    m.add_method_mut(
        "Sculpt",
        |_, m, (brush, center, radius, strength, direction, falloff): Sculpt| {
            let brush = named(brush, "Inflate", Brush::from_name)?;
            let falloff = named(falloff, "Smooth", Falloff::from_name)?;
            let direction = direction.map_or(Vec3::Y, |d| d.0);
            ok(m.0.sculpt(brush, center.0, radius, strength, direction, falloff))
        },
    );
}

pub fn surface<T: UserDataMethods<M>>(m: &mut T) {
    m.add_method_mut(
        "UvPlanar",
        |_, m, (f, normal, scale): (Any, V3, Option<f32>)| {
            let f = m.some_faces(&f)?;
            ok(m.0.uv_planar(f.as_deref(), normal.0, scale.unwrap_or(1.0)))
        },
    );
    m.add_method_mut("UvBox", |_, m, (f, scale): (Any, Option<f32>)| {
        let f = m.some_faces(&f)?;
        ok(m.0.uv_box(f.as_deref(), scale.unwrap_or(1.0)))
    });
    m.add_method_mut("UvCylinder", |_, m, (f, axis): (Any, Any)| {
        let f = m.some_faces(&f)?;
        ok(m.0.uv_cylinder(f.as_deref(), named(axis, "Y", Axis::from_name)?))
    });
    m.add_method_mut("UvBall", |_, m, (f, axis): (Any, Any)| {
        let f = m.some_faces(&f)?;
        ok(m.0.uv_ball(f.as_deref(), named(axis, "Y", Axis::from_name)?))
    });
    m.add_method_mut(
        "UvUnwrap",
        |_, m, (angle, margin): (Option<f32>, Option<f32>)| {
            ok(m.0.uv_unwrap(angle.unwrap_or(66.0), margin.unwrap_or(0.01)))
        },
    );
    type UvMove = (Any, Option<V2>, Option<f32>, Option<V2>);
    m.add_method_mut(
        "UvTransform",
        |_, m, (f, scale, degrees, offset): UvMove| {
            let f = m.some_faces(&f)?;
            let (scale, offset) = (
                scale.map_or(Vec2::ONE, |v| v.0),
                offset.map_or(Vec2::ZERO, |v| v.0),
            );
            ok(m.0.uv_transform(f.as_deref(), scale, degrees.unwrap_or(0.0), offset))
        },
    );
    m.add_method_mut(
        "PaintFaces",
        |_, m, (f, color, alpha): (Any, C3, Option<f32>)| {
            let f = m.some_faces(&f)?;
            ok(m.0.paint_faces(f.as_deref(), color.0, alpha.unwrap_or(1.0)))
        },
    );
    m.add_method_mut(
        "PaintPoints",
        |_, m, (p, color, strength): (Any, C3, Option<f32>)| {
            let p = m.some_points(&p)?;
            ok(m.0.paint_points(p.as_deref(), color.0, strength.unwrap_or(1.0)))
        },
    );
    m.add_method_mut("SetWeight", |_, m, (p, joint, weight): (Any, u16, f32)| {
        let p = m.points(&p)?;
        ok(m.0.set_weight(&p, joint, weight))
    });
    // Bones: pairs {start, end} in mesh space, in the same order as the list given to ToPart.
    m.add_method_mut(
        "WeightsByDistance",
        |_, m, (p, bones, sharpness): (Any, Vec<[V3; 2]>, Option<f32>)| {
            let p = m.some_points(&p)?;
            let bones: Vec<_> = bones.iter().map(|[a, b]| (a.0, b.0)).collect();
            ok(m.0.weights_by_distance(p.as_deref(), &bones, sharpness.unwrap_or(4.0)))
        },
    );
    m.add_method_mut("ClearWeights", |_, m, ()| {
        m.0.clear_weights();
        Ok(())
    });
}
