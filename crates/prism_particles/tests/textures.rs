//! `#[texture]` fields of a `ParticleModule` (prism-9g0.8): a texture (and a sampler) bound in the
//! simulation kernel and in the world pass, read from `spawn()`, `update()` and a hook.
//!
//! The image is 4x1 (nearest sampler): texel `i` is `i / 3` in red. A particle reads the texel of
//! its birth index (`textureLoad`) and samples the same texel (`textureSampleLevel` at its centre);
//! its `on_death` hook reads texel 3 on its own. All three travel back in a typed event.

use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_gpu::{Extent3d, TextureDimension, TextureFormat};
use prism_particles::Spawn;
use prism_particles::prelude::*;
use prism_test::{GpuTestContext, prism_test};

#[prism_particles::__private::gpu::gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct TexEvent {
    loaded: f32,
    sampled: f32,
    hook: f32,
    index: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    shader = "vfx/noisy.wesl",
    capacity = 64,
    on_death,
    events(TexEvent, capacity = 64)
)]
struct Noisy {
    #[param]
    unused: f32,
    #[texture(sampler)]
    noise: Handle<Image>,
}

#[derive(Resource, Default)]
struct Seen(Vec<TexEvent>);

fn collect(mut r: MessageReader<ParticleEvent<TexEvent>>, mut seen: ResMut<Seen>) {
    for e in r.read() {
        seen.0.push(e.payload);
    }
}

fn noise_image() -> Image {
    let mut texels = Vec::new();
    for i in 0..4u32 {
        let v = (i as f32 / 3.0 * 255.0).round() as u8;
        texels.extend_from_slice(&[v, 0, 0, 255]);
    }
    let mut img = Image::new(
        Extent3d {
            width: 4,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    img.sampler = ImageSampler::nearest();
    img
}

#[prism_test]
fn a_texture_field_is_read_by_the_simulation_and_by_a_hook(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            1.0 / 60.0,
        )))
        .init_resource::<Seen>()
        .add_systems(Update, collect)
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            PrismParticlesPlugin,
        ))
        .add_particle_module::<Noisy>();
    gpu.set_frame_budget(3000);
    let noise = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(noise_image());
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<Noisy>>()
        .add(Noisy { unused: 0.0, noise });
    // An entity emitter plays its own clock.
    gpu.spawn((
        ParticleEmitter::new(Emitter::new(module).capacity(64).spawn(Spawn::burst(32))),
        Transform::default(),
    ));
    gpu.update_until("the events", 1800, |w: &mut World| {
        w.resource::<Seen>().0.len() >= 32
    });
    let seen = gpu.world().resource::<Seen>().0.clone();
    assert_eq!(seen.len(), 32, "one death event per particle");
    for e in &seen {
        let texel = e.index / 3.0;
        assert!(
            (e.loaded - texel).abs() < 1.0 / 255.0,
            "`textureLoad` in spawn(): {e:?}"
        );
        assert!(
            (e.sampled - texel).abs() < 1.0 / 255.0,
            "`textureSampleLevel` in update(): {e:?}"
        );
        assert!(
            (e.hook - 1.0).abs() < 1.0 / 255.0,
            "`textureLoad` in the world pass's hook: {e:?}"
        );
    }
    let mut kinds: Vec<u32> = seen.iter().map(|e| e.index as u32).collect();
    kinds.sort_unstable();
    kinds.dedup();
    assert_eq!(kinds, [0, 1, 2, 3], "every texel was read");
}
