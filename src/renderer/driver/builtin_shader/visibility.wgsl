@group(2) @binding(1) var depth: texture_depth_2d;
@group(2) @binding(2) var comparison: sampler_comparison;

fn visibility(p: vec3f) -> f32 {
    let clip = scene.vp * vec4f(p,1);
    let q = clip.xyz / clip.w;
    let uv = q.xy * vec2f(0.5,-0.5) + 0.5;
    if any(uv < vec2f(0)) || any(uv > vec2f(1)) || q.z < 0 || q.z > 1 { return 1; }
    var sum = 0.0;
    for(var i = -1; i <= 1; i++) {
        for(var j = -1; j <= 1; j++) {
            let delta = vec2f(f32(i),f32(j)) / vec2f(textureDimensions(depth));
            sum += textureSampleCompareLevel(depth,comparison,uv+delta,q.z);
        }
    }
    return sum / 9;
}
