use wgpu as w;
pub(super) fn layout(
    d: &w::Device,
    types: &[w::BindingType],
    visibility: w::ShaderStages,
) -> w::BindGroupLayout {
    let entries = types
        .iter()
        .enumerate()
        .map(|(i, &ty)| w::BindGroupLayoutEntry {
            binding: i as u32,
            ty,
            visibility,
            count: None,
        })
        .collect::<Vec<_>>();
    d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}
pub(super) fn bind(
    d: &w::Device,
    layout: &w::BindGroupLayout,
    resources: &[w::BindingResource],
) -> w::BindGroup {
    let entries = resources
        .iter()
        .enumerate()
        .map(|(i, r)| w::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect::<Vec<_>>();
    d.create_bind_group(&w::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}
pub(super) fn light_group(
    d: &w::Device,
    layout: &w::BindGroupLayout,
    lights: &w::Buffer,
    depth: &w::TextureView,
    settings: &w::Buffer,
) -> w::BindGroup {
    let sampler = d.create_sampler(&w::SamplerDescriptor {
        compare: Some(w::CompareFunction::LessEqual),
        ..Default::default()
    });
    bind(
        d,
        layout,
        &[
            lights.as_entire_binding(),
            w::BindingResource::TextureView(depth),
            w::BindingResource::Sampler(&sampler),
            settings.as_entire_binding(),
        ],
    )
}
