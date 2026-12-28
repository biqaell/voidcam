use super::*;
use crate::{load, load_image};
use panggung_core::glam::{Mat4, Quat, Vec4};
use panggung_core::{Assets, Channel, Color3, Value};
use serde_json::{Value as Json, json};

/// A small GLB builder: data goes in as accessors, the rest is plain JSON.
struct Maker {
    json: Json,
    bin: Vec<u8>,
}

impl Maker {
    fn new() -> Self {
        Self {
            json: json!({
                "asset": {"version": "2.0"}, "scene": 0,
                "accessors": [], "bufferViews": [], "buffers": [{"byteLength": 0}]
            }),
            bin: vec![],
        }
    }
    fn list(&mut self, name: &str) -> &mut Vec<Json> {
        self.json[name].as_array_mut().unwrap()
    }
    fn view(&mut self, bytes: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let view = json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len()});
        self.bin.extend(bytes);
        self.list("bufferViews").push(view);
        self.list("bufferViews").len() - 1
    }
    fn floats(&mut self, ty: &str, v: &[f32]) -> usize {
        let width = match ty {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => 16,
        };
        let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
        let view = self.view(&bytes);
        let edge = |pick: fn(f32, f32) -> f32| -> Vec<f32> {
            let col = |c: usize| v.iter().skip(c).step_by(width).copied().reduce(pick);
            (0..width).filter_map(col).collect()
        };
        let (min, max) = (edge(f32::min), edge(f32::max));
        self.list("accessors")
            .push(json!({"bufferView": view, "componentType": 5126,
            "count": v.len() / width, "type": ty, "min": min, "max": max}));
        self.list("accessors").len() - 1
    }
    fn shorts(&mut self, ty: &str, width: usize, v: &[u16]) -> usize {
        let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
        let view = self.view(&bytes);
        self.list("accessors")
            .push(json!({"bufferView": view, "componentType": 5123,
            "count": v.len() / width, "type": ty}));
        self.list("accessors").len() - 1
    }
    /// A triangle facing +Z with vertices (0,0,0) (1,0,0) (0,2,0).
    fn triangle(&mut self) -> Json {
        let p = self.floats("VEC3", &[0., 0., 0., 1., 0., 0., 0., 2., 0.]);
        let n = self.floats("VEC3", &[0., 0., 1., 0., 0., 1., 0., 0., 1.]);
        let i = self.shorts("SCALAR", 1, &[0, 1, 2]);
        json!({"attributes": {"POSITION": p, "NORMAL": n}, "indices": i})
    }
    fn build(mut self) -> Vec<u8> {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        self.json["buffers"][0]["byteLength"] = json!(self.bin.len());
        let mut text = self.json.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut out = b"glTF".to_vec();
        out.extend(2u32.to_le_bytes());
        out.extend((28 + text.len() as u32 + self.bin.len() as u32).to_le_bytes());
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(text);
        out.extend((self.bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(self.bin);
        out
    }
}

pub fn triangle() -> Vec<u8> {
    let mut m = Maker::new();
    let prim = m.triangle();
    m.json["meshes"] = json!([{"primitives": [prim]}]);
    m.json["nodes"] = json!([{"name": "Triangle", "mesh": 0}]);
    m.json["scenes"] = json!([{"nodes": [0]}]);
    m.build()
}

struct Scene {
    dom: Dom,
    assets: Assets,
    top: Id,
    warnings: Vec<String>,
    _temp: Temp,
}

fn try_open(bytes: &[u8]) -> Result<Scene, panggung_core::Error> {
    let temp = Temp::new();
    let path = temp.write("uji.glb", bytes);
    let (mut dom, mut assets) = (Dom::default(), Assets::default());
    let loaded = load(&path, &mut dom, &mut assets)?;
    Ok(Scene {
        top: loaded.roots[0],
        warnings: loaded.warnings,
        dom,
        assets,
        _temp: temp,
    })
}

fn open(m: Maker) -> Scene {
    try_open(&m.build()).unwrap()
}

impl Scene {
    fn id(&self, name: &str) -> Id {
        named(&self.dom, self.top, name)
    }
    /// Vertex positions and normals in the world, computed like the `sim` crate does; the triangles
    /// are checked too.
    fn world(&self, name: &str) -> Vec<Vec3> {
        let id = self.id(name);
        let mesh = &self.assets.meshes[self.dom.text(id, "MeshId")];
        let place = self.dom.cframe(id, "CFrame");
        assert!((place.matrix3.determinant() - 1.0).abs() < 1e-4);
        let joints = self.dom.get(id).attributes.get("Joints");
        let points: Vec<(Vec3, Vec3)> = if let Some(Value::String(joints)) = joints {
            let bones: Vec<Affine3A> = joints.lines().map(|j| self.bone(id, j)).collect();
            let skin = |v: &panggung_core::Vertex| {
                let mut m = Mat4::ZERO;
                for (j, w) in v.joints.iter().zip(v.weights.to_array()) {
                    m += Mat4::from(bones[*j as usize]) * w;
                }
                assert!((v.weights.element_sum() - 1.0).abs() < 1e-4);
                (
                    m.transform_point3(v.position),
                    m.transform_vector3(v.normal),
                )
            };
            mesh.vertices.iter().map(skin).collect()
        } else {
            let size = self.dom.vec3(id, "Size", Vec3::ZERO);
            let span = mesh.max - mesh.min;
            let flat = span.cmplt(Vec3::splat(1e-6));
            let scale = Vec3::select(flat, Vec3::ONE, size / span);
            let center = (mesh.min + mesh.max) * 0.5;
            let put = |v: &panggung_core::Vertex| {
                (
                    place.transform_point3((v.position - center) * scale),
                    place.transform_vector3(v.normal / scale),
                )
            };
            mesh.vertices.iter().map(put).collect()
        };
        for t in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| points[i as usize]);
            let front = (b.0 - a.0).cross(c.0 - a.0);
            assert!(
                front.dot(a.1) > 0.0,
                "{name}: triangle winding opposes the normal"
            );
        }
        points.into_iter().map(|p| p.0).collect()
    }
    /// Ready-to-use bone matrices: world * InverseBind.
    fn bone(&self, part: Id, name: &str) -> Affine3A {
        let model = self.dom.get(part).parent.unwrap();
        let bones = self.dom.descendants(model).into_iter();
        let bone = bones
            .filter(|b| self.dom.get(*b).class == "Bone")
            .find(|b| self.dom.get(*b).name == name)
            .unwrap();
        let Some(Value::CFrame(bind)) = self.dom.get(bone).attributes.get("InverseBind") else {
            panic!("no InverseBind");
        };
        self.global(bone) * *bind
    }
    fn global(&self, bone: Id) -> Affine3A {
        let own = self.dom.cframe(bone, "CFrame");
        match self.dom.get(bone).parent {
            Some(p) if self.dom.get(bone).class == "Bone" => self.global(p) * own,
            _ => own,
        }
    }
}

fn check(got: &[Vec3], want: &[[f32; 3]]) {
    assert_eq!(got.len(), want.len());
    for (a, b) in got.iter().zip(want) {
        near(*a, Vec3::from(*b));
    }
}

#[test]
fn hierarchy_scale_and_mirror() {
    let mut m = Maker::new();
    let prim = m.triangle();
    m.json["meshes"] = json!([{"primitives": [prim]}]);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    m.json["nodes"] = json!([
        {"name": "ParentNode", "translation": [10, 0, 0], "scale": [2, 1, 1], "children": [1, 2, 3, 4]},
        {"name": "Straight", "mesh": 0, "scale": [1, 3, 1], "extras": {"hp": 5, "point": [1, 2, 3]}},
        {"name": "Mirrored", "mesh": 0, "scale": [-1, 1, 1]},
        {"name": "Slanted", "mesh": 0, "rotation": [0, 0, half, half]},
        {"name": "Empty"}
    ]);
    m.json["scenes"] = json!([{"nodes": [0]}]);
    let s = open(m);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    // The glTF world (x, y, z) becomes (-x, y, -z).
    check(
        &s.world("Straight"),
        &[[-10., 0., 0.], [-12., 0., 0.], [-10., 6., 0.]],
    );
    check(
        &s.world("Mirrored"),
        &[[-10., 0., 0.], [-8., 0., 0.], [-10., 2., 0.]],
    );
    check(
        &s.world("Slanted"),
        &[[-10., 0., 0.], [-10., 1., 0.], [-6., 0., 0.]],
    );
    let id = s.id("Straight");
    assert_eq!(s.dom.get(s.dom.get(id).parent.unwrap()).name, "ParentNode");
    assert_eq!(s.dom.get(s.id("Empty")).class, "Model");
    assert_eq!(s.dom.get(id).attributes["hp"], Value::Number(5.0));
    let point = Value::Vector3(Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(s.dom.get(id).attributes["point"], point);
    // glTF's front (+Z) becomes Roblox's front (-Z).
    let mesh = &s.assets.meshes[s.dom.text(id, "MeshId")];
    near(mesh.vertices[0].normal, Vec3::NEG_Z);
}

#[test]
fn units_come_from_extras() {
    let mut m = Maker::new();
    let prim = m.triangle();
    m.json["asset"]["extras"] = json!({"StudsPerMeter": 4});
    m.json["meshes"] = json!([{"primitives": [prim]}]);
    m.json["nodes"] = json!([{"name": "A", "mesh": 0, "translation": [1, 0, 0]}]);
    m.json["scenes"] = json!([{"nodes": [0]}]);
    check(
        &open(m).world("A"),
        &[[-4., 0., 0.], [-8., 0., 0.], [-4., 8., 0.]],
    );
}

#[test]
fn materials_and_textures() {
    let mut m = Maker::new();
    let (mut a, mut b, mut c) = (m.triangle(), m.triangle(), m.triangle());
    let uv = m.floats("VEC2", &[0., 0., 1., 0., 0., 1.]);
    let color = m.floats("VEC3", &[1., 0., 0., 0., 1., 0., 0., 0., 1.]);
    a["attributes"]["TEXCOORD_0"] = json!(uv);
    a["attributes"]["COLOR_0"] = json!(color);
    (a["material"], b["material"], c["material"]) = (json!(0), json!(1), json!(2));
    let view = m.view(&png([10, 20, 30, 128]));
    m.json["images"] = json!([{"bufferView": view, "mimeType": "image/png"}]);
    m.json["textures"] = json!([{"source": 0}]);
    let info = json!({"index": 0});
    m.json["materials"] = json!([
        {"name": "Cat", "doubleSided": true, "emissiveFactor": [1, 0, 0], "emissiveTexture": info,
         "normalTexture": info,
         "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 5}},
         "pbrMetallicRoughness": {"baseColorFactor": [0.214, 1, 1, 0.5], "roughnessFactor": 0.3,
            "metallicFactor": 0.6, "metallicRoughnessTexture": info,
            "baseColorTexture": {"index": 0, "extensions": {"KHR_texture_transform":
                {"offset": [0.5, 0], "scale": [2, 3], "rotation": std::f32::consts::FRAC_PI_2}}}}},
        {"name": "GlassPart", "alphaMode": "BLEND", "pbrMetallicRoughness": {"baseColorFactor": [1, 1, 1, 0.25]}},
        {"name": "Flat", "alphaMode": "MASK", "extensions": {"KHR_materials_unlit": {}},
         "pbrMetallicRoughness": {"baseColorTexture": info}}
    ]);
    m.json["extensionsUsed"] = json!(["KHR_texture_transform", "KHR_materials_unlit"]);
    m.json["meshes"] = json!([{"primitives": [a, b, c]}]);
    m.json["nodes"] = json!([{"name": "Thing", "mesh": 0}]);
    m.json["scenes"] = json!([{"nodes": [0]}]);
    let s = open(m);
    let d = &s.dom;
    assert_eq!(d.get(s.id("Thing")).class, "Model");
    let cat = s.id("Cat");
    assert!((d.color(cat, "Color", Color3::WHITE).r - 0.5).abs() < 1e-2);
    // OPAQUE ignores the factor alpha and the texture alpha.
    assert_eq!(d.number(cat, "Transparency", 0.0), 0.0);
    assert_eq!(d.number(cat, "Roughness", 0.0), 0.3);
    assert_eq!(d.number(cat, "Metalness", 0.0), 0.6);
    assert_eq!(d.number(cat, "EmissiveStrength", 0.0), 5.0);
    assert!(d.bool(cat, "DoubleSided", false));
    let skin = d.child_of_class(cat, "SurfaceAppearance").unwrap();
    let image = |id, name| &s.assets.images[d.text(id, name)];
    assert_eq!(image(skin, "ColorMap").rgba[..4], [10, 20, 30, 255]);
    assert!(image(skin, "ColorMap").srgb && image(cat, "EmissiveMap").srgb);
    assert!(!image(skin, "NormalMap").srgb && !image(cat, "SurfaceMap").srgb);
    let mesh = &s.assets.meshes[d.text(cat, "MeshId")];
    assert_eq!(mesh.vertices[1].color, Vec4::new(0.0, 1.0, 0.0, 1.0));
    // Rotated 90 degrees after scaling: (u, v) becomes (3v + 0.5, -2u).
    near(mesh.vertices[1].uv.extend(0.0), Vec3::new(0.5, -2.0, 0.0));
    near(mesh.vertices[2].uv.extend(0.0), Vec3::new(3.5, 0.0, 0.0));
    assert!((d.number(s.id("GlassPart"), "Transparency", 0.0) - 0.75).abs() < 1e-6);
    let flat = s.id("Flat");
    assert_eq!(d.number(flat, "AlphaCutoff", 0.0), 0.5);
    assert!(d.bool(flat, "Unlit", false) && !d.bool(cat, "Unlit", false));
    let skin = d.child_of_class(flat, "SurfaceAppearance").unwrap();
    assert_eq!(image(skin, "ColorMap").rgba[3], 128);
}

/// Two bones under an Armature with scale 0.01, as an FBX export produces.
fn skinned() -> Maker {
    let mut m = Maker::new();
    let mut prim = m.triangle();
    let joints = m.shorts("VEC4", 4, &[0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0]);
    let weights = m.floats("VEC4", &[1., 0., 0., 0., 1., 1., 0., 0., 1., 0., 0., 0.]);
    prim["attributes"]["JOINTS_0"] = json!(joints);
    prim["attributes"]["WEIGHTS_0"] = json!(weights);
    let spin = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let armature = Mat4::from_scale_rotation_translation(Vec3::splat(0.01), spin, Vec3::ZERO);
    let low = armature * Mat4::from_translation(Vec3::new(0.0, 0.0, 50.0));
    let high = low * Mat4::from_translation(Vec3::new(0.0, 0.0, 100.0));
    let binds: Vec<f32> = [low, high]
        .iter()
        .flat_map(|m| m.inverse().to_cols_array())
        .collect();
    let binds = m.floats("MAT4", &binds);
    m.json["meshes"] = json!([{"primitives": [prim]}]);
    m.json["skins"] = json!([{"joints": [1, 2], "inverseBindMatrices": binds}]);
    m.json["nodes"] = json!([
        {"name": "Armature", "scale": [0.01, 0.01, 0.01], "rotation": spin.to_array(), "children": [1, 3]},
        {"name": "Bone", "translation": [0, 0, 50], "children": [2]},
        {"name": "Bone", "translation": [0, 0, 100]},
        {"name": "Body", "mesh": 0, "skin": 0}
    ]);
    m.json["scenes"] = json!([{"nodes": [0]}]);
    m
}

const REST: [[f32; 3]; 3] = [[0., 0., 0.], [-1., 0., 0.], [0., 2., 0.]];

#[test]
fn skin_follows_bones() {
    let s = open(skinned());
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    check(&s.world("Body"), &REST);
    let badan = s.id("Body");
    let names = Value::String("Bone\nBone_2".into());
    assert_eq!(s.dom.get(badan).attributes["Joints"], names);
    assert_eq!(
        s.dom.get(s.dom.get(s.id("Bone")).parent.unwrap()).name,
        "Armature"
    );
    near(
        s.dom.vec3(badan, "Size", Vec3::ZERO),
        Vec3::new(1.0, 2.0, 0.001),
    );
    near_matrix(
        s.dom.cframe(badan, "CFrame"),
        Affine3A::from_translation(Vec3::new(-0.5, 1.0, 0.0)),
    );
    let root = s.dom.reference(s.top, "PrimaryPart").unwrap();
    assert_eq!(s.dom.get(root).name, "RootPart");
    let mesh = &s.assets.meshes[s.dom.text(badan, "MeshId")];
    assert_eq!(mesh.vertices[1].weights, Vec4::new(0.5, 0.5, 0.0, 0.0));
}

#[test]
fn shared_and_conflicting_binds() {
    let mut m = skinned();
    let read = |m: &Maker| -> Vec<f32> {
        let at = m.json["bufferViews"].as_array().unwrap().last().unwrap()["byteOffset"].as_u64();
        let bytes = &m.bin[at.unwrap() as usize..];
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    };
    let old = read(&m);
    // The second skin differs only in mesh space; the third skin differs in pose.
    let shift = Mat4::from_translation(Vec3::new(3.0, 0.0, 0.0));
    let mat = |i: usize| Mat4::from_cols_slice(&old[i * 16..i * 16 + 16]);
    let second: Vec<f32> = (0..2)
        .flat_map(|i| (mat(i) * shift).to_cols_array())
        .collect();
    let third: Vec<f32> = [mat(0), mat(1) * shift]
        .iter()
        .flat_map(|m| m.to_cols_array())
        .collect();
    let (second, third) = (m.floats("MAT4", &second), m.floats("MAT4", &third));
    for binds in [second, third] {
        m.list("skins")
            .push(json!({"joints": [1, 2], "inverseBindMatrices": binds}));
    }
    m.list("nodes")
        .push(json!({"name": "Slide", "mesh": 0, "skin": 1}));
    m.list("nodes")
        .push(json!({"name": "Different", "mesh": 0, "skin": 2}));
    m.json["scenes"][0]["nodes"] = json!([0, 4, 5]);
    let s = open(m);
    check(&s.world("Body"), &REST);
    check(
        &s.world("Slide"),
        &[[-3., 0., 0.], [-4., 0., 0.], [-3., 2., 0.]],
    );
    let own = |name: &str| {
        let mut all = s.dom.descendants(s.top).into_iter();
        let part = all.find(|i| s.dom.get(*i).name == name && s.dom.get(*i).class == "MeshPart");
        s.dom.get(part.unwrap()).parent.unwrap()
    };
    assert_eq!(own("Slide"), s.top);
    assert_ne!(own("Different"), s.top);
}

#[test]
fn clips_and_rigid_nodes() {
    let mut m = Maker::new();
    let prim = m.triangle();
    m.json["meshes"] = json!([{"primitives": [prim]}]);
    m.json["nodes"] = json!([
        {"name": "Door", "translation": [1, 0, 0], "scale": [-1, 1, 1], "children": [1]},
        {"name": "Grip", "mesh": 0, "translation": [0, 5, 0]},
        {"name": "Still", "mesh": 0}
    ]);
    m.json["scenes"] = json!([{"nodes": [0, 2]}]);
    let time = m.floats("SCALAR", &[0., 1.]);
    let quarter = std::f32::consts::FRAC_1_SQRT_2;
    let turn = m.floats("VEC4", &[0., 0., 0., 1., quarter, 0., 0., quarter]);
    let z = [0.; 3];
    let curve = m.floats("VEC3", &[z, z, z, z, [1., 2., 3.], z].concat());
    m.json["animations"] = json!([
        {"name": "Open", "samplers": [
            {"input": time, "output": turn, "interpolation": "STEP"},
            {"input": time, "output": curve, "interpolation": "CUBICSPLINE"}],
         "channels": [{"sampler": 0, "target": {"node": 0, "path": "rotation"}},
            {"sampler": 1, "target": {"node": 0, "path": "translation"}}]}
    ]);
    let s = open(m);
    check(
        &s.world("Grip"),
        &[[-1., 5., 0.], [0., 5., 0.], [-1., 7., 0.]],
    );
    assert!(s.dom.get(s.id("Grip")).attributes.contains_key("Joints"));
    assert!(!s.dom.get(s.id("Still")).attributes.contains_key("Joints"));
    let animation = s.id("Open");
    assert_eq!(
        s.dom.get(s.dom.get(animation).parent.unwrap()).class,
        "AnimationController"
    );
    let clip = &s.assets.clips[s.dom.text(animation, "AnimationId")];
    assert_eq!(clip.duration, 1.0);
    let track = |c: Channel| clip.tracks.iter().find(|t| t.channel == c).unwrap();
    let turn = track(Channel::Rotation);
    assert!(turn.step && turn.target == "Door");
    assert!((turn.values[1] - Vec4::new(-quarter, 0.0, 0.0, quarter)).length() < 1e-5);
    let slide = track(Channel::Translation);
    assert_eq!(slide.values.len(), 61);
    near(slide.values[60].truncate(), Vec3::new(-1.0, 2.0, -3.0));
    near(slide.values[30].truncate(), Vec3::new(-0.5, 1.0, -1.5));
    near(
        slide.values[15].truncate(),
        Vec3::new(-1.0, 2.0, -3.0) * 0.15625,
    );
    // The mirrored scale is written in full because it cannot be read from the CFrame.
    assert!(track(Channel::Scale).values[0].truncate().element_product() < 0.0);
}

/// A clip that only rotates a mirrored node still pairs with that node's original scale.
#[test]
fn mirrored_nodes_keep_their_own_scale() {
    let turn = Quat::from_rotation_y(0.8) * Quat::from_rotation_x(0.3);
    for scale in [
        [1., 1., -1.],
        [1., -2., 1.],
        [-1., 1., -1.],
        [-1., -1., -1.],
    ] {
        let mut m = Maker::new();
        let prim = m.triangle();
        m.json["meshes"] = json!([{"primitives": [prim]}]);
        m.json["nodes"] = json!([{"name": "A", "mesh": 0, "scale": scale, "translation": [1, 2, 3],
            "rotation": turn.to_array()}]);
        m.json["scenes"] = json!([{"nodes": [0]}]);
        let time = m.floats("SCALAR", &[0.]);
        let output = m.floats("VEC4", &turn.to_array());
        m.json["animations"] = json!([{"name": "Spin",
            "samplers": [{"input": time, "output": output}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "rotation"}}]}]);
        let s = open(m);
        let clip = &s.assets.clips[s.dom.text(s.id("Spin"), "AnimationId")];
        let value = |c: Channel| clip.tracks.iter().find(|t| t.channel == c).unwrap().values[0];
        let pose = Affine3A::from_scale_rotation_translation(
            value(Channel::Scale).truncate(),
            Quat::from_vec4(value(Channel::Rotation)),
            value(Channel::Translation).truncate(),
        );
        let mut bones = s.dom.descendants(s.top).into_iter();
        let bone = bones.find(|b| s.dom.get(*b).class == "Bone").unwrap();
        let rest = s.dom.cframe(bone, "CFrame");
        assert!(pose.abs_diff_eq(rest, 1e-5), "{scale:?}: {pose} {rest}");
    }
}

#[test]
fn empty_primitive_is_skipped() {
    let mut m = Maker::new();
    let mut prim = m.triangle();
    let color = m.floats("VEC4", &[1.; 12]);
    for (name, from) in [("POSITION", 0), ("COLOR_0", color)] {
        let mut empty = m.json["accessors"][from].clone();
        empty["count"] = json!(0);
        m.list("accessors").push(empty);
        prim["attributes"][name] = json!(m.list("accessors").len() - 1);
    }
    let whole = m.triangle();
    m.json["meshes"] = json!([{"primitives": [prim, whole]}]);
    m.json["nodes"] = json!([{"name": "A", "mesh": 0}]);
    m.json["scenes"] = json!([{"nodes": [0]}]);
    let s = open(m);
    let count: Vec<_> = s.assets.meshes.values().map(|m| m.vertices.len()).collect();
    assert_eq!(count, [3]);
}

#[test]
fn flat_normals_strips_and_quantized() {
    let mut m = Maker::new();
    let p = m.shorts(
        "VEC3",
        3,
        &[0, 0, 0, 65535, 0, 0, 0, 65535, 0, 65535, 65535, 0],
    );
    m.json["accessors"][p]["normalized"] = json!(true);
    m.json["accessors"][p]["min"] = json!([0, 0, 0]);
    m.json["accessors"][p]["max"] = json!([65535, 65535, 0]);
    m.json["extensionsRequired"] = json!(["KHR_mesh_quantization"]);
    m.json["extensionsUsed"] = json!(["KHR_mesh_quantization"]);
    m.json["meshes"] = json!([{"primitives": [{"attributes": {"POSITION": p}, "mode": 5}]}]);
    m.json["nodes"] = json!([{"name": "A", "mesh": 0}]);
    m.json["scenes"] = json!([{"nodes": [0]}]);
    let s = open(m);
    assert_eq!(s.world("A").len(), 6);
    near(
        s.dom.vec3(s.id("A"), "Size", Vec3::ZERO),
        Vec3::new(1.0, 1.0, 0.001),
    );
}

#[test]
fn hostile_files_are_errors() {
    let good = triangle();
    for cut in [0, 3, 11, 19, 30, good.len() - 8] {
        assert!(try_open(&good[..cut]).is_err(), "{cut}");
    }
    let edit = |change: fn(&mut Json)| {
        let mut m = Maker::new();
        let prim = m.triangle();
        m.json["meshes"] = json!([{"primitives": [prim]}]);
        m.json["nodes"] = json!([{"name": "A", "mesh": 0}, {"name": "B"}]);
        m.json["scenes"] = json!([{"nodes": [0]}]);
        change(&mut m.json);
        try_open(&m.build()).err().map(|e| e.0)
    };
    assert_eq!(edit(|_| {}), None);
    type Case = (&'static str, fn(&mut Json));
    let changes: [Case; 11] = [
        ("leaves the buffer bounds", |j| {
            j["accessors"][0]["count"] = json!(4000)
        }),
        ("is too large", |j| {
            j["accessors"][0]["count"] = json!(4_000_000_000u32)
        }),
        ("leaves the buffer bounds", |j| {
            j["accessors"][0]["byteOffset"] = json!(u64::MAX - 8)
        }),
        ("leaves the buffer bounds", |j| {
            j["bufferViews"][0]["byteLength"] = json!(1u64 << 40)
        }),
        ("exceeds the vertex count", |j| {
            for i in [0, 1] {
                j["accessors"][i]["count"] = json!(2);
            }
        }),
        ("components", |j| j["accessors"][0]["type"] = json!("VEC2")),
        ("more than once", |j| j["nodes"][1]["children"] = json!([1])),
        ("more than once", |j| {
            j["nodes"][0]["children"] = json!([1]);
            j["nodes"][1]["children"] = json!([0]);
        }),
        ("Draco", |j| {
            j["extensionsRequired"] = json!(["KHR_draco_mesh_compression"])
        }),
        ("leaves the folder", |j| {
            j["images"] = json!([{"uri": "..%2F..%2Fsecret.png"}]);
            j["textures"] = json!([{"source": 0}]);
            j["materials"] = json!([{"normalTexture": {"index": 0}}]);
            j["meshes"][0]["primitives"][0]["material"] = json!(0);
        }),
        ("StudsPerMeter", |j| {
            j["asset"]["extras"] = json!({"StudsPerMeter": 0})
        }),
    ];
    for (i, (want, change)) in changes.into_iter().enumerate() {
        let got = edit(change);
        if want == "more than once" && i == 6 {
            // A cycle outside the scene is never visited.
            assert_eq!(got, None);
        } else {
            let got = got.unwrap_or_else(|| panic!("case {i} ({want}) slipped through"));
            assert!(got.contains(want), "case {i}: {got}");
        }
    }
}

#[test]
fn external_files_and_images() {
    let temp = Temp::new();
    temp.write("image one.png", &png([1, 2, 3, 255]));
    let data = [0f32, 0., 0., 1., 0., 0., 0., 1., 0.];
    let bytes: Vec<u8> = data.iter().flat_map(|f| f.to_le_bytes()).collect();
    temp.write("data.bin", &bytes);
    let json = json!({"asset": {"version": "2.0"}, "buffers": [{"uri": "data.bin", "byteLength": 36}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0, 0, 0], "max": [1, 1, 0]}],
        "images": [{"uri": "image%20one.png"}], "textures": [{"source": 0}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "nodes": [{"mesh": 0}]});
    let path = temp.write("a.gltf", json.to_string().as_bytes());
    let (mut dom, mut assets) = (Dom::default(), Assets::default());
    let loaded = load(&path, &mut dom, &mut assets).unwrap();
    let part = named(&dom, loaded.roots[0], "Node0");
    let skin = dom.child_of_class(part, "SurfaceAppearance").unwrap();
    assert!(assets.images.contains_key(dom.text(skin, "ColorMap")));

    let image = temp.0.join("image one.png");
    let color = load_image(&image, true, &mut assets).unwrap();
    let data = load_image(&image, false, &mut assets).unwrap();
    assert!(assets.images[&color].srgb && !assets.images[&data].srgb);
    let bad = temp.write("x.png", b"not an image");
    assert!(load_image(&bad, true, &mut assets).is_err());
}

fn normal_mapped(image: Json, normal: Json) -> Maker {
    let mut m = Maker::new();
    let mut prim = m.triangle();
    prim["attributes"]["TEXCOORD_0"] = json!(m.floats("VEC2", &[0., 0., 1., 0., 0., 1.]));
    prim["material"] = json!(0);
    let view = m.view(&png([128, 128, 255, 255]));
    let mut image = image;
    if image.get("bufferView").is_some() {
        image["bufferView"] = json!(view);
    }
    m.json["images"] = json!([image]);
    m.json["textures"] = json!([{"source": 0}]);
    m.json["materials"] = json!([{"normalTexture": normal, "occlusionTexture": {"index": 0},
        "extensions": {"KHR_materials_clearcoat": {"clearcoatFactor": 1}}}]);
    m.json["extensionsUsed"] = json!(["KHR_texture_transform", "KHR_materials_clearcoat"]);
    m.json["meshes"] = json!([{"primitives": [prim]}]);
    m.json["nodes"] = json!([{"name": "Wall", "mesh": 0}]);
    m.json["scenes"] = json!([{"nodes": [0]}]);
    m
}

#[test]
fn incomplete_images_do_not_panic() {
    let normal = json!({"index": 0});
    let error = try_open(&normal_mapped(json!({}), normal.clone()).build());
    assert!(error.err().unwrap().0.contains("has no content"));
    // Without `mimeType` the kind is recognized from the content.
    open(normal_mapped(json!({"bufferView": 0}), normal));
}

#[test]
fn normal_map_alone_keeps_its_transform_and_ignored_parts_warn() {
    let normal = json!({"index": 0, "extensions": {"KHR_texture_transform": {"scale": [4, 2]}}});
    let s = open(normal_mapped(
        json!({"bufferView": 0, "mimeType": "image/png"}),
        normal,
    ));
    let mesh = &s.assets.meshes[s.dom.text(s.id("Wall"), "MeshId")];
    near(mesh.vertices[1].uv.extend(0.0), Vec3::new(4.0, 0.0, 0.0));
    near(mesh.vertices[2].uv.extend(0.0), Vec3::new(0.0, 2.0, 0.0));
    for word in ["KHR_materials_clearcoat", "Occlusion"] {
        let count = s.warnings.iter().filter(|w| w.contains(word)).count();
        assert_eq!(count, 1, "{word}: {:?}", s.warnings);
    }
    assert!(
        !s.warnings
            .iter()
            .any(|w| w.contains("KHR_texture_transform"))
    );
}
