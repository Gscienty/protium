struct Local {
    position: vec4f, power: vec4f, direction: vec4f, cone: vec4f,
}
struct Lighting {
    vp: mat4x4f, sun: vec4f, power: vec4f, ambient: vec4f,
    lights: array<Local,8>,
}
struct Settings {
    fog: vec4f, shadow: vec4f,
}
@group(2) @binding(0) var<uniform> scene: Lighting;
@group(2) @binding(3) var<uniform> settings: Settings;

fn shade(v: Varying) -> vec4f {
    let color = sample_color(v);
    var light = vec3f(1);
    if v.options.z < 0.5 {
        let n = normalize(v.normal);
        light = scene.ambient.rgb;
        if scene.sun.w > 0 {
            var sun = max(0,dot(n,-scene.sun.xyz));
            if v.options.y > 0 && settings.shadow.x > 0 {
                sun *= visibility(v.world+n*settings.shadow.y);
            }
            light += sun * scene.power.rgb * scene.power.w;
        }
        for(var i = 0u; i < u32(scene.ambient.w); i++) {
            let l = scene.lights[i];
            let delta = l.position.xyz - v.world;
            let distance = max(0.00001,length(delta));
            let dir = delta / distance;
            let falloff = max(0,1-distance/max(0.00001,l.position.w));
            var strength = max(0,dot(n,dir))*falloff*falloff;
            if l.cone.y > 0 {
                strength *= smoothstep(l.direction.w,max(l.direction.w+0.00001,l.cone.x),
                                       dot(-dir,l.direction.xyz));
            }
            light += strength * l.power.rgb * l.power.w;
        }
    }
    let transmission = exp(-settings.fog.w * distance(view.eye.xyz,v.world));
    return vec4f(mix(settings.fog.rgb,color.rgb * light,transmission),color.a);
}
