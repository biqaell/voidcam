//! Roblox materials, textures, and SurfaceAppearance -> the renderer's `Material`.

use crate::space::Warnings;
use panggung_core::glam::Vec3;
use panggung_core::{AssetKey, Assets, Color3, Dom, Id, ImageData, Material, Pattern, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub const GRAY: Color3 = Color3::new(163.0 / 255.0, 162.0 / 255.0, 165.0 / 255.0);
/// Neon brightness in linear light: enough to trigger bloom without losing its color.
const NEON: f32 = 3.0;

/// (pattern, roughness, metalness)
fn surface(material: &str) -> (Pattern, f32, f32) {
    use Pattern as P;
    match material {
        "SmoothPlastic" => (P::None, 0.35, 0.0),
        "Wood" | "WoodPlanks" => (P::Wood, 0.7, 0.0),
        "Slate" | "Granite" | "Cobblestone" | "Pebble" | "Basalt" | "Rock" | "Limestone"
        | "CrackedLava" => (P::Stone, 0.8, 0.0),
        "Marble" => (P::Stone, 0.25, 0.0),
        "Concrete" | "Asphalt" | "Pavement" | "Plaster" => (P::Concrete, 0.9, 0.0),
        "Brick" | "RoofShingles" | "ClayRoofTiles" | "CeramicTiles" => (P::Brick, 0.8, 0.0),
        "Metal" => (P::Metal, 0.35, 0.9),
        "DiamondPlate" => (P::Metal, 0.4, 0.9),
        "Foil" => (P::Metal, 0.2, 1.0),
        "CorrodedMetal" => (P::Metal, 0.8, 0.5),
        "Grass" | "LeafyGrass" => (P::Grass, 0.95, 0.0),
        "Sand" | "Ground" | "Mud" | "Salt" | "Sandstone" => (P::Sand, 0.95, 0.0),
        "Fabric" | "Carpet" | "Leather" | "Cardboard" => (P::Fabric, 0.95, 0.0),
        "Ice" | "Glacier" => (P::Ice, 0.15, 0.0),
        "Snow" => (P::Sand, 0.85, 0.0),
        "Glass" => (P::None, 0.05, 0.0),
        "Rubber" => (P::None, 0.9, 0.0),
        _ => (P::None, 0.6, 0.0),
    }
}

/// Image layers: the base, and a transparent texture on top of it (AlphaMode Overlay).
pub struct Layers {
    pub base: Material,
    pub overlay: Option<Material>,
    pub ghost: bool,
}

#[derive(Default)]
pub struct Textures {
    see_through: HashMap<AssetKey, bool>,
}

impl Textures {
    /// The key of an image that is in the assets; a missing one is warned about once.
    pub fn image(
        &self,
        dom: &Dom,
        id: Id,
        name: &str,
        assets: &Assets,
        warn: &mut Warnings,
    ) -> Option<AssetKey> {
        let text = dom.text(id, name);
        if text.is_empty() {
            return None;
        }
        if let Some(key) = assets.image_for(name, text) {
            return Some(key.clone());
        }
        let place = dom.full_name(id);
        warn.once(if text.starts_with("rbxasset://") {
            format!("The built-in Roblox texture \"{text}\" is not included ({place}); drawn without it")
        } else if text.starts_with("rbxassetid://") || text.starts_with("http") {
            format!("Texture \"{text}\" is not downloaded ({place}). Save the image and set {name} to its file path")
        } else {
            format!("Texture \"{text}\" is not in the assets ({place}, property {name})")
        });
        None
    }

    fn see_through(&mut self, key: &AssetKey, assets: &Assets) -> bool {
        *self.see_through.entry(key.clone()).or_insert_with(|| {
            assets
                .images
                .get(key)
                .is_some_and(|i| i.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 250))
        })
    }

    /// Combine MetalnessMap and RoughnessMap into one image with glTF layout.
    fn surface_map(
        rough: Option<AssetKey>,
        metal: Option<AssetKey>,
        assets: &mut Assets,
    ) -> Option<AssetKey> {
        if rough.is_none() && metal.is_none() {
            return None;
        }
        let name = |k: &Option<AssetKey>| k.as_deref().unwrap_or("").to_string();
        let key: AssetKey = format!("sim:permukaan:{}|{}", name(&rough), name(&metal)).into();
        if !assets.images.contains_key(&key) {
            let get = |k: &Option<AssetKey>| k.as_ref().and_then(|k| assets.images.get(k)).cloned();
            let maps = [get(&rough), get(&metal)];
            let size = |f: fn(&ImageData) -> u32| {
                maps.iter()
                    .flatten()
                    .map(|m| f(m))
                    .max()
                    .unwrap_or(1)
                    .max(1)
            };
            let (width, height) = (size(|i| i.width), size(|i| i.height));
            let red = |m: &Option<Arc<ImageData>>, x: u32, y: u32| {
                let Some(m) = m else { return 255 };
                let (x, y) = (x * m.width / width, y * m.height / height);
                m.rgba
                    .get(((y * m.width + x) * 4) as usize)
                    .copied()
                    .unwrap_or(255)
            };
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for y in 0..height {
                for x in 0..width {
                    rgba.extend([255, red(&maps[0], x, y), red(&maps[1], x, y), 255]);
                }
            }
            let image = ImageData {
                width,
                height,
                rgba,
                srgb: false,
            };
            assets.images.insert(key.clone(), Arc::new(image));
        }
        Some(key)
    }

    /// A ColorMap that only emits in the bright areas of the mask (red channel).
    fn masked(color: &AssetKey, mask: &AssetKey, assets: &mut Assets) -> AssetKey {
        let key: AssetKey = format!("sim:pancar:{color}|{mask}").into();
        let maps = (assets.images.get(color), assets.images.get(mask));
        if let (Some(c), Some(m)) = maps
            && !assets.images.contains_key(&key)
        {
            let (width, height) = (c.width.max(m.width), c.height.max(m.height));
            // The mask applies to linear light, while the image is sRGB encoded.
            let power: Vec<f32> = (0..=255u8)
                .map(|v| (f32::from(v) / 255.0).powf(1.0 / 2.2))
                .collect();
            let texel = |i: &ImageData, x: u32, y: u32| {
                let at = (y * i.height / height * i.width + x * i.width / width) as usize * 4;
                i.rgba
                    .get(at..at + 3)
                    .map_or([0; 3], |p| [p[0], p[1], p[2]])
            };
            let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
            for y in 0..height {
                for x in 0..width {
                    let k = power[texel(m, x, y)[0] as usize];
                    let p = texel(c, x, y).map(|v| (f32::from(v) * k).round() as u8);
                    rgba.extend([p[0], p[1], p[2], 255]);
                }
            }
            let image = ImageData {
                width,
                height,
                rgba,
                srgb: true,
            };
            assets.images.insert(key.clone(), Arc::new(image));
        }
        key
    }

    /// `tint` and `texture` come from a SpecialMesh if there is one.
    pub fn layers(
        &mut self,
        dom: &Dom,
        part: Id,
        mesh: Option<Id>,
        assets: &mut Assets,
        warn: &mut Warnings,
    ) -> Layers {
        let skin = dom.child_of_class(part, "SurfaceAppearance");
        let number = |name| {
            [skin, Some(part)]
                .into_iter()
                .flatten()
                .find_map(|i| match dom.prop(i, name) {
                    Some(Value::Number(n)) if n.is_finite() => Some(*n as f32),
                    _ => None,
                })
        };
        let kind = dom.enum_name(part, "Material");
        let (pattern, rough, metal) = surface(kind);
        let glass = dom.number(part, "Reflectance", 0.0).clamp(0.0, 1.0);
        let shown = |name| 1.0 - dom.number(part, name, 0.0).clamp(0.0, 1.0);
        let alpha = shown("Transparency") * shown("LocalTransparencyModifier");
        let paint = dom.color(part, "Color", GRAY).linear();
        let mut m = Material {
            color: paint.extend(alpha),
            roughness: rough + (0.05 - rough) * glass,
            metalness: metal + (1.0 - metal) * glass,
            pattern,
            alpha_cutoff: number("AlphaCutoff").unwrap_or(0.0).clamp(0.0, 1.0),
            double_sided: [skin, Some(part)]
                .into_iter()
                .flatten()
                .any(|i| dom.bool(i, "DoubleSided", false)),
            unlit: [skin, Some(part)]
                .into_iter()
                .flatten()
                .any(|i| dom.bool(i, "Unlit", false)),
            ..Material::default()
        };
        let mut find = |owner: Option<Id>, name: &str| self.image(dom, owner?, name, assets, warn);
        let color_map = find(skin, "ColorMap")
            .or_else(|| find(mesh, "TextureId"))
            .or_else(|| find(Some(part), "TextureID"));
        m.normal_map = find(skin, "NormalMap");
        let packed = find(skin, "SurfaceMap").or_else(|| find(Some(part), "SurfaceMap"));
        m.emissive_map = find(skin, "EmissiveMap").or_else(|| find(Some(part), "EmissiveMap"));
        let mask = find(skin, "EmissiveMaskContent");
        let (rough_map, metal_map) = (find(skin, "RoughnessMap"), find(skin, "MetalnessMap"));
        let (has_rough, has_metal) = (rough_map.is_some(), metal_map.is_some());
        m.surface_map = packed
            .clone()
            .or_else(|| Self::surface_map(rough_map, metal_map, assets));
        if packed.is_some() || has_rough {
            m.roughness = 1.0;
        }
        if packed.is_some() || has_metal {
            m.metalness = 1.0;
        } else if skin.is_some() {
            m.metalness = glass;
        }
        m.roughness = number("Roughness").unwrap_or(m.roughness).clamp(0.0, 1.0);
        m.metalness = number("Metalness").unwrap_or(m.metalness).clamp(0.0, 1.0);

        let tint = skin.map_or(Vec3::ONE, |s| dom.color(s, "Color", Color3::WHITE).linear())
            * mesh.map_or(Vec3::ONE, |m| {
                dom.vec3(m, "VertexColor", Vec3::ONE).max(Vec3::ZERO)
            });
        let mut overlay = None;
        if let Some(map) = color_map {
            m.pattern = Pattern::None;
            let covers = matches!(
                skin.map_or("", |s| dom.enum_name(s, "AlphaMode")),
                "" | "Overlay"
            );
            let layered = covers && m.alpha_cutoff <= 0.0 && self.see_through(&map, assets);
            let textured = Material {
                color: tint.extend(alpha),
                color_map: Some(map),
                ..m.clone()
            };
            if layered {
                overlay = Some(textured);
            } else {
                m = textured;
            }
        } else {
            m.color = (paint * tint).extend(alpha);
            if skin.is_some() {
                m.pattern = Pattern::None;
            }
        }

        let glow =
            [skin, Some(part)]
                .into_iter()
                .flatten()
                .find_map(|i| match dom.prop(i, "Emissive") {
                    Some(Value::Color3(c)) => Some(c.linear()),
                    _ => None,
                });
        // EmissiveStrength = 1 and a white EmissiveTint are written in every SurfaceAppearance from
        // Studio, so on `skin` those defaults are not a request to emit.
        let strength_of = |id| match dom.prop(id, "EmissiveStrength") {
            Some(Value::Number(n)) if n.is_finite() => Some((*n as f32).max(0.0)),
            _ => None,
        };
        let strength = skin
            .and_then(strength_of)
            .filter(|s| *s != 1.0)
            .or_else(|| strength_of(part));
        let shade = skin.map_or(Vec3::ONE, |s| {
            dom.color(s, "EmissiveTint", Color3::WHITE).linear()
        });
        let power = shade * strength.unwrap_or(1.0);
        // Emission in the surface's own color belongs only to the textured layer.
        let mut surface_glow = None;
        if let Some(color) = glow {
            m.emissive = color * power;
        } else if m.emissive_map.is_some() {
            m.emissive = power;
        } else if mask.is_some() || strength.is_some() || shade != Vec3::ONE {
            let shown = overlay.as_ref().unwrap_or(&m);
            let map = match (&shown.color_map, mask) {
                (Some(color), Some(mask)) => Some(Self::masked(color, &mask, assets)),
                (color, mask) => mask.or_else(|| color.clone()),
            };
            let made = (shown.color.truncate() * power, map);
            if overlay.is_some() {
                surface_glow = Some(made);
            } else {
                (m.emissive, m.emissive_map) = made;
            }
        }
        let ghost = kind == "ForceField";
        match kind {
            "Neon" => m.emissive += paint * NEON,
            "CrackedLava" => m.emissive += paint * 0.5,
            "ForceField" => {
                m.color.w = alpha * 0.25;
                m.emissive += paint * 1.5;
                m.double_sided = true;
                m.roughness = 0.1;
            }
            _ => {}
        }
        if let Some(o) = &mut overlay {
            (o.emissive, o.emissive_map) =
                surface_glow.unwrap_or_else(|| (m.emissive, m.emissive_map.clone()));
        }
        Layers {
            base: m,
            overlay,
            ghost,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use panggung_core::EnumItem;

    #[test]
    fn studio_defaults_do_not_glow() {
        let mut dom = Dom::default();
        let part = dom.create("MeshPart");
        let skin = dom.create("SurfaceAppearance");
        dom.set_parent(skin, Some(part)).unwrap();
        dom.set(part, "Color", Value::Color3(Color3::WHITE));
        let mut assets = Assets::default();
        for (name, rgba) in [
            ("color", vec![200, 100, 50, 255, 200, 100, 50, 255]),
            ("mask", vec![255, 0, 0, 255, 0, 0, 0, 255]),
        ] {
            let image = ImageData {
                width: 2,
                height: 1,
                rgba,
                srgb: name == "color",
            };
            assets.images.insert(name.into(), Arc::new(image));
        }
        let look = |dom: &Dom, assets: &mut Assets| {
            let mut warn = Warnings::default();
            Textures::default()
                .layers(dom, part, None, assets, &mut warn)
                .base
        };
        dom.set(skin, "EmissiveStrength", Value::Number(1.0));
        dom.set(skin, "EmissiveTint", Value::Color3(Color3::WHITE));
        dom.set(skin, "ColorMap", Value::String("color".into()));
        assert_eq!(look(&dom, &mut assets).emissive, Vec3::ZERO);

        dom.set(skin, "EmissiveStrength", Value::Number(5.0));
        let red = Color3::new(1.0, 0.0, 0.0);
        dom.set(skin, "EmissiveTint", Value::Color3(red));
        let m = look(&dom, &mut assets);
        assert_eq!(
            (m.emissive, m.emissive_map),
            (Vec3::X * 5.0, Some("color".into()))
        );

        dom.set(skin, "EmissiveMaskContent", Value::String("mask".into()));
        let map = look(&dom, &mut assets).emissive_map.unwrap();
        let image = &assets.images[&map];
        assert_eq!(image.rgba, [200, 100, 50, 255, 0, 0, 0, 255]);

        dom.set(skin, "EmissiveMaskContent", Value::String(String::new()));
        dom.set(skin, "EmissiveStrength", Value::Number(1.0));
        dom.set(skin, "EmissiveTint", Value::Color3(Color3::WHITE));
        dom.set(part, "EmissiveStrength", Value::Number(3.0));
        assert_eq!(look(&dom, &mut assets).emissive, Vec3::splat(3.0));
        let neon = EnumItem {
            ty: "Material".into(),
            name: "Neon".into(),
            value: 0,
        };
        dom.set(part, "Material", Value::Enum(neon));
        assert!(look(&dom, &mut assets).emissive.x > 3.0);
    }
}
