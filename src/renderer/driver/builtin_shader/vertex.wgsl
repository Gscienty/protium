@vertex fn vertex(
    @location(0) p: vec3f, @location(1) n: vec3f, @location(2) uv: vec2f,
    @location(3) a: vec4f, @location(4) b: vec4f,
    @location(5) c: vec4f, @location(6) d: vec4f,
    @location(7) x: vec4f, @location(8) y: vec4f, @location(9) z: vec4f,
    @location(10) rect: vec4f, @location(11) color: vec4f
) -> Varying {
    let world = mat4x4f(a,b,c,d) * vec4f(p,1);
    let normal = mat3x3f(x.xyz,y.xyz,z.xyz) * n;
    return Varying(view.vp * world, world.xyz, normal, rect.xy + uv * rect.zw,
                   color, vec3f(x.w,y.w,z.w));
}
