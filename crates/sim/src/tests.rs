use crate::Simulator;
use panggung_core::glam::{Affine3A, Quat, Vec2, Vec3, Vec4};
use panggung_core::*;
use std::sync::Arc;

struct World {
    dom: Dom,
    assets: Assets,
    sim: Simulator,
    ws: Id,
}

fn at(x: f32, y: f32, z: f32) -> Affine3A {
    Affine3A::from_translation(Vec3::new(x, y, z))
}

fn pick(name: &str) -> Value {
    Value::Enum(EnumItem {
        ty: String::new(),
        name: name.into(),
        value: 0,
    })
}

impl World {
    fn new() -> Self {
        let mut dom = Dom::default();
        let ws = dom.service("Workspace");
        Self {
            dom,
            assets: Assets::default(),
            sim: Simulator::new(),
            ws,
        }
    }
    fn add(&mut self, class: &str, parent: Id, props: &[(&str, Value)]) -> Id {
        let id = self.dom.create(class);
        for (k, v) in props {
            self.dom.set(id, k, v.clone());
        }
        self.dom.set_parent(id, Some(parent)).unwrap();
        id
    }
    fn part(&mut self, place: Affine3A, size: Vec3, anchored: bool) -> Id {
        let props = [
            ("CFrame", Value::CFrame(place)),
            ("Size", Value::Vector3(size)),
            ("Anchored", Value::Bool(anchored)),
        ];
        self.add("Part", self.ws, &props)
    }
    fn run(&mut self, frames: usize, dt: f64) {
        for i in 0..frames {
            self.sim
                .step(&mut self.dom, &self.assets, i as f64 * dt, dt);
        }
    }
    fn place(&self, id: Id) -> Vec3 {
        self.dom.cframe(id, "CFrame").translation.into()
    }
    fn link(&mut self, class: &str, a: Id, b: Id, c0: Affine3A) -> Id {
        let props = [
            ("Part0", Value::Ref(Some(a))),
            ("Part1", Value::Ref(Some(b))),
            ("C0", Value::CFrame(c0)),
        ];
        self.add(class, a, &props)
    }
}

const F: f64 = 1.0 / 60.0;

#[test]
fn motor_chain_cycle_and_moved_member() {
    let mut w = World::new();
    let a = w.part(at(1.0, 5.0, 0.0), Vec3::ONE, true);
    let b = w.part(at(0.0, 0.0, 0.0), Vec3::ONE, false);
    let c = w.part(at(0.0, 0.0, 0.0), Vec3::ONE, false);
    let m = w.link("Motor6D", a, b, at(0.0, 1.0, 0.0));
    w.link("Weld", b, c, at(2.0, 0.0, 0.0));
    // A cycle must not spin forever.
    w.link("Weld", c, a, at(9.0, 9.0, 9.0));
    let quarter = Affine3A::from_rotation_y(std::f32::consts::FRAC_PI_2);
    w.dom.set(m, "Transform", Value::CFrame(quarter));
    w.run(1, F);
    let b_at = w.place(b);
    let c_at = w.place(c);
    assert!(b_at.distance(Vec3::new(1.0, 6.0, 0.0)) < 1e-4, "{b_at}");
    // `c` attaches directly to the anchor through the shortest connection.
    assert!(
        c_at.distance(Vec3::new(1.0, 5.0, 0.0) - Vec3::splat(9.0)) < 1e-4,
        "{c_at}"
    );
    // Moving a member moves the whole assembly.
    w.dom.set(
        b,
        "CFrame",
        Value::CFrame(w.dom.cframe(b, "CFrame") * at(0.0, 3.0, 0.0)),
    );
    w.run(1, F);
    assert!(
        w.place(a).distance(Vec3::new(1.0, 8.0, 0.0)) < 1e-4,
        "{}",
        w.place(a)
    );
}

#[test]
fn weld_constraint_keeps_first_distance() {
    let mut w = World::new();
    let a = w.part(at(0.0, 0.0, 0.0), Vec3::ONE, true);
    let b = w.part(at(3.0, 1.0, 0.0), Vec3::ONE, false);
    w.link("WeldConstraint", a, b, Affine3A::IDENTITY);
    w.run(1, F);
    let turn = Affine3A::from_rotation_y(std::f32::consts::PI);
    w.dom.set(a, "CFrame", Value::CFrame(turn));
    w.run(1, F);
    assert!(w.place(b).distance(Vec3::new(-3.0, 1.0, 0.0)) < 1e-4);
}

#[test]
fn clip_moves_motor_then_returns() {
    let mut w = World::new();
    let model = w.add("Model", w.ws, &[]);
    let root = w.part(at(0.0, 5.0, 0.0), Vec3::ONE, true);
    let arm = w.part(at(0.0, 0.0, 0.0), Vec3::ONE, false);
    w.dom.get_mut(arm).unwrap().name = "Arm".into();
    for p in [root, arm] {
        w.dom.set_parent(p, Some(model)).unwrap();
    }
    let m = w.link("Motor6D", root, arm, Affine3A::IDENTITY);
    let humanoid = w.add("Humanoid", model, &[]);
    let animator = w.add("Animator", humanoid, &[]);
    let clip = Clip {
        duration: 1.0,
        tracks: vec![ClipTrack {
            target: "Arm".into(),
            channel: Channel::Translation,
            times: vec![0.0, 1.0],
            values: vec![Vec4::ZERO, Vec4::new(4.0, 0.0, 0.0, 0.0)],
            step: false,
        }],
    };
    w.assets.clips.insert("clip:a:1".into(), Arc::new(clip));
    let props = [
        ("AnimationId", Value::String("clip:a:1".into())),
        ("IsPlaying", Value::Bool(true)),
        ("WeightCurrent", Value::Number(1.0)),
        ("TimePosition", Value::Number(1.25)),
        ("Looped", Value::Bool(true)),
    ];
    let track = w.add("AnimationTrack", animator, &props);
    w.run(1, F);
    assert!(
        w.place(arm).distance(Vec3::new(1.0, 5.0, 0.0)) < 1e-4,
        "{}",
        w.place(arm)
    );
    w.dom.set(track, "IsPlaying", Value::Bool(false));
    w.run(1, F);
    assert!(w.place(arm).distance(Vec3::new(0.0, 5.0, 0.0)) < 1e-4);
    assert_eq!(w.dom.cframe(m, "Transform"), Affine3A::IDENTITY);
    assert!(w.sim.warnings().is_empty());
}

#[test]
fn absolute_clip_and_ik_on_bones() {
    let mut w = World::new();
    let part = w.part(at(0.0, 10.0, 0.0), Vec3::ONE, true);
    let mut parent = part;
    let mut bones = vec![];
    for (n, y) in [("a", 0.0), ("b", -1.0), ("c", -1.0)] {
        parent = w.add(
            "Bone",
            parent,
            &[("CFrame", Value::CFrame(at(0.0, y, 0.0)))],
        );
        w.dom.get_mut(parent).unwrap().name = n.into();
        bones.push(parent);
    }
    let goal = w.add(
        "Attachment",
        part,
        &[("CFrame", Value::CFrame(at(1.0, -1.0, 0.0)))],
    );
    let ik = w.add(
        "IKControl",
        part,
        &[
            ("ChainRoot", Value::Ref(Some(bones[0]))),
            ("EndEffector", Value::Ref(Some(bones[2]))),
            ("Target", Value::Ref(Some(goal))),
            ("Type", pick("Position")),
        ],
    );
    w.run(2, F);
    let end = crate::space::world(&w.dom, bones[2]).unwrap();
    assert!(
        Vec3::from(end.translation).distance(Vec3::new(1.0, 9.0, 0.0)) < 1e-2,
        "{end}"
    );
    w.dom.set(ik, "Enabled", Value::Bool(false));
    let clip = Clip {
        duration: 0.0,
        tracks: vec![ClipTrack {
            target: "b".into(),
            channel: Channel::Translation,
            times: vec![0.0],
            values: vec![Vec4::new(0.0, -3.0, 0.0, 0.0)],
            step: false,
        }],
    };
    w.assets.clips.insert("glb:x#jalan".into(), Arc::new(clip));
    let control = w.add("AnimationController", part, &[]);
    let animator = w.add("Animator", control, &[]);
    let props = [
        ("AnimationId", Value::String("glb:x#jalan".into())),
        ("IsPlaying", Value::Bool(true)),
    ];
    w.add("AnimationTrack", animator, &props);
    w.run(1, F);
    let end = crate::space::world(&w.dom, bones[2]).unwrap();
    assert!(
        Vec3::from(end.translation).distance(Vec3::new(0.0, 6.0, 0.0)) < 1e-3,
        "{end}"
    );
}

#[test]
fn free_fall_matches_gravity_at_any_fps() {
    let mut heights = vec![];
    for fps in [30, 50, 240] {
        let mut w = World::new();
        let p = w.part(at(0.0, 100.0, 0.0), Vec3::ONE, false);
        w.run(fps / 2, 1.0 / fps as f64);
        heights.push(w.place(p).y);
    }
    assert!(
        (heights[0] - (100.0 - 0.5 * 196.2 * 0.25)).abs() < 0.3,
        "{heights:?}"
    );
    assert!(
        (heights[0] - heights[1]).abs() < 0.02 && (heights[0] - heights[2]).abs() < 0.02,
        "{heights:?}"
    );
}

#[test]
fn stack_rests_and_wakes() {
    let mut w = World::new();
    let floor = w.part(at(0.0, -0.5, 0.0), Vec3::new(50.0, 1.0, 50.0), true);
    let boxes: Vec<Id> = (0..10)
        .map(|i| w.part(at(0.0, 1.0 + i as f32 * 2.0, 0.0), Vec3::splat(2.0), false))
        .collect();
    w.run(300, F);
    for (i, b) in boxes.iter().enumerate() {
        let p = w.place(*b);
        assert!(
            p.distance(Vec3::new(0.0, 1.0 + i as f32 * 2.0, 0.0)) < 0.1,
            "{i} {p}"
        );
    }
    let still = w.place(boxes[9]);
    w.run(30, F);
    assert_eq!(w.place(boxes[9]), still);
    w.dom.destroy(floor);
    w.run(30, F);
    assert!(w.place(boxes[9]).y < still.y - 5.0);
}

#[test]
fn ball_bounces_and_box_slides_by_friction() {
    let mut w = World::new();
    w.part(at(0.0, -0.5, 0.0), Vec3::new(500.0, 1.0, 50.0), true);
    let ball = w.part(at(0.0, 11.0, 0.0), Vec3::splat(2.0), false);
    w.dom.set(ball, "Shape", pick("Ball"));
    let slider = w.part(at(20.0, 1.0, 0.0), Vec3::splat(2.0), false);
    w.dom.set(
        slider,
        "AssemblyLinearVelocity",
        Value::Vector3(Vec3::X * 30.0),
    );
    let (mut low, mut high) = (false, 0.0f32);
    for _ in 0..60 {
        w.run(1, F);
        let y = w.place(ball).y;
        assert!(y > 0.95, "{y}");
        low |= y < 1.5;
        if low {
            high = high.max(y);
        }
    }
    // Elasticity 0.5: the bounce height is about a quarter of 10 studs.
    assert!((high - 3.5).abs() < 0.4, "{high}");
    w.run(60, F);
    // v^2 / (2 * 0,3 * g)
    let slid = w.place(slider).x - 20.0;
    assert!((slid - 900.0 / (0.6 * 196.2)).abs() < 0.8, "{slid}");
}

#[test]
fn fast_part_does_not_tunnel_and_welded_parts_fall_together() {
    let mut w = World::new();
    w.part(at(0.0, 0.0, 0.0), Vec3::new(50.0, 0.2, 50.0), true);
    let bullet = w.part(at(0.0, 50.0, 0.0), Vec3::ONE, false);
    w.dom.set(
        bullet,
        "AssemblyLinearVelocity",
        Value::Vector3(Vec3::Y * -3000.0),
    );
    let a = w.part(at(10.0, 5.0, 0.0), Vec3::ONE, false);
    let b = w.part(at(12.0, 5.0, 0.0), Vec3::ONE, false);
    w.link("WeldConstraint", a, b, Affine3A::IDENTITY);
    w.run(20, F);
    assert!(w.place(bullet).y > 0.0, "{}", w.place(bullet));
    w.run(120, F);
    let (pa, pb) = (w.place(a), w.place(b));
    assert!(
        (pa.distance(pb) - 2.0).abs() < 1e-3 && (pa.y - 0.6).abs() < 0.05,
        "{pa} {pb}"
    );
}

#[test]
fn scripted_part_is_not_pulled_by_gravity() {
    let mut w = World::new();
    let p = w.part(at(0.0, 50.0, 0.0), Vec3::ONE, false);
    for i in 0..60 {
        w.dom
            .set(p, "CFrame", Value::CFrame(at(i as f32, 50.0, 0.0)));
        w.run(1, F);
    }
    assert_eq!(w.place(p), Vec3::new(59.0, 50.0, 0.0));
}

#[test]
fn extract_draws_lights_highlight_and_warns_once() {
    let mut w = World::new();
    let p = w.part(at(1.0, 2.0, 3.0), Vec3::new(2.0, 4.0, 6.0), true);
    w.dom.set(p, "Material", pick("Neon"));
    w.dom
        .set(p, "Color", Value::Color3(Color3::new(1.0, 0.0, 0.0)));
    w.add("Highlight", p, &[("FillTransparency", Value::Number(1.0))]);
    w.add(
        "SpotLight",
        p,
        &[("Angle", Value::Number(120.0)), ("Face", pick("Top"))],
    );
    w.add("UnionOperation", w.ws, &[]);
    w.add("UnionOperation", w.ws, &[]);
    let hidden = w.dom.service("ReplicatedStorage");
    w.add("Part", hidden, &[]);
    w.run(1, F);
    for _ in 0..2 {
        let s = w.sim.extract(&w.dom, &mut w.assets);
        assert_eq!(s.draws.len(), 1);
        let d = &s.draws[0];
        assert_eq!(&*d.mesh, "shape:Block");
        assert_eq!(
            d.transform.transform_point3(Vec3::splat(0.5)),
            Vec3::new(2.0, 4.0, 6.0)
        );
        assert!(d.material.emissive.x > 1.5 && d.material.emissive.y == 0.0);
        assert!(d.outline == Vec4::ONE && d.fill.w == 0.0);
        let l = s.lights[0];
        assert!((l.cone - 0.5).abs() < 1e-5 && l.direction.distance(Vec3::Y) < 1e-5);
        assert_eq!(l.position, Vec3::new(1.0, 4.0, 3.0));
    }
    assert_eq!(w.sim.warnings().len(), 1);
    assert!(w.sim.warnings().is_empty());
}

#[test]
fn stretched_bone_plays_file_clip_exactly() {
    let mut w = World::new();
    let part = w.part(at(0.0, 0.0, 0.0), Vec3::ONE, true);
    let rest = Affine3A::from_scale(Vec3::new(2.0, 1.0, 1.0));
    let bone = w.add("Bone", part, &[("CFrame", Value::CFrame(rest))]);
    w.dom.get_mut(bone).unwrap().name = "b".into();
    let turn = Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
    let clip = Clip {
        duration: 0.0,
        tracks: vec![ClipTrack {
            target: "b".into(),
            channel: Channel::Rotation,
            times: vec![0.0],
            values: vec![turn.into()],
            step: false,
        }],
    };
    w.assets.clips.insert("glb:x#spin".into(), Arc::new(clip));
    let animator = w.add("Animator", part, &[]);
    let props = [
        ("AnimationId", Value::String("glb:x#spin".into())),
        ("IsPlaying", Value::Bool(true)),
    ];
    let track = w.add("AnimationTrack", animator, &props);
    w.run(1, F);
    let want = Affine3A::from_quat(turn) * rest;
    let got = crate::space::world(&w.dom, bone).unwrap();
    assert!(got.abs_diff_eq(want, 1e-5), "{got}");
    // Half weight = halfway from the rest pose, not from no scale.
    w.dom.set(track, "WeightCurrent", Value::Number(0.5));
    w.run(1, F);
    let want = Affine3A::from_quat(Quat::IDENTITY.slerp(turn, 0.5)) * rest;
    let got = crate::space::world(&w.dom, bone).unwrap();
    assert!(got.abs_diff_eq(want, 1e-5), "{got}");
}

#[test]
fn ik_reaches_with_offset_inside_scaled_armature() {
    let mut w = World::new();
    let part = w.part(at(0.0, 0.0, 0.0), Vec3::ONE, true);
    let small = Affine3A::from_scale(Vec3::splat(0.01));
    let armature = w.add("Bone", part, &[("CFrame", Value::CFrame(small))]);
    let mut parent = armature;
    let mut bones = vec![];
    for y in [0.0, 100.0, 100.0] {
        parent = w.add(
            "Bone",
            parent,
            &[("CFrame", Value::CFrame(at(0.0, y, 0.0)))],
        );
        bones.push(parent);
    }
    let tip = w.add(
        "Attachment",
        bones[2],
        &[("CFrame", Value::CFrame(at(0.0, 10.0, 0.0)))],
    );
    let goal =
        Affine3A::from_rotation_translation(Quat::from_rotation_z(-1.0), Vec3::new(1.2, 0.8, 0.0));
    let goal = w.add("Attachment", part, &[("CFrame", Value::CFrame(goal))]);
    w.add(
        "IKControl",
        part,
        &[
            ("ChainRoot", Value::Ref(Some(bones[0]))),
            ("EndEffector", Value::Ref(Some(tip))),
            ("Target", Value::Ref(Some(goal))),
        ],
    );
    w.run(1, F);
    let end = crate::space::world(&w.dom, tip).unwrap();
    assert!(
        Vec3::from(end.translation).distance(Vec3::new(1.2, 0.8, 0.0)) < 1e-2,
        "{end}"
    );
}

#[test]
fn stickers_on_meshes_use_their_properties() {
    let mut w = World::new();
    let corner = |x: f32, z: f32| Vertex {
        position: Vec3::new(x, 0.0, z),
        normal: Vec3::Y,
        uv: Vec2::new(x, z),
        color: Vec4::ONE,
        ..Vertex::default()
    };
    let mesh = MeshData {
        vertices: vec![corner(0.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0)],
        indices: vec![0, 1, 2],
        min: Vec3::ZERO,
        max: Vec3::new(1.0, 0.0, 1.0),
    };
    w.assets.meshes.insert("m".into(), Arc::new(mesh));
    let image = ImageData {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: true,
    };
    w.assets.images.insert("a.png".into(), Arc::new(image));
    let sea = w.part(at(0.0, 0.0, 0.0), Vec3::new(8.0, 0.0, 4.0), true);
    w.dom.get_mut(sea).unwrap().class = "MeshPart".into();
    w.dom.set(sea, "MeshId", Value::String("m".into()));
    w.dom.set(sea, "Unlit", Value::Bool(true));
    let map = ("Texture", Value::String("a.png".into()));
    let top = [map.clone(), ("ZIndex", Value::Number(3.0))];
    w.add("Decal", sea, &top);
    let tile = [
        map.clone(),
        ("StudsPerTileU", Value::Number(2.0)),
        ("StudsPerTileV", Value::Number(1.0)),
        ("OffsetStudsV", Value::Number(0.5)),
    ];
    w.add("Texture", sea, &tile);
    let draws = w.sim.extract(&w.dom, &mut w.assets).draws;
    assert_eq!(draws.len(), 3);
    assert!(!draws[0].material.layer && draws[1].material.layer && draws[2].material.layer);
    assert!(draws.iter().all(|d| d.material.unlit && !d.material.clamp));
    // Texture (ZIndex 1) first: 8 studs / 2 and 4 studs / 1.
    let uv = |n: usize, p| draws[n].material.uv.transform_point2(p);
    assert!(uv(1, Vec2::ONE).abs_diff_eq(Vec2::new(4.0, 3.5), 1e-4));
    assert_eq!(uv(2, Vec2::ONE), Vec2::ONE);

    // On a Part, a changing size does not add new meshes.
    let ball = w.part(at(0.0, 0.0, 0.0), Vec3::ONE, true);
    w.dom.set(ball, "Shape", pick("Ball"));
    w.add("Texture", ball, std::slice::from_ref(&map));
    let label = w.part(at(0.0, 0.0, 0.0), Vec3::ONE, true);
    w.add("Decal", label, &[map]);
    w.sim.extract(&w.dom, &mut w.assets);
    let count = w.assets.meshes.len();
    for i in 0..5 {
        let size = Vec3::splat(2.0 + i as f32);
        w.dom.set(ball, "Size", Value::Vector3(size));
        let draws = w.sim.extract(&w.dom, &mut w.assets).draws;
        assert!(draws.last().unwrap().material.clamp);
    }
    assert_eq!(w.assets.meshes.len(), count);
}

/// Motion blur samples are denser than physics steps, so some calls do not step.
#[test]
fn changes_between_physics_steps_are_not_lost() {
    let mut w = World::new();
    let floor = w.part(at(0.0, 0.0, 0.0), Vec3::new(20.0, 1.0, 20.0), true);
    let cube = w.part(at(0.0, 1.0, 0.0), Vec3::ONE, false);
    w.run(120, F);
    w.run(1, 1.0 / 960.0);
    w.dom.destroy(floor);
    w.run(1, 1.0 / 960.0);
    w.run(60, F);
    assert!(w.place(cube).y < -20.0, "{}", w.place(cube));
}

#[test]
fn moving_platform_speed_ignores_sample_rate() {
    for dt in [1.0 / 60.0, 1.0 / 480.0, 1.0 / 960.0] {
        let mut w = World::new();
        let lift = w.part(at(0.0, 0.0, 0.0), Vec3::new(20.0, 1.0, 20.0), true);
        let cube = w.part(at(0.0, 1.0, 0.0), Vec3::ONE, false);
        let mut fastest = 0.0f32;
        for i in 1..=(1.0 / dt) as u32 {
            let y = i as f32 * dt as f32 * 10.0;
            w.dom.set(lift, "CFrame", Value::CFrame(at(0.0, y, 0.0)));
            w.run(1, dt);
            fastest = fastest.max(w.dom.vec3(cube, "AssemblyLinearVelocity", Vec3::ZERO).y);
        }
        // The first bounce may reach 1.5 times the speed of the floor.
        assert!(fastest < 16.0, "{dt}: {fastest}");
        assert!(
            (w.place(cube).y - 11.0).abs() < 0.3,
            "{dt}: {}",
            w.place(cube)
        );
    }
}

#[test]
fn frozen_part_is_not_a_conveyor() {
    let mut w = World::new();
    let slab = w.part(at(0.0, 40.0, 0.0), Vec3::new(8.0, 1.0, 8.0), false);
    let speed = Value::Vector3(Vec3::new(20.0, 0.0, 0.0));
    w.dom.set(slab, "AssemblyLinearVelocity", speed.clone());
    w.run(15, F);
    w.dom.set(slab, "Anchored", Value::Bool(true));
    let top = w.place(slab) + Vec3::Y * 1.01;
    let cube = w.part(Affine3A::from_translation(top), Vec3::ONE, false);
    w.run(60, F);
    assert!(w.place(cube).distance(top) < 0.05, "{}", w.place(cube));
    // What a script sets after anchoring is still a conveyor belt.
    w.dom.set(slab, "AssemblyLinearVelocity", speed);
    w.run(10, F);
    assert!(w.place(cube).x > top.x + 0.5);
}

#[test]
fn skin_matrices_follow_bones() {
    let mut w = World::new();
    let p = w.part(at(0.0, 5.0, 0.0), Vec3::ONE, true);
    w.dom.get_mut(p).unwrap().class = "MeshPart".into();
    let v = Vertex {
        weights: Vec4::X,
        ..Vertex::default()
    };
    let mesh = MeshData {
        vertices: vec![v; 3],
        indices: vec![0, 1, 2],
        min: Vec3::ZERO,
        max: Vec3::ONE,
    };
    w.assets.meshes.insert("m".into(), Arc::new(mesh));
    w.dom.set(p, "MeshId", Value::String("m".into()));
    let bone = w.add("Bone", p, &[("CFrame", Value::CFrame(at(0.0, 2.0, 0.0)))]);
    w.dom.get_mut(bone).unwrap().name = "bone".into();
    let item = w.dom.get_mut(bone).unwrap();
    item.attributes
        .insert("InverseBind".into(), Value::CFrame(at(0.0, -2.0, 0.0)));
    let turn = Affine3A::from_quat(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2));
    w.dom.set(bone, "Transform", Value::CFrame(turn));
    w.dom
        .get_mut(p)
        .unwrap()
        .attributes
        .insert("Joints".into(), Value::String("bone".into()));
    let s = w.sim.extract(&w.dom, &mut w.assets);
    let skin = s.draws[0].skin.as_ref().unwrap();
    let moved = skin[0].transform_point3(Vec3::new(0.0, 3.0, 0.0));
    assert!(moved.distance(Vec3::new(-1.0, 7.0, 0.0)) < 1e-4, "{moved}");

    // A bone added after the first frame is still used.
    let names = Value::String("bone\nnew".into());
    let item = w.dom.get_mut(p).unwrap();
    item.attributes.insert("Joints".into(), names);
    let skin = |w: &mut World| w.sim.extract(&w.dom, &mut w.assets).draws[0].skin.clone();
    let still = skin(&mut w).unwrap()[1];
    let late = w.add(
        "Bone",
        p,
        &[("Transform", Value::CFrame(at(0.0, 3.0, 0.0)))],
    );
    w.dom.get_mut(late).unwrap().name = "new".into();
    let lifted = skin(&mut w).unwrap()[1];
    assert!((lifted.w_axis.y - still.w_axis.y - 3.0).abs() < 1e-4);
}

#[test]
fn thousands_of_parts_are_quick() {
    let mut w = World::new();
    for i in 0..5000 {
        w.part(
            at((i % 70) as f32 * 5.0, 0.0, (i / 70) as f32 * 5.0),
            Vec3::ONE,
            true,
        );
    }
    let start = std::time::Instant::now();
    w.run(1, F);
    let count = w.sim.extract(&w.dom, &mut w.assets).draws.len();
    assert_eq!(count, 5000);
    assert!(start.elapsed().as_secs() < 3, "{:?}", start.elapsed());
}

#[test]
fn weld_constraint_locks_again_after_scaling() {
    let mut w = World::new();
    let a = w.part(at(0.0, 5.0, 0.0), Vec3::ONE, true);
    let b = w.part(at(2.0, 5.0, 0.0), Vec3::ONE, false);
    let weld = w.link("WeldConstraint", a, b, Affine3A::IDENTITY);
    w.run(2, F);
    // What Model:ScaleTo(2) in the script crate does.
    w.dom.set(b, "CFrame", Value::CFrame(at(4.0, 5.0, 0.0)));
    w.dom.set(weld, "_Lock", Value::Number(1.0));
    w.run(3, F);
    assert_eq!(w.place(b), Vec3::new(4.0, 5.0, 0.0));
    assert_eq!(w.place(a), Vec3::new(0.0, 5.0, 0.0));
}
