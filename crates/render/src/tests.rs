//! The whole drawing path runs on the wgpu mock backend: every pipeline, bind group, and pass is
//! validated by wgpu-core, but no pixels are computed and no GPU is used.
use super::*;
use voidcam_core::glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use voidcam_core::{
    AssetKey, Draw, ImageData, Light, Material, MeshData, Pattern, Ribbon, Sprite, SpriteBatch,
    UiQuad, Vertex,
};

const PLAIN: Samples = Samples {
    msaa: 1,
    motion_blur: 1,
};

fn renderer(samples: Samples) -> Renderer {
    Renderer::with_gpu(Gpu::noop(), 64, 36, samples).unwrap()
}

fn assets() -> Assets {
    let mut assets = Assets::default();
    for (name, weights) in [("datar", Vec4::ZERO), ("skinned", Vec4::X)] {
        let corner = |x: f32, y: f32| Vertex {
            position: Vec3::new(x, y, 0.0),
            normal: Vec3::Z,
            color: Vec4::ONE,
            weights,
            ..Default::default()
        };
        let mesh = MeshData {
            vertices: vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(0.0, 1.0)],
            indices: vec![0, 1, 2],
            ..Default::default()
        };
        assets.meshes.insert(name.into(), Arc::new(mesh));
    }
    for (name, srgb, alpha) in [
        ("color", true, 255),
        ("hole", true, 0),
        ("data", false, 255),
    ] {
        let image = ImageData {
            width: 5,
            height: 3,
            rgba: [128, 128, 255, alpha].repeat(15),
            srgb,
        };
        assets.images.insert(name.into(), Arc::new(image));
    }
    assets
}

fn draw(mesh: &str, z: f32) -> Draw {
    Draw {
        id: None,
        mesh: mesh.into(),
        transform: Mat4::from_translation(Vec3::new(0.0, 5.0, z)),
        material: Material::default(),
        skin: None,
        cast_shadow: true,
        outline: Vec4::ZERO,
        fill: Vec4::ZERO,
    }
}

/// A scene that uses every kind of drawing at once.
fn everything() -> FrameScene {
    let key = |s: &str| -> Option<AssetKey> { Some(s.into()) };
    let mut mapped = draw("datar", 0.0);
    mapped.material = Material {
        color_map: key("color"),
        normal_map: key("data"),
        surface_map: key("data"),
        emissive_map: key("color"),
        pattern: Pattern::Brick,
        ..Default::default()
    };
    let mut skinned = draw("skinned", 0.0);
    skinned.skin = Some(Arc::new(vec![Mat4::from_translation(Vec3::Y * 5.0)]));
    skinned.outline = Vec4::ONE;
    let mut mirrored = draw("datar", 1.0);
    mirrored.transform *= Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
    let mut cutout = draw("datar", 2.0);
    cutout.material.color_map = key("hole");
    cutout.material.alpha_cutoff = 0.5;
    cutout.material.double_sided = true;
    let mut glass = draw("datar", 3.0);
    glass.material.color.w = 0.5;
    let sprite = Sprite {
        position: Vec3::Y * 5.0,
        size: Vec2::ONE,
        rotation: 0.3,
        color: Vec4::ONE,
        uv: Vec4::new(0.0, 0.0, 1.0, 1.0),
        stretch: Vec3::X,
    };
    let quad = |texture| UiQuad {
        position: Vec2::ONE,
        size: Vec2::splat(9.0),
        rotation: 0.1,
        color: Vec4::ONE,
        corner_radius: 3.0,
        texture,
        uv: Vec4::new(0.0, 0.0, 1.0, 1.0),
    };
    let light = Light {
        position: Vec3::Y * 6.0,
        direction: Vec3::NEG_Y,
        color: Vec3::ONE,
        range: 12.0,
        cone: 0.7,
        shadows: true,
        beam: 0.5,
    };
    let mut scene = FrameScene {
        draws: vec![
            draw("datar", 0.0),
            draw("datar", -1.0),
            mapped,
            skinned,
            mirrored,
            cutout,
            glass,
        ],
        lights: vec![light; 40],
        sprites: vec![
            SpriteBatch {
                texture: None,
                additive: 1.0,
                lit: 0.0,
                sprites: vec![sprite],
            },
            SpriteBatch {
                texture: key("color"),
                additive: 0.0,
                lit: 1.0,
                sprites: vec![sprite; 3],
            },
        ],
        ribbons: vec![Ribbon {
            texture: None,
            additive: 0.5,
            points: [0.0, 1.0, 2.0, 3.0]
                .map(|x| (Vec3::new(x, 5.0, 0.0), Vec2::ZERO, Vec4::ONE))
                .to_vec(),
        }],
        ui: vec![quad(None), quad(key("color"))],
        ..Default::default()
    };
    scene.post.bloom_intensity = 1.0;
    scene.post.blur = 0.5;
    scene.post.depth_of_field = Vec4::new(10.0, 2.0, 1.0, 1.0);
    scene
}

#[test]
fn full_scene_passes_validation() {
    let (scene, assets) = (everything(), assets());
    for samples in [
        PLAIN,
        Samples {
            msaa: 4,
            motion_blur: 3,
        },
    ] {
        let mut r = renderer(samples);
        for format in [Pixels::Nv12, Pixels::Rgba, Pixels::Nv12] {
            for _ in 0..samples.motion_blur {
                r.draw(&scene, &assets, 1.0 / samples.motion_blur as f32)
                    .unwrap();
            }
            let bytes = r.finish(format).unwrap();
            assert_eq!(bytes.len() as u64, readback::byte_size((64, 36), format));
        }
        assert_eq!(r.warnings().len(), 1);
        assert!(r.warnings().is_empty());
    }
}

#[test]
fn empty_scene_and_small_blur_pass_validation() {
    let mut r = renderer(PLAIN);
    let mut scene = FrameScene::default();
    r.draw(&scene, &Assets::default(), 1.0).unwrap();
    r.finish(Pixels::Nv12).unwrap();
    scene.post.blur = 0.05;
    r.draw(&scene, &Assets::default(), 1.0).unwrap();
    r.finish(Pixels::Rgba).unwrap();
}

#[test]
fn queued_frames_arrive_in_order_and_all_of_them() {
    let mut r = renderer(PLAIN);
    let (scene, assets) = (FrameScene::default(), Assets::default());
    let mut got = 0;
    for frame in 0..5 {
        r.draw(&scene, &assets, 1.0).unwrap();
        let ready = r.finish_queued(Pixels::Nv12).unwrap().is_some();
        assert_eq!(ready, frame >= readback::DEPTH);
        got += u32::from(ready);
    }
    r.draw(&scene, &assets, 1.0).unwrap();
    assert!(r.finish(Pixels::Nv12).is_err());
    while r.flush(Pixels::Nv12).unwrap().is_some() {
        got += 1;
    }
    assert_eq!(got, 5);
}

#[test]
fn batches_share_instances_and_split_by_material() {
    let mut r = renderer(PLAIN);
    let assets = assets();
    let mut warnings = BTreeSet::new();
    let mut b = Builder {
        gpu: &r.gpu,
        cache: &mut r.cache,
        assets: &assets,
        warnings: &mut warnings,
    };
    let mut scene = FrameScene {
        draws: (0..10).map(|i| draw("datar", -(i as f32))).collect(),
        ..Default::default()
    };
    for (i, d) in scene.draws.iter_mut().enumerate() {
        d.material.color.x = i as f32; // Different colors still form one batch.
    }
    scene.draws.push(draw("datar", 100.0)); // Behind the camera.
    let p = b.build(&scene, (64, 36)).unwrap();
    assert_eq!((p.opaque.len(), p.opaque[0].range.len()), (1, 10));
    assert_eq!(p.order[0], 0, "the nearest is drawn first");
    assert_eq!(p.uniforms.len(), 1 + p.shadows.len());

    let p = b.build(&everything(), (64, 36)).unwrap();
    // Particles, trail, and glass; opaque objects are not included.
    assert_eq!(p.blended.len(), 4);
    assert_eq!(p.highlights.len(), 1);
    assert_eq!(p.lights.len(), 40);
}

#[test]
fn surface_layers_follow_their_body() {
    let mut r = renderer(PLAIN);
    let assets = assets();
    let mut warnings = BTreeSet::new();
    let mut b = Builder {
        gpu: &r.gpu,
        cache: &mut r.cache,
        assets: &assets,
        warnings: &mut warnings,
    };
    let layer = |z, map: &str| {
        let mut d = draw("datar", z);
        d.material.color_map = Some(map.into());
        d.material.layer = true;
        d.material.clamp = true;
        d
    };
    let mut body = draw("datar", 0.0);
    body.material.pattern = Pattern::Wood;
    let mut glass = draw("datar", -5.0);
    glass.material.color.w = 0.5;
    let scene = FrameScene {
        draws: vec![
            glass,
            layer(-5.0, "color"),
            body,
            layer(0.0, "hole"),
            layer(0.0, "color"),
        ],
        ..Default::default()
    };
    let p = b.build(&scene, (64, 36)).unwrap();
    let order = |batch: &Batch| p.order[batch.range.start as usize];
    assert_eq!(p.opaque.iter().map(order).collect::<Vec<_>>(), [2]);
    let blended: Vec<u32> = p
        .blended
        .iter()
        .map(|l| match l {
            Blended::Mesh(b) => order(b),
            _ => panic!("only the mesh exists"),
        })
        .collect();
    // Decals on the opaque body first, in their order, then the glass and its own decals.
    assert_eq!(blended, [3, 4, 0, 1]);
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    let assets = assets();
    let mut r = renderer(PLAIN);
    let mut fails = |edit: &dyn Fn(&mut FrameScene), word: &str| {
        let mut scene = everything();
        edit(&mut scene);
        let error = r.draw(&scene, &assets, 1.0).unwrap_err().to_string();
        assert!(error.contains(word), "{error}");
    };
    fails(&|s| s.draws[0].mesh = "missing".into(), "missing");
    fails(
        &|s| s.draws[0].material.color_map = Some("hilang.png".into()),
        "hilang.png",
    );
    fails(&|s| s.draws[0].transform.w_axis.x = f32::NAN, "invalid");
    fails(&|s| s.draws[0].material.color.w = f32::NAN, "Transparency");
    fails(&|s| s.draws[0].material.emissive.x = f32::NAN, "invalid");
    fails(&|s| s.sprites[0].sprites[0].color.w = f32::NAN, "Particle");
    fails(&|s| s.environment.ambient.x = f32::NAN, "Lighting");
    fails(&|s| s.draws[3].skin = Some(Arc::new(vec![])), "bone");
    fails(&|s| s.lights[0].position.x = f32::INFINITY, "Light");
    fails(
        &|s| s.sprites[0].sprites[0].position.x = f32::NAN,
        "Particle",
    );
    fails(&|s| s.ui[0].size.x = f32::NAN, "ScreenGui");
    fails(&|s| s.camera.position.x = f32::NAN, "Camera");
    assert!(r.draw(&everything(), &assets, 0.0).is_err());
    assert!(r.finish(Pixels::Nv12).is_err(), "no draw has succeeded yet");
}

#[test]
fn odd_size_only_rejects_nv12() {
    let mut r = Renderer::with_gpu(Gpu::noop(), 63, 35, PLAIN).unwrap();
    r.draw(&everything(), &assets(), 1.0).unwrap();
    assert_eq!(r.finish(Pixels::Rgba).unwrap().len(), 63 * 35 * 4);
    r.draw(&everything(), &assets(), 1.0).unwrap();
    assert!(r.finish(Pixels::Nv12).is_err());
}

#[test]
fn gpu_errors_are_reported_not_panicked() {
    let r = renderer(PLAIN);
    let usage = wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::MAP_WRITE;
    let _broken = r.gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 3,
        usage,
        mapped_at_creation: true,
    });
    assert!(r.gpu.check().unwrap_err().to_string().contains("GPU error"));
}

#[test]
fn unused_assets_are_dropped() {
    let mut r = renderer(PLAIN);
    r.draw(&everything(), &assets(), 1.0).unwrap();
    assert!(!r.cache.is_empty());
    for _ in 0..400 {
        r.cache.tick();
    }
    assert!(r.cache.is_empty());

    // GUI images dropped from `Assets` must not wait 300 frames in GPU memory.
    r.draw(&everything(), &assets(), 1.0).unwrap();
    r.finish(Pixels::Nv12).unwrap();
    let mut fewer = assets();
    fewer.images.clear();
    r.draw(&FrameScene::default(), &fewer, 1.0).unwrap();
    assert_eq!(r.cache.image_count(), 0);
}

#[test]
fn options_are_validated() {
    let ok = Samples {
        msaa: 4,
        motion_blur: 1,
    };
    assert!(check_options(1280, 720, ok).is_ok());
    assert!(check_options(7680, 4320, ok).is_ok());
    assert!(check_options(0, 720, ok).is_err());
    assert!(check_options(16384, 16384, ok).is_err());
    assert!(check_options(1280, 720, Samples { msaa: 3, ..ok }).is_err());
    assert!(
        check_options(
            1280,
            720,
            Samples {
                motion_blur: 0,
                ..ok
            }
        )
        .is_err()
    );
}

#[test]
fn camera_cut_is_told_apart_from_fast_motion() {
    let a = Camera::default();
    let mut b = a;
    b.position.x += 2.0;
    b.rotation *= Quat::from_rotation_y(0.1);
    assert!(!cut(&a, &b));
    b.position.x += 2.0;
    assert!(cut(&a, &b));
    let turned = Camera {
        rotation: a.rotation * Quat::from_rotation_y(0.5),
        ..a
    };
    assert!(cut(&a, &turned));
}
