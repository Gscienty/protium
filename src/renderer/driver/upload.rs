use super::Vec3;
use super::{
    Driver, Frame, Mat4, Vec2,
    batch::Instance,
    bindings::light_group,
    resources::depth,
    scene::{Lighting, View},
};
use wgpu as w;
impl Driver {
    pub(super) fn prepare_view(
        &mut self,
        frame: &Frame,
        width: u32,
        height: u32,
    ) -> (Mat4, Option<Mat4>) {
        let size = Vec2::new(width as f32, height as f32);
        let camera = frame.camera();
        let vp = camera.view_projection(size.x / size.y);
        let (lights, shadow) = Lighting::build(frame, vp, self.d.limits().max_texture_dimension_2d);
        let light_vp = Mat4::from_cols_array_2d(&lights.vp);
        let resolution = shadow.map_or(1, |s| s.resolution);
        let world = self.world_depth.texture();
        if world.width() != width || world.height() != height {
            self.world_depth = depth(&self.d, width, height)
        }
        if self.shadow_depth.texture().width() != resolution {
            self.shadow_depth = depth(&self.d, resolution, resolution);
            self.lighting_group = light_group(
                &self.d,
                &self.lighting_layout,
                &self.lighting,
                &self.shadow_depth,
                &self.settings,
            );
        }
        if let Some(s) = shadow {
            let bias = w::DepthBiasState {
                constant: s.bias,
                slope_scale: s.slope_bias,
                clamp: 0.,
            };
            if self.bias != bias {
                self.pipelines.retain(|k, _| !k.mode.is_shadow());
                self.bias = bias
            }
            self.q.write_buffer(
                &self.light_view,
                0,
                bytemuck::bytes_of(&View::new(
                    light_vp,
                    Vec3::ZERO,
                    Vec2::splat(resolution as f32),
                )),
            );
        }
        let env = frame.environment;
        let settings: [[f32; 4]; 2] = [
            env.fog_color.extend(env.fog_density).into(),
            [
                shadow.is_some() as u8 as f32,
                shadow.map_or(0., |s| s.normal_offset),
                0.,
                0.,
            ],
        ];
        self.q
            .write_buffer(&self.settings, 0, bytemuck::bytes_of(&settings));
        self.q.write_buffer(
            &self.camera,
            0,
            bytemuck::bytes_of(&View::new(vp, camera.eye, size)),
        );
        self.q
            .write_buffer(&self.lighting, 0, bytemuck::bytes_of(&lights));

        (vp, shadow.map(|_| light_vp))
    }
}
pub(super) fn instances(
    device: &w::Device,
    queue: &w::Queue,
    pages: &mut Vec<w::Buffer>,
    packed: &[Instance],
) -> usize {
    let page_size = (device.limits().max_buffer_size / size_of::<Instance>() as u64)
        .min(u32::MAX as u64) as usize;
    for (i, page) in packed.chunks(page_size).enumerate() {
        let bytes = bytemuck::cast_slice(page);
        if pages.get(i).is_none_or(|b| b.size() < bytes.len() as u64) {
            let buffer = device.create_buffer(&w::BufferDescriptor {
                label: Some("instances"),
                size: page.len().next_power_of_two().min(page_size) as u64
                    * size_of::<Instance>() as u64,
                usage: w::BufferUsages::VERTEX | w::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if i == pages.len() {
                pages.push(buffer)
            } else {
                pages[i] = buffer
            }
        }
        queue.write_buffer(&pages[i], 0, bytes);
    }
    page_size
}
