//! Small readers on top of `Dom`: class kinds, world positions, and walking Workspace.

use panggung_core::glam::{Affine3A, Mat3, Quat, Vec3};
use panggung_core::{Dom, Id, Value};
use std::collections::{HashMap, HashSet};

pub type Places = HashMap<Id, Affine3A>;

/// Each message is delivered only once during the life of a `Simulator`.
#[derive(Default)]
pub struct Warnings {
    seen: HashSet<String>,
    pub fresh: Vec<String>,
}

impl Warnings {
    pub fn once(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.seen.insert(message.clone()) {
            self.fresh.push(message);
        }
    }
}

pub fn is_part(class: &str) -> bool {
    matches!(
        class,
        "Part"
            | "MeshPart"
            | "WedgePart"
            | "CornerWedgePart"
            | "SpawnLocation"
            | "Seat"
            | "VehicleSeat"
            | "TrussPart"
            | "SkateboardPlatform"
            | "FlagStand"
    ) || is_solid_model(class)
}

/// CSG results: they take part in joints and physics, but their shape cannot be drawn yet.
pub fn is_solid_model(class: &str) -> bool {
    matches!(
        class,
        "UnionOperation" | "NegateOperation" | "IntersectOperation" | "PartOperation"
    )
}

pub fn at(m: &Affine3A) -> Vec3 {
    m.translation.into()
}

/// Pure rotation: scale and rounding errors are removed.
pub fn turn(m: &Affine3A) -> Quat {
    let m = Mat3::from(m.matrix3);
    let x = m.x_axis.normalize_or(Vec3::X);
    let y = (m.y_axis - x * x.dot(m.y_axis))
        .try_normalize()
        .unwrap_or_else(|| x.any_orthonormal_vector());
    let z = x.cross(y);
    Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize()
}

pub fn rigid(q: Quat, p: Vec3) -> Affine3A {
    Affine3A::from_rotation_translation(q, p)
}

/// A part's `CFrame` without scale; invalid numbers become the identity so they do not spread to
/// other parts.
pub fn part_place(dom: &Dom, id: Id) -> Affine3A {
    let c = dom.cframe(id, "CFrame");
    if c.is_finite() {
        rigid(turn(&c), at(&c))
    } else {
        Affine3A::IDENTITY
    }
}

/// The owning part and local position of a Part, Attachment, or Bone (including its animated
/// motion).
pub fn local(dom: &Dom, id: Id) -> Option<(Option<Id>, Affine3A)> {
    let mut place = Affine3A::IDENTITY;
    let mut at = Some(id);
    let mut known = false;
    while let Some(i) = at.and_then(|i| dom.try_get(i)) {
        match i.class.as_str() {
            "Attachment" => place = dom.cframe(at?, "CFrame") * place,
            "Bone" => place = dom.cframe(at?, "CFrame") * dom.cframe(at?, "Transform") * place,
            class if is_part(class) => return Some((at, place)),
            _ => return known.then_some((None, place)),
        }
        known = true;
        at = i.parent;
    }
    known.then_some((None, place))
}

/// The world position from `Dom` as it is.
pub fn world(dom: &Dom, id: Id) -> Option<Affine3A> {
    let (part, place) = local(dom, id)?;
    Some(part.map_or(Affine3A::IDENTITY, |p| part_place(dom, p)) * place)
}

pub fn face_normal(face: &str) -> Vec3 {
    match face {
        "Right" => Vec3::X,
        "Left" => Vec3::NEG_X,
        "Top" => Vec3::Y,
        "Bottom" => Vec3::NEG_Y,
        "Back" => Vec3::Z,
        _ => Vec3::NEG_Z,
    }
}

pub const PART_SIZE: Vec3 = Vec3::new(4.0, 1.2, 2.0);

pub fn size(dom: &Dom, id: Id) -> Vec3 {
    let s = dom.vec3(id, "Size", PART_SIZE);
    if s.is_finite() {
        s.max(Vec3::splat(0.001))
    } else {
        PART_SIZE
    }
}

/// The basic shape of a part. MeshPart and other classes are treated as boxes.
pub fn shape(dom: &Dom, id: Id) -> &'static str {
    match dom.try_get(id).map_or("", |i| i.class.as_str()) {
        "WedgePart" => "Wedge",
        "CornerWedgePart" => "CornerWedge",
        "Part" => match dom.enum_name(id, "Shape") {
            "Ball" => "Ball",
            "Cylinder" => "Cylinder",
            "Wedge" => "Wedge",
            "CornerWedge" => "CornerWedge",
            _ => "Block",
        },
        _ => "Block",
    }
}

/// The size really used: Roblox balls and cylinders are always round.
pub fn shape_size(shape: &str, size: Vec3) -> Vec3 {
    match shape {
        "Ball" => Vec3::splat(size.min_element()),
        "Cylinder" => Vec3::new(size.x, size.y.min(size.z), size.y.min(size.z)),
        _ => size,
    }
}

pub fn range(dom: &Dom, id: Id, name: &str, default: (f32, f32)) -> (f32, f32) {
    match dom.prop(id, name) {
        Some(Value::NumberRange(a, b)) => (*a, *b),
        Some(Value::Number(n)) => (*n as f32, *n as f32),
        _ => default,
    }
}

/// The Workspace contents `step` needs, grouped in a single walk.
#[derive(Default)]
pub struct Scan {
    pub parts: Vec<Id>,
    pub joints: Vec<Id>,
    pub accessories: Vec<Id>,
    pub tracks: Vec<Id>,
    pub ik: Vec<Id>,
    pub emitters: Vec<Id>,
    pub trails: Vec<Id>,
    pub beams: Vec<Id>,
}

pub fn workspace(dom: &Dom) -> Option<Id> {
    dom.child_of_class(dom.root(), "Workspace")
}

pub fn scan(dom: &Dom, warn: &mut Warnings) -> Scan {
    let mut s = Scan::default();
    let Some(ws) = workspace(dom) else { return s };
    for id in dom.descendants(ws) {
        match dom.get(id).class.as_str() {
            "Motor6D"
            | "Motor"
            | "Weld"
            | "ManualWeld"
            | "ManualGlue"
            | "Snap"
            | "Glue"
            | "WeldConstraint"
            | "RigidConstraint"
            | "AnimationConstraint" => s.joints.push(id),
            "Accessory" | "Hat" | "Accoutrement" => s.accessories.push(id),
            "AnimationTrack" => s.tracks.push(id),
            "IKControl" => s.ik.push(id),
            "ParticleEmitter" | "Fire" | "Smoke" | "Sparkles" => s.emitters.push(id),
            "Trail" => s.trails.push(id),
            "Beam" => s.beams.push(id),
            "HingeConstraint"
            | "BallSocketConstraint"
            | "SpringConstraint"
            | "RopeConstraint"
            | "RodConstraint"
            | "PrismaticConstraint"
            | "CylindricalConstraint"
            | "UniversalConstraint"
            | "TorsionSpringConstraint"
            | "PlaneConstraint"
            | "AlignPosition"
            | "AlignOrientation"
            | "LinearVelocity"
            | "AngularVelocity"
            | "VectorForce"
            | "LineForce"
            | "Torque"
            | "NoCollisionConstraint"
            | "BodyVelocity"
            | "BodyPosition"
            | "BodyGyro"
            | "BodyForce"
            | "BodyThrust"
            | "BodyAngularVelocity"
            | "RocketPropulsion"
            | "Rotate"
            | "RotateP"
            | "RotateV"
            | "VelocityMotor" => {
                if dom.bool(id, "Enabled", true) {
                    warn.once(format!(
                        "{} is not supported by the physics yet and has no effect ({}). Move parts with CFrame, TweenService, Motor6D, or AssemblyLinearVelocity",
                        dom.get(id).class,
                        dom.full_name(id)
                    ));
                }
            }
            class if is_part(class) => s.parts.push(id),
            _ => {}
        }
    }
    s
}
