//! `StdParticleMaterial` (VFX session V1): a soft disc without a texture, a flipbook that plays
//! over the particle's life, the blend modes and the soft fade against the scene depth. Rendered
//! offscreen with time frozen, so the captures are stable.
#![allow(deprecated)] // these tests drive the `ParticleEffect` wrapper

use std::time::Duration;

use bevy::camera::RenderTarget;
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_gpu::TextureFormat;
use prism_material::Blend;
use prism_test::{GpuTestContext, Rgba8Image, prism_test};
use prism_vfx::prelude::*;

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/std_quads.wesl", capacity = 64)]
struct StdQuads {
    #[param]
    spacing: f32,
    #[param]
    size: f32,
    #[param]
    alpha: f32,
    #[param]
    use_frames: f32,
}

const DT: f32 = 1.0 / 60.0;
const SIZE: u32 = 256;

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            DT,
        )))
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            prism_vfx::PrismVfxPlugin,
        ))
        .add_vfx_module::<StdQuads>();
    gpu.set_frame_budget(3000);
}

/// An offscreen camera 6 m from the origin, no tone mapping (the pixels are the shader's colors).
fn camera(gpu: &mut GpuTestContext, background: Color, prepass: bool) -> Handle<Image> {
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            SIZE,
            SIZE,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let mut cam = gpu.world_mut().spawn((
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(background),
            ..default()
        },
        RenderTarget::Image(target.clone().into()),
        Msaa::Off,
        Tonemapping::None,
        DebandDither::Disabled,
        Transform::from_xyz(0.0, 0.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    if prepass {
        cam.insert(DepthPrepass);
    }
    target
}

/// A 2×2 flipbook: red, green / blue, white (row by row from the top-left).
fn flipbook_image(gpu: &mut GpuTestContext) -> Handle<Image> {
    let cell = 8u32;
    let colors: [[u8; 4]; 4] = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
    ];
    let mut data = Vec::new();
    for y in 0..2 * cell {
        for x in 0..2 * cell {
            data.extend_from_slice(&colors[((y / cell) * 2 + x / cell) as usize]);
        }
    }
    let mut img = Image::new(
        bevy::render::render_resource::Extent3d {
            width: 2 * cell,
            height: 2 * cell,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        default(),
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::nearest());
    gpu.world_mut().resource_mut::<Assets<Image>>().add(img)
}

struct Scene {
    spacing: f32,
    size: f32,
    alpha: f32,
    use_frames: f32,
}

fn spawn_quads(gpu: &mut GpuTestContext, scene: Scene, material: StdParticleMaterial) {
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<StdQuads>>()
        .add(StdQuads {
            spacing: scene.spacing,
            size: scene.size,
            alpha: scene.alpha,
            use_frames: scene.use_frames,
        });
    let material = gpu
        .world_mut()
        .resource_mut::<Assets<StdParticleMaterial>>()
        .add(material);
    gpu.spawn((
        ParticleEffect::new(module)
            .burst(4)
            .render(ParticleRender::billboard(material))
            .with_stats(),
        Transform::IDENTITY,
    ));
}

/// Lets the particles spawn, then freezes time and captures the camera.
fn capture(gpu: &mut GpuTestContext, target: &Handle<Image>) -> Rgba8Image {
    gpu.update_until("the quads", 1500, |w: &mut World| {
        let mut q = w.query::<&ParticleEffectStats>();
        q.iter(w).any(|s| s.updates > 0 && s.alive == 4)
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(6);
    gpu.capture_target(target)
}

/// The pixel column of the center of quad `k` (the camera is 6 m away, 45° vertical FOV).
fn column(k: u32, spacing: f32) -> u32 {
    let x = (k as f32 - 1.5) * spacing;
    let ndc = x / (6.0 * (22.5f32).to_radians().tan());
    (SIZE as f32 / 2.0 * (1.0 + ndc)) as u32
}

/// sRGB value of a gray to linear.
fn to_linear(c: f32) -> f32 {
    LinearRgba::from(Srgba::new(c, c, c, 1.0)).red
}

fn near(p: [u8; 4], rgb: [u8; 3], tol: u8) -> bool {
    p[..3].iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= tol)
}

#[prism_test]
fn a_plain_particle_is_a_soft_disc(gpu: &mut GpuTestContext) {
    setup(gpu);
    let target = camera(gpu, Color::BLACK, false);
    spawn_quads(
        gpu,
        Scene {
            spacing: 1.2,
            size: 1.0,
            alpha: 1.0,
            use_frames: 0.0,
        },
        StdParticleMaterial::default(),
    );
    let img = capture(gpu, &target);
    let (cx, cy) = (column(1, 1.2), SIZE / 2);
    // The center of the disc is the particle's color (white); a corner of its quad is empty.
    let c = img.pixel(cx, cy);
    assert!(near(c, [255, 255, 255], 6), "disc center {c:?}");
    let quad_px = (1.0 / (6.0 * 22.5f32.to_radians().tan()) * SIZE as f32 / 2.0) as u32;
    let corner = img.pixel(cx + quad_px / 2 - 2, cy + quad_px / 2 - 2);
    assert!(near(corner, [0, 0, 0], 6), "quad corner {corner:?}");
    // Between the quads there is nothing.
    let gap = img.pixel((column(1, 1.2) + column(2, 1.2)) / 2, cy);
    assert!(near(gap, [0, 0, 0], 6), "gap {gap:?}");
}

#[prism_test]
fn the_flipbook_plays_over_the_life(gpu: &mut GpuTestContext) {
    setup(gpu);
    let target = camera(gpu, Color::BLACK, false);
    let texture = flipbook_image(gpu);
    spawn_quads(
        gpu,
        Scene {
            spacing: 1.2,
            size: 1.0,
            alpha: 1.0,
            use_frames: 1.0,
        },
        StdParticleMaterial::default()
            .with_texture(texture)
            .with_flipbook(Flipbook {
                columns: 2,
                rows: 2,
                fps: 0.0,
                blend_frames: false,
            }),
    );
    let img = capture(gpu, &target);
    let cy = SIZE / 2;
    // Quad k shows frame k: red, green, blue, white.
    let want = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];
    for (k, rgb) in want.iter().enumerate() {
        let p = img.pixel(column(k as u32, 1.2), cy);
        assert!(near(p, *rgb, 6), "frame {k}: {p:?}, want {rgb:?}");
    }
}

#[prism_test]
fn blend_modes_differ(gpu: &mut GpuTestContext) {
    setup(gpu);
    let gray = Color::srgb(0.4, 0.4, 0.4);
    let mut centers = Vec::new();
    for blend in [Blend::AlphaBlend, Blend::Additive] {
        let target = camera(gpu, gray, false);
        spawn_quads(
            gpu,
            Scene {
                spacing: 1.2,
                size: 1.0,
                alpha: 0.5,
                use_frames: 0.0,
            },
            StdParticleMaterial::default().with_blend(blend),
        );
        let img = capture(gpu, &target);
        centers.push(img.pixel(column(1, 1.2), SIZE / 2));
        // Next scene: a fresh world state for the second blend.
        let mut q = gpu
            .world_mut()
            .query_filtered::<Entity, Or<(With<ParticleEffect>, With<Camera>)>>();
        let all: Vec<Entity> = q.iter(gpu.world()).collect();
        for e in all {
            gpu.world_mut().despawn(e);
        }
        gpu.app()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
                DT,
            )));
        gpu.update_n(4);
    }
    let (alpha, additive) = (centers[0], centers[1]);
    // Alpha: 0.5 white over mid gray; additive: 0.5 white added to it (brighter, clamped).
    let to_lin = |c: u8| to_linear(c as f32 / 255.0);
    let (a, d) = (to_lin(alpha[0]), to_lin(additive[0]));
    let g = to_linear(0.4);
    assert!(
        (a - (0.5 * g + 0.5)).abs() < 0.03,
        "alpha blend: {a} vs {}",
        0.5 * g + 0.5
    );
    assert!(
        (d - (g + 0.5).min(1.0)).abs() < 0.03,
        "additive: {d} vs {}",
        (g + 0.5).min(1.0)
    );
    assert!(d > a, "additive is brighter");
}

#[prism_test]
fn soft_fade_follows_the_depth(gpu: &mut GpuTestContext) {
    setup(gpu);
    let wall_color = Color::srgb(0.2, 0.3, 0.8);
    let target = camera(gpu, Color::BLACK, true);
    // An unlit wall at z = 0 and the quads 0.1 m in front of it.
    let mesh = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(20.0, 20.0, 0.01));
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color: wall_color,
            unlit: true,
            ..default()
        });
    gpu.spawn((
        Mesh3d(mesh),
        MeshMaterial3d(mat),
        Transform::from_xyz(0.0, 0.0, 0.0),
    ));
    // Quads 0.1 m in front of the wall; the soft fade distance is 0.5 m.
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<StdQuads>>()
        .add(StdQuads {
            spacing: 1.2,
            size: 1.0,
            alpha: 1.0,
            use_frames: 0.0,
        });
    let soft = gpu
        .world_mut()
        .resource_mut::<Assets<StdParticleMaterial>>()
        .add(StdParticleMaterial::default().with_soft_fade(0.5));
    let hard = gpu
        .world_mut()
        .resource_mut::<Assets<StdParticleMaterial>>()
        .add(StdParticleMaterial::default());
    // Two effects: the same quads, one soft and one hard, 3 m apart on y.
    for (m, y) in [(soft, 1.5), (hard, -1.5)] {
        gpu.spawn((
            ParticleEffect::new(module.clone())
                .burst(4)
                .render(ParticleRender::billboard(m))
                .with_stats(),
            Transform::from_xyz(0.0, y, 0.1 + 0.005),
        ));
    }
    gpu.update_until("both effects", 1500, |w: &mut World| {
        let mut q = w.query::<&ParticleEffectStats>();
        q.iter(w).filter(|s| s.updates > 0 && s.alive == 4).count() == 2
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(6);
    let img = gpu.capture_target(&target);
    let wall = img.pixel(SIZE - 8, SIZE / 2);
    let row = |y: f32| {
        let ndc = y / (6.0 * 22.5f32.to_radians().tan());
        (SIZE as f32 / 2.0 * (1.0 - ndc)) as u32
    };
    let soft_px = img.pixel(column(1, 1.2), row(1.5));
    let hard_px = img.pixel(column(1, 1.2), row(-1.5));
    // Hard: the disc's center is white. Soft: depth difference 0.1 / 0.5 = 0.2 of the particle.
    assert!(near(hard_px, [255, 255, 255], 6), "hard {hard_px:?}");
    let lin = |c: u8| to_linear(c as f32 / 255.0);
    let (w, s) = (lin(wall[0]), lin(soft_px[0]));
    let a = (s - w) / (1.0 - w);
    println!("soft fade: wall {wall:?}, soft {soft_px:?}, alpha {a:.3} (want 0.2)");
    assert!((a - 0.2).abs() < 0.06, "soft fade alpha {a}, want ~0.2");
    // And the soft one is closer to the wall than the hard one.
    assert!(soft_px[0] < hard_px[0]);
}
