# Proposal: particles and VFX as first-class features

> Status: **proposal**, waiting for the author's decision (2026-11-28). Baseline: Prism 0.5.0 (`prism_vfx` v1, [`docs/guide/vfx.md`](guide/vfx.md)), Bevy 0.20.1.
> Sessions V1 ("Core DX", prism-9g0.2), V2 ("Instances", prism-9g0.3 and prism-9g0.14), V3 ("Renderers", prism-9g0.4), V4 ("Systems", prism-9g0.5) and V5 ("World", prism-9g0.6) are implemented in v0.6.0-dev: see [Deviations (V1)](#deviations-v1), [Deviations (V2)](#deviations-v2), [Deviations (V3)](#deviations-v3), [Deviations (V4)](#deviations-v4) and [Deviations (V5)](#deviations-v5) at the end for what differs from this text. The rest is not implemented yet. API names are proposals and may change in the design doc of the session that implements them.
> Updated 2026-12-01 for [decision D8](decisions.md#d8--when-a-new-derive-is-justified) (when a new derive is justified): `ParticleModule` is `VfxModule` renamed and extended, `ParticleLayout` is the only new derive, and §0.1 lists what has no derive.

## 0. Summary

`prism_vfx` v1 proves the hard part: spawning, simulating, colliding, sorting and drawing a million particles on the GPU costs the same as hand-written code. What it does not have yet is the **authoring and gameplay story**. Today one effect is one emitter, one fixed `Particle` struct, one hand-written material, and one camera. There is no one-shot "play this explosion here", no curves or gradients, no trails, no mesh particles, no pooling, no timeline, no way to tweak a live effect in the inspector, and no way to talk back to gameplay.

The proposal splits the feature into **two layers with two crates**:

| Layer | Crate | What it is | Who uses it |
|---|---|---|---|
| **Particles** | `prism_particles` (new; the simulation core of today's `prism_vfx` moves here) | A GPU simulation primitive: a pool of elements with typed attributes, spawned and updated by WESL modules, optionally sorted, collided, linked to neighbours, and drawn by renderers. | VFX, but also crowds, swarms, boids, n-body, debris, foliage wind particles: any "many small things on the GPU". |
| **VFX** | `prism_vfx` (re-scoped) | Authoring and lifecycle: an effect **system** that composes several particle emitters plus non-particle tracks (light flash, mesh flash, decal, post pulse, camera shake, gameplay events) on a timeline, with exposed parameters, pooling, LOD and inspector integration. | Gameplay and art: "play `explosion.vfx.ron` here with `color = red`". |

Six principles, all of them already true for the rest of Prism:

1. **Single source.** A Rust type declares layout and parameters; Prism generates the WESL module, so Rust and WESL never disagree (the same model as `GpuType`, `SurfaceMaterial` and `Kernel`).
2. **Code first, data second, graph third.** Every feature is usable from code with no assets. `.vfx.ron` assets add hot reload, save-back and the inspector. The Phase 6 shader graph will generate WESL for the same contracts (the `spawn()`/`update()` hooks), so it needs no derive of its own.
3. **Pay only for what you use.** Sorting, collision, neighbours, events and ribbons are opt-in. Each one adds passes only to effects that ask for it.
4. **Batched by type, not by instance.** 300 hit-spark instances are **one** dispatch per stage, not 300. This is the biggest architectural change from v1.
5. **Gameplay-friendly lifecycle.** Fire-and-forget one-shots, attach to entities, stop gracefully, pool everything, zero allocations per spawn in steady state.
6. **Observable and testable.** Live counters, per-stage GPU timings, a particle picker in the inspector, deterministic seeds, and headless tests with `prism_test`.

### 0.1 Derives: one new, the rest are renames, attributes and plain Rust

Following [decision D8](decisions.md#d8--when-a-new-derive-is-justified) (a new derive only when Prism owns a new entry point or pipeline with a different hook signature), this proposal adds **one** derive:

| Piece | Derive? | Why |
|---|---|---|
| `ParticleLayout` | **Yes, the only new derive** | A data derive (like `GpuType`): roles and the hot/cold split generate two storage layouts, a WESL struct and `load`/`store` helpers. It has no hooks. |
| `ParticleModule` | **No new derive**: it is `VfxModule` **renamed and extended**. `VfxModule` stays as a deprecated alias for one release. | The simulation kernel and its `spawn()`/`update()` hooks are the ones `VfxModule` already owns. What grows is the attribute list, through the shared field model (`prism_macros::fields`): `layout = ..` and `events(..)` in `#[particles(..)]` (`#[vfx(..)]` stays accepted as the old spelling), and the field attributes `#[texture]`, `#[curve]` and `#[gradient]` (the last two are reserved names today). |
| `Emitter`, `ParticleEffect`, `VfxCommands` | No | Builders and components in plain Rust. |
| Particle renderers (billboard, stretched, mesh, ribbon) and `StdParticleMaterial` | No: they **reuse `SurfaceMaterial`** with a particle vertex hook (§2.9) | Particles are drawn through the same material pipeline as any instanced mesh. Only `vertex()` differs, and `vertex()` is already a `SurfaceMaterial` hook. |
| `Vfx` asset, `.vfx.ron`, `VfxPlayer`, tracks | No | Assets and components that compose existing pieces. Prism owns no new entry point here. |
| Typed GPU to CPU events | No (`GpuType` plus `add_particle_event`) | The event is a plain `GpuType` struct. |
| The Phase 6 shader graph | No | It generates WESL for the existing contracts. |

## 1. What v1 has, and what is missing

| Area | v1 (0.5.0) | Missing |
|---|---|---|
| Layout | fixed `Particle { pos, vel, age, life, color, size, custom }` | user attributes, rotation, per-particle mesh/flipbook index, ribbon links |
| Logic | `spawn()` / `update()` in WESL | reusable blocks (shapes, forces, noise), curves and gradients, collision and death hooks |
| Emission | rate, burst, sub-emitter on death | burst schedules, spawn per distance travelled, spawn on collision, spawn from CPU at arbitrary points, spawn from a mesh surface |
| Instances | one effect = its own buffers and dispatches | arena allocation and dispatch batching across instances of the same type |
| Lifecycle | spawn the entity, despawn it | one-shots that despawn when done, stop gracefully, pooling, prewarm, time scale |
| Rendering | billboard with a user-written `SurfaceMaterial` | built-in material (texture, flipbook, soft particles, lit/unlit), stretched billboards, mesh particles, ribbons and trails |
| World | screen-space depth collision, one camera | analytic colliders, force fields, multiple cameras (prism-0cz.47), bounds and culling, LOD |
| Gameplay | `.with_stats()` counters | typed GPU→CPU events (hits, deaths), exposed parameters, attach points |
| Tools | none specific | VFX panel in the inspector, particle picker, timeline scrubbing, live parameter editing, overdraw view |
| Composition | none | multi-emitter systems, timelines, non-particle tracks, `.vfx.ron` |

## 2. Particles (`prism_particles`)

### 2.1 Concepts

| Concept | Meaning |
|---|---|
| **Layout** | The attributes each particle carries. A Rust struct with `#[derive(ParticleLayout)]`, the only new derive of this proposal (§0.1). Generates a WESL struct and decides the GPU memory split. |
| **Module** | The logic: WESL functions `spawn`, `update`, and optional hooks (`on_death`, `on_collide`). A Rust struct with `#[derive(ParticleModule)]`, which is v1's `#[derive(VfxModule)]` renamed and extended (§0.1); it names the layout, the shader and the parameters. |
| **Emitter** | A module plus a spawner, a capacity, a renderer and the opt-in stages (sort, collision, neighbours, events). The unit the GPU simulates. |
| **Instance** | One live use of an emitter in the world (an entity). Instances of the same emitter type share pipelines and dispatches. |
| **Renderer** | How live particles become pixels: billboard, stretched billboard, mesh, ribbon, or custom. Always drawn by a `SurfaceMaterial` (§2.9). |

### 2.2 Layouts

v1's fixed struct stays as the **default layout**, `StdParticle`, so the simplest effect needs no layout at all. A custom layout only lists what it needs:

```rust
#[derive(ParticleLayout, Clone, Copy)]
struct Ember {
    #[particle(position)] pos: Vec3,      // required, exactly one
    #[particle(velocity)] vel: Vec3,
    #[particle(age)]      age: f32,       // required
    #[particle(lifetime)] life: f32,      // required
    #[particle(size)]     size: f32,
    #[particle(color)]    color: Vec4,
    #[particle(rotation)] spin: f32,      // used by billboards and meshes
    heat: f32,                            // free attribute
    #[particle(cold)] seed_offset: u32,   // read rarely: kept out of the hot buffer
}
```

- **Roles** (`position`, `velocity`, `age`, `lifetime`, `size`, `color`, `rotation`, `axis`, `mesh_index`, `frame`, `ribbon_id`, `ribbon_order`) tell the built-in stages what to read. Role checks run at compile time: a sorted emitter with no `position`, or a ribbon renderer with no `ribbon_id`, is a derive or build error with a fix suggestion.
- **Hot/cold split** is automatic. Attributes read by the built-in stages (position, age and lifetime, plus whatever sort and collision need) go into the hot buffer; everything else goes into the cold buffer, written only when it changes. This is the v1 32-byte `ParticleCore` + `ParticleLook` split, generalised. `#[particle(hot)]` and `#[particle(cold)]` override it.
- **The generated WESL** is a normal module: `prism_generated::ember::Ember` with `load(i)` and `store(i, p)` helpers, so user code never sees the split.
- **Limits are checked** against the 8-storage-buffer WebGPU default: the derive counts the buffers each stage needs and reports the stage, the count and the limit, like `GpuType` does today.

### 2.3 Modules

`ParticleModule` is the `VfxModule` derive of v1, renamed and with more attributes. A v1 module keeps compiling through the deprecated alias (§5). The new attributes come from the shared field model that every Prism derive uses, so `#[param]` and `#[texture]` mean here what they mean in `SurfaceMaterial`, and `#[curve]` and `#[gradient]` are the reserved names that this session turns on for this derive.

```rust
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = Ember, shader = "vfx/embers.wesl", capacity = 20_000)]   // v1 spelling: #[vfx(shader = .., capacity = ..)]
struct Embers {
    #[param] lift: f32,
    #[param] turbulence: f32,
    #[curve] size_over_life: ParticleCurve<f32>,       // baked to a GPU table
    #[gradient] color_over_life: ParticleGradient,     // baked to a GPU table
    #[texture] noise: Handle<Image>,              // like SurfaceMaterial textures
}
```

```wesl
// assets/vfx/embers.wesl
import bevy_prism::particles::{SpawnInput, UpdateInput, random, life01};
import bevy_prism::particles::shape::cone;
import bevy_prism::particles::forces::{curl_noise, drag};
import prism_generated::embers::{Ember, params};

fn spawn(in: SpawnInput) -> Ember {
    var p = in.defaults;                                   // origin, at rest, life 1 s
    let s = cone(in.seed, 25.0, 0.2);                      // position + direction
    p.pos = in.world_from_local * s.position;
    p.vel = s.direction * (1.0 + random(in.seed ^ 3u));
    p.life = 1.5 + random(in.seed ^ 7u);
    p.heat = 1.0;
    return p;
}

fn update(in: UpdateInput, p: Ember) -> Ember {
    var q = p;
    q.vel.y += params.lift * in.dt;
    q.vel += curl_noise(q.pos * 0.5, in.time) * params.turbulence * in.dt;
    q.vel = drag(q.vel, 0.8, in.dt);
    q.heat = 1.0 - life01(q);
    q.size = params.size_over_life.sample(life01(q));      // curve lookup
    q.color = params.color_over_life.sample(life01(q));    // gradient lookup
    return q;
}
```

Integration (`pos += vel * dt`), ageing and death stay automatic and run **after** `update()`, as in v1. `#[particles(integrate = false)]` turns them off for modules that do their own integration (Verlet, constraints).

**Curves and gradients** are the single biggest DX gain for artists: the "over life" behaviour of almost every effect is a curve. In Rust they are plain values (`ParticleCurve::linear(..)`, `ParticleCurve::keys([(0.0, 0.2), (0.3, 1.0), (1.0, 0.0)])`, `ParticleGradient::keys([...])`), editable in the inspector with a curve widget, saved to `.vfx.ron`, and baked into a 1D table on the GPU (64 samples by default, `#[curve(samples = 256)]` to change). Changing a curve is a buffer write, never a pipeline rebuild.

**Hooks** are optional functions. The derive looks for them in the WESL module and generates only the stages that exist:

```wesl
// Called once when the particle dies, before its slot is freed.
fn on_death(in: DeathInput, p: Ember) -> DeathAction {
    return emit_event(EmberDied { pos: p.pos, heat: p.heat });   // see §2.8
}

// Called when a collision stage detects a hit (§2.7).
fn on_collide(in: CollideInput, p: Ember) -> Ember {
    var q = p;
    q.life = min(q.life, q.age + 0.2);      // embers die shortly after touching the ground
    return q;
}
```

### 2.4 The block library

`bevy_prism::particles::*` is a WESL library of small, pure, documented functions. Blocks are plain functions, not a framework, so they compose with normal code and become **nodes** in the Phase 6 graph through `/// @node` annotations.

| Module | Blocks |
|---|---|
| `shape` | `point`, `sphere`, `hemisphere`, `cone`, `box_volume`, `box_surface`, `circle`, `torus`, `line`, `mesh_surface` (area-weighted, needs a `#[mesh_sampler]` field, one more attribute of the shared vocabulary), `skinned_mesh_surface` (later) |
| `forces` | `gravity`, `drag`, `linear_drag`, `vortex`, `attractor`, `turbulence`, `curl_noise` (needs prism-0cz.16 `noise` 4D), `wind` (reads world force fields, §2.7) |
| `over_life` | `fade_in_out`, `scale_in_out`, `flipbook_frame(age, fps, frames)` |
| `orient` | `face_velocity`, `align_to_axis`, `spin` |
| `random` | `random`, `random2/3/4`, `random_direction`, `random_in_sphere`, `random_range`, `hash_seed` (all deterministic from the seed) |
| `math` | `remap`, `smooth_damp`, `hsv_to_rgb`, `bevy_prism::scene::math` |

### 2.5 Emission

```rust
Emitter::new(embers)
    .spawn(Spawn::rate(400.0))                                  // per second
    .spawn(Spawn::bursts([(0.0, 200), (0.4, 80)]))              // timed bursts
    .spawn(Spawn::per_meter(30.0))                              // follows the instance's motion: trails, tyre smoke
    .spawn(Spawn::on_death_of("rockets", 160))                  // sub-emitter by name inside a system (§3)
    .spawn(Spawn::on_collision_of("rain", 2))                   // splash where rain hits
```

Several spawners add up. Gameplay can also emit **from the CPU** at arbitrary points, with no entity per hit:

```rust
fn bullet_impacts(mut hits: EventReader<BulletHit>, mut vfx: VfxCommands) {
    for hit in hits.read() {
        // Batched: all impacts this frame go to the GPU as one small upload and one spawn dispatch.
        vfx.emit(&IMPACT_SPARKS, hit.position, hit.normal, 24);
    }
}
```

`emit` writes `(position, normal, count, user u32)` records into a per-type ring buffer that `SpawnInput` exposes as `in.emit_position`, `in.emit_normal` and `in.emit_user`.

### 2.6 Instances, arenas and batching

v1 creates buffers and dispatches per effect entity. That is fine for ten effects and wrong for three hundred hit sparks. The proposed model:

- **One arena per emitter type**: one hot buffer, one cold buffer and one dead list sized to the type's total budget (`budget = 200_000`). Instances get **slices** (`capacity` each) from a free-list allocator. Spawning a one-shot is a slice allocation, with no GPU buffer creation.
- **One instance table per type**: a storage buffer with each live instance's transform, previous transform, parameters, time, spawn counts and slice. Spawn and update run **one dispatch per stage per type**, indexed by `(instance, local index)`.
- **Parameters per instance** live in that table, so two explosions with different colours are still one dispatch.
- **Exhaustion is visible**: when a type's budget is full, new instances wait or steal the oldest slice (`.on_budget_full(Steal | Skip)`), and the inspector shows the type as saturated. Never a silent failure.

Expected outcome: dispatch count per frame stays proportional to the number of **emitter types** on screen, not the number of instances.

### 2.7 World interaction

- **Collision**, opt-in per emitter, with several sources that can be combined:
  - `Collide::Depth`: v1's screen-space collision, now per camera (prism-0cz.47).
  - `Collide::Colliders`: analytic shapes from the world (`ParticleCollider::plane / sphere / box / capsule` components), uploaded once per frame into a shared buffer. Works off screen.
  - `Collide::Sdf(handle)`: a baked 3D distance field for static levels (later).
  - The response is `CollisionResponse { bounce, friction, kill: bool, .. }`, plus the optional `on_collide` hook.
- **Force fields** are world entities that every opted-in emitter reads: `ForceField::wind(dir, strength)`, `::vortex(..)`, `::attractor(..)`, `::turbulence(..)`, with a shape and falloff. The `forces::wind(p.pos)` block samples them. Gameplay moves a helicopter; its downwash `ForceField` pushes smoke, dust and leaves from different effects at once.
- **Neighbours** (`.neighbors(radius)`): a spatial hash grid built per frame with `prism_std` sort and scan. `update()` gets `for_each_neighbor(p.pos, radius)`. This is what flocking, simple SPH fluids, swarms and n-body approximations need, and it is the generalisation of the hand-written grids in `boids` and `fluid`.
- **Bounds and culling**: each instance computes its world AABB on the GPU (a `prism_std` reduction). The CPU reads it with readback latency and frustum-culls the draw. Users can set fixed bounds instead.

### 2.8 Events back to gameplay

Typed, batched GPU→CPU events with the same latency rules as readback (typically 1–3 frames):

```rust
#[derive(GpuType, Clone, Copy)]                     // no derive of its own: any GpuType can be an event
struct RaindropHit { pos: Vec3, speed: f32 }

app.add_particle_event::<RaindropHit>();

fn splash_audio(mut hits: ParticleEvents<RaindropHit>, mut audio: ResMut<SplashMixer>) {
    for hit in hits.read() {
        audio.add_impact(hit.pos, hit.speed);
    }
}
```

On the GPU, `emit_event(RaindropHit { .. })` appends to a bounded buffer (`#[events(capacity = 256)]`). Overflow is counted and reported, not silent. Events that only drive other particles (sub-emitters) never leave the GPU.

### 2.9 Rendering

| Renderer | For | Notes |
|---|---|---|
| `ParticleRender::billboard(mat)` | sparks, smoke, fire | camera-facing quad; per-view facing and sort for multiple cameras |
| `::stretched(mat, factor)` | fast sparks, rain | stretched along the screen-space velocity |
| `::oriented(mat, axis)` | shockwave rings, ground decals | faces a fixed or per-particle axis |
| `::mesh(mesh, mat)` | debris, leaves, shell casings | instanced mesh with `rotation` and `size`; `mesh_index` picks from a list |
| `::ribbon(mat)` | trails, sword swipes, lightning | strips joined by `ribbon_id` + `ribbon_order`; UV along length; width curve |
| `::custom::<M>()` | anything | any `SurfaceMaterial` implementing `ParticleMaterial` (today's `VfxMaterial`) with your own `vertex()` |

A **built-in material**, `StdParticleMaterial`, covers most effects with no WESL at all:

```rust
StdParticleMaterial {
    texture: Some(asset_server.load("vfx/smoke_8x8.png")),
    flipbook: Some(Flipbook { columns: 8, rows: 8, fps: 24.0, blend_frames: true }),
    blend: ParticleBlend::Alpha,           // Additive | Premultiplied | Alpha | Multiply
    lighting: ParticleLighting::Unlit,     // or Lit { wrap: 0.5 } using light@1
    soft_fade_distance: Some(0.3),         // soft particles via bevy_prism::scene depth
    emissive_scale: 4.0,                   // drives bloom
    ..default()
}
```

**Renderers are not a new contract.** A particle renderer reuses `SurfaceMaterial`: the material is an ordinary `#[derive(SurfaceMaterial)]` whose `vertex()` hook is a particle vertex hook, a function from the library that places each particle's quad, stretched quad, mesh or ribbon segment from the particle buffers (`bevy_prism::particles::draw::billboard`, `::stretched`, `::oriented`, `::mesh`, `::ribbon`; `billboard` is v1's `bevy_prism::vfx::draw::billboard`). `surface()` then shades the result and can read the particle through `particle(in)` in WESL, which reads the layout's look attributes. `ParticleMaterial` is a trait the material implements to receive the particle buffers (today's `VfxMaterial::set_instances`), not a derive. So everything from the surface material guide still applies: variants, textures, `light@1`, hot reload and debug views, and `StdParticleMaterial` is simply a `SurfaceMaterial` that Prism ships.

### 2.10 Particles without VFX

`prism_particles` stands on its own. A swarm with neighbours, drawn as meshes, with no VFX system around it:

```rust
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = Agent, shader = "sim/swarm.wesl", capacity = 100_000,
            integrate = true, neighbors(radius = 1.5))]
struct Swarm { #[param] cohesion: f32, #[param] separation: f32, #[param] align: f32 }

commands.spawn((
    Emitter::new(swarms.add(Swarm { cohesion: 0.6, separation: 1.2, align: 0.8 }))
        .spawn(Spawn::burst(100_000))
        .lifetime(ParticleLifetime::Immortal)          // no ageing, no death
        .render(ParticleRender::mesh(fish_mesh, fish_material)),
    Transform::default(),
));
```

This is also the natural home for the author's n-body experiments: an immortal emitter, a custom integrator, and either all-pairs tiles (a hand-written `Kernel` stage that reads the hot buffer: the "contract not enough, drop down to `Kernel`" path of the [contracts guide](guide/contracts.md)) or the neighbour grid.

## 3. VFX systems (`prism_vfx`)

### 3.1 Concepts

| Concept | Meaning |
|---|---|
| **VFX system** | An asset (`Vfx`, from code or `.vfx.ron`) that composes emitters and tracks with a duration and looping rule. No derive: it is data that names existing modules and materials. |
| **Track** | Something that happens over time: an emitter's spawn window, a light flash, a mesh flash, a decal, a post-process pulse, a camera shake, a gameplay event. |
| **Parameter** | A named, typed input of the system (`color`, `scale`, `intensity`, `direction`) bound by gameplay per instance and routed to emitters and tracks. |
| **VFX instance** | `VfxPlayer` component on an entity: plays a system, owns the emitter instances it spawned, and reports its state. A plain component, no derive. |

### 3.2 Playing effects from gameplay

```rust
// Fire and forget: plays once, despawns itself when every particle has died.
commands.play_vfx(vfx.explosion.clone(), Transform::from_translation(pos))
    .with_param("color", LinearRgba::rgb(1.0, 0.4, 0.1))
    .with_param("scale", 2.0);

// Attached: follows the ship's exhaust socket; stops gracefully when the engine turns off.
let exhaust = commands.spawn((
    VfxPlayer::new(vfx.engine_trail.clone()).looping(),
    ChildOf(ship),
    Transform::from_xyz(0.0, 0.0, -2.0),
)).id();

fn engine_off(mut players: Query<&mut VfxPlayer>) {
    for mut p in &mut players {
        p.stop(StopMode::Graceful);   // no new spawns; despawns when the last particle dies
        // StopMode::Immediate clears all particles this frame
    }
}

// Typed parameters (optional; strings work too): a plain struct the game writes and
// implements `VfxParams` for by hand. A system's parameter list is data, so there is
// nothing for a derive to own.
player.params_mut::<ExplosionParams>().intensity = 3.0;
```

`VfxPlayer` exposes `state()` (`Prewarming | Playing | Stopping | Finished`), `time()`, `set_time_scale()`, `pause()`, `restart()` and `seek(t)` (for cutscenes and the inspector). `Finished` is detected without a GPU round trip when every emitter has a bounded lifetime (`stop time + max life`), and by readback otherwise.

### 3.3 `.vfx.ron`

A composite explosion, written as data. It has no derive: `.vfx.ron` is an asset format over existing pieces. Every field is optional with sensible defaults; `type:` names Rust modules exactly like `.mat.ron` does, through the schema impl that `#[derive(ParticleModule)]` generates for its `#[param]`, `#[texture]`, `#[curve]` and `#[gradient]` fields (as `#[derive(SurfaceMaterial)]` does for `.mat.ron`):

```ron
// assets/vfx/explosion.vfx.ron
Vfx(
    duration: 2.5,
    looping: false,
    params: {
        "color":     Color((1.0, 0.45, 0.1, 1.0)),
        "scale":     Float(1.0),
        "intensity": Float(1.0),
    },
    emitters: {
        "flash": (
            module: (type: "StdModule", params: (size_over_life: Keys([(0.0, 0.0), (0.1, 6.0), (0.3, 0.0)]))),
            spawn: [Burst(at: 0.0, count: 1)],
            render: Billboard(material: "vfx/flash.mat.ron"),
            bind: { "color": "color", "size_scale": "scale" },
        ),
        "sparks": (
            module: (type: "Sparks", params: (speed: 14.0, gravity: 9.8, drag: 0.6)),
            capacity: 2000,
            spawn: [Burst(at: 0.02, count: 600)],
            collide: [Depth, Colliders],
            response: (bounce: 0.35, friction: 0.25),
            render: Stretched(material: "vfx/spark.mat.ron", factor: 0.04),
            bind: { "speed": "scale" },
        ),
        "smoke": (
            module: (type: "Smoke", parent: "vfx/smoke_base.vfx-module.ron"),
            spawn: [Rate(at: 0.05, until: 0.6, per_second: 120.0)],
            sort: BackToFront,
            render: Billboard(material: "vfx/smoke.mat.ron"),
        ),
        "debris": (
            module: (type: "Debris"),
            spawn: [Burst(at: 0.0, count: 40)],
            collide: [Colliders],
            render: Mesh(meshes: ["models/rocks.glb#Mesh0", "models/rocks.glb#Mesh1"], material: "materials/rock.mat.ron"),
            events: ["DebrisLanded"],
        ),
    },
    tracks: [
        Light(at: 0.0, color: Param("color"), intensity: Keys([(0.0, 0.0), (0.03, 80000.0), (0.5, 0.0)]), radius: 12.0),
        CameraShake(at: 0.0, amplitude: 0.4, duration: 0.35),
        PostPulse(at: 0.0, effect: "post/heat_haze", weight: Keys([(0.0, 1.0), (0.8, 0.0)])),
        Decal(at: 0.1, material: "vfx/scorch.mat.ron", size: 3.0),
        Event(at: 0.0, name: "ExplosionStarted"),
    ],
    lod: (cull_distance: 120.0, reduce_from: 40.0, min_spawn_scale: 0.25),
)
```

- **Hot reload** of a `.vfx.ron` keeps live particles when layouts did not change (only spawn schedules, parameters, curves or tracks changed) and restarts the instance otherwise. The same rules table as materials, in the guide.
- **Save-back** from the inspector reuses `prism_asset`'s span-preserving writer: only the changed values are rewritten and comments survive.
- **Inheritance** (`parent:`) works like `.mat.ron`, so a studio can keep `smoke_base` and derive variants.

### 3.4 The same system in code

`.vfx.ron` is optional. The builder produces the same `Vfx` asset, so tests and procedural effects do not need files:

```rust
let explosion = Vfx::new()
    .duration(2.5)
    .param("color", LinearRgba::rgb(1.0, 0.45, 0.1))
    .param("scale", 1.0)
    .emitter("sparks", Emitter::new(sparks).capacity(2000)
        .spawn(Spawn::burst_at(0.02, 600))
        .collide([Collide::Depth, Collide::Colliders])
        .render(ParticleRender::stretched(spark_mat, 0.04))
        .bind("speed", "scale"))
    .emitter("smoke", Emitter::new(smoke)
        .spawn(Spawn::rate(120.0).window(0.05, 0.6))
        .sort(Sort::BackToFront)
        .render(ParticleRender::billboard(smoke_mat)))
    .track(Track::light(Keys::new([(0.0, 0.0), (0.03, 80_000.0), (0.5, 0.0)])).color_param("color"))
    .track(Track::camera_shake(0.4, 0.35));
let handle = vfx_assets.add(explosion);
```

### 3.5 Non-particle tracks

Tracks reuse what Prism and Bevy already have, so they add no new rendering paths and no derive:

| Track | Built on |
|---|---|
| `Light` | a pooled `PointLight`/`SpotLight` with intensity and colour curves |
| `MeshFlash` | a pooled mesh with a `SurfaceMaterial` whose params follow curves (shockwave sphere, muzzle flash) |
| `Decal` | Bevy's decals today; a `SurfaceMaterial` with the decal attribute when prism-0cz.8 lands (decals are an attribute, not a derive: [D8](decisions.md#d8--when-a-new-derive-is-justified)) |
| `PostPulse` | a `PostProcessMaterial` weight curve (heat haze, chromatic hit) |
| `CameraShake` | an event with amplitude and decay; a tiny default system applies it to the active camera, replaceable by the game's own |
| `Event` | a typed Bevy event at time `t`, for audio and gameplay |

### 3.6 LOD and scalability

- Per instance: `cull_distance`, `reduce_from` (spawn rate scales down linearly to `min_spawn_scale`), and an optional screen-size threshold.
- Global: `VfxQuality { spawn_scale, max_sorted, collision: bool, soft_particles: bool }` as a resource, so a settings menu can trade quality for frame time in one place.
- Budgets per emitter type (§2.6) are the hard cap.

## 4. DX: tools, errors and tests

### 4.1 Inspector: a VFX panel

- **Systems and instances**: every live `VfxPlayer`, its state and time, alive particles per emitter, budget use per type, and GPU time per stage (spawn, update, collide, sort, draw).
- **Timeline**: scrub, pause, step one frame, restart, loop a range. All instances of the selected system follow it, so an artist can iterate on one moment of an explosion.
- **Live editing**: parameters, curves (curve and gradient widgets), spawn schedules and renderer settings, with "Save" (save-back to `.vfx.ron`) or "Save as" for code-built systems, like the Materials panel.
- **Solo and mute** per emitter and per track.
- **Particle picker**: click a particle in the viewport (the pixel inspector's ID buffer, extended to particle draws) to freeze it and read all its attributes, its slice and its instance. Combined with the thread inspector, this debugs `update()` on the exact particle that misbehaves.
- **View modes**: overdraw (additive count of particle fragments per pixel), particle-only, and the existing NaN/Inf detector extended to particle attributes. A NaN position turns the particle magenta and the panel names the attribute.

### 4.2 Errors

- Derive errors with spans: a missing required role, a role on the wrong type, a renderer that needs an attribute the layout lacks, too many storage buffers in one stage.
- WESL errors mapped to `file:line` through the existing shader gate; a broken module keeps the last good version running (same as materials) and the inspector shows the error.
- Runtime problems are reported once, with the emitter name: budget full, event buffer overflow, a sub-emitter whose parent is in another system, collision requested on a camera without depth prepass.

### 4.3 Tests

```rust
#[test]
fn embers_rise_and_die() {
    let mut sim = prism_test::ParticleSim::new::<Embers>(Embers::default())
        .seed(42)
        .spawn(Spawn::burst(1000));
    sim.run_seconds(1.0, 60.0);                       // fixed 60 Hz steps, headless
    let p = sim.read::<Ember>();                      // all live particles
    assert!(p.iter().all(|e| e.vel.y > 0.0));
    sim.run_seconds(3.0, 60.0);
    assert_eq!(sim.stats().alive, 0);
}

#[prism_test]
fn explosion_frame_golden(ctx: &mut PreviewCtx) {
    ctx.play_vfx("vfx/explosion.vfx.ron").seek(0.15).seed(7);
    ctx.assert_golden("explosion_t015", Tolerance::exact());
}
```

Same seed + same `dt` sequence = bit-identical particles on the same adapter. Goldens use the same per-adapter folders as the rest of Prism.

### 4.4 Performance targets (M4 Pro, release)

| Scenario | Target |
|---|---|
| 1M particles, sorted, depth collision (`particles`) | ≤ v0.5.0 (3.68 ms GPU) |
| 300 instances of a 64-particle hit spark | ≤ 6 dispatches per frame for the type; ≤ 0.3 ms GPU |
| `play_vfx` one-shot in steady state | 0 GPU buffer creations, 0 pipeline compilations |
| Empty frame (systems loaded, nothing alive) | ≤ 0.02 ms CPU, 0 dispatches |
| Editing a curve or parameter live | 0 pipeline rebuilds |

## 5. Migration from v1

- `VfxModule` → `ParticleModule`: the same derive, renamed and extended, with `layout = StdParticle` by default. `VfxModule` (the trait and the derive) stays as a **deprecated alias for one release**, and `#[vfx(..)]` stays accepted as the old spelling of `#[particles(..)]`, so v1 modules keep compiling and only gain a deprecation note. `ParticleEffect` stays for one release as a thin wrapper around a one-emitter `VfxPlayer`, with deprecation notes.
- `VfxMaterial` → `ParticleMaterial` (same shape, same `SurfaceMaterial` underneath; `VfxMaterial` stays as a deprecated alias for the same release).
- WESL: `bevy_prism::vfx::*` keeps working as re-exports of `bevy_prism::particles::*` for one release.
- **Removed in 0.7 (prism-3xc.20):** `VfxModule` (derive, `#[vfx(..)]`, trait), `VfxMaterial`, `VfxInfo`, the `Curve` and `Gradient` aliases, and the WESL helper wrappers and `bevy_prism::vfx::draw` alias. `ParticleEffect` and the plain `Vfx*` aliases stay (prism-3xc.23).
- The `vfx` and `particles` examples are ported in the first wave and keep their PASS checks and the 3.68 ms budget.

## 6. Examples to ship

| Example | Shows |
|---|---|
| `vfx_basics` | `play_vfx` one-shot, attached looping effect, graceful stop, `StdParticleMaterial` with flipbook, no WESL |
| `vfx_explosion` | the `.vfx.ron` above: emitters, tracks, params, hot reload, inspector timeline |
| `vfx_impacts` | `VfxCommands::emit` from gameplay, 300 simultaneous impacts, batching numbers on screen |
| `vfx_trails` | ribbons: sword swipe and per-meter tyre smoke |
| `vfx_weather` | rain with stretched billboards, collision events → splashes (GPU) and audio (CPU), wind force field |
| `swarm` | particles without VFX: neighbours, mesh renderer, 100k agents |
| `vfx` / `particles` | v1 examples ported, same checks |

## 7. Implementation plan (as sessions)

Each session follows the usual method (one agent at a time, small commits, full gate, deviations section, local tag). Sizes are rough.

| Session | Content | Depends on | Size |
|---|---|---|---|
| **V1 Core DX** | `prism_particles` crate split, `ParticleLayout` (roles, hot/cold split; the only new derive), `ParticleModule` (`VfxModule` renamed and extended, `VfxModule` kept as a deprecated alias), curves and gradients (the `#[curve]`/`#[gradient]` attributes of the shared field model, enabled for this derive), block library (shape, forces, over_life, orient, random), `StdParticleMaterial` (texture, flipbook, blend, soft fade), port of `vfx`/`particles` | prism-0cz.16 (noise 4D, for `curl_noise`); prism-3xc.14 (shared field model, done) | L |
| **V2 Instances** | arena allocator and per-type batching, `VfxPlayer` lifecycle (one-shot, looping, graceful stop, prewarm, time scale), `VfxCommands::emit`, bounds and culling, `vfx_impacts` | V1 | L |
| **V3 Renderers** | stretched, oriented, mesh, ribbons (`ribbon_id`/`ribbon_order`, width curve) as particle vertex hooks for `SurfaceMaterial` (no new derive), lit particles (cheap ambient + one directional by default, `light@1` opt-in; see §9.1), multiple cameras (absorbs prism-0cz.47), `vfx_trails` | V1, V2 | L |
| **V4 Systems** | `Vfx` asset and builder, `.vfx.ron` with inheritance (no derive), hot reload rules, tracks (light, mesh flash, decal, post pulse, camera shake, event), parameters and binding, LOD and `VfxQuality`, `vfx_explosion` | V2, V3 | L |
| **V5 World** | analytic colliders, force fields, `on_collide`/`on_death` hooks, typed GPU→CPU events, neighbours grid, `vfx_weather`, `swarm` | V2 | M–L |
| **V6 Tools** | VFX inspector panel (timeline, live curves, solo/mute, save-back), particle picker, overdraw view, NaN on attributes, `prism_test::ParticleSim` | V4 (and v0.5.1 sessions 1–3) | M |

**Where it fits.** The tools session (V6) needs the v0.5.1 inspector, data and debug sessions. The particle and VFX modules are exactly what the Phase 6 shader graph will want to generate, so doing VFX before the graph means the graph gets a richer, stable target. Suggested order:

1. v0.5.0 closing session.
2. v0.5.1 sessions 1–3 (inspector, materials as data, debug tools).
3. **VFX and particles sessions V1–V6 → v0.6.0 "VFX & particles"**, absorbing prism-0cz.16, prism-0cz.47 and the VFX parts of prism-0cz.46.
4. v0.5.1 sessions 4–5 (lighting/post, 2D extras) where still relevant, or folded into later work.
5. Shader graph → v0.7.0; publishing → Phase 7.

## 8. Risks

| Risk | Mitigation |
|---|---|
| Batching across instances makes `update()` code harder to reason about (instance index, slice offset) | The generated wrapper hides it: user code sees one particle and its instance's params, never the arena |
| Storage-buffer limit (8) with hot/cold, events, neighbours and colliders | per-stage buffer accounting in the derive; neighbours and colliders in their own stages; packing small tables into one buffer |
| Ribbons need ordering and stable links across deaths | ribbons get their own compaction stage keyed by `(ribbon_id, ribbon_order)`; v1 of ribbons supports emitter-ordered trails only |
| GPU→CPU latency confuses gameplay (events arrive 1–3 frames late) | documented in the guide, frame number in every event, and the `Finished` state avoids readback when lifetimes are bounded |
| Scope creep (this is a phase, not a session) | V1–V2 alone already give the main DX win; V3–V6 can ship incrementally as v0.6.0-rc tags |
| Bevy API churn (decals, lights, cameras) | tracks only use public Bevy components; anything internal goes through `prism_bevy_compat` |

## 9. Open questions for the author

1. **Crate split**: `prism_particles` + `prism_vfx` (proposed), or one `prism_vfx` crate with `particles` and `systems` modules?
2. **Placement**: VFX as v0.6.0 before the shader graph (proposed), or after it?
3. **`.vfx.ron` in V4**, or code-only systems first and the file format after the inspector panel exists?
4. **Lit particles**: through `light@1` (costly but consistent) or a cheap per-emitter ambient + one directional term by default?
5. **Neighbours** (swarms, simple fluids) inside this phase (V5), or a later "simulation" session?
6. **Audio**: only `Event` tracks that the game maps to sounds (proposed), or a direct `Sound` track using `bevy_audio`?

### 9.1 Answers (2026-12-01)

The author accepted the proposed answers:

1. **Two crates**: `prism_particles` (simulation primitive) and `prism_vfx` (systems and lifecycle).
2. **Placement**: VFX and particles are **v0.6.0**, before the shader graph, which moves to **v0.7.0**.
3. **`.vfx.ron` in V4**, together with `VfxPlayer` and the tracks.
4. **Lit particles**: cheap by default (per-emitter ambient plus one directional term); `light@1` is opt-in per material, delivered in V3.
5. **Neighbours grid in V5** (World).
6. **Audio**: `Event` tracks only; the game maps them to sounds. No `Sound` track.

v0.5.1 shipped after its sessions 1–3 and the API consolidation (session 3.5); sessions 4–5 moved to v0.5.2. prism-0cz.16 (4D noise) is done inside V1, and prism-0cz.47 inside V3.

## Deviations (V1)

Session V1 (prism-9g0.2, with prism-0cz.16) as built, against the text above. Everything left out has a bead under milestone prism-9g0.1 or under the session that owns it (V2 to V5), listed at the end.

**Crates and names**

- `prism_particles` holds the simulation primitive (buffers, the generated simulation kernel, depth collision, compact, sort, the instance gather, layouts, modules, curves, the block library, `StdParticleMaterial`) behind a pool API (`create_pool`, `queue_step`) that something else drives. `prism_vfx` keeps the emitter layer, which is **`ParticleEffect` as in v1** (spawn rate, burst, sub-emitter, render, sort, collision, stats), and re-exports `prism_particles` whole. The proposal's `Emitter` / `Spawn` builders are not in V1 (they belong with the arena of V2; prism-9g0.14), so `ParticleEffect` is not yet a deprecated wrapper.
- Engine types were renamed `Particle*` (`ParticleSort`, `ParticleCollision`, `ParticleRender`, `ParticleBuffers`, `ParticleCollide`, `ParticleSystems`, `ParticleMaterial`); the v1 names `VfxSort`, `VfxCollision`, `VfxRender`, `VfxBuffers`, `VfxCollide` and `VfxSystems` are type aliases in `prism_vfx` (not deprecated: `ParticleEffect` still speaks them). `VfxModule` (derive, `#[vfx(..)]` spelling, trait), `VfxMaterial` and `VfxInfo` are deprecated aliases, checked by a `compile_fail` doctest that denies the warning. The derive is deprecated with `#[deprecated]` on the proc macro, which fires at the use site. Removal is prism-3xc.20.
- `bevy_prism::particles` is `prism_particles` and `bevy_prism::vfx` is `prism_vfx` (which re-exports the first); both are in `__private` for the derives.
- WESL: `bevy_prism::vfx` is now **generated** from the standard layout (`bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01}`) plus wrappers of the v1 helpers, so v1 modules compile unchanged (the `vfx` and `particles` scripts pass with the old API and with the new one). The block library is `bevy_prism::particles::{random, math, shape, forces, over_life, orient, draw, types}`. `bevy_prism::vfx::types` moved to `bevy_prism::particles::types`.

**`ParticleLayout`**

- The hot buffer is the fixed 32-byte `ParticleCore` (position, age, velocity, lifetime), the cold buffer is the layout's generated struct with the header `color`, `size`, `rotation` (defaults when the layout has no such role) followed by the custom fields. The split is automatic, but `#[particle(hot)]` is rejected (prism-9g0.9) and `#[particle(cold)]` is only accepted as a no-op on non-core fields. A layout with no `velocity` is valid (no integration); `collide = Depth` on one is a compile error.
- Roles of V1: `position`, `velocity`, `age`, `lifetime`, `size`, `color`, `rotation`. `axis`, `mesh_index`, `frame`, `ribbon_id` and `ribbon_order` are rejected with a pointer to V3 (prism-9g0.13).
- `StdParticle` is a type alias of `Particle`, which is also the canonical event particle. It gained `rotation`, which fits in the old padding (80 bytes, same offsets).
- WESL has no generics, so `SpawnInput` and `UpdateInput` are generated **per layout** in the layout's module (`prism_generated::<layout>`), not in `bevy_prism::particles`; `SpawnInput.particle` is the default particle (v1's name; the proposal's `in.defaults` is not used); `life01(p)` is generated there too. The blocks take plain vectors and scalars.
- A sub-emitter child reads `in.parent` as the standard particle whatever the parent's layout; custom attributes are not forwarded (prism-9g0.16, with the typed events of V5).
- The name of a layout and a module must differ (both publish `prism_generated::<name>`): a registration panic says so. The cold struct is published as `prism_generated::<name>_cold`.

**`ParticleModule`, curves and gradients**

- `#[param]`, `#[curve]` and `#[gradient]` are accepted; `#[texture]` is not (prism-9g0.8: the simulation kernel has a fixed binding list). `#[particles(..)]` takes `layout`, `shader`, `capacity`, `collide`, `name` and `integrate`; `integrate = false` turns off only the position integration (ageing and death stay automatic, unlike the sentence of §2.3).
- **Representation of curves and gradients:** a fixed table of 64 samples in the params **uniform** (`array<vec4<f32>, 16>` for a curve, `array<vec4<f32>, 64>` for a gradient), not a texture or a storage buffer: the simulation kernel already uses the 8 storage buffers the WebGPU default allows, and a uniform array needs no binding. `#[curve(samples = N)]` is rejected (prism-9g0.10). The sampling is a generated WESL function per field, `<field>(t)`, in `prism_generated::<module>` (WESL has no methods, so not `params.size_over_life.sample(t)`), built on `over_life::lut_coord`.
- `Curve<f32>` only (the type parameter is there for later), plus `Interpolation::{Linear, Smooth}`.
- **`Curve` and `Gradient` are not in the prelude**: `bevy::prelude` exports its own `Curve` trait and two glob imports of one name are ambiguous. Users write `use bevy_prism::particles::{Curve, Gradient};` (prism-9g0.17 revisits the names).
- The shared field model's allow-list enables the two attributes on `ParticleModule` only; the other derives keep "`#[curve]` is not supported yet on X".
- No schema impl for `.vfx.ron` and the inspector yet (prism-9g0.15, V4).

**Block library**

- Signatures settled in V1 (all pure, checked against CPU references on the GPU: `tests/blocks.rs`): `shape::{point, sphere(seed, radius, thickness), hemisphere, cone(seed, angle_deg, radius), box_volume, box_surface, circle, disc, torus, line}` returning `ShapeSample { position, direction }` in local space; `forces::{gravity, drag (exponential), linear_drag, vortex, attractor (Plummer softening), turbulence, curl_noise}`; `over_life::{fade_in_out, scale_in_out, flipbook_frame, flipbook_frame_over_life, lut_coord, curve_sample, gradient_sample}`; `orient::{spin, face_velocity, align_to_axis, face_velocity_quat}`; `random::{random, random_range, random2/3/4 (components in [-1, 1]), random_direction, random_in_sphere, random_in_disc, hash_seed}`; `math::{remap, remap_clamped, saturate, smooth_damp (exponential, frame-rate independent), smooth_damp3, hsv_to_rgb, rotate_around_axis}`.
- Not in V1: `mesh_surface` and the `#[mesh_sampler]` field (prism-9g0.11), `skinned_mesh_surface`, `wind` (needs the force fields of V5; prism-9g0.12). `smooth_damp` is exponential smoothing, not Unity's critically damped spring.
- `target` is a reserved word in WESL: parameters are named `goal`.
- `bevy_prism::noise::{perlin4, simplex4}` (+ `cell_hash4`, `cell_grad4`) and `bevy_prism::random::pcg4d` (prism-0cz.16): max error against the CPU reference 6e-7 and 3e-6, `pcg4d` bit-identical.

**`StdParticleMaterial`**

- Built with `with_texture`, `with_flipbook(Flipbook { columns, rows, fps, blend_frames })`, `with_blend(Blend)` (the existing `prism_material::Blend`: `AlphaBlend`, `Additive`, `Premultiplied`, `Multiply`, not a new `ParticleBlend`), `with_soft_fade(meters)`, `with_emissive_scale`, `with_tint`: the derive needs GPU-shaped fields, so the proposal's struct literal with `Option<Flipbook>` is replaced by builder methods. `fps = 0` plays the flipbook once over the life.
- **Unlit only**: lighting stays cheap by default as decided in §9.1; the ambient plus one directional term, and `light@1` as an opt-in, are the V3 row of §7.
- It needs the per-particle rotation, life and age, so `ParticleMaterial` gained `const EXTRAS` and `set_extras`: the pool writes a `vec4` per drawn particle `(rotation, life01, age, id bits)` **only** for materials that ask, so `particles` (1M, custom `Spark`) pays nothing. The gather kernel reads the cold buffer as `vec4`s with the layout's stride.
- `PrismParticlesPlugin` registers it when `PrismMaterialPlugin` is present. Its shader ships embedded (`embedded://prism_particles/std_particle.wesl`), which needed `prism_material::codegen::user_module_path` to map `embedded://` paths to their module path (a one-line, additive change).

**Performance (§4.4 target "1M particles, sorted, depth collision <= v0.5.0 (3.68 ms)")**

`PRISM_GPU_TIMINGS=1 PRISM_EXIT_AFTER=600` on `particles` (release, M4 Pro, today): V1 3.88 to 3.90 ms (three runs), the v0.5.1 commit df5e9ef built next to it **3.88 to 3.89 ms**, and the V1 engine with v0.5.1's fountain module 3.88 to 3.91 ms. So there is no regression; the 3.68 ms figure of the v0.5.0 notes does not reproduce on today's machine state for either commit (the documents keep it as the historical number).

**Examples and tests**

- `vfx` and `particles` use the new names and keep their scripts and numbers (the `vfx` rate x time error is 0, the sub-emitter exact, 0 inversions; `particles` 0 tunnelling). `vfx` gained a smoke plume (curl noise, `StdParticleMaterial` with a flipbook generated in code, soft depth fade) and a check that it fills up; the grinder, fireworks and fountain use the blocks, gradients and curves. All art is original (procedural). Screenshots in `docs/img/v0.6.0/`.
- `prism_test::ParticleSim` (§4.3) is V6; the V1 tests drive the pool directly (`prism_particles/tests/pool.rs`) and `ParticleEffect` (`prism_vfx/tests/layout.rs`).

**Follow-up beads** (milestone prism-9g0.1 unless noted): prism-9g0.8 `#[texture]` on modules; prism-9g0.9 `#[particle(hot)]`; prism-9g0.10 `#[curve(samples = N)]` and other value types; prism-9g0.11 `mesh_surface` and `#[mesh_sampler]` (home: V3); prism-9g0.12 `wind` (V5); prism-9g0.13 renderer roles (V3); prism-9g0.14 `Emitter` / `Spawn` builders (V2); prism-9g0.15 module schema for `.vfx.ron` and the inspector (V4); prism-9g0.16 custom attributes through sub-emitter events (V5); prism-9g0.17 the `Curve` / `Gradient` names; prism-3xc.20 removal of the deprecated v1 names. Lit particles, the stretched/oriented/mesh/ribbon renderers and multiple cameras were never in V1: they are the V3 bead (prism-9g0.4).

## Deviations (V2)

Session V2 (prism-9g0.3, with prism-9g0.14) as built, against the text above. Everything left out has a bead under milestone prism-9g0.1 or under the session that owns it, listed at the end. Guide: [`docs/guide/vfx.md`](guide/vfx.md) sections 13 to 17.

**The model: types, instances, sets**

- `Emitter` is a **definition**, not an entity component: `Emitter::new(module)` with the builders of §2.5 (`capacity`, `budget`, `emit_slices`, `on_budget_full`, `spawn`, `render`, `sort`, `collision`, `with_stats`, `seed`, plus `max_lifetime`, `bounds`, `simulate_when_culled` and `max_emits_per_frame`, which the proposal does not name). It becomes a **type** with `ParticleTypes::define(&TYPE, emitter)`, where `TYPE` is an `EmitterType::new("name")` (a `const` hash: a `static` works, and `vfx.emit(&IMPACT_SPARKS, ..)` reads as in §2.5), or inline in an `EmitterSet` (a derived type per (set, name)). The proposal's `commands.spawn((Emitter::new(..), Transform))` (§2.10, particles without VFX) is not built: prism-9g0.26 (V5, with the swarm example).
- `ParticleTypes` (a resource) is the public arena API of `prism_particles` (`define`, `start`, `set_input`, `report`, `release`, `emit`, `counters`, ...): `prism_vfx`'s `VfxPlayer` and `ParticleEffect` are two owners of it, and `crates/prism_particles/tests/arena.rs` is a third without `prism_vfx`. The V1 pool API (`create_pool`, `queue_step`, `PoolSpec`, `StepSpec`) is gone (it was never published).
- `Spawn::{rate, bursts, burst, burst_at, per_meter, on_death_of}` plus `.window(start, end)`; several add up. `Spawn` is **not in the prelude** (`bevy::prelude` has its own `Spawn`, like `Curve`): `use bevy_prism::particles::Spawn`. `Spawn::on_collision_of` is not built (it needs collision events: prism-9g0.25, V5). `on_death_of` names an emitter **inside an `EmitterSet`**, which is where names exist.
- `ParticleEffect` is a deprecated thin wrapper (§5): one private type (budget = the module's `capacity`, one slice) and one instance per entity, with its spawn accumulator, sub-emitter link, `ParticleEffectStats`, `VfxRuntime` and `ParticleBuffers` kept. It does not batch. Removal with prism-3xc.20.

**The arena (§2.6)**

- One hot buffer, one cold buffer and one dead list per type, cut into **slices** of `stride` slots (`capacity` rounded up: a power of two from 16 to 256, a multiple of 256 above, so a workgroup of 256 holds whole slices). The dead list is one buffer with **one segment per slice**; each frame's update rebuilds every instance's segment with one atomic per slice per workgroup. A slice's row in the instance table is its index; the table is 240 bytes per instance (transform, previous transform, four `vec4` parameters, sub-emitter links, clock, step, frame, seed, flags, `user`) and grows by powers of two up to `MAX_ROWS` (4096 slices; a larger budget is clamped and logged).
- **Update runs before spawn** now (V1: spawn, then update). It needs no reset stage (a new tenant's slice is cleared by the first update: `RESET`), the spawns use the slots freed in the same frame, and children spawned from events use the same cursor. The first update of a spawned particle is therefore one frame later than in V1.
- Spawns are **requests** `(instance, first thread, count, position, normal, user, t0, t1)` in one buffer per type, sorted by `first`: **one spawn dispatch** serves every rate, burst, per-meter and emit of the frame (each thread binary-searches its request). Rates and bursts are computed on the CPU from the instance's clock (the previous clock is remembered, so a skipped frame catches up; at most 0.1 s per frame), per-meter from the previous and current transform. Owner-requested spawns (`InstanceInput::extra_spawns`) accumulate until a frame is recorded.
- **Sub-emitters** route through the instance table: a parent row stores the child row for each of up to four child types, a death event carries them, and the child type's events phase spawns into that child instance. A tiny kernel turns the parent's event count into dispatch arguments and into the child's counters. The simulation kernel keeps its **8 storage buffers** (`events` is the parent's buffer in the events phase); the gather kernel is also at 8; both limits are checked by a unit test. Compaction and the update cover the arena's high-water mark of slots (not only live slices); an indirect update is a follow-up (prism-9g0.29).
- **Stats**: the inversions of the draw order are counted by the **gather kernel** and the drawn count by a one-thread kernel, instead of V1's pass over all the keys (which, with the arena's dispatch layout, measured 0.35 ms on the 1M example: the pass overlapped the gather and was charged for its wait).
- **Readback** of a type's counters (a `CpuMirror`, one command buffer per frame) exists only for a type somebody reads: a named type, `with_stats`, or an emitter without `max_lifetime` in a player. The v1 path with ~46 live effects exceeds Metal's 4096 outstanding command buffers (the device is lost), which `vfx_impacts` documents; packing all mirrors into one copy is prism-9g0.32.
- Exhaustion is visible through `ParticleDiagnostics` and a `warn!` per episode, not through the inspector (prism-9g0.27, V6). `Steal` applies to instances; emits that find no free slot are dropped and counted, never stolen. The 1M `particles` fountain fills its budget on purpose, so it now logs that (V1 dropped those spawns silently).

**`VfxCommands::emit` (§2.5) and `VfxPlayer` (§3.2)**

- `emit` writes records into a per-frame buffer (a ring in the sense that records are consumed in the frame they are written; the whole buffer is uploaded when there are records, and it grows by powers of two), spread over the type's `emit_slices`; `emit_user` carries the `u32`. `SpawnInput` gained `emit_position`, `emit_normal`, `emit_user`, `spawn_t` and `instance`; `UpdateInput` gained `instance`, and `in.time` is the instance's clock. Emitted particles are never culled.
- `VfxPlayer` plays an `EmitterSet` (V2's shape of a system; V4's `Vfx` slots in through the `#[non_exhaustive]` `VfxSource`, documented in the guide). `play_vfx` despawns on `Finished`; a plain `VfxPlayer` does not unless `.despawn_when_finished()` (an entity may be more than the effect). Named parameters are four raw `vec4`s (`with_params`, `in.instance.params`): names are V4 (prism-9g0.30).
- **Prewarm** is not instantaneous: the first seconds run as hidden steps of up to 0.1 s per frame (state `Prewarming`), and a step only counts when the arena processed it (so a prewarm does not skip over the frames in which the shaders compile). **`seek(t)`** restarts when `t` is in the past and fast-forwards the same way; a frame-exact seek is prism-9g0.31.
- **`Finished`** without readback when every emitter on a chain declares `max_lifetime` (stop time + the chain's longest life + two frames); by readback otherwise (the instance's live count is 0 in a frame at or after its last spawn and its parent's end). With declared lifetimes a culled, unsimulated instance does not hold a player up (the player's clock is its own); with the readback path it does, until it is seen again.

**Bounds and culling (§2.7)**

- CPU-side: a sphere around the instance's path over the last `max_lifetime` seconds, grown by the declared radius or `speed x max_lifetime`, tested against the frustums of the active cameras that can see layer 0. Not the GPU AABB reduction of the proposal (prism-9g0.28). Culled instances are not drawn (their slots fail the compaction flag); `simulate_when_culled(false)` also stops their simulation and spawning (the owner's clock keeps running).

**Performance (§4.4)**

- `particles` (1M, sorted, collision; `PRISM_GPU_TIMINGS=1`, release, M4 Pro): 3.75 to 3.81 ms in this session's final runs, against 3.88 to 3.90 ms for V1 measured alternately on the same machine state (the first arena build measured 4.17 ms with V1's stats pass; moving the inversion count into the gather kernel fixed it).
- 300 one-shots of a 64-particle type (`vfx_impacts`, `PRISM_IMPACTS_BENCH`): **11 dispatches per frame** (10 unsorted) and 0.12 ms of GPU for 322 live one-shots, against 246 dispatches for 6 `ParticleEffect`s, 615 for 15, 902 for 22 (and a lost device from ~46). The proposal's target of 6 dispatches per type is not met (Compact is 6 of them; prism-9g0.29): the count is constant in the instances, which is the point. An empty frame (types defined, nothing alive) records no dispatch.
- The GPU node timer holds 256 passes, so the v1 GPU times beyond ~250 dispatches in the guide are a floor. `PRISM_GPU_TIMINGS_NODES=1` (new) prints each node's mean time.

**Examples and tests**

- `vfx_impacts` (new; original procedural art, two WESL modules `impact_spark` and `impact_puff`): the script checks the four points of the brief at a fixed 1/60 s step, frame-rate independent (per-frame, not per-second, numbers). `vfx` and `particles` use `Emitter` + `VfxPlayer` and keep their scripts (the `vfx` one compares counted spawns with the CPU's requests within one frame of readback lag after the pipelines compile; it no longer compares with `rate x time` over the whole run because a hitch while shaders compile loses spawn time by design, 0.1 s at most per frame). `sprite_game` does not use VFX, so it is unchanged. Screenshots in `docs/img/v0.6.0/`.
- Tests: `prism_particles/tests/arena.rs`, `prism_vfx/tests/player.rs`, spawn-schedule, slice and layout unit tests, the per-stage storage-buffer test, and the V1 suites unchanged on the new engine (`ParticleEffect` through the wrapper).

**Follow-up beads** (milestone prism-9g0.1 unless noted): prism-9g0.25 `Spawn::on_collision_of` (V5, prism-9g0.6); prism-9g0.26 `Emitter` as a component and the swarm example (V5); prism-9g0.27 inspector panel for the diagnostics (V6, prism-9g0.7); prism-9g0.28 GPU instance bounds; prism-9g0.29 fewer dispatches per type and an indirect update; prism-9g0.30 named parameters (V4, prism-9g0.5); prism-9g0.31 frame-exact seek (V6); prism-9g0.32 one readback for all arenas. Removal of `ParticleEffect` is prism-3xc.20.

## Deviations (V3)

Session V3 (prism-9g0.4, with prism-0cz.47, prism-9g0.13, prism-9g0.29, prism-9g0.11 and prism-9g0.17) as built, against the text above. Everything left out has a bead under milestone prism-9g0.1, filed under the polish session prism-9g0.33, listed at the end. Guide: [`docs/guide/vfx.md`](guide/vfx.md) sections 18 to 20 (and the mesh sampler in 4). Example: `vfx_trails`.

**Names (prism-9g0.17)**

- `Curve` is **`ParticleCurve`** and `Gradient` is **`ParticleGradient`**; both are in the prelude (they no longer clash with `bevy::prelude`). `Curve` and `Gradient` stay for one release as `#[deprecated]` type aliases (a `compile_fail` doctest denies the warning). The `#[curve]` and `#[gradient]` field attributes, `FieldType::Curve`/`Gradient` and `FieldValue::Curve`/`Gradient` keep their names. `Spawn` is still not in the prelude (`bevy::prelude` has its own).

**Renderers (§2.9)**

- `ParticleRender::{billboard, stretched(mat, Stretch), oriented, mesh(mesh, mat), ribbon}`. They are particle vertex hooks of ordinary `SurfaceMaterial`s (no new derive): `bevy_prism::particles::draw::{billboard, billboard_rotated, stretched, oriented, mesh, ribbon}` plus `particle_extras`/`particle_attrs`. `ParticleMaterial` gained `const ATTRS` (the extras become three `vec4`s per particle: `(rotation, life01, age, id)`, `(velocity, frame)`, `(axis, group)`) and `fn set_render(&RenderInfo)`; a renderer other than the billboard on a material without `ATTRS` panics with the fix. `ParticleRender::custom::<M>()` of the table is not a function: any material that implements `ParticleMaterial` is passed to a constructor.
- `StdParticleMaterial` serves every renderer (one pipeline variant per shape, chosen by `set_render`), with `cull = None`. Its `vertex()` uses a `Varyings { color }` so a ribbon's color changes along the strip.
- **Stretched** stretches along the velocity **as seen from the camera** (the component along the view direction does not stretch), length `speed * velocity_scale` clamped to `[min_length, max_length]` and at least `size`; the width is `size`. **Oriented**: the `axis` role, `+Y` without one. **Mesh**: `size` scales it, +Y is turned to `axis` and spun by `rotation`; `mesh_index` is delivered to the hook as the `group`, but **several meshes in one draw are not built** (prism-9g0.36).
- **Ribbons**: `ribbon_id`/`ribbon_order` roles; the simulation fills the id (the instance's row, when unset) and the order (the instance's spawn count: `SpawnRequest` gained `order`, 48 to 64 bytes) after `spawn()`. The points are ordered by **two stable radix sorts** (by order, then by id), which is wrap-free and unlimited in ids but costs about 65 dispatches for the type; a ribbon type ignores `ParticleSort` and cannot collide (`DefineError::Incompatible`). The width curve is the point's `size` (set from a `#[curve]` in `update()`), and the UV along the length is the point's `life01` (`StdParticleMaterial::with_ribbon(width_scale, uv_scale)`). View-aligned strips only; the joins are crack-free (each segment reads the directions of its neighbours) but a hairline can show at a sharp turn (prism-9g0.37). The gather kernel writes an empty group after the last instance (the draw buffers have `slots + 1` entries) so the hook does not read stale data.
- **Roles** (prism-9g0.13): `axis`, `mesh_index`, `frame`, `ribbon_id`, `ribbon_order` are cold fields that the derive locates with `offset_of!` (`LayoutField::role_at`, `LayoutDesc::role_offsets`); the draw kernels read them by word offset, so they stay layout-independent. A missing role is `DefineError::MissingRole` (when the type is defined, not a derive error: the renderer is chosen at runtime) with the field to add. Fixed on the way: the cold change test for a `vec3<f32>` field did not compile on Metal (a V1 bug no layout had hit).
- **Flipbook `frame` role**: with the role, `StdParticleMaterial`'s flipbook shows the particle's own frame.
- **Custom materials**: documented (guide section 18) and exercised by `vfx`'s grinder and `vfx_trails`' sparks (`vfx_streak.wesl`).

**Lit particles (§9.1)**

- `ParticleLighting::{Unlit, Lit { ambient, light, wrap, normal }}` with `ParticleNormal::{Quad, Spherical}`: `color * (ambient + light_color * light * wrapped(N.L))`, the ambient per material (per emitter), the light the view's **first directional light at unit brightness** (`bevy_prism::scene::{has_main_light, main_light_direction, main_light_color, ambient_light_color}`, new, in the compat crate). No light loop. `light@1` is the material's `model` on a particle `SurfaceMaterial`, as designed; `StdParticleMaterial` itself stays `Unlit` (no `light@1` switch: prism-9g0.39).

**Several cameras (prism-0cz.47)**

- `prism_compute` gained **`per_camera()`** on `GpuCommands` dispatches and algorithms: they run in every camera's execution of a per-view stage (and not in a camera with `NoPrismViewJobs`), in the same place of the stage's order, where a global node runs once per frame in the first camera. The `View` chain of a sorted type (or a type with collision) is recorded `per_camera()`, so each camera sorts and draws its own list into the shared draw buffer just before its own main pass. Tests: `per_camera_commands` (prism_compute) and `each_camera_sorts_for_itself` (two cameras on opposite sides of two translucent quads).
- **Culling per view**: every instance row now carries a bounding sphere (`ParticleInstance.bounds`, the row is 256 bytes: 240 plus a `vec4`), and the keys and collision kernels skip the instances outside this view (`bevy_prism::particles::view::sphere_in_view`, checked against Bevy's `Frustum`). The CPU keeps skipping instances **no** camera sees. An **unsorted type is built once per frame**, so it culls by the union of the cameras: per-view culling of it is prism-9g0.35 (with the GPU bounds of prism-9g0.28).
- A camera with `NoPrismViewJobs` draws the last list another camera built. A camera that does not render the particles' layer still runs the chain.

**Fewer dispatches (prism-9g0.29)**

- The compaction (`Compact`, 6 dispatches), the split and `ArgsFromCount` are gone. An **unsorted** type compacts and gathers in **one** `build` kernel (a workgroup scans its live flags, reserves its range with one atomic on the count; the order between workgroups is free, so an unsorted type's draw order is unspecified); a type with a per-camera kernel appends `(key, slot)` straight from the keys or collision kernel, and a `finish` kernel pads the keys, writes the indirect arguments and publishes the count; the **indirect draw** reads the count the kernel wrote (`GpuInstances::indirect_at`, byte offset 0 for the work cell, 4 for the published one). The simulation kernel lost its `flags` binding.
- Dispatches per frame per type (`ParticleDiagnostics`; the per-camera job counted):

| Type | V2 | V3 |
|---|---|---|
| unsorted (hit sparks; spawning frame / idle) | 10 / 9 | **4 / 3** |
| unsorted with collision | 10 | 6 (collision job, finish, gather) |
| sorted by depth (`vfx_trails`' plume; `vfx_impacts`' sparks with stats) | ~43 | 35 (36) |
| ribbons (two sorts) | | 67 |

  300 instances of the 64-particle hit spark (`PRISM_IMPACTS_BENCH=arena`, 230 live): 11 before, **4 after**; the target of 6 is met. The sort is `prism_std`'s `RadixSort` (about 30 of a sorted type's dispatches). The update and the draw kernels still cover the arena's whole high-water mark of slots; an indirect dispatch over live slices only is prism-9g0.34.
- `particles` (1M, sorted, collision, `PRISM_GPU_TIMINGS=1`, release, M4 Pro, alternating builds on the same machine state): **3.86 to 3.89 ms** (V3) against **3.99 to 4.01 ms** (the V2 commit 1536bbd), four alternating pairs. No regression; the machine is about 0.2 ms slower today than in the V2 session's 3.75 to 3.81 ms.
- Startup caveat: while a type's commands wait for their shaders, its per-camera job (an entity job) keeps appending to the work count; `begin` zeroes it when the commands run, and the first readbacks after the pipelines compile can show a transient `drawn` count.

**Mesh surface (prism-9g0.11)**

- `#[mesh_sampler] surface: Handle<Mesh>` (one per module; `Attr::MeshSampler` in the shared field model, `ParticleModule` only) uploads a triangle table with cumulative areas as the simulation kernel's **eighth storage buffer** (`surface_tris`) and generates `surface(seed)` and `mesh_surface(seed)` in the module's WESL: a triangle by area (binary search), a uniform point inside it (`shape::triangle_point`), the face normal as the direction, in the mesh's local space. `shape::mesh_surface` of the proposal is therefore generated per module (WESL libraries cannot see a module's storage buffers); the pure parts are `shape::{triangle_point, triangle_normal}`. The table is built when the mesh is loaded and when it changes. Not built: `skinned_mesh_surface`, several samplers per module (prism-9g0.38).

**Examples and tests**

- `vfx_trails` (new, original procedural art): two comets with swirling ribbon trails (one type, two instances: two ribbons), a blast every 1.7 s with stretched sparks (a custom material calling the `stretched` hook) and tumbling mesh debris, a lit smoke plume under an orbiting directional light, and a monitor that shows a second camera's render texture. The script (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step) checks: the ribbons are continuous (the capture is lit at all 56 midpoints of the comets' recorded paths, and at 15 of 112 control points beside them), the sparks reach 28 px along their velocity and 6.5 px across it, the plume's right-left brightness changes from +0.18 to -0.21 as the light moves from the right to the left, both cameras show particles (3777 and 904 bright pixels), and the unsorted types record 4 dispatches. `vfx`'s grinder sparks are streaks now (the look improves); `vfx_impacts`, `particles` and `particle_curves` pass unchanged.
- Tests: `prism_vfx/tests/renderers.rs` (stretched, oriented, mesh, ribbons, lit, per-camera sort and culling, by pixels), `prism_particles/tests/{mesh_surface, view_cull}.rs`, `prism_compute/tests/per_camera_commands.rs`, macro unit tests for the roles and the sampler, the per-stage storage-buffer table.

**Follow-up beads** (milestone prism-9g0.1, under the polish session prism-9g0.33): prism-9g0.34 indirect update and draw dispatches over the live slices; prism-9g0.35 per-view GPU culling of unsorted types (with prism-9g0.28); prism-9g0.36 several meshes in one mesh-particle draw; prism-9g0.37 ribbon polish (seam, depth order, fixed-axis strips, one 64-bit sort); prism-9g0.38 `skinned_mesh_surface` and several samplers per module; prism-9g0.39 `light@1` on `StdParticleMaterial` and more than one directional light. Closed in V3: prism-9g0.4, prism-0cz.47, prism-9g0.13, prism-9g0.29, prism-9g0.11, prism-9g0.17.

## Deviations (V4)

Session V4 (prism-9g0.5, with prism-9g0.30 and prism-9g0.15) as built, against the text above. Everything left out has a bead under milestone prism-9g0.1, filed under the polish session prism-9g0.33 (or the session that owns it), listed at the end. Guide: [`docs/guide/vfx.md`](guide/vfx.md) section 21. Example: `vfx_explosion`.

**The asset and the loader (§3.1, §3.3, §3.4)**

- `Vfx` is built with `Vfx::new().duration(..).param(..).emitter(name, VfxEmitter::new(emitter).bind(..).min_quality(..)).track(..).lod(..)`: an emitter's `bind` and `min_quality` live on a **`VfxEmitter`** wrapper (an `Emitter` converts into one), not on `Emitter`, which is the simulation primitive's. Tracks are typed structs (`LightTrack::new(curve).color_param("color")`), not `Track::light(..)` returning a `Track` (the constructors on `Track` are sugar for three of them). `VfxSource::Vfx(Handle<Vfx>)` is the variant V2 reserved; a player takes `looping` from the Vfx or its own call.
- `.vfx.ron` is read by a small RON reader of our own (`prism_vfx::ron::doc`) that keeps the file and byte span of every value, instead of `ron`'s data model, so errors keep their file, line, column and field path through `inherits:` (the same reason `.mat.ron` has its own). It adds `prism_asset` as a dependency of `prism_vfx` (the `.mat.ron` chain and typed material builder).
- **Inheritance is `inherits:` at the top of the file, not `module: (parent: ..)`** (§3.3 sketched a per-module `parent`): a file overrides its parent **field by field** (structs, maps, a named variant of the same name; lists and scalars are replaced), so a variant is the lines that differ. Per-module parent files are not built (prism-9g0.50).
- The sample of §3.3 changed where the built system differs: `type:` is the module's `NAME` (or its Rust name or path) and needs `add_vfx_module_data::<M>()` (a `Default`); `render:` is `Billboard(material: ..)`, `Stretched(velocity_scale, ..)`, `Oriented`, `Mesh(mesh: .., material: ..)`, `Ribbon`; a rate window is `Rate(per_second, at, until)` and needs both ends; collision is `collision: (bounce, friction, thickness, floor)` on the module's `collide = Depth` (`collide: [Depth, Colliders]`, `response:` and `events:` are V5, prism-9g0.48); `Decal(..)` takes `hold`/`fade`; `PostPulse(weight: ..)` has no `effect:` name (it drives the camera's `PostWeight`, see below); parameters and bindings are described next. Materials are a `.mat.ron` path, an **inline `.mat.ron` body** or a registered material name, and each emitter type gets its own copy of the built material (`ParticleRender::from_value`).
- **Hot reload** follows the rules in the guide. The comparison is `Emitter::structure_key()` (module asset and type, capacity, budget, emit slices, stats, sort, bounds or not, the renderer's identity: for a file, the hash of the text it was built from); a type with the same key swaps its per-frame settings through `ParticleTypes::redefine_live`. Module parameters, curves and gradients are **labeled assets** of the `Vfx` with stable ids, so they reload in place. Quirk: a quality change after a type was created changes the budget scale, so the next reload of that Vfx rebuilds the type (the example's hot copy has no `budget` for that reason).
- A root `VfxPlayer` now uses its entity's `Transform`, not `GlobalTransform` (propagated at the end of the frame): the first burst of `play_vfx(.., Transform::from_xyz(..))` used the origin (the V2 behaviour; found by the LOD test).

**Parameters (§3.1, §3.2; prism-9g0.30)**

- Types: `Float`, `Vec2`, `Vec3`, `Vec4`, `Color` (`ParamValue`), packed in declaration order into the four per-instance `vec4`s without splitting a value (16 floats at most; `Vfx::param_slots()`, unit-tested). `with_param(name, value)` / `set_named_param`; unknown names and wrong types are reported once. The raw `with_params` / `set_param(slot, vec4)` of V2 are unchanged and are the base the named values are written over.
- Binding has three routes and **module fields are set-level**: a module asset is one params uniform shared by every player (and every arena type of the Vfx), so a `bind: { "field": "param" }` writes the Vfx's default or the `VfxSetParams` value through `set_field`; a per-player value reaches a module through the instance slots (`in.instance.params[i]` in its WESL, which is what the example's modules do) and reaches a track through `Param("name")`. The per-instance override of a module's `#[param]` in WESL (a private copy of the params struct per invocation) was not built: it would cost the 64-sample tables per thread and touch the derive's codegen.
- The proposal's typed `VfxParams` struct (`params_mut::<T>()`) is not built (prism-9g0.40); the per-instance override in WESL is prism-9g0.46.

**Tracks (§3.5)**

- A track's curve is a `ParticleCurve` whose keys are **seconds since the track started**. Lights and mesh flashes are pooled hidden entities; they are a pure function of the player's clock (pause, time scale, seek and loops move them), and are off during a prewarm, when the effect is `Finished` and when it is culled by distance.
- `MeshFlash` draws an unlit `StandardMaterial` (`Sphere`, `Cuboid` or a mesh), not a `SurfaceMaterial` whose parameters follow curves (prism-9g0.41). `Decal` uses Bevy's `ForwardDecal` (the camera needs a `DepthPrepass`) with a procedural soft scorch or a texture; a decal outlives its player and fades on its own; Prism's decal attribute is still prism-0cz.8 (§3.5 already said "Bevy's decals today"). `PostPulse` drives the `PostWeight` of cameras that have a `PostPulseTarget { rest }` (`max(rest, strongest pulse)`), because Prism's post effects are components with a camera-wide weight and no by-name access to a `#[weight]` field; pulsing one effect among several needs that access (prism-9g0.42). `CameraShake` is a camera component (trauma, decay, `trauma²` noise on translation and rotation) applied just before the transform propagation, with the camera's own `Transform` restored after; every shake is also a `ShakeImpulse` message. `Event` is a `VfxEvent` **message** (Bevy 0.20's event kind for buffered events); audio goes through it.

**Quality and LOD (§3.6)**

- `VfxQuality { level, spawn_scale, budget_scale, shake_scale }` (`Low` 0.25, `Medium` 0.6, `High` 1, `Epic` 1.5) replaces the sketch (`max_sorted`, `collision`, `soft_particles` are not toggles). The spawn scale is `InstanceInput::spawn_scale` (live; bursts round and never reach zero); `budget_scale` only applies when a type is created (prism-9g0.47); `min_quality` switches emitters and tracks live (an emitter that is off keeps its instance and spawns nothing). `Lod` is per `Vfx` from the nearest active camera; the proposal's optional screen-size threshold is not built (prism-9g0.43).

**Schema (prism-9g0.15)**

- Done: `.vfx.ron` `type:` on the module schema (`ModuleEntry::of_default`, `construct`, `matches`, `ParticleModuleRegistry::{register_default, find_type}`, `FieldType::ron_syntax`). Left: `#[texture]` on modules (prism-9g0.8), `bool` and custom `GpuType` `#[param]` fields (prism-9g0.44), a serde description of a field with its doc comment (prism-9g0.45).

**Example and tests**

- `vfx_explosion` (original procedural art; fireball, lit smoke, stretched sparks, mesh debris, a light, a shell, a shake, a post pulse, a scorch, an event; `explosion_small.vfx.ron` by inheritance): the script measures at the fixed 1/60 s step: the ground patch's luma 0.051 before, 0.32 at the flash and 0.051 a second later; the camera 0.19 m from its own pose at the peak and 0 after; the fireball's red-blue balance +0.34 against -0.19 for `color = blue`; 41 fireball spawns at Low against 160 at High; a rewritten copy of a looping effect goes from 9 to 50 spawns per 30 frames with the player's clock continuing (1.55 s); the post weight peaks at 1.0 and returns to 0; four `ExplosionStarted` events for four explosions; two decals. The warm-up explosion at Low costs nothing but particles because every other track needs `Medium`. Screenshots in `docs/img/v0.6.0/`.
- `vfx`, `vfx_impacts`, `vfx_trails`, `particles` and `particle_curves` pass unchanged; none was ported to a `Vfx` (not trivial: they define types by hand on purpose).

**Follow-up beads** (milestone prism-9g0.1, under the polish session prism-9g0.33 unless noted): prism-9g0.40 typed `VfxParams`; prism-9g0.41 a `SurfaceMaterial` driven by a `MeshFlash` track; prism-9g0.42 post-effect weight by name; prism-9g0.43 screen-size LOD; prism-9g0.44 `bool` and custom `#[param]` in the schema; prism-9g0.45 field docs and a serde description in the schema; prism-9g0.46 a per-instance override of a module's `#[param]` in WESL; prism-9g0.47 changing an arena's budget at run time; prism-9g0.48 colliders, response and per-emitter events in `.vfx.ron` (V5, prism-9g0.6); prism-9g0.49 save-back, timeline and solo/mute (V6, prism-9g0.7); prism-9g0.50 per-module `parent:` files. Closed in V4: prism-9g0.5, prism-9g0.30, prism-9g0.15.

## Deviations (V5)

Session V5 (prism-9g0.6, with prism-9g0.12, prism-9g0.16, prism-9g0.25, prism-9g0.26 and prism-9g0.48) as built, against the text above. Everything left out has a bead under milestone prism-9g0.1, filed under the polish session prism-9g0.33 (or V6, prism-9g0.7), listed at the end. Guide: [`docs/guide/vfx.md`](guide/vfx.md) section 22. Examples: `vfx_weather` and `swarm`.

**Binding budget (§8 Risks)**

- The simulation kernel stays at **8 storage buffers** and its code for a module that opts into nothing is unchanged but for three constants (`IMMORTAL`, `DEAD_LIFE`) and one assignment (`in.slot`). What V5 needed went elsewhere: the colliders and force fields are **one uniform** (`ParticleWorld`: 32 colliders and 16 fields, 3.6 KB, bound as `world` only by a module with `fields` or `collide = Colliders`); the hooks, the analytic collision and the typed events are a **separate generated kernel, the world pass** (`ParticleWorldPass<M>`, module `prism_generated::<name>_world`), which runs after the update and before the spawns and has its own eight storage buffers (the simulation's `particles`, `looks`, `dead`, `counters`, `instances`, `events`, plus `hits` and the event `ring`); it imports the simulation's generated module for everything it shares (two modules declaring one binding twice is a naga error when both are used, so the world module declares only what it adds). The neighbours grid's sorted items and cell starts live **in the free-list buffer** (`dead`), after the lists, so the query needs no ninth binding. The depth-collision kernel went from 6 to 8 storage buffers (`hits`, `looks`). `kernels::tests` checks the table.

**Colliders and force fields (§2.7)**

- `ParticleCollider::{sphere, cuboid, capsule, plane}` (`box` is a keyword), with layers and a `tag`; `ForceField::{wind, attractor, repeller, vortex}` with `within`, `inner`, `falloff` and layers. Both require `Transform` and are gathered once a frame (a root entity's `Transform`, a child's previous `GlobalTransform`; 32 and 16 at most). **Per-emitter opt-in** is two-level: the module's attributes (`collide = Colliders`, `fields`) compile the code in, the emitter's `collide(..)`, `collide_layers`, `field_layers` choose at run time. `Collide::Sdf` is not built.
- The response is `ParticleCollision` (V1's depth response) with `kill`, `stick`, `event_speed` (default 0.5 m/s: a slower contact is resting and raises nothing) and `radius`; one struct for both sources (`thickness` and `floor` are the depth's). The proposal's `CollisionResponse` type does not exist.
- The test is continuous on the segment `pos - vel * dt` to `pos` (exact when the module integrates; it is the previous position the kernel does not have). Capsules are sampled eight times along it. Colliders do not move particles with their own velocity (no moving-collider response; bead).
- **`forces::wind` is a generated function of the module** (`wind(pos, vel, time)`), not a block of the library (a library function cannot see a module's uniform), and takes the velocity and the time: a wind pulls toward its own velocity at `coupling` per second, so it needs `vel`; a point field or a vortex is an acceleration. `forces::field_weight` and `forces::field_acceleration` are the pure blocks, `collide::contact` the collision one, all checked through the module tests.

**Hooks and events (§2.3, §2.8, §2.5)**

- `on_collide` and `on_death` are **flags in `#[particles(..)]`** (`on_collide` needs `collide = Colliders`), not detected: a derive cannot read the WESL file. `on_collide(in: CollideInput, p) -> L` may change the particle; `on_death(in: DeathInput, p)` returns nothing (the slot is freed right after); `CollideInput` and `DeathInput` are generated in the layout module like `UpdateInput` (which gained `slot`). A particle that dies of old age in a module with `on_death` keeps `life = -1` until the world pass of the same frame; one killed by a collision runs the hook there. The hooks run only for the **analytic** colliders; the depth collision does not call `on_collide`.
- `DeathEvent` grew a `normal` and a `kind` (112 bytes); a parent has a death buffer (`on_death_of`, as in V2) and a **hit buffer** (`on_collision_of`: 16 384 events a frame by default, `Emitter::hit_capacity`, dropped ones counted). **`Spawn::on_collision_of`** (prism-9g0.25): the analytic collisions are consumed by the children in the same frame's events phase; the **depth** collisions are appended by the per-camera kernel, after the frame's spawns, and consumed in the **next** frame (a documented frame of delay). A child has one parent and one kind. In a child's `spawn()` the event's position is `in.emit_position` and the normal `in.emit_normal`.
- **Typed events**: one event type per module (`events(T, capacity = N)`; a kind field in the payload for more), emitted from the hooks only (`emit_event(instance, position, velocity, payload)` in the world module: only the world pass has the ring), a `GpuType` that is a flat struct of `f32`, `u32`, `i32` and vectors of them. They go through a **ring of atomics** (word 0 counts the events ever written, records follow, each tagged with its sequence number) read back by a `CpuMirror` and delivered as **`ParticleEvent<T>` messages** (`emitter`, `position`, `velocity`, `instance`, `user`, `frame`, `age`, `payload`). The ring is read with exact accounting: `delivered + lost == written`. Latency: about 2 frames (a mean of 2.0 measured in `vfx_weather`, never above 4 in the tests). `add_particle_event::<T>()` is not needed (the module registers the message). Per-emitter selection: `Emitter::events(names)`.
- **Forwarding (prism-9g0.16)** is **`#[particle(forward)]` on a layout field**, not the typed events (a child's `spawn()` has one `SpawnInput` per layout and no generics for a typed payload): up to four scalar components are packed into `in.parent.custom`. A typed payload through the sub-emitter event is not built (bead).

**Neighbours grid (§2.7)**

- `neighbors(radius = R, dim = D)` on the module (`Emitter::neighbors(r)` overrides the cell size). A **counting sort into a wrapping 3D grid** of `D³` cells (`D` = 16, 32, 64 or 128; no bounds: cells `D` apart share a bucket and the distance test discards the rest, so the result is exact), rebuilt every frame before the update from the positions of the previous frame's end: clear, count, `ExclusiveSum`, publish, scatter, **ten dispatches** and no ninth storage binding. The items are a **snapshot** (position, velocity, slot), so the walk reads consistent data. `neighbors(pos, radius, self_slot)` and `next_neighbor(&it)` are generated in the module (a radius up to twice the cell; WESL has no closures, so an iterator struct and a pointer). The order inside a cell is not deterministic, so the sum of a float over the neighbours can differ in the last bit between runs. Hooks cannot walk the grid. `tests/neighbors.rs` compares every particle's count and velocity sum with a brute-force search: 0 mismatches over 400 particles, a quarter of them spread over 40 m so the grid wraps.
- **Cost** (M4 Pro, release, `swarm`: 4096 agents, `D = 32`): the build is **0.15 ms** a frame in ten dispatches; the flock's `update()` with its walks is 1.24 ms (the whole swarm 1.45 to 1.6 ms of GPU a frame, with per-dispatch timestamps on).

**Entity emitter (§2.10, prism-9g0.26)**

- `ParticleEmitter::new(Emitter)` (a private type for the entity) and `::of(&TYPE)` (an instance of a shared type), with `ParticleEmitterState` added when it starts; the instance and a private type are released when the entity or the component goes. It does the work of a `VfxPlayer` without a set (no duration, no finish, no tracks, no quality or LOD). **`immortal`** is a module attribute (a constant in the generated kernel: no cost for the others), not the proposal's `.lifetime(ParticleLifetime::Immortal)`.

**`.vfx.ron` (prism-9g0.48)**

- `collide: [Depth, Colliders]`, `response: (..)` (the same fields as `collision:`, which stays; `kill`, `stick`, `event_speed`, `radius` are new), `collide_layers`, `field_layers`, `events: ["Name"]`, `event_capacity`, `hit_capacity`, `neighbors`, and the `OnCollisionOf(parent, count)` spawner. Asking for something the module was not compiled with is a load error with the file, line, field and the attribute to add. All of it applies to live types except what resizes a buffer (the capacities, the grid) or links types (a changed sub-emitter spawner), which changes `Emitter::structure_key`.

**Performance**

- `particles` (1M, sorted, depth collision; release, M4 Pro, `PRISM_GPU_TIMINGS=1`, 600 frames, four alternating pairs against a worktree of 142e9d7): base p50 **3.55 to 3.57 ms**, V5 p50 **3.56 to 3.59 ms** (means 3.54 to 3.55 against 3.54 to 3.82: the V5 mean has outliers, the median differs by 0.01 to 0.03 ms). No regression.

**Examples and tests**

- `vfx_weather` (original procedural art; rain at 14 000 drops a second, a shed, crates, a boulder and a lamp post, splashes, a gusting wind field): the script (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step) reads: 46 368 collisions, 139 104 splash droplets (ratio 1.000), nothing under the ground or in the column under the roof (84 and 71 drops in the same volume in the open), the drops' mean horizontal velocity 0.0 m/s calm and 3.7 m/s in the gust, and 46 368 typed events delivered of 46 368 written, none lost, mean age 2.0 frames (ground 43 312, roof 2 383, crates 357, boulder 309, lamp 7). `swarm` (4096 agents, `ParticleEmitter`, a moving attractor, a repeller and a sphere collider): mean 7 to 24 neighbours seen depending on the flock's state, 0 agents inside the sphere over three reads while 19 to 66 come within 1 m of it, 0.43 to 1.6 ms of GPU a frame against a budget of 3 ms. Screenshots in `docs/img/v0.6.0/`.
- `vfx` gained a sub-emitter on the **depth** collision (a flash where a grinder spark hits the floor, `Spawn::on_collision_of("grinder", 1)`): its script checks 41 556 flecks for 41 905 collisions (the frame of delay), which is the only test of that path (it needs a camera with a prepass). `particles`, `particle_curves`, `vfx_impacts` and `vfx_trails` pass unchanged. `vfx_explosion`'s colour check compared each fireball's red-blue balance with a threshold (+0.1, -0.05) that the run's seeds can push around (the players' seeds hash their entity ids, which V5's new observer shifted: blue fireball -0.077 before, +0.019 now, red +0.34 before, +0.32 now); it now asks for the pair to differ by more than 0.2 (0.42 before, 0.30 now).
- Tests: `prism_particles/tests/world.rs` (a plane and a thin fast box, a sphere and a capsule, kill, stick and layers, hooks and typed events, a full ring, collision sub-emitters, forwarded attributes, force fields with layers and falloff, the entity emitter), `tests/neighbors.rs`, `prism_vfx/tests/world.rs` (a `.vfx.ron` with colliders, events and splashes, its errors, a hot reload).

**Follow-up beads** (milestone prism-9g0.1, under the polish session prism-9g0.33 unless noted): prism-9g0.33.1 moving colliders and inverted containers; prism-9g0.33.2 several typed event types per module and `emit_event` from `update()`/`spawn()`; prism-9g0.33.3 `on_collide` for the depth collision; prism-9g0.33.4 a typed payload (or more than four components) through sub-emitter events; prism-9g0.33.5 neighbours in hooks, a deterministic cell order and a 2D grid; prism-9g0.33.6 snow in `vfx_weather`; prism-9g0.33.7 `ParticleEmitter` visibility, LOD and quality; prism-9g0.7.3 (V6) the inspector panel for the collision, event and grid numbers. Closed in V5: prism-9g0.6, prism-9g0.12, prism-9g0.16, prism-9g0.25, prism-9g0.26, prism-9g0.48.


## Deviations (V6)

Session V6 (prism-9g0.7, with prism-9g0.7.1, 9g0.7.2, 9g0.7.3, 9g0.27 and 9g0.49) as built, against §4 and §7. Everything left out has a bead under milestone prism-9g0.1, filed under the polish session prism-9g0.33, listed at the end. Guide: [`docs/guide/inspector.md`](guide/inspector.md) ("VFX", "Particles") and [`docs/guide/vfx.md`](guide/vfx.md) section 23. Example: `vfx_inspector`.

**The VFX panel (§4.1)**

- A new tab, **VFX**, next to Particles. It lists the `VfxPlayer`s and `ParticleEmitter` entities; for a player it has the timeline, solo and mute, parameters, per-type numbers, module usage, save-back and the debug section. The UI-less model is `prism_vfx::tools::{VfxTools, VfxModel}` (a `SystemParam`, no cost when nobody asks); the panel (`prism_inspector::panels::vfx`) sends `VfxPanelCommand` messages, which the tests and the example script send too. `prism_inspector` now depends on `prism_vfx`, and the inspector is **560 px wide** (480 hid the eighth tab).
- **Solo and mute** are on `VfxPlayer` (`mute`, `solo`, `VfxPart::{Emitter, Track}`), not in the panel only: a muted emitter spawns nothing and is hidden (its particles live on and are drawn again when unmuted), a muted track does not fire, and while anything is soloed only the soloed emitters and tracks play (a solo on an emitter silences the tracks, as in an audio mixer). An unnamed track in a `.vfx.ron` list is `#<index>`.
- **Timeline: seek is not frame-exact** (prism-9g0.31, moved to the polish session). A seek into the past restarts and fast-forwards hidden; forward, it fast-forwards from the current state; both in steps of up to 0.1 s (`FAST_FORWARD_STEP`), one per frame, deterministic under a fixed step. A frame-exact seek needs several simulation steps per frame, which the arena cannot record (one instance table upload per step, and the uploads are asset writes: only the last of a frame reaches the GPU), or a checkpointed state. The panel's "step" is therefore **+0.1 s**, and §4.1's "step one frame" and "loop a range" are beads. A scrub pauses the player, and every player of the same `Vfx` follows it (a checkbox).
- **Live editing** in the panel is the parameters of a player (`set_named_param`) and, in the Particles panel, the modules' fields (V1's editors). The proposal's live spawn schedules and renderer settings are not built (a bead), nor the **GPU time per stage** (a bead).
- The **numbers per type** are those V2 and V5 already publish (`ParticleDiagnostics`, `TypeCounters`, `EventStats`, the grid and hit capacity) with warnings for saturation, a full hit buffer and a lost event; the derived emitter types are named as the diagnostics name them (`curve_sparks#4ab38a1f`).
- **Module usage** (prism-9g0.7.1) reads the `Vfx` and `EmitterSet` assets, the players that play them and the entity emitters: `ModuleUsage`, `ModuleUser::{Vfx, Set, Entity}`; the Particles panel shows "used by" with a button that selects the player.
- **Gizmos** draw `ParticleCollider`s and `ForceField`s (and the picked particle) with fixed colours, behind a checkbox.

**Save-back (§3.3; prism-9g0.7.2, prism-9g0.49)**

- `prism_vfx::save::save_vfx` saves **the module fields** (`#[param]`, `#[curve]`, `#[gradient]`) of every emitter of an effect loaded from a `.vfx.ron`. Each is compared with what the `inherits:` chain says (merged the way the loader merges it, read through `MatSaveStore`, the materials' store) or with the module's `Default` for a field no file writes, and only a difference is written, **into the file itself, never into a parent**: a value already there is replaced in place, a missing one is inserted into the nearest struct that exists on its path in the style of its neighbours. Comments, order and everything else stay, and a save with nothing to write does not touch the file. It is **not** "prism_asset's span-preserving writer" that §3.3 and the bead named: that one (`MatDocEdit`) edits `.mat.ron`; `prism_vfx::ron::edit` is the same idea over V4's reader, which already keeps every value's span.
- **"Save as"** for a code-built module writes a **one-emitter `.vfx.ron`** (the module's `type:` with every field), to `inherits:` from or to add a spawner to. §4.1 says "Save as for code-built systems": a `Vfx` built with `Vfx::new()` as a whole is a bead (its materials have no path).
- What is not saved: spawners, renderer settings, tracks, the effect's parameter defaults (a bead). A `bool`, an enum or a texture field cannot be written yet (the schema cannot read them from a file either, prism-9g0.44).
- **Hot reload does not fight the save**: `VfxSaves` records the hash of the text a save wrote and the live values of every module field in each of the last four frames while the echo is on the way (a reload replaces the values a frame or two before the asset event that identifies it arrives, so what is put back is the newest value that is not what the reload replaced it with); a `Modified` whose file is exactly that text is our echo, and fields edited since are put back. Any other reload is an external edit and wins. The reload itself is not cancelled (it replaces the module assets, as before). The guard is checked by `prism_vfx/tests/save.rs` and by the example (a reload forced by hand: the example runs without the file watcher).
- The "unsaved" marker is `unsaved_modules` (the same comparison, reads the files, a few times a second); a code-built module is unsaved against the values the panel first saw (or that it was saved as).

**Particle picker and NaN check (§4.1)**

- Both are GPU passes in `prism_particles::debug` under the **`debug` feature** (the inspector turns it on; `prism_particles` gained the feature and an optional dependency on `prism_debug`); without it the types exist and every request is ignored. `ParticleDebug` is the request, `ParticleNanReport` and `ParticlePick` the answers.
- **The picker is not the pixel inspector's ID buffer extended to particle draws** (§4.1): it needs nothing in the draw path. A kernel projects every live, visible (instance `VISIBLE`) particle with the camera's `clip_from_view * view_from_world`, keeps those whose centre is within `max(radius, size / 2)` pixels of the cursor, takes the one the pixel is most central on relative to its size (the nearer wins a tie), and copies its hot and cold words into a result buffer read back through a `CpuMirror`; the attributes are decoded with `LayoutDesc::attributes()` (where each layout field sits in the hot and cold words, checked against the derive in `tests/attributes.rs`). The size is the billboard's whatever the renderer draws (a bead), and a particle with a NaN or Inf size does not count. It is then followed by slot until released (a dead particle keeps its last attributes), which is what "freeze" is here; the panel's "Freeze its player" pauses the owner. It costs four dispatches per type while a request or a followed particle exists, and nothing otherwise.
- **The NaN check** looks at position, age, velocity, lifetime and every `f32` cold attribute (not integers), counts per attribute and writes the first bad slot. §4.1's "turns the particle magenta" cannot be literal for a NaN position (it has no place to be drawn), so **highlight repairs** what it finds (a bad component becomes 0, a bad lifetime 1, the size at least 0.3) and paints the particle magenta, and the module still produces the NaN next frame, so it stays visible and pickable. The material detector's switch (`F6`, `NanInf`) turns the particle check on too. The check runs after the spawns and before the draw stages, so a highlighted particle is magenta in the frame it is found. A test injects a NaN, an Inf and a NaN in a custom attribute into known particles and checks the exact counts (`prism_particles/tests/debug.rs`).
- **Overdraw** needed no code: the particle renderers are `SurfaceMaterial`s, so `DebugView::Overdraw` (additive, 0.1 per fragment, no depth test) already counts their fragments. §4.1's **particle-only** view is not built (a bead).

**`prism_test::ParticleSim` (§4.3)**

- `ParticleSim::new(gpu, module)` borrows the `GpuTestContext` of a `#[prism_test]` (so a missing adapter skips as usual) instead of owning a context; `read()` returns the module's **layout** (`Vec<M::Layout>`) rather than `read::<Ember>()`, `run_seconds(seconds)` uses the sim's own step (`.hz(f)`, default 60) instead of taking a rate, and `stats()` has `alive`, `spawned`, `steps` and `time`. It also has `edit`, `emit_now`, `read_slots`, `emitter_with`.
- "Same seed and same steps = bit-identical particles" holds for the **set** of particles, not for their slots: free slots are handed out by atomics, so the order of `read()` is not stable (compare in a canonical order). Reading pauses the instance and advances the arena's frame counter (it seeds `update()`'s hashes), so two runs match when they read at the same steps.
- A step is the owner's clock and step fed to the arena and one frame of the app; a frame the arena skipped (shaders compiling) is fed again, so the particles see exactly the steps asked for (`InstanceReport::steps`). Only one module's emitter (an `EmitterSet` or `Vfx` with sub-emitters and tracks is a bead). `prism_test` now depends on `prism_particles`, `prism_std`, `prism_instances` and `prism_material`.
- Used in `prism_test/tests/particle_sim.rs` (a burst rises and dies step for step, a seed's determinism, a rate) and `prism_vfx/tests/module_sim.rs` (the custom-layout `Embers`: curve, gradient, hooks and a live curve edit, the third of the setup of `custom_layout_curves_and_gradients`).

**Example and tests**

- `vfx_inspector` (original art, procedural): two emitters of one module and a `tint` parameter in `inspector_demo.vfx.ron`, `inspector_demo_warm.vfx.ron` inheriting it, an entity emitter with a code-built module, colliders and a force field, and a NaN row (`inspector_glitch.wesl`) the script spawns. Its script (`PRISM_EXIT_AFTER=1500 PRISM_INSPECTOR_CHECK=1`, fixed 1/60 s step) checks: the list and the controls; a scrub (35 embers alive at 0.3 s, 150 at 2.0 s; every player of the effect follows and is paused); mute (cool pixels 4320 to 911) and solo (warm pixels 107 812 to 0); the `tint` parameter (the ground's green/red 0.46 to 7.65); a module edit through the real slider event with its unsaved marker; **Save** writing a temporary copy of the variant (one line changed, comments and `inherits:` kept, the base byte for byte as it was); a forced reload recognized as our echo with a later edit surviving; the picker on the brightest pixel of the frozen scene (8 px from the click, 10 particles under it) and freeze; the per-type numbers; the NaN report (`glitch`: 120 particles, `pos` 40, `custom` 40, `size` 40; the other five types clean) and its highlight (magenta pixels); and the overdraw view. Screenshots in `docs/img/v0.6.0/vfx_inspector_*.png`.
- A bug found on the way: a looping player whose clock happens to be at the seek target does not restart (`t < clock` is false), so a script that seeks must go forward first.
- Tests: `prism_test/tests/particle_sim.rs`, `prism_vfx/tests/{save,tools,module_sim}.rs`, `prism_vfx/src/ron/edit.rs` (unit), `prism_particles/tests/{debug,attributes}.rs`, `prism_inspector/tests/vfx_panel.rs`.

**Follow-up beads** (milestone prism-9g0.1, under the polish session prism-9g0.33): prism-9g0.31 frame-exact seek (moved from V6, with the reason); prism-9g0.33.9 live editing and save-back of spawners, renderer settings and parameter defaults; prism-9g0.33.10 Save as for a whole code-built `Vfx`; prism-9g0.33.11 timeline step one frame and loop a range; prism-9g0.33.12 picker extents for stretched, oriented, mesh and ribbon particles, and the particle-only view; prism-9g0.33.13 `ParticleSim` for an `EmitterSet` or `Vfx`; prism-9g0.33.14 gizmos by layer and for moving colliders; prism-9g0.33.15 the GPU time per stage in the panel. Closed in V6: prism-9g0.7, 9g0.7.1, 9g0.7.2, 9g0.7.3, 9g0.27 and 9g0.49. Not closed: prism-9g0.24 (a hand check with a real mouse).

## Deviations (polish)

Polish pass 1 of the session prism-9g0.33 ("GPU, render and world"), as built, against the text above and the V1 to V6 deviations. Guide: [`docs/guide/vfx.md`](guide/vfx.md) (sections 4, 11, 16, 18, 19, 20, 22).

**Work sized by what is alive (prism-9g0.34)**

- The arena's covered slices (`hw`) are now **one past the highest slice in use** and shrink when the rows on top are free again (rows allocate lowest first); `TypeDiagnostics::slices_covered` publishes it. A type with no running instance records no dispatch (it recorded its busiest moment's before). An *indirect* dispatch over live slices was not built: the CPU knows the live slices exactly, so a GPU-written argument would add no information, and a sparse live set would need every kernel's `slot / stride` mapping changed.
- `prism_std::RadixSort::count(&count, index)` sorts the first `count[index]` keys (setup mode 2, arguments written on the GPU). The finish kernel is one thread and pads nothing, the ribbon rekey is dispatched indirectly, and the view jobs (keys, collision, build) take their thread count from the slices in use. 1M `particles`, release, `PRISM_GPU_TIMINGS=1`, four alternating pairs against 8f6ac9c: base p50 **3.81 to 3.83 ms**, now **3.70 to 3.72 ms**.

| Type | V3 | Now |
|---|---|---|
| unsorted (spawning frame / idle) | 4 / 3 | 4 / 3 (begin, update, [spawn], build; +1 with stats) |
| unsorted, bounds, 2+ cameras | | begin, update, [spawn] + per camera: clear, build job, [count] |
| unsorted with collision | 6 | 6 |
| sorted by depth | 35 (36) | 35 (36), the sort and the finish sized by the live count |
| ribbons | 67 | 67, the sorts and the rekey sized by the live count |
| any type, `Bounds::gpu` | | +2 (clear, reduce) |
| any type, `ordered_neighbors` | | +1 (the cell sort) |
| depth `on_collide`, no `on_collision_of` child | | +2 (the hook pass, the list clear) |

**Readback and bounds (prism-9g0.32, prism-9g0.28)**

- The premise of prism-9g0.32 (a command buffer per mirror) was stale: the readback already encoded every request into one encoder and one submit. What `BatchMirror` removes is a staging ring, a copy and a `map_async` per type, and the whole-buffer copy of a big-budget type (only the counter rows the dispatches cover travel). CPU per frame with 60 read types was unchanged (8.28 against 8.36 ms in a debug-heavy test); a 300-type test loses the device from the dispatch count, not from readback.
- `Bounds::Gpu { margin }` is an enum variant (not a new type): a shared-memory reduction per slice and integer atomics over order-preserving floats give each row's box, top speed and count; the CPU decodes the batched readback (`decode_bounds`), unions the instance's position, grows by `margin` and by speed x the reading's age, and **does not cull until a reading arrives**. Cost: **+0.24 ms** on the 1M fountain (one 1M-slot slice, the worst case for atomic contention; `PRISM_PARTICLES_GPU_BOUNDS=1`), and two dispatches elsewhere.
- Per-view build of unsorted types: a view kernel cannot be a command, so it is an entity job (`ParticleBuildView`, paused while one build serves every camera) generated from `build.wesl` (`build_view_source`), with a one-thread clear before it.

**Rendering (prism-9g0.36, prism-9g0.37, prism-9g0.39)**

- Several meshes: merged on the CPU with the piece index in the vertex color (chosen over a draw entity per mesh with a partitioned list: no extra dispatches or lists; the cost is every piece's vertex work per particle).
- Ribbons: the "hairline" was the strip **pinching** at sharp turns (the cross-section at a join is the bisector, whose half-width has to be widened by 1/cos); mitered with a limit of 2. Evaluated and not done: a single 64-bit key sort (the same eight digit passes, it only drops the rekey dispatch) and per-ribbon arc-length UVs and depth order against other types (prism-9g0.51).
- Lit particles: the first four directional lights, relative to the brightest. A `Full` light@1 variant, point lights and shadows are prism-9g0.52 (the derive fixes `model` per struct and an unlit Std particle must not pay for a light loop).

**World (prism-9g0.33.1, .3, .5, .7)**

- `GpuCollider` grew to 112 bytes (`inverted`, `shift`, `vel`, `omega`): the world uniform is 4.1 KB. A collider's velocity is measured from its transform between frames (a jump over 10 m is a teleport); the continuous test follows its translation only.
- Depth `on_collide`: the depth kernel puts the slot in `DeathEvent.kind` (`kind = COLLISION | ((slot + 1) << 4)`, no memory added) and the world pass runs phase 4 over last frame's hits before the analytic pass. The hit buffer is shared with `on_collision_of` children.
- Hooks could already walk the grid (they share the simulation's generated module and the frame's grid): the bead's premise was out of date, and a test now covers it. `ordered_neighbors` sorts by *state*, not by slot, because slot assignment differs between runs. The 2D grid permutes the cell coordinates (`cell_coord_in`) so the walk and the buckets need no other change.
- `ParticleEmitter` requires `Visibility`; `Lod` moved to `prism_particles` (re-exported by `prism_vfx`); `ParticleEmitterQuality` is the bridge to `VfxQuality`.

**Samplers (prism-9g0.38)**

- Several `#[mesh_sampler]`s share the eighth storage buffer behind a header; `ParticleModule::mesh_sampler` became `mesh_sampler_handles`. Skinned surfaces are prism-9g0.53.

**Moved to post-v0.6.0 with a reason:** prism-9g0.9 (`#[particle(hot)]`: every fixed kernel reads the fixed 32-byte core by struct, so a layout-specific hot buffer means generating each of them per layout, with no measurement that it pays and the 1M timing to protect).

**Found on the way:** an unresolved `import prism_generated::<module>` in a module's WESL (the module's name is its struct's snake case unless `name = ..` says otherwise) leaves its dispatches queued forever with no log line; a debug aid for it would help.

Polish pass 2 ("modules, assets and systems"), as built. Guide: [`docs/guide/vfx.md`](guide/vfx.md) (sections 3, 4, 11, 12, 21).

**Module schema (prism-9g0.8, .10, .44, .45)**

- `#[curve(samples = N)]` and `#[gradient(samples = N)]` (a multiple of 4, 4 to 1024): the table in the params uniform is `[Vec4; M]` sized by the derive (not the fixed `CurveLut`/`GradientLut` aliases, which stay as the 64-sample ones) and the generated WESL function calls `lut_coord_n(t, N)`. `ParticleCurve<T>` is generic over a `CurveValue` (`f32`, `Vec2`, `Vec3`; two samples per `vec4` for a `Vec2`, one for a `Vec3`), with `bake_into(&mut [Vec4])` and `sample_table`. `LutKind` carries the sample count and the value type (a breaking change of a V1 type, unreleased). The schema: `FieldType::{CurveVec2, CurveVec3}`, `FieldValue::{CurveVec2, CurveVec3}`, `FieldInfo::samples`. No total is checked in the macro (it does not know the `#[param]` sizes): an oversized module fails the existing uniform-size check of the `GpuType` derive.
- A `bool` `#[param]` is a `u32` in the uniform (a `bool` is not a `GpuType`; `params.flag != 0u` in WESL) and `MatType::Bool` in the schema. A custom `#[derive(GpuType)]` struct `#[param]` is a `FieldType::Struct { name, members }` / `FieldValue::Struct(Vec<(member, MatValue)>)`: `GpuType` on a named struct now also implements `prism_gpu::GpuStruct` (`members()`: name, WGSL type, offset, size), and the particle derive decides at the field's type whether it is one (autoref specialization: `fields::__private::{Probe, StructProbe, NotAStruct}`), so a `#[param]` of any other type (`UVec2`, an array) is left out of the schema as before and never a compile error. Writing a struct changes only the members it lists; array and nested-struct members are not editable. `.vfx.ron` reads and writes both (`flag: true`, `wobble: (amount: 2.5)`), and save-back writes them.
- `FieldInfo::doc` (the field's `///` lines, joined) and `FieldInfo::{serde_description, ron_line}`, `ModuleEntry::ron_template()`, `FieldType::ron_template()` for the inspector's "add field" and generated `.vfx.ron` templates.
- `#[texture]` on a module (`Handle<Image>`, `dim = "2d" | "3d"`, `sampler`): a texture binding and, with `sampler`, a sampler binding in the simulation kernel (slots 16 + 2i, after the world uniform) and in the world pass (a hook can sample), through `ParticleModule::{textures, texture_handles}` and `TextureBinding`. At most four per module. The binding table of the storage buffers is untouched (a texture is not a storage buffer). In the schema it is `Param(MatType::Texture { optional: false })`; `.vfx.ron` names it by path (loaded through the loader's context); save-back does not write it.

**Errors (prism-9g0.33.16)**

- The premise held only partly: the shader watch did report a missing `prism_generated` module, but after its 60-frame grace and without saying which module the file should import. `prism_particles::imports` now scans a module's WESL when it loads, and reports a `prism_generated::<x>` import that no module registered within five frames, as a `ShaderError` with the expected name (`prism_generated::<snake_case struct name>` or `name = ..`; the world module when the module has a world pass).

**Typed parameters (prism-9g0.40)**

- `VfxParams` is a trait with one method (`named() -> Vec<(&'static str, ParamValue)>`), implemented by hand as §3.2 says (no derive). `VfxPlayer::{with_params_of, params_mut::<T>, params_of::<T>}`; the player keeps a type-erased clone-able box and a `PreUpdate` system (`sync_typed_params`, before the players) writes its values over the named ones every frame, so a typed value wins for the same name and the rest of the machinery (slots, tracks, reports) is unchanged. `params_mut` is `T::default()` when there is none (and replaces another type). A typed struct that names a parameter the Vfx lacks is reported once like a named one.

**Screen-size LOD (prism-9g0.43)**

- `Lod` gained `radius`, `cull_below` and `reduce_below` (and lost `Default`'s derive for a manual one: `NONE`): the effect is a sphere of `radius` meters and its projected size is the fraction of the viewport's height its diameter covers, `radius * cot(fov / 2) / distance` (perspective) or `radius / half the view's height` (orthographic), from `LodCamera::of(&GlobalTransform, Option<&Projection>)`; `Lod::evaluate(position, &cameras)` takes the distance rule from the nearest camera and the screen rule from the camera that sees the effect biggest, the smaller scale wins and either culls. Players and `ParticleEmitter`s share it. A custom projection is read as Bevy's default 45 degree lens.

**Post pulses by effect name (prism-9g0.42)**

- `PostEffect::{set_weight, has_weight}` (the derive writes them for a `#[weight]` field) and `prism_material::post::PostEffectRegistry` (filled by `add_post_process_material`, now bounded by `Component<Mutability = Mutable>`) give by-name access to an effect's own weight on a camera, comparing first so an unchanged weight does not mark the component changed. `PostPulseTrack::effect(name)` (`.vfx.ron`: `PostPulse(effect: "..")`) pulses only that effect on the cameras with a `PostPulseTarget`, which rests at `with_effect_rest(name, w)` (0 otherwise); an exclusive system after the `PostWeight` one applies them. An unregistered name (with a suggestion) or an effect with no `#[weight]` is a one-time warning at the first frame of the pulse, not a load error (the loader has no registry). `PostPulseTarget` is no longer `Copy`. The `vfx_explosion` example pulses its `BlastFlash` by name and its check reads the effect's weight.

**`MeshFlash` through a `SurfaceMaterial` (prism-9g0.41)**

- `MeshFlashTrack::surface(material)` (`FlashMaterial::{Path, Asset}`), `surface_param(name, curve)` and `surface_color(name, color)` (`FlashParam::{Curve, Color}`; `.vfx.ron`: `material:` and `material_params: { "field": curve | color | Param("name") }`). The by-name access the bead asked for is the existing `SurfaceMaterialRegistry` (`prism_asset`): a path is loaded as a `MatFile`, its `type:` picks the registry entry, `RegistryEntry::{load, clone_asset, add_asset, insert_mesh_material, set}` copy the template into one asset per flash and drive it (`set` compares first: an unchanged value is not a `Modified`). `drive` only evaluates the curves into a request list; an exclusive system (`apply_surface_flashes`) owns the entities, the copies and the per-template pool, hiding what was not requested this frame. A copy is made when a flash is first needed, so editing the template's `.mat.ron` afterwards reaches new flashes only. The flash's `color`, `alpha` and `additive` belong to the `StandardMaterial` path. The `vfx_explosion` shell is a `ShockShell` `SurfaceMaterial`; its check reads the strength (a curve) and the tint (the explosion's `color`) off the live copy.

**Per-module `parent:` files (prism-9g0.50)**

- `module: (parent: "path", ..)` (§3.3's sketch) merges a module-only file (`( type: .., params: (..), parent: .. )`, any extension) under the module, field by field with the same `doc::merge` as `inherits:` (which runs first, on whole files), recursively, with the same cycle and depth limits. It is resolved **eagerly on the merged tree** (`merge_module_parents`: the loader reads the files through its context in a retry loop, `read_module_parents`; save-back runs the same function over its store), so building the `Vfx`, the error positions (each value keeps its own file) and save-back's "what the chain says" need nothing else; save-back writes into the effect's file only, as it does for `inherits:`. A missing parent is `module.parent: cannot read ..` at the `parent:` value.

**Quality and arena budgets (prism-9g0.47)**

- Of the two options in the bead, **rebuilding idle types** was built (growing a slice table under live instances would change the arena's addressing and the instance rows' slices): a `PreUpdate` system (`rebudget_idle_types`) compares each Vfx's recorded `budget_scale` (`DefinedEmitter::budget_scale`, carried over while a type survives) with `VfxQuality::budget_scale` and removes the owned types of any Vfx that no `Runtime` plays; `start` defines them again at the new scale. A type in use is untouched, so a looping effect keeps the budget it started with until it is idle (documented); a reload that rebuilds a type still uses the current scale.

**`vfx_explosion` colour check (prism-9g0.33.8)**

- Not a colour-binding regression. The two fireballs had **different random seeds** (a player's seed hashes its entity id), so the blue one's red-blue balance moved with everything in the window that does not take the `color` parameter: the debris and smoke (`explosion_debris.wesl`, `explosion_smoke.wesl` never read `params[0]`), the scorch decal and the neighbour's red light on the shared ground. Measured with the example's seed override (`PRISM_EXPLOSION_SEED`), the blue balance is -0.05, -0.03, +0.03, -0.05, -0.03 for seeds 7, 1, 2, 3, 4 (the +0.019 V5 saw is seed 2's); the same seed twice gives the same numbers to 1e-3. The check is now seed-independent by construction: both explosions play with **one seed** (7), so they are the same explosion in two colours, and the pair's difference (0.33 to 0.38 over the five seeds) is the parameter alone; it must exceed 0.25 (it was 0.2).

**Snow in `vfx_weather` (prism-9g0.33.6)**

- `weather_snow.wesl` and a `Snow` module (collide = Colliders, fields; no hooks or events: a stuck flake needs none), an emitter with `ParticleCollision::sticking()` and `event_speed: 0`, a second `EmitterSet` played prewarmed on `S` (the script presses it at frame 45). A stuck flake has zero velocity, and `update()` treats "no downward speed" as stuck (it fades over the last quarter of its life instead of feeling the wind), which is the whole trick. The camera moved up (y 5.2) to see the roof's top face; check 5 compares the roof's mean luma before and after (captures at frames 40 and 90) and reads back flakes at rest on the top face (> 100; 582 measured). The rain checks are unchanged; the rain's typed-event latency went from a mean of 2.0 to 3.2 frames with the snow's 2600 particles a second running (still within the "never above 4" bound). Screenshot: `docs/img/v0.6.0/vfx_weather_snow.png`.

**`VfxSim` and a canonical read (prism-9g0.33.13)**

- `prism_test::VfxSim` plays one `VfxPlayer` (a `Vfx` or `EmitterSet`) headless, one frame per fixed step. The fixed-step guarantee of `ParticleSim` (the owner re-feeds a step until the arena processed it) does not carry over, because a `VfxPlayer` advances its own clock every frame; it comes from a **warm-up** instead: the player starts paused (`prism_vfx::player_instances` gives the instances, `ParticleTypes::report().steps` says when each has been processed twice), then the clock is released at 0. `collect::<T>()` / `messages::<T>()` keep `VfxEvent`s and `ParticleEvent<T>`s across frames (a message lives two), `read::<M>()` returns every type of a module in a canonical order (`canonical_key`: the core's words, then the cold struct's bytes), and `ParticleSim::read_canonical()` does the same for one emitter. `prism_test` now depends on `prism_vfx` (a dev-dependency cycle, which cargo allows).

**Per-instance `#[param]` override (prism-9g0.46)**

- The bead's sketch ("a bind table in the frame uniform and generated accessors, without a per-thread copy of the curve tables") is what was built. `ParticleModule::bindable_params()` (the derive: the first eight `f32`/`Vec2`/`Vec3`/`Vec4`/`LinearRgba` `#[param]`s, with their component counts), `ParticleFrame::binds: [UVec4; 8]` (`x` the first float of the instance's parameters, `y` the components, 0 = unbound), the generated `<field>_for(inst: ParticleInstance)` and `instance_param` in the module's WESL (`kernels::bind_functions`; the world pass imports them from the same module), `Emitter::param_binds` set through `ParticleTypes::set_param_binds` (live, not part of `structure_key`), and `Vfx::instance_binds(emitter)` which turns a `bind` into an offset (the packing of `param_slots`). The player sets them when it starts a type and on a reload that keeps the types. The set-level path (`set_field`, `VfxSetParams`) is untouched: `params.<field>` is still the Vfx's default, and a module that reads `<field>_for` gets the per-player value. The frame uniform grew by 128 bytes (`particles` 1M timing: see the A/B below).

**Moved to post-v0.6.0 with a reason (pass 2):** prism-9g0.31 (a frame-exact `seek`: several simulation steps in one frame would need the arena to record more than one step per frame, and the instance-table uploads are asset writes of which only the last of a frame reaches the GPU; a checkpointed state means copying every buffer of every type per instance; the timeline already scrubs by a deterministic fast-forward in steps of up to 0.1 s), prism-9g0.33.2 (several typed event types per module and `emit_event` from `update()`/`spawn()`: both need the event ring where the simulation kernel can reach it, which means moving it into the counters buffer with records tagged by type, a per-type codec and delivery, a change that touches the derive, the arena, the readback and both kernels with no gameplay need yet) and prism-9g0.33.4 (a typed payload through sub-emitter events: it grows `DeathEvent` for every type with children and needs a payload type on the child's module; `#[particle(forward)]` covers four scalar components). They are standalone P4 beads under prism-9g0 with the label `post-v0.6.0`, and the last two go together with the event-ring redesign.

**Found on the way (pass 2):** `vfx_inspector`'s inspector check pauses the demo players with the panel's `Play(false)` in the same frame that it despawns its helper player; the panel's snapshot (which says what is selected) still named the despawned entity, so the command reached nobody and the freeze check saw a player still running. It passed on 8d62155 by frame luck and failed once this pass changed the frame count of an earlier phase; the script now waits six frames after the despawn. The 1M `particles` A/B against 8d62155 (release, `PRISM_GPU_TIMINGS=1`, 600 frames, four alternating pairs, this machine in a slower state than the earlier 3.55 ms): base p50 3.96, 4.09, 4.06, 3.87 ms; now 3.91, 4.10, 3.92, 3.98 ms. No regression.

Polish pass 3 ("inspector, editors and the final gate"), as built. Guide: [`docs/guide/inspector.md`](guide/inspector.md) ("Particles", "VFX") and [`docs/guide/vfx.md`](guide/vfx.md) (sections 3, 23).

**Curves (prism-9g0.20)**

- `Interpolation` gained `Step` and `Hermite`; a `ParticleCurve` keeps, beside its keys, a per-segment override (`Option<Interpolation>`) and per-key explicit tangents (`Option<(T, T)>`), both always as long as the keys (so `insert_key`, `remove_key` and `set_key` keep them with their key). **Hermite** is the cubic spline with the in and out slopes of its end keys; a key with no tangents uses the **auto** slope (the slope between its neighbours, one-sided at the ends), so a plain `Hermite` curve is a smooth curve through the keys, and it can overshoot. The bead said "Hermite or bezier handles": Hermite was built (slopes in value per unit of `t`, which makes `Vec2` and `Vec3` curves work with the same code through `CurveValue::combine`); Bezier handles are the same curve with the slopes scaled by a third of the segment, so they were not built separately. `insert_on_curve` keeps the shape: exact for `Linear` and `Step`, and for `Hermite` by pinning the new key's tangents and its neighbours' (a `Smooth` segment is not exact, as before). The GPU side is untouched: the table is baked from `sample`, so a `Step` is a ramp over one sample (use `#[curve(samples = N)]` for a sharper one).
- `.vfx.ron`: a key is `(t, v)`, `(t, v, Segment)` or `(t, v, Segment, (in, out))` with `Segment` one of `Default`, `Linear`, `Smooth`, `Step`, `Hermite`; a curve may be introduced by `Keys`, `Smooth`, `Step` or `Hermite` (which names the curve's default). `write_value` writes the shortest form, so a curve with no extras reads and writes as before.
- The editor shows the tangent handles of the selected key while a `Hermite` segment touches it, drags them with the rule "both arms move while they are equal, only the dragged one once they differ", and has segment buttons and `in` / `out` fields.

**Undo, clipboard, HDR, keyboard (prism-9g0.21, .22, .23)**

- **Undo and redo are per editor** (`widgets::editing::History`, 100 steps; one gesture is one step, whatever number of `is_final == false` changes it sent; a change from the model is not recorded), not the "inspector-wide stack" of the bead: the Materials panel has no undo to share one with, and a per-editor stack is what the widget can honor on its own. It goes with the editor when the panel rebuilds its controls (a selection change). Copy and paste go through the `EditorClipboard` resource (one curve, one gradient) and work across editors and panels; the system clipboard is not used.
- The strip shader gets an **exposure** (a multiplier 2^EV, `GradientStrip::exposure`) and draws an orange band over what it clips; the stops are never changed by it.
- Tab focus needed only `TabIndex` on the plot and the strip (Feathers already has the dispatch); the focus ring swaps the border token. The arrow nudge is a tenth of the grid step, or a whole step with Shift. Hover uses `Hovered` and `EntityCursor`, repainted by a system between editor redraws.

**VFX panel**

- **Step frame** is a forward seek of 1/60 s, which is exactly one simulation step (a forward seek fast-forwards from the current state in steps of up to 0.1 s), so prism-9g0.33.11's premise ("needs frame-exact seek") only holds for stepping **back**, which is still the seek into the past of prism-9g0.31. The **loop range** is a panel feature over seek: when a playing player's clock reaches the end it seeks to the start (a seek into the past replays hidden, so a range that starts late costs a few frames at each wrap).
- **Spawners and defaults (prism-9g0.33.9)**: `Vfx::{set_spawners, set_param_default}` mutate the asset and its `EmitterSet` in step, and the existing hot reload (`redefine_live`) keeps the live players' particles. `save_vfx` compares each emitter's whole `spawn: [..]` list and each parameter default with what the chain says, and writes a difference through `ron::edit` (`write_spawns`, `write_param`) into the file only, like module fields. **Renderer settings** are not built (prism-9g0.55: every `ParticleRender` variant needs a writer, and a change rebuilds the type), and neither are tracks.
- **GPU time per stage (prism-9g0.33.15)**: the simulation nodes are named after the **module** (`steady`), not the type, and the spawns and the `update()` hooks are the same dispatches, so the panel shows **spawn+update** as one stage and splits a module's node evenly between its types; `classify_node` maps the `PrismTimings` names to `Stage::{Update, Collide, Sort, Draw, Frame}` (the nodes no type owns are "shared"). The open inspector already turns the timings on, so there is no switch. **Budget use over time** is live particles over the arena's budget, per type, for the last 120 frames, as a line of bars.
- **Gizmos (prism-9g0.33.14)**: colored by layer, tag rings, a container arrow, and a measured velocity (the collision pass's rule, one frame late because the panel reads last frame's transforms) as an arrow and a trail. "Hits" are only a flash of all colliders when the types' collision counters grow: the counters are per type, so a hit is not attributed to a collider. Following a moving collider needed nothing else: the gizmos read `GlobalTransform` every frame.
- **Picker footprints and particles-only (prism-9g0.33.12)**: `PickFootprint` (shape, stretch, mesh radius, the cold words of `axis` and `rotation`) is a per-type constant in the pick uniform; the kernel tests the rectangle of a stretched particle along its screen-space velocity, the projected quad of an oriented one and the bounding sphere of a mesh one (the farthest vertex, scaled by the size). A **ribbon** is still a disc of its width at a particle: the strip between two particles needs the previous particle of its ribbon in the kernel (prism-9g0.54). **Particles only** is a panel switch that hides every `Mesh3d` without the new `ParticleDraw` marker (and without a render layer of its own), not a `DebugView` of `prism_debug`: it needed no change in the material path.

**Moved to post-v0.6.0 with a reason (pass 3):** prism-9g0.33.10 (Save as for a whole code-built `Vfx`: every renderer and every track kind needs a writer, and a material built in code has no path and the format has no inline material body; pass 3 built the writers the live-edit path needs, not these), and two new standalone P4 beads under prism-9g0 with the label `post-v0.6.0`: prism-9g0.54 (the picker and ribbon strips) and prism-9g0.55 (renderer settings in the panel and save-back).

**Found on the way (pass 3):** the diagnostics phase of the `vfx_inspector` script resumes the demo players, so a phase that steps frames has to pause them first.

**Final gate of the milestone (pass 3, on eefa115 plus a comment-only doc fix):** `cargo test --workspace --lib --tests --no-fail-fast` in the seven configs (no features 691 tests; `debug` 718; `inspector` 719; `2d` 717; `inspector,2d` 753; `debug,area_lights` 719; `debug,2d` 750), all passing with no flaky failure; doctests with no features and with `2d`; clippy `-D warnings` in the seven configs for the workspace libraries, tests and binaries and for each example one at a time (the examples whose `required-features` a config lacks are skipped by cargo); `RUSTDOCFLAGS=-D warnings cargo doc --no-deps --workspace`; `rustfmt --check` on every file changed since 1536bbd; and every example under its script, including the feature runs and the inspector checks of `grass`, `material2d`, `particle_curves` and `vfx_inspector` (with and without `2d`).

