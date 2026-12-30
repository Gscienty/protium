use super::{
    Alpha, Camera, Environment, Light, Mat4, Material, Mesh, Sprite, Texture, Vec2, Vec3, Vec4,
    sprite::plane,
};
pub struct Frame<'a> {
    camera: Camera,
    pub environment: Environment,
    pub lights: Vec<Light>,
    pub(super) items: Vec<Item<'a>>,
}
pub(super) struct Item<'a> {
    pub(super) mesh: Option<&'a Mesh>,
    pub(super) indices: std::ops::Range<u32>,
    pub(super) material: Material<'a>,
    pub(super) model: Mat4,
    pub(super) uv: Vec4,
}
impl<'a> Frame<'a> {
    pub fn new(camera: Camera) -> Self {
        Self {
            camera,
            environment: Default::default(),
            lights: vec![],
            items: vec![],
        }
    }
    pub fn camera(&self) -> &Camera {
        &self.camera
    }
    pub fn mesh(
        &mut self,
        mesh: &'a Mesh,
        indices: std::ops::Range<u32>,
        model: Mat4,
        material: Material<'a>,
    ) {
        assert!(
            indices.start < indices.end
                && indices.end <= mesh.index_count()
                && indices.len().is_multiple_of(3)
        );
        self.items.push(Item {
            mesh: Some(mesh),
            indices,
            model,
            material,
            uv: Vec4::new(0., 0., 1., 1.),
        })
    }
    pub(super) fn quad(&mut self, model: Mat4, rect: Vec4, mut material: Material<'a>) {
        material.double_sided = true;
        let size = material.texture.map_or(Vec2::ONE, Texture::size);
        self.items.push(Item {
            mesh: None,
            indices: 0..6,
            model,
            material,
            uv: rect / Vec4::new(size.x, size.y, size.x, size.y),
        })
    }
    pub fn sprite(&mut self, s: Sprite<'a>) {
        self.quad(s.model(&self.camera), s.rect, s.material)
    }
    /// Use a soft alpha disk as the texture. Contact is the current support point.
    pub fn blob_shadow(
        &mut self,
        contact: Vec3,
        normal: Vec3,
        radius: Vec2,
        opacity: f32,
        texture: &'a Texture,
    ) {
        let n = normal.normalize();
        let x = n.any_orthonormal_vector() * radius.x;
        let y = x.normalize().cross(n) * radius.y;
        let size = texture.size();
        self.quad(
            plane(contact + n * 0.001 - x - y, x * 2., y * 2.),
            Vec4::new(0., 0., size.x, size.y),
            Material {
                texture: Some(texture),
                alpha: Alpha::Blend,
                cast: false,
                receive: false,
                unlit: true,
                tint: Vec3::ZERO.extend(opacity),
                ..Default::default()
            },
        )
    }
}
