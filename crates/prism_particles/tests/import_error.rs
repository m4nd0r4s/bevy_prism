//! An unresolved `import prism_generated::<module>` in a module's WESL is an error that names the
//! module the file should import (prism-9g0.33.16), not a type whose dispatches queue forever.

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use prism_particles::prelude::*;
use prism_particles::{InstanceInput, Spawn};
use prism_shader::ShaderError;
use prism_test::{GpuTestContext, prism_test};

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/bad_import.wesl", capacity = 64)]
struct BadImport {
    #[param]
    life: f32,
}

static BAD: EmitterType = EmitterType::new("bad_import_type");

#[prism_test]
fn a_wrong_generated_import_is_an_error_that_names_the_expected_module(gpu: &mut GpuTestContext) {
    let errors: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = errors.clone();
    gpu.app()
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            PrismParticlesPlugin,
        ))
        .add_particle_module::<BadImport>()
        .add_systems(Last, move |mut r: MessageReader<ShaderError>| {
            for e in r.read() {
                sink.lock().unwrap().push(format!(
                    "{} | {:?} | {:?}",
                    e.0.message, e.0.help, e.0.notes
                ));
            }
        });
    gpu.set_frame_budget(3000);
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<BadImport>>()
        .add(BadImport { life: 1.0 });
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .define(
            &BAD,
            Emitter::new(module).capacity(64).spawn(Spawn::burst(8)),
        )
        .expect("define");
    gpu.update_until("the arena", 1200, |w: &mut World| {
        w.resource::<ParticleTypes>().buffers(&BAD).is_some()
    });
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .start(&BAD, InstanceInput::default())
        .expect("start");
    gpu.update_n(30);
    let errors = errors.lock().unwrap();
    println!("{errors:#?}");
    assert!(
        errors
            .iter()
            .any(|e| e.contains("imports `prism_generated::bad_imports`")
                && e.contains("are in `prism_generated::bad_import`")),
        "an error that names the module the file imports and the one it should import: {errors:#?}"
    );
    // 30 frames: it comes when the file loads, before the shader watch's grace period (60).
}
