//! Lighting, Atmosphere, Sky, post-processing effects, and the camera.

use crate::space::{Warnings, at, turn, workspace};
use voidcam_core::glam::{Vec3, Vec4};
use voidcam_core::{Camera, Color3, Dom, Environment, Id, Post, Value};

fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn clock(dom: &Dom, id: Id) -> f32 {
    let from_text = || {
        let mut hours = 0.0;
        for (n, unit) in dom
            .text(id, "TimeOfDay")
            .split(':')
            .zip([1.0, 60.0, 3600.0])
        {
            hours += n.trim().parse::<f32>().ok()? / unit;
        }
        Some(hours)
    };
    match dom.prop(id, "ClockTime") {
        Some(Value::Number(n)) if n.is_finite() => (*n as f32).rem_euclid(24.0),
        _ => from_text()
            .filter(|h| h.is_finite())
            .unwrap_or(14.0)
            .rem_euclid(24.0),
    }
}

/// Sun direction: rises at +X at 6, peaks at 12, leaning toward +Z by latitude.
pub fn sun(clock: f32, latitude: f32) -> Vec3 {
    let (s, c) = (clock / 24.0 * std::f32::consts::TAU).sin_cos();
    let tilt = latitude.to_radians();
    Vec3::new(s, -c, 0.0) * tilt.cos() + Vec3::Z * tilt.sin()
}

/// A 0..1 attribute that switches on an effect; missing = off.
pub fn strength(dom: &Dom, id: Id, name: &str, warn: &mut Warnings) -> f32 {
    match dom.get(id).attributes.get(name) {
        None => 0.0,
        Some(Value::Number(n)) if n.is_finite() => n.clamp(0.0, 1.0) as f32,
        Some(_) => {
            warn.once(format!("The attribute {name} must be a number from 0 to 1"));
            0.0
        }
    }
}

pub fn environment(dom: &Dom, warn: &mut Warnings) -> Environment {
    let Some(id) = dom.child_of_class(dom.root(), "Lighting") else {
        return Environment::default();
    };
    let n = |name, d| {
        Some(dom.number(id, name, d))
            .filter(|v| v.is_finite())
            .unwrap_or(d)
    };
    let gray = Color3::new(0.5, 0.5, 0.5);
    let sun = sun(clock(dom, id), n("GeographicLatitude", 41.733));
    let day = step(-0.12, 0.2, sun.y);
    let dusk = step(-0.25, 0.0, sun.y) * (1.0 - step(0.05, 0.45, sun.y));
    let sky = dom.child_of_class(id, "Sky");

    let bright = n("Brightness", 2.0).max(0.0);
    let warm = Vec3::new(1.0, 0.52, 0.24).lerp(Vec3::new(1.0, 0.96, 0.9), step(0.0, 0.35, sun.y));
    let extra = dom
        .color(id, "ColorShift_Top", Color3::new(0.0, 0.0, 0.0))
        .linear();
    // Below the horizon the moon takes over; both dim first so shadows do not jump.
    let (direction, color) = if sun.y > -0.02 {
        (
            sun,
            (warm + extra) * bright * 1.3 * step(-0.02, 0.12, sun.y),
        )
    } else {
        (
            -sun,
            Vec3::new(0.55, 0.68, 1.0) * bright * 0.12 * step(0.02, 0.2, -sun.y),
        )
    };
    let ambient = dom
        .color(id, "OutdoorAmbient", gray)
        .linear()
        .max(dom.color(id, "Ambient", gray).linear());

    let blend = |noon: Vec3, dusky: Vec3, night: Vec3| night.lerp(noon, day).lerp(dusky, dusk);
    let mut horizon = blend(
        Vec3::new(0.55, 0.70, 0.90),
        Vec3::new(0.85, 0.42, 0.22),
        Vec3::new(0.012, 0.018, 0.04),
    );
    let mut top = blend(
        Vec3::new(0.10, 0.25, 0.60),
        Vec3::new(0.10, 0.13, 0.32),
        Vec3::new(0.002, 0.004, 0.014),
    );
    let light = 0.06 + 0.94 * day;

    let mut fog_color = dom
        .color(id, "FogColor", Color3::new(0.75, 0.75, 0.75))
        .linear();
    let (start, end) = (n("FogStart", 0.0).max(0.0), n("FogEnd", 100_000.0).max(0.1));
    // Roblox's linear fog is approximated by exponential fog that is nearly full at FogEnd.
    let mut fog_density = if end >= 90_000.0 {
        0.0
    } else {
        3.0 / (end + start.min(end))
    };
    if let Some(a) = dom.child_of_class(id, "Atmosphere") {
        let n = |name, d| {
            Some(dom.number(a, name, d))
                .filter(|v| v.is_finite())
                .unwrap_or(d)
        };
        let (density, haze) = (
            n("Density", 0.395).clamp(0.0, 1.0),
            n("Haze", 0.0).clamp(0.0, 10.0),
        );
        let tint = dom
            .color(a, "Color", Color3::new(0.784, 0.667, 0.424))
            .linear()
            * light;
        fog_density = 0.0095 * density * density + 0.0002 * haze;
        fog_color = tint.lerp(horizon, 0.35 * (1.0 - haze / 10.0));
        let thick = (density * 0.5 + haze * 0.08).min(1.0);
        horizon = horizon.lerp(tint, thick);
        top = top.lerp(tint, thick * 0.35);
        if n("Glare", 0.0) > 0.0 || n("Offset", 0.0) != 0.0 {
            warn.once("Atmosphere.Glare and Atmosphere.Offset have no effect yet");
        }
    }
    if let Some(s) = sky {
        let sides = [
            "SkyboxBk", "SkyboxDn", "SkyboxFt", "SkyboxLf", "SkyboxRt", "SkyboxUp",
        ];
        let custom = |t: &str| !t.is_empty() && !t.starts_with("rbxasset://");
        if sides.iter().any(|f| custom(dom.text(s, f))) {
            warn.once("Skybox images on Sky are not supported yet; the sky is drawn as a gradient based on ClockTime");
        }
    }
    let shown = sky.is_none_or(|s| dom.bool(s, "CelestialBodiesShown", true));
    let stars = sky
        .map_or(3000.0, |s| dom.number(s, "StarCount", 3000.0))
        .clamp(0.0, 5000.0)
        / 3000.0;
    Environment {
        sun_direction: direction,
        sun_color: color,
        ambient: ambient * 1.4 * (0.6 + 0.4 * day),
        sky_top: top,
        sky_horizon: horizon,
        stars: if shown {
            stars * (1.0 - step(-0.2, 0.02, sun.y))
        } else {
            0.0
        },
        fog_color,
        fog_density,
        shadows: dom.bool(id, "GlobalShadows", true),
        ambient_occlusion: strength(dom, id, "AmbientOcclusion", warn),
        reflections: strength(dom, id, "Reflections", warn),
    }
}

pub fn post(dom: &Dom, camera: Option<Id>, warn: &mut Warnings) -> Post {
    let lighting = dom.child_of_class(dom.root(), "Lighting");
    let mut p = Post::default();
    if let Some(l) = lighting {
        p.exposure = Some(dom.number(l, "ExposureCompensation", 0.0))
            .filter(|e| e.is_finite())
            .unwrap_or(0.0);
    }
    let mut bloom = 0.0f32;
    let mut focus = false;
    let owners = [lighting, camera].into_iter().flatten();
    for id in owners.flat_map(|o| dom.get(o).children.iter().copied()) {
        let class = dom.get(id).class.as_str();
        if !class.ends_with("Effect") || !dom.bool(id, "Enabled", true) {
            continue;
        }
        let n = |name, d| {
            Some(dom.number(id, name, d))
                .filter(|v| v.is_finite())
                .unwrap_or(d)
        };
        match class {
            "BloomEffect" => {
                let power = n("Intensity", 0.4).max(0.0);
                if power <= 0.0 {
                    continue;
                }
                // Several blooms: strengths are added, threshold and size follow the strongest.
                if power > bloom {
                    bloom = power;
                    p.bloom_threshold = n("Threshold", 0.95).max(0.0);
                    p.bloom_size = n("Size", 24.0).clamp(0.0, 56.0) / 480.0;
                }
                p.bloom_intensity += power;
            }
            "ColorCorrectionEffect" => {
                p.brightness += n("Brightness", 0.0);
                p.contrast += n("Contrast", 0.0);
                p.saturation += n("Saturation", 0.0);
                p.tint *= dom.color(id, "TintColor", Color3::WHITE).linear();
                p.vignette = (p.vignette + n("Vignette", 0.0)).clamp(0.0, 1.0);
            }
            "BlurEffect" => p.blur = p.blur.hypot(n("Size", 24.0).clamp(0.0, 56.0) / 1080.0),
            "DepthOfFieldEffect" if !focus => {
                focus = true;
                p.depth_of_field = Vec4::new(
                    n("FocusDistance", 0.05).max(0.0),
                    n("InFocusRadius", 10.0).max(0.0),
                    n("NearIntensity", 0.75).clamp(0.0, 1.0),
                    n("FarIntensity", 0.75).clamp(0.0, 1.0),
                );
            }
            "DepthOfFieldEffect" => {
                warn.once("Only one DepthOfFieldEffect is used; the others are ignored")
            }
            "SunRaysEffect" if n("Intensity", 0.25) > 0.0 => {
                warn.once("SunRaysEffect is not drawn yet; the sun only has its normal glow");
            }
            "SunRaysEffect" => {}
            other => warn.once(format!("{other} is not supported yet and has no effect")),
        }
    }
    p
}

pub fn camera(dom: &Dom) -> (Camera, Option<Id>) {
    let ws = workspace(dom);
    let id = ws.and_then(|w| {
        dom.reference(w, "CurrentCamera")
            .filter(|c| dom.get(*c).class == "Camera")
            .or_else(|| dom.child_of_class(w, "Camera"))
    });
    let mut c = Camera {
        far: 20_000.0,
        ..Camera::default()
    };
    if let Some(id) = id {
        let place = dom.cframe(id, "CFrame");
        if place.is_finite() {
            (c.position, c.rotation) = (at(&place), turn(&place));
        }
        let fov = dom.number(id, "FieldOfView", 70.0);
        c.fov = if fov.is_finite() {
            fov.clamp(1.0, 120.0)
        } else {
            70.0
        }
        .to_radians();
    }
    (c, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_follows_clock_and_latitude() {
        assert!((sun(12.0, 0.0) - Vec3::Y).length() < 1e-5);
        assert!((sun(6.0, 0.0) - Vec3::X).length() < 1e-5);
        assert!((sun(12.0, 30.0) - Vec3::new(0.0, 0.8660254, 0.5)).length() < 1e-5);
    }

    #[test]
    fn night_fog_and_effects() {
        let mut dom = Dom::default();
        let l = dom.service("Lighting");
        dom.set(l, "TimeOfDay", Value::String("00:30:00".into()));
        assert!((clock(&dom, l) - 0.5).abs() < 1e-5);
        dom.set(l, "ClockTime", Value::Number(0.0));
        dom.set(l, "FogEnd", Value::Number(300.0));
        let mut warn = Warnings::default();
        let e = environment(&dom, &mut warn);
        assert_eq!((e.ambient_occlusion, e.reflections), (0.0, 0.0));
        assert!(e.stars > 0.9 && e.sun_direction.y > 0.0 && e.sun_color.length() < 1.0);
        assert!((e.fog_density - 0.01).abs() < 1e-6);
        dom.set(l, "ClockTime", Value::Number(12.0));
        let attributes = &mut dom.get_mut(l).unwrap().attributes;
        attributes.insert("AmbientOcclusion".into(), Value::Number(0.6));
        attributes.insert("Reflections".into(), Value::Number(7.0));
        let noon = environment(&dom, &mut warn);
        assert_eq!((noon.ambient_occlusion, noon.reflections), (0.6, 1.0));
        assert!(noon.stars == 0.0 && noon.sun_color.length() > 2.0);
        for _ in 0..2 {
            let c = dom.create("ColorCorrectionEffect");
            dom.set(c, "Contrast", Value::Number(0.2));
            dom.set(c, "Vignette", Value::Number(0.3));
            dom.set_parent(c, Some(l)).unwrap();
        }
        let p = post(&dom, None, &mut warn);
        assert!((p.contrast - 0.4).abs() < 1e-6 && (p.vignette - 0.6).abs() < 1e-6);
    }
}
