use super::{
    Frame, Mesh, Stats, Texture, batch,
    bindings::{bind, layout, light_group},
    pipeline::Key,
    resources::{depth, upload as upload_texture},
    scene::{Lighting, View},
    shader::Shaders,
    upload,
};
use std::collections::HashMap;
use wgpu as w;

pub struct Driver {
    pub(super) d: w::Device,
    pub(super) q: w::Queue,
    pub(super) format: w::TextureFormat,
    quad: Mesh,
    white: Texture,
    texture_layout: w::BindGroupLayout,
    pub(super) lighting_layout: w::BindGroupLayout,
    pub(super) camera: w::Buffer,
    pub(super) light_view: w::Buffer,
    pub(super) lighting: w::Buffer,
    pub(super) settings: w::Buffer,
    pub(super) camera_group: w::BindGroup,
    pub(super) shadow_group: w::BindGroup,
    pub(super) lighting_group: w::BindGroup,
    pub(super) world_depth: w::TextureView,
    pub(super) shadow_depth: w::TextureView,
    pub(super) shaders: Shaders,
    pub(super) layouts: [w::PipelineLayout; 2],
    pub(super) pipelines: HashMap<Key, w::RenderPipeline>,
    pub(super) bias: w::DepthBiasState,
    pub(super) pages: Vec<w::Buffer>,
}
impl Driver {
    pub fn new(d: &w::Device, q: &w::Queue, format: w::TextureFormat) -> Self {
        let uniform = w::BindingType::Buffer {
            ty: w::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let sampled = |sample_type| w::BindingType::Texture {
            sample_type,
            view_dimension: w::TextureViewDimension::D2,
            multisampled: false,
        };
        let views = layout(d, &[uniform], w::ShaderStages::VERTEX_FRAGMENT);
        let texture_layout = layout(
            d,
            &[
                sampled(w::TextureSampleType::Float { filterable: true }),
                w::BindingType::Sampler(w::SamplerBindingType::Filtering),
            ],
            w::ShaderStages::FRAGMENT,
        );
        let lighting_layout = layout(
            d,
            &[
                uniform,
                sampled(w::TextureSampleType::Depth),
                w::BindingType::Sampler(w::SamplerBindingType::Comparison),
                uniform,
            ],
            w::ShaderStages::FRAGMENT,
        );
        let groups = [Some(&views), Some(&texture_layout), Some(&lighting_layout)];
        let layouts = [2, 3].map(|n| {
            d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &groups[..n],
                immediate_size: 0,
            })
        });
        let buffer = |size| {
            d.create_buffer(&w::BufferDescriptor {
                label: None,
                size,
                usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let camera = buffer(size_of::<View>() as u64);
        let light_view = buffer(camera.size());
        let lighting = buffer(size_of::<Lighting>() as u64);
        let settings = buffer(32);
        let shadow_depth = depth(d, 1, 1);
        let lighting_group = light_group(d, &lighting_layout, &lighting, &shadow_depth, &settings);
        let camera_group = bind(d, &views, &[camera.as_entire_binding()]);
        let shadow_group = bind(d, &views, &[light_view.as_entire_binding()]);
        Self {
            d: d.clone(),
            q: q.clone(),
            format,
            quad: Mesh::quad(d),
            white: upload_texture(d, q, &texture_layout, 1, 1, &[255; 4]),
            texture_layout,
            lighting_layout,
            camera,
            light_view,
            lighting,
            settings,
            camera_group,
            shadow_group,
            lighting_group,
            world_depth: depth(d, 1, 1),
            shadow_depth,
            shaders: Shaders::default(),
            layouts,
            pipelines: HashMap::new(),
            bias: Default::default(),
            pages: vec![],
        }
    }
    /// Straight-alpha sRGB pixels, tightly packed, top row first.
    pub fn texture(&self, width: u32, height: u32, rgba: &[u8]) -> Texture {
        upload_texture(&self.d, &self.q, &self.texture_layout, width, height, rgba)
    }

    /// Submit one world frame to a single-sample 2D view of the configured format.
    /// The caller owns presentation. Width and height must match the view.
    pub fn draw(
        &mut self,
        frame: &Frame,
        target: &w::TextureView,
        width: u32,
        height: u32,
    ) -> Stats {
        let mut stats = Stats::default();
        if width == 0 || height == 0 {
            return stats;
        }

        let (vp, shadow_vp) = self.prepare_view(frame, width, height);
        let stages = batch::build(frame, &self.quad, &self.white, vp, shadow_vp, &mut stats);
        let mut packed = vec![];
        for draw in stages.iter().flatten() {
            if !self.pipelines.contains_key(&draw.key) {
                let pipeline = self.pipeline(draw.key);
                self.pipelines.insert(draw.key, pipeline);
            }
            packed.push(draw.data);
        }
        stats.instances = packed.len();

        let page_size = upload::instances(&self.d, &self.q, &mut self.pages, &packed);
        self.submit(
            target,
            frame.environment.background,
            &stages,
            page_size,
            &mut stats,
        );
        stats
    }
}
