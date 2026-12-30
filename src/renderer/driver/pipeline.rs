use super::Driver;
use wgpu as w;
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
pub(super) enum Mode {
    Shadow,
    ShadowMask,
    Opaque,
    Mask,
    Blend,
    Add,
}
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug)]
pub(super) struct Key {
    pub(super) mode: Mode,
    pub(super) double: bool,
    pub(super) reverse: bool,
}
impl Mode {
    pub(super) fn is_shadow(self) -> bool {
        matches!(self, Self::Shadow | Self::ShadowMask)
    }
}
impl Driver {
    pub(super) fn pipeline(&self, key: Key) -> w::RenderPipeline {
        let shadow = key.mode.is_shadow();
        let blend = match key.mode {
            Mode::Blend => Some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            Mode::Add => Some(w::BlendState {
                color: w::BlendComponent {
                    src_factor: w::BlendFactor::One,
                    dst_factor: w::BlendFactor::One,
                    operation: w::BlendOperation::Add,
                },
                alpha: w::BlendComponent {
                    src_factor: w::BlendFactor::Zero,
                    dst_factor: w::BlendFactor::One,
                    operation: w::BlendOperation::Add,
                },
            }),
            _ => None,
        };
        let targets = [Some(w::ColorTargetState {
            format: self.format,
            blend,
            write_mask: w::ColorWrites::ALL,
        })];
        self.d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: None,
            layout: Some(&self.layouts[usize::from(!shadow)]),
            vertex: w::VertexState {
                module: self.shaders.vertex(&self.d),
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(w::VertexBufferLayout {
                        array_stride: 32,
                        step_mode: w::VertexStepMode::Vertex,
                        attributes: &w::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
                    }),
                    Some(w::VertexBufferLayout {
                        array_stride: 144,
                        step_mode: w::VertexStepMode::Instance,
                        attributes: &w::vertex_attr_array![
                            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
                            7 => Float32x4, 8 => Float32x4, 9 => Float32x4,
                            10 => Float32x4, 11 => Float32x4
                        ],
                    }),
                ],
            },
            primitive: w::PrimitiveState {
                front_face: if key.reverse {
                    w::FrontFace::Cw
                } else {
                    w::FrontFace::Ccw
                },
                cull_mode: (!key.double).then_some(w::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(w::DepthStencilState {
                format: w::TextureFormat::Depth32Float,
                depth_write_enabled: Some(blend.is_none()),
                depth_compare: Some(w::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: if shadow {
                    self.bias
                } else {
                    Default::default()
                },
            }),
            multisample: Default::default(),
            fragment: self.shaders.fragment(&self.d,key.mode).map(|module| w::FragmentState {
                module,
                entry_point: None,
                compilation_options: Default::default(),
                targets: if shadow { &[] } else { &targets },
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}
