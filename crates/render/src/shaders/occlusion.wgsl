// Half-size ambient occlusion from depth. The result holds x = open share of the sky, y = distance.
@group(1) @binding(0) var half_depth: texture_depth_2d;
@group(1) @binding(1) var noisy: texture_2d<f32>;

const RADIUS = 1.4;   // studs
const COUNT = 14;

fn distance_at(pixel: vec2i) -> f32 {
    let last = vec2i(textureDimensions(half_depth)) - 1;
    let z = textureLoad(half_depth, clamp(pixel, vec2i(0), last), 0);
    let near = frame.camera.w;
    let far = frame.right.w;
    return far / (z * (far - near) / near + 1.0);
}

// View space: x to the right, y up, z forward.
fn place(pixel: vec2i, depth: f32) -> vec3f {
    let uv = (vec2f(pixel) + 0.5) / vec2f(textureDimensions(half_depth));
    let slope = vec2f(length(frame.right.xyz), length(frame.up.xyz));
    return vec3f((uv * 2.0 - 1.0) * vec2f(1.0, -1.0) * slope * depth, depth);
}

// The flatter side, so that normals at an edge come from the object itself.
fn along(pixel: vec2i, step: vec2i, here: vec3f) -> vec3f {
    let a = place(pixel + step, distance_at(pixel + step)) - here;
    let b = here - place(pixel - step, distance_at(pixel - step));
    return select(b, a, abs(a.z) < abs(b.z));
}

@fragment fn fs_occlusion(in: Quad) -> @location(0) vec4f {
    let pixel = vec2i(in.clip.xy);
    let depth = distance_at(pixel);
    let here = place(pixel, depth);
    let n = normalize(cross(along(pixel, vec2i(1, 0), here), along(pixel, vec2i(0, 1), here)));
    let height = f32(textureDimensions(half_depth).y);
    let radius = min(RADIUS / (length(frame.up.xyz) * depth) * 0.5 * height, 0.2 * height);
    // A 4x4 pattern of turned spirals; the blur averages exactly one pattern.
    let turn = f32((pixel.x & 3) * 4 + ((pixel.x * 2 + pixel.y) & 3)) / 16.0;
    var sum = 0.0;
    for (var i = 0; i < COUNT; i++) {
        let share = (f32(i) + 0.5 + 0.5 * turn) / f32(COUNT);
        let angle = (f32(i) * 0.381966 + turn) * 2.0 * PI;
        let at = pixel + vec2i(round(vec2f(cos(angle), sin(angle)) * max(share * radius, 1.0)));
        let to = place(at, distance_at(at)) - here;
        let d2 = dot(to, to);
        let rise = dot(to, n) * inverseSqrt(max(d2, 1e-8));
        sum += max(rise - 0.12, 0.0) * saturate(1.0 - d2 / (RADIUS * RADIUS));
    }
    let open = saturate(1.0 - 2.4 * sum / f32(COUNT));
    return vec4f(open, depth, 0.0, 1.0);
}

@fragment fn fs_occlusion_blur(in: Quad) -> @location(0) vec4f {
    let pixel = vec2i(in.clip.xy);
    let last = vec2i(textureDimensions(noisy)) - 1;
    let here = textureLoad(noisy, pixel, 0);
    var sum = 0.0;
    var total = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let s = textureLoad(noisy, clamp(pixel + vec2i(x, y), vec2i(0), last), 0);
            let edge = select(1.0, 0.5, abs(x) == 2) * select(1.0, 0.5, abs(y) == 2);
            let w = edge * saturate(1.0 - abs(s.y - here.y) / (0.04 * here.y + 0.02)) + 1e-5;
            sum += s.x * w;
            total += w;
        }
    }
    return vec4f(sum / total, here.y, 0.0, 1.0);
}
