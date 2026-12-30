@group(1) @binding(0) var albedo: texture_2d<f32>;
@group(1) @binding(1) var nearest: sampler;

fn sample_color(v: Varying) -> vec4f {
    let color = textureSample(albedo,nearest,v.uv) * v.color;
    if color.a < v.options.x { discard; }
    return color;
}
