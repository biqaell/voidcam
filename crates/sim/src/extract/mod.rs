//! `Dom` -> `FrameScene`. Only descendants of Workspace are drawn.

mod lighting;
mod material;
mod mesh;

use crate::emitter::{Emitters, Seen};
use crate::look::look;
use crate::ribbon::{Points, Ribbons};
use crate::space::{Warnings, is_part, is_solid_model, size, workspace, world};
use material::Textures;
use mesh::Meshes;
use std::collections::HashMap;
use std::sync::Arc;
use voidcam_core::glam::{Vec2, Vec3, Vec4};
use voidcam_core::{
    AssetKey, Assets, Color3, Dom, Draw, Environment, FrameScene, Id, ImageData, Light, Material,
    Ribbon, Sprite, SpriteBatch,
};

#[derive(Default)]
pub struct Extractor {
    textures: Textures,
    meshes: Meshes,
}

type Marks = HashMap<Id, (Vec4, Vec4)>;

const GLOW: &str = "sim:dot";

impl Extractor {
    pub fn run(
        &mut self,
        dom: &Dom,
        assets: &mut Assets,
        emitters: &Emitters,
        ribbons: &Ribbons,
        warn: &mut Warnings,
    ) -> FrameScene {
        let (camera, camera_id) = lighting::camera(dom);
        let eye = camera.position;
        let mut scene = FrameScene {
            camera,
            environment: lighting::environment(dom, warn),
            post: lighting::post(dom, camera_id, warn),
            ..FrameScene::default()
        };
        let Some(ws) = workspace(dom) else {
            return scene;
        };
        let ids = dom.descendants(ws);
        let marks = highlights(dom, &ids, warn);
        self.meshes.sweep(dom, assets);
        for id in ids {
            let i = dom.get(id);
            match i.class.as_str() {
                class if is_solid_model(class) => warn.once(format!(
                    "{class} cannot be drawn yet ({}). Export it as a GLB mesh, or build it from ordinary Parts",
                    dom.full_name(id)
                )),
                class if is_part(class) => {
                    if class == "TrussPart" {
                        warn.once("TrussPart is drawn as a plain box");
                    }
                    self.part(dom, id, marks.get(&id), assets, warn, &mut scene.draws);
                }
                "PointLight" | "SpotLight" | "SurfaceLight" => {
                    scene.lights.extend(light(dom, id, warn))
                }
                "ParticleEmitter" | "Fire" | "Smoke" | "Sparkles" => {
                    if let Some(e) = emitters.list.get(&id) {
                        let look = look(dom, id);
                        let seen = e.seen(dom, id, &look);
                        if !seen.is_empty() {
                            let texture = self.textures.image(dom, id, "Texture", assets, warn);
                            particles(&look, seen, texture, eye, assets, &mut scene);
                        }
                    }
                }
                "Trail" => {
                    let list = ribbons.trail(dom, id, eye);
                    self.pita(dom, id, list, assets, warn, &mut scene);
                }
                "Beam" => {
                    let list = ribbons.beam(dom, id, eye).into_iter().collect();
                    self.pita(dom, id, list, assets, warn, &mut scene);
                }
                "Terrain" => {
                    if ["SmoothGrid", "Materials", "PhysicsGrid"].iter().any(|key| dom.prop(id, key).is_some()) {
                        warn.once("Imported Roblox Terrain voxels are not decoded; use local Terrain fills or import a ground mesh");
                    }
                }
                "Clouds" | "Explosion" | "SelectionBox" | "SelectionSphere" | "BoxHandleAdornment"
                | "SphereHandleAdornment" | "ConeHandleAdornment" | "CylinderHandleAdornment"
                | "LineHandleAdornment" | "ImageHandleAdornment" | "WireframeHandleAdornment" | "Shirt" | "Pants"
                | "ShirtGraphic" | "CharacterMesh" | "WrapLayer" => warn.once(format!(
                    "{} cannot be drawn yet ({})",
                    i.class,
                    dom.full_name(id)
                )),
                _ => {}
            }
        }
        scene
    }

    fn part(
        &mut self,
        dom: &Dom,
        id: Id,
        mark: Option<&(Vec4, Vec4)>,
        assets: &mut Assets,
        warn: &mut Warnings,
        out: &mut Vec<Draw>,
    ) {
        let hidden = |name| dom.number(id, name, 0.0) >= 1.0;
        let children = || dom.get(id).children.iter().copied();
        let is_sticker = |c: Id| matches!(dom.get(c).class.as_str(), "Decal" | "Texture");
        // An invisible part still shows its Decals, as in Roblox.
        let invisible = hidden("Transparency") || hidden("LocalTransparencyModifier");
        if invisible && !children().any(is_sticker) {
            return;
        }
        let mesh = children().find(|c| {
            matches!(
                dom.get(*c).class.as_str(),
                "SpecialMesh" | "BlockMesh" | "CylinderMesh" | "FileMesh"
            )
        });
        let body = self.meshes.body(dom, id, mesh, assets, warn);
        let layers = self.textures.layers(dom, id, mesh, assets, warn);
        let (outline, fill) = mark.copied().unwrap_or_default();
        let on_top = |m: Material| Material { layer: true, ..m };
        let cast_shadow = dom.bool(id, "CastShadow", true) && !layers.ghost;
        if !invisible {
            let draw = |material, first: bool| Draw {
                id: Some(id),
                mesh: body.mesh.clone(),
                transform: body.transform,
                material,
                skin: body.skin.clone(),
                cast_shadow: cast_shadow && first,
                outline: if first { outline } else { Vec4::ZERO },
                fill: if first { fill } else { Vec4::ZERO },
            };
            out.push(draw(layers.base.clone(), true));
            out.extend(layers.overlay.map(|m| draw(on_top(m), false)));
        }
        let mut stickers: Vec<Id> = children().filter(|c| is_sticker(*c)).collect();
        stickers.sort_by(|a, b| {
            let z = |id| dom.number(id, "ZIndex", 1.0);
            z(*a).total_cmp(&z(*b))
        });
        // A decal that uses the mesh UVs coincides exactly with its body or the previous decal.
        let mut covered = body.own_uv && !invisible;
        for c in stickers {
            let made =
                self.meshes
                    .sticker(dom, c, &body, &layers.base, &self.textures, assets, warn);
            let Some((mesh, transform, material)) = made else {
                continue;
            };
            let material = Material {
                layer: covered,
                ..material
            };
            covered = body.own_uv;
            out.push(Draw {
                id: Some(id),
                mesh,
                transform,
                material,
                skin: body.skin.clone(),
                cast_shadow: false,
                outline: Vec4::ZERO,
                fill: Vec4::ZERO,
            });
        }
    }

    fn pita(
        &mut self,
        dom: &Dom,
        id: Id,
        list: Vec<Points>,
        assets: &Assets,
        warn: &mut Warnings,
        scene: &mut FrameScene,
    ) {
        if list.is_empty() {
            return;
        }
        let texture = self.textures.image(dom, id, "Texture", assets, warn);
        let influence = dom.number(id, "LightInfluence", 0.0).clamp(0.0, 1.0);
        let shade = Vec3::ONE.lerp(lit(&scene.environment), influence);
        for mut points in list {
            if influence > 0.0 {
                points.iter_mut().for_each(|p| p.2 *= shade.extend(1.0));
            }
            scene.ribbons.push(Ribbon {
                texture: texture.clone(),
                additive: dom.number(id, "LightEmission", 0.0).clamp(0.0, 1.0),
                points,
            });
        }
    }
}

/// The average brightness of the scene for ribbons, which the renderer does not light per lamp.
fn lit(e: &Environment) -> Vec3 {
    (e.ambient + e.sun_color * 0.5 / std::f32::consts::PI).min(Vec3::ONE)
}

fn highlights(dom: &Dom, ids: &[Id], warn: &mut Warnings) -> Marks {
    let mut out = Marks::new();
    for id in ids
        .iter()
        .copied()
        .filter(|i| dom.get(*i).class == "Highlight")
    {
        if !dom.bool(id, "Enabled", true) {
            continue;
        }
        let Some(target) = dom.reference(id, "Adornee").or(dom.get(id).parent) else {
            continue;
        };
        if dom.enum_name(id, "DepthMode") == "Occluded" {
            warn.once("Highlight DepthMode Occluded is not supported yet; its outline is always visible through other objects");
        }
        let color = |name, clear, base: Color3, d| {
            let alpha = 1.0 - dom.number(id, clear, d).clamp(0.0, 1.0);
            dom.color(id, name, base).linear().extend(alpha)
        };
        let outline = color("OutlineColor", "OutlineTransparency", Color3::WHITE, 0.0);
        let fill = color(
            "FillColor",
            "FillTransparency",
            Color3::new(1.0, 0.0, 0.0),
            0.5,
        );
        for part in dom.descendants(target).into_iter().chain([target]) {
            out.insert(part, (outline, fill));
        }
    }
    out
}

fn light(dom: &Dom, id: Id, warn: &mut Warnings) -> Option<Light> {
    if !dom.bool(id, "Enabled", true) {
        return None;
    }
    let parent = dom.get(id).parent?;
    let place = world(dom, parent)?;
    let n = |name, d| {
        Some(dom.number(id, name, d))
            .filter(|v| v.is_finite())
            .unwrap_or(d)
    };
    let class = dom.get(id).class.as_str();
    let box_size = if is_part(&dom.get(parent).class) {
        size(dom, parent)
    } else {
        Vec3::ZERO
    };
    let mut light = Light {
        position: place.translation.into(),
        direction: Vec3::NEG_Y,
        color: dom.color(id, "Color", Color3::WHITE).linear() * n("Brightness", 1.0).max(0.0),
        range: n("Range", if class == "PointLight" { 8.0 } else { 16.0 }).clamp(0.0, 120.0),
        cone: -1.0,
        shadows: dom.bool(id, "Shadows", false),
        beam: lighting::strength(dom, id, "Beam", warn),
    };
    if light.beam > 0.0 && class != "SpotLight" {
        warn.once(format!(
            "The Beam attribute only works on a SpotLight, not on a {class}"
        ));
        light.beam = 0.0;
    }
    if light.shadows && class == "SurfaceLight" {
        warn.once("SurfaceLight does not cast shadows yet; use a SpotLight or PointLight");
        light.shadows = false;
    }
    if light.range <= 0.0 || light.color == Vec3::ZERO {
        return None;
    }
    if class != "PointLight" {
        let face = match dom.enum_name(id, "Face") {
            "" => "Front",
            f => f,
        };
        let mut half = (n("Angle", 90.0).clamp(0.0, 180.0) * 0.5).to_radians();
        (light.position, light.direction) = mesh::face_place(&place, box_size, face);
        if class == "SurfaceLight" {
            // Light from a whole face is approximated by a cone whose tip is behind that face.
            let normal = crate::space::face_normal(face).abs();
            let wide = (box_size * (Vec3::ONE - normal)).max_element() * 0.5;
            let behind = (wide / half.max(0.1).tan().max(1e-3)).min(wide * 2.0);
            if behind > 0.0 {
                half = half.max((wide / behind).atan());
                light.position -= light.direction * behind;
                light.range += behind;
            }
        }
        light.cone = half.cos();
    }
    Some(light)
}

fn particles(
    look: &crate::look::Look,
    mut seen: Vec<Seen>,
    texture: Option<AssetKey>,
    eye: Vec3,
    assets: &mut Assets,
    scene: &mut FrameScene,
) {
    if look.z_offset != 0.0 {
        for p in &mut seen {
            p.position += (eye - p.position).normalize_or_zero() * look.z_offset;
        }
    }
    if look.orientation == "VelocityPerpendicular" {
        // Sprites always face the camera, so those perpendicular to their motion are made from
        // ribbons.
        let texture = texture.unwrap_or_else(|| {
            assets
                .images
                .entry(GLOW.into())
                .or_insert_with(|| Arc::new(glow()));
            GLOW.into()
        });
        seen.sort_by(|a, b| {
            b.position
                .distance_squared(eye)
                .total_cmp(&a.position.distance_squared(eye))
        });
        let shade = Vec3::ONE.lerp(lit(&scene.environment), look.influence);
        let mut points: Points = Vec::with_capacity(seen.len() * 6);
        for p in &seen {
            let n = p.velocity.normalize_or(Vec3::Y);
            let right = Vec3::Y.cross(n).try_normalize().unwrap_or(Vec3::X);
            let up = n.cross(right);
            let (s, c) = p.rotation.sin_cos();
            let corner = |x: f32, y: f32| {
                let q = Vec2::new(x, y) * 0.5 * p.size;
                let at = p.position + right * (q.x * c + q.y * s) + up * (q.y * c - q.x * s);
                let uv = Vec2::new(
                    p.uv.x + (x * 0.5 + 0.5) * p.uv.z,
                    p.uv.y + (0.5 - y * 0.5) * p.uv.w,
                );
                (at, uv, p.color * shade.extend(1.0))
            };
            let quad = [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(-1.0, 1.0),
                corner(1.0, 1.0),
            ];
            // Duplicate points break the ribbon between two particles.
            if let Some(last) = points.last().copied() {
                points.extend([last, quad[0]]);
            }
            points.extend(quad);
        }
        scene.ribbons.push(Ribbon {
            texture: Some(texture),
            additive: look.emission,
            points,
        });
        return;
    }
    let sprites = seen
        .into_iter()
        .map(|p| Sprite {
            position: p.position,
            size: p.size,
            rotation: p.rotation,
            color: p.color,
            uv: p.uv,
            stretch: match look.orientation.as_str() {
                "VelocityParallel" => p.velocity,
                "FacingCameraWorldUp" => Vec3::Y,
                _ => Vec3::ZERO,
            },
        })
        .collect();
    scene.sprites.push(SpriteBatch {
        texture,
        additive: look.emission,
        lit: look.influence,
        sprites,
    });
}

/// A soft round dot of light.
fn glow() -> ImageData {
    const N: u32 = 64;
    let mut rgba = vec![];
    for y in 0..N {
        for x in 0..N {
            let d = (Vec2::new(x as f32, y as f32) + 0.5) / N as f32 * 2.0 - 1.0;
            let k = (1.0 - d.length()).clamp(0.0, 1.0);
            rgba.extend([
                255,
                255,
                255,
                (k * k * (3.0 - 2.0 * k) * 255.0).round() as u8,
            ]);
        }
    }
    ImageData {
        width: N,
        height: N,
        rgba,
        srgb: true,
    }
}
