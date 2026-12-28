@group(1) @binding(0) var ui_sampler: sampler;
@group(1) @binding(1) var ui_map: texture_2d<f32>;

struct UiOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) local: vec2f,
    @location(2) @interpolate(flat) half_radius: vec4f,  // half size, radius, needs smooth edges
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) uv_rect: vec4f,
}

@vertex fn vs_ui(
    @builtin(vertex_index) vertex: u32,
    @location(0) rect: vec4f,
    @location(1) uv: vec4f,
    @location(2) color: vec4f,
    @location(3) extra: vec2f,  // clockwise rotation, corner radius
) -> UiOut {
    let half = rect.zw * 0.5;
    // An axis-aligned rectangle without rounded corners is drawn exactly, so that adjacent ones
    // leave no gap.
    let smooth_edge = extra.x != 0.0 || extra.y > 0.0;
    let corner = vec2f(f32(vertex & 1u), f32(vertex >> 1u)) * 2.0 - 1.0;
    let local = corner * (half + select(0.0, 1.0, smooth_edge));
    let c = cos(extra.x);
    let s = sin(extra.x);
    let p = rect.xy + half + vec2f(local.x * c - local.y * s, local.x * s + local.y * c);
    let ndc = p * frame.viewport.zw * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    let k = local / max(half, vec2f(1e-4)) * 0.5 + 0.5;
    return UiOut(vec4f(ndc, 0.0, 1.0), uv.xy + k * uv.zw, local,
        vec4f(half, clamp(extra.y, 0.0, min(half.x, half.y)), f32(smooth_edge)), color, uv);
}

// Blended in gamma space, like the Roblox GUI.
@fragment fn fs_ui(in: UiOut) -> @location(0) vec4f {
    let a = min(in.uv_rect.xy, in.uv_rect.xy + in.uv_rect.zw);
    let b = max(in.uv_rect.xy, in.uv_rect.xy + in.uv_rect.zw);
    let color = textureSample(ui_map, ui_sampler, clamp(in.uv, a, b)) * in.color;
    var cover = 1.0;
    if in.half_radius.w > 0.0 {
        let q = abs(in.local) - in.half_radius.xy + in.half_radius.z;
        let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - in.half_radius.z;
        cover = saturate(0.5 - d);
    }
    return vec4f(encode_srgb(color.rgb), saturate(color.a) * cover);
}
