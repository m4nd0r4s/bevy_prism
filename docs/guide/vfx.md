# GPU particles: `prism_particles` and `prism_vfx`

Particles are two crates. **`prism_particles`** is the simulation primitive: the particle buffers, the generated simulation kernel (spawn, update, events), scene collision, compaction, sorting, instanced drawing, the WESL block library and a ready-made material. **`prism_vfx`** is the effect layer on top of it: the `ParticleEffect` component (spawn rate, bursts, sub-emitters, drawing, sorting, collision response, counters), and it re-exports the whole primitive, so `use bevy_prism::prelude::*` is all you need. You write a **particle module** in WESL with `spawn()` and `update()`, optionally a **particle layout** for the attributes, and spawn a `ParticleEffect`. The examples are [`vfx.rs`](../../crates/bevy_prism/examples/vfx.rs) (fireworks with a sub-emitter, bouncing sparks and a smoke plume) and [`particles.rs`](../../crates/bevy_prism/examples/particles.rs) (1M particles).

![vfx](../img/v0.6.0/vfx.png)

> Baseline: Bevy **0.20.1** and Prism 0.6.0 (unreleased; VFX session V1, "Core DX"). The `vfx` feature of `bevy_prism` is on by default, and `PrismPlugins` already includes `PrismVfxPlugin` (which adds `PrismParticlesPlugin`). The design, the roadmap of the next sessions and the deviations of this one are in [`docs/vfx-particles-proposal.md`](../vfx-particles-proposal.md). Both crates only use Prism's public API (compute, `prism_std`, instances, surface materials): they are also a large example of how to put together the pieces of [advanced compute](advanced-compute.md). Not sure which derive you need? See [choosing a contract](contracts.md).

## 1. A module and an effect

```rust
use bevy_prism::particles::Curve;   // not in the prelude: bevy::prelude has its own `Curve`

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks {
    #[param] speed: f32,
    #[param] gravity: f32,
    #[curve] size_over_life: Curve<f32>,       // baked to a table, sampled in WESL (section 3)
}

app.add_vfx_module::<Sparks>();
commands.spawn((
    ParticleEffect::new(effects.add(Sparks { speed: 9.0, gravity: 9.8, size_over_life: Curve::linear(1.0, 0.2) }))
        .spawn_rate(6_000.0)                       // or .burst(500), or .on_death_of(parent, n)
        .render(ParticleRender::billboard(spark_material))
        .sort(ParticleSort::BackToFront)           // ParticleSort::None for additive
        .collision(ParticleCollision { bounce: 0.45, friction: 0.2, floor: Some(0.0), ..default() }),
    Transform::from_xyz(-6.0, 1.2, 1.5),
));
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
| `capacity = N` | maximum particles (buffers are created with this size) |
| `collide = Depth` | collision with the camera's prepass depth and normals (needs a layout with a velocity: a compile error otherwise) |
| `layout = MyLayout` | the particle's attributes (section 2); default `StdParticle` |
| `integrate = false` | no `pos += vel * dt` after `update()` |
| `name = ".."` | the `prism_generated::<name>` module (default: the type's snake_case) |

`SpawnInput` carries `particle` (the default), `index`, `seed`, `time`, `dt`, `origin` and `world_from_local` (the emitter's `GlobalTransform`) and, in a sub-emitter, `from_event` and `parent` (the parent particle at the moment of death, as the standard particle: `pos`, `vel`, `age`, `life`, `color`, `size`, `rotation`, `custom`). `UpdateInput` carries `index`, `seed`, `time`, `dt` and `origin`.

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

The "over life" behaviour of almost every effect is a curve. A `#[curve]` field (`Curve<f32>`) or `#[gradient]` field (`Gradient`) of a module is **baked into a fixed table of 64 samples** in the module's parameters uniform, and the derive generates one WESL function per field in `prism_generated::<module>`:

```rust
Curve::keys([(0.0, 0.2), (0.3, 1.0), (1.0, 0.0)])              // linear between keys; .smooth() eases at the keys
Curve::linear(1.0, 0.0)   Curve::constant(0.5)
Gradient::keys([(0.0, LinearRgba::new(1.0, 0.9, 0.5, 1.0)), (1.0, LinearRgba::new(0.2, 0.05, 0.02, 0.0))])
```

```wesl
import prism_generated::embers::{size_over_life, color_over_life};   // fn(t: f32) -> f32 / vec4<f32>
q.size = size_over_life(life01(q));
q.color = color_over_life(life01(q));
```

| Field | In the uniform | Size |
|---|---|---|
| `#[curve] c: Curve<f32>` | `array<vec4<f32>, 16>`: four samples per `vec4`, sample `i` at `[i / 4][i % 4]` | 256 B |
| `#[gradient] g: Gradient` | `array<vec4<f32>, 64>`: one RGBA sample per `vec4` | 1 KiB |

The sample `i` is at `t = i / 63`; the function clamps `t` to `[0, 1]` and interpolates linearly between the two nearest samples (`bevy_prism::particles::over_life::lut_coord`). Changing a curve (edit the asset) is a uniform write, never a pipeline rebuild. Why a uniform: the simulation kernel already uses the 8 storage buffers the WebGPU default allows, and a uniform array needs no binding. The count is fixed in V1 (`#[curve(samples = N)]` is rejected). `Curve` and `Gradient` are **not in the prelude** (`bevy::prelude` has its own `Curve` trait and two glob imports of one name are ambiguous): import them with `use bevy_prism::particles::{Curve, Gradient};`. A field named like one of the simulation's bindings (`params`, `particles`, `looks`, ...) is an error.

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

## 5. Spawning: rate, burst and sub-emitters

- `.spawn_rate(r)`: `r` per second (accumulated across frames); `.burst(n)`: `n` at once. Spawns take slots from a dead-particle list kept on the GPU.
- **Sub-emitters:** `.on_death_of(parent, n)` spawns `n` particles wherever each particle of the `parent` effect dies, **in the same frame**. In `vfx`, each rocket that dies turns into 160 sparks with its color:

```rust
let rockets = commands.spawn(ParticleEffect::new(rocket).spawn_rate(2.5).render(..)).id();
commands.spawn(ParticleEffect::new(burst).on_death_of(rockets, 160).render(..).collision(floor));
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

## 6. Scene collision

With `collide = Depth`, a per-camera kernel (`#[view]` with the prepass depth and normal, the same technique as in [advanced compute](advanced-compute.md) §5, with the math from `bevy_prism::scene::math`) makes particles bounce off what the camera sees. The camera needs `DepthPrepass`, `NormalPrepass` and `Msaa::Off`. The response belongs to the effect, `ParticleCollision`:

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
ParticleEffect::new(module).render(ParticleRender::billboard(smoke)).sort(ParticleSort::BackToFront)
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
// one material asset per effect:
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

`.with_stats()` reads back from the GPU, per effect, a `ParticleEffectStats { frame, alive, inversions, tunnel, born, deaths }` (all from the same frame): alive particles, inversions in draw order, particles below the visible floor, and accumulated spawns and deaths (`deaths` only on an effect with children). The effect's `VfxRuntime` says how many spawns the CPU requested up to a given frame (`spawned_until(frame)`). The `vfx` script uses them to run the checks from §5.3 of the Phase 5 design in a windowed scene: spawned = requested by rate emitters (0 error), live rockets = spawned − dead, 0 inversions, 0 particles tunneling through the floor, and burst spawns = 160 × rocket deaths (and the smoke plume fills up).

### The pool without `prism_vfx`

`ParticleEffect` is one owner of a pool. The primitive is public: `create_pool::<M>(..)` builds the buffers, the per-camera job and the draw entity, and a system calls `queue_step::<M>(..)` once a frame with a `StepSpec` (spawn count, `dt`, time, seed, the emitter's transform). `crates/prism_particles/tests/pool.rs` is a complete example in 60 lines (particles under gravity, no `prism_vfx`). The next sessions put an arena and batching behind this API.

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
| `ParticleEffect` | unchanged in this release (it becomes a thin wrapper of the effect system in a later session) |
| `Particle` has no `rotation` | `Particle.rotation` is new (it fits in the old padding, so the 80-byte layout is unchanged) |

New: `ParticleModule` also accepts `#[curve]` and `#[gradient]` fields and `layout = ..`; `ParticleLayout`; the block library; `StdParticleMaterial`; `bevy_prism::noise::{perlin4, simplex4}`. Crate layout: `bevy_prism::particles` is `prism_particles` (the primitive) and `bevy_prism::vfx` is `prism_vfx` (which re-exports it).

## 10. Per frame

1. `FrameStart`: counters, spawns (rate and burst), `update()` (which rebuilds the dead list and records death events), sub-emitter spawns.
2. Per camera (`AfterPrepass`), with collision or sorting: collision and depth key.
3. `Compact` of the live particles → `RadixSort` (if sorted) → `ArgsFromCount` → instance assembly (`vec4` header of the cold buffer, read with the layout's stride) → indirect draw (`GpuInstances::indirect_at` + `InstancedMaterial`).

Cost, in `particles` (1M, sorted, with collision; M4 Pro): 3.68 ms of GPU per frame in v0.5.0, versus 3.62–3.66 ms for the hand-written v0.4.0 version (the V1 measurement is in the "Deviations (V1)" section of the proposal). A particle lives in two buffers (the 32 B core that collision and sorting read, and the cold attributes, written only when they change).

## 11. Limits (V1)

- One pool per `ParticleEffect`: buffers and dispatches are per effect (an arena with batching across instances is the next session).
- Sorting and collision assume **one** camera; multiple viewpoints are prism-0cz.47. Only billboards: stretched, oriented, mesh and ribbon renderers, and lit particles, come with the renderers session.
- `#[particle(hot)]`, the roles `axis`, `mesh_index`, `frame`, `ribbon_id`, `ribbon_order`, `#[texture]` fields on a module and `#[curve(samples = N)]` are not available yet.
- No distance LOD, no particle-particle physics (neighbours are planned).
- The simulation uses 8 storage buffers (the WebGPU default limit).

## 12. Running

```sh
cargo run --release -p bevy_prism --example vfx
cargo run --release -p bevy_prism --example particles
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx        # PASS/FAIL
PRISM_GPU_TIMINGS=1 PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example particles
cargo test -p prism_particles -p prism_vfx                         # blocks vs CPU, layouts, the pool, StdParticleMaterial
```
