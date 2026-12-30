use super::{Driver, Stats, Vec4, batch::Draw};
use wgpu as w;
impl Driver {
    pub(super) fn submit(
        &self,
        target: &w::TextureView,
        background: Vec4,
        stages: &[Vec<Draw>; 3],
        page_size: usize,
        stats: &mut Stats,
    ) {
        let mut encoder = self.d.create_command_encoder(&Default::default());
        let mut offset = 0;
        for (stage, list) in stages.iter().enumerate() {
            if stage == 2 && list.is_empty() {
                continue;
            }
            let bg = background.as_dvec4();
            let colors = [Some(w::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: if stage == 1 {
                        w::LoadOp::Clear(w::Color {
                            r: bg.x,
                            g: bg.y,
                            b: bg.z,
                            a: bg.w,
                        })
                    } else {
                        w::LoadOp::Load
                    },
                    store: w::StoreOp::Store,
                },
            })];
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some(["Shadow", "Opaque", "Blend"][stage]),
                color_attachments: if stage == 0 { &[] } else { &colors },
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: if stage == 0 {
                        &self.shadow_depth
                    } else {
                        &self.world_depth
                    },
                    depth_ops: Some(w::Operations {
                        load: if stage == 2 {
                            w::LoadOp::Load
                        } else {
                            w::LoadOp::Clear(1.)
                        },
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if list.is_empty() {
                continue;
            }
            pass.set_bind_group(
                0,
                if stage == 0 {
                    &self.shadow_group
                } else {
                    &self.camera_group
                },
                &[],
            );
            if stage != 0 {
                pass.set_bind_group(2, &self.lighting_group, &[])
            }
            let mut start = 0;
            while start < list.len() {
                let draw = &list[start];
                let first = offset % page_size;
                let limit = list.len().min(start + page_size - first);
                let mut end = start + 1;
                while end < limit && list[end].batch_key() == draw.batch_key() {
                    end += 1
                }
                pass.set_pipeline(&self.pipelines[&draw.key]);
                pass.set_bind_group(1, &draw.texture.group, &[]);
                pass.set_vertex_buffer(0, draw.mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, self.pages[offset / page_size].slice(..));
                pass.set_index_buffer(draw.mesh.indices.slice(..), w::IndexFormat::Uint32);
                pass.draw_indexed(
                    draw.indices.clone(),
                    0,
                    first as u32..(first + end - start) as u32,
                );
                match stage {
                    0 => stats.shadow_batches += 1,
                    1 => stats.opaque_batches += 1,
                    _ => stats.blend_batches += 1,
                }
                offset += end - start;
                start = end;
            }
        }
        self.q.submit([encoder.finish()]);
    }
}
