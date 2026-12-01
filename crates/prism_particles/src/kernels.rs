//! The `prism_particles` kernels: the per-module simulation ([`ParticleSim`], generated from a
//! template that calls the user's `spawn()`/`update()` through the module's layout) and the fixed
//! steps (begin, per-camera keys/collision, split, instance gather, stats). The fixed shaders are
//! registered as `embedded://prism_particles/k/<kernel>.wesl`; the simulation one as
//! `prism_gen/particles_<module>.wesl` (stable handle, like the material templates).

use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::math::Vec4;
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use prism_compute::prelude::*;
use prism_compute::{Access, KernelBinding, KernelResource};
use prism_gpu::{GpuBuffer, GpuType};
use prism_instances::InstanceTransform;

use crate::layout::ParticleLayout;
use crate::module::{LutKind, ParticleModule};
use crate::types::{
    KeyId, Particle, ParticleCollideSettings, ParticleCore, ParticleFrame, ParticleGatherSettings,
};

/// Start of an effect's frame (one thread).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_begin.wesl")]
pub(crate) struct ParticleBegin {
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
}

/// Per-camera key and alive flag, without collision.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_keys.wesl")]
pub(crate) struct ParticleKeys {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(write)]
    pub pairs: GpuBuffer<KeyId>,
    #[storage(write)]
    pub flags: GpuBuffer<u32>,
    #[view]
    pub view: ViewBinding,
}

/// Collision against the prepass depth, key and alive flag, per camera.
#[derive(Kernel, Clone)]
#[kernel(
    shader = "embedded://prism_particles/k/particle_collide.wesl",
    name = "particle_collide"
)]
pub(crate) struct ParticleCollideKernel {
    #[storage(read_write)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(write)]
    pub pairs: GpuBuffer<KeyId>,
    #[storage(write)]
    pub flags: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
    #[uniform]
    pub settings: ParticleCollideSettings,
    #[view]
    pub view: ViewBinding,
    #[view(depth)]
    pub depth: ViewBinding,
    #[view(normal)]
    pub normal: ViewBinding,
}

/// Compacted pairs → keys and values.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_split.wesl")]
pub(crate) struct ParticleSplit {
    #[storage(read)]
    pub alive: GpuBuffer<KeyId>,
    #[storage(read)]
    pub count: GpuBuffer<u32>,
    #[storage(write)]
    pub keys: GpuBuffer<u32>,
    #[storage(write)]
    pub vals: GpuBuffer<u32>,
}

/// The drawn instances, in `vals` order.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_gather.wesl")]
pub(crate) struct ParticleGather {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    /// The cold buffer, read as `vec4`s with the layout's stride.
    #[storage(read)]
    pub looks: GpuBuffer<Vec4>,
    #[storage(read)]
    pub vals: GpuBuffer<u32>,
    #[storage(read)]
    pub count: GpuBuffer<u32>,
    #[storage(write)]
    pub draw: GpuBuffer<InstanceTransform>,
    /// Per-particle extras (`ParticleMaterial::EXTRAS`); a one-element dummy otherwise.
    #[storage(write)]
    pub extras: GpuBuffer<Vec4>,
    #[param]
    pub settings: ParticleGatherSettings,
}

/// Inversions and live count for the CPU (`ParticleEffect::with_stats`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_stats.wesl")]
pub(crate) struct ParticleStats {
    #[storage(read)]
    pub keys: GpuBuffer<u32>,
    #[storage(read)]
    pub count: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
}

/// Sources of the fixed kernels.
const FIXED: &[(&str, &str)] = &[
    ("particle_begin", include_str!("wesl/begin.wesl")),
    ("particle_keys", include_str!("wesl/keys.wesl")),
    ("particle_collide", include_str!("wesl/collide.wesl")),
    ("particle_split", include_str!("wesl/split.wesl")),
    ("particle_gather", include_str!("wesl/gather.wesl")),
    ("particle_stats", include_str!("wesl/stats.wesl")),
];

/// Simulation template (`{{NAME}}` = effect name, `{{USER}}` = user module).
pub(crate) const SIM_TEMPLATE: &str = include_str!("wesl/sim.wesl.in");

/// Embeds a shader that ships inside the crate: `rel` is its `embedded://` path
/// (`prism_particles/std_particle.wesl`).
pub(crate) fn embed_shader(app: &mut App, rel: &str, source: &str) {
    embed(app, rel, source.to_string());
}

fn embed(app: &mut App, rel: &str, source: String) {
    let world = app.world_mut();
    world.init_resource::<EmbeddedAssetRegistry>();
    world.resource::<EmbeddedAssetRegistry>().insert_asset(
        PathBuf::from("prism_particles/src/wesl").join(rel),
        Path::new(rel),
        source.into_bytes(),
    );
}

/// Registers the fixed shaders and kernels (idempotent through `add_kernel`).
pub(crate) fn register_fixed(app: &mut App) {
    for (name, src) in FIXED {
        embed(
            app,
            &format!("prism_particles/k/{name}.wesl"),
            (*src).to_string(),
        );
    }
    app.add_kernel::<ParticleBegin>()
        .add_kernel::<ParticleKeys>()
        .add_kernel::<ParticleCollideKernel>()
        .add_kernel::<ParticleSplit>()
        .add_kernel::<ParticleGather>()
        .add_kernel::<ParticleStats>();
}

/// `materials/rock.wesl` → `package::materials::rock` (the WESL path of a shader loaded by the
/// `AssetServer`).
pub fn user_module_path(asset_path: &str) -> String {
    // A shader that ships inside a crate (`embedded://prism_particles/std_particle.wesl`) is the
    // module `prism_particles::std_particle`, the same mapping as the generated modules.
    if let Some(rest) = asset_path.strip_prefix("embedded://") {
        let p = rest
            .strip_suffix(".wesl")
            .or_else(|| rest.strip_suffix(".wgsl"))
            .unwrap_or(rest);
        return p
            .split('/')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("::");
    }
    let p = asset_path.trim_start_matches('/');
    let p = p
        .strip_suffix(".wesl")
        .or_else(|| p.strip_suffix(".wgsl"))
        .unwrap_or(p);
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    format!("package::{}", parts.join("::"))
}

/// Source of the simulation shader of module `M`.
pub fn sim_source<M: ParticleModule>() -> String {
    let info = M::info();
    let desc = <M::Layout as ParticleLayout>::desc();
    SIM_TEMPLATE
        .replace("{{NAME}}", M::NAME)
        .replace("{{USER}}", &user_module_path(info.shader))
        .replace("{{LAYOUT}}", &desc.module)
        .replace("{{L}}", &desc.struct_name)
        .replace(
            "{{INTEGRATE}}",
            if info.integrate { "true" } else { "false" },
        )
}

/// Asset path of a module's generated simulation shader (outside `embedded://`: the user
/// module's `package::` has to resolve in the default asset source).
pub fn sim_asset_path(name: &str) -> String {
    format!("prism_gen/particles_{name}.wesl")
}

/// Stable handle (UUID derived from the name) of a module's simulation shader.
pub fn sim_handle(name: &str) -> Handle<Shader> {
    fn fnv(seed: u64, bytes: &[u8]) -> u64 {
        let mut h = seed;
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
    let key = sim_asset_path(name);
    let hi = fnv(0xcbf2_9ce4_8422_2325, key.as_bytes());
    let lo = fnv(0x5646_585f_5349_4d00, key.as_bytes());
    Handle::Uuid(
        bevy::asset::uuid::Uuid::from_u128((u128::from(hi) << 64) | u128::from(lo)),
        PhantomData,
    )
}

/// Publishes a layout's modules: the cold struct (`<layout>_cold`) and the layout's own module.
/// Idempotent.
pub(crate) fn register_layout<L: ParticleLayout>(app: &mut App) {
    use prism_gpu::GpuTypeAppExt;
    use prism_shader::GeneratedModulesAppExt;
    if !app.world().contains_resource::<Assets<Shader>>() {
        return;
    }
    app.register_gpu_type::<L::Cold>();
    app.register_wesl_module(L::MODULE, L::wesl());
}

/// Registers the simulation shader and kernel of `M`.
pub(crate) fn register_sim<M: ParticleModule>(app: &mut App) {
    register_layout::<M::Layout>(app);
    if let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() {
        let _ = shaders.insert(
            sim_handle(M::NAME).id(),
            Shader::from_wesl(sim_source::<M>(), sim_asset_path(M::NAME)),
        );
    }
    app.add_kernel::<ParticleSim<M>>();
}

/// WESL appended to `prism_generated::<module>`: one sampling function per `#[curve]` and
/// `#[gradient]` field (see [`crate::curve`] for the table layout); needs `lut_coord` imported.
pub fn lut_functions(luts: &[(&str, LutKind)]) -> String {
    let mut s = String::new();
    for (name, kind) in luts {
        match kind {
            LutKind::Curve => s.push_str(&format!(
                "\n// `#[curve]` `{name}`: linear interpolation of the 64-sample table at `t` in [0, 1].\n\
                 fn {name}(t: f32) -> f32 {{\n\
                 \x20   let c = lut_coord(t);\n\
                 \x20   return mix(params.{name}[c.i0 >> 2u][c.i0 & 3u], params.{name}[c.i1 >> 2u][c.i1 & 3u], c.f);\n\
                 }}\n"
            )),
            LutKind::Gradient => s.push_str(&format!(
                "\n// `#[gradient]` `{name}`: linear interpolation of the 64-sample table at `t` in [0, 1].\n\
                 fn {name}(t: f32) -> vec4<f32> {{\n\
                 \x20   let c = lut_coord(t);\n\
                 \x20   return mix(params.{name}[c.i0], params.{name}[c.i1], c.f);\n\
                 }}\n"
            )),
        }
    }
    s
}

/// Simulation kernel of a module type: spawn, update and events (`frame.phase`).
/// The bindings module is `prism_generated::<module>` (which the user module imports to read
/// `params`).
#[derive(Component)]
pub(crate) struct ParticleSim<M: ParticleModule> {
    pub particles: GpuBuffer<ParticleCore>,
    pub looks: GpuBuffer<<M::Layout as ParticleLayout>::Cold>,
    pub dead: GpuBuffer<u32>,
    pub counters: GpuBuffer<u32>,
    pub events: GpuBuffer<Particle>,
    pub parent_events: GpuBuffer<Particle>,
    pub parent_counters: GpuBuffer<u32>,
    pub flags: GpuBuffer<u32>,
    pub params: M::Params,
    pub frame: ParticleFrame,
    pub _m: PhantomData<fn() -> M>,
}

impl<M: ParticleModule> Clone for ParticleSim<M> {
    fn clone(&self) -> Self {
        Self {
            particles: self.particles.clone(),
            looks: self.looks.clone(),
            dead: self.dead.clone(),
            counters: self.counters.clone(),
            events: self.events.clone(),
            parent_events: self.parent_events.clone(),
            parent_counters: self.parent_counters.clone(),
            flags: self.flags.clone(),
            params: self.params,
            frame: self.frame,
            _m: PhantomData,
        }
    }
}

const SIM_LOC: &str = concat!(file!(), ":", line!());

fn storage<T: GpuType>(
    name: &'static str,
    slot: u32,
    access: Access,
    atomic: bool,
) -> KernelBinding {
    KernelBinding::storage::<T>(
        name,
        slot,
        access,
        atomic,
        std::any::type_name::<T>(),
        SIM_LOC,
    )
}

impl<M: ParticleModule> Kernel for ParticleSim<M> {
    const NAME: &'static str = M::NAME;
    const MODULE: &'static str = M::MODULE;

    fn shader() -> ShaderRef {
        ShaderRef::Handle(sim_handle(M::NAME))
    }

    fn entry_point() -> &'static str {
        "main"
    }

    fn bindings() -> Vec<KernelBinding> {
        vec![
            storage::<ParticleCore>("particles", 0, Access::ReadWrite, false),
            storage::<<M::Layout as ParticleLayout>::Cold>("looks", 1, Access::ReadWrite, false),
            storage::<u32>("dead", 2, Access::ReadWrite, false),
            storage::<u32>("counters", 3, Access::ReadWrite, true),
            storage::<Particle>("events", 4, Access::ReadWrite, false),
            storage::<Particle>("parent_events", 5, Access::Read, false),
            storage::<u32>("parent_counters", 6, Access::Read, false),
            storage::<u32>("flags", 7, Access::Write, false),
            KernelBinding::uniform::<M::Params>(
                "params",
                8,
                std::any::type_name::<M::Params>(),
                SIM_LOC,
            ),
            KernelBinding::uniform::<ParticleFrame>("frame", 9, "ParticleFrame", SIM_LOC),
        ]
    }

    fn resources(&self) -> Vec<KernelResource> {
        vec![
            KernelResource::Buffer(self.particles.id()),
            KernelResource::Buffer(self.looks.id()),
            KernelResource::Buffer(self.dead.id()),
            KernelResource::Buffer(self.counters.id()),
            KernelResource::Buffer(self.events.id()),
            KernelResource::Buffer(self.parent_events.id()),
            KernelResource::Buffer(self.parent_counters.id()),
            KernelResource::Buffer(self.flags.id()),
            KernelResource::uniform(&self.params),
            KernelResource::uniform(&self.frame),
        ]
    }

    fn generated_module() -> (&'static str, String) {
        let mut source = prism_compute::generate_module_source(Self::NAME, &Self::bindings());
        let luts = M::luts();
        if !luts.is_empty() {
            // Imports go right after the header comment.
            source = source.replacen(
                '\n',
                "\nimport bevy_prism::particles::over_life::lut_coord;\n",
                1,
            );
            source.push_str(&lut_functions(&luts));
        }
        (Self::MODULE, source)
    }

    fn register_types(app: &mut App) {
        use prism_gpu::GpuTypeAppExt;
        if app.world().contains_resource::<Assets<Shader>>() {
            app.register_gpu_type::<Particle>()
                .register_gpu_type::<ParticleCore>()
                .register_gpu_type::<<M::Layout as ParticleLayout>::Cold>()
                .register_gpu_type::<M::Params>()
                .register_gpu_type::<ParticleFrame>();
        }
    }
}
