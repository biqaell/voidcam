struct SkyOut { @builtin(position) clip: vec4f, @location(0) ray: vec3f }

@vertex fn vs_sky(@builtin(vertex_index) i: u32) -> SkyOut {
    let p = vec2f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0);
    // z = 0 is the farthest point because depth is reversed.
    return SkyOut(vec4f(p, 0.0, 1.0), frame.forward.xyz + frame.right.xyz * p.x + frame.up.xyz * p.y);
}

fn stars(dir: vec3f) -> f32 {
    let radius = 150.0;
    let p = dir * radius;
    let cell = vec3i(floor(p));
    let seed = hash(cell);
    if seed < 0.975 { return 0.0; }
    let offset = vec3f(hash(cell + 101), hash(cell + 211), hash(cell + 307)) * 0.4 + 0.3;
    let star = vec3f(cell) + offset;
    let away = distance(p, normalize(star) * radius);
    // At least one pixel wide so stars do not flicker when the camera moves.
    let pixel = radius * length(frame.up.xyz) * 2.0 * frame.viewport.w;
    let size = max(0.09, pixel);
    let level = fract(seed * 971.0);
    // Most are dim and only a few are bright, like a real sky.
    return smoothstep(size, 0.0, away) * (0.05 + 0.95 * pow(level, 6.0)) * smoothstep(0.0, 0.35, dir.y);
}

@fragment fn fs_sky(in: SkyOut) -> @location(0) vec4f {
    let dir = normalize(in.ray);
    var color = sky_gradient(dir.y);
    if frame.sky_top.w > 0.0 { color += stars(dir) * frame.sky_top.w * 2.0; }
    let c = dot(dir, frame.sun_direction.xyz);
    let above = smoothstep(-0.02, 0.02, dir.y);
    let night = saturate(frame.sky_top.w);
    let disc = smoothstep(0.99965, 0.99985, c) * mix(25.0, 10.0, night);
    let halo = pow(saturate(c), 900.0) * 0.6 + pow(saturate(c), 40.0) * 0.06;
    color += frame.sun_color.rgb * (disc + halo) * above;
    // The haze thickens toward the horizon.
    let path = 2000.0 / (1.0 + 30.0 * max(dir.y, 0.0));
    return vec4f(min(mix(color, frame.fog.rgb, fog_amount(path)), vec3f(20000.0)), 1.0);
}
