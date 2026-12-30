use super::{Alpha, Camera, Mat4, Material, Vec2, Vec3, Vec4};
#[derive(Clone, Copy)]
pub enum Billboard {
    Fixed { right: Vec3, up: Vec3 },
    AroundY,
    CameraPlane,
}
#[derive(Clone, Copy)]
pub struct Sprite<'a> {
    pub feet: Vec3,
    pub facing: Billboard,
    pub pixels_per_unit: f32,
    /// Atlas x,y,width,height in pixels, measured from top left.
    pub rect: Vec4,
    pub pivot: Vec2,
    pub trim_origin: Vec2,
    pub material: Material<'a>,
}
impl Default for Sprite<'_> {
    fn default() -> Self {
        Self {
            feet: Vec3::ZERO,
            facing: Billboard::AroundY,
            pixels_per_unit: 32.,
            rect: Vec4::new(0., 0., 1., 1.),
            pivot: Vec2::new(0.5, 1.),
            trim_origin: Vec2::ZERO,
            material: Material {
                alpha: Alpha::Mask(0.5),
                cast: false,
                ..Default::default()
            },
        }
    }
}
pub(super) fn plane(origin: Vec3, x: Vec3, y: Vec3) -> Mat4 {
    Mat4::from_cols(
        x.extend(0.),
        y.extend(0.),
        y.cross(x).normalize_or_zero().extend(0.),
        origin.extend(1.),
    )
}
impl Sprite<'_> {
    pub fn model(&self, camera: &Camera) -> Mat4 {
        let (right, up) = match self.facing {
            Billboard::Fixed { right, up } => (right, up),
            Billboard::CameraPlane => camera.axes(),
            Billboard::AroundY => (
                (camera.axes().0 * Vec3::new(1., 0., 1.))
                    .try_normalize()
                    .unwrap_or(Vec3::X),
                Vec3::Y,
            ),
        };
        let p = (self.pivot - self.trim_origin) / self.pixels_per_unit;
        plane(
            self.feet - right * p.x + up * p.y,
            right * self.rect.z / self.pixels_per_unit,
            -up * self.rect.w / self.pixels_per_unit,
        )
    }
}
