const UNLIT = 1u;
const NORMAL_MAP = 2u;
const SKINNED = 4u;
const MIRRORED = 8u;

// Switched on by `shaders::mesh`; without them the shader pays nothing.
const LAMP_SHADOWS = false;
const OCCLUSION = false;
const REFLECTIONS = false;

@group(1) @binding(0) var material_sampler: sampler;
@group(1) @binding(1) var color_map: texture_2d<f32>;
@group(1) @binding(2) var normal_map: texture_2d<f32>;
@group(1) @binding(3) var surface_map: texture_2d<f32>;
@group(1) @binding(4) var emissive_map: texture_2d<f32>;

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
fn environment_brdf(s: Surface) -> vec3f {
    let r = s.roughness * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
    let k = min(r.x * r.x, exp2(-9.28 * s.ndv)) * r.x + r.y;
    let ab = vec2f(-1.04, 1.04) * k + r.zw;
    return s.f0 * ab.x + ab.y;
}

fn sky_reflection(s: Surface) -> vec3f {
    let dir = reflect(-s.v, s.n);
    let blurred = mix(frame.sky_horizon.rgb * 0.6, frame.sky_top.rgb, s.n.y * 0.5 + 0.5);
    return mix(sky_gradient(dir.y), blurred, s.roughness * s.roughness);
}

fn view_depth(p: vec3f) -> f32 { return dot(p - frame.camera.xyz, frame.forward.xyz); }

// Reads the half-size occlusion only from texels on the same surface, so nothing bleeds over edges.
fn ambient_occlusion(clip: vec4f, world: vec3f) -> f32 {
    let depth = view_depth(world);
    let last = vec2i(textureDimensions(occlusion_map)) - 1;
    let at = clip.xy * 0.5 - 0.5;
    let base = floor(at);
    let f = at - base;
    var sum = 1e-4;
    var total = 1e-4;
    for (var i = 0; i < 4; i++) {
        let o = vec2i(i & 1, i >> 1u);
        let texel = textureLoad(occlusion_map, clamp(vec2i(base) + o, vec2i(0), last), 0);
        let near = mix(1.0 - f, f, vec2f(o));
        let w = (near.x * near.y + 0.01) * saturate(1.0 - abs(texel.y - depth) / (0.05 * depth + 0.05));
        sum += texel.x * w;
        total += w;
    }
    return mix(1.0, sum / total, frame.effects.x);
}

// How far a ray (screen position and 1 / distance) is behind the surface seen there.
fn mirror_gap(ray: vec3f) -> f32 {
    let size = vec2f(textureDimensions(half_depth));
    let pixel = vec2i((ray.xy * vec2f(0.5, -0.5) + 0.5) * size);
    let z = textureLoad(half_depth, clamp(pixel, vec2i(0), vec2i(size) - 1), 0);
    let near = frame.camera.w;
    let far = frame.right.w;
    let scene = far / (z * (far - near) / near + 1.0);
    return 1.0 / ray.z - scene * 1.002 - 0.01;
}

const MIRROR_STEPS = 64;
const MIRROR_REACH = 120.0;
const MIRROR_ROUGH = 0.35;

// What a smooth surface mirrors from the screen (rgb) and how much it can be trusted (w).
fn mirrored(s: Surface, rough: f32, world: vec3f, pixel: vec2f) -> vec4f {
    let near = frame.camera.w;
    let r = reflect(-s.v, s.n);
    let toward = dot(r, frame.forward.xyz);
    // Reflections of what is behind the camera do not exist on the screen.
    let trust = frame.effects.y * (1.0 - smoothstep(0.7 * MIRROR_ROUGH, MIRROR_ROUGH, rough)) * smoothstep(-0.7, -0.2, toward);
    let start = world + s.n * 0.01 * (1.0 + 0.1 * view_depth(world));
    var reach = MIRROR_REACH;
    if toward < 0.0 { reach = min(reach, (view_depth(start) - 2.0 * near) / -toward); }
    let c0 = frame.view_proj * vec4f(start, 1.0);
    let c1 = frame.view_proj * vec4f(start + r * max(reach, 0.0), 1.0);
    let origin = vec3f(c0.xy, 1.0) / c0.w;
    let line = vec3f(c1.xy, 1.0) / c1.w - origin;
    let border = (sign(line.xy) - origin.xy) / select(line.xy, vec2f(1e-9), abs(line.xy) < vec2f(1e-9));
    let end = clamp(min(border.x, border.y), 0.0, 1.0);

    let size = vec2f(textureDimensions(half_depth));
    let length_px = length(line.xy * end * size) * 0.5;
    let count = i32(clamp(length_px * 0.5, 0.0, f32(MIRROR_STEPS)));
    // Fixed noise turns stripes from the large steps into fine grain, then refining removes it.
    let noise = fract(52.9829189 * fract(dot(floor(pixel), vec2f(0.06711056, 0.00583715))));
    var low = 0.0;
    var high = 0.0;
    var in_front = true;
    var sure = 0.0;
    for (var i = 0; i < count && trust > 0.0; i++) {
        let next = end * (f32(i) + 0.3 + 0.7 * noise) / f32(count);
        let front = mirror_gap(origin + line * next) <= 0.0;
        if in_front && !front {
            low = high;
            var far_side = next;
            for (var k = 0; k < 6; k++) {
                let middle = 0.5 * (low + far_side);
                if mirror_gap(origin + line * middle) > 0.0 { far_side = middle; } else { low = middle; }
            }
            // A large gap means the ray passes behind this object: go on until it comes out.
            let gap = mirror_gap(origin + line * far_side) * (origin.z + line.z * far_side);
            sure = 1.0 - smoothstep(0.02, 0.06, gap);
            if sure > 0.0 {
                high = far_side;
                break;
            }
        }
        in_front = front;
        high = next;
    }
    if sure <= 0.0 { return vec4f(0.0); }
    let hit = (origin.xy + line.xy * high) * vec2f(0.5, -0.5) + 0.5;
    // The cone of a rough reflection widens with distance.
    let lod = log2(1.0 + 1.5 * rough * rough * length_px * high / max(end, 1e-6));
    let color = textureSampleLevel(color_mips, color_sampler, hit, lod).rgb;
    let side = min(hit, 1.0 - hit);
    return vec4f(color, trust * sure * smoothstep(0.0, 0.08, min(side.x, side.y)));
}

fn mirror(s: Surface, rough: f32, world: vec3f, pixel: vec2f) -> vec3f {
    if rough >= MIRROR_ROUGH { return vec3f(0.0); }
    let seen = mirrored(s, rough, world, pixel);
    return (seen.rgb - sky_reflection(s)) * environment_brdf(s) * seen.w;
}

// Two separate pipelines: plain objects do not pay for the pattern code.
@fragment fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade_pixel(in, front, Pattern(vec3f(1.0), 0.0, 0.0), false);
}

@fragment fn fs_pattern(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade_pixel(in, front, pattern_at(in), false);
}

// Added on top of an opaque smooth surface: the screen reflection minus the sky already drawn there.
@fragment fn fs_gloss(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade_pixel(in, front, Pattern(vec3f(1.0), 0.0, 0.0), true);
}

@fragment fn fs_gloss_pattern(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade_pixel(in, front, pattern_at(in), true);
}

fn pattern_at(in: VertexOut) -> Pattern {
    let width = length(fwidth(in.object));
    let n = normalize(in.object_normal + vec3f(0.0, 1e-8, 0.0));
    return pattern(instances[in.draw].info.y, in.object, n, width);
}

fn shade_pixel(in: VertexOut, front: bool, look: Pattern, gloss_only: bool) -> vec4f {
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
        if gloss_only { return vec4f(0.0); }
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

    var occlusion = 1.0;
    if OCCLUSION { occlusion = ambient_occlusion(in.clip, in.world); }
    if gloss_only { return vec4f(mirror(s, rough, in.world, in.clip.xy) * (occlusion * (1.0 - fog)), 0.0); }

    var diffuse = s.diffuse * ambient_light(n);
    var specular = sky_reflection(s) * environment_brdf(s);
    if REFLECTIONS { specular += mirror(s, rough, in.world, in.clip.xy); }
    if OCCLUSION {
        diffuse *= occlusion;
        specular *= occlusion;
    }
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
            var at = light_at(light, in.world);
            if at.w <= 0.0 { continue; }
            if LAMP_SHADOWS && light.extra.x != 0.0 { at.w *= lamp_shadow(light, in.world, geometric, at.xyz); }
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
