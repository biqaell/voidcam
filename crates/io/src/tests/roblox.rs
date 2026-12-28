use super::*;
use crate::{load, save};
use panggung_core::glam::{Quat, Vec2};
use panggung_core::{Assets, Color3, ColorKey, EnumItem, NumberKey, UDim, UDim2, Value};
use std::path::Path;

fn item(ty: &str, name: &str, value: u32) -> Value {
    Value::Enum(EnumItem {
        ty: ty.into(),
        name: name.into(),
        value,
    })
}

fn turned() -> Affine3A {
    Affine3A::from_rotation_translation(
        Quat::from_euler(panggung_core::glam::EulerRot::XYZ, 0.3, 1.1, -0.7),
        Vec3::new(1.5, -2.0, 30.25),
    )
}

/// A model that uses every `Value` type.
fn sample(dom: &mut Dom) -> (Id, Vec<(Id, &'static str, Value)>) {
    let model = dom.create("Model");
    dom.get_mut(model).unwrap().name = "Robot <1> & \"two\"".into();
    let mut make = |class: &str| {
        let id = dom.create(class);
        dom.set_parent(id, Some(model)).unwrap();
        id
    };
    let [
        part,
        mesh,
        weld,
        light,
        emitter,
        label,
        corner,
        sound,
        skin,
        animation,
        bone,
        picture,
        title,
    ] = [
        "Part",
        "MeshPart",
        "Motor6D",
        "PointLight",
        "ParticleEmitter",
        "TextLabel",
        "UICorner",
        "Sound",
        "SurfaceAppearance",
        "Animation",
        "Bone",
        "ImageLabel",
        "TextLabel",
    ]
    .map(&mut make);
    let udim = |scale, offset| UDim { scale, offset };
    let keys = |v: &[(f32, f32, f32)]| {
        let key = |k: &(f32, f32, f32)| NumberKey {
            time: k.0,
            value: k.1,
            envelope: k.2,
        };
        Value::NumberSequence(v.iter().map(key).collect())
    };
    let colors = |v: &[(f32, Color3)]| {
        let key = |k: &(f32, Color3)| ColorKey {
            time: k.0,
            color: k.1,
        };
        Value::ColorSequence(v.iter().map(key).collect())
    };
    let red = Color3::new(1.0, 0.2, 0.0);
    let list = vec![
        (model, "PrimaryPart", Value::Ref(Some(part))),
        (model, "WorldPivot", Value::CFrame(turned())),
        (model, "Tags", Value::String("enemy\nbig".into())),
        (part, "CFrame", Value::CFrame(turned())),
        (part, "Size", Value::Vector3(Vec3::new(1.0, 2.5, 3.0))),
        (part, "Color", Value::Color3(red)),
        (part, "Anchored", Value::Bool(true)),
        (part, "Transparency", Value::Number(0.25)),
        (part, "Material", item("Material", "Neon", 288)),
        (part, "Shape", item("PartType", "Cylinder", 2)),
        (part, "Roughness", Value::Number(0.123456789)),
        (part, "Emissive", Value::Color3(red)),
        (part, "DoubleSided", Value::Bool(true)),
        (part, "SurfaceMap", Value::String("textures/a.png".into())),
        (mesh, "MeshId", Value::String("rbxassetid://123".into())),
        (mesh, "TextureID", Value::String("rbxassetid://5".into())),
        (weld, "Part0", Value::Ref(Some(part))),
        (weld, "Part1", Value::Ref(Some(mesh))),
        (weld, "C0", Value::CFrame(turned())),
        (weld, "Transform", Value::CFrame(turned())),
        (light, "Brightness", Value::Number(3.5)),
        (light, "Color", Value::Color3(red)),
        (emitter, "Lifetime", Value::NumberRange(0.5, 2.0)),
        (
            emitter,
            "SpreadAngle",
            Value::Vector2(Vec2::new(10.0, 20.0)),
        ),
        (
            emitter,
            "Size",
            keys(&[(0.0, 1.0, 0.5), (0.4, 3.0, 0.0), (1.0, 0.0, 0.0)]),
        ),
        (
            emitter,
            "Color",
            colors(&[(0.0, red), (1.0, Color3::WHITE)]),
        ),
        (emitter, "Texture", Value::String("rbxassetid://7".into())),
        (emitter, "_Emit", Value::Number(12.0)),
        (label, "Text", Value::String("Hello\nworld < & > é".into())),
        (label, "Font", item("Font", "GothamBold", 19)),
        (label, "Position", {
            let (x, y) = (udim(0.5, -20.0), udim(1.0, 4.0));
            Value::UDim2(UDim2 { x, y })
        }),
        (label, "ZIndex", Value::Number(7.0)),
        (corner, "CornerRadius", Value::UDim(udim(0.25, 3.0))),
        (sound, "SoundId", Value::String("sounds/hit.wav".into())),
        (sound, "Volume", Value::Number(0.5)),
        (skin, "ColorMap", Value::String("rbxassetid://9".into())),
        (skin, "AlphaMode", item("AlphaMode", "Transparency", 1)),
        (
            animation,
            "AnimationId",
            Value::String("rbxassetid://8".into()),
        ),
        (bone, "CFrame", Value::CFrame(turned())),
        (picture, "SliceCenter", Value::String("1, 2, 3, 4.5".into())),
        (
            title,
            "FontFace",
            Value::String("rbxasset://fonts/families/Custom.json, SemiBold, Italic".into()),
        ),
    ];
    for (id, name, value) in &list {
        dom.set(*id, name, value.clone());
    }
    let udim2 = UDim2 {
        x: udim(0.5, 3.0),
        y: udim(0.0, 1.0),
    };
    let i = dom.get_mut(part).unwrap();
    for (name, value) in [
        ("Joints", Value::String("a\nb".into())),
        ("InverseBind", Value::CFrame(turned())),
        ("Number", Value::Number(1.0 / 3.0)),
        ("True", Value::Bool(true)),
        ("Color", Value::Color3(red)),
        ("Point", Value::Vector3(Vec3::ONE)),
        ("Flat", Value::Vector2(Vec2::X)),
        ("Size", Value::UDim2(udim2)),
        ("Span", Value::NumberRange(1.0, 2.0)),
        ("Kind", item("Material", "Neon", 288)),
        ("Curve", keys(&[(0.0, 1.0, 0.0), (1.0, 2.0, 0.5)])),
    ] {
        i.attributes.insert(name.into(), value);
    }
    (model, list)
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::CFrame(a), Value::CFrame(b)) => a.abs_diff_eq(*b, 1e-5),
        (Value::Number(a), Value::Number(b)) => (a - b).abs() < 1e-6,
        _ => a == b,
    }
}

#[test]
fn round_trips_every_value() {
    let temp = Temp::new();
    for name in ["a.rbxmx", "a.rbxm", "b.rbxlx", "b.rbxl"] {
        let mut dom = Dom::default();
        let (model, list) = sample(&mut dom);
        let path = temp.0.join(name);
        let warnings = save(&path, &dom, &[model]).unwrap();
        assert!(warnings.is_empty(), "{name}: {warnings:?}");

        let mut back = Dom::default();
        let loaded = load(&path, &mut back, &mut Assets::default()).unwrap();
        assert!(loaded.warnings.is_empty(), "{name}: {:?}", loaded.warnings);
        let top = if name.starts_with('b') {
            assert!(loaded.roots.is_empty());
            let workspace = back.service("Workspace");
            back.get(workspace).children[0]
        } else {
            assert_eq!(back.get(loaded.roots[0]).parent, None);
            loaded.roots[0]
        };
        assert_eq!(back.get(top).name, dom.get(model).name);
        let order = |d: &Dom, top: Id| {
            let mut all = vec![top];
            all.extend(d.descendants(top));
            all
        };
        let (from, to) = (order(&dom, model), order(&back, top));
        assert_eq!(from.len(), to.len());
        let twin = |id: Id| to[from.iter().position(|i| *i == id).unwrap()];
        for (id, prop, value) in list {
            let want = match value {
                Value::Ref(Some(r)) => Value::Ref(Some(twin(r))),
                v => v,
            };
            let got = back.prop(twin(id), prop).unwrap_or(&Value::Nil);
            assert!(same(got, &want), "{name} {prop}: {got:?} != {want:?}");
        }
        for (id, twin) in from.iter().zip(&to) {
            let (a, b) = (&dom.get(*id).attributes, &back.get(*twin).attributes);
            assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
            for (key, value) in a {
                assert!(same(&b[key], value), "{name} {key}: {:?}", b[key]);
            }
        }
    }
}

#[test]
fn place_merges_services() {
    let temp = Temp::new();
    let mut dom = Dom::default();
    let light = dom.service("Lighting");
    dom.set(light, "Brightness", Value::Number(4.0));
    dom.set(light, "ClockTime", Value::Number(6.5));
    let workspace = dom.service("Workspace");
    let camera = dom.create("Camera");
    dom.set_parent(camera, Some(workspace)).unwrap();
    dom.set(workspace, "CurrentCamera", Value::Ref(Some(camera)));
    for name in ["p.rbxl", "p.rbxlx"] {
        let path = temp.0.join(name);
        save(&path, &dom, &[dom.root()]).unwrap();
        let mut back = Dom::default();
        let old = back.service("Workspace");
        load(&path, &mut back, &mut Assets::default()).unwrap();
        assert_eq!(back.service("Workspace"), old);
        let camera = back.reference(old, "CurrentCamera").unwrap();
        assert_eq!(back.get(camera).class, "Camera");
        let light = back.service("Lighting");
        assert_eq!(back.number(light, "ClockTime", 0.0), 6.5);
        assert_eq!(back.number(light, "Brightness", 0.0), 4.0);
    }
    // Services must not end up in a model file.
    let warnings = save(&temp.0.join("p.rbxm"), &dom, &[dom.root()]).unwrap();
    assert!(warnings[0].contains("service"), "{warnings:?}");
}

#[test]
fn unsupported_types_warn_once() {
    let xml = r#"<roblox version="4"><Item class="Part" referent="A"><Properties>
        <string name="Name">x</string>
        <PhysicalProperties name="CustomPhysicalProperties"><CustomPhysics>true</CustomPhysics>
        <Density>1</Density><Friction>1</Friction><Elasticity>0</Elasticity>
        <FrictionWeight>1</FrictionWeight><ElasticityWeight>1</ElasticityWeight></PhysicalProperties>
        <Color3uint8 name="Color3uint8">4294901760</Color3uint8>
        <Vector3 name="size"><X>1</X><Y>2</Y><Z>3</Z></Vector3>
        <token name="shape">0</token></Properties>
        <Item class="Part" referent="B"><Properties>
        <PhysicalProperties name="CustomPhysicalProperties"><CustomPhysics>true</CustomPhysics>
        <Density>1</Density><Friction>1</Friction><Elasticity>0</Elasticity>
        <FrictionWeight>1</FrictionWeight><ElasticityWeight>1</ElasticityWeight></PhysicalProperties>
        </Properties></Item></Item></roblox>"#;
    let temp = Temp::new();
    let path = temp.write("x.rbxmx", xml.as_bytes());
    let mut dom = Dom::default();
    let loaded = load(&path, &mut dom, &mut Assets::default()).unwrap();
    assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    let part = loaded.roots[0];
    assert_eq!(dom.vec3(part, "Size", Vec3::ZERO), Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(
        dom.color(part, "Color", Color3::WHITE),
        Color3::new(1.0, 0.0, 0.0)
    );
    assert_eq!(dom.enum_name(part, "Shape"), "Ball");
}

#[test]
fn broken_files_fail_and_old_file_survives() {
    let temp = Temp::new();
    let mut dom = Dom::default();
    let (model, _) = sample(&mut dom);
    let path = temp.0.join("a.rbxm");
    save(&path, &dom, &[model]).unwrap();
    let good = std::fs::read(&path).unwrap();
    let fails = |name: &str, bytes: &[u8]| {
        let file = temp.write(name, bytes);
        let e = load(&file, &mut Dom::default(), &mut Assets::default());
        assert!(e.is_err(), "{name}");
    };
    for cut in [10, 20, 40, good.len() / 2] {
        fails("cut.rbxm", &good[..cut]);
    }
    let mut lie = good.clone();
    lie[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
    fails("lie.rbxm", &lie);
    fails("x.rbxmx", b"not xml");
    fails("empty.rbxl", b"");
    let deep = "<Item class=\"Folder\" referent=\"A\">".repeat(5000);
    fails(
        "deep.rbxmx",
        format!("<roblox version=\"4\">{deep}").as_bytes(),
    );
    assert!(
        load(
            Path::new("not/there.rbxm"),
            &mut dom,
            &mut Assets::default()
        )
        .is_err()
    );
    assert!(load(Path::new("a.txt"), &mut dom, &mut Assets::default()).is_err());

    // Control characters make the XML invalid: it fails, the old file is intact, and no temporary
    // file is left.
    let xml = temp.0.join("a.rbxmx");
    save(&xml, &dom, &[model]).unwrap();
    let before = std::fs::read(&xml).unwrap();
    dom.get_mut(model).unwrap().name = "broken\u{1}".into();
    assert!(save(&xml, &dom, &[model]).is_err());
    assert_eq!(std::fs::read(&xml).unwrap(), before);
    let left = std::fs::read_dir(&temp.0).unwrap().flatten();
    assert!(
        left.into_iter()
            .all(|f| !f.file_name().to_string_lossy().ends_with(".tmp"))
    );
}

#[test]
fn relinks_glb_and_images_next_to_the_file() {
    let temp = Temp::new();
    let glb = temp.write("assets/box.glb", &super::glb::triangle());
    temp.write("textures/a.png", &png([255, 0, 0, 255]));
    let mut dom = Dom::default();
    let loaded = load(&glb, &mut dom, &mut Assets::default()).unwrap();
    let part = named(&dom, loaded.roots[0], "Triangle");
    dom.set(part, "TextureID", Value::String("textures/a.png".into()));
    let path = temp.0.join("scene.rbxmx");
    assert!(save(&path, &dom, &loaded.roots).unwrap().is_empty());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("glb:assets/box.glb#mesh0.0"));

    let (mut back, mut assets) = (Dom::default(), Assets::default());
    let again = load(&path, &mut back, &mut assets).unwrap();
    assert!(again.warnings.is_empty(), "{:?}", again.warnings);
    let part = named(&back, again.roots[0], "Triangle");
    assert!(assets.meshes.contains_key(back.text(part, "MeshId")));
    assert!(assets.images.contains_key("textures/a.png"));

    let evil = text.replace("glb:assets/box.glb", "glb:../../box.glb");
    let evil = temp.write("jahat.rbxmx", evil.as_bytes());
    let again = load(&evil, &mut Dom::default(), &mut Assets::default()).unwrap();
    assert!(
        again.warnings[0].contains("leaves the folder"),
        "{:?}",
        again.warnings
    );
}

#[test]
fn reads_real_place() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../roblox-entrance/entrance.rbxlx");
    if !path.is_file() {
        return;
    }
    let mut dom = Dom::default();
    load(&path, &mut dom, &mut Assets::default()).unwrap();
    let scripts = dom.descendants(dom.root()).into_iter();
    let sources = scripts
        .filter(|i| !dom.text(*i, "Source").is_empty())
        .count();
    assert!(sources > 0);
}

#[test]
fn deepest_tree_fits_the_main_stack() {
    // The main Windows thread has only a 1 MB stack.
    let run = || {
        let temp = Temp::new();
        let mut dom = Dom::default();
        let top = dom.create("Folder");
        let mut at = top;
        for _ in 1..400 {
            let next = dom.create("Folder");
            dom.set_parent(next, Some(at)).unwrap();
            at = next;
        }
        for name in ["d.rbxmx", "d.rbxm"] {
            let path = temp.0.join(name);
            save(&path, &dom, &[top]).unwrap();
            let mut back = Dom::default();
            let loaded = load(&path, &mut back, &mut Assets::default()).unwrap();
            assert_eq!(back.descendants(loaded.roots[0]).len(), 399);
        }
        let more = dom.create("Folder");
        dom.set_parent(more, Some(at)).unwrap();
        assert!(save(&temp.0.join("d.rbxm"), &dom, &[top]).is_err());
    };
    let thread = std::thread::Builder::new().stack_size(1 << 20).spawn(run);
    thread.unwrap().join().unwrap();
}
