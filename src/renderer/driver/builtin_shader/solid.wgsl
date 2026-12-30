@fragment fn solid(v: Varying) -> @location(0) vec4f {
    return vec4f(shade(v).rgb,1);
}
