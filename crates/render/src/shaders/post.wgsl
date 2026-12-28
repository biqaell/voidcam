// Every step uses the same group; the meaning of `p` is written at each function and filled in by
// post.rs.
struct Params { p: array<vec4f, 8> }
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var tex0: texture_2d<f32>;
@group(0) @binding(3) var tex1: texture_2d<f32>;
@group(0) @binding(4) var tex2: texture_2d<f32>;
@group(0) @binding(5) var tex3: texture_2d<f32>;

fn read(uv: vec2f) -> vec3f { return textureSampleLevel(tex0, linear_sampler, uv, 0.0).rgb; }

@fragment fn fs_copy(in: Quad) -> @location(0) vec4f {
    return textureLoad(tex0, vec2i(in.clip.xy), 0);
}

// 13-tap downsample (Jimenez).
@fragment fn fs_down(in: Quad) -> @location(0) vec4f {
    let t = 1.0 / vec2f(textureDimensions(tex0));
    var sum = read(in.uv) * 0.125;
    for (var y = -1; y <= 1; y += 2) {
        for (var x = -1; x <= 1; x += 2) {
            let o = vec2f(f32(x), f32(y));
            sum += read(in.uv + o * t) * 0.125;
            sum += read(in.uv + o * t * 2.0) * 0.03125;
        }
        sum += read(in.uv + vec2f(f32(y) * 2.0, 0.0) * t) * 0.0625;
        sum += read(in.uv + vec2f(0.0, f32(y) * 2.0) * t) * 0.0625;
    }
    return vec4f(sum, 1.0);
}

// p0 = (exposure, threshold). The Karis average restrains very bright points so the bloom does not
// flicker.
@fragment fn fs_bloom_start(in: Quad) -> @location(0) vec4f {
    let t = 1.0 / vec2f(textureDimensions(tex0));
    let threshold = params.p[0].y;
    let knee = threshold * 0.5 + 1e-4;
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2f(f32(i & 1), f32(i >> 1u)) * 2.0 - 1.0;
        var c = read(in.uv + o * t) * params.p[0].x;
        let peak = max(c.r, max(c.g, c.b));
        let soft = clamp(peak - threshold + knee, 0.0, 2.0 * knee);
        c *= max(peak - threshold, soft * soft / (4.0 * knee)) / max(peak, 1e-4);
        let w = 1.0 / (1.0 + luma(c));
        sum += c * w;
        total += w;
    }
    return vec4f(sum / total, 1.0);
}

// Upsample with a 3x3 tent.
@fragment fn fs_up(in: Quad) -> @location(0) vec4f {
    let t = 1.0 / vec2f(textureDimensions(tex0));
    var sum = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            sum += read(in.uv + vec2f(f32(x), f32(y)) * t) * f32((2 - abs(x)) * (2 - abs(y))) / 16.0;
        }
    }
    return vec4f(sum, 1.0);
}

// p0 = (uv step, texel radius).
@fragment fn fs_gauss(in: Quad) -> @location(0) vec4f {
    let radius = max(params.p[0].z, 0.01);
    let count = i32(ceil(radius));
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = -count; i <= count; i++) {
        let x = f32(i) / radius;
        let w = exp(-2.0 * x * x);
        sum += read(in.uv + params.p[0].xy * f32(i)) * w;
        total += w;
    }
    return vec4f(sum / total, 1.0);
}

// ACES (RRT + ODT), Stephen Hill's approximation.
fn aces(color: vec3f) -> vec3f {
    let c = color / 0.6;
    let a = vec3f(
        dot(c, vec3f(0.59719, 0.35458, 0.04823)),
        dot(c, vec3f(0.07600, 0.90834, 0.01566)),
        dot(c, vec3f(0.02840, 0.13383, 0.83777)));
    let b = (a * (a + 0.0245786) - 0.000090537) / (a * (0.983729 * a + 0.4329510) + 0.238081);
    return saturate(vec3f(
        dot(b, vec3f(1.60475, -0.53108, -0.07367)),
        dot(b, vec3f(-0.10208, 1.10813, -0.00605)),
        dot(b, vec3f(-0.00327, -0.07276, 1.07602))));
}

fn highlight(color: vec3f, pixel: vec2i, radius: f32) -> vec3f {
    let here = textureLoad(tex3, pixel, 0);
    if here.a > 0.25 {
        let fill = textureLoad(tex2, pixel, 0);
        return mix(color, fill.rgb, fill.a);
    }
    let last = vec2i(textureDimensions(tex3)) - 1;
    var sum = vec4f(0.0);
    var count = 0.0;
    for (var i = 0; i < 24; i++) {
        let angle = f32(i) * 0.785398 + f32(i / 8) * 0.2618;
        let r = radius * f32(i / 8 + 1) / 3.0;
        let at = pixel + vec2i(round(vec2f(cos(angle), sin(angle)) * r));
        let s = textureLoad(tex3, clamp(at, vec2i(0), last), 0);
        if s.a > 0.25 {
            sum += vec4f(s.rgb, saturate(s.a * 2.0 - 1.0));
            count += 1.0;
        }
    }
    if count == 0.0 { return color; }
    return mix(color, sum.rgb / count, sum.a / count * smoothstep(0.0, 5.0, count));
}

// p0 = (exposure, bloom, vignette, outline radius in pixels; 0 = no Highlight) p1 = (brightness,
// contrast, saturation), p2 = tint in sRGB, p3 = reciprocal of the screen size
@fragment fn fs_tonemap(in: Quad) -> @location(0) vec4f {
    let pixel = vec2i(in.clip.xy);
    var c = textureLoad(tex0, pixel, 0).rgb * params.p[0].x;
    if params.p[0].y > 0.0 {
        c += textureSampleLevel(tex1, linear_sampler, in.uv, 0.0).rgb * params.p[0].y;
    }
    var o = encode_srgb(aces(c));
    if params.p[0].w > 0.0 { o = highlight(o, pixel, params.p[0].w); }
    // Computed like ColorCorrectionEffect: a contrast below -1 inverts colors by itself.
    let grade = params.p[1];
    o = (o + grade.x - 0.5) * (1.0 + grade.y) + 0.5;
    o = mix(vec3f(luma(o)), o, 1.0 + grade.z) * params.p[2].rgb;
    let away = length((in.uv - 0.5) * vec2f(1.0, 0.9)) * 1.4142;
    o *= 1.0 - saturate(params.p[0].z) * smoothstep(0.35, 1.05, away);
    // Fixed noise of one color level so that sky gradients do not band.
    let grain = fract(52.9829189 * fract(dot(in.clip.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
    return vec4f(saturate(saturate(o) + grain / 255.0), 1.0);
}
