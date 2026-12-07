# GPU particles: `prism_particles` and `prism_vfx`

Particles are two crates. **`prism_particles`** is the simulation primitive: the particle buffers, the generated simulation kernel (spawn, update, events), scene collision, compaction, sorting, instanced drawing, the WESL block library, a ready-made material, and the **arena** that batches every instance of an emitter type into one set of dispatches. **`prism_vfx`** is the lifecycle layer on top of it: `VfxPlayer` (play once, loop, attach, stop, prewarm, seek), `EmitterSet`, `VfxCommands` (`emit` and `play_vfx` from gameplay) and the deprecated `ParticleEffect` wrapper; it re-exports the whole primitive, so `use bevy_prism::prelude::*` is all you need. You write a **particle module** in WESL with `spawn()` and `update()`, optionally a **particle layout** for the attributes, describe an **`Emitter`** (the module plus how it spawns, how big its arena is and how it is drawn), and play it. The examples are [`vfx_impacts.rs`](../../crates/bevy_prism/examples/vfx_impacts.rs) (hundreds of impacts per second, one-shots, an attached effect, budgets, culling), [`vfx.rs`](../../crates/bevy_prism/examples/vfx.rs) (fireworks with a sub-emitter, bouncing sparks and a smoke plume) and [`particles.rs`](../../crates/bevy_prism/examples/particles.rs) (1M particles) [`vfx_trails.rs`](../../crates/bevy_prism/examples/vfx_trails.rs) (ribbons, stretched sparks, mesh debris, lit smoke and a second camera) and [`vfx_explosion.rs`](../../crates/bevy_prism/examples/vfx_explosion.rs) (an explosion authored as a `.vfx.ron`: emitters, tracks, parameters, quality, hot reload), [`vfx_weather.rs`](../../crates/bevy_prism/examples/vfx_weather.rs) (rain on analytic colliders, splashes, wind, typed events) [`swarm.rs`](../../crates/bevy_prism/examples/swarm.rs) (4096 agents with the neighbours grid, as an entity component) and [`spell_arena.rs`](../../crates/bevy_prism/examples/spell_arena.rs) (every spell a `.vfx.ron` with `inherits`, hot reload, colliders on layers, a typed GPU event that detects a hit, sub-emitters, light, shake and decal tracks; the shield is a graph material driven from the events), with [`neon_2d.rs`](../../crates/bevy_prism/examples/neon_2d.rs) showing the particles under an orthographic camera over a 2D scene ([2D guide](2d.md) §7).

Above the emitters sits the **`Vfx` asset** (section 21): a whole effect (emitters, a light, a shake, a decal, a post pulse, events, named parameters, a distance LOD) built in code or written as `.vfx.ron`, played by `VfxPlayer` from a `Handle<Vfx>`.

![vfx_impacts](../img/v0.6.0/vfx_impacts.png)

![vfx](../img/v0.6.0/vfx.png)

![vfx_trails](../img/v0.6.0/vfx_trails.png)

![vfx_weather](../img/v0.6.0/vfx_weather.png)

![swarm](../img/v0.6.0/swarm.png)

![vfx_explosion](../img/v0.6.0/vfx_explosion.png)

> Baseline: Bevy **0.20.1** and Prism 0.6.0 (unreleased; VFX sessions V1, "Core DX", V2, "Instances", V3, "Renderers", and V4, "Systems"). The `vfx` feature of `bevy_prism` is on by default, and `PrismPlugins` already includes `PrismVfxPlugin` (which adds `PrismParticlesPlugin`). The design, the roadmap of the next sessions and the deviations of each session are in [`docs/vfx-particles-proposal.md`](../vfx-particles-proposal.md). Both crates only use Prism's public API (compute, `prism_std`, instances, surface materials): they are also a large example of how to put together the pieces of [advanced compute](advanced-compute.md). Not sure which derive you need? See [choosing a contract](contracts.md).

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
- **The renderer roles** `axis` (`Vec3`), `mesh_index` (`u32`), `frame` (`f32`), `ribbon_id` and `ribbon_order` (`u32`) are cold fields the renderers read (section 18): `#[particle(axis)] axis: Vec3`. A renderer whose role the layout lacks is an error when the type is defined, with the field to add.
- **Roles** are checked at compile time: a missing `position`/`age`/`lifetime`, a role used twice, a field of the wrong type, `collide = Depth` on a layout without a `velocity` are all errors on the field or the struct. A layout without `velocity` simply does not integrate.
- **Names.** The layout is `prism_generated::<name>` (snake_case of the struct, or `#[layout(name = "..")]`); its cold struct is `prism_generated::<name>_cold`. A module and its layout cannot have the same name (a panic at registration says so).
- **What a sub-emitter child sees** of a parent with another layout is the standard particle (custom attributes are not forwarded; typed events come with the world session).
- WESL has no generics, so `SpawnInput.particle` and `life01(p)` live in the layout's module; the blocks of section 4 take plain vectors and scalars.

## 3. Curves and gradients

The "over life" behaviour of almost every effect is a curve. A `#[curve]` field (`ParticleCurve<f32>`, `<Vec2>` or `<Vec3>`) or `#[gradient]` field (`ParticleGradient`) of a module is **baked into a table** (64 samples, or `#[curve(samples = N)]`) in the module's parameters uniform, and the derive generates one WESL function per field in `prism_generated::<module>`:

```rust
ParticleCurve::keys([(0.0, 0.2), (0.3, 1.0), (1.0, 0.0)])              // linear between keys; .smooth() eases at the keys
    .with_segment(1, Interpolation::Step)                               // one segment holds its value (Linear, Smooth, Step, Hermite)
    .with_tangents(0, 0.0, 2.0)                                         // a key's own in/out slopes, used by Hermite segments
ParticleCurve::linear(1.0, 0.0)   ParticleCurve::constant(0.5)
ParticleGradient::keys([(0.0, LinearRgba::new(1.0, 0.9, 0.5, 1.0)), (1.0, LinearRgba::new(0.2, 0.05, 0.02, 0.0))])
```

```wesl
import prism_generated::embers::{size_over_life, color_over_life};   // fn(t: f32) -> f32 / vec4<f32> (vec2 / vec3 for a ParticleCurve<Vec2> / <Vec3>)
q.size = size_over_life(life01(q));
q.color = color_over_life(life01(q));
```

| Field | In the uniform | Size |
|---|---|---|
| `#[curve] c: ParticleCurve<f32>` | `array<vec4<f32>, 16>`: four samples per `vec4`, sample `i` at `[i / 4][i % 4]` | 256 B |
| `#[curve] c: ParticleCurve<Vec2>` | `array<vec4<f32>, 32>`: two samples per `vec4` (`.xy`, then `.zw`) | 512 B |
| `#[curve] c: ParticleCurve<Vec3>` | `array<vec4<f32>, 64>`: one sample per `vec4` (`.xyz`) | 1 KiB |
| `#[gradient] g: ParticleGradient` | `array<vec4<f32>, 64>`: one RGBA sample per `vec4` | 1 KiB |

(The sizes are for 64 samples.) **`#[curve(samples = N)]`** and **`#[gradient(samples = N)]`** change the count of one field (a multiple of 4 from 4 to 1024): the array in the uniform and the generated function follow it (`lut_coord_n(t, N)`), so a sharp curve (a flash, a pulse) can have 256 samples where a slow fade needs 16. All the tables of a module share the params uniform, so together with the `#[param]`s they stay under 64 KiB (a larger module does not compile). On the CPU, `ParticleCurve::bake_into(&mut [Vec4])` and `ParticleCurve::sample_table(&table, t)` (and the gradient's) are the reference for any size.

**Segments and tangents.** A curve has one `Interpolation` for its segments (`Linear` by default, `.smooth()`, `.with_interpolation(..)`) and each segment (key `i` to key `i + 1`) can use its own (`with_segment`, `set_segment`): `Linear`, `Smooth`, `Step` (holds the first key's value until the next key) or `Hermite`, a cubic spline whose end keys have an in and an out slope (`with_tangents`; a key without them uses the slope between its neighbours, which makes a smooth curve through the keys that can overshoot between them). The tables above are baked from `sample`, so the shaders are the same: a `Step` is a ramp over one sample. `insert_on_curve(t)` adds a key without changing the shape (for a `Hermite` segment it pins the tangents that reproduce the spline). The inspector's curve editor edits all of it (inspector guide), and `.vfx.ron` writes a key as `(t, v)`, `(t, v, Segment)` or `(t, v, Segment, (in, out))`.

The sample `i` is at `t = i / (N - 1)` (`N = 64` by default); the function clamps `t` to `[0, 1]` and interpolates linearly between the two nearest samples (`bevy_prism::particles::over_life::lut_coord_n`; `lut_coord` is the 64-sample case). Changing a curve (edit the asset) is a uniform write, never a pipeline rebuild. Why a uniform: the simulation kernel already uses the 8 storage buffers the WebGPU default allows, and a uniform array needs no binding. `ParticleCurve` and `ParticleGradient` are in the prelude (the V1 names `Curve` and `Gradient` clashed with `bevy::prelude`'s own `Curve` trait, so they were not; they remain for one release as deprecated type aliases). A field named like one of the simulation's bindings (`params`, `particles`, `looks`, ...) is an error.

## 4. The block library

The blocks are also **nodes** of the shader graph: a `kind: Particle` graph writes `spawn()` and `update()` of a module from them, with `Curve` and `Gradient` nodes for the tables of section 3 (see [the graph guide](shader-graph.md) §11 and the `graph_particles` example).

`bevy_prism::particles::*` is a WESL library of small, pure functions (plain functions, not a framework: they compose with normal code). Each is checked on the GPU against a CPU reference (`crates/prism_particles/tests/blocks.rs`; hashes bit-identical, the rest within 1e-4).

| Module | Blocks |
|---|---|
| `shape` | `ShapeSample { position, direction }` in local space (+Y up): `point`, `sphere(seed, radius, thickness)`, `hemisphere`, `cone(seed, angle_deg, radius)`, `box_volume`, `box_surface` (area-weighted), `circle`, `disc`, `torus`, `line`. Transform both with `in.world_from_local` |
| `forces` | `gravity`, `drag` (exponential, step-size independent), `linear_drag`; accelerations `vortex`, `attractor`, `turbulence`, `curl_noise(pos, time)` (divergence-free; uses `bevy_prism::noise::perlin4`) |
| `over_life` | `fade_in_out`, `scale_in_out`, `flipbook_frame`, `flipbook_frame_over_life`; `lut_coord`, `curve_sample`, `gradient_sample` (the tables of section 3) |
| `orient` | `spin`, `face_velocity` (billboard angle), `align_to_axis`, `face_velocity_quat` |
| `random` | `random`, `random_range`, `random2/3/4`, `random_direction`, `random_in_sphere`, `random_in_disc`, `hash_seed` (all deterministic from the seed) |
| `math` | `remap`, `remap_clamped`, `smooth_damp` (frame-rate independent), `hsv_to_rgb`, `rotate_around_axis` |

`shape` also has `triangle_point` and `triangle_normal`, the pure parts of the **mesh surface** sampler (below). Not in this release (filed as follow-ups): `skinned_mesh_surface`, `wind` (it reads the world force fields of the world session). Example, a grinder whose emitter's rotation aims a cone:

```wesl
let s = cone(in.seed, 26.0, 0.02);
p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
p.vel = (in.world_from_local * vec4<f32>(s.direction, 0.0)).xyz * params.speed;
```

### Emitting from a mesh's surface: `#[mesh_sampler]`

```rust
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/shards.wesl", capacity = 4096)]
struct Shards { #[param] speed: f32, #[mesh_sampler] surface: Handle<Mesh> }
```

```wesl
import prism_generated::shards::{params, surface};   // also `mesh_surface`, the same function
fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let s = surface(in.seed);                        // ShapeSample in the mesh's local space
    p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
    p.vel = (in.world_from_local * vec4<f32>(s.direction, 0.0)).xyz * params.speed;
    return p;
}
```

The type uploads the mesh as a triangle table with cumulative areas (once the mesh is loaded, and again when it changes) and the field generates `surface(seed)`: a triangle is picked with probability proportional to its area, then a point uniformly inside it; the direction is the face normal. A box of 1 x 1 x 4 puts 1/9 of the points on its two caps, as their area says (`tests/mesh_surface.rs`). The mesh needs `RenderAssetUsages::MAIN_WORLD` (Bevy's primitives and glTF meshes have it), a triangle list and `Float32x3` positions. A module can have **several** `#[mesh_sampler]` fields (a function each: shards of two kinds, a body and a weapon); their tables share the kernel's one storage buffer behind a header, and `mesh_surface(seed)` is the first. A mesh that has not loaded yet (a glTF's, which arrives frames after the type starts) gives the **origin** until it does, and the table is rebuilt when it arrives (`two_samplers_share_a_table_and_a_late_mesh_arrives`). A skinned mesh's pose is not sampled (it samples the bind pose).

### Reading a texture: `#[texture]`

A `#[texture]` field (`Handle<Image>`) binds a texture to the simulation, for noise, flow maps and lookup tables. It is declared in `prism_generated::<module>` as `texture_2d<f32>` (`dim = "3d"` for `texture_3d<f32>`), with a filtering sampler `<field>_sampler` for `#[texture(sampler)]`, and is readable from `spawn()`, `update()` and the world pass's hooks (compute shaders have no derivatives: `textureLoad` or `textureSampleLevel`):

```rust
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/curl.wesl", capacity = 20_000)]
struct Curl {
    #[param] strength: f32,
    #[texture(sampler)] flow: Handle<Image>,
}
```

```wesl
import prism_generated::curl::{params, flow, flow_sampler};
let f = textureSampleLevel(flow, flow_sampler, q.pos.xz * 0.1, 0.0).xy;
```

A module has at most four (WebGPU allows 16 sampled textures and 16 samplers per stage, and the world pass binds the same ones); the type's dispatches wait until the image is loaded. The field is in the schema, so a `.vfx.ron` names it by path and an asset edit reloads it.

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

Screen-space collision only sees what the camera sees: a particle behind an object does not collide with what is hidden. For colliders that work off screen, see [section 22](#22-the-world-colliders-force-fields-hooks-events-neighbours): `ParticleCollider` entities, with the same response plus `kill`, `stick`, `event_speed` and `radius`. A depth collision faster than `event_speed` is also a collision event: `Spawn::on_collision_of` children spawn where it hit (in the frame after, because the per-camera kernel runs after the frame's spawns).

## 7. Drawing

`ParticleRender::billboard(material)` draws each live particle as a camera-facing quad (forward, transparent, sorted on the GPU with `ParticleSort::BackToFront`); `stretched`, `oriented`, `mesh` and `ribbon` are the other renderers (section 18). Particle renderers are **not** a new contract (decision D8): the material is an ordinary `SurfaceMaterial` whose `vertex()` places the quad.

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

The texture multiplies the particle's color (without one: a soft disc); the flipbook is a `columns × rows` grid read row by row from the top-left, at `fps` frames per second of the particle's age (looping) or once over its life; the soft fade makes the quad transparent over `soft_fade` meters where it meets opaque geometry. The material is **unlit** by default and reads the particle's rotation, life and age through the per-particle extras; `with_lighting(ParticleLighting::lit())` turns on the cheap lighting (section 19). The same material serves every renderer (section 18). `PrismParticlesPlugin` registers it when the material plugin is present.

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

The v1 names were kept for one release (0.6, with a deprecation warning that said what to use) and **were removed in 0.7** (prism-3xc.20). A project that still uses one fails to compile or to load the shader; the table says what to write.

| v1 (0.5) | Now (0.6 and later) |
|---|---|
| `#[derive(VfxModule)]` | `#[derive(ParticleModule)]` |
| `#[vfx(shader, capacity, collide, name)]` | `#[particles(..)]` |
| `impl VfxMaterial for M` | `impl ParticleMaterial for M` |
| `VfxSort`, `VfxCollision`, `VfxRender`, `VfxBuffers`, `VfxCollide` | `ParticleSort`, `ParticleCollision`, `ParticleRender`, `ParticleBuffers`, `ParticleCollide` (the old names are still plain aliases, not deprecated: `ParticleEffect` speaks them) |
| `VfxModule` (trait), `VfxInfo` | `ParticleModule`, `ParticleInfo` |
| `prism_particles::Curve`, `Gradient` (V1 names) | `ParticleCurve`, `ParticleGradient` |
| WESL `bevy_prism::vfx::{random, random3, random_direction, random_in_sphere, hash_seed}` | `import bevy_prism::particles::random::{random, random3, ..};` |
| WESL `bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01, ..}` | unchanged (the default layout's module); the new blocks are in `bevy_prism::particles::*` |
| WESL `bevy_prism::vfx::draw::billboard` | `bevy_prism::particles::draw::billboard` and `billboard_rotated` |
| `ParticleEffect` | a **deprecated thin wrapper** since V2: one private emitter type and one instance per entity. It keeps working (and its counters, `ParticleEffectStats` and `VfxRuntime`), but it does not batch: use `Emitter` + `VfxPlayer` (section 13). Not removed with the other v1 names: it still drives many tests and the `vfx` and `particles` examples (prism-3xc.23) |
| `Particle` has no `rotation` | `Particle.rotation` is new (it fits in the old padding, so the 80-byte layout is unchanged) |

New: `ParticleModule` also accepts `#[curve]` and `#[gradient]` fields and `layout = ..`; `ParticleLayout`; the block library; `StdParticleMaterial`; `bevy_prism::noise::{perlin4, simplex4}`. Crate layout: `bevy_prism::particles` is `prism_particles` (the primitive) and `bevy_prism::vfx` is `prism_vfx` (which re-exports it).

## 10. Per frame

Per **emitter type** (not per instance), in this order across all types:

1. `FrameStart`: **begin** (one thread per counter row: zeroes what the frame accumulates), **update** (`update()` on every live particle of every instance; rebuilds each instance's free list; writes death events if the type has children), **spawn** (one dispatch for all the frame's requests: rates, bursts, per-meter and emits), and the **events** of sub-emitters (children spawn where their parents died, in the same frame). Update runs **before** spawn, so spawns use the slots freed this frame.
2. The draw list, one of three chains (V3 fused what V2 did in ten dispatches):
   - **unsorted, no collision**: **one** dispatch, the *build* kernel, which compacts the live slots and writes their draw records in one go (a workgroup scans its flags and reserves its range with one atomic; the order between workgroups is free). A type is then **4 dispatches** a frame (begin, update, spawn, build; 3 without spawns), whatever the number of instances;
   - **sorted by depth, or with collision**: per camera (`AfterPrepass`), the keys (or collision) kernel compacts and keys in one dispatch, then *finish* (pads the keys, writes the indirect arguments and the count), the `RadixSort` if sorted, and the gather. These commands are `per_camera()`: they run again in every camera's execution, so each camera draws its own order (section 20);
   - **ribbons**: collect (keyed by `ribbon_order`), finish, `RadixSort`, rekey (by `ribbon_id`), `RadixSort` (a stable second sort gives `(ribbon, order)`), gather.
   The draw is indirect: `GpuInstances::indirect_at` + `InstancedMaterial` read the count the build or finish kernel wrote.

Cost, in `particles` (1M, sorted, with collision; M4 Pro, release, `PRISM_GPU_TIMINGS=1`, alternating builds on the same machine state): 3.86 to 3.89 ms of GPU per frame in V3, against 3.99 to 4.01 ms for the V2 build. The 300-instance hit-spark benchmark of `vfx_impacts` (`PRISM_IMPACTS_BENCH=arena`) went from 11 dispatches a frame to 4. See the "Deviations (V3)" section of the proposal for the dispatch table. A particle lives in two buffers (the 32 B core that collision and sorting read, and the cold attributes, written only when they change).

## 11. Limits

- Slices: the arena has `budget / stride` slices, at most 4096 (`MAX_ROWS`); `stride` is `capacity` rounded up to a power of two from 16 to 256, or a multiple of 256 above that. The particles of an instance never exceed `capacity`.
- A type has up to four sub-emitter children, and a child instance receives the deaths of exactly one parent instance.
- Per-stage storage buffers (the WebGPU default is 8): simulation 8 (particles, cold, free list, counters, instance table, events, spawn requests, the `#[mesh_sampler]` triangle table), gather 8 (particles, cold, order, count, draw, extras, keys, counters), build 6, keys 5, collision 6, finish 5, ribbon collect 6, rekey 4, begin 3, event args 3, drawn count 2. The simulation and gather kernels are at the limit: a new binding needs a stage of its own (`kernels::tests` checks the table). That is why several `#[mesh_sampler]`s share one table behind a header. V5 stayed inside it: the colliders and force fields are one **uniform** (`world`), the hooks, collision events and typed events are a separate **world pass** kernel (7 storage buffers plus the hit buffer and the event ring: 8), the neighbours grid lives in the free-list buffer after the lists (one `u32` buffer, so no ninth binding) and its build is five kernels of its own, and the depth collision kernel binds the hit buffer and the cold buffer (8).
- Several cameras: sorting, collision and culling of sorted types are per camera; unsorted types cull by the union of the cameras' frustums (section 20). A camera with `NoPrismViewJobs` draws the last list another camera built.
- Ribbons order their points by `ribbon_order` (the instance's spawn count): emitter-ordered trails only, at most the lifetime of one `u32`; no depth sorting between ribbons and other particles, no collision on a ribbon type.
- `mesh_index` reaches the vertex hook, but picking one of several meshes in a single draw is not built: one mesh per renderer.
- `#[particle(hot)]` is not available yet. A module has at most four `#[texture]` fields (section 4); a `bool` `#[param]` is a `u32` in the uniform.
- No particle-particle physics beyond what you write over the neighbours grid (section 22). The update and the draw kernels cover the arena's whole high-water mark of slices each frame (prism-9g0.34 would make them indirect).

## 12. Running

`vfx_explosion` plays an explosion every 2.5 s on its own (cycling the spots and the default, blue and small variants) until you press a key or click; the window title says what the keys do (Space: one under the pointer, Shift+Space: a small one, Q: the next quality level). The other VFX examples start playing by themselves (`vfx_weather`'s `S` only toggles the snow on top of the rain).

```sh
cargo run --release -p bevy_prism --example vfx_trails
cargo run --release -p bevy_prism --example vfx_impacts
cargo run --release -p bevy_prism --example vfx
cargo run --release -p bevy_prism --example particles
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx_impacts   # PASS/FAIL
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx_trails    # ribbons, stretch, light, cameras, dispatches
PRISM_GPU_TIMINGS=1 PRISM_GPU_TIMINGS_NODES=1 PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example particles
PRISM_IMPACTS_BENCH=arena PRISM_GPU_TIMINGS=1 PRISM_EXIT_AFTER=500 cargo run --release -p bevy_prism --example vfx_impacts  # or =v1
cargo test -p prism_particles -p prism_vfx                         # blocks vs CPU, layouts, the arena, players, StdParticleMaterial, renderers by pixels, the mesh sampler
```

**A wrong `import prism_generated::<name>`** in a module's WESL is reported as soon as the file loads (a `ShaderError` and a log line, not the shader watch's wait): the message names the module the file imports and the one it should (`prism_generated::<snake_case struct name>`, or what `#[particles(name = ..)]` says; `<name>_world` for the world pass's `emit_event` and `hits`).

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

### `VfxPlayer` and the `Vfx` asset

`VfxPlayer::new` takes `impl Into<VfxSource>`: a `Handle<EmitterSet>` (the emitters built in code, as above) or a **`Handle<Vfx>`** (section 21: the same emitters plus tracks, named parameters, LOD and quality switches). The start, the state machine, the `Finished` rules, prewarm, seek and `play_vfx` are shared. A root player's own `Transform` is used at once, not last frame's `GlobalTransform`, so the first burst of `play_vfx(handle, Transform::from_xyz(..))` goes out **where it was asked to** (a child's pose comes from the propagation).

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

`Emitter::bounds(Bounds::radius(r))` (declared) or `Bounds::speed(v)` (estimated: `v` times `max_lifetime`) gives an instance's particles a sphere around where the instance has been in the last `max_lifetime` seconds (particles live in world space, so a moving instance leaves them behind it). Every frame the sphere is tested against the frustums of the active cameras that can see the draw (cameras that render none of the layers the type's instances are on do not count, see [Render layers](#render-layers)). A **culled** instance is still simulated but **not drawn** (its slots drop out of the compaction); with `Emitter::simulate_when_culled(false)` it is **not simulated** either: its particles freeze and it spawns nothing (the owner's clock keeps running, so a rate resumes where it left off and a burst that fell in the culled time goes out when the instance is seen again). `TypeDiagnostics::culled` counts the culled instances. 
**Measured bounds: `Bounds::gpu(margin)`.** Declaring a radius is a guess; `Bounds::gpu(0.5)` (`.vfx.ron`: `bounds: Gpu` or `Gpu(0.5)`) measures instead. Each frame two small dispatches reduce every instance's live particles to a world **box and a top speed** (shared-memory reduction per slice, integer atomics over order-preserving floats), which come back in the batched readback about two frames late. The culling sphere is that box plus the instance's current position (where new particles are about to spawn), grown by `margin` and by the top speed times the age of the reading, so a particle that moved since cannot be missed; until a reading arrives the instance is **not culled**. It is never too loose (a 2.5 m radius declared for particles that cover 1 m) or too tight, and a `simulate_when_culled(false)` instance that was culled resumes when its frozen particles come into view, not when a guessed sphere does (`gpu_bounds_are_tighter_than_a_declared_radius`, `tests/bounds.rs`: the box is exact for slices of 64 and 768 slots). Cost: two dispatches a frame and 32 bytes per slice of readback (see section 17).

### Render layers

A `VfxPlayer`, a `ParticleEmitter` and a `ParticleEffect` honour their entity's `RenderLayers` (layer 0 without one): a camera draws the particles of an instance only if it renders one of its layers. Put a scene on layer 1 and its sparks follow it; a camera on layer 2 does not see them. This is what split screen, a minimap and an editor's own cameras (pick, overlay) need.

A type is one draw, so the instances of **one type** that are on different layers are drawn as the union of their layers: a camera of either layer sees all of them. Give each layer its own effect (or its own `Emitter` type) when the layers must stay apart. The layers are read from the owner's own `RenderLayers`, not inherited from its parent.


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

**Polish pass 1.** Work follows what is alive: the covered slices shrink with the top slices, the sort, the finish and the rekey are sized from the GPU's live count, and the view jobs cover the slices in use; the 1M `particles` example went from 3.81 to 3.83 ms (p50, release, 8f6ac9c) to 3.70 to 3.72 ms. `Bounds::gpu` costs two dispatches (+0.24 ms on the 1M fountain, one huge slice, the worst case); `ordered_neighbors` one more dispatch; every type's counters and event ring come back through one staging buffer.

The V3 numbers (session "Renderers"): the 300-instance benchmark records **4 dispatches** a frame at 230 live one-shots (it was 11; an unsorted type is begin, update, spawn and the fused build), and the 1M `particles` example runs at 3.86 to 3.89 ms against 3.99 to 4.01 ms for the V2 build, alternating on the same machine state. The dispatches per frame by chain are in the "Deviations (V3)" section of the proposal.

## 18. Renderers

`Emitter::render` takes one of five [`ParticleRender`](../../crates/prism_particles/src/render.rs) constructors. Each is a **particle vertex hook** of a `SurfaceMaterial` (no new derive, decision D8): the renderer says which mesh the pool instances, what it writes per particle and how `StdParticleMaterial` specializes; the material's `vertex()` calls the matching hook of `bevy_prism::particles::draw`.

| Renderer | One instance per | Mesh | Needs | Hook |
|---|---|---|---|---|
| `billboard(mat)` | particle | the 1x1 quad | | `billboard(in, inst)`, `billboard_rotated(in, inst, rotation)` |
| `stretched(mat, Stretch { velocity_scale, min_length, max_length })` | particle | the quad | a layout `velocity` | `stretched(in, inst, velocity, scale, min, max)`: the quad lies in the view plane and its +Y follows the velocity as seen from the camera; the length is `speed * scale` clamped, the width the particle's `size` |
| `oriented(mat)` | particle | the quad | | `oriented(in, inst, axis, rotation)`: the plane whose normal is the `axis` role (`+Y` without one), turned by `rotation` inside it |
| `mesh(mesh, mat)` | particle | your mesh | | `mesh(in, inst, axis, rotation)`: `size` scales it, its +Y is turned to `axis` and spun by `rotation` |
| `ribbon(mat)` | particle after the first of its ribbon: the segment from the previous point | the quad | the roles `ribbon_id` and `ribbon_order` | `ribbon(in, p0, p1, w0, w1, a, b, u0, u1)`: a view-facing strip, the neighbours' directions `a` and `b` make the joins crack-free |

A missing role is an error when the type is defined, with the field to add (`DefineError::MissingRole`: "the `ribbon` renderer needs a `#[particle(ribbon_id)]` field in the layout `Wisp`: add `#[particle(ribbon_id)] trail: u32`").

### The roles

`axis` (`Vec3`), `mesh_index` (`u32`), `frame` (`f32`), `ribbon_id` (`u32`) and `ribbon_order` (`u32`) are cold fields like any custom attribute (`spawn()` and `update()` write them); the draw reads them at the offsets the derive computed. The simulation fills the ribbon roles after `spawn()`: an unset `ribbon_id` (the default, `0xffffffff`) becomes the instance's row, so **each instance is one ribbon** (two comets of one type are two ribbons); `ribbon_order` is the number of particles the instance has spawned before this one. Set `ribbon_id` yourself in `spawn()` to put several ribbons in one instance.

### Ribbons

```rust
#[derive(ParticleLayout, Clone, Copy)]
struct WispPoint {
    #[particle(position)] pos: Vec3,   #[particle(velocity)] vel: Vec3,
    #[particle(age)] age: f32,         #[particle(lifetime)] life: f32,
    #[particle(size)] size: f32,       #[particle(color)] color: Vec4,
    #[particle(ribbon_id)] trail: u32, #[particle(ribbon_order)] seq: u32,
}
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = WispPoint, shader = "vfx/trail_wisp.wesl", capacity = 768)]
struct Wisp { #[param] width: f32, #[curve] size_over_life: ParticleCurve<f32>, #[gradient] fade: ParticleGradient }

Emitter::new(wisps.add(wisp))
    .spawn(Spawn::per_meter(28.0))                      // points along the path, not along time
    .render(ParticleRender::ribbon(std_materials.add(
        StdParticleMaterial::default().with_blend(Blend::Additive))));
```

The joins are **mitered**: the strip's cross-section at a shared point is the bisector of the two segments, widened by 1/cos(half the turn) up to a limit of 2, so a strip keeps its width through a sharp turn instead of pinching to a hairline there (`a_sharp_turn_does_not_pinch_the_ribbon` measures 22 px at the join where it measured 13 px before). `ParticleRender::ribbon_flat(material)` (`.vfx.ron`: `Ribbon(flat: true, ..)`) lays the strips in the plane of each point's `axis` instead of facing the camera: a sword swipe, a skid mark, a trail on the ground keep their orientation as the camera moves, and seen edge-on they are lines (`a_flat_ribbon_keeps_its_plane`). A custom material calls `draw::ribbon_flat(in, p0, p1, w0, w1, a, b, u0, u1, axis0, axis1)` instead of `draw::ribbon(..)`. Not built (prism-9g0.51): UVs by distance along the ribbon (they follow the point's life), and depth order against other particle types.

In `spawn()` lay each point on the path the instance took this frame: `p.pos = mix(in.instance.prev_world_from_local[3].xyz, in.origin, in.spawn_t)` (`in.spawn_t` runs over the request's points), so the strip is continuous whatever the speed. The **width curve** is the point's `size`: set it in `update()` from a `#[curve]` over `life01`, as for any particle. The **UVs run along the length**: `uv.x` is the point's `life01` (0 at the newest point, 1 at the end of its life; `StdParticleMaterial::with_ribbon(width_scale, uv_scale)` repeats a texture), `uv.y` across. Version 1 supports emitter-ordered trails: the points of a ribbon are sorted by `(ribbon_id, ribbon_order)` with two stable radix sorts, so a ribbon type is ordered by that and not by depth, and cannot use `collide = Depth`. The first point of a ribbon draws nothing by itself.

### Several meshes in one draw

`ParticleRender::meshes([a, b, c], material)` (`.vfx.ron`: `Mesh(meshes: [..], material: ..)`) merges the meshes into one with each vertex's piece index in its color's red channel, and every particle draws the piece its layout's `#[particle(mesh_index)]` names (`p.mesh_index = u32(random(in.seed) * 3.0)` in `spawn()`; an index past the last draws nothing). `StdParticleMaterial` does the selection by itself; a custom material's vertex hook calls `draw::mesh_group(in, inst, axis, rotation, group)` with the `group` of the attributes instead of `draw::mesh(..)`. One draw, one list, no extra dispatches; the price is that **every particle runs the vertex shader of every piece** (the unpicked ones collapse to the particle's center), so it suits a few light meshes, and one type per mesh is the better split for a heavy one. The merged mesh is built when the sources are loaded (a glTF's can arrive late) and again when one changes; normals, UVs and tangents are kept when every piece has them, and the vertex color is replaced (`one_draw_can_hold_several_meshes`).

### Flipbooks and `frame`

A layout with a `#[particle(frame)] frame: f32` field drives `StdParticleMaterial`'s flipbook per particle: the particle shows frame `frame` (the integer part picks it, the fraction cross-fades with `blend_frames`) instead of one derived from its age. Without the role the flipbook plays over the age or the life as before.

### Your own material as a particle material

Any `SurfaceMaterial` can draw particles. Implement `ParticleMaterial`, bind the pool's buffers with `#[storage(read)]` fields, and call the hook from `vertex()`:

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/vfx_streak.wesl", model = Unlit, blend = Additive,
           prepass = false, shadows = false, depth_write = false, cull = None)]
struct Streak {
    #[param] intensity: f32,
    #[param] stretch: Vec4,                                   // (velocity_scale, min_length, max_length, 0)
    #[storage(read)] instances: GpuBuffer<InstanceTransform>, // position + size, color
    #[storage(read)] extras: GpuBuffer<Vec4>,                 // three vec4 per particle
}
impl ParticleMaterial for Streak {
    const ATTRS: bool = true;          // the renderers other than the billboard need the attributes
    fn set_instances(&mut self, b: GpuBuffer<InstanceTransform>) { self.instances = b; }
    fn set_extras(&mut self, b: GpuBuffer<Vec4>) { self.extras = b; }
}
```

```wesl
import bevy_prism::particles::draw::{particle_attrs, stretched};
import prism_generated::streak as m;

fn vertex(in: VertexInput) -> VertexOut {
    let i = in.instance_index;
    let a = particle_attrs(m::extras[i * 3u + 1u], m::extras[i * 3u + 2u]);   // velocity, frame, axis, group
    return stretched(in, m::instances[i], a.velocity, m::params.stretch.x, m::params.stretch.y, m::params.stretch.z);
}
fn surface(in: SurfaceInput) -> Surface {
    let color = m::instances[in.instance_index].color;     // the particle's color
    ...
}
```

What the pool writes for instance `i` (in draw order): `instances[i] = (position.xyz, size), (color)`; `extras[stride * i + 0] = (rotation, life01, age, slot id as bits)`; with `ATTRS`, `extras[3 * i + 1] = (velocity.xyz, frame)` and `extras[3 * i + 2] = (axis.xyz, group as bits)`, where `group` is `mesh_index` for the mesh renderer and `ribbon_id` for ribbons (`particle_extras`/`particle_attrs` unpack them). `ParticleMaterial::EXTRAS` alone gives the first `vec4` per particle (stride 1); nothing is written for a material that asks for neither. Pass per-vertex data to `surface()` with a `Varyings` struct (a ribbon's color changes along the strip: `StdParticleMaterial` does it). A ribbon material reads the neighbours: instance `i` is the segment from point `i - 1` to point `i`, valid when both have the same group (the gather kernel marks the end of the list with an empty group). `ParticleMaterial::set_render(&RenderInfo)` tells a material how it is drawn (the shape, the stretch settings, whether the layout has a `frame` role), which is how `StdParticleMaterial` picks its variant. The `vfx_trails` example is the full thing (a custom streak material, ribbons, mesh debris).

## 19. Lit particles

`StdParticleMaterial` is unlit by default: fire, sparks and glows are their own light. `with_lighting(ParticleLighting::Lit { ambient, light, wrap, normal })` adds the **cheap lighting**, which costs a couple of ALU operations per fragment and no light loop:

```text
color * (ambient + light_color * light * wrapped(N . L))
```

`ambient` is the **emitter's own** ambient (set per material, so per emitter type), the term is summed over the view's **directional lights, up to four**: `L` and `light_color` are each light's direction and its tint, the brightest light at unit brightness and the others in proportion (the illuminance is left out so the result does not depend on exposure; `light` scales it; with one light it is what it always was; `lit_particles_sum_the_directional_lights`), and `wrap` softens the terminator (`0` Lambert, `1` the whole sphere: smoke). `N` is the quad's own normal (`ParticleNormal::Quad`; toward the camera for a billboard, so one shade per particle) or a sphere's (`ParticleNormal::Spherical`: the quad's UV as a point on a hemisphere, so a puff is lit like a ball); a mesh particle uses its mesh's normal. Without a directional light only the ambient remains. There are no point lights and no shadows in this term (a `light@1` material of your own has them; a `Full` variant of `StdParticleMaterial` is prism-9g0.52). `bevy_prism::scene::{has_main_light, main_light_direction, main_light_color, ambient_light_color}` and `{directional_light_count, directional_light_direction, directional_light_color}` expose the lights to your own materials. The `lit_particles_respond_to_the_light_direction` test and the `vfx_trails` script move the light and check that the shading follows.

**`light@1` is opt-in, per material**, through the material's `model`: a particle `SurfaceMaterial` with `model = Toon` (or `Custom` with a `light()`, `Foliage`, `Cloth`, or the default `Lit`) goes through the full light loop (every light, shadows, clustering, the env map), because the instanced draw path is the ordinary material path ([lighting](lighting.md)). It costs what a lit surface costs per fragment, so use it for the few particles that need it (debris, big smoke) and the cheap mode for the rest. Unlit stays available (`ParticleLighting::Unlit`, the default).

## 20. Several cameras

Particles draw in **every camera**: split screen (viewports), render-to-texture, a monitor in the scene (`vfx_trails` has one). What is per view:

- **Billboard facing, stretch direction and ribbon facing** are computed in the vertex shader from the view being drawn.
- **Sort** (`ParticleSort::BackToFront`): the type's draw chain runs once per camera (`GpuCommands` dispatches flagged `per_camera()`, see `prism_compute`), so each camera draws its own order into the shared draw buffer just before its own main pass. Two overlapping quads show the nearer one on top from both sides (`each_camera_sorts_for_itself`).
- **Collision** against each camera's depth/normal prepass runs per camera too.
- **Culling**: a type that declares `Emitter::bounds` gets, for each instance, a bounding sphere (the instance's path plus the declared reach) in its row of the instance table. The CPU still skips the instances that **no** camera sees (they are not drawn, and not simulated with `simulate_when_culled(false)`); the per-camera kernels of a sorted type (or a type with collision) also skip the instances outside **this** view's frustum (`sphere_in_view`, tested against Bevy's `Frustum`; `culling_is_per_view`). An unsorted type with bounds that **more than one** camera sees is built **once per camera** (a one-thread clear, then the camera's own build job, which skips the instances outside that view: `an_unsorted_type_culls_per_view_too`); with one camera, or no bounds, one build at the start of the frame serves them all, as before. The view jobs (keys, collision, build) cover the slices in use, not the whole buffer.

A camera with `NoPrismViewJobs` runs none of this and draws the last list another camera built. Cameras that do not render the particles' layer still run the chain (a few dispatches): give them `NoPrismViewJobs` if that matters.

## 21. `Vfx`: an effect as data

A **`Vfx`** is a whole effect: emitters, tracks, named parameters, a distance LOD and per-quality switches, on a timeline (a duration and a loop flag). It has **no derive** (decision D8): it names existing modules and materials. Build it in code or write it as a `.vfx.ron`, and play it with `VfxPlayer::new(handle)` or `commands.play_vfx(handle, transform)`. V2's direct `Emitter` use keeps working. The example is [`vfx_explosion.rs`](../../crates/bevy_prism/examples/vfx_explosion.rs) with [`explosion.vfx.ron`](../../crates/bevy_prism/assets/vfx/explosion.vfx.ron).

![vfx_explosion, at the flash](../img/v0.6.0/vfx_explosion_flash.png)

### In code

```rust
let explosion = vfxs.add(
    Vfx::new()
        .duration(2.5)
        .param("color", LinearRgba::rgb(1.0, 0.45, 0.1))      // f32, Vec2..Vec4, LinearRgba or Color
        .param("scale", 1.0f32)
        .emitter(
            "sparks",
            VfxEmitter::new(
                Emitter::new(sparks.add(Sparks { speed: 14.0 })).capacity(2048)
                    .spawn(Spawn::burst_at(0.02, 600)).max_lifetime(1.5),
            )
            .bind("speed", "scale")                             // module field <- parameter (set-level)
            .min_quality(QualityLevel::Low),                    // the default: always on
        )
        .track(LightTrack::new(ParticleCurve::keys([(0.0, 0.0), (0.03, 80_000.0), (0.5, 0.0)])).color_param("color"))
        .track(CameraShakeTrack::new(0.4, 0.35))
        .track(EventTrack::new("ExplosionStarted"))
        .lod(Lod::new(120.0, 40.0, 0.25)),
);
commands.play_vfx(explosion, Transform::from_xyz(0.0, 1.0, 0.0));
```

`Vfx::emitter(name, impl Into<VfxEmitter>)` takes an `Emitter` directly too. `Spawn::on_death_of("name", n)` refers to the emitters of the same `Vfx`. Everything is also readable (`emitters()`, `tracks()`, `params()`, `param_slots()`), and `Assets<Vfx>::get_mut` edits it live (a reload, below).

### In a file: `.vfx.ron`

```ron
// assets/vfx/explosion.vfx.ron
(
    inherits: "vfx/explosion_base.vfx.ron",       // optional: this file overrides it, field by field
    duration: 3.2,                                // seconds; without it, the end of the last spawner or track
    looping: false,

    // Named, typed parameters: Float, Vec2, Vec3, Vec4, Color. In declaration order they are packed
    // into the four per-instance vec4s: `color` is `in.instance.params[0]`, `scale` is `[1].x`.
    params: {
        "color":     Color(Rgba(1.0, 0.42, 0.08, 1.0)),
        "scale":     Float(1.0),
        "intensity": Float(1.0),
    },

    emitters: {
        "fire": (
            // `type:` is a registered module: its `name` (snake_case), its Rust type name or its path.
            // `params:` sets its `#[param]`, `#[curve]` and `#[gradient]` fields by name.
            module: (
                type: "explosion_fire",
                params: (
                    speed: 3.2,
                    size_over_life: Smooth([(0.0, 0.5), (0.25, 2.1), (1.0, 2.9)]),   // Keys, Smooth, Step, Hermite, Constant(v), Linear(a, b); a key can be (t, v, Step) or (t, v, Hermite, (in, out))
                    heat: Keys([(0.0, Rgba(4.0, 3.6, 2.8, 1.0)), (1.0, Rgba(0.1, 0.07, 0.06, 0.0))]),
                ),
            ),
            capacity: 512,  budget: 8192,  emit_slices: 1,  on_budget_full: Skip,  // Skip | Steal
            spawn: [
                Bursts([(0.0, 90), (0.1, 70)]),                 // Burst(at: 0.0, count: 10), Bursts([(t, n), ..])
                Rate(per_second: 90.0, at: 0.05, until: 0.9),   // a window needs both `at` and `until`
                PerMeter(per_meter: 20.0),
                OnDeathOf(parent: "rocket", count: 30),
            ],
            max_lifetime: 2.0,
            sort: BackToFront,                                  // None | BackToFront
            collision: (bounce: 0.35, friction: 0.15, thickness: 0.3, floor: Some(0.0)),
            bounds: Speed(15.0),                                // Radius(m) | Speed(m/s) | Gpu | Gpu(margin_m) | None
            stats: true,  seed: 7,  simulate_when_culled: true,  max_emits_per_frame: 8192,
            min_quality: Low,                                   // Low | Medium | High | Epic
            render: Billboard(material: "materials/vfx_fire.mat.ron"),
            // Billboard | Stretched(velocity_scale, min_length, max_length) | Oriented | Ribbon,
            // Mesh(mesh: "models/rocks.glb#Mesh0/Primitive0" | Cuboid(x, y, z) | Sphere(r))
            bind: { "glow": "intensity" },                      // module field <- parameter
        ),
    },

    tracks: {                                                   // a map by name (overridable), or a list
        "flash":     Light(at: 0.0, min_quality: Medium,
                           intensity: Keys([(0.0, 0.0), (0.03, 1400000.0), (0.8, 0.0)]),   // seconds
                           intensity_scale: Param("intensity"), color: Param("color"),
                           range: 45.0, radius: 0.0, spot_angle: 0.6, offset: (0.0, 1.4, 0.0), shadows: false),
        "shockwave": MeshFlash(mesh: Sphere(1.0), color: Param("color"), additive: true,
                               scale: Keys([(0.0, 0.3), (0.45, 8.0)]), alpha: Keys([(0.0, 0.5), (0.45, 0.0)])),
        "scorch":    Decal(at: 0.1, size: 5.5, hold: 3.0, fade: 2.0, color: Rgba(0.02, 0.015, 0.01, 0.85), texture: "textures/scorch.png"),
        "pulse":     PostPulse(weight: Keys([(0.0, 0.0), (0.05, 1.0), (0.45, 0.0)])),
        "shake":     CameraShake(amplitude: 0.8, duration: 0.7, radius: 60.0),
        "boom":      Event(name: "ExplosionStarted"),
    },

    lod: (cull_distance: 90.0, reduce_from: 45.0, min_spawn_scale: 0.4),   // and optionally: radius: 3.0, cull_below: 0.02, reduce_below: 0.08 (screen size)
)
```

- **Materials.** `material:` is a `.mat.ron` **path**, an **inline `.mat.ron` body** (a struct with `type:`, `params:`, `variants:`, `blend:`, `parent:`...), or the **name** of a registered particle material (its default values). The `type:` of the chain names the material: `StdParticleMaterial` (`"std_particle_material"`) is always known; others are registered with `app.add_vfx_material::<M>()` (`M: ParticleMaterial + MatFields + Default`). Each emitter type gets its own copy (a pool binds its buffers into it). A file is read through the loader's context, so editing a `.mat.ron` reloads the effect.
- **Modules.** `type:` names a module registered with **`app.add_vfx_module_data::<M>()`** (like `add_vfx_module`, and `M: Default`, the starting point the file's `params` are applied to). The schema is what `#[derive(ParticleModule)]` generates (`fields()`, `get_field`, `set_field`, the same one the inspector uses): `#[param]` of `f32`, `u32`, `i32`, `Vec2/3/4` (tuples) and colors (`Rgba(..)`, `Srgba(..)`, `Srgb(..)`, `Hex("#rrggbb")`, or a linear tuple), `#[curve]` and `#[gradient]`. Also nameable: a `bool` `#[param]` (`flag: true`), a custom `#[derive(GpuType)]` struct `#[param]` (`wobble: (amount: 2.5, axis: (0.0, 1.0, 0.0))`, the members you list; an array or nested-struct member is not editable), `#[curve]` of `Vec2` or `Vec3` values (`Keys([(0.0, (1.0, 2.0)), ..])`) and a `#[texture]` (the path of an image: `noise: "textures/noise.png"`). `ModuleEntry::ron_template()` writes a starting `module:` block with every field, its type, range and doc comment (`FieldInfo::{doc, serde_description, ron_line}`).
- **Inheritance.** `inherits: "path"` loads the parent first and this file **overrides it field by field**: structs and maps merge (an emitter, a track, a parameter, `module.params`), a track of the same name and kind merges its fields, and lists (`spawn`) and everything else are replaced. A parameter keeps the parent's place in the slots. The chain is read through the loader's context (editing the parent reloads the children), a cycle or more than 16 levels is an error, and an error in a parent names the parent's file. [`explosion_small.vfx.ron`](../../crates/bevy_prism/assets/vfx/explosion_small.vfx.ron) is a variant in 12 lines.
- **Module parents.** A module can inherit a **module-only file** the way a whole file inherits another: `module: (parent: "vfx/smoke_base.vfx-module.ron", params: (rise: 2.0))`, where the parent is `( type: "smoke", params: (rise: 1.4, size_over_life: Keys([..])) )` (and may have a `parent:` of its own). The module overrides it field by field (so `type:` can be left out), a studio keeps one base module per look, and the chain is read through the loader's context (editing a parent reloads the effect; a cycle, more than 16 levels or a missing file is an error that names the field `module.parent`). Save-back compares against the merged module and writes into the effect's own file, never into a parent. It composes with `inherits:` (which merges first).
- **Errors** name the file, line, column and the **field path**, and suggest the name you meant:

```text
vfx/bad/field_typo.vfx.ron:4:47: `emitters.core.module.params.lif`: unknown field `lif` (did you mean `life`?); expected: life (`steady` fields)
vfx/bad/param_ref.vfx.ron:4:68: `tracks.flash.color`: the Vfx has no parameter `colour` (did you mean `color`?); expected: color
```

A load that fails keeps the last good version of an already loaded asset; a player of a `Vfx` that failed to load logs an error and finishes.

### Parameters

A parameter has a name, a type (`f32`, `Vec2`, `Vec3`, `Vec4`, color) and a default. A player sets its own: `VfxPlayer::new(h).with_param("color", LinearRgba::BLUE)`, `player.set_named_param("scale", 2.0)`; a name the Vfx does not declare, or a value of another type, is reported once (with a suggestion) and ignored. They bind in three places:

| Where | How | Per |
|---|---|---|
| **Instance slots** | every parameter is packed (declaration order, never splitting a value across two `vec4`s; at most 16 floats) into the instance's four `vec4`s: `in.instance.params[i]` in the module's WESL (`Vfx::param_slots()` lists them). The V2 API (`with_params`, `set_param(slot, vec4)`) is the raw storage; named values are written over it | player (GPU, batched: two explosions with two colors are one dispatch) |
| **Track fields** | `color: Param("color")`, `intensity_scale: Param("intensity")`, `amplitude: Param(..)`, `size: Param(..)`; builders `color_param`, `intensity_param` | player (CPU, every frame) |
| **Module fields** | `bind: { "glow": "intensity" }` / `VfxEmitter::bind("glow", "intensity")`: the module's `#[param]` follows the parameter through the module's `set_field` (a uniform write) | **the whole Vfx** (set-level) through `params.<field>`: a module asset is one params uniform, shared by every player. **Per player** through the generated `<field>_for(in.instance)` (below) |

**Per player, for a module field.** Every bindable `#[param]` of a module (`f32`, `Vec2`, `Vec3`, `Vec4` and color fields, the first eight) gets a generated function in `prism_generated::<module>`: `<field>_for(instance) -> T`. In the module's WESL (`spawn`, `update` and the hooks all see `in.instance`), `glow_for(in.instance)` is **the player's own value** where the Vfx binds `glow` to a parameter (`bind: { "glow": "intensity" }`) and `params.glow` everywhere else, so one `bind` is both the set-level default (`params.glow`, what `VfxSetParams` writes) and a per-player value, with no per-thread copy of anything: the bind table is eight `uvec4`s in the frame uniform (`ParticleTypes::set_param_binds`, set live when a player starts and on a reload), and the function reads four `vec4`s of the instance you already have. Not for curves and gradients (their tables stay the module's).

**A typed struct instead of strings** (`VfxParams`, no derive: a system's parameter list is data): implement one method by hand and let the compiler check the fields.

```rust
#[derive(Clone, Default)]
struct ExplosionParams { color: LinearRgba, intensity: f32 }
impl VfxParams for ExplosionParams {
    fn named(&self) -> Vec<(&'static str, ParamValue)> {
        vec![("color", self.color.into()), ("intensity", self.intensity.into())]
    }
}
commands.spawn(VfxPlayer::new(h).with_params_of(ExplosionParams { color: LinearRgba::RED, intensity: 2.0 }));
fn later(mut players: Query<&mut VfxPlayer>) {
    for mut p in &mut players { p.params_mut::<ExplosionParams>().intensity = 3.0; }   // from T::default() if it had none
}
```

The player writes the struct's values over its named ones every frame (so they win for the same name), and everything above applies: slots, tracks, errors for a name the Vfx does not have. `params_of::<T>()` reads it back.

`VfxSetParams` (a resource) sets a parameter for the whole Vfx: `set_params.set(&handle, "intensity", 2.0)` rewrites the bound module fields of every player at once (a studio's one knob for a look). The types must agree (a color fits a `vec4` field and the other way round); a mismatch in a file is a load error.

### Tracks

| Track | Does | Notes |
|---|---|---|
| `Light` | a pooled `PointLight` (or `SpotLight` with `spot_angle`) | intensity is a `ParticleCurve` in **seconds since the track started**, times `intensity_scale`; color literal or parameter; no shadows by default |
| `MeshFlash` | a pooled mesh with an unlit `StandardMaterial` (scale and alpha follow curves), or with **your `SurfaceMaterial`** (`material:`) whose `#[param]`s follow curves and parameters | `Sphere(r)`, `Cuboid(..)` or a mesh path; `additive: true` for a shockwave. With `material: "materials/shell.mat.ron"` and `material_params: { "strength": Keys([..]), "tint": Param("color") }` (a curve, a color or a parameter per `#[param]` name; in code `MeshFlashTrack::surface(path_or_handle).surface_param(..).surface_color(..)`) every flash draws with its own copy of the material, the track's `color`, `alpha` and `additive` are not used, and `alpha` is not needed in the file. The type must be registered with `add_surface_material_asset::<M>()` |
| `Decal` | Bevy's `ForwardDecal` with a soft procedural scorch or your texture | the camera needs a `DepthPrepass`; it lives on its own, holds `hold` seconds, fades over `fade` and despawns. Prism's own decal attribute is prism-0cz.8 |
| `PostPulse` | drives the `PostWeight` of every camera with a **`PostPulseTarget { rest }`**, or with **`effect: "name"`** only that effect's own `#[weight]` | the camera carries the Prism post effects (they draw nothing at weight 0); the weight is `max(rest, strongest active pulse)`. By name, the effect (`PostProcessMaterial::NAME`, its Rust type name or path; it needs a `#[weight]` field, registered with `add_post_process_material`) rests at `PostPulseTarget::with_effect_rest(name, w)` (0 by default) and the camera's other effects keep their weights |
| `CameraShake` | adds trauma to every camera with a **`CameraShake`** component | `amplitude` (trauma 0..1), `duration`, optional `radius` falloff; also a `ShakeImpulse` message for a game with its own camera rig |
| `Event` | a `VfxEvent { name, player, position, time }` **message** | audio goes through this: match the name and play a sound; there is no audio track |

Every track has `at` (seconds into the effect) and `min_quality`. Tracks are a pure function of the player's **clock**: a pause, a time scale and `seek` move them with the particles, a loop plays them again, nothing runs during a prewarm or a hidden fast-forward, and they stop (lights hidden, back to the pool) when the effect is `Finished` or culled by distance.

`CameraShake` is trauma (Eiserloh): `trauma` in `[0, 1]` decays linearly, the shake is `trauma²` times smooth noise on the camera's translation and rotation. It is applied just before the transforms propagate and the camera's own `Transform` is put back right after, so a camera controller sees its own values and the render sees the shaken pose. `VfxQuality::shake_scale` scales it (an accessibility setting).

### Quality and LOD

```rust
app.insert_resource(VfxQuality::from_level(QualityLevel::Medium));   // Low | Medium | High (default) | Epic
fn settings(mut q: ResMut<VfxQuality>) { q.set_level(QualityLevel::Epic); }
```

`VfxQuality { level, spawn_scale, budget_scale, shake_scale }`: `spawn_scale` multiplies every spawner of every player **live** (a burst never rounds down to nothing while it is above zero; Low is 0.25, Epic 1.5); `budget_scale` multiplies the budget of an emitter type **when the type is created**: an arena cannot be resized under live instances, so a quality change reaches the types of every Vfx that **no player is playing** (they are removed and the next play defines them at the new size), and a type still in use, like a looping effect, keeps the budget it started with until it is idle (size budgets for High and expect Low to start with half); `min_quality` on an emitter or a track switches it on from that level (live). A reload that rebuilds types uses the current budget scale.

`lod: (cull_distance, reduce_from, min_spawn_scale)` is per effect and measured from the nearest active camera: between `reduce_from` and `cull_distance` the spawn scale falls linearly to `min_spawn_scale`; past `cull_distance` the player stops spawning, is not drawn and its tracks are off (`VfxPlayer::is_lod_culled()`). 

The **screen-size** rule is optional and goes in the same `Lod` (`Lod::new(..).with_screen_size(radius, cull_below, reduce_below)`, or `radius`, `cull_below` and `reduce_below` in the file): the effect is a sphere of `radius` meters, and its projected size is the fraction of the viewport's height its diameter covers (`radius / (distance * tan(fov / 2))`; `radius / half the view's height` for an orthographic camera). Below `reduce_below` the rate falls linearly to `min_spawn_scale` at `cull_below`, and below `cull_below` the effect is off. It follows the lens, so a sniper scope brings a far fire back where a distance would not; the camera that sees the effect biggest decides, and the smaller of the two rules' scales wins. `ParticleEmitter::with_lod` takes the same `Lod`. Combine it with `Emitter::bounds` (frustum culling) and the budgets.

### Hot reload

Edit a `.vfx.ron` (the watcher is Bevy's `file_watcher`, `bevy_prism/hot_reload`; `AssetServer::reload(path)` does it by hand, as the example's script does) or mutate a `Vfx` asset, and the live players are updated **without a respawn where they can be**:

| What changed | Effect on live players |
|---|---|
| a module's `params`, curves, gradients (`module.params`) | the module asset is replaced: a uniform write, no restart, no pipeline rebuild |
| spawners, `max_lifetime`, `bounds` (some or none unchanged), `collision`, `seed`, `on_budget_full`, `simulate_when_culled`, the duration, tracks, parameter defaults, LOD, `min_quality`, `bind` | applied in place; the players keep their particles and their clocks |
| the module **type**, `capacity`, `budget`, `emit_slices`, `stats`, `sort`, the renderer or its material (its text, or the `.mat.ron` it names), the mesh, whether it has bounds at all, or the budget scale since the type was made | that effect's types are rebuilt and **its players start over** |

A file that fails to load leaves the last good asset in place and logs the error with its position. `Emitter::structure_key()` and `ParticleTypes::redefine_live` are the pieces this is built on.

### What is not here

Prism's own decal (prism-0cz.8), a frame-exact `seek` (prism-9g0.31), several typed event types per module and `emit_event` from `update()` or `spawn()` (prism-9g0.33.2), and a typed payload through sub-emitter events (prism-9g0.33.4) are not built; see "Deviations (V4)" and "Deviations (polish)" in the [proposal](../vfx-particles-proposal.md).

## 22. The world: colliders, force fields, hooks, events, neighbours

V5 gives particles a world to interact with, and a way to talk back. Examples: [`vfx_weather`](../../crates/bevy_prism/examples/vfx_weather.rs) and [`swarm`](../../crates/bevy_prism/examples/swarm.rs); tests: `prism_particles/tests/{world,neighbors}.rs`, `prism_vfx/tests/world.rs`.

### Analytic colliders

`ParticleCollider` is a component with a shape (`sphere`, `cuboid`, `capsule` along local Y, `plane`: the half space below the entity's XZ plane), the entity's `Transform` places and scales it (a root entity's `Transform` is used as it is, a child's `GlobalTransform` is a frame old), and a `tag` your hooks can read.

```rust
commands.spawn((ParticleCollider::plane().with_tag(1), Transform::IDENTITY));            // the ground
commands.spawn((ParticleCollider::cuboid(Vec3::new(3.2, 0.08, 2.2)).with_tag(2),         // a roof
                Transform::from_xyz(0.0, 3.0, 0.0)));
```

A module opts in with `collide = Colliders` (or `collide = [Depth, Colliders]`), which gives it a **world pass**: one dispatch after the update and before the spawns that tests the segment each particle travelled this frame (`pos - vel * dt` to `pos`) against every collider. The test is **continuous** for planes, spheres and boxes (a 20 m/s particle does not skip a 2 cm box), and sampled eight times along the segment for capsules. The response is the emitter's `ParticleCollision`:

| Field | |
|---|---|
| `bounce`, `friction` | as for the depth collision |
| `kill` | the particle dies at its first collision: after the `on_collide` hook and the collision event, then the death event and `on_death` |
| `stick` | the particle stops dead |
| `event_speed` | a contact slower than this (m/s, along the normal; 0.5 by default) is a *resting contact*: the particle is pushed out, but no hook, typed event or sub-emitter spawn happens, so a particle lying on the floor does not raise an event every frame |
| `radius` | the particle's radius: the colliders are inflated by it |

`ParticleCollision::killing()` and `::sticking()` are shorthands. `Emitter::collide([Collide::Depth, Collide::Colliders])` picks the sources the emitter uses among the ones its module has (asking for one the module lacks is a `DefineError::NotInModule` that names the attribute to add), and `Emitter::collide_layers(ParticleLayers)` the layers it collides with (a collider's `on_layers`). Up to 32 colliders are uploaded per frame (`MAX_COLLIDERS`; a `warn!` once if there are more). Limits: the previous position is `pos - vel * dt`, exact for a module that integrates (`integrate = true`), approximate for one that moves particles itself.

**Moving colliders.** A collider that moves (a door, a swarm's obstacle, a platform) answers with its own velocity: the response is computed in the collider's frame, so a particle at rest that a sphere sweeps into leaves at the sphere's speed plus the bounce (a perfect bounce at 10 m/s gives 20.0 m/s, `stick` gives the surface's 10.0: `a_moving_collider_throws_what_it_hits`), and the segment starts relative to where the collider *was*, so a 2 cm plate moving 30 m/s cannot be tunneled (`a_thin_plate_moving_fast_cannot_be_tunneled`). The velocity is measured from the entity's transform between frames, in real time: linear, and angular around the entity's center; a jump of more than 10 m in one frame is a teleport and carries none. The continuous test follows a collider's *translation*; a rotation inside one frame is only handled in the response.

**Containers.** `ParticleCollider::inverted()` keeps the particles *inside* the shape: an arena wall, a box a swarm lives in (a sphere, a box, a capsule; for a plane it flips the solid side, so particles stay below it). The same response applies at the wall and the contact normal points inward (`a_container_keeps_particles_inside`).

### Force fields

`ForceField` is a component: `wind(direction, speed)` (particles are pulled toward `direction * speed` at `coupling` per second, with `turbulence(amount, frequency)` gusts), `attractor(strength)` / `repeller(strength)` (an acceleration toward or away from the entity), `vortex(axis, strength)` (a swirl, with `inward`). A field is everywhere unless `within(radius)` gives it a sphere; `inner(d)` and `falloff(Falloff::{None, Linear, Smooth, InverseSquare})` shape it; `on_layers` puts it on layers. A module with `fields` in `#[particles(..)]` gets a generated `wind(pos, vel, time) -> vec3` that sums every field of the emitter's layers (`Emitter::field_layers`, every layer by default) as an acceleration:

```wesl
import prism_generated::weather_rain::{params, wind};
fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel += wind(q.pos, q.vel, in.time) * in.dt;   // `vel` matters: a wind drags toward its own velocity
    return q;
}
```

(`forces::wind(p.pos)` of the proposal takes `vel` and `time` too: a wind that does not know the particle's velocity would accelerate it forever.) Up to 16 fields per frame. `bevy_prism::particles::forces::{field_weight, field_acceleration}` are the pure blocks.

### Hooks: `on_collide` and `on_death`

Say `on_collide` (needs `collide = Colliders` or `collide = Depth`) and/or `on_death` in `#[particles(..)]` and write the functions in the module's WESL (the derive cannot read your file, so the flags are how it knows):

```wesl
import bevy_prism::vfx::{Particle, CollideInput, DeathInput};
fn on_collide(in: CollideInput, p: Particle) -> Particle {   // in.point, in.normal, in.speed, in.collider, in.tag, in.instance, ...
    var q = p;
    q.life = min(q.life, q.age + 0.2);                        // dies shortly after touching something
    return q;
}
fn on_death(in: DeathInput, p: Particle) { /* in.killed: by a collision, not of old age */ }
```

`on_collide` may change the particle (the new position, velocity, cold attributes and a shorter life are kept).

**On the scene depth.** With `collide = Depth` the hook runs too, but a frame late: the per-camera depth kernel has no layout or user module, so it records each collision (with the particle's slot) in the hit buffer, and a fourth phase of the world pass runs the hook over last frame's collisions, before this frame's analytic pass: the particle is the one in the slot *now* (integrated since, and ignored if it died), with `in.point` and `in.normal` where it hit, `in.speed` the speed it hit with, `in.collider = 0xffffffff` and `in.tag = 0`. A type with no `on_collision_of` child empties the list right after. The buffer is shared with `on_collision_of` children (`Emitter::hit_capacity`; 16 384 by default). `the_on_collide_hook_runs_for_the_depth_collision`: 4693 of the 4710 drops on the floor were hooked, none of the ones in the air. `on_death` runs once for a particle that died of old age (a dying particle keeps `life = -1` for the length of the frame, so the world pass can run the hook, then the slot is free) or was killed by a collision. Both can call `emit_event` (below), and a sub-emitter reacts to them without any WESL:

- `Spawn::on_death_of("parent", n)`: as in V2.
- `Spawn::on_collision_of("parent", n)`: `n` children where each parent particle hit an analytic collider (spawned in the same frame) or the scene depth (the frame after). The child's `spawn()` reads the parent in `in.parent` and the surface normal in `in.emit_normal`; `in.emit_position` is where it hit. A child has one parent and one kind; a parent has up to four children types of either kind. The parent keeps up to 16 384 collision events per frame (`Emitter::hit_capacity`); more are dropped and counted (`TypeCounters::hits_dropped`).
- **Forwarding attributes**: a child reads its parent as the standard particle whatever the parent's layout. `#[particle(forward)]` on a custom field of the parent's layout packs it into `in.parent.custom` (declaration order, up to four scalar components; a `u32` or `i32` as its bits: `bitcast<u32>(in.parent.custom.y)`).

### Typed GPU to CPU events

```rust
#[gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct RainHit { speed: f32, tag: u32 }               // a flat struct of f32, u32, i32 and vectors of them

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/rain.wesl", capacity = 20_000, collide = Colliders,
            on_collide, events(RainHit, capacity = 4096))]
struct Rain { /* .. */ }

fn splash_audio(mut hits: MessageReader<ParticleEvent<RainHit>>) {
    for h in hits.read() { /* h.position, h.velocity, h.payload.speed, h.payload.tag, h.age */ }
}
```

```wesl
import prism_generated::rain_world::{emit_event, RainHit};   // the world module: the event type is declared there
fn on_collide(in: CollideInput, p: Particle) -> Particle {
    emit_event(in.instance, in.point, p.vel, RainHit(in.speed, in.tag));
    return p;
}
```

One event type per module (put a `kind` in the payload for more). **Latency**: the events cross in a ring buffer through a readback that never stalls the frame, so they arrive **about 2 frames** (up to 3) after the frame the GPU wrote them in; several frames' events can arrive together, and the order across particles is not deterministic. `ParticleEvent::frame` is the `FrameCount` they were written in and `age` how old they are on arrival (the `vfx_weather` check measures a mean of 2.0). **Capacity**: the ring holds `capacity` records (256 by default, `Emitter::event_capacity` overrides); an event the CPU did not read before the ring wrapped is **lost and counted**: `ParticleTypes::event_stats(&ty)` is `{ written, delivered, lost, readbacks }` and a `warn!` names the type once (`delivered + lost == written` once the last readback arrives). Size the ring for the events of a few frames (a prewarm step writes a whole 0.1 s at once). `Emitter::events(["RainHit"])` turns the module's event on or off per emitter (`[]` is off); `add_particle_event::<T>()` is not needed: `add_particle_module` registers the message.

### Snow: the same machinery, with `stick`

`vfx_weather` also snows (`S` toggles it): a module like the rain with slower, larger flakes that wobble in `forces::curl_noise`, and an emitter whose response is `ParticleCollision::sticking()`. A flake that hits a collider stops dead and stays until its life ends; the module's `update()` leaves a flake with no downward velocity alone (only a falling flake feels the wind and the wobble), so the roof, the crates and the boulder collect snow. The snow is a second emitter set (`EmitterSet::new().emitter_of("snow", SNOW)`) played with `with_prewarm(4.0)`, so the first seconds of flakes are already down. Its check compares the roof's mean luma before and after (0.049 to 0.191) and reads back the flakes at rest on the roof (582).

![vfx_weather_snow](../img/v0.6.0/vfx_weather_snow.png)

### The neighbours grid

`neighbors(radius = 1.4)` (`dim = 16 | 32 | 64 | 128`, 64 by default) gives the module a **spatial grid** rebuilt every frame by a counting sort (clear, count, `ExclusiveSum`, publish, scatter: about ten dispatches) from the positions of the end of the previous frame, and `update()` two functions:

```wesl
import prism_generated::swarm::{params, wind, neighbors, next_neighbor};
fn update(in: UpdateInput, p: Agent) -> Agent {
    var q = p;
    var it = neighbors(p.pos, 1.4, in.slot);          // radius up to twice the cell size; in.slot skips the particle itself
    loop {
        let nb = next_neighbor(&it);                   // nb.found, nb.pos, nb.vel, nb.slot, nb.dist2
        if !nb.found { break; }
        // separation, alignment, cohesion...
    }
    return q;
}
```

The grid is a **snapshot** (positions and velocities as of the start of the frame), so every particle sees the same neighbours whatever the order of the GPU's threads, and it covers every instance of the type. It has **no bounds**: cells wrap around every `dim` cells per axis, so particles `dim` cells apart share a bucket and the distance test discards them (a spread wider than `dim * radius` costs only candidates, never wrong answers; the test compares against a brute-force search). The sorted items and the cell starts live in the free-list buffer, after the lists. **Hooks can use it too**: `neighbors()` and `next_neighbor()` live in the simulation's generated module, which the world pass shares, so an `on_collide` or `on_death` hook walks the grid of the frame (the snapshot of the frame's start; `a_hook_can_walk_the_neighbours_grid`).

**A deterministic walk.** The order inside a cell follows the threads' atomics, so a float sum over the neighbours can differ in the last bit between runs. `Emitter::ordered_neighbors()` (`.vfx.ron`: `ordered_neighbors: true`) adds a dispatch that sorts each cell's items by their *state* (position, then velocity), which does not depend on the slots the particles landed in: two types whose particles were emitted in opposite orders produce bit-identical order-sensitive sums, and without it 15 320 pairs came out of order in the test. The sort is an insertion sort per cell, O(k²) in the k particles sharing it: fine for a flock whose cell is about the query radius, slow for thousands in one cell (pick a smaller cell with `Emitter::neighbors(r)`).

**A 2D grid.** `neighbors(radius = 1.0, dim = 64, plane = xz)` (`xy`, `xz` or `yz`) makes the grid `dim x dim` cells and the walk 3 x 3 (the dropped axis does not select a cell; the distance still counts it): 2D flocks and ground crowds pay a ninth of the cells and walk a third of them (`a_2d_grid_finds_the_same_neighbours` against a brute-force search). Cost (M4 Pro, release, `swarm`: 4096 agents, 32 cells per axis, `PRISM_GPU_TIMINGS_NODES=1`): the ten dispatches of the build are **0.15 ms** a frame (clear 0.013, count 0.012, scan 0.10 in six dispatches, publish 0.012, scatter 0.015); the flock's whole `update()` with its neighbour walks (7 to 15 neighbours each) is 1.24 ms. See [Deviations (V5)](../vfx-particles-proposal.md#deviations-v5).

### An emitter as an entity component

`ParticleEmitter::new(emitter)` on an entity simulates and draws particles with no `Vfx` and no `VfxPlayer`: the entity's transform is the emitter's, its lifetime the entity's (despawn it and the instance and its private type go). `ParticleEmitter::of(&TYPE)` starts an instance of a type you defined, so many entities share one set of dispatches. `ParticleEmitterState` (added when it starts) holds the type and the instance for `ParticleTypes::counters` and `report`. `immortal` in `#[particles(..)]` stops particles from ageing: they live until something kills them. See `swarm`.

The emitter follows its entity: `Visibility::Hidden` (or a hidden parent) stops it being **drawn** while it keeps simulating (the component requires `Visibility`); the global `ParticleEmitterQuality::spawn_scale` multiplies its spawners (with `prism_vfx` it follows `VfxQuality::spawn_scale`, so a settings menu scales swarms and players alike); and `ParticleEmitter::with_lod(Lod::new(cull_distance, reduce_from, min_spawn_scale))` scales the rate with the distance to the nearest active camera and stops spawning and drawing past the cull distance (`a_particle_emitter_follows_visibility_quality_and_lod`).

### In `.vfx.ron`

An emitter takes `collide: [Depth, Colliders]`, `response: (bounce, friction, kill, stick, event_speed, radius, thickness, floor)` (`collision:` is the same, V4's name), `collide_layers: 1`, `field_layers: 1`, `events: ["RainHit"]`, `event_capacity`, `hit_capacity`, `neighbors: 1.2`, and a spawner `OnCollisionOf(parent: "rain", count: 3)`. A source, an event or a grid the module was not compiled with is an error that names the file, the field and the `#[particles(..)]` attribute that adds it. Hot reload: the response, the sources, the layers and the events apply to live types in place; the capacities and the grid's cell size rebuild the type; a changed sub-emitter spawner rebuilds it too.

## 23. Tools: testing a module, debugging particles, the VFX panel

### Testing a module with `prism_test::ParticleSim`

`ParticleSim` runs one module's emitter for N fixed steps, headless, and reads the particles back as the module's own layout, so the `spawn()` and `update()` of your modules are unit-testable (it adds the plugins the arena needs; the module's WESL is loaded from the `assets/` of the crate under test, like any `prism_test` shader):

```rust
use prism_particles::Spawn;
use prism_test::{GpuTestContext, ParticleSim, prism_test};

#[prism_test]
fn embers_rise_and_die(gpu: &mut GpuTestContext) {
    let mut sim = ParticleSim::new(gpu, Embers { rise: 2.0, life: 1.0 })
        .seed(42)
        .spawn(Spawn::burst(500))
        .max_lifetime(1.0);
    sim.run_seconds(0.5);                 // 30 steps of 1/60 s (`.hz(f)` changes the step)
    let ps = sim.read();                  // every live particle, as `Embers`' layout
    assert!(ps.iter().all(|p| (p.vel.y - 2.0).abs() < 1e-6));
    sim.edit(|m| m.rise = 4.0);           // a live edit of the module between steps
    sim.run_seconds(2.0);
    assert_eq!(sim.stats().alive, 0);     // alive, spawned, steps, time
}
```

Each step feeds the arena the instance's clock and step and runs a frame; a frame the arena skipped (shaders compiling) is fed again, so the particles see exactly the steps you asked for. The same seed and steps give the same **set** of particles, bit for bit, on one adapter; the **slot order is not stable** (free slots are handed out by atomics), so compare in an order of your own. Reading pauses the instance for the readback frames (the arena's frame counter, which seeds `update()`'s hashes, still advances). Builder: `seed`, `hz`, `spawn`, `capacity`, `max_lifetime`, `emitter_with(|e| ..)`, `at`, `params`; run: `step`, `steps`, `run_seconds`, `emit_now`, `edit`; read: `read`, `read_slots`, `stats`, `gpu()`. The tests of the V6 session use it (`prism_test/tests/particle_sim.rs`, `prism_vfx/tests/module_sim.rs`).

### Testing a whole effect with `prism_test::VfxSim`

`ParticleSim` runs one module's emitter. **`VfxSim`** plays a whole `Vfx` or `EmitterSet` (sub-emitters, bursts over a duration, tracks, typed events, parameters) with the same fixed-step guarantee: one app frame is one step of 1/60 s (`.hz(f)`), and `play` warms the player up paused until every arena instance it started has been processed (a frame in which a shader was still compiling is a lost step), so the clock is exactly `steps * dt` after it.

```rust
let mut sim = VfxSim::new(gpu, |app| { app.add_vfx_module_data::<Embers>().add_vfx_module_data::<Sparks>(); });
let vfx = sim.add_vfx(Vfx::new().duration(2.0).emitter("core", ..).emitter("kids", ..Spawn::on_death_of("core", 3)..).track(EventTrack::new("Boom").at(0.3)));
sim.collect::<VfxEvent>();                       // messages live two frames: keep them
sim.play(VfxPlayer::new(vfx).with_seed(5));      // or sim.load_vfx("vfx/explosion.vfx.ron"), sim.add_set(..)
sim.run_seconds(0.4);
assert_eq!(sim.alive::<Sparks>(), 30);
assert_eq!(sim.messages::<VfxEvent>().len(), 1);
let sparks = sim.read::<Sparks>();               // every type of the module, in a canonical order
```

`read` and `ParticleSim::read_canonical` order the particles by their values (the core's position, velocity, age and lifetime, then the layout's bytes), not by slot, so two runs of the same seed and steps compare with `==` whatever slots the atomics handed out. Reading pauses the player for the readback frames. `edit_player`, `vfx_player()` and `gpu()` reach the rest. Tests: `prism_vfx/tests/vfx_sim.rs`, `prism_test/tests/particle_sim.rs`.

### Debugging particles (the `debug` feature)

With `debug` (the inspector turns it on) `prism_particles::debug` has two GPU tools that only run while asked for. Set `ParticleDebug::nan` and read `ParticleNanReport`: per emitter type, the number of particles with a NaN or Inf and the **attribute** (`pos`, `custom`, ...; a log line once per type and attribute); `highlight_nan` repairs and paints them magenta. Set `ParticleDebug::pick = Some(PickRequest::at(camera, pixel))` and read `ParticlePick::picked` a few frames later: the attributes by name, the slot and the instance, followed until `ParticlePick::clear()`. `LayoutDesc::attributes()` is the table both use (where each field of a layout sits in the hot and cold words). The **overdraw** view needs nothing of its own: `DebugView::Overdraw` (F5, additive, 0.1 per fragment) counts the fragments of the particle renderers like those of any Prism material. See the [inspector guide](inspector.md#vfx) for the panel over all of it.

### The VFX panel and save-back

`prism_vfx::tools::VfxTools` (a `SystemParam`) describes the players (their spawners too), the GPU time per stage of each type (`StageTimes`, `classify_node`), their emitters, tracks and parameters, every emitter type's numbers and who uses each module asset: what the panel shows, and a base for your own debug HUD. `VfxPlayer::{mute, solo}` isolate an emitter or a track on one player. `prism_vfx::save::{save_vfx, unsaved_modules, save_module_as}` write module edits back to a `.vfx.ron` with minimal diffs, and since polish pass 3 an emitter's **spawners** and the effect's **parameter defaults** too (`Vfx::{set_spawners, set_param_default}` change the asset, the live players keep their particles; see the inspector guide); a `Vfx` built in code cannot be saved in place. Seeking (`VfxPlayer::seek`, the timeline) restarts when it goes back and fast-forwards hidden in steps of up to 0.1 s: deterministic under a fixed step, not frame-exact.
