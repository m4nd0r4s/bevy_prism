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
use crate::module::{LutKind, ParticleCollide, ParticleModule};
use crate::types::{
    DeathEvent, Particle, ParticleBeginSettings, ParticleCollideSettings, ParticleCore,
    ParticleEventSettings, ParticleFinishSettings, ParticleFrame, ParticleGatherSettings,
    ParticleGridSettings, ParticleInstance, ParticleViewSettings, ParticleWorld, SpawnRequest,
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
    /// Collision events for `Spawn::on_collision_of` children (a dummy without any).
    #[storage(read_write)]
    pub hits: GpuBuffer<DeathEvent>,
    /// The cold buffer as `vec4`s, for the event particle's color and size.
    #[storage(read)]
    pub looks: GpuBuffer<Vec4>,
    #[uniform]
    pub settings: ParticleCollideSettings,
    #[view]
    pub view: ViewBinding,
    #[view(depth)]
    pub depth: ViewBinding,
    #[view(normal)]
    pub normal: ViewBinding,
}

/// After the children consumed a type's collision events: empties the hit buffer (one thread).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_clear_hits.wesl")]
pub(crate) struct ParticleClearHits {
    #[storage(read_write, atomic)]
    pub counters: GpuBuffer<u32>,
}

/// Neighbours grid, step 1: zeroes the cell counts.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_grid_clear.wesl")]
pub(crate) struct ParticleGridClear {
    #[storage(read_write, atomic)]
    pub counts: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGridSettings,
}

/// Neighbours grid, step 2: every live particle counts itself into its cell.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_grid_count.wesl")]
pub(crate) struct ParticleGridCount {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(read)]
    pub instances: GpuBuffer<ParticleInstance>,
    #[storage(read_write, atomic)]
    pub counts: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGridSettings,
}

/// Neighbours grid, step 4 (after the scan): the cell starts become the scatter cursors and are
/// published to the simulation (in the free-list buffer).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_grid_prep.wesl")]
pub(crate) struct ParticleGridPrep {
    #[storage(read)]
    pub starts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub cursor: GpuBuffer<u32>,
    #[storage(read_write)]
    pub dead: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGridSettings,
}

/// Neighbours grid, step 5: every live particle writes its position and velocity into its cell's
/// range of the sorted items.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_grid_scatter.wesl")]
pub(crate) struct ParticleGridScatter {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(read)]
    pub instances: GpuBuffer<ParticleInstance>,
    #[storage(read_write, atomic)]
    pub cursor: GpuBuffer<u32>,
    #[storage(read_write)]
    pub dead: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGridSettings,
}

/// The neighbours grid, optional: sorts each cell's items by slot (see `grid_sort.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_grid_sort.wesl")]
pub(crate) struct ParticleGridSort {
    #[storage(read_write)]
    pub dead: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleGridSettings,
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

/// Unsorted types seen by several cameras with bounds: [`ParticleBuild`] per camera, culling the
/// instances outside the view (see `build.wesl`; the source is generated from it).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_build_view.wesl")]
pub(crate) struct ParticleBuildView {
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
    #[view]
    pub view: ViewBinding,
}

/// Zeroes the work cell of the draw count (one thread): a per-camera build starts from nothing.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_clear_work.wesl")]
pub(crate) struct ParticleClearWork {
    #[storage(read_write, atomic)]
    pub count: GpuBuffer<u32>,
}

/// After the per-slot append: writes the gather's dispatch arguments and the final count.
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_finish.wesl")]
pub(crate) struct ParticleFinish {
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

/// The GPU bounds: sets every instance row's box to "empty" (see `bounds_clear.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_particles/k/particle_bounds_clear.wesl")]
pub(crate) struct ParticleBoundsClear {
    #[storage(read_write, atomic)]
    pub bounds: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleBeginSettings,
}

/// The GPU bounds: the world AABB and top speed of each instance's live particles (see
/// `bounds_reduce.wesl`).
#[derive(Kernel, Clone)]
#[kernel(
    shader = "embedded://prism_particles/k/particle_bounds.wesl",
    name = "particle_bounds"
)]
pub(crate) struct ParticleBoundsReduce {
    #[storage(read)]
    pub particles: GpuBuffer<ParticleCore>,
    #[storage(read)]
    pub instances: GpuBuffer<ParticleInstance>,
    #[storage(read_write, atomic)]
    pub bounds: GpuBuffer<u32>,
    #[param]
    pub settings: ParticleViewSettings,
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
    ("particle_clear_work", include_str!("wesl/clear_work.wesl")),
    (
        "particle_bounds_clear",
        include_str!("wesl/bounds_clear.wesl"),
    ),
    ("particle_bounds", include_str!("wesl/bounds_reduce.wesl")),
    ("particle_clear_hits", include_str!("wesl/clear_hits.wesl")),
    ("particle_grid_clear", include_str!("wesl/grid_clear.wesl")),
    ("particle_grid_count", include_str!("wesl/grid_count.wesl")),
    ("particle_grid_prep", include_str!("wesl/grid_prep.wesl")),
    ("particle_grid_sort", include_str!("wesl/grid_sort.wesl")),
    (
        "particle_grid_scatter",
        include_str!("wesl/grid_scatter.wesl"),
    ),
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

/// The per-view build's shader: `build.wesl` with the view's bounds test added to the drawn
/// condition (one source for the two kernels, so they cannot drift apart).
pub(crate) fn build_view_source() -> String {
    const SWAPS: [(&str, &str); 2] = [
        (
            "import prism_generated::particle_build::{particles, looks, instances, count, draw, extras, settings};",
            "import prism_generated::particle_build_view::{particles, looks, instances, count, draw, extras, settings, view};\nimport bevy_prism::particles::view::sphere_in_view;",
        ),
        (
            "drawn = particles[i].life > 0.0 && (f & (F_ACTIVE | F_VISIBLE)) == (F_ACTIVE | F_VISIBLE);",
            "drawn = particles[i].life > 0.0 && (f & (F_ACTIVE | F_VISIBLE)) == (F_ACTIVE | F_VISIBLE)\n            && (settings.cull == 0u || sphere_in_view(view.clip_from_world, instances[i / settings.slot_stride].bounds));",
        ),
    ];
    let mut src = format!(
        "// Generated from build.wesl by prism_particles (`build_view_source`): the per-camera variant, which also\n// skips the instances whose bounds are outside this view.\n{}",
        include_str!("wesl/build.wesl")
    );
    for (from, to) in SWAPS {
        assert!(
            src.contains(from),
            "build.wesl changed: `{from}` is not there for the per-view build"
        );
        src = src.replace(from, to);
    }
    src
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
    embed(
        app,
        "prism_particles/k/particle_build_view.wesl",
        build_view_source(),
    );
    app.add_kernel::<ParticleBegin>()
        .add_kernel::<ParticleEventArgs>()
        .add_kernel::<ParticleKeys>()
        .add_kernel::<ParticleCollideKernel>()
        .add_kernel::<ParticleBuild>()
        .add_kernel::<ParticleBuildView>()
        .add_kernel::<ParticleClearWork>()
        .add_kernel::<ParticleFinish>()
        .add_kernel::<ParticleGather>()
        .add_kernel::<ParticleRibbonCollect>()
        .add_kernel::<ParticleRibbonRekey>()
        .add_kernel::<ParticleAlive>()
        .add_kernel::<ParticleBoundsClear>()
        .add_kernel::<ParticleBoundsReduce>()
        .add_kernel::<ParticleClearHits>()
        .add_kernel::<ParticleGridClear>()
        .add_kernel::<ParticleGridCount>()
        .add_kernel::<ParticleGridPrep>()
        .add_kernel::<ParticleGridScatter>()
        .add_kernel::<ParticleGridSort>();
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
            .or_else(|| rest.strip_suffix(".pgraph"))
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
        // A shader graph (`.pgraph`) is a shader source, imported like a `.wesl`.
        .or_else(|| p.strip_suffix(".pgraph"))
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
        .replace("{{IMMORTAL}}", if info.immortal { "true" } else { "false" })
        // A particle that dies keeps `life = -1` for the world pass's `on_death` hook.
        .replace("{{DEAD_LIFE}}", if info.on_death { "-1.0" } else { "0.0" })
}

/// World pass template (`{{NAME}}` = module name, `{{USER}}` = user module).
pub(crate) const WORLD_TEMPLATE: &str = include_str!("wesl/world.wesl.in");

/// Source of the world pass shader of module `M`: the analytic colliders and the hooks.
pub fn world_source<M: ParticleModule>() -> String {
    let info = M::info();
    let desc = <M::Layout as ParticleLayout>::desc();
    let user = user_module_path(info.shader);
    let mut imports = Vec::new();
    if info.on_collide {
        imports.push(format!("import {user}::on_collide;"));
    }
    if info.on_death {
        imports.push(format!("import {user}::on_death;"));
    }
    let on_collide = if info.on_collide {
        format!(
            "var ci: CollideInput;\n\
             \x20           ci.index = local;\n\
             \x20           ci.seed = hook_seed(row, i);\n\
             \x20           ci.time = row.time;\n\
             \x20           ci.dt = row.dt;\n\
             \x20           ci.origin = row.world_from_local[3].xyz;\n\
             \x20           ci.instance = row;\n\
             \x20           ci.slot = i;\n\
             \x20           ci.point = hit_point;\n\
             \x20           ci.normal = hit_normal;\n\
             \x20           ci.speed = hit_speed;\n\
             \x20           ci.collider = hit_collider;\n\
             \x20           ci.tag = hit_tag;\n\
             \x20           let q = {user}::on_collide(ci, p);\n\
             \x20           let qc = core_of(q);\n\
             \x20           core.pos = qc.pos;\n\
             \x20           core.vel = qc.vel;\n\
             \x20           core.age = qc.age;\n\
             \x20           if !killed {{\n\
             \x20               core.life = qc.life;\n\
             \x20           }}\n\
             \x20           if cold_changed(q, p) {{\n\
             \x20               looks[i] = cold_of(q);\n\
             \x20           }}\n\
             \x20           p = q;"
        )
    } else {
        String::new()
    };
    let death = |killed: bool| {
        if info.on_death {
            format!("{user}::on_death(death_input(row, i, local, {killed}), p);")
        } else {
            String::new()
        }
    };
    let mut src = WORLD_TEMPLATE
        .replace("{{NAME}}", M::NAME)
        .replace("{{WORLD_NAME}}", M::WORLD_NAME)
        .replace("{{USER}}", &user)
        .replace("{{LAYOUT}}", &desc.module)
        .replace("{{L}}", &desc.struct_name)
        .replace(
            "{{SIM_IMPORTS}}",
            if info.colliders {
                "particles, looks, counters, instances, events, frame, world"
            } else {
                "particles, looks, counters, instances, events, frame"
            },
        )
        .replace("{{IMPORTS}}", &imports.join("\n"))
        .replace(
            "{{HAS_ON_DEATH}}",
            if info.on_death { "true" } else { "false" },
        )
        .replace("{{ON_COLLIDE}}", &on_collide)
        .replace(
            "{{DEPTH_HITS}}",
            if info.on_collide && info.collide == ParticleCollide::Depth {
                "depth_hit(i);"
            } else {
                ""
            },
        )
        .replace("{{ON_DEATH_NATURAL}}", &death(false))
        .replace("{{ON_DEATH_KILLED}}", &death(true));
    if !info.colliders {
        // No colliders: only the natural deaths are handled.
        let (Some(a), Some(b)) = (src.find("//@COLLIDERS_BEGIN"), src.find("//@COLLIDERS_END"))
        else {
            return src;
        };
        src.replace_range(a..b, "");
    }
    src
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
            LutKind::Curve { samples, value } => {
                let (ret, read) = match value {
                    crate::module::LutValue::F32 => (
                        "f32",
                        format!("params.{name}[c.{{i}} >> 2u][c.{{i}} & 3u]"),
                    ),
                    crate::module::LutValue::Vec2 => (
                        "vec2<f32>",
                        format!(
                            "select(params.{name}[c.{{i}} >> 1u].xy, params.{name}[c.{{i}} >> 1u].zw, (c.{{i}} & 1u) == 1u)"
                        ),
                    ),
                    crate::module::LutValue::Vec3 => {
                        ("vec3<f32>", format!("params.{name}[c.{{i}}].xyz"))
                    }
                };
                let a = read.replace("{i}", "i0");
                let b = read.replace("{i}", "i1");
                s.push_str(&format!(
                    "\n// `#[curve]` `{name}`: linear interpolation of the {samples}-sample table at `t` in [0, 1].\n\
                     fn {name}(t: f32) -> {ret} {{\n\
                     \x20   let c = lut_coord_n(t, {samples}u);\n\
                     \x20   return mix({a}, {b}, c.f);\n\
                     }}\n"
                ));
            }
            LutKind::Gradient { samples } => s.push_str(&format!(
                "\n// `#[gradient]` `{name}`: linear interpolation of the {samples}-sample table at `t` in [0, 1].\n\
                 fn {name}(t: f32) -> vec4<f32> {{\n\
                 \x20   let c = lut_coord_n(t, {samples}u);\n\
                 \x20   return mix(params.{name}[c.i0], params.{name}[c.i1], c.f);\n\
                 }}\n"
            )),
        }
    }
    s
}

/// WESL appended to `prism_generated::<module>`: for each bindable `#[param]`, `<field>_for(instance)`,
/// the instance's own value where a Vfx bound the field to one of its parameters (`frame.binds`) and
/// the module's value (`params.<field>`) elsewhere. A value never straddles two `vec4`s of the
/// instance's parameters.
pub fn bind_functions(fields: &[(&str, u32)]) -> String {
    let mut s = String::from(
        "\nfn instance_param(inst: types::ParticleInstance, i: u32) -> f32 {\n    return inst.params[i >> 2u][i & 3u];\n}\n",
    );
    for (i, (name, comps)) in fields
        .iter()
        .enumerate()
        .take(crate::types::MAX_PARAM_BINDS)
    {
        let (ty, gather) = match comps {
            1 => ("f32", "instance_param(inst, o)".to_string()),
            2 => (
                "vec2<f32>",
                "vec2<f32>(instance_param(inst, o), instance_param(inst, o + 1u))".to_string(),
            ),
            3 => (
                "vec3<f32>",
                "vec3<f32>(instance_param(inst, o), instance_param(inst, o + 1u), instance_param(inst, o + 2u))".to_string(),
            ),
            _ => (
                "vec4<f32>",
                "vec4<f32>(instance_param(inst, o), instance_param(inst, o + 1u), instance_param(inst, o + 2u), instance_param(inst, o + 3u))".to_string(),
            ),
        };
        s.push_str(&format!(
            "\n// `#[param]` `{name}`: the instance's own value where a Vfx bound it, `params.{name}` elsewhere.\n\
             fn {name}_for(inst: types::ParticleInstance) -> {ty} {{\n\
             \x20   let b = frame.binds[{i}];\n\
             \x20   if b.y == 0u {{\n\
             \x20       return params.{name};\n\
             \x20   }}\n\
             \x20   let o = b.x;\n\
             \x20   return {gather};\n\
             }}\n"
        ));
    }
    s
}

/// WESL appended to `prism_generated::<module>`: one function per `#[mesh_sampler]` field, over the
/// table in `surface_tris`: a header of one `vec4` per sampler `(first triangle, triangle count)` as
/// `u32` bits, then the triangles of each sampler one after the other, three `vec4`s per triangle
/// (`a` and the cumulative share of the surface area up to and including this triangle in `w`, `b`,
/// `c`; see [`crate::mesh_surface`]). Needs `ShapeSample`, `triangle_point`, `triangle_normal`,
/// `random` and `hash_seed` imported.
pub fn mesh_sampler_functions(names: &[&str]) -> String {
    let mut s = String::new();
    let header = names.len();
    for (i, name) in names.iter().enumerate() {
        s.push_str(&format!(
            "\n// `#[mesh_sampler]` `{name}`: a point of the mesh's surface, uniform by area, and the\n\
             // triangle's normal (local space). Without a loaded mesh: the origin, +Y.\n\
             fn {name}(seed: u32) -> ShapeSample {{\n\
             \x20   let first = bitcast<u32>(surface_tris[{i}u].x);\n\
             \x20   let n = bitcast<u32>(surface_tris[{i}u].y);\n\
             \x20   let base = {header}u + first * 3u;\n\
             \x20   let u = random(hash_seed(seed, 0x5eedu));\n\
             \x20   var lo = 0u;\n\
             \x20   var hi = max(n, 1u) - 1u;\n\
             \x20   while lo < hi {{\n\
             \x20       let mid = (lo + hi) / 2u;\n\
             \x20       if surface_tris[base + mid * 3u].w >= u {{\n\
             \x20           hi = mid;\n\
             \x20       }} else {{\n\
             \x20           lo = mid + 1u;\n\
             \x20       }}\n\
             \x20   }}\n\
             \x20   let a = surface_tris[base + lo * 3u].xyz;\n\
             \x20   let b = surface_tris[base + lo * 3u + 1u].xyz;\n\
             \x20   let c = surface_tris[base + lo * 3u + 2u].xyz;\n\
             \x20   let r1 = random(hash_seed(seed, 0xa11ceu));\n\
             \x20   let r2 = random(hash_seed(seed, 0xb0bu));\n\
             \x20   return ShapeSample(triangle_point(a, b, c, r1, r2), triangle_normal(a, b, c));\n\
             }}\n"
        ));
    }
    // The block's own name (`shape::mesh_surface` of the proposal): the first sampler of the module.
    if let Some(name) = names.first()
        && *name != "mesh_surface"
    {
        s.push_str(&format!(
            "\n// The same as `{name}`, under the name the shape blocks use (the module's first sampler).\n\
             fn mesh_surface(seed: u32) -> ShapeSample {{\n    return {name}(seed);\n}}\n"
        ));
    }
    s
}

/// WESL appended to `prism_generated::<module>` of a module with `fields`: `wind` sums the world
/// force fields (needs `field_acceleration` imported). The module's `world` and `frame` are in the
/// same module.
pub const WIND_FUNCTION: &str = "
// The acceleration (m/s²) the world force fields (`ForceField` entities) of the emitter's layers
// give a particle at `pos` moving at `vel`: add it as `q.vel += wind(q.pos, q.vel, in.time) * in.dt`.
// Winds pull the particle toward their own velocity, point fields and vortices push it.
fn wind(pos: vec3<f32>, vel: vec3<f32>, time: f32) -> vec3<f32> {
    var a = vec3<f32>(0.0);
    let n = min(world.counts.y, 16u);
    for (var k = 0u; k < n; k++) {
        let f = world.fields[k];
        if (f.layers & frame.field_mask) != 0u {
            a += field_acceleration(f, pos, vel, time);
        }
    }
    return a;
}
";

/// WESL appended to `prism_generated::<module>` of a module with `neighbors(..)`: the query over the
/// grid the frame built (see `grid_*.wesl`). Needs `bevy_prism::particles::grid` imported.
pub const NEIGHBOR_FUNCTIONS: &str = "
// One neighbour found by `next_neighbor`: its position and velocity as of the start of this frame (the
// grid is a snapshot, so every particle sees the same ones whatever the order of the threads), its
// slot (the `UpdateInput.slot` of that particle) and the squared distance.
struct Neighbor {
    found: bool,
    pos: vec3<f32>,
    vel: vec3<f32>,
    slot: u32,
    dist2: f32,
}

// The state of a neighbour search: create it with `neighbors`, then call `next_neighbor` until it
// returns `found == false`.
struct NeighborIter {
    pos: vec3<f32>,
    r2: f32,
    self_slot: u32,
    base: vec3<i32>,
    span: i32,
    total: u32,
    k: u32,
    idx: u32,
    end: u32,
}

// Starts the search for the particles within `radius` meters of `pos` (up to twice the module's
// `neighbors(radius = ..)`), skipping the particle `self_slot` (`in.slot`).
fn neighbors(pos: vec3<f32>, radius: f32, self_slot: u32) -> NeighborIter {
    var it: NeighborIter;
    it.pos = pos;
    it.r2 = radius * radius;
    it.self_slot = self_slot;
    it.span = clamp(i32(ceil(radius / frame.grid_cell)), 1, 2);
    it.base = cell_coord_in(pos, frame.grid_cell, frame.grid_plane);
    let w = u32(2 * it.span + 1);
    it.total = select(w * w * w, w * w, frame.grid_plane != 0u);
    it.k = 0u;
    it.idx = 0u;
    it.end = 0u;
    return it;
}

// The next neighbour of the search, or `found == false` when there are no more.
fn next_neighbor(it: ptr<function, NeighborIter>) -> Neighbor {
    loop {
        if (*it).idx < (*it).end {
            let o = frame.grid_items + (*it).idx * 8u;
            (*it).idx += 1u;
            let slot = dead[o + 3u];
            if slot == (*it).self_slot {
                continue;
            }
            let p = vec3<f32>(bitcast<f32>(dead[o]), bitcast<f32>(dead[o + 1u]), bitcast<f32>(dead[o + 2u]));
            let d = p - (*it).pos;
            let d2 = dot(d, d);
            if d2 > (*it).r2 {
                continue;
            }
            let v = vec3<f32>(bitcast<f32>(dead[o + 4u]), bitcast<f32>(dead[o + 5u]), bitcast<f32>(dead[o + 6u]));
            return Neighbor(true, p, v, slot, d2);
        }
        if (*it).k >= (*it).total {
            return Neighbor(false, vec3<f32>(0.0), vec3<f32>(0.0), 0u, 0.0);
        }
        let w = u32(2 * (*it).span + 1);
        let k = (*it).k;
        (*it).k = k + 1u;
        // A 2D grid has no third axis to walk.
        let span3 = vec3<i32>((*it).span, (*it).span, select((*it).span, 0, frame.grid_plane != 0u));
        let off = vec3<i32>(i32(k % w), i32((k / w) % w), i32(k / (w * w))) - span3;
        let h = cell_index((*it).base + off, frame.grid_dim);
        (*it).idx = dead[frame.grid_starts + h];
        (*it).end = dead[frame.grid_starts + h + 1u];
    }
    // Not reached: the loop returns (naga wants the function to end in a `return`).
    return Neighbor(false, vec3<f32>(0.0), vec3<f32>(0.0), 0u, 0.0);
}
";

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
    /// The frame's colliders and force fields (bound only by a module with `fields` or
    /// `collide = Colliders`).
    pub world: ParticleWorld,
    /// The images of the module's `#[texture]` fields.
    pub textures: Vec<AssetId<Image>>,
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
            world: self.world,
            textures: self.textures.clone(),
            _m: PhantomData,
        }
    }
}

/// First binding slot of a module's `#[texture]` fields: each takes two (the texture, then its
/// sampler, which is declared only with `#[texture(sampler)]`).
const TEXTURE_SLOT0: u32 = 16;

/// The bindings of a module's `#[texture]` fields.
fn texture_bindings<M: ParticleModule>() -> Vec<KernelBinding> {
    let mut b = Vec::new();
    for (i, t) in M::textures().iter().enumerate() {
        let slot = TEXTURE_SLOT0 + 2 * i as u32;
        b.push(KernelBinding::texture(
            t.name,
            slot,
            t.d3,
            "Handle<Image>",
            SIM_LOC,
        ));
        if t.sampler {
            b.push(KernelBinding::sampler(
                t.sampler_name,
                slot + 1,
                "Handle<Image>",
                SIM_LOC,
            ));
        }
    }
    b
}

/// The resources of a module's `#[texture]` fields, in [`texture_bindings`] order.
fn texture_resources<M: ParticleModule>(images: &[AssetId<Image>]) -> Vec<KernelResource> {
    let mut r = Vec::new();
    for (t, id) in M::textures().iter().zip(images) {
        r.push(KernelResource::Image(*id));
        if t.sampler {
            r.push(KernelResource::Sampler(*id));
        }
    }
    r
}

/// Does the module's generated simulation module declare the `world` uniform?
fn binds_world<M: ParticleModule>() -> bool {
    let i = M::info();
    i.fields || i.colliders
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
        let mut b = vec![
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
        ];
        if binds_world::<M>() {
            b.push(KernelBinding::uniform::<ParticleWorld>(
                "world",
                10,
                "ParticleWorld",
                SIM_LOC,
            ));
        }
        b.extend(texture_bindings::<M>());
        b
    }

    fn resources(&self) -> Vec<KernelResource> {
        let mut r = vec![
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
        ];
        if binds_world::<M>() {
            r.push(KernelResource::uniform(&self.world));
        }
        r.extend(texture_resources::<M>(&self.textures));
        r
    }

    fn generated_module() -> (&'static str, String) {
        let mut source = prism_compute::generate_module_source(Self::NAME, &Self::bindings());
        let luts = M::luts();
        if !luts.is_empty() {
            // Imports go right after the header comment.
            source = source.replacen(
                '\n',
                "\nimport bevy_prism::particles::over_life::lut_coord_n;\n",
                1,
            );
            source.push_str(&lut_functions(&luts));
        }
        let bindable = M::bindable_params();
        if !bindable.is_empty() {
            source = source.replacen('\n', "\nimport bevy_prism::particles::types;\n", 1);
            source.push_str(&bind_functions(&bindable));
        }
        let info = M::info();
        if info.fields {
            source = source.replacen(
                '\n',
                "\nimport bevy_prism::particles::forces::field_acceleration;\n",
                1,
            );
            source.push_str(WIND_FUNCTION);
        }
        if info.neighbors.is_some() {
            source = source.replacen(
                '\n',
                "\nimport bevy_prism::particles::grid::{cell_coord_in, cell_index};\n",
                1,
            );
            source.push_str(NEIGHBOR_FUNCTIONS);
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
                .register_gpu_type::<ParticleFrame>()
                .register_gpu_type::<ParticleWorld>();
        }
    }
}

// --------------------------------------------------------------------------------------------
// The world pass
// --------------------------------------------------------------------------------------------

/// Words of a typed-event record before the payload: sequence (+1, 0 is an empty slot), frame,
/// instance row, instance user, position (3), reserved, velocity (3), reserved.
///
/// The ring is an array of atomics: word 0 is the number of events ever written (what `emit_event`
/// takes its sequence number from), the records follow.
pub const EVENT_HEADER_WORDS: u32 = 12;

/// Typed events: the WESL `emit_event` of the module's world module, and its layout on the CPU.
/// The payload is written as the bytes of the event type's own layout (`GpuType`: Rust and WGSL
/// agree), so the CPU reads it back with a plain copy.
pub(crate) struct EventCodec {
    /// Words of one ring record: the header and the payload rounded up.
    pub words: u32,
    /// Struct name in WESL.
    pub name: String,
    /// The import of the payload type (when it has a WESL module).
    pub import: String,
    /// The declaration of the payload type (when it has none).
    pub inline: String,
    /// The stores of the payload's fields.
    pub stores: String,
}

/// Parses the fields (`name`, WGSL type, byte offset) out of a `GpuType`'s struct declaration
/// (`struct_decl` writes `name: type,  // offset N` per field).
fn payload_fields(source: &str) -> Vec<(String, String, u32)> {
    let mut out = Vec::new();
    for line in source.lines() {
        let l = line.trim();
        let Some((decl, off)) = l.split_once("// offset ") else {
            continue;
        };
        let Some((name, ty)) = decl.trim().trim_end_matches(',').split_once(':') else {
            continue;
        };
        // `@align(16) @size(..)` prefixes.
        let name = name.split_whitespace().last().unwrap_or(name).to_string();
        let Ok(off) = off.trim().parse::<u32>() else {
            continue;
        };
        out.push((name, ty.trim().to_string(), off));
    }
    out
}

/// The `emit_event` support for the event type `E`, or why it cannot be one.
pub(crate) fn event_codec<E: GpuType>() -> Result<EventCodec, String> {
    use prism_gpu::GpuLayout;
    let mut defs = Vec::new();
    E::collect_structs(&mut defs);
    let Some(def) = defs.last() else {
        return Err("an event type must be a struct".into());
    };
    let size = <E as GpuLayout>::SIZE as u32;
    let words = EVENT_HEADER_WORDS + size.div_ceil(4);
    let mut stores = String::new();
    for (name, ty, off) in payload_fields(&def.source) {
        if name.starts_with("_pad") {
            continue;
        }
        let (comps, base): (usize, &str) = match ty.as_str() {
            "f32" => (0, "f32"),
            "u32" => (0, "u32"),
            "i32" => (0, "i32"),
            "vec2<f32>" => (2, "f32"),
            "vec3<f32>" => (3, "f32"),
            "vec4<f32>" => (4, "f32"),
            "vec2<u32>" => (2, "u32"),
            "vec3<u32>" => (3, "u32"),
            "vec4<u32>" => (4, "u32"),
            "vec2<i32>" => (2, "i32"),
            "vec3<i32>" => (3, "i32"),
            "vec4<i32>" => (4, "i32"),
            other => {
                return Err(format!(
                    "the event field `{name}` has the type `{other}`: an event payload is a flat \
                     struct of f32, u32 and i32 and vectors of them"
                ));
            }
        };
        let word = |value: String| {
            if base == "u32" {
                value
            } else {
                format!("bitcast<u32>({value})")
            }
        };
        if comps == 0 {
            stores.push_str(&format!(
                "    atomicStore(&ring[base + {}u], {});\n",
                EVENT_HEADER_WORDS + off / 4,
                word(format!("payload.{name}"))
            ));
        } else {
            for (k, c) in ["x", "y", "z", "w"][..comps].iter().enumerate() {
                stores.push_str(&format!(
                    "    atomicStore(&ring[base + {}u], {});\n",
                    EVENT_HEADER_WORDS + off / 4 + k as u32,
                    word(format!("payload.{name}.{c}"))
                ));
            }
        }
    }
    // An import goes with the imports at the top; a struct that has no module is declared inline,
    // after them.
    let (import, inline) = match def.module {
        Some(m) => (format!("import {m}::{};\n", def.name), String::new()),
        None => (String::new(), format!("\n{}\n", E::wgsl_definitions())),
    };
    Ok(EventCodec {
        words,
        name: def.name.to_string(),
        import,
        inline,
        stores,
    })
}

/// The world pass of a module with colliders, hooks or typed events: runs after the simulation's
/// update and before its spawns. Its bindings are the simulation's (`prism_generated::<module>`)
/// plus the two it adds (`hits`, `ring`, in `prism_generated::<module>_world`): the hit buffer of
/// the type's `Spawn::on_collision_of` children and the ring the typed events are written to.
#[derive(Component)]
pub(crate) struct ParticleWorldPass<M: ParticleModule> {
    pub particles: GpuBuffer<ParticleCore>,
    pub looks: GpuBuffer<<M::Layout as ParticleLayout>::Cold>,
    pub dead: GpuBuffer<u32>,
    pub counters: GpuBuffer<u32>,
    pub instances: GpuBuffer<ParticleInstance>,
    pub events: GpuBuffer<DeathEvent>,
    pub hits: GpuBuffer<DeathEvent>,
    pub ring: GpuBuffer<u32>,
    pub params: M::Params,
    pub frame: ParticleFrame,
    pub world: ParticleWorld,
    /// The images of the module's `#[texture]` fields (a hook may sample them).
    pub textures: Vec<AssetId<Image>>,
    pub _m: PhantomData<fn() -> M>,
}

impl<M: ParticleModule> Clone for ParticleWorldPass<M> {
    fn clone(&self) -> Self {
        Self {
            particles: self.particles.clone(),
            looks: self.looks.clone(),
            dead: self.dead.clone(),
            counters: self.counters.clone(),
            instances: self.instances.clone(),
            events: self.events.clone(),
            hits: self.hits.clone(),
            ring: self.ring.clone(),
            params: self.params,
            frame: self.frame,
            world: self.world,
            textures: self.textures.clone(),
            _m: PhantomData,
        }
    }
}

impl<M: ParticleModule> Kernel for ParticleWorldPass<M> {
    const NAME: &'static str = M::WORLD_NAME;
    const MODULE: &'static str = M::WORLD_MODULE;

    fn shader() -> ShaderRef {
        ShaderRef::Handle(sim_handle(M::WORLD_NAME))
    }

    fn entry_point() -> &'static str {
        "main"
    }

    fn bindings() -> Vec<KernelBinding> {
        let mut b = vec![
            storage::<ParticleCore>("particles", 0, Access::ReadWrite, false),
            storage::<<M::Layout as ParticleLayout>::Cold>("looks", 1, Access::ReadWrite, false),
            storage::<u32>("dead", 2, Access::ReadWrite, false),
            storage::<u32>("counters", 3, Access::ReadWrite, true),
            storage::<ParticleInstance>("instances", 4, Access::Read, false),
            storage::<DeathEvent>("events", 5, Access::ReadWrite, false),
            KernelBinding::uniform::<M::Params>(
                "params",
                8,
                std::any::type_name::<M::Params>(),
                SIM_LOC,
            ),
            KernelBinding::uniform::<ParticleFrame>("frame", 9, "ParticleFrame", SIM_LOC),
        ];
        if binds_world::<M>() {
            b.push(KernelBinding::uniform::<ParticleWorld>(
                "world",
                10,
                "ParticleWorld",
                SIM_LOC,
            ));
        }
        b.push(storage::<DeathEvent>("hits", 11, Access::ReadWrite, false));
        b.push(storage::<u32>("ring", 12, Access::ReadWrite, true));
        b.extend(texture_bindings::<M>());
        b
    }

    fn resources(&self) -> Vec<KernelResource> {
        let mut r = vec![
            KernelResource::Buffer(self.particles.id()),
            KernelResource::Buffer(self.looks.id()),
            KernelResource::Buffer(self.dead.id()),
            KernelResource::Buffer(self.counters.id()),
            KernelResource::Buffer(self.instances.id()),
            KernelResource::Buffer(self.events.id()),
            KernelResource::uniform(&self.params),
            KernelResource::uniform(&self.frame),
        ];
        if binds_world::<M>() {
            r.push(KernelResource::uniform(&self.world));
        }
        r.push(KernelResource::Buffer(self.hits.id()));
        r.push(KernelResource::Buffer(self.ring.id()));
        r.extend(texture_resources::<M>(&self.textures));
        r
    }

    /// Only what the world pass adds (`hits`, `ring`) and `emit_event`: the rest is the
    /// simulation's module, so a hook that calls `wind()` or a curve does not declare a binding
    /// twice.
    fn generated_module() -> (&'static str, String) {
        let extra: Vec<KernelBinding> = Self::bindings()
            .into_iter()
            .filter(|b| b.name == "hits" || b.name == "ring")
            .collect();
        let mut source = prism_compute::generate_module_source(Self::NAME, &extra);
        if M::info().has_event {
            match event_codec::<M::Event>() {
                Ok(c) => {
                    source = source.replacen(
                        '\n',
                        &format!(
                            "\nimport prism_generated::{}::frame;\nimport bevy_prism::particles::types;\n{}",
                            M::NAME,
                            c.import
                        ),
                        1,
                    );
                    source.push_str(&c.inline);
                    source.push_str(&format!(
                        "
// Sends a typed event to the CPU (a `ParticleEvent<{ty}>` message, a couple of frames later): where
// it happened, how fast the particle was going, and the payload. `instance` is the one the hook
// received (its row and `user` travel with the event). Events are written to a ring of
// `events(.., capacity = N)` records; an event the CPU did not read before the ring wrapped is lost
// and counted (`ParticleTypes::event_stats`). Does nothing when the emitter turned the event off.
fn emit_event(instance: types::ParticleInstance, position: vec3<f32>, velocity: vec3<f32>, payload: {ty}) {{
    if (frame.flags & 16u) == 0u {{
        return;
    }}
    let seq = atomicAdd(&ring[0u], 1u);
    let base = 1u + (seq % frame.ring_capacity) * frame.ring_words;
    atomicStore(&ring[base], seq + 1u);
    atomicStore(&ring[base + 1u], frame.main_frame);
    atomicStore(&ring[base + 2u], instance.index);
    atomicStore(&ring[base + 3u], instance.user);
    atomicStore(&ring[base + 4u], bitcast<u32>(position.x));
    atomicStore(&ring[base + 5u], bitcast<u32>(position.y));
    atomicStore(&ring[base + 6u], bitcast<u32>(position.z));
    atomicStore(&ring[base + 8u], bitcast<u32>(velocity.x));
    atomicStore(&ring[base + 9u], bitcast<u32>(velocity.y));
    atomicStore(&ring[base + 10u], bitcast<u32>(velocity.z));
{stores}}}
",
                        ty = c.name,
                        stores = c.stores
                    ));
                }
                Err(e) => panic!(
                    "module `{}`: the event type `{}`: {e}",
                    M::NAME,
                    M::EVENT_NAME
                ),
            }
        }
        (Self::MODULE, source)
    }

    fn register_types(app: &mut App) {
        use prism_gpu::GpuTypeAppExt;
        if app.world().contains_resource::<Assets<Shader>>() {
            app.register_gpu_type::<DeathEvent>()
                .register_gpu_type::<ParticleWorld>();
            if M::info().has_event {
                app.register_gpu_type::<M::Event>();
            }
        }
    }
}

/// Registers the world pass shader and kernel of `M` (a module that needs one).
pub(crate) fn register_world<M: ParticleModule>(app: &mut App) {
    if !M::info().needs_world_pass() {
        return;
    }
    if let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() {
        let _ = shaders.insert(
            sim_handle(M::WORLD_NAME).id(),
            Shader::from_wesl(world_source::<M>(), sim_asset_path(M::WORLD_NAME)),
        );
    }
    app.add_kernel::<ParticleWorldPass<M>>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_per_view_build_is_the_build_with_the_views_test() {
        let src = build_view_source();
        assert!(src.contains("particle_build_view::"));
        assert!(src.contains("sphere_in_view(view.clip_from_world"));
        assert!(!src.contains("particle_build::"));
    }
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
