// Appended after post.wgsl. p0 = (focus distance, sharp range, near strength, far strength), p1 =
// (near, far, largest radius in half-size pixels).
@group(1) @binding(0) var scene_depth: DEPTH_TEXTURE;

fn coc(z: f32) -> f32 {
    let near = params.p[1].x;
    let far = params.p[1].y;
    let depth = far / (z * (far - near) / near + 1.0);
    let focus = params.p[0].x;
    let away = max(abs(depth - focus) - params.p[0].y, 0.0);
    let size = away / (away + 0.5 * max(focus, 1.0));
    // Negative in front of the focus point, positive behind it.
    return select(size * params.p[0].w, -size * params.p[0].z, depth < focus);
}

@fragment fn fs_dof_start(in: Quad) -> @location(0) vec4f {
    let last = vec2i(textureDimensions(scene_depth)) - 1;
    var nearest = 0.0;
    for (var i = 0; i < 4; i++) {
        let at = min(vec2i(in.clip.xy) * 2 + vec2i(i & 1, i >> 1u), last);
        nearest = max(nearest, textureLoad(scene_depth, at, 0));
    }
    return vec4f(read(in.uv), coc(nearest));
}

@fragment fn fs_dof_gather(in: Quad) -> @location(0) vec4f {
    let t = 1.0 / vec2f(textureDimensions(tex0));
    let radius = params.p[1].z;
    let center = textureSampleLevel(tex0, linear_sampler, in.uv, 0.0);
    var sum = center.rgb;
    var total = 1.0;
    var front = 0.0;
    for (var i = 0; i < 48; i++) {
        let r = sqrt((f32(i) + 0.5) / 48.0) * radius;
        let angle = f32(i) * 2.3999632;
        let s = textureSampleLevel(tex0, linear_sampler, in.uv + vec2f(cos(angle), sin(angle)) * r * t, 0.0);
        var size = abs(s.a) * radius;
        // A blurred background must not bleed onto a sharp object in front of it.
        if s.a > center.a { size = min(size, abs(center.a) * radius); }
        let w = smoothstep(r - 1.0, r + 1.0, size);
        sum += s.rgb * w;
        total += w;
        if s.a < 0.0 { front += w; }
    }
    return vec4f(sum / total, saturate(front / 24.0));
}

// tex0 = sharp, tex1 = gathered result
@fragment fn fs_dof_mix(in: Quad) -> @location(0) vec4f {
    let pixel = vec2i(in.clip.xy);
    let blurred = textureSampleLevel(tex1, linear_sampler, in.uv, 0.0);
    let own = saturate(abs(coc(textureLoad(scene_depth, pixel, 0))) * params.p[1].z - 0.25);
    return vec4f(mix(textureLoad(tex0, pixel, 0).rgb, blurred.rgb, max(own, blurred.a)), 1.0);
}
