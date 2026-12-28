const UNLIT = 1u;
const NORMAL_MAP = 2u;
const SKINNED = 4u;
const MIRRORED = 8u;
const SHADOW_SIZE = 2048.0;
const SHADOW_FAR = 250.0;

@group(1) @binding(0) var material_sampler: sampler;
@group(1) @binding(1) var color_map: texture_2d<f32>;
@group(1) @binding(2) var normal_map: texture_2d<f32>;
@group(1) @binding(3) var surface_map: texture_2d<f32>;
@group(1) @binding(4) var emissive_map: texture_2d<f32>;
@group(2) @binding(0) var shadow_map: texture_depth_2d_array;
@group(2) @binding(1) var shadow_sampler: sampler_comparison;

struct VertexIn {
    @location(0) position: vec3f,
    @location(1) normal: vec4f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
    @location(4) joints: vec4u,
    @location(5) weights: vec4f,
    @location(6) draw: u32,
}
struct VertexOut {
    // Layers on the same surface may use another pipeline; their depth must be exactly the same.
    @builtin(position) @invariant clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
    @location(4) object: vec3f,
    @location(5) object_normal: vec3f,
    @location(6) @interpolate(flat) draw: u32,
}
struct DepthOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) alpha: f32,
    @location(2) @interpolate(flat) draw: u32,
}

fn affine(v: VertexIn) -> Affine {
    let info = instances[v.draw].info;
    if (info.z & SKINNED) == 0u {
        return Affine(instances[v.draw].row_x, instances[v.draw].row_y, instances[v.draw].row_z);
    }
    let total = v.weights.x + v.weights.y + v.weights.z + v.weights.w;
    let w = select(v.weights / max(total, 1e-6), vec4f(1.0, 0.0, 0.0, 0.0), total < 1e-4);
    var m = Affine(vec4f(0.0), vec4f(0.0), vec4f(0.0));
    for (var i = 0; i < 4; i++) {
        if w[i] == 0.0 { continue; }
        let b = bones[info.x + v.joints[i]];
        m.x += b.x * w[i];
        m.y += b.y * w[i];
        m.z += b.z * w[i];
    }
    return m;
}

fn apply(m: Affine, p: vec3f) -> vec3f {
    let q = vec4f(p, 1.0);
    return vec3f(dot(m.x, q), dot(m.y, q), dot(m.z, q));
}

fn place_uv(draw: u32, uv: vec2f) -> vec2f {
    let m = instances[draw].uv;
    return m.xy * uv.x + m.zw * uv.y + instances[draw].surface.zw;
}

@vertex fn vs_main(v: VertexIn) -> VertexOut {
    let m = affine(v);
    var out: VertexOut;
    out.world = apply(m, v.position);
    out.clip = frame.view_proj * vec4f(out.world, 1.0);
    // Cofactor matrix: right for non-uniform scale without computing an inverse.
    let yz = cross(m.y.xyz, m.z.xyz);
    let n = vec3f(dot(yz, v.normal.xyz), dot(cross(m.z.xyz, m.x.xyz), v.normal.xyz), dot(cross(m.x.xyz, m.y.xyz), v.normal.xyz));
    out.normal = n * select(1.0, -1.0, dot(m.x.xyz, yz) < 0.0) / max(length(n), 1e-20);
    out.uv = place_uv(v.draw, v.uv);
    out.color = v.color;
    var scale = vec3f(1.0);
    if (instances[v.draw].info.z & SKINNED) == 0u {
        scale = max(sqrt(m.x.xyz * m.x.xyz + m.y.xyz * m.y.xyz + m.z.xyz * m.z.xyz), vec3f(1e-6));
    }
    out.object = v.position * scale;
    out.object_normal = v.normal.xyz / scale;
    out.draw = v.draw;
    return out;
}

@vertex fn vs_depth(v: VertexIn) -> DepthOut {
    return DepthOut(frame.view_proj * vec4f(apply(affine(v), v.position), 1.0), place_uv(v.draw, v.uv), v.color.a, v.draw);
}

@fragment fn fs_shadow(in: DepthOut) {
    let cutoff = instances[in.draw].emissive.w;
    let alpha = textureSample(color_map, material_sampler, in.uv).a * in.alpha;
    if alpha < select(0.5, cutoff, cutoff > 0.0) { discard; }
}

struct Mask { @location(0) fill: vec4f, @location(1) outline: vec4f }

// Alpha of the second target: 0 = empty, 0.5..1 = covered by a Highlight with outline alpha 0..1.
@fragment fn fs_mask(in: DepthOut) -> Mask {
    let alpha = textureSample(color_map, material_sampler, in.uv).a * in.alpha;
    if alpha <= max(instances[in.draw].emissive.w, 0.01) { discard; }
    let fill = instances[in.draw].fill;
    let outline = instances[in.draw].outline;
    return Mask(vec4f(encode_srgb(fill.rgb), fill.a), vec4f(encode_srgb(outline.rgb), 0.5 + 0.5 * outline.a));
}

fn compare(uv: vec2f, layer: i32, depth: f32) -> f32 {
    return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, layer, depth);
}

// 5x5 PCF with 9 bilinear reads (tent weights, Castano's method).
fn cascade_shadow(layer: i32, position: vec3f, n: vec3f) -> f32 {
    let texel = frame.shadow[2 + layer];
    let l = frame.sun_direction.xyz;
    let slope = 1.0 - saturate(dot(n, l));
    let p = position + n * texel * (1.0 + 2.0 * slope) + l * texel * 0.5;
    let c = frame.light_view_proj[layer] * vec4f(p, 1.0);
    let uv = (c.xy * vec2f(0.5, -0.5) + 0.5) * SHADOW_SIZE;
    let base = floor(uv + 0.5);
    let s = uv + 0.5 - base;
    let o = (base - 0.5) / SHADOW_SIZE;
    let w0 = 4.0 - 3.0 * s;
    let w2 = 1.0 + 3.0 * s;
    let a = ((3.0 - 2.0 * s) / w0 - 2.0) / SHADOW_SIZE;
    let b = ((3.0 + s) / 7.0) / SHADOW_SIZE;
    let d = (s / w2 + 2.0) / SHADOW_SIZE;
    let z = c.z;
    var sum = w0.x * w0.y * compare(o + a, layer, z);
    sum += 7.0 * w0.y * compare(o + vec2f(b.x, a.y), layer, z);
    sum += w2.x * w0.y * compare(o + vec2f(d.x, a.y), layer, z);
    sum += w0.x * 7.0 * compare(o + vec2f(a.x, b.y), layer, z);
    sum += 49.0 * compare(o + b, layer, z);
    sum += w2.x * 7.0 * compare(o + vec2f(d.x, b.y), layer, z);
    sum += w0.x * w2.y * compare(o + vec2f(a.x, d.y), layer, z);
    sum += 7.0 * w2.y * compare(o + vec2f(b.x, d.y), layer, z);
    sum += w2.x * w2.y * compare(o + d, layer, z);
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

struct Surface { n: vec3f, v: vec3f, ndv: f32, diffuse: vec3f, f0: vec3f, roughness: f32 }
struct Lit { diffuse: vec3f, specular: vec3f }

// GGX + correlated Smith + Schlick, already multiplied by N.L. Diffuse is not divided by PI yet.
fn shade(s: Surface, l: vec3f) -> Lit {
    let ndl = saturate(dot(s.n, l));
    if ndl <= 0.0 { return Lit(vec3f(0.0), vec3f(0.0)); }
    let h = normalize(l + s.v);
    let ndh = saturate(dot(s.n, h));
    let a = s.roughness * s.roughness;
    let a2 = a * a;
    let q = ndh * ndh * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * q * q);
    let g = 0.5 / (ndl * sqrt(s.ndv * s.ndv * (1.0 - a2) + a2) + s.ndv * sqrt(ndl * ndl * (1.0 - a2) + a2));
    let f = s.f0 + (1.0 - s.f0) * pow(1.0 - saturate(dot(s.v, h)), 5.0);
    return Lit(s.diffuse * (1.0 - f) * ndl, f * d * g * ndl);
}

// Karis's analytic approximation of the environment BRDF integral.
fn environment(s: Surface) -> vec3f {
    let r = s.roughness * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
    let k = min(r.x * r.x, exp2(-9.28 * s.ndv)) * r.x + r.y;
    let ab = vec2f(-1.04, 1.04) * k + r.zw;
    let dir = reflect(-s.v, s.n);
    let blurred = mix(frame.sky_horizon.rgb * 0.6, frame.sky_top.rgb, s.n.y * 0.5 + 0.5);
    let sky = mix(sky_gradient(dir.y), blurred, s.roughness * s.roughness);
    return sky * (s.f0 * ab.x + ab.y);
}

// Two separate pipelines: plain objects do not pay for the pattern code.
@fragment fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade_pixel(in, front, Pattern(vec3f(1.0), 0.0, 0.0));
}

@fragment fn fs_pattern(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let width = length(fwidth(in.object));
    let n = normalize(in.object_normal + vec3f(0.0, 1e-8, 0.0));
    return shade_pixel(in, front, pattern(instances[in.draw].info.y, in.object, n, width));
}

fn shade_pixel(in: VertexOut, front: bool, look: Pattern) -> vec4f {
    // All screen derivatives are computed first, before any branching.
    let dx = dpdx(in.world);
    let dy = dpdy(in.world);
    let ux = dpdx(in.uv);
    let uy = dpdy(in.uv);
    var base = textureSample(color_map, material_sampler, in.uv) * instances[in.draw].color * in.color;
    let normal_texel = textureSample(normal_map, material_sampler, in.uv).xyz * 2.0 - 1.0;
    let surface_texel = textureSample(surface_map, material_sampler, in.uv);
    let emissive_texel = textureSample(emissive_map, material_sampler, in.uv).rgb;
    let info = instances[in.draw].info;

    let hx = dpdx(look.height);
    let hy = dpdy(look.height);

    var n = in.normal / max(length(in.normal), 1e-6);
    let nx = dpdx(n);
    let ny = dpdy(n);

    let cutoff = instances[in.draw].emissive.w;
    if base.a < cutoff { discard; }
    // Whatever passes counts as whole (glTF MASK); leftover edge alpha would darken it.
    if cutoff > 0.0 { base.a = instances[in.draw].color.a; }
    let facing = front != ((info.z & MIRRORED) != 0u);
    if !facing { n = -n; }
    let geometric = n;
    let to_camera = frame.camera.xyz - in.world;
    let distance = length(to_camera);
    let v = to_camera / max(distance, 1e-6);

    // A tangent frame from screen derivatives (Mikkelsen/Schuler); the sign of the determinant
    // cancels the direction of the screen axes.
    let r1 = cross(dy, n);
    let r2 = cross(n, dx);
    let det = dot(dx, r1);
    if (info.z & NORMAL_MAP) != 0u {
        let t = (r1 * ux.x + r2 * uy.x) * sign(det);
        let b = (r1 * ux.y + r2 * uy.y) * sign(det);
        let longest = max(dot(t, t), dot(b, b));
        // Green points up (OpenGL) while V points down, so the bitangent is flipped.
        if longest > 0.0 {
            n = normalize((t * normal_texel.x - b * normal_texel.y) * inverseSqrt(longest) + n * max(normal_texel.z, 0.05));
        }
    }
    if info.y != 0u && det != 0.0 {
        n = normalize(abs(det) * n - sign(det) * (hx * r1 + hy * r2));
    }

    let albedo = base.rgb * look.tint;
    let emissive = instances[in.draw].emissive.rgb * emissive_texel;
    let fog = fog_amount(distance);
    if (info.z & UNLIT) != 0u {
        let c = (albedo + emissive) * base.a;
        return vec4f(min(mix(c, frame.fog.rgb * base.a, fog), vec3f(20000.0)), base.a);
    }

    var s: Surface;
    s.n = n;
    s.v = v;
    s.ndv = max(dot(n, v), 1e-3);
    let metal = saturate(instances[in.draw].surface.y * surface_texel.b);
    s.diffuse = albedo * (1.0 - metal);
    s.f0 = mix(vec3f(0.04), albedo, metal);
    // Surface curvature smaller than a pixel is turned into roughness so highlights do not flicker.
    let rough = clamp(instances[in.draw].surface.x * surface_texel.g + look.rough, 0.045, 1.0);
    let variance = min(0.5 * (dot(nx, nx) + dot(ny, ny)), 0.18);
    s.roughness = sqrt(sqrt(saturate(rough * rough * rough * rough + variance)));

    var diffuse = s.diffuse * ambient_light(n);
    var specular = environment(s);
    if any(frame.sun_color.rgb > vec3f(0.0)) && dot(geometric, frame.sun_direction.xyz) > 0.0 {
        let lit = shade(s, frame.sun_direction.xyz);
        let color = frame.sun_color.rgb * sun_shadow(in.world, geometric);
        diffuse += lit.diffuse * color / PI;
        specular += lit.specular * color;
    }
    let tile = vec2u(clamp(in.clip.xy * frame.viewport.zw * TILES, vec2f(0.0), TILES - 1.0));
    let first = (tile.y * u32(TILES.x) + tile.x) * frame.lights.x;
    for (var word = 0u; word < frame.lights.x; word++) {
        var bits = tiles[first + word];
        while bits != 0u {
            let index = word * 32u + firstTrailingBit(bits);
            bits &= bits - 1u;
            let light = lights[index];
            let at = light_at(light, in.world);
            if at.w <= 0.0 { continue; }
            let lit = shade(s, at.xyz);
            diffuse += lit.diffuse * light.color.rgb * at.w;
            specular += lit.specular * light.color.rgb * at.w * PI;
        }
    }
    // Premultiplied alpha. Highlights stay at full strength on glass (material alpha), but vanish
    // in texture holes and when an object fades out completely.
    let solid = instances[in.draw].color.a;
    let shine = saturate(base.a / max(solid, 1e-4)) * saturate(solid * 4.0);
    let color = (diffuse + emissive) * base.a + specular * shine;
    return vec4f(min(mix(color, frame.fog.rgb * base.a, fog), vec3f(20000.0)), base.a);
}
