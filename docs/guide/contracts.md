# Choosing a contract: which derive do I need?

Prism has several derives, and the name of each one tells you **who owns the entry point and the bindings**. A *contract* is the pair "Rust data + WESL hooks": you describe the data in a Rust struct, you write a few WESL functions (the hooks), and Prism supplies everything around them. This guide helps you pick the derive, shows what each one costs and gives you, and shows what to do when a contract is not enough: drop down to `Kernel`.

> Baseline: Bevy **0.20.1** and Prism 0.7.0 (the shader graph; unreleased). The rule that decides which derives exist (and which will not) is [decision D8](../decisions.md#d8--when-a-new-derive-is-justified).

## 1. Two layers

- **Primitives.** `GpuType`/`gpu_type`, `MaterialGlobals` and `ParticleLayout` only describe **data** (layout, the generated WESL struct, a global resource; for `ParticleLayout`, the attributes of a particle and how they are stored). `Kernel` is the compute primitive: you write the whole `@compute` entry point and every binding, and Prism generates the bindings module, compiles, validates and schedules it in the GPU graph.
- **Domain contracts.** `SurfaceMaterial`, `SurfaceMaterial2d`, `SpriteSurface`, `PostProcessMaterial` and `ParticleModule`. Here you write **only hook functions** (`surface()`, `post()`, `spawn()`...). Prism owns the entry point, the bindings, the pipeline and the Bevy integration around them.

`ParticleModule` is built on `Kernel`: the particle simulation is an ordinary `impl Kernel` (see `impl<M: ParticleModule> Kernel for ParticleSim<M>` in [`crates/prism_particles/src/kernels.rs`](../../crates/prism_particles/src/kernels.rs)) whose entry point calls your `spawn()` and `update()`. A contract is therefore not a different engine: it is a `Kernel` (or a Bevy material) whose entry point Prism wrote for you.

## 2. The table

| Derive | What you write | What Prism owns | When to use it |
|---|---|---|---|
| `GpuType`, `#[gpu_type]` | A Rust struct or enum | The layout checks (uniform and storage), the padding, the generated WESL struct | Any data shared by Rust and WESL |
| `MaterialGlobals` | A Rust struct | One GPU resource per type, bound in every material and kernel that asks for it | Weather, time of day, anything global |
| `Kernel` | The whole `@compute` entry point (WESL) and every binding (Rust fields) | The `prism_generated::<name>` bindings module, the pipeline cache, validation against the shader, the dispatch and its place in the GPU graph | General-purpose GPU work: simulation, culling, filters, anything a contract does not cover |
| `SurfaceMaterial` | `surface()` (and optionally `vertex()`; `light()` and `ambient()` with `model = Custom`) | The vertex and fragment entry points, the bindings, forward, deferred, prepass, shadows, OIT, lighting, Bevy's batching | A 3D mesh with a custom look |
| `SurfaceMaterial2d` | `surface2d()` | The `Material2d` pipeline and its bindings | A custom look on a `Mesh2d` (backgrounds, tiles, water) |
| `SpriteSurface` | `sprite()` | Bevy's sprite pipeline, atlas, flip, tint and slicing; the bindings | A custom look on a `Sprite` that keeps the sprite features |
| `PostProcessMaterial` | `post()` | The render graph node, the full-screen pass, the source and destination targets, the prepass inputs the effect asks for (`reads(..)`) | A full-screen effect on a camera |
| `ParticleModule` | `spawn()` and `update()` | The particle buffers, the dead list, spawn rate and bursts, dispatch, collision, sorting, drawing, the baked tables of `#[curve]` and `#[gradient]` | GPU particles |
| `ParticleLayout` | A Rust struct of roles (`#[particle(position)]`, ...) and custom attributes | The hot/cold buffer split, the generated WESL struct and its load/store helpers | The attributes of a particle, when the default (`StdParticle`) is not what you need. A data derive with no hooks, like `GpuType` |

`ParticleModule` is v1's `VfxModule`, renamed and extended: it is the same contract (an `Emitter` and a `VfxPlayer` play it, [guide](vfx.md#1-a-module-an-emitter-and-a-player)), and `VfxModule` still works as a deprecated alias for one release ([migration](vfx.md#9-migrating-from-vfxmodule)). The [particles proposal](../vfx-particles-proposal.md) has the rationale; particle renderers (`StdParticleMaterial` and your own) are ordinary `SurfaceMaterial`s, not a new contract. A whole effect (emitters, a light, a shake, parameters) is a `Vfx` asset, built in code or written as a `.vfx.ron` ([guide](vfx.md#21-vfx-an-effect-as-data)): data over these contracts, with no derive of its own.

Two reading rules:

1. **Hooks, not entry points.** If the table says "hook" the function has a fixed signature and Prism calls it. If it says "entry point" (only `Kernel`) *you* decide the workgroup size, the threads and what each one does.
2. **The derive is also the ownership boundary.** What Prism owns, you cannot change from the hook. Need something it does not do? That is the signal to go one level down (section 5).

## 3. Which one do I need?

1. Is it only data shared with the shader? `GpuType` (or `MaterialGlobals` for a global).
2. Is it something drawn on a mesh? 3D: `SurfaceMaterial`. `Mesh2d`: `SurfaceMaterial2d`. `Sprite`: `SpriteSurface`.
3. Is it a full-screen effect on a camera? `PostProcessMaterial`.
4. Is it particles? `ParticleModule` (and `ParticleLayout` if the default attributes are not enough).
5. Anything else that computes on the GPU: `Kernel`.
6. You would rather not write the hooks in WESL? A **shader graph** writes them for you (section 7): there is no new derive.

Some features combine more than one contract. The [grass example](materials.md#9-from-compute-to-material) is a `Kernel` (culling) feeding a `SurfaceMaterial` (drawing); the [particles](vfx.md) draw through a `SurfaceMaterial` of your own. A `Kernel` writes a buffer, a material reads it: they meet in a `GpuBuffer`.

## 4. The same vocabulary everywhere

The field attributes are one shared vocabulary; each derive accepts the subset that makes sense for it.

| Attribute | `Kernel` | `SurfaceMaterial` | `SurfaceMaterial2d` | `SpriteSurface` | `PostProcessMaterial` | `ParticleModule` |
|---|---|---|---|---|---|---|
| `#[param]` (small CPU value, in the uniform) | yes (`#[uniform]` is an alias) | yes | yes | yes | yes | yes |
| `#[texture]` | yes | yes | yes | yes | yes | |
| `#[storage]` | read, write, read_write, atomic, ping_pong | read | read | | | |
| `#[storage_texture]` | yes | read | | | | |
| `#[variant]` (shader def, switches the pipeline) | yes | yes | yes | yes | yes | |
| `#[instance]` | | yes | yes | | | |
| `#[blend]` | | yes | yes | | | |
| `#[view]` (camera resource) | yes | | | | | |
| `#[weight]`, `#[order]` | | | | | yes | |
| `#[curve]` (a `ParticleCurve<f32>`, baked to a 64-sample table) | | | | | | yes |
| `#[gradient]` (a `ParticleGradient`, baked to a 64-sample table) | | | | | | yes |
| `#[mesh_sampler]` (a `Handle<Mesh>` sampled by area, one per module) | | | | | | yes |

`#[curve]`, `#[gradient]` and `#[mesh_sampler]` are enabled on `ParticleModule` only (curves and gradients bake to a lookup table in the module's uniform, see [particles](vfx.md#3-curves-and-gradients); a mesh sampler uploads a triangle table, see [renderers](vfx.md#18-renderers)); on every other derive they still fail with ``#[curve]` is not supported yet on <Derive>``, so that a later release can add them without breaking anyone. `ParticleModule` also takes flags and options for the world (`collide = Colliders`, `fields`, `on_collide`, `on_death`, `immortal`, `events(T)`, `neighbors(radius = ..)`: [guide](vfx.md#22-the-world-colliders-force-fields-hooks-events-neighbours)). `ParticleLayout` has its own field attributes (`#[particle(..)]`, including `forward` and the renderer roles `axis`, `mesh_index`, `frame`, `ribbon_id`, `ribbon_order`), described in the [particles](vfx.md#2-layouts) guide.

An attribute outside the list of a derive is always the same error, which names what *is* supported:

```text
error: `#[instance]` is not supported on PostProcessMaterial (supported: #[param], #[texture], #[variant], #[weight], #[order]): per-instance data and blend modes belong to the surface contracts, not to a full-screen effect
```

## 5. One effect, two ways: sparks

The same sparks, first as a `ParticleModule` and then as a raw `Kernel`. Both Rust blocks are compiled as doctests (`cargo test --doc -p bevy_prism`) and the shaders are real files in the repository.

### As a `ParticleModule`

The Rust side is the data and the spawn:

```rust,no_run
use bevy::prelude::*;
use bevy_prism::particles::Spawn;   // not in the prelude: `bevy::prelude` has its own `Spawn`
use bevy_prism::prelude::*;

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks {
    #[param] speed: f32,
    #[param] gravity: f32,
}

static SPARKS: EmitterType = EmitterType::new("sparks");

fn setup(
    mut commands: Commands,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut effects: ResMut<Assets<Sparks>>,
) {
    // An emitter type owns one arena; a `VfxPlayer` plays an instance of it.
    types
        .define(
            &SPARKS,
            Emitter::new(effects.add(Sparks { speed: 9.0, gravity: 9.8 }))
                .spawn(Spawn::rate(6_000.0))
                .sort(ParticleSort::BackToFront),
        )
        .unwrap();
    commands.spawn((
        VfxPlayer::new(sets.add(EmitterSet::single_of(SPARKS))),
        Transform::from_xyz(0.0, 1.0, 0.0),
    ));
}

App::new()
    .add_plugins((DefaultPlugins, PrismPlugins))
    .add_vfx_module::<Sparks>()
    .add_systems(Startup, setup)
    .run();
```

The WESL side is two hooks (an excerpt of the real [`assets/vfx/sparks.wesl`](../../crates/bevy_prism/assets/vfx/sparks.wesl), run by the [`vfx`](../../crates/bevy_prism/examples/vfx.rs) example; `Sparks` there also has a `#[gradient]` and a `#[curve]`):

```wesl
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import bevy_prism::particles::random::random;
import bevy_prism::particles::shape::cone;
import bevy_prism::particles::forces::gravity;
import prism_generated::sparks::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let s = cone(in.seed, 26.0, 0.02);
    let dir = (in.world_from_local * vec4<f32>(s.direction, 0.0)).xyz;
    p.vel = dir * params.speed * (0.6 + 0.4 * random(in.seed ^ 0x77u));
    p.life = 1.0 + 1.5 * random(in.seed ^ 0x88u);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    return q;
}
```

That is all: you did not declare a buffer, a dead list, an emission counter, a dispatch, a collision pass or a sort. `.spawn_rate(..)`, `.sort(..)` and `collide = Depth` ask Prism for them.

### As a raw `Kernel`

Now the same motion with the primitive. Here the particle layout, the buffer, the respawn policy and the dispatch are yours:

```rust,no_run
use bevy::prelude::*;
use bevy_prism::prelude::*;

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
    #[storage(read_write)] sparks: GpuBuffer<Spark>,
    #[param] params: SparkParams,
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    // Zeroed: age == life == 0, so every slot respawns on the first frame.
    let sparks = gpu.buffer_uninit::<Spark>(65_536);
    commands.spawn((
        SparksRaw { sparks: sparks.clone(), params: SparkParams::new(0.0, 9.8, 9.0, 0) },
        Dispatch::per_element(&sparks),
    ));
}

fn tick(time: Res<Time>, mut kernels: Query<&mut SparksRaw>) {
    for mut k in &mut kernels {
        k.params.dt = time.delta_secs();
        k.params.frame += 1;
    }
}

App::new()
    .add_plugins((DefaultPlugins, PrismPlugins))
    .add_kernel::<SparksRaw>()
    .add_systems(Startup, setup)
    .add_systems(Update, tick)
    .run();
```

And the WESL is a whole compute shader ([`assets/shaders/sparks_raw.wesl`](../../crates/bevy_prism/assets/shaders/sparks_raw.wesl), checked against the Rust bindings by `crates/bevy_prism/tests/contracts_guide.rs`):

```wesl
import prism_generated::sparks_raw::{sparks, params};

fn hash(x0: u32) -> u32 { /* a PCG-style hash */ }
fn rand01(seed: u32) -> f32 { /* hash -> [0, 1) */ }

@compute @workgroup_size(64)
fn update(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&sparks) { return; }
    var s = sparks[i];
    if s.age >= s.life {
        // Dead (or never born): respawn with a fresh velocity and life.
        let seed = i * 4u + params.frame * 0x9e3779b9u;
        s.pos = vec3<f32>(0.0);
        s.vel = vec3<f32>(rand01(seed) - 0.5, 0.6 + 0.4 * rand01(seed + 1u), rand01(seed + 2u) - 0.5) * params.speed;
        s.age = 0.0;
        s.life = 0.8 + 0.6 * rand01(seed + 3u);
    }
    s.vel.y -= params.gravity * params.dt;
    s.pos += s.vel * params.dt;
    s.age += params.dt;
    sparks[i] = s;
}
```

### What the difference is

| | `ParticleModule` | `Kernel` |
|---|---|---|
| You write | `spawn()` and `update()` | `@compute` entry point, workgroup size, bounds check, respawn policy |
| Particle layout | `StdParticle` (`pos`, `vel`, `age`, `life`, `color`, `size`, `rotation`, `custom`) or your own `ParticleLayout` | Yours (`Spark` above) |
| Emission (rate, bursts, sub-emitters) | `.spawn_rate(..)`, `.burst(..)`, `.on_death_of(..)` | Yours: every dead slot respawns at once, in this sketch |
| Aging and death | Prism integrates `pos += vel * dt` and kills at `age >= life` | Yours |
| Collision, sorting | `collide = Depth`, `.sort(..)` | Not provided |
| Drawing | `ParticleRender::billboard(material)` (`StdParticleMaterial` or your own) | Yours: a `SurfaceMaterial` that reads the buffer, or `GpuInstances` |
| Bindings and dispatch | Prism | Prism generates the bindings; you choose `Dispatch` |

The raw version is only the simulation: it draws nothing yet, and every row where the `Kernel` column says "yours" or "not provided" is code you write (or choose not to).

## 6. When the contract is not enough: drop down to `Kernel`

A contract fixes the parts Prism owns. When your case needs one of them, do not fight the contract: use `Kernel` for that part and keep the contract for the rest.

- **A particle needs its own attributes**: a `ParticleLayout` is enough (roles plus any custom attributes). **A particle needs neighbors, per-particle state machines or particle-particle forces** (not in `ParticleModule` yet): write the simulation as a `Kernel` over your own `GpuBuffer<T>` and draw it with a `SurfaceMaterial` that reads the buffer, as in the [`grass`](../../crates/bevy_prism/examples/grass.rs) example (see [from compute to material](materials.md#9-from-compute-to-material)).
- **A material needs data computed on the GPU** (a heightfield, a flow map): a `Kernel` writes a `GpuBuffer` or a `GpuTexture`; the material declares `#[storage(read)]` or `#[texture]` on the same resource. The [GPU graph](advanced-compute.md#1-the-gpu-graph-what-runs-before-what) orders the two for you.
- **A post-processing effect needs several passes or intermediate buffers**: a `Kernel` scheduled at `GpuStage::PostProcess` (with `#[view]` for the camera resources), or a chain of `PostProcessMaterial`s.

Going down costs you what the contract gave: you write the entry point, the bounds checks and the dispatch, and you lose the contract's built-in features (for `SurfaceMaterial`: lighting, prepass, shadows). In return nothing is fixed: the data layout, the threads and the schedule are yours. The attributes are the same (`#[param]`, `#[storage]`, `#[texture]`, `#[variant]`), so moving a value from a contract to a `Kernel` is a copy of the field.

If you find yourself dropping down for the same reason again and again, that is a request for the contract to grow: file an issue. New capabilities normally arrive as an **attribute** on an existing derive (a `#[param(..)]` option, a `SurfaceMaterial` flag); a new derive is added only when Prism owns a new entry point with a different hook signature (D8).

## 7. The shader graph writes the hooks, it is not a contract

The shader graph (`.pgraph`, [guide](shader-graph.md)) adds **no derive and no entry point** ([decision D8](../decisions.md#d8--when-a-new-derive-is-justified)): it is a front end that writes the hook functions of the contracts above, as the same WESL a person would write, and everything downstream (the pipelines, the shader gate, hot reload, the validation against the generated bindings) is unchanged.

| The graph's `kind` | It writes | Who owns the layout | Convert to code gives |
|---|---|---|---|
| `Surface` | `surface()` and optionally `vertex()` (with `Varyings`); with `settings.model: Graph` also `light()` and `ambient()` | the graph (a dynamic material, no Rust type) or a typed `SurfaceMaterial` (`#[material(shader = "x.pgraph")]`) | `<name>.wesl` and a `#[derive(SurfaceMaterial)]` struct with `#[param]`, `#[texture]`, `#[variant]`, `#[instance]` and `#[material(..)]` |
| `Light` | `light()` and `ambient()` for several materials (`model: Graph("lights/x.pgraph")`) | the materials that use it | the two functions and the fields they read |
| `Subgraph` | one WESL function, pure, used by other graphs as a node | none | the function (and, with **Publish as node**, an annotated `@node` function) |
| `Post` | `post()` | a typed `PostProcessMaterial` (`#[post(shader = "x.pgraph")]`; there is no dynamic form) | a `#[derive(PostProcessMaterial)]` struct with `#[post(.., reads(..))]` |
| `Particle` | `spawn()` and `update()` | a typed `ParticleModule` (`#[particles(shader = "x.pgraph")]`) | a `#[derive(ParticleModule)]` struct with `#[param]`, `#[curve]`, `#[gradient]` and `#[particles(layout, ..)]` |

Two consequences for choosing. A graph is **one-way**: "Convert to code" writes WESL and the derive struct, and from then on they are yours (there is no WESL-to-graph import). And a graph never gets what a derive does not offer: it cannot write an entry point, so a `Kernel` has no graph (compute graphs are a v0.8.0 candidate); the places where the derive says "no" (a `#[storage]` buffer in a dynamic material, a `#[curve]` in a surface material) are where the graph says "no" too.

## See also

- [The shader graph](shader-graph.md): the same hooks without WESL, and "Convert to code" back to the derives above.
- [First kernel](first-kernel.md) and [advanced compute](advanced-compute.md): `Kernel`, the GPU graph, `#[view]`.
- [Surface materials](materials.md) and [custom lighting](lighting.md): `SurfaceMaterial`.
- [2D](2d.md): `SurfaceMaterial2d` and `SpriteSurface`.
- [Post-processing](post-processing.md): `PostProcessMaterial`.
- [Particles](vfx.md): `ParticleModule` and `ParticleLayout`.
- [`docs/decisions.md`](../decisions.md): D8, the criterion for adding a derive.
