struct Quad { @builtin(position) clip: vec4f, @location(0) uv: vec2f }

@vertex fn vs_quad(@builtin(vertex_index) i: u32) -> Quad {
    let p = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0;
    return Quad(vec4f(p * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), p);
}
