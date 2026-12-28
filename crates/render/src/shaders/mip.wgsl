@group(0) @binding(0) var tex0: texture_2d<f32>;

// Color mipmap: alpha is part of the weight so the color of empty pixels does not leak into edges.
@fragment fn fs_mip_color(in: Quad) -> @location(0) vec4f {
    var sum = vec4f(0.0);
    var plain = vec3f(0.0);
    let last = vec2i(textureDimensions(tex0)) - 1;
    for (var i = 0; i < 4; i++) {
        let c = textureLoad(tex0, min(vec2i(in.clip.xy) * 2 + vec2i(i & 1, i >> 1u), last), 0);
        sum += vec4f(c.rgb * c.a, c.a) * 0.25;
        plain += c.rgb * 0.25;
    }
    return vec4f(select(plain, sum.rgb / max(sum.a, 1e-5), sum.a > 1e-5), sum.a);
}

@fragment fn fs_mip_data(in: Quad) -> @location(0) vec4f {
    var sum = vec4f(0.0);
    let last = vec2i(textureDimensions(tex0)) - 1;
    for (var i = 0; i < 4; i++) {
        sum += textureLoad(tex0, min(vec2i(in.clip.xy) * 2 + vec2i(i & 1, i >> 1u), last), 0) * 0.25;
    }
    return sum;
}
