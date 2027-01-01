// Prepended to the scene shaders. A test in shaders.rs matches the struct layouts with Rust.
const PI = 3.14159265;
const TILES = vec2f(32.0, 18.0);

struct Frame {
    view_proj: mat4x4f,
    light_view_proj: array<mat4x4f, 2>,
    camera: vec4f,         // xyz position, w near
    right: vec4f,          // xyz times tan of half the horizontal angle, w far
    up: vec4f,             // xyz times tan of half the vertical angle
    forward: vec4f,
    viewport: vec4f,       // width, height, their reciprocals
    sun_direction: vec4f,  // w = number of active shadow cascades
    sun_color: vec4f,
    shadow: vec4f,         // distance limits of cascades 0 and 1, texel sizes of cascades 0 and 1 (studs)
    ambient: vec4f,
    sky_top: vec4f,        // w = stars
    sky_horizon: vec4f,
    fog: vec4f,            // w = density
    lights: vec4u,         // x = bit words per tile, y = number of lights
    effects: vec4f,        // ambient occlusion, reflections
}

struct Instance {
    row_x: vec4f,
    row_y: vec4f,
    row_z: vec4f,
    color: vec4f,
    emissive: vec4f,       // w = alpha_cutoff
    surface: vec4f,        // roughness, metalness, UV offset
    outline: vec4f,
    fill: vec4f,
    uv: vec4f,             // UV matrix by column
    info: vec4u,           // first bone, pattern, flags
}

struct Affine { x: vec4f, y: vec4f, z: vec4f }

struct Light {
    position: vec4f,       // w = range
    color: vec4f,          // w = cone cosine
    direction: vec4f,
    // First shadow map + 1 (negative = six cube faces, 0 = none), tan of half its view, beam.
    extra: vec4f,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> bones: array<Affine>;
@group(0) @binding(3) var<storage, read> lights: array<Light>;
@group(0) @binding(4) var<storage, read> tiles: array<u32>;

// Integer hash: the result is the same on every GPU.
fn hash(p: vec3i) -> f32 {
    let u = bitcast<vec3u>(p);
    var h = (u.x * 0x8da6b343u) ^ (u.y * 0xd8163841u) ^ (u.z * 0xcb1ab31fu);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 16777216.0;
}

fn sky_gradient(y: f32) -> vec3f {
    let up = mix(frame.sky_horizon.rgb, frame.sky_top.rgb, sqrt(clamp(y, 0.0, 1.0)));
    return mix(up, frame.sky_horizon.rgb * 0.45, smoothstep(0.0, 0.35, -y));
}

// Ambient follows the hue of the sky but its brightness still comes from `ambient`, so dark rooms
// stay dark.
fn ambient_light(n: vec3f) -> vec3f {
    let sky = mix(frame.sky_horizon.rgb * 0.7, frame.sky_top.rgb, n.y * 0.5 + 0.5);
    let tint = sky / max(luma(sky), 1e-4);
    let level = 0.75 + 0.25 * n.y;
    return frame.ambient.rgb * level * mix(vec3f(1.0), min(tint, vec3f(2.0)), 0.35);
}

fn fog_amount(distance: f32) -> f32 { return 1.0 - exp(-frame.fog.w * distance); }

// The direction to the light (xyz) and a falloff that is exactly zero at the end of its range (w).
fn light_at(light: Light, position: vec3f) -> vec4f {
    let to = light.position.xyz - position;
    let d2 = dot(to, to);
    let x = d2 / (light.position.w * light.position.w);
    if x >= 1.0 { return vec4f(0.0, 1.0, 0.0, 0.0); }
    let l = to / sqrt(max(d2, 1e-8));
    var fade = (1.0 - x) * (1.0 - x) / (1.0 + 4.0 * x);
    if light.color.w > -1.0 {
        let inner = mix(light.color.w, 1.0, 0.25) + 1e-4;
        fade *= smoothstep(light.color.w, inner, dot(-l, light.direction.xyz));
    }
    return vec4f(l, fade);
}
