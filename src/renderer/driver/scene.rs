use super::{Frame, Mat4, Vec2, Vec3, Vec4};
use bytemuck::{Pod, Zeroable};

#[derive(Clone, Copy)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub height: f32,
    pub near: f32,
    pub far: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            eye: Vec3::Z * 10.,
            target: Vec3::ZERO,
            up: Vec3::Y,
            height: 10.,
            near: 0.01,
            far: 100.,
        }
    }
}
impl Camera {
    pub fn forward(&self) -> Vec3 {
        (self.target - self.eye).normalize()
    }
    pub fn axes(&self) -> (Vec3, Vec3) {
        let f = self.forward();
        let right = f
            .cross(self.up)
            .try_normalize()
            .unwrap_or_else(|| f.any_orthonormal_vector());
        (right, right.cross(f))
    }
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let h = self.height * 0.5;
        let w = h * aspect;
        Mat4::orthographic_rh(-w, w, -h, h, self.near, self.far)
            * Mat4::look_at_rh(self.eye, self.target, self.axes().1)
    }
}
#[derive(Clone, Copy)]
pub struct Environment {
    pub background: Vec4,
    pub ambient: Vec3,
    pub fog_color: Vec3,
    pub fog_density: f32,
}
impl Default for Environment {
    fn default() -> Self {
        Self {
            background: Vec4::W,
            ambient: Vec3::ONE,
            fog_color: Vec3::ZERO,
            fog_density: 0.,
        }
    }
}
#[derive(Clone, Copy)]
pub struct Shadow {
    pub resolution: u32,
    pub bias: i32,
    pub slope_bias: f32,
    pub normal_offset: f32,
    pub caster_distance: f32,
}
impl Default for Shadow {
    fn default() -> Self {
        Self {
            resolution: 1024,
            bias: 2,
            slope_bias: 2.,
            normal_offset: 0.01,
            caster_distance: 50.,
        }
    }
}
#[derive(Clone, Copy)]
pub enum LightKind {
    Directional {
        shadow: Option<Shadow>,
    },
    Point {
        range: f32,
    },
    /// Cone half angles in radians.
    Spot {
        range: f32,
        inner: f32,
        outer: f32,
    },
}
#[derive(Clone, Copy)]
pub struct Light {
    pub kind: LightKind,
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
}
impl Default for Light {
    fn default() -> Self {
        Self {
            kind: LightKind::Point { range: 6. },
            position: Vec3::ZERO,
            direction: -Vec3::Y,
            color: Vec3::ONE,
            intensity: 1.,
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct View {
    vp: [[f32; 4]; 4],
    inverse: [[f32; 4]; 4],
    eye: [f32; 4],
    viewport: [f32; 4],
}
impl View {
    pub(super) fn new(vp: Mat4, eye: Vec3, size: Vec2) -> Self {
        Self {
            vp: vp.to_cols_array_2d(),
            inverse: vp.inverse().to_cols_array_2d(),
            eye: eye.extend(0.).into(),
            viewport: [size.x, size.y, 1. / size.x, 1. / size.y],
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Lighting {
    pub vp: [[f32; 4]; 4],
    sun: [f32; 4],
    power: [f32; 4],
    ambient: [f32; 4],
    locals: [[[f32; 4]; 4]; 8],
}
const _: () = assert!(size_of::<View>() == 160 && size_of::<Lighting>() == 624);

fn fit_shadow(vp: Mat4, dir: Vec3, s: Shadow) -> Mat4 {
    let view = Mat4::look_to_rh(Vec3::ZERO, dir, dir.any_orthonormal_vector());
    let m = view * vp.inverse();
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = -lo;
    for i in 0..8 {
        let p = m.transform_point3(Vec3::new(
            (i & 1) as f32 * 2. - 1.,
            (i & 2) as f32 - 1.,
            (i >> 2) as f32,
        ));
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let extent = (hi - lo).truncate() * 0.5;
    // Reserve one texel across the diameter so snapping never clips a receiver.
    let mut center = (hi + lo).truncate() * 0.5;
    let mut half = extent;
    if s.resolution > 1 {
        let step = extent * 2. / (s.resolution - 1) as f32;
        center = (center / step).round() * step;
        half += step * 0.5;
    }
    let min = center - half;
    let max = center + half;
    Mat4::orthographic_rh(min.x, max.x, min.y, max.y, -hi.z - s.caster_distance, -lo.z) * view
}
impl Lighting {
    pub(super) fn build(frame: &Frame, vp: Mat4, max_resolution: u32) -> (Self, Option<Shadow>) {
        let mut data = Self::zeroed();
        data.vp = Mat4::IDENTITY.to_cols_array_2d();
        let mut shadow = None;
        let mut locals = Vec::new();
        for l in &frame.lights {
            if let LightKind::Directional { shadow: settings } = l.kind {
                if data.sun[3] == 0.
                    && let Some(dir) = l.direction.try_normalize()
                {
                    data.sun = dir.extend(1.).into();
                    data.power = l.color.extend(l.intensity).into();
                    shadow = settings.map(|mut s| {
                        s.resolution = s.resolution.clamp(1, max_resolution);
                        s
                    });
                    if let Some(s) = shadow {
                        data.vp = fit_shadow(vp, dir, s).to_cols_array_2d()
                    }
                }
            } else {
                locals.push(l)
            }
        }
        locals.sort_by(|a, b| {
            let dist = |l: &Light| l.position.distance_squared(frame.camera().eye);
            dist(a).total_cmp(&dist(b))
        });
        data.ambient = frame
            .environment
            .ambient
            .extend(locals.len().min(8) as f32)
            .into();
        for (out, l) in data.locals.iter_mut().zip(locals) {
            let (range, outer, inner, spot) = match l.kind {
                LightKind::Point { range } => (range, 0., 0., 0.),
                LightKind::Spot {
                    range,
                    inner,
                    outer,
                } => (range, outer.cos(), inner.cos(), 1.),
                _ => unreachable!(),
            };
            *out = [
                l.position.extend(range).into(),
                l.color.extend(l.intensity).into(),
                l.direction.normalize_or_zero().extend(outer).into(),
                [inner, spot, 0., 0.],
            ];
        }
        (data, shadow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_lights_and_shadow_bounds() {
        let mut frame = Frame::new(Camera::default());
        for i in (1..=10).rev() {
            frame.lights.push(Light {
                position: frame.camera().eye + Vec3::X * i as f32,
                ..Default::default()
            })
        }
        frame.lights.push(Light {
            kind: LightKind::Directional {
                shadow: Some(Shadow::default()),
            },
            ..Default::default()
        });
        let vp = frame.camera().view_projection(1.5);
        let (lights, shadow) = Lighting::build(&frame, vp, 512);
        assert_eq!(shadow.unwrap().resolution, 512);
        assert_eq!(lights.ambient[3], 8.);
        assert_eq!(lights.locals[7][0][0], 8.);
        let light = Mat4::from_cols_array_2d(&lights.vp);
        // Above the camera's top edge, still a caster for the visible ground.
        let tree = Vec3::Y * 12.;
        assert!(vp.transform_point3(tree).y > 1.);
        let q = light.transform_point3(tree);
        assert!(q.x.abs() <= 1. && q.y.abs() <= 1. && (0.0..=1.).contains(&q.z));
    }
}
