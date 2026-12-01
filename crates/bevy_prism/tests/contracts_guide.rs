//! The raw-`Kernel` sparks of `docs/guide/contracts.md` (prism-3xc.16): the Rust side of the guide
//! snippet and its real shader, `assets/shaders/sparks_raw.wesl`, checked against each other on the
//! CPU (WESL composition, reflection and binding validation; no GPU). The `ParticleModule` side of the
//! guide is the `Sparks` effect of the `vfx` example (`assets/vfx/sparks.wesl`). The guide's Rust
//! blocks are compiled as doctests by `bevy_prism`.

use bevy::prelude::*;
use bevy::shader::Shader;
use bevy_prism::prelude::*;
use prism_compute::validate_kernel;
use prism_shader::reflect;

#[gpu_type(auto_pad)]
#[derive(Clone, Copy)]
struct Spark {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
}

#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy)]
struct SparkParams {
    dt: f32,
    gravity: f32,
    speed: f32,
    frame: u32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/sparks_raw.wesl", entry = "update")]
struct SparksRaw {
    #[storage(read_write)]
    sparks: GpuBuffer<Spark>,
    #[param]
    params: SparkParams,
}

#[test]
fn raw_sparks_shader_matches_the_kernel_bindings() {
    let user = include_str!("../assets/shaders/sparks_raw.wesl");
    let mut shaders = Assets::<Shader>::default();
    let (module, src) = SparksRaw::generated_module();
    let _generated = shaders.add(Shader::from_wesl(
        src,
        prism_shader::module_asset_path(module),
    ));
    let handle = shaders.add(Shader::from_wesl(
        user.to_string(),
        "shaders/sparks_raw.wesl",
    ));
    let reflection = reflect(&shaders, &handle, &[]).expect("the shader composes");
    let validated = validate_kernel(
        SparksRaw::NAME,
        SparksRaw::MODULE,
        "update",
        &SparksRaw::bindings(),
        &reflection,
    )
    .expect("the bindings match the Rust declaration");
    assert_eq!(validated.entry.workgroup_size, [64, 1, 1]);
}
