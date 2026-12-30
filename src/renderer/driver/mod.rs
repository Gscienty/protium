//! Single-camera forward renderer. Keep uploaded meshes and textures across frames.
//! Coordinates are right handed, Y up. Colors and light intensities are linear.
mod batch;
mod bindings;
mod device;
mod frame;
mod material;
mod particles;
mod passes;
mod pipeline;
mod resources;
mod scene;
mod shader;
mod sprite;
#[cfg(test)]
mod tests;
mod upload;

pub use batch::Stats;
pub use device::Driver;
pub use frame::Frame;
pub use glam::{Mat4, Vec2, Vec3, Vec4};
pub use material::{Alpha, Material};
pub use particles::{Effect, Particle, ParticleEmitter};
pub use resources::{Mesh, Texture, Vertex};
pub use scene::{Camera, Environment, Light, LightKind, Shadow};
pub use sprite::{Billboard, Sprite};
