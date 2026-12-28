// Writes tightly packed bytes (no row padding) so the mapped result can go straight to the encoder.
struct Info { width: u32, height: u32, words: u32, stride: u32 }
@group(0) @binding(0) var<uniform> info: Info;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> bytes: array<u32>;

fn pixel(x: i32, y: i32) -> vec3f {
    let last = vec2i(i32(info.width), i32(info.height)) - 1;
    return textureLoad(image, clamp(vec2i(x, y), vec2i(0), last), 0).rgb;
}

fn luma_byte(at: u32) -> u32 {
    let y = dot(pixel(i32(at % info.width), i32(at / info.width)), vec3f(0.2126, 0.7152, 0.0722));
    return u32(round(16.0 + 219.0 * y));
}

// Chroma is sited on the left (the H.264/HEVC default), so the horizontal direction uses 1-2-1
// weights.
fn chroma(at: u32) -> vec2u {
    let x = i32(at % info.width);
    let y = i32(at / info.width) * 2;
    let c = (pixel(x - 1, y) + pixel(x - 1, y + 1) + pixel(x + 1, y) + pixel(x + 1, y + 1)
        + 2.0 * (pixel(x, y) + pixel(x, y + 1))) / 8.0;
    let l = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    return vec2u(round(128.0 + 224.0 * vec2f((c.b - l) / 1.8556, (c.r - l) / 1.5748)));
}

@compute @workgroup_size(256) fn cs_nv12(@builtin(global_invocation_id) id: vec3u) {
    let word = id.y * info.stride + id.x;
    if word >= info.words { return; }
    let split = info.width * info.height;
    var packed = 0u;
    for (var i = 0u; i < 4u; i += 2u) {
        let at = word * 4u + i;
        if at < split {
            packed |= (luma_byte(at) | (luma_byte(at + 1u) << 8u)) << (i * 8u);
        } else if at < split + split / 2u {
            let c = chroma(at - split);
            packed |= (c.x | (c.y << 8u)) << (i * 8u);
        }
    }
    bytes[word] = packed;
}

@compute @workgroup_size(256) fn cs_rgba(@builtin(global_invocation_id) id: vec3u) {
    let word = id.y * info.stride + id.x;
    if word >= info.words { return; }
    bytes[word] = pack4x8unorm(vec4f(pixel(i32(word % info.width), i32(word / info.width)), 1.0));
}
