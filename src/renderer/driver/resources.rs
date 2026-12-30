use super::{Vec2, Vec3, bindings::bind};
use bytemuck::{Pod, Zeroable};
use wgpu as w;
use wgpu::util::DeviceExt;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}
pub struct Mesh {
    pub(super) vertices: w::Buffer,
    pub(super) indices: w::Buffer,
    pub(super) center: Vec3,
    pub(super) half: Vec3,
}
impl Mesh {
    pub fn new(
        device: &w::Device,
        vertices: &[Vertex],
        indices: &[u32],
    ) -> Result<Self, &'static str> {
        if indices.is_empty()
            || !indices.len().is_multiple_of(3)
            || indices.len() > u32::MAX as usize
            || indices.iter().any(|&i| i as usize >= vertices.len())
        {
            return Err("invalid triangle indices");
        }
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for v in vertices {
            let p = Vec3::from(v.position);
            if !p.is_finite() {
                return Err("invalid position");
            }
            min = min.min(p);
            max = max.max(p);
        }
        let upload = |contents, usage| {
            device.create_buffer_init(&w::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        Ok(Self {
            vertices: upload(bytemuck::cast_slice(vertices), w::BufferUsages::VERTEX),
            indices: upload(bytemuck::cast_slice(indices), w::BufferUsages::INDEX),
            center: (max + min) * 0.5,
            half: (max - min) * 0.5,
        })
    }
    pub fn index_count(&self) -> u32 {
        (self.indices.size() / 4) as u32
    }
    pub(super) fn quad(d: &w::Device) -> Self {
        let vertices = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|uv| Vertex {
            position: [uv[0], uv[1], 0.],
            normal: [0., 0., 1.],
            uv,
        });
        Self::new(d, &vertices, &[0, 1, 2, 0, 2, 3]).unwrap()
    }
}
pub struct Texture {
    pub(super) group: w::BindGroup,
    size: Vec2,
}
impl Texture {
    pub fn size(&self) -> Vec2 {
        self.size
    }
}

pub(super) fn image(
    d: &w::Device,
    width: u32,
    height: u32,
    format: w::TextureFormat,
    usage: w::TextureUsages,
) -> w::Texture {
    d.create_texture(&w::TextureDescriptor {
        label: None,
        size: w::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: usage | w::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}
pub(super) fn depth(d: &w::Device, width: u32, height: u32) -> w::TextureView {
    image(
        d,
        width,
        height,
        w::TextureFormat::Depth32Float,
        w::TextureUsages::RENDER_ATTACHMENT,
    )
    .create_view(&Default::default())
}
pub(super) fn upload(
    d: &w::Device,
    q: &w::Queue,
    layout: &w::BindGroupLayout,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Texture {
    let limit = d.limits().max_texture_dimension_2d;
    assert!((1..=limit).contains(&width) && (1..=limit).contains(&height));
    assert_eq!(rgba.len() as u64, width as u64 * height as u64 * 4);
    let t = image(
        d,
        width,
        height,
        w::TextureFormat::Rgba8UnormSrgb,
        w::TextureUsages::COPY_DST,
    );
    q.write_texture(
        t.as_image_copy(),
        rgba,
        w::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: None,
        },
        t.size(),
    );
    let view = t.create_view(&Default::default());
    let sampler = d.create_sampler(&Default::default());
    Texture {
        size: Vec2::new(width as f32, height as f32),
        group: bind(
            d,
            layout,
            &[
                w::BindingResource::TextureView(&view),
                w::BindingResource::Sampler(&sampler),
            ],
        ),
    }
}
