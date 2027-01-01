const SHADOW_SIZE = 2048.0;
const SHADOW_FAR = 250.0;
const LAMP_SIZE = 1024.0;
const LAMP_NEAR = 0.05;

@group(2) @binding(0) var shadow_map: texture_depth_2d_array;
@group(2) @binding(1) var shadow_sampler: sampler_comparison;
@group(2) @binding(2) var lamp_map: texture_depth_2d_array;
@group(2) @binding(3) var lamp_sampler: sampler_comparison;
// Half-size screen data: x = ambient occlusion, y = distance along the view direction.
@group(2) @binding(4) var occlusion_map: texture_2d<f32>;
@group(2) @binding(5) var half_depth: texture_depth_2d;
// The opaque scene in half size and smaller.
@group(2) @binding(6) var color_mips: texture_2d<f32>;
@group(2) @binding(7) var color_sampler: sampler;

// 5x5 PCF with 9 bilinear reads (tent weights, Castano's method): three places and weights per axis.
struct Tent { x: vec3f, y: vec3f, wx: vec3f, wy: vec3f }

// `uv` is in texels.
fn tent(uv: vec2f, size: f32) -> Tent {
    let base = floor(uv + 0.5);
    let s = uv + 0.5 - base;
    let o = (base - 0.5) / size;
    let w0 = 4.0 - 3.0 * s;
    let w2 = 1.0 + 3.0 * s;
    let a = o + ((3.0 - 2.0 * s) / w0 - 2.0) / size;
    let b = o + ((3.0 + s) / 7.0) / size;
    let d = o + (s / w2 + 2.0) / size;
    return Tent(vec3f(a.x, b.x, d.x), vec3f(a.y, b.y, d.y), vec3f(w0.x, 7.0, w2.x), vec3f(w0.y, 7.0, w2.y));
}

fn cascade_shadow(layer: i32, position: vec3f, n: vec3f) -> f32 {
    let texel = frame.shadow[2 + layer];
    let l = frame.sun_direction.xyz;
    let slope = 1.0 - saturate(dot(n, l));
    let p = position + n * texel * (1.0 + 2.0 * slope) + l * texel * 0.5;
    let c = frame.light_view_proj[layer] * vec4f(p, 1.0);
    let uv = (c.xy * vec2f(0.5, -0.5) + 0.5) * SHADOW_SIZE;
    let t = tent(uv, SHADOW_SIZE);
    var sum = 0.0;
    for (var y = 0; y < 3; y++) {
        for (var x = 0; x < 3; x++) {
            sum += t.wx[x] * t.wy[y] * textureSampleCompareLevel(shadow_map, shadow_sampler, vec2f(t.x[x], t.y[y]), layer, c.z);
        }
    }
    return sum / 144.0;
}

fn sun_shadow(position: vec3f, n: vec3f) -> f32 {
    let count = i32(frame.sun_direction.w);
    let depth = dot(position - frame.camera.xyz, frame.forward.xyz);
    if count == 0 || depth >= frame.shadow[count - 1] { return 1.0; }
    let layer = select(1, 0, depth < frame.shadow.x);
    // The last tenth of each cascade is blended into the next so the boundary is not visible.
    let blend = saturate((depth / frame.shadow[layer] - 0.9) * 10.0);
    let here = cascade_shadow(layer, position, n);
    let more = layer + 1 < count;
    // The last cascade contains all remaining scene content; only the shadow distance limit is
    // faded.
    if blend <= 0.0 || (!more && frame.shadow[layer] < SHADOW_FAR) { return here; }
    var next = 1.0;
    if more { next = cascade_shadow(layer + 1, position, n); }
    return mix(here, next, blend);
}

struct LampPoint { uv: vec2f, layer: i32, z: f32 }

// The place of a point on the shadow map of a lamp; `math::lamp_faces` draws with the same axes.
fn lamp_point(light: Light, from_lamp: vec3f) -> LampPoint {
    var layer = i32(abs(light.extra.x)) - 1;
    var f = light.direction.xyz;
    if light.extra.x < 0.0 {
        let a = abs(from_lamp);
        if a.x >= a.y && a.x >= a.z {
            f = vec3f(sign(from_lamp.x), 0.0, 0.0);
        } else if a.y >= a.z {
            f = vec3f(0.0, sign(from_lamp.y), 0.0);
            layer += 2;
        } else {
            f = vec3f(0.0, 0.0, sign(from_lamp.z));
            layer += 4;
        }
        layer += select(0, 1, f.x + f.y + f.z < 0.0);
    }
    let right = normalize(cross(f, select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(f.y) > 0.99)));
    let up = cross(right, f);
    let depth = max(dot(from_lamp, f), LAMP_NEAR);
    let far = max(light.position.w, LAMP_NEAR * 10.0);
    let at = vec2f(dot(from_lamp, right), -dot(from_lamp, up)) / (depth * light.extra.y);
    return LampPoint(at * 0.5 + 0.5, layer, LAMP_NEAR / (far - LAMP_NEAR) * (far / depth - 1.0));
}

// `l` = the direction to the lamp.
fn lamp_shadow(light: Light, position: vec3f, n: vec3f, l: vec3f) -> f32 {
    let facing = dot(n, l);
    if facing <= 0.0 { return 0.0; }
    let from_lamp = position - light.position.xyz;
    let texel = 2.0 * light.extra.y * length(from_lamp) / LAMP_SIZE;
    // At a grazing angle the wide kernel needs a larger offset along the normal.
    let p = lamp_point(light, from_lamp + n * texel * (1.0 + 2.0 * (1.0 - facing)) + l * texel * 0.5);
    let t = tent(p.uv * LAMP_SIZE, LAMP_SIZE);
    var sum = 0.0;
    for (var y = 0; y < 3; y++) {
        for (var x = 0; x < 3; x++) {
            sum += t.wx[x] * t.wy[y] * textureSampleCompareLevel(lamp_map, lamp_sampler, vec2f(t.x[x], t.y[y]), p.layer, p.z);
        }
    }
    return sum / 144.0;
}
