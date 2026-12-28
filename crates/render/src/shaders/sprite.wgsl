@group(1) @binding(0) var sprite_sampler: sampler;
@group(1) @binding(1) var sprite_map: texture_2d<f32>;
@group(2) @binding(0) var scene_depth: DEPTH_TEXTURE;

struct SpriteOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) local: vec2f,
    @location(3) @interpolate(flat) uv_rect: vec4f,
    @location(4) @interpolate(flat) mode: vec3f,  // additive, soft distance, dot of light
    @location(5) depth_fog: vec2f,
}

fn sprite_light(p: vec3f) -> vec3f {
    var sum = ambient_light(vec3f(0.0, 0.3, 0.0)) + frame.sun_color.rgb * 0.5 / PI;
    for (var i = 0u; i < frame.lights.y; i++) {
        let light = lights[i];
        sum += light.color.rgb * light_at(light, p).w * 0.5;
    }
    return sum;
}

@vertex fn vs_sprite(
    @builtin(vertex_index) vertex: u32,
    @location(0) place: vec4f,    // xyz position, w clockwise rotation
    @location(1) shape: vec4f,    // size, additive, lit
    @location(2) color: vec4f,
    @location(3) uv: vec4f,
    @location(4) stretch: vec4f,  // w = dot of light without a texture
) -> SpriteOut {
    let corner = vec2f(f32(vertex & 1u), f32(vertex >> 1u));
    let c = cos(place.w);
    let s = sin(place.w);
    let q = (corner - 0.5) * shape.xy;
    let p = vec2f(q.x * c + q.y * s, q.y * c - q.x * s);
    var right = normalize(frame.right.xyz);
    var up = normalize(frame.up.xyz);
    let along = length(stretch.xyz);
    if along > 1e-6 {
        up = stretch.xyz / along;
        let side = cross(up, frame.camera.xyz - place.xyz);
        right = select(right, side / max(length(side), 1e-20), length(side) > 1e-6);
    }
    let world = place.xyz + right * p.x + up * p.y;
    var out: SpriteOut;
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.uv = uv.xy + vec2f(corner.x, 1.0 - corner.y) * uv.zw;
    out.color = color;
    if shape.w > 0.0 { out.color = vec4f(color.rgb * mix(vec3f(1.0), sprite_light(place.xyz), shape.w), color.a); }
    out.local = corner * 2.0 - 1.0;
    out.uv_rect = uv;
    out.mode = vec3f(shape.z, clamp(max(shape.x, shape.y) * 0.25, 0.02, 2.0), stretch.w);
    out.depth_fog = vec2f(dot(world - frame.camera.xyz, frame.forward.xyz), fog_amount(distance(world, frame.camera.xyz)));
    return out;
}

@vertex fn vs_ribbon(@location(0) position: vec3f, @location(1) uv: vec2f, @location(2) color: vec4f, @location(3) additive: f32) -> SpriteOut {
    var out: SpriteOut;
    out.clip = frame.view_proj * vec4f(position, 1.0);
    out.uv = uv;
    out.color = color;
    out.mode = vec3f(additive, 0.05, 0.0);
    out.depth_fog = vec2f(dot(position - frame.camera.xyz, frame.forward.xyz), fog_amount(distance(position, frame.camera.xyz)));
    return out;
}

@fragment fn fs_sprite(in: SpriteOut) -> @location(0) vec4f {
    var uv = in.uv;
    if any(in.uv_rect.zw != vec2f(0.0)) {
        // Keep half a texel from the edge so that neighboring flipbook frames do not leak in.
        let inset = min(0.5 / vec2f(textureDimensions(sprite_map)), abs(in.uv_rect.zw) * 0.5);
        let a = min(in.uv_rect.xy, in.uv_rect.xy + in.uv_rect.zw) + inset;
        let b = max(in.uv_rect.xy, in.uv_rect.xy + in.uv_rect.zw) - inset;
        uv = clamp(uv, a, b);
    }
    var color = textureSample(sprite_map, sprite_sampler, uv) * in.color;
    if in.mode.z > 0.0 { color.a *= smoothstep(0.0, 1.0, 1.0 - length(in.local)); }
    let z = textureLoad(scene_depth, vec2i(in.clip.xy), 0);
    let near = frame.camera.w;
    let far = frame.right.w;
    let behind = far / (z * (far - near) / near + 1.0);
    let alpha = saturate(color.a) * saturate((behind - in.depth_fog.x) / in.mode.y);
    let light = color.rgb * alpha * (1.0 - in.depth_fog.y);
    let cover = alpha * (1.0 - in.mode.x);
    return vec4f(min(light + frame.fog.rgb * cover * in.depth_fog.y, vec3f(20000.0)), cover);
}
