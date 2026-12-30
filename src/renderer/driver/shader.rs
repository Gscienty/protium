use super::pipeline::Mode;
use std::sync::OnceLock;
use wgpu::{Device, ShaderModule, ShaderModuleDescriptor, ShaderSource};

#[derive(Default)]
pub(super) struct Shaders {
    vertex: OnceLock<ShaderModule>,
    shadow_mask: OnceLock<ShaderModule>,
    solid: OnceLock<ShaderModule>,
    transparent: OnceLock<ShaderModule>,
}

fn compile(device: &Device, label: &'static str, source: &'static str) -> ShaderModule {
    device.create_shader_module(ShaderModuleDescriptor {
        label: Some(label),
        source: ShaderSource::Wgsl(source.into()),
    })
}

macro_rules! lit {
    ($entry:literal) => {
        concat!(
            include_str!("builtin_shader/view.wgsl"),
            include_str!("builtin_shader/varying.wgsl"),
            include_str!("builtin_shader/material.wgsl"),
            include_str!("builtin_shader/visibility.wgsl"),
            include_str!("builtin_shader/lighting.wgsl"),
            include_str!(concat!("builtin_shader/", $entry, ".wgsl")),
        )
    };
}

impl Shaders {
    pub(super) fn vertex(&self, device: &Device) -> &ShaderModule {
        self.vertex.get_or_init(|| {
            compile(
                device,
                "vertex",
                concat!(
                    include_str!("builtin_shader/view.wgsl"),
                    include_str!("builtin_shader/varying.wgsl"),
                    include_str!("builtin_shader/vertex.wgsl"),
                ),
            )
        })
    }

    pub(super) fn fragment(&self, device: &Device, mode: Mode) -> Option<&ShaderModule> {
        let (slot, label, source) = match mode {
            Mode::Shadow => return None,
            Mode::ShadowMask => (
                &self.shadow_mask,
                "shadow mask",
                concat!(
                    include_str!("builtin_shader/varying.wgsl"),
                    include_str!("builtin_shader/material.wgsl"),
                    include_str!("builtin_shader/shadow.wgsl"),
                ),
            ),
            Mode::Opaque | Mode::Mask => (&self.solid, "solid", lit!("solid")),
            Mode::Blend | Mode::Add => (&self.transparent, "transparent", lit!("transparent")),
        };
        Some(slot.get_or_init(|| compile(device, label, source)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_are_lazy_and_shared_per_device() {
        let (device, _) = Device::noop(&Default::default());
        let shaders = Shaders::default();
        assert!(shaders.vertex.get().is_none());
        assert!(shaders.fragment(&device, Mode::Shadow).is_none());
        assert!(shaders.shadow_mask.get().is_none());
        shaders.vertex(&device);
        shaders.fragment(&device, Mode::ShadowMask);
        assert!(shaders.solid.get().is_none());
        assert!(shaders.transparent.get().is_none());

        let fragment = |mode| shaders.fragment(&device, mode).unwrap();
        assert!(std::ptr::eq(fragment(Mode::Opaque), fragment(Mode::Mask)));
        assert!(shaders.transparent.get().is_none());
        assert!(std::ptr::eq(fragment(Mode::Blend), fragment(Mode::Add)));
    }
}
