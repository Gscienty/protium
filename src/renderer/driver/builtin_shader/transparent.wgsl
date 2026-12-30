@fragment fn transparent(v: Varying) -> @location(0) vec4f {
    let c = shade(v);
    return vec4f(c.rgb*c.a,c.a);
}
