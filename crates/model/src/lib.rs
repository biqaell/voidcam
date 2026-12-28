//! Modeling tools for AI agents. No GPU, no external dependencies.
//!
//! [`EditMesh`] is a polygon mesh (faces may be n-gons and concave). The flow: create a shape,
//! select a part, change it, then [`EditMesh::build`] turns it into drawable `MeshData`.
//!
//! # General rules
//! - All angles are in **degrees**. Y up, forward -Z, faces counterclockwise when seen from
//!   outside.
//! - Face and point selections are lists of indices starting at **0** (`&[u32]`), an edge is a pair
//!   of points (`[u32; 2]`, in any order). `Option<&[u32]>`: `None` = everything. An empty list =
//!   an error, so a failed selection is noticed.
//! - **Indices may change after every operation.** Use return values (new faces) or tags: tags are
//!   carried over to the pieces of a tagged face. New walls from extrude, inset, and bridge are
//!   untagged.
//! - An operation that fails returns an `Error` and **the mesh does not change at all**.
//! - The result is always valid: indices within bounds, no NaN. The limit is [`MAX_POINTS`] points
//!   and faces.
//!
//! # Basic shapes for Part
//! ```text
//! shape(name: &str) -> Option<MeshData>
//!     // Block Ball Cylinder(lies along X) Wedge CornerWedge Cone Torus Plane Capsule; fills the box -0.5..0.5
//! ```
//!
//! # Creating a mesh (all `EditMesh::..`, returning `Result<EditMesh>`, centered on the origin)
//! ```text
//! block(size: Vec3, segments: [u32; 3])
//! wedge(size: Vec3)                                   corner_wedge(size: Vec3)
//! plane(size: Vec2, segments: [u32; 2])               // faces +Y, size in X and Z
//! ball(radius: f32, segments: u32, rings: u32)        icosphere(radius: f32, levels: u32)
//! cylinder(radius: f32, height: f32, segments: u32)   // upright along Y
//! cone(bottom: f32, top: f32, height: f32, segments: u32)      // radii; top 0 = pointed
//! tube(outer: f32, inner: f32, height: f32, segments: u32)
//! torus(radius: f32, thickness: f32, segments: u32, sides: u32) // ring radius and tube radius
//! capsule(radius: f32, height: f32, segments: u32, rings: u32) // height = total height
//! polygon(points: &[Vec3])                            // a single face
//! prism(outline: &[Vec2], holes: &[Vec<Vec2>], height: f32) // outline in the XZ plane (Vec2 y = Z), thickened along Y
//! lathe(profile: &[Vec2], segments: u32, degrees: f32, closed: bool)
//!     // x = radius, y = height, revolved around Y; closed = the profile is a closed loop
//! sweep(profile: &[Vec2], path: &[Vec3], options: &Sweep)
//!     // Sweep { closed_profile: true, closed_path: false, caps: true, scale: vec![], twist: 0.0 }
//!     // scale is spread evenly along the path, empty = 1; twist is the total in degrees
//! loft(sections: &[Vec<Vec3>], options: &Loft)
//!     // Loft { closed_sections: true, closed: false, caps: true, segments: 1 } ; segments > 1 = smooth curve
//! from_polygons(points: &[Vec3], faces: &[Vec<u32>])  // raw data
//! from_mesh(data: &MeshData) -> EditMesh              // no Result; coincident points are merged
//! ```
//!
//! # Curves (free functions, `Result<Vec<Vec3>>`)
//! ```text
//! bezier(points: &[Vec3], segments: u32)              // 4, 7, 10, .. points; each cubic segment is divided into `segments`
//! catmull_rom(points: &[Vec3], closed: bool, segments: u32) // passes through all points
//! resample(points: &[Vec3], closed: bool, count: u32) // evenly spaced
//! ```
//!
//! # Selecting
//! ```text
//! Query { normal: Option<Vec3>, angle: f32 (default 30), min: Option<Vec3>, max: Option<Vec3>, tag: Option<String>,
//!         indices: Option<Vec<u32>>, sharper: Option<f32>, boundary: Option<bool>, invert: bool }  // + Default
//!     // every condition must hold. The center of a face/edge, or the point itself, is tested against min..max.
//!     // sharper: only edges (and points/faces touching them) with a fold angle above this value
//!     // tag on edges: edges of tagged faces, or whose ends are both tagged points
//! .faces(&Query) -> Result<Vec<u32>>   .points(&Query) -> Result<Vec<u32>>   .edges(&Query) -> Result<Vec<[u32; 2]>>
//! .tag_faces(name: &str, faces: &[u32]) -> Result<()>  .tag_points(name: &str, points: &[u32]) -> Result<()>  .untag(name: &str)
//! .edge_loop(edge: [u32; 2]) -> Result<Vec<[u32; 2]>>  .edge_ring(edge: [u32; 2]) -> Result<Vec<[u32; 2]>>
//! .face_points(faces: &[u32]) -> Result<Vec<u32>>      .face_edges(faces: &[u32]) -> Result<Vec<[u32; 2]>> // outer edges of the selection
//! .grow(faces: &[u32]) -> Result<Vec<u32>>             .islands() -> Vec<Vec<u32>>   .boundary_loops() -> Vec<Vec<u32>>
//! ```
//!
//! # Reading
//! ```text
//! .face_count() -> usize  .point_count() -> usize  .triangle_count() -> usize
//! .point(i: u32) -> Result<Vec3>  .face(i: u32) -> Result<FaceInfo>  // FaceInfo { points, center, normal, area }
//! .bounds() -> (Vec3, Vec3)  .area() -> f32  .volume() -> f32  .is_closed() -> bool  .euler() -> i64
//! .build() -> MeshData
//! ```
//!
//! # Changing faces (`Result<Vec<u32>>` = the resulting faces one usually continues with)
//! ```text
//! .extrude(faces: &[u32], amount: f32)                // one region, along the normal; result = the end faces
//! .extrude_by(faces: &[u32], offset: Vec3)            // one region, any direction
//! .extrude_faces(faces: &[u32], amount: f32)          // each face on its own
//! .extrude_along(faces: &[u32], path: &[Vec3], scale: f32, twist: f32) // path relative to the center of the selection; scale and twist at the end
//! .spin(faces: &[u32], center: Vec3, axis: Vec3, degrees: f32, segments: u32) // pull in a rotation
//! .inset(faces: &[u32], amount: f32, depth: f32)      // one region; depth = shift along the normal; result = the inner faces
//! .inset_faces(faces: &[u32], amount: f32, depth: f32)
//! .bevel(edges: &[[u32; 2]], width: f32, segments: u32)         // result = the beveled faces
//! .bevel_points(points: &[u32], width: f32, segments: u32)
//! .loop_cut(edge: [u32; 2], cuts: u32, slide: f32) -> Result<Vec<[u32; 2]>> // slide -1..1; result = the new edges
//! .bridge(a: u32, b: u32, segments: u32)              // remove two faces and connect the holes
//! .bridge_loops(a: &[u32], b: &[u32], segments: u32)  // two loops from boundary_loops()
//! .fill_holes(max_sides: u32)                         // 0 = all holes
//! .solidify(thickness: f32)                           // positive = thickens inward
//! .subdivide(faces: Option<&[u32]>, levels: u32)      // shape unchanged
//! .slice(point: Vec3, normal: Vec3, keep: Keep, fill: bool) // Keep::{Both, Above, Below}; result = the cap faces
//! .triangulate(faces: Option<&[u32]>)                 .quads(angle: f32) // join pairs of nearly coplanar triangles
//! .poke(faces: &[u32], depth: f32)                    // new point in the middle of the face
//! ```
//!
//! # The whole mesh (`Result<()>`)
//! ```text
//! .smooth_subdivide(levels: u32)                      // Catmull-Clark, respects creases
//! .crease(edges: &[[u32; 2]], amount: f32)            // 0 smooth .. 10 fully sharp
//! .boolean(other: &EditMesh, op: Boolean)             // Boolean::{Union, Difference, Intersect}
//! .mirror(point: Vec3, normal: Vec3, weld: f32)       // add a mirrored copy; points within weld of the plane are merged
//! .array(count: u32, offset: Vec3)                    .array_radial(count: u32, center: Vec3, axis: Vec3, degrees: f32)
//! .join(other: &EditMesh, transform: Affine3A)        .separate(faces: &[u32]) -> Result<EditMesh> // taken out of this mesh
//! .delete_faces(faces: &[u32])                        .weld(points: Option<&[u32]>, distance: f32)
//! .decimate(ratio: f32)                               // 0..1, fraction of triangles to keep
//! .remesh(voxel: f32)                                 // rebuild an even surface; UVs and colors are lost
//! .flip(faces: Option<&[u32]>)                        .orient() // all faces point outward
//! .shade(degrees: f32)                                // edges folded above this angle look sharp; 0 = flat, 180 = smooth
//! .sharp(edges: &[[u32; 2]], on: bool)                // force sharp edges
//! ```
//!
//! # Moving points (`Result<()>`)
//! ```text
//! .transform(points: Option<&[u32]>, transform: Affine3A)
//! .set_point(point: u32, position: Vec3)
//! .move_soft(points: &[u32], offset: Vec3, radius: f32, falloff: Falloff) // proportional editing
//! .smooth(points: Option<&[u32]>, iterations: u32, strength: f32, keep_volume: bool) // keep_volume = Taubin
//! .displace(points: Option<&[u32]>, amount: f32, scale: f32, octaves: u32, seed: u32) // noise along the normal; scale = size of the lumps
//! .bend(axis: Axis, toward: Axis, degrees: f32)       // the long axis is bent toward `toward`
//! .twist(axis: Axis, degrees: f32)                    .taper(axis: Axis, scale: f32) // section scale at the positive end
//! .sculpt(brush: Brush, center: Vec3, radius: f32, strength: f32, direction: Vec3, falloff: Falloff)
//!     // Brush::{Inflate, Grab, Smooth, Pinch, Flatten}; Inflate: strength = distance (negative = dent);
//!     // Grab: shift by direction * strength; others: strength 0..1, direction is ignored
//! Axis::{X, Y, Z}   Falloff::{Smooth, Sphere, Linear, Sharp, Constant}
//! // Axis, Falloff, Brush, Boolean, Keep all have from_name(&str) -> Result<Self>
//! ```
//!
//! # UV, color, bones (`Result<()>`)
//! ```text
//! .uv_planar(faces: Option<&[u32]>, normal: Vec3, scale: f32)  // scale = studs per texture repeat
//! .uv_box(faces: Option<&[u32]>, scale: f32)
//! .uv_cylinder(faces: Option<&[u32]>, axis: Axis)     .uv_ball(faces: Option<&[u32]>, axis: Axis) // 0..1 around the center
//! .uv_unwrap(angle: f32, margin: f32)                 // islands by fold angle, projected flat, laid out in 0..1
//! .uv_transform(faces: Option<&[u32]>, scale: Vec2, degrees: f32, offset: Vec2)
//! .paint_faces(faces: Option<&[u32]>, color: Color3, alpha: f32)
//! .paint_points(points: Option<&[u32]>, color: Color3, strength: f32) // blends with the old color
//! .set_weight(points: &[u32], joint: u16, weight: f32) // 0..1; other bones at that point are adjusted so the sum is 1
//! .weights_by_distance(points: Option<&[u32]>, bones: &[(Vec3, Vec3)], sharpness: f32)
//!     // bones[i] = start and end of bone i, in the order of the Joints attribute; default sharpness 4
//! .clear_weights()                                    // no Result
//! ```
//! Points without weights in a partly weighted mesh are bound to bone 0 by `build`.

/// Give an enum a `from_name` with a message that names all choices.
macro_rules! names {
    ($ty:ident, $label:literal, $($name:ident),+) => {
        impl $ty {
            pub fn from_name(name: &str) -> panggung_core::Result<Self> {
                match name {
                    $(stringify!($name) => Ok(Self::$name),)+
                    _ => Err(crate::unknown($label, name, &[$(stringify!($name)),+])),
                }
            }
        }
    };
}

mod bevel;
mod boolean;
mod build;
mod caster;
mod curve;
mod cut;
mod deform;
mod extrude;
mod mend;
mod mesh;
mod primitive;
mod remesh;
mod select;
mod simplify;
mod subdivide;
mod tri;
mod uv;

#[cfg(test)]
mod tests;

pub use boolean::Boolean;
pub use curve::{Loft, Sweep, bezier, catmull_rom, resample};
pub use cut::Keep;
pub use deform::{Brush, Falloff};
pub use mesh::{EditMesh, FaceInfo, MAX_POINTS};
pub use primitive::{shape, shape_names};
pub use select::Query;

use panggung_core::Error;

pub(crate) fn unknown(label: &str, name: &str, all: &[&str]) -> Error {
    Error::new(format!(
        "Unknown {label} \"{name}\". Choices: {}",
        all.join(", ")
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}
names!(Axis, "axis", X, Y, Z);

impl Axis {
    /// The index of this axis and of the two others in right-handed order (second x third = this
    /// axis).
    pub(crate) fn frame(self) -> (usize, usize, usize) {
        match self {
            Self::X => (0, 1, 2),
            Self::Y => (1, 2, 0),
            Self::Z => (2, 0, 1),
        }
    }
}
