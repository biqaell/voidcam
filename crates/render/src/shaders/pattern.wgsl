// Procedural surface patterns. `width` = pixel width in studs; detail smaller than that is faded so
// it does not flicker when the camera moves.
struct Pattern { tint: vec3f, height: f32, rough: f32 }

fn noise(p: vec3f) -> f32 {
    let i = vec3i(floor(p));
    let f = fract(p);
    let k = f * f * (3.0 - 2.0 * f);
    let a = mix(hash(i), hash(i + vec3i(1, 0, 0)), k.x);
    let b = mix(hash(i + vec3i(0, 1, 0)), hash(i + vec3i(1, 1, 0)), k.x);
    let c = mix(hash(i + vec3i(0, 0, 1)), hash(i + vec3i(1, 0, 1)), k.x);
    let d = mix(hash(i + vec3i(0, 1, 1)), hash(i + vec3i(1, 1, 1)), k.x);
    return mix(mix(a, b, k.y), mix(c, d, k.y), k.z) - 0.5;
}

fn keep(width: f32, frequency: f32) -> f32 { return saturate(2.0 - 3.0 * width * frequency); }

fn fbm(point: vec3f, frequency: f32, width: f32) -> f32 {
    var sum = 0.0;
    var amplitude = 1.0;
    var f = frequency;
    for (var i = 0; i < 4; i++) {
        let k = keep(width, f);
        if k <= 0.0 { break; }
        sum += noise(point * f + f32(i) * 17.13) * amplitude * k;
        amplitude *= 0.5;
        f *= 2.03;
    }
    return sum;
}

// x = brick face (1) or mortar (0), y = random per brick.
fn brick(uv: vec2f, width: f32) -> vec2f {
    let size = vec2f(1.2, 0.5);
    let row = floor(uv.y / size.y);
    let q = vec2f(uv.x + size.x * 0.5 * fract(row * 0.5) * 2.0, uv.y) / size;
    let cell = floor(q);
    let f = (q - cell) * size;
    let edge = min(f, size - f);
    let face = smoothstep(0.015 - width, 0.05 + width, min(edge.x, edge.y));
    let far = saturate(width * 5.0 - 0.5);
    return vec2f(mix(face, 0.85, far), mix(hash(vec3i(vec2i(cell), 7)), 0.5, far));
}

fn weave(uv: vec2f, width: f32) -> f32 {
    let q = uv * 9.0;
    let cell = floor(q);
    let over = fract((cell.x + cell.y) * 0.5) > 0.25;
    let s = sin(PI * fract(q));
    return mix(0.6, select(s.x * (0.6 + 0.4 * s.y), s.y * (0.6 + 0.4 * s.x), over), keep(width, 9.0));
}

// The scale of each noise per pattern. All patterns share the same three calls: the shader code is
// far shorter than if each pattern called fbm itself, and that determines the FXC compile time.
struct Noises { stretch: vec3f, a: f32, b: f32, fine: vec3f }

fn noises(kind: u32) -> Noises {
    let one = vec3f(1.0);
    switch kind {
        case 1u: { return Noises(one, 0.7, 0.45, vec3f(8.0)); }                       // Stone
        case 2u: { return Noises(vec3f(0.3, 1.0, 1.0), 0.8, 0.8, vec3f(0.8, 22.0, 22.0)); } // Wood
        case 3u: { return Noises(one, 0.8, 0.0, vec3f(1.2, 45.0, 45.0)); }            // Metal
        case 4u: { return Noises(one, 0.35, 0.0, vec3f(14.0, 3.0, 14.0)); }           // Grass
        case 5u: { return Noises(one, 0.3, 0.4, vec3f(28.0)); }                       // Sand
        case 6u: { return Noises(one, 6.0, 0.0, vec3f(0.0)); }                        // Brick
        case 7u: { return Noises(one, 1.3, 0.0, vec3f(0.0)); }                        // Fabric
        case 8u: { return Noises(one, 0.4, 0.6, vec3f(0.0)); }                        // Ice
        default: { return Noises(one, 0.5, 5.0, vec3f(24.0)); }                       // Concrete
    }
}

fn pattern(kind: u32, p: vec3f, n: vec3f, width: f32) -> Pattern {
    let scale = noises(kind);
    let q = p * scale.stretch;
    let a = fbm(q, scale.a, width);
    var b = 0.0;
    if scale.b > 0.0 { b = fbm(q + 31.7, scale.b, width); }
    var fine = 0.0;
    let fine_keep = keep(width, max(scale.fine.x, scale.fine.z));
    if scale.fine.z > 0.0 && fine_keep > 0.0 { fine = noise(p * scale.fine) * fine_keep; }

    var out = Pattern(vec3f(1.0), 0.0, 0.0);
    switch kind {
        case 1u: {
            let crack = smoothstep(0.0, 0.09, abs(b)) * 0.5 + 0.5;
            out.tint = vec3f(1.0 + a * 0.5) * mix(1.0, crack, 0.6);
            out.height = a * 0.10 + crack * 0.06 + fine * 0.012;
            out.rough = a * 0.15;
        }
        case 2u: { // Growth rings around the object's X axis, so the ends of a beam show circles.
            let d = length(p.yz * vec2f(1.0, 0.6) + vec2f(a, b) * 0.7 + vec2f(2.7, 1.9));
            let wave = 0.5 + 0.5 * sin(d * 11.0);
            let ring = wave * wave * keep(width, 3.5);
            out.tint = mix(vec3f(1.08, 1.05, 1.0), vec3f(0.68, 0.60, 0.52), ring * 0.7) * (1.0 + fine * 0.3);
            out.height = fine * 0.008 - ring * 0.006;
            out.rough = fine * 0.15 - ring * 0.05;
        }
        case 3u: { // Brushed along X.
            out.tint = vec3f(1.0 + fine * 0.10 + a * 0.10);
            out.height = fine * 0.0015;
            out.rough = fine * 0.15 + a * 0.2;
        }
        case 4u: {
            let v = a * 0.6 + fine * 0.7;
            out.tint = max(vec3f(0.2), 1.0 + v * vec3f(1.1, 0.9, 0.3));
            out.height = a * 0.12 + fine * 0.05;
            out.rough = 0.1;
        }
        case 5u: {
            let ripple = sin((p.x + p.z * 0.35 + b * 4.0) * 2.6) * keep(width, 0.8);
            out.tint = vec3f(1.0 + ripple * 0.05 + fine * 0.22 + a * 0.15);
            out.height = ripple * 0.035 + fine * 0.004;
            out.rough = 0.1;
        }
        case 6u, 7u: { // 2D patterns, projected from three axes.
            var w = pow(abs(n), vec3f(8.0));
            w /= max(w.x + w.y + w.z, 1e-5);
            var planes = array<vec2f, 3>(p.zy, p.xz, p.xy);
            var value = vec2f(0.0);
            for (var i = 0; i < 3; i++) {
                if w[i] < 0.03 { continue; }
                if kind == 6u { value += brick(planes[i], width) * w[i]; }
                else { value += vec2f(weave(planes[i], width), 0.0) * w[i]; }
            }
            if kind == 6u {
                out.tint = mix(vec3f(0.72, 0.74, 0.76), vec3f(0.82 + value.y * 0.36), value.x) * (1.0 + a * 0.25);
                out.height = value.x * 0.04 + a * 0.008;
                out.rough = (1.0 - value.x) * 0.15 + a * 0.1;
            } else {
                out.tint = vec3f(0.72 + value.x * 0.42 + a * 0.12);
                out.height = value.x * 0.015;
                out.rough = 0.15;
            }
        }
        case 8u: {
            let vein = 1.0 - smoothstep(0.0, 0.05, abs(b));
            out.tint = vec3f(1.0 + a * 0.25) + vec3f(0.18, 0.22, 0.25) * vein;
            out.height = a * 0.03;
            out.rough = vein * 0.25 + a * 0.15;
        }
        case 9u: {
            let pit = smoothstep(0.35, 0.50, b);
            out.tint = vec3f(1.0 + a * 0.22 + fine * 0.10 - pit * 0.18);
            out.height = fine * 0.003 - pit * 0.02;
            out.rough = a * 0.1;
        }
        default: {}
    }
    return out;
}
