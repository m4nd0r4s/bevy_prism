//! The `prism_particles` kernels: the per-module simulation ([`ParticleSim`], generated from a
//! template that calls the user's `spawn()`/`update()` through the module's layout) and the fixed
//! steps (begin, per-camera keys/collision, split, instance gather, drawn count). The fixed shaders are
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
    DeathEvent, Particle, ParticleBeginSettings, ParticleCollideSettings, ParticleCore,
    ParticleEventSettings, ParticleFinishSettings, ParticleFrame, ParticleGatherSettings,
    ParticleInstance, ParticleViewSettings, SpawnRequest,
};

/// Start of a type's frame: one thread per counter row.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_begin.wesl")]
pub(crate) struct ParticleBegin {
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
    /// The draw's counts: the work cell is zeroed here.
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[storage(read)]
    pub instances: GpuBuffer<ParticleInstance>,
    #[param]
    pub settings: ParticleBeginSettings,
}

/// Sub-emitters: the parent's event count into this type's counters, and the indirect arguments
/// of the events phase.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_event_args.wesl")]
pub(crate) struct ParticleEventArgs {
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
    #[storage(read)]
    pub parent_counters: GpuBuffer<u32>,
    #[storage(write)]
    pub args: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleEventSettings,
}

/// Per camera: the sort key and the compaction in one kernel (without collision). Appends
/// `(key, slot)` of every slot the view draws to `keys` and `vals`, and counts them in `count[0]`.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_keys.wesl")]
pub(crate) struct ParticleKeys {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(write)]
    pub keys: GpuBuffer<u32>,
    #[storage(write)]
    pub vals: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[storage(read)]
    pub instances: GpuBuffer<ParticleInstance>,
    #[param]
    pub settings: ParticleViewSettings,
    #[view]
    pub view: ViewBinding,
}

/// Collision against the prepass depth, then the same as [`ParticleKeys`], per camera.
#[derive(Kernel, Clone)]
#[kernel(
    shader = "embedded://prism_particles/k/particle_collide.wesl",
    name = "particle_collide"
)]
pub(crate) struct ParticleCollideKernel {
    #[storage(read_write)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(write)]
    pub keys: GpuBuffer<u32>,
    #[storage(write)]
    pub vals: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
    #[storage(read)]
    pub instances: GpuBuffer<ParticleInstance>,
    #[uniform]
    pub settings: ParticleCollideSettings,
    #[view]
    pub view: ViewBinding,
    #[view(depth)]
    pub depth: ViewBinding,
    #[view(normal)]
    pub normal: ViewBinding,
}

/// Unsorted types: the compaction and the instance gather in one kernel (see `build.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_build.wesl")]
pub(crate) struct ParticleBuild {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    /// The cold buffer, read as `vec4`s with the layout's stride.
    #[storage(read)]
    pub looks: GpuBuffer<Vec4>,
    #[storage(read)]
    pub instances: GpuBuffer<ParticleInstance>,
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[storage(write)]
    pub draw: GpuBuffer<InstanceTransform>,
    /// Per-particle extras and attributes; a one-element dummy when the material asks for none.
    #[storage(write)]
    pub extras: GpuBuffer<Vec4>,
    #[param]
    pub settings: ParticleGatherSettings,
}

/// After the per-slot append: pads the sort keys, writes the gather's dispatch arguments and the
/// final count.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_finish.wesl")]
pub(crate) struct ParticleFinish {
    #[storage(write)]
    pub keys: GpuBuffer<u32>,
    #[storage(write)]
    pub vals: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[storage(write)]
    pub args: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleFinishSettings,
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
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[storage(write)]
    pub draw: GpuBuffer<InstanceTransform>,
    /// Per-particle extras and attributes; a one-element dummy otherwise.
    #[storage(write)]
    pub extras: GpuBuffer<Vec4>,
    /// The drawn keys, in draw order (to count inversions with `Emitter::with_stats`).
    #[storage(read)]
    pub keys: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGatherSettings,
}

/// Ribbons: the compaction, keyed by `ribbon_order` (see `ribbon_collect.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_ribbon_collect.wesl")]
pub(crate) struct ParticleRibbonCollect {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(read)]
    pub looks: GpuBuffer<Vec4>,
    #[storage(read)]
    pub instances: GpuBuffer<ParticleInstance>,
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[storage(write)]
    pub keys: GpuBuffer<u32>,
    #[storage(write)]
    pub vals: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGatherSettings,
}

/// Ribbons: the key becomes the `ribbon_id` for the second, stable sort.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_ribbon_rekey.wesl")]
pub(crate) struct ParticleRibbonRekey {
    #[storage(read)]
    pub looks: GpuBuffer<Vec4>,
    #[storage(read)]
    pub vals: GpuBuffer<u32>,
    #[storage(write)]
    pub keys: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGatherSettings,
}

/// The drawn count into the type's counters (one thread; `Emitter::with_stats` on a type that has
/// no finish kernel). The inversions in the draw order are counted by the gather kernel.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_alive.wesl")]
pub(crate) struct ParticleAlive {
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGatherSettings,
}

/// Sources of the fixed kernels.
const FIXED: &[(&str, &str)] = &[
    ("particle_begin", include_str!("wesl/begin.wesl")),
    ("particle_event_args", include_str!("wesl/event_args.wesl")),
    ("particle_keys", include_str!("wesl/keys.wesl")),
    ("particle_collide", include_str!("wesl/collide.wesl")),
    ("particle_build", include_str!("wesl/build.wesl")),
    ("particle_finish", include_str!("wesl/finish.wesl")),
    ("particle_gather", include_str!("wesl/gather.wesl")),
    (
        "particle_ribbon_collect",
        include_str!("wesl/ribbon_collect.wesl"),
    ),
    (
        "particle_ribbon_rekey",
        include_str!("wesl/ribbon_rekey.wesl"),
    ),
    ("particle_alive", include_str!("wesl/alive.wesl")),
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
        .add_kernel::<ParticleEventArgs>()
        .add_kernel::<ParticleKeys>()
        .add_kernel::<ParticleCollideKernel>()
        .add_kernel::<ParticleBuild>()
        .add_kernel::<ParticleFinish>()
        .add_kernel::<ParticleGather>()
        .add_kernel::<ParticleRibbonCollect>()
        .add_kernel::<ParticleRibbonRekey>()
        .add_kernel::<ParticleAlive>();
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

/// WESL appended to `prism_generated::<module>`: one function per `#[mesh_sampler]` field, over the
/// triangle table in `surface_tris` (three `vec4`s per triangle: `a` and the cumulative share of
/// the surface area up to and including this triangle in `w`, `b`, `c`; see
/// [`crate::mesh_surface`]). Needs `ShapeSample`, `triangle_point`, `triangle_normal`, `random` and
/// `hash_seed` imported.
pub fn mesh_sampler_functions(names: &[&str]) -> String {
    let mut s = String::new();
    for name in names {
        s.push_str(&format!(
            "\n// `#[mesh_sampler]` `{name}`: a point of the mesh's surface, uniform by area, and the\n\
             // triangle's normal (local space). Without a loaded mesh: the origin, +Y.\n\
             fn {name}(seed: u32) -> ShapeSample {{\n\
             \x20   let n = arrayLength(&surface_tris) / 3u;\n\
             \x20   let u = random(hash_seed(seed, 0x5eedu));\n\
             \x20   var lo = 0u;\n\
             \x20   var hi = max(n, 1u) - 1u;\n\
             \x20   while lo < hi {{\n\
             \x20       let mid = (lo + hi) / 2u;\n\
             \x20       if surface_tris[mid * 3u].w >= u {{\n\
             \x20           hi = mid;\n\
             \x20       }} else {{\n\
             \x20           lo = mid + 1u;\n\
             \x20       }}\n\
             \x20   }}\n\
             \x20   let a = surface_tris[lo * 3u].xyz;\n\
             \x20   let b = surface_tris[lo * 3u + 1u].xyz;\n\
             \x20   let c = surface_tris[lo * 3u + 2u].xyz;\n\
             \x20   let r1 = random(hash_seed(seed, 0xa11ceu));\n\
             \x20   let r2 = random(hash_seed(seed, 0xb0bu));\n\
             \x20   return ShapeSample(triangle_point(a, b, c, r1, r2), triangle_normal(a, b, c));\n\
             }}\n"
        ));
        // The block's own name (`shape::mesh_surface` of the proposal): the one sampler of the module.
        if *name != "mesh_surface" {
            s.push_str(&format!(
                "\n// The same as `{name}`, under the name the shape blocks use.\n\
                 fn mesh_surface(seed: u32) -> ShapeSample {{\n    return {name}(seed);\n}}\n"
            ));
        }
    }
    s
}

/// Simulation kernel of a module type: update, spawn and events (`frame.phase`), for all the
/// instances of the type at once. The bindings module is `prism_generated::<module>` (which the
/// user module imports to read `params`). Eight storage buffers (the WebGPU default limit, the
/// last one the `#[mesh_sampler]` table): in the events phase `events` is the *parent's* buffer
/// (the type's own is not written then).
#[derive(Component)]
pub(crate) struct ParticleSim<M: ParticleModule> {
    pub particles: GpuBuffer<ParticleCore>,
    pub looks: GpuBuffer<<M::Layout as ParticleLayout>::Cold>,
    pub dead: GpuBuffer<u32>,
    pub counters: GpuBuffer<u32>,
    pub instances: GpuBuffer<ParticleInstance>,
    pub events: GpuBuffer<DeathEvent>,
    pub requests: GpuBuffer<SpawnRequest>,
    /// The triangle table of the module's `#[mesh_sampler]` (a one-triangle dummy without one).
    pub tris: GpuBuffer<Vec4>,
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
            instances: self.instances.clone(),
            events: self.events.clone(),
            requests: self.requests.clone(),
            tris: self.tris.clone(),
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
            storage::<ParticleInstance>("instances", 4, Access::Read, false),
            storage::<DeathEvent>("events", 5, Access::ReadWrite, false),
            storage::<SpawnRequest>("requests", 6, Access::Read, false),
            storage::<Vec4>("surface_tris", 7, Access::Read, false),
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
            KernelResource::Buffer(self.instances.id()),
            KernelResource::Buffer(self.events.id()),
            KernelResource::Buffer(self.requests.id()),
            KernelResource::Buffer(self.tris.id()),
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
        let samplers = M::mesh_samplers();
        if !samplers.is_empty() {
            source = source.replacen(
                '\n',
                "\nimport bevy_prism::particles::shape::{ShapeSample, triangle_point, triangle_normal};\nimport bevy_prism::particles::random::{random, hash_seed};\n",
                1,
            );
            source.push_str(&mesh_sampler_functions(&samplers));
        }
        (Self::MODULE, source)
    }

    fn register_types(app: &mut App) {
        use prism_gpu::GpuTypeAppExt;
        if app.world().contains_resource::<Assets<Shader>>() {
            app.register_gpu_type::<Particle>()
                .register_gpu_type::<ParticleCore>()
                .register_gpu_type::<ParticleInstance>()
                .register_gpu_type::<SpawnRequest>()
                .register_gpu_type::<DeathEvent>()
                .register_gpu_type::<<M::Layout as ParticleLayout>::Cold>()
                .register_gpu_type::<M::Params>()
                .register_gpu_type::<ParticleFrame>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ParticleModule;
    use prism_compute::KernelBindingKind;

    /// Storage buffers a kernel binds (what WebGPU's default `maxStorageBuffersPerShaderStage`
    /// of 8 limits).
    fn storage<K: Kernel>() -> usize {
        K::bindings()
            .iter()
            .filter(|b| matches!(b.kind, KernelBindingKind::Storage { .. }))
            .count()
    }

    #[derive(ParticleModule, Asset, TypePath, Clone)]
    #[particles(shader = "vfx/none.wesl", capacity = 8)]
    struct Probe {
        #[param]
        x: f32,
    }

    /// The per-stage accounting of docs/guide/vfx.md: no stage of an arena binds more than the 8
    /// storage buffers the WebGPU default allows. The simulation and the gather kernels sit exactly at
    /// the limit, so adding a binding to either needs a stage of its own.
    #[test]
    fn no_stage_binds_more_than_eight_storage_buffers() {
        let stages: [(&str, usize); 11] = [
            ("begin", storage::<ParticleBegin>()),
            (
                "simulation (update, spawn, events)",
                storage::<ParticleSim<Probe>>(),
            ),
            ("events args", storage::<ParticleEventArgs>()),
            ("keys", storage::<ParticleKeys>()),
            ("collide", storage::<ParticleCollideKernel>()),
            ("build (compaction + gather)", storage::<ParticleBuild>()),
            ("finish", storage::<ParticleFinish>()),
            ("gather", storage::<ParticleGather>()),
            ("ribbon collect", storage::<ParticleRibbonCollect>()),
            ("ribbon rekey", storage::<ParticleRibbonRekey>()),
            ("drawn count", storage::<ParticleAlive>()),
        ];
        for (name, n) in stages {
            assert!(n <= 8, "stage `{name}` binds {n} storage buffers");
        }
        assert_eq!(storage::<ParticleSim<Probe>>(), 8);
        assert_eq!(storage::<ParticleGather>(), 8);
    }
}
