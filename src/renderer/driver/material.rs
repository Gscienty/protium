use super::{Texture, Vec4};
#[derive(Clone, Copy)]
pub enum Alpha {
    Opaque,
    Mask(f32),
    Blend,
    Additive,
}
#[derive(Clone, Copy)]
pub struct Material<'a> {
    pub texture: Option<&'a Texture>,
    pub tint: Vec4,
    pub alpha: Alpha,
    pub unlit: bool,
    pub double_sided: bool,
    pub cast: bool,
    pub receive: bool,
}
impl Default for Material<'_> {
    fn default() -> Self {
        Self {
            texture: None,
            tint: Vec4::ONE,
            alpha: Alpha::Opaque,
            unlit: false,
            double_sided: false,
            cast: true,
            receive: true,
        }
    }
}
