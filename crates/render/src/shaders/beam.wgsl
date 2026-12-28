// Light scattered by the air inside the cone of a SpotLight, drawn as one triangle per lamp.
@group(1) @binding(0) var scene_depth: DEPTH_TEXTURE;

const STEPS = 20;
const HAZE = 0.02;    // share of the light scattered per stud at Beam = 1

struct BeamOut { @builtin(position) clip: vec4f, @location(0) ray: vec3f, @location(1) @interpolate(flat) light: u32 }

@vertex fn vs_beam(@builtin(vertex_index) i: u32, @builtin(instance_index) light: u32) -> BeamOut {
    let p = vec2f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0);
    return BeamOut(vec4f(p, 1.0, 1.0), frame.forward.xyz + frame.right.xyz * p.x + frame.up.xyz * p.y, light);
}

@fragment fn fs_beam(in: BeamOut) -> @location(0) vec4f {
    let light = lights[in.light];
    // `ray` advances one stud along the view direction per unit of t.
    let scale = length(in.ray);
    let v = in.ray / scale;
    let o = frame.camera.xyz - light.position.xyz;
    let axis = light.direction.xyz;
    let cone = light.color.w;
    // The part of the ray inside the range, then inside the cone.
    let b = dot(o, v);
    let ball = b * b - dot(o, o) + light.position.w * light.position.w;
    if ball <= 0.0 { discard; }
    var enter = max(-b - sqrt(ball), 0.0);
    var leave = -b + sqrt(ball);
    let va = dot(v, axis);
    let oa = dot(o, axis);
    let qa = va * va - cone * cone;
    let qb = va * oa - cone * cone * b;
    let qc = oa * oa - cone * cone * dot(o, o);
    let root = qb * qb - qa * qc;
    if root <= 0.0 { discard; }
    let safe = select(qa, select(-1e-6, 1e-6, qa >= 0.0), abs(qa) < 1e-6);
    let t0 = (-qb - sqrt(root)) / safe;
    let t1 = (-qb + sqrt(root)) / safe;
    if safe < 0.0 {
        enter = max(enter, min(t0, t1));
        leave = min(leave, max(t0, t1));
    } else if va > 0.0 {
        enter = max(enter, max(t0, t1));
    } else {
        leave = min(leave, min(t0, t1));
    }
    let samples = SAMPLE_COUNT;
    let near = frame.camera.w;
    let far = frame.right.w;
    var depths = vec4f(0.0);
    for (var i = 0; i < samples; i++) {
        let z = textureLoad(scene_depth, vec2i(in.clip.xy), i);
        depths[i] = far / (z * (far - near) / near + 1.0) * scale;
    }
    leave = min(leave, max(max(depths.x, depths.y), max(depths.z, depths.w)));
    if leave <= enter { discard; }

    let step = (leave - enter) / f32(STEPS);
    let noise = fract(52.9829189 * fract(dot(floor(in.clip.xy), vec2f(0.06711056, 0.00583715))));
    var sum = 0.0;
    for (var i = 0; i < STEPS; i++) {
        let t = enter + (f32(i) + noise) * step;
        let from_lamp = o + v * t;
        let d2 = max(dot(from_lamp, from_lamp), 1e-4);
        let x = d2 / (light.position.w * light.position.w);
        let inside = saturate((dot(from_lamp, axis) * inverseSqrt(d2) - cone) / (1.0 - cone));
        // Every MSAA sample counts on its own, so silhouettes in front of the beam stay smooth.
        var light_here = inside * inside * (1.0 - x) * (1.0 - x) / (1.0 + 4.0 * x);
        light_here *= dot(vec4f(depths > vec4f(t)), vec4f(1.0)) / f32(samples);
        if light.extra.x != 0.0 {
            let p = lamp_point(light, from_lamp);
            light_here *= textureSampleCompareLevel(lamp_map, lamp_sampler, p.uv, p.layer, p.z);
        }
        sum += light_here * (1.0 - fog_amount(t));
    }
    let glow = light.color.rgb * (light.extra.z * HAZE * step * sum);
    return vec4f(min(glow, vec3f(20000.0)), 0.0);
}
