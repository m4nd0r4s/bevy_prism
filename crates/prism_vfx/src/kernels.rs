//! The `prism_vfx` kernels: the per-effect-type simulation ([`VfxSim`], generated from a template
//! that calls the user's `spawn()`/`update()`) and the fixed steps (begin, per-camera
//! keys/collision, split, instance gather, stats). The fixed shaders are registered as
//! `embedded://prism_vfx/k/<kernel>.wesl`; the simulation one as `prism_gen/vfx_<effect>.wesl`
//! (stable handle, like the material templates).

use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use prism_compute::prelude::*;
use prism_compute::{Access, KernelBinding, KernelResource};
use prism_gpu::{GpuBuffer, GpuType};
use prism_instances::InstanceTransform;

use crate::VfxModule;
use crate::types::{KeyId, Particle, ParticleCore, ParticleLook, VfxCollideSettings, VfxFrame};

/// Start of an effect's frame (one thread).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_vfx/k/vfx_begin.wesl")]
pub(crate) struct VfxBegin {
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
}

/// Per-camera key and alive flag, without collision.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_vfx/k/vfx_keys.wesl")]
pub(crate) struct VfxKeys {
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
    shader = "embedded://prism_vfx/k/vfx_collide.wesl",
    name = "vfx_collide"
)]
pub(crate) struct VfxCollideKernel {
    #[storage(read_write)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(write)]
    pub pairs: GpuBuffer<KeyId>,
    #[storage(write)]
    pub flags: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
    #[uniform]
    pub settings: VfxCollideSettings,
    #[view]
    pub view: ViewBinding,
    #[view(depth)]
    pub depth: ViewBinding,
    #[view(normal)]
    pub normal: ViewBinding,
}

/// Compacted pairs → keys and values.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_vfx/k/vfx_split.wesl")]
pub(crate) struct VfxSplit {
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
#[kernel(shader = "embedded://prism_vfx/k/vfx_gather.wesl")]
pub(crate) struct VfxGather {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(read)]
    pub looks: GpuBuffer<ParticleLook>,
    #[storage(read)]
    pub vals: GpuBuffer<u32>,
    #[storage(read)]
    pub count: GpuBuffer<u32>,
    #[storage(write)]
    pub draw: GpuBuffer<InstanceTransform>,
}

/// Inversions and live count for the CPU (`ParticleEffect::with_stats`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_vfx/k/vfx_stats.wesl")]
pub(crate) struct VfxStats {
    #[storage(read)]
    pub keys: GpuBuffer<u32>,
    #[storage(read)]
    pub count: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
}

/// Sources of the fixed kernels.
const FIXED: &[(&str, &str)] = &[
    ("vfx_begin", include_str!("wesl/begin.wesl")),
    ("vfx_keys", include_str!("wesl/keys.wesl")),
    ("vfx_collide", include_str!("wesl/collide.wesl")),
    ("vfx_split", include_str!("wesl/split.wesl")),
    ("vfx_gather", include_str!("wesl/gather.wesl")),
    ("vfx_stats", include_str!("wesl/stats.wesl")),
];

/// Simulation template (`{{NAME}}` = effect name, `{{USER}}` = user module).
pub(crate) const SIM_TEMPLATE: &str = include_str!("wesl/sim.wesl.in");

fn embed(app: &mut App, rel: &str, source: String) {
    let world = app.world_mut();
    world.init_resource::<EmbeddedAssetRegistry>();
    world.resource::<EmbeddedAssetRegistry>().insert_asset(
        PathBuf::from("prism_vfx/src/wesl").join(rel),
        Path::new(rel),
        source.into_bytes(),
    );
}

/// Registers the fixed shaders and kernels (idempotent through `add_kernel`).
pub(crate) fn register_fixed(app: &mut App) {
    for (name, src) in FIXED {
        embed(app, &format!("prism_vfx/k/{name}.wesl"), (*src).to_string());
    }
    app.add_kernel::<VfxBegin>()
        .add_kernel::<VfxKeys>()
        .add_kernel::<VfxCollideKernel>()
        .add_kernel::<VfxSplit>()
        .add_kernel::<VfxGather>()
        .add_kernel::<VfxStats>();
}

/// `materials/rock.wesl` → `package::materials::rock` (the WESL path of a shader loaded by the
/// `AssetServer`).
pub fn user_module_path(asset_path: &str) -> String {
    let p = asset_path.trim_start_matches('/');
    let p = p
        .strip_suffix(".wesl")
        .or_else(|| p.strip_suffix(".wgsl"))
        .unwrap_or(p);
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    format!("package::{}", parts.join("::"))
}

/// Source of the simulation shader of effect `M`.
pub fn sim_source<M: VfxModule>() -> String {
    SIM_TEMPLATE
        .replace("{{NAME}}", M::NAME)
        .replace("{{USER}}", &user_module_path(M::info().shader))
}

/// Asset path of an effect's generated simulation shader (outside `embedded://`: the user
/// module's `package::` has to resolve in the default asset source).
pub fn sim_asset_path(name: &str) -> String {
    format!("prism_gen/vfx_{name}.wesl")
}

/// Stable handle (UUID derived from the name) of an effect's simulation shader.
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

/// Registers the simulation shader and kernel of `M`.
pub(crate) fn register_sim<M: VfxModule>(app: &mut App) {
    if let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() {
        let _ = shaders.insert(
            sim_handle(M::NAME).id(),
            Shader::from_wesl(sim_source::<M>(), sim_asset_path(M::NAME)),
        );
    }
    app.add_kernel::<VfxSim<M>>();
}

/// Simulation kernel of an effect type: spawn, update and events (`frame.phase`).
/// The bindings module is `prism_generated::<effect>` (which the user module imports to read
/// `params`).
#[derive(Component)]
pub(crate) struct VfxSim<M: VfxModule> {
    pub particles: GpuBuffer<ParticleCore>,
    pub looks: GpuBuffer<ParticleLook>,
    pub dead: GpuBuffer<u32>,
    pub counters: GpuBuffer<u32>,
    pub events: GpuBuffer<Particle>,
    pub parent_events: GpuBuffer<Particle>,
    pub parent_counters: GpuBuffer<u32>,
    pub flags: GpuBuffer<u32>,
    pub params: M::Params,
    pub frame: VfxFrame,
    pub _m: PhantomData<fn() -> M>,
}

impl<M: VfxModule> Clone for VfxSim<M> {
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

impl<M: VfxModule> Kernel for VfxSim<M> {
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
            storage::<ParticleLook>("looks", 1, Access::ReadWrite, false),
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
            KernelBinding::uniform::<VfxFrame>("frame", 9, "VfxFrame", SIM_LOC),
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

    fn register_types(app: &mut App) {
        use prism_gpu::GpuTypeAppExt;
        if app.world().contains_resource::<Assets<Shader>>() {
            app.register_gpu_type::<Particle>()
                .register_gpu_type::<ParticleCore>()
                .register_gpu_type::<ParticleLook>()
                .register_gpu_type::<M::Params>()
                .register_gpu_type::<VfxFrame>();
        }
    }
}
