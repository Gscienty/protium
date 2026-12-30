use super::{
    Alpha, Frame, Mat4, Mesh, Texture, Vec3, Vertex,
    pipeline::{Key, Mode},
};
use bytemuck::{Pod, Zeroable};
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Instance {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    uv: [f32; 4],
    color: [f32; 4],
}
const _: () = assert!(size_of::<Vertex>() == 32 && size_of::<Instance>() == 144);
pub(super) struct Draw<'a> {
    pub(super) key: Key,
    pub(super) mesh: &'a Mesh,
    pub(super) texture: &'a Texture,
    pub(super) indices: std::ops::Range<u32>,
    pub(super) distance: f32,
    pub(super) data: Instance,
}
impl Draw<'_> {
    pub(super) fn batch_key(&self) -> (Key, *const Mesh, *const Texture, u32, u32) {
        (
            self.key,
            self.mesh,
            self.texture,
            self.indices.start,
            self.indices.end,
        )
    }
}
fn visible(m: Mat4, mesh: &Mesh) -> bool {
    // Both camera and light projections are orthographic.
    let c = m.transform_point3(mesh.center);
    let r = m.x_axis.truncate().abs() * mesh.half.x
        + m.y_axis.truncate().abs() * mesh.half.y
        + m.z_axis.truncate().abs() * mesh.half.z;
    (c - r).cmple(Vec3::ONE).all() && (c + r).cmpge(Vec3::new(-1., -1., 0.)).all()
}
#[derive(Default, Debug)]
pub struct Stats {
    pub shadow_batches: usize,
    pub opaque_batches: usize,
    pub blend_batches: usize,
    pub instances: usize,
    pub singular: usize,
    pub culled: usize,
}

pub(super) fn build<'a>(
    frame: &Frame<'a>,
    quad: &'a Mesh,
    white: &'a Texture,
    vp: Mat4,
    shadow_vp: Option<Mat4>,
    stats: &mut Stats,
) -> [Vec<Draw<'a>>; 3] {
    let camera = frame.camera();
    let mut stages = [Vec::new(), Vec::new(), Vec::new()];
    for item in &frame.items {
        let model = item.model;
        let linear = glam::Mat3::from_mat4(model);
        let det = linear.determinant();
        if det == 0. || !model.is_finite() {
            stats.singular += 1;
            continue;
        }
        let mesh = item.mesh.unwrap_or(quad);
        let m = item.material;
        let (mode, threshold) = match m.alpha {
            Alpha::Opaque => (Mode::Opaque, 0.),
            Alpha::Mask(c) => (Mode::Mask, c),
            Alpha::Blend => (Mode::Blend, 0.),
            Alpha::Additive => (Mode::Add, 0.),
        };
        let transparent = mode >= Mode::Blend;
        let main = visible(vp * model, mesh);
        let cast = m.cast
            && !transparent
            && shadow_vp.is_some_and(|light_vp| visible(light_vp * model, mesh));
        if !main && !cast {
            stats.culled += 1;
            continue;
        }
        let n = linear.inverse().transpose();
        let data = Instance {
            model: model.to_cols_array_2d(),
            normal: [
                n.x_axis.extend(threshold).into(),
                n.y_axis.extend(m.receive as u8 as f32).into(),
                n.z_axis.extend(m.unlit as u8 as f32).into(),
            ],
            uv: item.uv.into(),
            color: m.tint.into(),
        };
        let distance = (model.transform_point3(mesh.center) - camera.eye).dot(camera.forward());
        let draw = |mode| Draw {
            key: Key {
                mode,
                double: m.double_sided,
                reverse: !m.double_sided && det < 0.,
            },
            mesh,
            texture: m.texture.unwrap_or(white),
            indices: item.indices.clone(),
            distance,
            data,
        };
        if cast {
            stages[0].push(draw(if mode == Mode::Mask {
                Mode::ShadowMask
            } else {
                Mode::Shadow
            }))
        }
        if main {
            stages[if transparent { 2 } else { 1 }].push(draw(mode))
        }
    }
    for list in &mut stages[..2] {
        list.sort_by_key(|d| d.batch_key())
    }
    stages[2].sort_by(|a, b| b.distance.total_cmp(&a.distance));
    stages
}
