# GPU particles: `prism_particles` and `prism_vfx`

Particles are two crates. **`prism_particles`** is the simulation primitive: the particle buffers, the generated simulation kernel (spawn, update, events), scene collision, compaction, sorting, instanced drawing, the WESL block library, a ready-made material, and the **arena** that batches every instance of an emitter type into one set of dispatches. **`prism_vfx`** is the lifecycle layer on top of it: `VfxPlayer` (play once, loop, attach, stop, prewarm, seek), `EmitterSet`, `VfxCommands` (`emit` and `play_vfx` from gameplay) and the deprecated `ParticleEffect` wrapper; it re-exports the whole primitive, so `use bevy_prism::prelude::*` is all you need. You write a **particle module** in WESL with `spawn()` and `update()`, optionally a **particle layout** for the attributes, describe an **`Emitter`** (the module plus how it spawns, how big its arena is and how it is drawn), and play it. The examples are [`vfx_impacts.rs`](../../crates/bevy_prism/examples/vfx_impacts.rs) (hundreds of impacts per second, one-shots, an attached effect, budgets, culling), [`vfx.rs`](../../crates/bevy_prism/examples/vfx.rs) (fireworks with a sub-emitter, bouncing sparks and a smoke plume) and [`particles.rs`](../../crates/bevy_prism/examples/particles.rs) (1M particles).

![vfx_impacts](../img/v0.6.0/vfx_impacts.png)

![vfx](../img/v0.6.0/vfx.png)

> Baseline: Bevy **0.20.1** and Prism 0.6.0 (unreleased; VFX sessions V1, "Core DX", and V2, "Instances"). The `vfx` feature of `bevy_prism` is on by default, and `PrismPlugins` already includes `PrismVfxPlugin` (which adds `PrismParticlesPlugin`). The design, the roadmap of the next sessions and the deviations of each session are in [`docs/vfx-particles-proposal.md`](../vfx-particles-proposal.md). Both crates only use Prism's public API (compute, `prism_std`, instances, surface materials): they are also a large example of how to put together the pieces of [advanced compute](advanced-compute.md). Not sure which derive you need? See [choosing a contract](contracts.md).

## 1. A module, an emitter and a player

```rust
use bevy_prism::particles::Spawn;   // not in the prelude: bevy::prelude has its own `Spawn`

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks {
    #[param] speed: f32,
    #[param] gravity: f32,
    #[curve] size_over_life: ParticleCurve<f32>,       // baked to a table, sampled in WESL (section 3)
}

app.add_vfx_module::<Sparks>();

fn setup(mut commands: Commands, mut types: ResMut<ParticleTypes>, mut sets: ResMut<Assets<EmitterSet>>,
         mut effects: ResMut<Assets<Sparks>>) {
    // An emitter *type*: the module, how it spawns, how it is drawn. It owns one arena.
    types.define(&GRINDER, Emitter::new(effects.add(Sparks { speed: 9.0, gravity: 9.8, size_over_life: ParticleCurve::linear(1.0, 0.2) }))
        .spawn(Spawn::rate(6_000.0))               // or Spawn::bursts([(0.0, 500)]), per_meter, on_death_of
        .render(ParticleRender::billboard(spark_material))
        .sort(ParticleSort::BackToFront)           // ParticleSort::None for additive
        .collision(ParticleCollision { bounce: 0.45, friction: 0.2, floor: Some(0.0), ..default() })
    ).unwrap();
    // A player: the entity's transform is the instance's.
    commands.spawn((VfxPlayer::new(sets.add(EmitterSet::single_of(GRINDER))), Transform::from_xyz(-6.0, 1.2, 1.5)));
}
static GRINDER: EmitterType = EmitterType::new("grinder");   // a const handle: usable from anywhere
```

```wesl
// assets/vfx/sparks.wesl
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::particles::forces::gravity;
import prism_generated::sparks::{params, size_over_life};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;                           // at the emitter origin, at rest, 1 s life
    p.vel = random_direction(in.seed) * params.speed;
    p.life = 0.8 + 0.6 * random(in.seed ^ 0x9u);
    p.color = vec4<f32>(1.0, 0.7, 0.3, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.size = 0.05 * size_over_life(life01(q));
    return q;
}
```

Prism integrates `pos += vel * dt` (semi-implicit Euler), ages the particle and kills it when `age >= life`, **after** your `update()`. `#[particles(integrate = false)]` turns the position integration off for modules that move their particles themselves (ageing and death stay automatic).

| `#[particles(..)]` | |
|---|---|
| `shader = ".."` | the module's WESL file |
| `capacity = N` | the default particles per instance (a slice of the arena); `Emitter::capacity(n)` overrides it per emitter |
| `collide = Depth` | collision with the camera's prepass depth and normals (needs a layout with a velocity: a compile error otherwise) |
| `layout = MyLayout` | the particle's attributes (section 2); default `StdParticle` |
| `integrate = false` | no `pos += vel * dt` after `update()` |
| `name = ".."` | the `prism_generated::<name>` module (default: the type's snake_case) |

`SpawnInput` carries `particle` (the default), `index` (the spawn's index inside its request), `seed`, `time` (the **instance's clock**), `dt`, `origin` and `world_from_local` (the instance's `GlobalTransform`), `instance` (the instance's row of the table: `params`, `time`, `user`, `world_from_local`, `prev_world_from_local`), the emit fields `emit_position`, `emit_normal`, `emit_user` (section 15; for a rate or a burst: the instance origin, +Y and the instance's `user`), `spawn_t` (0 to 1 over a request) and, in a sub-emitter, `from_event` and `parent` (the parent particle at the moment of death, as the standard particle: `pos`, `vel`, `age`, `life`, `color`, `size`, `rotation`, `custom`). `UpdateInput` carries `index` (local to the instance's slice), `seed`, `time`, `dt`, `origin` and `instance`.

### The default layout, `StdParticle`

| `Particle` (the default layout) | |
|---|---|
| `pos`, `vel` | `vec3<f32>`, in world space |
| `age`, `life` | seconds |
| `color` | `vec4<f32>` (read by the draw) |
| `size` | billboard side, in meters |
| `rotation` | billboard angle, radians (read by materials with extras, like `StdParticleMaterial`) |
| `custom` | free `vec4<f32>` (your own attributes; a sub-emitter's child reads the parent's) |

## 2. Layouts

`#[derive(ParticleLayout)]` is the only new derive of the particles feature. It is **data** (no hooks, like `GpuType`): it lists the attributes each particle carries, with roles that tell the built-in stages what to read.

```rust
#[derive(ParticleLayout, Clone, Copy)]
struct Ember {
    #[particle(position)] pos: Vec3,      // required
    #[particle(velocity)] vel: Vec3,
    #[particle(age)] age: f32,            // required
    #[particle(lifetime)] life: f32,      // required
    #[particle(size)] size: f32,
    #[particle(color)] color: Vec4,       // linear RGBA
    #[particle(rotation)] spin: f32,
    heat: f32,                            // a custom attribute: any GpuType
    #[particle(cold)] tag: u32,           // (accepted on any non-core field; it is cold anyway)
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = Ember, shader = "vfx/embers.wesl", capacity = 20_000)]
struct Embers { #[param] lift: f32 }
```

```wesl
// assets/vfx/embers.wesl: the layout's module has the struct, the hook inputs and life01
import prism_generated::ember::{Ember, SpawnInput, UpdateInput, life01};
import prism_generated::embers::params;

fn spawn(in: SpawnInput) -> Ember { var p = in.particle; p.heat = 1.0; return p; }
fn update(in: UpdateInput, p: Ember) -> Ember {
    var q = p;
    q.heat = 1.0 - life01(q);
    q.vel.y += params.lift * in.dt;
    return q;
}
```

- **Hot and cold.** The split is automatic. The **hot** buffer is the 32-byte core (`position`, `age`, `velocity`, `lifetime`), which collision, sorting and ageing read every frame. Everything else is **cold** (the layout's generated struct, starting with `color`, `size`, `rotation`, then your attributes): `update` only writes it when it changed, and a module never sees the split. `#[particle(hot)]` is not supported yet (error with a pointer).
- **Roles** are checked at compile time: a missing `position`/`age`/`lifetime`, a role used twice, a field of the wrong type, `collide = Depth` on a layout without a `velocity` are all errors on the field or the struct. A layout without `velocity` simply does not integrate.
- **Names.** The layout is `prism_generated::<name>` (snake_case of the struct, or `#[layout(name = "..")]`); its cold struct is `prism_generated::<name>_cold`. A module and its layout cannot have the same name (a panic at registration says so).
- **What a sub-emitter child sees** of a parent with another layout is the standard particle (custom attributes are not forwarded; typed events come with the world session).
- WESL has no generics, so `SpawnInput.particle` and `life01(p)` live in the layout's module; the blocks of section 4 take plain vectors and scalars.

## 3. Curves and gradients

The "over life" behaviour of almost every effect is a curve. A `#[curve]` field (`ParticleCurve<f32>`) or `#[gradient]` field (`ParticleGradient`) of a module is **baked into a fixed table of 64 samples** in the module's parameters uniform, and the derive generates one WESL function per field in `prism_generated::<module>`:

```rust
ParticleCurve::keys([(0.0, 0.2), (0.3, 1.0), (1.0, 0.0)])              // linear between keys; .smooth() eases at the keys
ParticleCurve::linear(1.0, 0.0)   ParticleCurve::constant(0.5)
ParticleGradient::keys([(0.0, LinearRgba::new(1.0, 0.9, 0.5, 1.0)), (1.0, LinearRgba::new(0.2, 0.05, 0.02, 0.0))])
```

```wesl
import prism_generated::embers::{size_over_life, color_over_life};   // fn(t: f32) -> f32 / vec4<f32>
q.size = size_over_life(life01(q));
q.color = color_over_life(life01(q));
```

| Field | In the uniform | Size |
|---|---|---|
| `#[curve] c: ParticleCurve<f32>` | `array<vec4<f32>, 16>`: four samples per `vec4`, sample `i` at `[i / 4][i % 4]` | 256 B |
| `#[gradient] g: ParticleGradient` | `array<vec4<f32>, 64>`: one RGBA sample per `vec4` | 1 KiB |

The sample `i` is at `t = i / 63`; the function clamps `t` to `[0, 1]` and interpolates linearly between the two nearest samples (`bevy_prism::particles::over_life::lut_coord`). Changing a curve (edit the asset) is a uniform write, never a pipeline rebuild. Why a uniform: the simulation kernel already uses the 8 storage buffers the WebGPU default allows, and a uniform array needs no binding. The count is fixed in V1 (`#[curve(samples = N)]` is rejected). `ParticleCurve` and `ParticleGradient` are in the prelude (the V1 names `Curve` and `Gradient` clashed with `bevy::prelude`'s own `Curve` trait, so they were not; they remain for one release as deprecated type aliases). A field named like one of the simulation's bindings (`params`, `particles`, `looks`, ...) is an error.

## 4. The block library

`bevy_prism::particles::*` is a WESL library of small, pure functions (plain functions, not a framework: they compose with normal code). Each is checked on the GPU against a CPU reference (`crates/prism_particles/tests/blocks.rs`; hashes bit-identical, the rest within 1e-4).

| Module | Blocks |
|---|---|
| `shape` | `ShapeSample { position, direction }` in local space (+Y up): `point`, `sphere(seed, radius, thickness)`, `hemisphere`, `cone(seed, angle_deg, radius)`, `box_volume`, `box_surface` (area-weighted), `circle`, `disc`, `torus`, `line`. Transform both with `in.world_from_local` |
| `forces` | `gravity`, `drag` (exponential, step-size independent), `linear_drag`; accelerations `vortex`, `attractor`, `turbulence`, `curl_noise(pos, time)` (divergence-free; uses `bevy_prism::noise::perlin4`) |
| `over_life` | `fade_in_out`, `scale_in_out`, `flipbook_frame`, `flipbook_frame_over_life`; `lut_coord`, `curve_sample`, `gradient_sample` (the tables of section 3) |
| `orient` | `spin`, `face_velocity` (billboard angle), `align_to_axis`, `face_velocity_quat` |
| `random` | `random`, `random_range`, `random2/3/4`, `random_direction`, `random_in_sphere`, `random_in_disc`, `hash_seed` (all deterministic from the seed) |
| `math` | `remap`, `remap_clamped`, `smooth_damp` (frame-rate independent), `hsv_to_rgb`, `rotate_around_axis` |

Not in this release (listed in the proposal, filed as follow-ups): `mesh_surface`, `skinned_mesh_surface`, `wind` (it reads the world force fields of the world session). Example, a grinder whose emitter's rotation aims a cone:

```wesl
let s = cone(in.seed, 26.0, 0.02);
p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
p.vel = (in.world_from_local * vec4<f32>(s.direction, 0.0)).xyz * params.speed;
```

## 5. Spawning: rate, bursts, per meter and sub-emitters

`Emitter::spawn(Spawn::..)` adds a spawner; several **add up**:

```rust
Emitter::new(embers)
    .spawn(Spawn::rate(400.0))                    // per second, for as long as the instance runs
    .spawn(Spawn::rate(120.0).window(0.05, 0.6))  // only between 0.05 s and 0.6 s of the instance's clock
    .spawn(Spawn::bursts([(0.0, 200), (0.4, 80)])) // (time, count); Spawn::burst(n) is n at 0
    .spawn(Spawn::per_meter(30.0))                // 30 per meter the instance moves: tyre smoke, a trail
    .spawn(Spawn::on_death_of("rocket", 160))     // a sub-emitter, by name inside an EmitterSet
```

- **Rates and bursts** are accumulated on the CPU from the instance's clock (the same fraction carries over frames: `rate x time` to the particle) and become one spawn request per spawner per frame; the GPU takes the slots from the instance's free list.
- **Per meter** compares the instance's transform with its previous one (`InstanceInput`/the table keep both). `in.spawn_t` goes from 0 to 1 over the particles of a request, so the module can lay them along the motion: `mix(in.instance.prev_world_from_local[3].xyz, in.origin, in.spawn_t)`.
- **Sub-emitters:** `Spawn::on_death_of("rocket", 160)` spawns 160 particles wherever each particle of the emitter named `rocket` (in the same `EmitterSet`) dies, **in the same frame**. In `vfx`, each rocket that dies turns into 160 sparks with its color:

```rust
let fireworks = EmitterSet::new().emitter_of("rocket", ROCKETS).emitter_of("burst", BURSTS); // BURSTS has Spawn::on_death_of("rocket", 160)
```

```wesl
fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.parent.pos;
    p.vel = in.parent.vel * 0.25 + sphere(in.seed, 1.0, 0.0).direction * params.speed;
    p.color = vec4<f32>(hsv_to_rgb(vec3<f32>(in.parent.custom.x, 0.75, 1.0)), 1.0);
    return p;
}
```

`Spawn::on_collision_of` needs collision events, which arrive with the world session (prism-9g0.6).

## 6. Scene collision

With `collide = Depth`, a per-camera kernel (`#[view]` with the prepass depth and normal, the same technique as in [advanced compute](advanced-compute.md) §5, with the math from `bevy_prism::scene::math`) makes particles bounce off what the camera sees. The camera needs `DepthPrepass`, `NormalPrepass` and `Msaa::Off`. The response belongs to the emitter (`Emitter::collision(..)`), `ParticleCollision`:

| Field | |
|---|---|
| `bounce` | fraction of the normal velocity returned |
| `friction` | fraction of the tangential velocity lost |
| `thickness` | minimum thickness behind the surface that still counts as "just crossed" (grows with the frame's displacement) |
| `floor: Some(y)` | the scene floor: below it, where the depth sees nothing (off-screen, behind an object), the particle dies |

Screen-space collision only sees what the camera sees: a particle behind an object does not collide with what is hidden.

## 7. Drawing

`ParticleRender::billboard(material)` draws each live particle as a camera-facing quad (forward, transparent, sorted on the GPU with `ParticleSort::BackToFront`). Particle renderers are **not** a new contract (decision D8): the material is an ordinary `SurfaceMaterial` whose `vertex()` places the quad.

### `StdParticleMaterial`: no WESL at all

```rust
use bevy_prism::material::Blend;

let smoke = materials.add(
    StdParticleMaterial::default()
        .with_texture(asset_server.load("vfx/smoke_4x4.png"))
        .with_flipbook(Flipbook { columns: 4, rows: 4, fps: 0.0, blend_frames: true })  // 0 fps: plays over the life
        .with_blend(Blend::AlphaBlend)            // or Additive, Premultiplied, Multiply
        .with_soft_fade(0.8)                      // meters; needs the camera's DepthPrepass + Msaa::Off
        .with_emissive_scale(1.0),                // HDR values drive bloom
);
Emitter::new(module).render(ParticleRender::billboard(smoke)).sort(ParticleSort::BackToFront)
```

The texture multiplies the particle's color (without one: a soft disc); the flipbook is a `columns × rows` grid read row by row from the top-left, at `fps` frames per second of the particle's age (looping) or once over its life; the soft fade makes the quad transparent over `soft_fade` meters where it meets opaque geometry. The material is **unlit** (lighting stays cheap by default; lit particles arrive with the renderers session) and reads the particle's rotation, life and age through the per-particle extras. `PrismParticlesPlugin` registers it when the material plugin is present.

### Your own material

The material implements `ParticleMaterial` (it receives the instance buffer) and reads the instance from a `#[storage(read)]`:

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/vfx_spark.wesl", model = Unlit, blend = AlphaBlend,
           prepass = false, shadows = false, depth_write = false)]
struct Spark {
    #[param] intensity: f32,
    #[storage(read)] instances: GpuBuffer<InstanceTransform>,
}
impl ParticleMaterial for Spark {
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) { self.instances = instances; }
}
// one material asset per emitter type:
ParticleRender::billboard(sparks.add(Spark { intensity: 1.0, instances: gpu.buffer_uninit(1) }))
```

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface};
import bevy_prism::particles::draw::billboard;
import prism_generated::spark;

fn vertex(in: VertexInput) -> VertexOut {
    return billboard(in, spark::instances[in.instance_index]);   // uses scene::camera_right/up
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let color = spark::instances[in.instance_index].color;        // the particle color
    let a = color.a * (1.0 - smoothstep(0.4, 1.0, length(in.uv * 2.0 - 1.0)));
    if a < 0.004 { discard; }
    s.base_color = color.rgb * spark::params.intensity;
    s.alpha = a;
    return s;
}
```

To also read the particle's rotation, life, age and id, set `const EXTRAS: bool = true` in the `impl ParticleMaterial`, add a second `#[storage(read)] extras: GpuBuffer<Vec4>` field, bind it in `fn set_extras`, and use `bevy_prism::particles::draw::billboard_rotated(in, instance, extras.x)`. `extras[i]` is `(rotation, life01, age, id as bits)`; the pool only writes it when a material asks (the `particles` example, with 1M particles, does not).

## 8. CPU-side counters

`Emitter::with_stats()` makes the type record, every frame, its **drawn** count and the inversions of the draw order; with the counters the arena always keeps (spawns, deaths, spawns that found no slot, particles below the floor) `ParticleTypes::counters(&TYPE)` returns a `TypeCounters { frame, updates, alive, inversions, tunnel, born, deaths, dropped }`, all from the same frame. `ParticleTypes::spawned_until(&TYPE, frame)` says how many spawns the CPU requested up to a given frame, to check a count read back against its frame (the readback is labelled with the frame it was requested in: right after the pipelines compile it can describe the frame before, so allow one frame of lag at the very start). The `vfx` script uses them to run the checks from §5.3 of the Phase 5 design in a windowed scene: spawned = requested by the rate emitters (0 mismatches), live rockets = spawned − dead, 0 inversions, 0 particles tunneling through the floor, and burst spawns = 160 × rocket deaths (and the smoke plume fills up).

The readback has a cost (one command buffer per frame per type), so it only exists for a type somebody reads: a **named** type (`EmitterType::new`), a type with `with_stats()`, or an emitter without a declared `max_lifetime` in a `VfxPlayer`. A `ParticleEffect`'s private type has none, as in v1.

### The arena without `prism_vfx`

`ParticleTypes` is public API of `prism_particles`: `define` a type, `start` an instance, feed it an `InstanceInput` every frame (its clock, its step, its transform, its parameters), `report` it, `release` it, `emit` into the type. `crates/prism_particles/tests/arena.rs` is a complete example (particles under gravity, 24 instances in one set of dispatches, emits, full types, per-meter spawns; no `prism_vfx`).

## 9. Migrating from `VfxModule`

Nothing breaks: the v1 names still compile, with a deprecation warning that says what to use.

| v1 (0.5) | Now (0.6) |
|---|---|
| `#[derive(VfxModule)]` | `#[derive(ParticleModule)]` (the old derive forwards to it and warns) |
| `#[vfx(shader, capacity, collide, name)]` | `#[particles(..)]` (`#[vfx(..)]` is still accepted) |
| `impl VfxMaterial for M` | `impl ParticleMaterial for M` (every `VfxMaterial` is a `ParticleMaterial` without extras; the trait warns) |
| `VfxSort`, `VfxCollision`, `VfxRender`, `VfxBuffers`, `VfxCollide` | `ParticleSort`, `ParticleCollision`, `ParticleRender`, `ParticleBuffers`, `ParticleCollide` (the old names are aliases) |
| `VfxModule` (trait), `VfxInfo` | `ParticleModule`, `ParticleInfo` (deprecated aliases) |
| WESL `bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, random3, random_direction, random_in_sphere, hash_seed, life01}` | unchanged (the default layout's module); the new blocks are in `bevy_prism::particles::*` |
| WESL `bevy_prism::vfx::draw::billboard` | unchanged; also `bevy_prism::particles::draw::billboard` and `billboard_rotated` |
| `ParticleEffect` | a **deprecated thin wrapper** since V2: one private emitter type and one instance per entity. It keeps working (and its counters, `ParticleEffectStats` and `VfxRuntime`), but it does not batch: use `Emitter` + `VfxPlayer` (section 13). Removal with prism-3xc.20 |
| `Particle` has no `rotation` | `Particle.rotation` is new (it fits in the old padding, so the 80-byte layout is unchanged) |

New: `ParticleModule` also accepts `#[curve]` and `#[gradient]` fields and `layout = ..`; `ParticleLayout`; the block library; `StdParticleMaterial`; `bevy_prism::noise::{perlin4, simplex4}`. Crate layout: `bevy_prism::particles` is `prism_particles` (the primitive) and `bevy_prism::vfx` is `prism_vfx` (which re-exports it).

## 10. Per frame

Per **emitter type** (not per instance), in this order across all types:

1. `FrameStart`: **begin** (one thread per counter row: zeroes what the frame accumulates), **update** (`update()` on every live particle of every instance; rebuilds each instance's free list; writes death events if the type has children), **spawn** (one dispatch for all the frame's requests: rates, bursts, per-meter and emits), and the **events** of sub-emitters (children spawn where their parents died, in the same frame). Update runs **before** spawn, so spawns use the slots freed this frame.
2. Per camera (`AfterPrepass`), with collision or sorting: collision against the prepass depth/normal and the sort key (an instance that is culled or hidden is not drawn).
3. `Compact` of the live particles → `RadixSort` (if sorted) → `ArgsFromCount` → instance gather (which also counts the draw-order inversions with `with_stats`) → indirect draw (`GpuInstances::indirect_at` + `InstancedMaterial`).

Cost, in `particles` (1M, sorted, with collision; M4 Pro): 3.75 to 3.81 ms of GPU per frame in this release, against 3.79 to 3.90 ms for the V1 build measured alternately (the machine state moves it by about 0.1 ms) and 3.68 ms in v0.5.0 (see the "Deviations" sections of the proposal). A particle lives in two buffers (the 32 B core that collision and sorting read, and the cold attributes, written only when they change).

## 11. Limits

- Slices: the arena has `budget / stride` slices, at most 4096 (`MAX_ROWS`); `stride` is `capacity` rounded up to a power of two from 16 to 256, or a multiple of 256 above that. The particles of an instance never exceed `capacity`.
- A type has up to four sub-emitter children, and a child instance receives the deaths of exactly one parent instance.
- Per-stage storage buffers (the WebGPU default is 8): simulation 8 (particles, cold, free list, counters, instance table, events, spawn requests, flags), gather 8 (particles, cold, order, count, draw, extras, keys, counters), keys 4, collision 5, split 4, begin 2, event args 3, drawn count 2. The simulation and gather kernels are at the limit: a new binding needs a stage of its own (`kernels::tests` checks the table).
- Sorting and collision assume **one** camera; multiple viewpoints are prism-0cz.47. Only billboards: stretched, oriented, mesh and ribbon renderers, and lit particles, come with the renderers session.
- `#[particle(hot)]`, the roles `axis`, `mesh_index`, `frame`, `ribbon_id`, `ribbon_order`, `#[texture]` fields on a module and `#[curve(samples = N)]` are not available yet.
- No distance LOD, no particle-particle physics (neighbours are planned). Compaction and the update cover the arena's whole high-water mark of slices each frame.

## 12. Running

```sh
cargo run --release -p bevy_prism --example vfx_impacts
cargo run --release -p bevy_prism --example vfx
cargo run --release -p bevy_prism --example particles
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx_impacts   # PASS/FAIL
PRISM_GPU_TIMINGS=1 PRISM_GPU_TIMINGS_NODES=1 PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example particles
PRISM_IMPACTS_BENCH=arena PRISM_GPU_TIMINGS=1 PRISM_EXIT_AFTER=500 cargo run --release -p bevy_prism --example vfx_impacts  # or =v1
cargo test -p prism_particles -p prism_vfx                         # blocks vs CPU, layouts, the arena, players, StdParticleMaterial
```

## 13. Instances, arenas and budgets

Every `Emitter` is the definition of an **emitter type**, and every type owns one **arena**:

| | |
|---|---|
| `capacity(n)` | particles per instance: the size of a slice |
| `budget(n)` | particles in the whole arena, shared by all the instances (`budget / stride` slices; one slice by default) |
| `emit_slices(k)` | slices `VfxCommands::emit` spawns into (taken from the budget when the first emit arrives; 1 by default) |
| `on_budget_full(Skip \| Steal)` | what a new instance does when no slice is free: not start (a `VfxPlayer` goes straight to `Finished`, `was_skipped()`), or take the oldest instance's slice |

One hot buffer, one cold buffer and one free list serve the whole type. An **instance** is a slice plus a row of the type's **instance table** (a storage buffer with the instance's transform, previous transform, four `vec4` parameters, clock, `user` value, flags and sub-emitter links). Starting one is a CPU allocation from a free list: **no GPU buffer is created** and no pipeline compiled. The kernels find a slot's instance as `slot / stride`, so instances with different transforms, times and parameters share one dispatch per stage.

```rust
// An impact type: 4 slices of 4096 particles, fed by `emit`, tracked by `with_stats`.
types.define(&IMPACT_SPARKS, Emitter::new(sparks).capacity(4096).budget(4096 * 4).emit_slices(4)
    .render(spark_render).sort(ParticleSort::BackToFront).with_stats())?;
```

**A full type is visible.** `ParticleDiagnostics` (a resource) has one `TypeDiagnostics` per type, updated every frame: `dispatches` (recorded in the last frame), `instances`, `slices_used / slices_total`, `alive`, `drawn`, `refused` (instances that did not start), `stolen`, `dropped_spawns` (spawns that found no free slot in their slice, from the GPU), `emits_dropped` and **`saturated`** (any of those in the last 60 frames). The first time a type saturates it also logs one `warn!` with its name, its budget and the numbers; it logs again after it recovered and saturated anew. The `vfx_impacts` script asserts all of it. The inspector panel for these numbers is part of the tools session (prism-9g0.7).

## 14. Playing effects: `VfxPlayer`

A **`VfxPlayer`** plays an **`EmitterSet`**: one or more emitters built in code (`EmitterSet::new().emitter("name", Emitter..)` for inline emitters, one type per (set, name); `.emitter_of("name", TYPE)` for an instance of a type defined elsewhere, so many sets can share one arena and its budget; `EmitterSet::single(emitter)`, `single_of(TYPE)`).

```rust
// Fire and forget: plays once, the entity despawns itself when every particle has died.
commands.play_vfx(explosion.clone(), Transform::from_translation(hit)).insert(Blast);

// Attached: follows the drone, loops, and stops gracefully when it should.
let torch = commands.spawn((VfxPlayer::new(torch.clone()).looping().despawn_when_finished(),
                            ChildOf(drone), Transform::from_xyz(0.0, -0.3, 0.0))).id();
fn drone_down(mut players: Query<&mut VfxPlayer>) {
    for mut p in &mut players { p.stop(StopMode::Graceful); }   // Immediate clears everything this frame
}

// Per-instance parameters: two blasts with different sizes still share one dispatch.
VfxPlayer::new(blast).with_params([Vec4::new(11.0, 0.0, 0.0, 0.0), Vec4::new(1.7, 0.0, 0.0, 0.0), Vec4::ZERO, Vec4::ZERO])
```

| | |
|---|---|
| `VfxPlayer::new(source)` / `.looping()` | plays once / repeats the set's duration until stopped (the duration is `EmitterSet::duration`, or the end of the spawners: the last burst, the end of a window; an unbounded `Spawn::rate` plays until stopped) |
| `.despawn_when_finished()` | `commands.play_vfx` sets it; do not use it on an entity that is more than the effect |
| `.with_prewarm(s)` | the first `s` seconds are simulated hidden (a few frames of up to 0.1 s), so a campfire does not start empty; state `Prewarming` until then |
| `state()` | `Prewarming`, `Playing`, `Stopping` (no more spawns: a graceful stop, or the end of a non-looping set), `Finished` |
| `time()` | the effect's scaled clock (it includes a prewarm and wraps at the duration of a looping effect) |
| `pause()` / `resume()`, `set_time_scale(s)` | a paused instance neither spawns nor simulates and keeps its particles on screen |
| `restart()`, `seek(t)` | clear and start over / go to `t` (restarts if it is in the past, then fast-forwards hidden) |
| `stop(StopMode::Graceful \| Immediate)` | no new spawns, the last particle finishes / everything is cleared this frame |
| `with_params`, `set_param`, `with_user`, `with_seed` | the four per-instance `vec4`s (`in.instance.params` in WESL), a free `u32` (`in.instance.user`), a fixed seed |

**`Finished` without a GPU round trip.** When every emitter on a chain (a sub-emitter's parents included) declares `Emitter::max_lifetime(s)`, the player knows the end: stop time + the longest life (+ two frames of margin). Without it the end is found by **readback** (the instance's live count reads 0 in a frame at or after its last spawn, which costs the latency of the readback, usually 1 to 3 frames). `Emitter::max_lifetime` also sizes the culling bounds (section 16).

### Where the `Vfx` asset of V4 fits

V2 plays an `EmitterSet`; V4's `Vfx` asset (the same system with a duration, named parameters, tracks and LOD, from code or `.vfx.ron`) slots in **without changing the player**. `VfxPlayer::new` takes `impl Into<VfxSource>`, and `VfxSource` is `#[non_exhaustive]` with one variant today (`Emitters(Handle<EmitterSet>)`): V4 adds `Vfx(Handle<Vfx>)` and `From<Handle<Vfx>> for VfxSource`, so `VfxPlayer::new(vfx_handle)` and `commands.play_vfx(vfx_handle, transform)` read the same. Starting a player only needs a set of emitters, which a `Vfx` holds as an `EmitterSet` of its own; the start, the state machine, the `Finished` rules, prewarm, seek and `play_vfx` are shared. What V4 adds on top: tracks (light, camera shake, events), named parameters (`with_param("color", ..)`, mapped onto the four per-instance `params` slots, which are the storage they bind into), LOD, and hot reload.

## 15. `emit` from gameplay

```rust
static IMPACT_SPARKS: EmitterType = EmitterType::new("impact_sparks");

fn bullet_impacts(mut hits: MessageReader<BulletHit>, mut vfx: VfxCommands) {
    for hit in hits.read() {
        // Batched: all impacts of the frame are one small upload and one spawn dispatch per type.
        vfx.emit(&IMPACT_SPARKS, hit.position, hit.normal, 24);
        vfx.emit_user(&IMPACT_DUST, hit.position, hit.normal, 1, hit.surface as u32);
    }
}
```

An emit is a record `(position, normal, count, user)` in the type's per-frame buffer: **no entity is created**. The module sees it in `spawn()` as `in.emit_position`, `in.emit_normal` and `in.emit_user`:

```wesl
let dir = normalize(in.emit_normal + random_in_sphere(in.seed) * 0.9);
p.pos = in.emit_position + in.emit_normal * 0.02;
p.vel = dir * params.speed;
p.custom.x = f32(in.emit_user);        // the surface kind tints the sparks
```

Emits go into the type's `emit_slices` (balanced by what each already took); a spawn that finds no free slot is dropped and counted (`dropped_spawns`, `saturated`), and records past `max_emits_per_frame` (8192 by default) are counted in `emits_dropped`. `emit` returns `false` and logs once for a type that is not defined. Emitted particles are never culled (they have no instance to test).

## 16. Bounds and culling

`Emitter::bounds(Bounds::radius(r))` (declared) or `Bounds::speed(v)` (estimated: `v` times `max_lifetime`) gives an instance's particles a sphere around where the instance has been in the last `max_lifetime` seconds (particles live in world space, so a moving instance leaves them behind it). Every frame the sphere is tested against the frustums of the active cameras that can see the draw (cameras with `RenderLayers` that exclude layer 0 do not count). A **culled** instance is still simulated but **not drawn** (its slots drop out of the compaction); with `Emitter::simulate_when_culled(false)` it is **not simulated** either: its particles freeze and it spawns nothing (the owner's clock keeps running, so a rate resumes where it left off and a burst that fell in the culled time goes out when the instance is seen again). `TypeDiagnostics::culled` counts the culled instances. The bounds are CPU-side (declared or estimated); a GPU-computed AABB with readback, as the proposal sketches, is not part of V2.


## 17. Performance (session V2)

M4 Pro, release, `PRISM_GPU_TIMINGS=1` (`PRISM_GPU_TIMINGS_NODES=1` for each node). **One-shots** are `vfx_impacts`' benchmark (`PRISM_IMPACTS_BENCH=arena|v1`): each one is 48 particles that live 0.7 s, so the number of live one-shots is the rate times the lifetime. `v1` plays each with a `ParticleEffect` (its own buffers and dispatches, the v1 path), `arena` with `play_vfx` (one type, 64-particle slices). The timer of the GPU nodes holds 256 passes, so the v1 GPU figures beyond ~250 dispatches are a lower bound.

| Live one-shots | Path | Dispatches per frame | GPU (median) | Main world CPU (median) |
|---|---|---|---|---|
| 6 | v1 | 246 | 1.6 ms (floor) | 4.4 ms |
| 6 | arena | 10 | 0.08 ms | 1.5 ms |
| 15 | v1 | 615 | 1.7 ms (floor) | 11 ms |
| 15 | arena | 11 | 0.14 ms | 1.2 ms |
| 22 | v1 | 902 | 1.8 ms (floor) | 24 ms |
| 22 | arena | 11 | 0.08 ms | 1.4 ms |
| 46 | v1 | does not run: ~1,900 dispatches a frame exceed Metal's 4096 outstanding command buffers and the device is lost | | |
| 46 | arena | 11 | 0.13 ms | 1.0 ms |
| 322 | arena | 11 | 0.12 ms | 1.9 ms |

The 1M `particles` example does not regress: 3.75 to 3.81 ms per frame (before the final A/B: 4.17 ms with the stats pass of V1, which is why the inversion count moved into the gather kernel), against 3.88 to 3.90 ms in V1, measured alternately on the same machine state.
