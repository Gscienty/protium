use super::{Frame, Mat4, Material, Vec3, Vec4, sprite::plane};
#[derive(Clone, Copy)]
pub struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub lifetime: f32,
    pub rotation: f32,
}
pub struct Effect {
    pub velocity: [Vec3; 2],
    pub lifetime: [f32; 2],
    pub gravity: Vec3,
    /// Linear curves from birth to death.
    pub size: [f32; 2],
    pub color: [Vec4; 2],
    pub angular_speed: f32,
}
impl Default for Effect {
    fn default() -> Self {
        Self {
            velocity: [Vec3::Y; 2],
            lifetime: [1.; 2],
            gravity: Vec3::ZERO,
            size: [1.; 2],
            color: [Vec4::ONE, Vec3::ONE.extend(0.)],
            angular_speed: 0.,
        }
    }
}
pub struct ParticleEmitter {
    pub effect: Effect,
    pub rate: f32,
    pub playing: bool,
    pub transform: Mat4,
    pub dropped: u64,
    local: bool,
    capacity: usize,
    particles: Vec<Particle>,
    fraction: f64,
    seed: u32,
}
impl ParticleEmitter {
    pub fn new(capacity: usize, seed: u32, local: bool) -> Self {
        Self {
            capacity,
            seed,
            local,
            particles: Vec::with_capacity(capacity),
            fraction: 0.,
            rate: 0.,
            playing: true,
            transform: Mat4::IDENTITY,
            dropped: 0,
            effect: Default::default(),
        }
    }
    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }
    /// Run once per fixed simulation step. Bursts also work while continuous emission is paused.
    pub fn step(&mut self, dt: f32, burst: u32) {
        assert!(dt.is_finite() && dt >= 0. && self.rate.is_finite() && self.rate >= 0.);
        let e = &self.effect;
        self.particles.retain_mut(|p| {
            p.age += dt;
            p.velocity += e.gravity * dt;
            p.position += p.velocity * dt;
            p.rotation += e.angular_speed * dt;
            p.age < p.lifetime
        });
        if self.playing {
            self.fraction += self.rate as f64 * dt as f64
        }
        let count = (self.fraction as u64).saturating_add(burst as u64);
        self.fraction = self.fraction.fract();
        let spawn = count.min((self.capacity - self.particles.len()) as u64);
        self.dropped = self.dropped.saturating_add(count - spawn);
        let mut random = || {
            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.seed >> 8) as f32 / 16777216.
        };
        let m = if self.local {
            Mat4::IDENTITY
        } else {
            self.transform
        };
        for _ in 0..spawn {
            let v = e.velocity[0]
                + (e.velocity[1] - e.velocity[0]) * Vec3::new(random(), random(), random());
            let lifetime = e.lifetime[0] + (e.lifetime[1] - e.lifetime[0]) * random();
            if lifetime > 0. {
                self.particles.push(Particle {
                    position: m.transform_point3(Vec3::ZERO),
                    velocity: m.transform_vector3(v),
                    age: 0.,
                    lifetime,
                    rotation: 0.,
                })
            }
        }
    }
}
impl<'a> Frame<'a> {
    pub fn particle(
        &mut self,
        center: Vec3,
        size: f32,
        rotation: f32,
        rect: Vec4,
        mut material: Material<'a>,
    ) {
        let (r, u) = self.camera().axes();
        let (s, c) = rotation.sin_cos();
        let x = (r * c + u * s) * size;
        let y = (r * s - u * c) * size;
        material.cast = false;
        self.quad(plane(center - (x + y) * 0.5, x, y), rect, material)
    }
    pub fn emitter(&mut self, emitter: &ParticleEmitter, rect: Vec4, material: Material<'a>) {
        let e = &emitter.effect;
        for p in emitter.particles() {
            let center = if emitter.local {
                emitter.transform.transform_point3(p.position)
            } else {
                p.position
            };
            let t = p.age / p.lifetime;
            let tint = material.tint * e.color[0].lerp(e.color[1], t);
            self.particle(
                center,
                e.size[0] + (e.size[1] - e.size[0]) * t,
                p.rotation,
                rect,
                Material { tint, ..material },
            )
        }
    }
}
