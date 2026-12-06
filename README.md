# Prism

First-class materials and compute shaders for **Bevy 0.20**. The goal is for them to be as easy to use as in Godot or Unity, and as powerful as in Unreal.

> **v0.7.1 Showcase** against Bevy 0.20.1: ten demos that each show several Prism features together, recorded as seamless video loops with the recording mode (`scripts/record.sh`, [guide](docs/guide/recording.md)): `physarum`, `galaxy`, `erosion`, `storm_coast`, `firefly_meadow`, `four_styles`, `material_zoo`, `dissolve`, `spell_arena` and `neon_2d` (see the examples table below). It also fixes black node thumbnails in a real window, `RenderLayers` on `GpuInstances` and the force-field wind's cost at zero turbulence. See the [CHANGELOG](CHANGELOG.md).
>
> **Phase 6 complete** (the shader graph, v0.7.0): build a material, a light model, a post effect or a particle module **without writing WESL** and get the same WESL, the same pipelines and the same cost. A `.pgraph` file is a graph (RON, canonical and diff-friendly); a pure compiler turns it into the user module of the existing contracts (`surface@1` with `vertex()` and `Varyings`, `light@1`, `post()`, `spawn()`/`update()`), as a typed material's `shader`, as a dynamic material that owns its layout, or as a `.mat.ron` instance. 328 nodes (every function of the WESL libraries is one, and so is any function of yours with `/// @node`), subgraphs, light models authored as nodes, a node editor in the inspector (canvas, per-node thumbnails, Problems, Code, copy and paste, save) and **Convert to code** and **Publish as node**. The acceptance demo is the rock of `rock.wesl` rebuilt in 71 nodes and drawn three ways (typed host, dynamic material, exported code), equal to the hand-written one to one level of 255 on 0.04 % of the pixels on Metal. Before: Phase 5 (expansion) and VFX (v0.6.0). See the [shader graph guide](docs/guide/shader-graph.md) and the [CHANGELOG](CHANGELOG.md).

- **Full proposal:** [docs/proposal.md](docs/proposal.md)
- **Guides:** [choosing a contract: which derive do I need?](docs/guide/contracts.md) · [first kernel, from zero to boids](docs/guide/first-kernel.md) · [surface materials, from the first `surface()` to grass (and `.mat.ron`, hot reload, glTF)](docs/guide/materials.md) · [advanced compute (graph, commands, sequences, views, instances, prism_std, recovery, tests)](docs/guide/advanced-compute.md) · [custom lighting and built-in shading models](docs/guide/lighting.md) · [post-processing](docs/guide/post-processing.md) · [2D and sprites](docs/guide/2d.md) · [particles (`prism_particles`, `prism_vfx`)](docs/guide/vfx.md) · [shader debugging](docs/guide/debug.md) · [inspector](docs/guide/inspector.md) · [shader graph (in progress: the format, the compiler, the node library; every node in the generated reference)](docs/guide/shader-graph.md) ([nodes](docs/guide/shader-graph-nodes.md)) · [editor (wgsl-analyzer)](docs/guide/editor-wgsl-analyzer.md)
- **Phase 6 (the shader graph):** [docs/shader-graph-proposal.md](docs/shader-graph-proposal.md) · guide: [docs/guide/shader-graph.md](docs/guide/shader-graph.md) · every node: [docs/guide/shader-graph-nodes.md](docs/guide/shader-graph-nodes.md)
- **Phase 5 (expansion: lighting, post-processing, 2D and VFX):** [docs/phase-5-design.md](docs/phase-5-design.md) · lighting contract in [docs/surface-contract.md](docs/surface-contract.md) §7
- **Phase 4 (assets and tools):** [docs/phase-4-design.md](docs/phase-4-design.md)
- **Phase 3 (surface materials):** [docs/phase-3-design.md](docs/phase-3-design.md) · contract in [docs/surface-contract.md](docs/surface-contract.md)
- **Phase 2 (full compute):** [docs/phase-2-design.md](docs/phase-2-design.md) · performance: [prism_std](docs/perf/prism_std.md), [CPU overhead vs hand-written code](docs/perf/overhead.md)
- **Phase 1 (compute MVP):** [docs/phase-1-design.md](docs/phase-1-design.md) · readback performance in [docs/perf/readback.md](docs/perf/readback.md)
- **Phase 0 (feasibility, complete):** [docs/phase-0.md](docs/phase-0.md) · decisions in [docs/decisions.md](docs/decisions.md) · spikes in `spikes/`
- **Roadmap:** in beads (`bd ready`, `bd list --type epic`, `bd graph`)

## Quick start

```toml
# Cargo.toml (Prism is not published yet: path dependency)
[dependencies]
bevy = "0.20.1"
bevy_prism = { path = "../prism/crates/bevy_prism" }
```

```rust
use bevy::prelude::*;
use bevy_prism::prelude::*;

#[gpu_type(module = "boids::types", auto_pad)]
#[derive(Clone, Copy)]
struct Boid { pos: Vec2, vel: Vec2 }

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/boids.wesl")]
struct Simulate {
    #[storage(read_write)] boids: GpuBuffer<Boid>,
    #[storage_texture(write, format = "rgba8unorm")] image: GpuTexture,
    #[storage(read_write, atomic)] inside: GpuBuffer<u32>,
    #[param] dt: f32,
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    let boids = gpu.buffer(initial_boids());             // Vec<Boid>
    let image = gpu.storage_texture_2d((1024, 1024), TextureFormat::Rgba8Unorm);
    let inside = gpu.counter();
    let k = Simulate { boids: boids.clone(), image: image.clone(), inside: inside.clone(), dt: 1.0 / 60.0 };
    commands.spawn((k, Dispatch::per_element(&boids), RunEvery::Frame));
    commands.spawn(CpuMirror::new(&inside));             // count read back on the CPU
    commands.spawn((Camera2d, Sprite::from_image(image.0)));
}

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins))
        .add_kernel::<Simulate>()
        .add_systems(Startup, setup)
        .run();
}

fn initial_boids() -> Vec<Boid> {
    (0..100_000)
        .map(|i| {
            let a = i as f32 * 2.4;
            let pos = Vec2::splat(512.0) + Vec2::from_angle(a) * (i % 400) as f32;
            Boid::new(pos, Vec2::from_angle(a + 1.6) * 60.0)
        })
        .collect()
}
```

```wgsl
// assets/shaders/boids.wesl: the bindings come from the module generated from the Rust struct
import prism_generated::simulate::{boids, image, inside, dt};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= arrayLength(&boids) { return; }
    var b = boids[id.x];
    b.pos += b.vel * dt;
    boids[id.x] = b;
    textureStore(image, vec2<u32>(b.pos), vec4(1.0));
    if b.pos.x < 512.0 { atomicAdd(&inside[0], 1u); }
}
```

The full walkthrough is in the [guide](docs/guide/first-kernel.md). Ready-made examples (in `crates/bevy_prism/examples/`):

| Example | What it shows | Command |
|---|---|---|
| `game_of_life` | 1024², ping-pong between two `GpuTexture`s | `cargo run -p bevy_prism --example game_of_life` |
| `boids` | 100k boids, `#[variant]`, count via `CpuMirror` | `cargo run -p bevy_prism --example boids` |
| `instances` | 100k cubes animated by a kernel, `GpuInstances` | `cargo run -p bevy_prism --example instances` |
| `fluid` | 512² 2D fluid in a `ComputeSequence` (≈ 50 dispatches, `DoubleBuffer`/`DoubleTexture`, multigrid), mouse | `cargo run --release -p bevy_prism --example fluid` |
| `physarum` | 4M slime-mould agents sense, turn and deposit into an `r32float` storage texture; diffuse and decay kernels, a `SurfaceMaterial` that reads the texture as relief and emissive under a moving light, food at the cursor, the GPU graph ordering it all ([recording](docs/guide/recording.md)) | `cargo run --release -p bevy_prism --example physarum` |
| `galaxy` | a spiral galaxy: 32k self-gravitating stars (tiled shared-memory O(N²), leapfrog, workgroup-reduced energy and momentum) and 262k dust tracers, black-body colors, additive sprites, bloom | `cargo run --release -p bevy_prism --example galaxy` |
| `erosion` | live hydraulic erosion of a 1024² island (pipe model on storage textures, one `ComputeSequence`), a terrain material that blends rock, soil, grass, snow and wet sediment by slope, height and moisture, rain painted with the mouse | `cargo run --release -p bevy_prism --example erosion` |
| `storm_coast` | a lighthouse at dusk in a storm: a sea with vertex swells and depth foam, cliffs, 1M blades of grass, rain with analytic colliders and `on_collision` splashes, lightning as a `Vfx` (a ribbon bolt, a light track, a post flash), force-field gusts, a rotating beam; **one `Wind` global drives the grass, the sea and the rain** ([recording](docs/guide/recording.md)) | `cargo run --release -p bevy_prism --example storm_coast` |
| `firefly_meadow` | a night meadow: 3 900 fireflies from three instances of one type with per-instance tints share one neighbours grid, follow the cursor with an attractor, and **every landing is a typed GPU event that lights the blades of 1M grass around it** | `cargo run --release -p bevy_prism --example firefly_meadow` |
| `four_styles` | one still life under a moving sun, the **light model switched live** between `Lit`, Toon, painterly and pencil hatching, the last three **authored as light nodes** (`kind: Light` graphs shared with `model: Graph(..)`); asserts that the Toon graph is `model: Toon` at 0/255 and that the hatching follows the sun ([recording](docs/guide/recording.md)) | `cargo run --release -p bevy_prism --features inspector --example four_styles` |
| `material_zoo` | five pedestals, five **shader-graph materials** (hologram, depth-glowing force field, refractive glass, ice, lava), each with its graph, its render and its **Convert to code** output (`materials/material_zoo/zoo_*.wesl`) | `cargo run --release -p bevy_prism --example material_zoo` |
| `dissolve` | objects dissolve with a **graph material** whose `threshold` Param is driven over time, and throw embers from **their own mesh surface** (`#[mesh_sampler]`) right at the glowing edge, with a typed GPU event per death and a sub-emitter | `cargo run --release -p bevy_prism --example dissolve` |
| `spell_arena` | three casters trade spells that are all **`.vfx.ron` assets** (ribbon projectiles, impacts with a sub-emitter, light, shake and scorch), the hit detected on the GPU by particles that collide with the shields and write a **typed event**, and a **graph shield** that dissolves from a Param; asserts that every projectile hits, no event is lost, the light rises and decays, the shield follows the hits and a hot reload applies ([recording](docs/guide/recording.md)) | `cargo run --release -p bevy_prism --example spell_arena` |
| `particles` | 1M particles with `prism_particles` and `prism_vfx`: collision against the prepass depth, back-to-front `Compact` + `RadixSort`, instanced draw with alpha blending | `cargo run --release -p bevy_prism --example particles` |
| `surface_basic` | a derived surface material: `#[param]`, `#[texture]` painted by a kernel, `#[variant]` | `cargo run --release -p bevy_prism --example surface_basic` |
| `rock` | mossy rocks: triplanar, moss as a `#[variant]`, wetness via `#[instance]` (rain front) | `cargo run --release -p bevy_prism --example rock` |
| `water` | water: waves in `vertex()`, transmission, depth fade (`bevy_prism::scene`), foam | `cargo run --release -p bevy_prism --example water` |
| `grass` | 1M blades: per-view culling in a kernel (cameras and shadow cascades, `RunInShadowViews`) → `GpuInstances::per_view` + `InstancedMaterial`, wind via `MaterialGlobals`; the grass casts shadows and receives the trees' shadows; `PRISM_GRASS_CAMERAS=2` splits the screen. M4 Pro, v0.3.1 without grass shadows: ≈ 160–166 fps at 1280×720 px and ≈ 122 fps at 2560×1440 px; v0.3.2: cascade culling ≈ +0.9 ms of GPU (fps not measured: screen locked) ([numbers](docs/perf/grass.md)) | `cargo run --release -p bevy_prism --example grass` |
| `material_lab` | Phase 4 demo: edit a `.mat.ron` live in the inspector and save (one line changes), `rocks.glb` with remapped materials, a dynamic lava with a NaN found via F6/F7 | `cargo run -p bevy_prism --example material_lab --features inspector` |
| `shading_models` | the `Lit`, `Custom` (user `light()`), `Toon`, `Foliage` and `Cloth` models with the same `surface()` | `cargo run -p bevy_prism --example shading_models` |
| `post_effects` | `PostProcessMaterial`: outline from prepass depth + normal and a user-written vignette | `cargo run -p bevy_prism --example post_effects` |
| `material2d` | `SurfaceMaterial2d` (animated water, tiles with `#[instance]`, glass with `vertex2d()`) and sprites with `SpriteSurface` | `cargo run -p bevy_prism --features 2d --example material2d` |
| `toon_scene` | Phase 5 demo: `model = Toon` characters with directional and point shadows, `Outline` and vignette | `cargo run -p bevy_prism --example toon_scene` |
| `sprite_game` | Phase 5 demo: `Camera2d`, enemies with flash and dissolve (`SpriteSurface`), `SurfaceMaterial2d` sky, 2D post-processing | `cargo run -p bevy_prism --features 2d --example sprite_game` |
| `neon_2d` | a vector-style 2D shooter that plays itself: **`SpriteSurface`** figures with emissive outlines, a **`SurfaceMaterial2d`** background (nebula, stars, grid), particles from an orthographic camera layered over the `Camera2d`, **bloom and a CRT** post effect; asserts the sprites, the particles and the scanlines by pixels | `cargo run --release -p bevy_prism --features 2d --example neon_2d` |
| `vfx` | Phase 5 demo, ported in VFX V1: fireworks with a sub-emitter, sparks that bounce off the scene, a smoke plume with `StdParticleMaterial` (`prism_particles`, `prism_vfx`) | `cargo run --release -p bevy_prism --example vfx` |
| `graph_rock` | Phase 6 acceptance demo: the rock of `rock.wesl` as code, as a graph with a typed host, as a graph that owns its layout and as exported code, side by side under one rain front, compared pixel by pixel | `cargo run --release -p bevy_prism --example graph_rock` |
| `graph_water` | Phase 6: water in the graph (vertex waves with a `Varying`, scene depth fade, scene colour with `reads_scene_color`) next to `water.wesl` | `cargo run --release -p bevy_prism --example graph_water` |
| `graph_moss`, `graph_data`, `graph_toon`, `graph_lights`, `graph_post`, `graph_particles` | Phase 6: a graph as a dynamic material, per-entity data and textures, light models as nodes, a post effect and a particle module written as graphs | `cargo run -p bevy_prism --example graph_toon` |
| `graph_editor`, `graph_basics` | Phase 6: the node editor in the inspector (`--features inspector`), and a material built from scratch with its commands | `PRISM_INSPECTOR=Nodes PRISM_CANVAS=1 cargo run -p bevy_prism --features inspector --example graph_editor` |
| `headless_sum` | 100M numbers summed without a window (`PrismHeadlessPlugin`) | `cargo run --release -p bevy_prism --example headless_sum` |
| `std_bench` | `prism_std` GPU timings | `cargo run --release -p bevy_prism --example std_bench` |
| `readback_bench` | readback cost | `PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=2000 cargo run --release -p bevy_prism --example readback_bench` |
| `bench_raw_vs_prism` | Prism's CPU overhead vs the same compute written by hand | `cargo run --release -p bevy_prism --example bench_raw_vs_prism` |

```sh
# Smoke test: exits after N frames and prints PASS/FAIL (and the frame time)
PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example particles
# GPU time per frame (PrismTimings) and screenshot
PRISM_GPU_TIMINGS=1 PRISM_SCREENSHOT=shot.png PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example fluid
# Measure fps without vsync and with the window at 1 physical pixel per logical pixel (Retina displays)
PRISM_SCALE_FACTOR=1 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900 cargo run --release -p bevy_prism --example grass
# Record a seamless video loop (webm + mp4 + poster in docs/media/<example>/): docs/guide/recording.md
scripts/record.sh physarum galaxy erosion storm_coast firefly_meadow material_zoo dissolve spell_arena
scripts/record.sh --features inspector four_styles
scripts/record.sh --features 2d neon_2d
```

| `game_of_life` | `boids` |
|---|---|
| ![game of life](docs/img/phase-1/game_of_life.jpg) | ![boids](docs/img/phase-1/boids.jpg) |

| `fluid` | `particles` |
|---|---|
| ![fluid](docs/img/phase-2/fluid.jpg) | ![particles](docs/img/phase-2/particles.jpg) |

![grass](docs/img/phase-3/grass.jpg)

| `rock` | `water` |
|---|---|
| ![rock](docs/img/phase-3/rock.jpg) | ![water](docs/img/phase-3/water.jpg) |

| `material_lab`: slider and Save | `material_lab`: F6 (NaN in magenta) |
|---|---|
| ![material_lab](docs/img/phase-4/material_lab_3_saved.jpg) | ![material_lab NaN](docs/img/phase-4/material_lab_5_nan.jpg) |

| `toon_scene` | `sprite_game` |
|---|---|
| ![toon_scene](docs/img/phase-5/toon_scene.png) | ![sprite_game](docs/img/phase-5/sprite_game.png) |

| `vfx` | `shading_models` |
|---|---|
| ![vfx](docs/img/phase-5/vfx.png) | ![shading_models](docs/img/phase-5/shading_models.png) |

## Core ideas

1. **A single source of truth:** the Rust types (`#[derive(GpuType)]`) generate WESL modules, and shader reflection generates the layouts.
2. **Compute without `RenderApp`:** a dispatch is an entity or a command in the main world. Prism generates the render systems and the ordering by GPU resource.
3. **Contracts:** Rust data plus WESL hooks; the derive says who owns the entry point and the bindings (see [choosing a contract](docs/guide/contracts.md)). For surface materials you write `fn surface(in) -> Surface` and the rest (forward, deferred, prepass, shadow and OIT) is generated, on top of a stable `surface@1` contract; when a contract is not enough, `Kernel` is the primitive underneath.
4. **`GpuBuffer<T>`:** a typed `ShaderBuffer` that flows between compute and materials without going through the CPU.
5. **Tools:** errors with file:line, hot reload, inspector, pixel and thread inspection, headless tests.

## Phases

| Phase | Deliverable |
|---|---|
| 0 | Feasibility spikes against Bevy 0.20 |
| 1 | Compute MVP ✅ (v0.1.0) |
| 2 | Full compute ✅ (v0.2.0) |
| 3 | Surface materials ✅ (v0.3.0, v0.3.1, v0.3.2) |
| 4 | Assets and tools ✅ (v0.4.0) |
| 5 | Expansion (custom lighting, post, 2D, VFX) ✅ (v0.5.0) |
| 6 | Shader graph |
| 7 | Upstream to Bevy |

## License

MIT or Apache-2.0 (to be decided).
