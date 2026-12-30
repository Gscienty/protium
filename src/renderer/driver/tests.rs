use super::resources::image;
use super::*;
use wgpu as w;
#[test]
fn trimmed_frames_keep_the_anchor() {
    let mut f = Frame::new(Camera::default());
    for x in [0., 4.] {
        let s = Sprite {
            rect: Vec4::new(0., 0., 32. - x, 48.),
            trim_origin: Vec2::new(x, 2.),
            pivot: Vec2::new(16., 50.),
            feet: Vec3::new(2., 3., 1.),
            ..Default::default()
        };
        f.sprite(s);
        let q = Vec3::new((16. - x) / (32. - x), 1., 0.);
        assert!(
            f.items
                .last()
                .unwrap()
                .model
                .transform_point3(q)
                .abs_diff_eq(s.feet, 1e-6)
        );
    }
}
#[test]
fn bounded_emission_and_spaces() {
    for local in [false, true] {
        let mut e = ParticleEmitter::new(2, 42, local);
        e.rate = 2.;
        e.step(0.25, 0);
        assert!(e.particles().is_empty());
        e.step(0.25, 3);
        assert_eq!((e.particles().len(), e.dropped), (2, 2));
        e.transform = Mat4::from_translation(Vec3::X);
        let mut frame = Frame::new(Camera::default());
        frame.emitter(&e, Vec4::new(0., 0., 1., 1.), Material::default());
        let center = frame.items[0]
            .model
            .transform_point3(Vec3::new(0.5, 0.5, 0.));
        assert_eq!(center, if local { Vec3::X } else { Vec3::ZERO });
        e.playing = false;
        e.step(1., 0);
        assert!(e.particles().is_empty());
    }
}

#[test]
fn submit_world() {
    let (device, queue) = w::Device::noop(&Default::default());
    let format = w::TextureFormat::Rgba8UnormSrgb;
    let mut driver = Driver::new(&device, &queue, format);
    let output = |size| {
        image(
            &device,
            size,
            size,
            format,
            w::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default())
    };
    let tex = driver.texture(2, 1, &[255, 255, 255, 255, 0, 0, 0, 0]);
    let mesh = Mesh::quad(&device);
    let mut f = Frame::new(Camera::default());
    for _ in 0..100 {
        f.mesh(&mesh, 0..6, Mat4::IDENTITY, Material::default())
    }
    let stats = driver.draw(&f, &output(16), 16, 16);
    assert_eq!((stats.instances, stats.opaque_batches), (100, 1));
    f.lights.push(Light {
        kind: LightKind::Directional {
            shadow: Some(Shadow::default()),
        },
        direction: Vec3::new(1., -1., -1.),
        ..Default::default()
    });
    f.sprite(Sprite {
        material: Material {
            texture: Some(&tex),
            alpha: Alpha::Mask(0.5),
            cast: true,
            ..Default::default()
        },
        ..Default::default()
    });
    f.mesh(
        &mesh,
        0..6,
        Mat4::from_scale(Vec3::ZERO),
        Material::default(),
    );
    f.mesh(
        &mesh,
        0..6,
        Mat4::from_translation(Vec3::X * 500.),
        Material::default(),
    );
    for (z, alpha) in [
        (1., Alpha::Blend),
        (-1., Alpha::Blend),
        (0., Alpha::Additive),
    ] {
        f.particle(
            Vec3::Z * z,
            1.,
            0.,
            Vec4::new(0., 0., 1., 1.),
            Material {
                alpha,
                ..Default::default()
            },
        );
    }
    let stats = driver.draw(&f, &output(32), 32, 32);
    assert_eq!(
        (
            stats.shadow_batches,
            stats.opaque_batches,
            stats.blend_batches
        ),
        (2, 2, 3)
    );
    assert_eq!((stats.singular, stats.culled), (1, 1));
    f.lights.clear();
    assert_eq!(driver.draw(&f, &output(32), 32, 32).shadow_batches, 0);
    assert_eq!(driver.shadow_depth.texture().width(), 1);
}
