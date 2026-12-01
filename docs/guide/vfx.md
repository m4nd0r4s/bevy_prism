# GPU particles: `prism_vfx`

`prism_vfx` packages the particle pipeline that Phase 2's `particles` example assembled by hand: spawning, simulation, scene collision, compaction, sorting and instanced drawing, all on the GPU. You write an **effect module** in WESL with `spawn()` and `update()` and spawn a `ParticleEffect`. The examples are [`vfx.rs`](../../crates/bevy_prism/examples/vfx.rs) (fireworks with a sub-emitter and bouncing sparks) and [`particles.rs`](../../crates/bevy_prism/examples/particles.rs) (1M particles, 166 lines).

![vfx](../img/phase-5/vfx.png)

> Baseline: Bevy **0.20.1** and Prism 0.5.0 (Phase 5). The `vfx` feature of `bevy_prism` is on by default, and `PrismPlugins` already includes `PrismVfxPlugin`. Design and deviations in [`docs/phase-5-design.md`](../phase-5-design.md) §5 and "Deviations (Wave 5)". `prism_vfx` only uses Prism's public API (compute, `prism_std`, instances, surface materials): it is also a large example of how to put together the pieces of [advanced compute](advanced-compute.md). Not sure which derive you need? See [choosing a contract](contracts.md).

## 1. An effect

```rust
#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks {
    #[param] speed: f32,
    #[param] gravity: f32,
}

app.add_vfx_module::<Sparks>();
commands.spawn((
    ParticleEffect::new(effects.add(Sparks { speed: 9.0, gravity: 9.8 }))
        .spawn_rate(6_000.0)                       // or .burst(500), or .on_death_of(parent, n)
        .render(VfxRender::billboard(spark_material))
        .sort(VfxSort::BackToFront)                // VfxSort::None for additive
        .collision(VfxCollision { bounce: 0.45, friction: 0.2, floor: Some(0.0), ..default() }),
    Transform::from_xyz(-6.0, 1.2, 1.5),
));
```

```wesl
// assets/vfx/sparks.wesl
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, random_direction};
import prism_generated::sparks;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;                           // at the emitter origin, at rest, 1 s life
    p.vel = random_direction(in.seed) * sparks::params.speed;
    p.life = 0.8 + 0.6 * random(in.seed ^ 0x9u);
    p.color = vec4<f32>(1.0, 0.7, 0.3, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= sparks::params.gravity * in.dt;
    return q;
}
```

`prism_vfx` integrates `pos += vel * dt`, ages the particle and kills it when `age >= life`, **after** your `update()`.

| `Particle` (fixed in v1) | |
|---|---|
| `pos`, `vel` | `vec3<f32>`, in world space |
| `age`, `life` | seconds |
| `color` | `vec4<f32>` (read by the draw) |
| `size` | billboard side, in meters |
| `custom` | free `vec4<f32>` (your own attributes; a sub-emitter's child reads the parent's) |

`SpawnInput` carries `particle` (the default), `index`, `seed`, `time`, `dt`, `origin` and `world_from_local` (the emitter's `GlobalTransform`) and, in a sub-emitter, `from_event` and `parent` (the parent particle at the moment of death). `UpdateInput` carries `index`, `seed`, `time`, `dt` and `origin`. Functions: `random`, `random3`, `random_direction`, `random_in_sphere`, `hash_seed`, `life01(p)` (age from 0 to 1).

| `#[vfx(..)]` | |
|---|---|
| `shader = ".."` | the effect module |
| `capacity = N` | maximum particles (buffers are created with this size) |
| `collide = Depth` | collision with the camera's prepass depth and normals |

## 2. Spawning: rate, burst and sub-emitters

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
    p.vel = in.parent.vel * 0.25 + random_direction(in.seed) * burst::params.speed;
    p.color = vec4<f32>(hsv_to_rgb(vec3<f32>(in.parent.custom.x, 0.75, 1.0)), 1.0);
    return p;
}
```

## 3. Scene collision

With `collide = Depth`, a per-camera kernel (`#[view]` with the prepass depth and normal, the same technique as in [advanced compute](advanced-compute.md) §5, with the math from `bevy_prism::scene::math`) makes particles bounce off what the camera sees. The camera needs `DepthPrepass`, `NormalPrepass` and `Msaa::Off`. The response belongs to the effect, `VfxCollision`:

| Field | |
|---|---|
| `bounce` | fraction of the normal velocity returned |
| `friction` | fraction of the tangential velocity lost |
| `thickness` | minimum thickness behind the surface that still counts as "just crossed" (grows with the frame's displacement) |
| `floor: Some(y)` | the scene floor: below it, where the depth sees nothing (off-screen, behind an object), the particle dies |

Screen-space collision only sees what the camera sees: a particle behind an object does not collide with what is hidden.

## 4. Drawing

`VfxRender::billboard(material)` draws each live particle as a camera-facing quad, with a `SurfaceMaterial` **of your own** through `InstancedMaterial` (forward, transparent, sorted on the GPU with `VfxSort::BackToFront`). The material implements `VfxMaterial` (it receives the instance buffer) and reads the instance from a `#[storage(read)]`:

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/vfx_spark.wesl", model = Unlit, blend = AlphaBlend,
           prepass = false, shadows = false, depth_write = false)]
struct Spark {
    #[param] intensity: f32,
    #[storage(read)] instances: GpuBuffer<InstanceTransform>,
}
impl VfxMaterial for Spark {
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) { self.instances = instances; }
}
// one material asset per effect:
VfxRender::billboard(sparks.add(Spark { intensity: 1.0, instances: gpu.buffer_uninit(1) }))
```

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface};
import bevy_prism::vfx::draw::billboard;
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

## 5. CPU-side counters

`.with_stats()` reads back from the GPU, per effect, a `ParticleEffectStats { frame, alive, inversions, tunnel, born, deaths }` (all from the same frame): alive particles, inversions in draw order, particles below the visible floor, and accumulated spawns and deaths (`deaths` only on an effect with children). The effect's `VfxRuntime` says how many spawns the CPU requested up to a given frame (`spawned_until(frame)`). The `vfx` script uses them to run the checks from §5.3 of the design in a windowed scene: spawned = requested by rate emitters (0 error), live rockets = spawned − dead, 0 inversions, 0 particles tunneling through the floor, and burst spawns = 160 × rocket deaths.

## 6. Per frame

1. `FrameStart`: counters, spawns (rate and burst), `update()` (which rebuilds the dead list and records death events), sub-emitter spawns.
2. Per camera (`AfterPrepass`), with collision or sorting: collision and depth key.
3. `Compact` of the live particles → `RadixSort` (if sorted) → `ArgsFromCount` → instance assembly → indirect draw (`GpuInstances::indirect_at` + `InstancedMaterial`).

Cost, in `particles` (1M, sorted, with collision; M4 Pro): 3.68 ms of GPU per frame, versus 3.62–3.66 ms for the hand-written v0.4.0 version. A particle lives in two buffers (the 32 B core that collision and sorting read, and the appearance, written only when it changes).

## 7. v1 limits

- A fixed particle type (your own attributes go in `custom`); a user-defined layout is left for v2.
- Sorting and collision assume **one** camera; multiple viewpoints and a built-in billboard material (without writing `surface()`) are prism-0cz.47.
- No trails, no per-particle mesh, no distance LOD, no particle-particle physics.
- The simulation uses 8 storage buffers (the WebGPU default limit).

## 8. Running

```sh
cargo run --release -p bevy_prism --example vfx
cargo run --release -p bevy_prism --example particles
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx        # PASS/FAIL
PRISM_GPU_TIMINGS=1 PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example particles
```
