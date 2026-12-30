struct View {
    vp: mat4x4f, inverse: mat4x4f, eye: vec4f, viewport: vec4f,
}
@group(0) @binding(0) var<uniform> view: View;
