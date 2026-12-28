//! glTF materials -> part properties and `SurfaceAppearance`.

use super::Source;
use crate::{Warnings, picture, props::enum_value};
use gltf::material::AlphaMode;
use gltf::texture::WrappingMode;
use panggung_core::glam::{Affine2, Mat2, Vec2, Vec3};
use panggung_core::{AssetKey, Assets, Color3, Dom, Error, Id, ImageData, Result, Value, Vertex};

/// The UV set and its transform. A mesh stores only one set, so the main texture decides.
pub fn uv(source: &Source, m: &gltf::Material, warn: &mut Warnings) -> (u32, Affine2) {
    let pbr = m.pbr_metallic_roughness();
    let infos = [
        pbr.base_color_texture(),
        pbr.metallic_roughness_texture(),
        m.emissive_texture(),
    ];
    let mut all = infos
        .iter()
        .flatten()
        .map(|info| match info.texture_transform() {
            Some(t) => (
                t.tex_coord().unwrap_or(info.tex_coord()),
                transform(t.offset(), t.rotation(), t.scale()),
            ),
            None => (info.tex_coord(), Affine2::IDENTITY),
        })
        .chain(normal_uv(source, m));
    let Some(main) = all.next() else {
        return (0, Affine2::IDENTITY);
    };
    if all.any(|o| o != main) {
        warn.once("uv", || {
            "Textures in one material use different UVs; all of them follow the UVs of the color texture".into()
        });
    }
    main
}

fn transform(offset: [f32; 2], rotation: f32, scale: [f32; 2]) -> Affine2 {
    let (s, c) = rotation.sin_cos();
    let turn = Mat2::from_cols(Vec2::new(c, -s), Vec2::new(s, c));
    Affine2::from_mat2_translation(turn * Mat2::from_diagonal(scale.into()), offset.into())
}

/// The library does not translate the normal map transform, so it is read from the JSON.
fn normal_uv(source: &Source, m: &gltf::Material) -> Option<(u32, Affine2)> {
    let n = source.doc.as_json().materials.get(m.index()?)?;
    let n = n.normal_texture.as_ref()?;
    let Some(t) = n
        .extensions
        .as_ref()
        .and_then(|e| e.others.get("KHR_texture_transform"))
    else {
        return Some((n.tex_coord, Affine2::IDENTITY));
    };
    let pair = |name: &str, default: f32| {
        [0, 1].map(|i| t[name][i].as_f64().map_or(default, |v| v as f32))
    };
    let rotation = t["rotation"].as_f64().unwrap_or(0.0) as f32;
    let set = t["texCoord"].as_u64().and_then(|v| u32::try_from(v).ok());
    Some((
        set.unwrap_or(n.tex_coord),
        transform(pair("offset", 0.0), rotation, pair("scale", 1.0)),
    ))
}

/// The renderer always repeats textures.
pub fn check_wrap(m: &gltf::Material, vertices: &[Vertex], warn: &mut Warnings) {
    let Some(info) = m.pbr_metallic_roughness().base_color_texture() else {
        return;
    };
    let sampler = info.texture().sampler();
    let repeat = |w: WrappingMode| w == WrappingMode::Repeat;
    let inside =
        |v: &Vertex| v.uv.cmpge(Vec2::splat(-0.01)).all() && v.uv.cmple(Vec2::splat(1.01)).all();
    if !(repeat(sampler.wrap_s()) && repeat(sampler.wrap_t())) && !vertices.iter().all(inside) {
        warn.once("wrap", || {
            "Texture modes clamp/mirror are not supported yet; textures repeat outside 0..1".into()
        });
    }
}

fn srgb(linear: Vec3) -> Color3 {
    let f = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
    };
    Color3::new(f(linear.x), f(linear.y), f(linear.z))
}

pub fn apply(
    source: &Source,
    m: &gltf::Material,
    part: Id,
    dom: &mut Dom,
    assets: &mut Assets,
    warn: &mut Warnings,
) -> Result<()> {
    let pbr = m.pbr_metallic_roughness();
    let [r, g, b, a] = pbr.base_color_factor();
    let base = srgb(Vec3::new(r, g, b));
    let opaque = m.alpha_mode() == AlphaMode::Opaque;
    let mut image = |t: gltf::Texture, srgb: bool, opaque: bool| {
        texture(source, &t, srgb, opaque, assets).map(|k| Value::String(k.to_string()))
    };
    let mut set = |name: &str, value: Value| dom.set(part, name, value);

    set("Material", enum_value("Material", "SmoothPlastic"));
    set("Color", Value::Color3(base));
    set("Roughness", Value::Number(pbr.roughness_factor().into()));
    set("Metalness", Value::Number(pbr.metallic_factor().into()));
    if !opaque {
        set(
            "Transparency",
            Value::Number((1.0 - a).clamp(0.0, 1.0).into()),
        );
    }
    if m.alpha_mode() == AlphaMode::Mask {
        let cutoff = m.alpha_cutoff().unwrap_or(0.5).clamp(0.001, 1.0);
        set("AlphaCutoff", Value::Number(cutoff.into()));
    }
    if m.occlusion_texture().is_some() {
        warn.once("occlusion", || {
            "Occlusion textures (baked shadows) are not supported yet and are skipped".into()
        });
    }
    if m.double_sided() {
        set("DoubleSided", Value::Bool(true));
    }
    let color_map = match pbr.base_color_texture() {
        Some(t) => Some(image(t.texture(), true, opaque)?),
        None => None,
    };
    let mut normal_map = None;
    if m.unlit() {
        set("Unlit", Value::Bool(true));
    } else {
        if let Some(t) = pbr.metallic_roughness_texture() {
            set("SurfaceMap", image(t.texture(), false, false)?);
        }
        if let Some(t) = m.normal_texture() {
            if t.scale() != 1.0 {
                warn.once("normal-scale", || {
                    "Normal map strength (scale) is not supported yet and is treated as 1".into()
                });
            }
            normal_map = Some(image(t.texture(), false, false)?);
        }
        let glow = Vec3::from(m.emissive_factor());
        if glow.max_element() > 0.0 {
            set("Emissive", Value::Color3(srgb(glow)));
            let strength = m.emissive_strength().unwrap_or(1.0).max(0.0);
            set("EmissiveStrength", Value::Number(strength.into()));
            if let Some(t) = m.emissive_texture() {
                set("EmissiveMap", image(t.texture(), true, false)?);
            }
        }
    }
    if color_map.is_none() && normal_map.is_none() {
        return Ok(());
    }
    let skin = dom.create("SurfaceAppearance");
    if let Some(map) = color_map {
        dom.set(skin, "ColorMap", map);
        dom.set(skin, "Color", Value::Color3(base));
        // The default is Overlay, which stacks the texture on top of the part color.
        dom.set(skin, "AlphaMode", enum_value("AlphaMode", "Transparency"));
    }
    if let Some(map) = normal_map {
        dom.set(skin, "NormalMap", map);
    }
    dom.set_parent(skin, Some(part))
}

fn texture(
    source: &Source,
    t: &gltf::Texture,
    srgb: bool,
    opaque: bool,
    assets: &mut Assets,
) -> Result<AssetKey> {
    let image = t.source();
    let index = image.index();
    let kind = if srgb { "" } else { ":data" };
    let key: AssetKey = format!("{}#image{index}{kind}", source.key).into();
    if !assets.images.contains_key(&key) {
        let what = format!("{index} ({})", image.name().unwrap_or("unnamed"));
        // `Image::source` panics when `uri` or `mimeType` is missing.
        let json = &source.doc.as_json().images[index];
        let view = json.buffer_view.as_ref();
        let data = match (
            view.and_then(|v| source.doc.views().nth(v.value())),
            &json.uri,
        ) {
            (Some(view), _) => picture::decode(source.view(&view)?, srgb, &what)?,
            (None, Some(uri)) => picture::decode(&source.fetch(uri)?, srgb, &what)?,
            (None, None) => return Err(Error::new(format!("image {what} has no content"))),
        };
        assets.images.insert(key.clone(), data.into());
    }
    let clear = |i: &ImageData| i.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255);
    let full = assets.images[&key].clone();
    if !opaque || !clear(&full) {
        return Ok(key);
    }
    // An OPAQUE material must ignore the texture's alpha.
    let solid: AssetKey = format!("{key}:opaque").into();
    assets.images.entry(solid.clone()).or_insert_with(|| {
        let mut image = (*full).clone();
        for p in image.rgba.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        image.into()
    });
    Ok(solid)
}
