# Prism: first-class materials and compute shaders for Bevy

> **Status:** proposal v0.3 · 2026-11-24 · **Phase 0 complete** (GO) — results in [`docs/phase-0.md`](phase-0.md), decisions in [`docs/decisions.md`](decisions.md)
> **Name:** provisional (`bevy_prism`)
> **Baseline:** **Bevy 0.20** (released 2026-10-08), checked against the release notes and the 0.17→0.18, 0.18→0.19 and 0.19→0.20 migration guides (sources in §23).
> The **⚠️ verify** items were resolved in Phase 0 (spikes against the real 0.20.1 code); the remaining ones are tracked as beads.

---

## 0. Summary

Prism is a set of crates for Bevy 0.20 that makes **materials** and **compute shaders** as easy as in Godot or Unity, and as powerful as in Unreal, without hiding wgpu from those who need it.

The five core ideas:

1. **A single source of truth:** Rust types generate **WESL** modules, and shader reflection generates the layouts. Mismatched bindings become load errors.
2. **Compute without RenderApp:** a dispatch is an entity or a command in the *main world*. Prism generates the **render systems** (the 0.19+ model), the ordering, the bind groups and the pipelines.
3. **Surface materials:** you write `fn surface(in) -> Surface`, and Prism generates forward, deferred, prepass, shadow and OIT. The contract stays stable even when `bevy_pbr` changes internally.
4. **GPU data is ECS data:** `GpuBuffer<T>` is a typed `ShaderBuffer` that flows between compute and materials without going through the CPU.
5. **First-class tooling:** errors with file:line, hot reload of everything, inspector, pixel and thread inspection, value watches in shaders, timings and headless tests.

---

## 1. Baseline: what Bevy 0.20 already offers and what is missing

Bevy has come a long way between 0.17 and 0.20. Prism **does not reimplement** any of that; it builds on top of it.

| Area | Bevy 0.20 already has | What Prism adds |
|---|---|---|
| Language | **Native WESL** (`.wesl`, `import a::b;`, `@if(DEF)`, `constants::NAME`); naga_oil and the `#import/#ifdef` dialect were removed; wgsl-analyzer as LSP | WESL modules **generated from Rust**, `bevy_prism::*` library, Rust↔shader validation, mapped errors |
| Render passes | Render graph replaced by **systems**: `RenderContext` as a `SystemParam`, `ViewQuery<..>`, `Core3d`/`Core2d` schedules with `Core3dSystems::{Prepass, MainPass, EarlyPostProcess, PostProcess}`, `RenderGraph` schedule with `RenderGraphSystems::{Begin, Render, Submit, Finish}`; **weak** ordering by data access (0.20) | Generate these systems automatically from declarative jobs, with ordering **by GPU resource** (which the ECS scheduler cannot see) |
| Buffers | `ShaderBuffer` (formerly `ShaderStorageBuffer`), with data in `AlignedVec`, `bytemuck::NoUninit`, `cast_slice`, `resize`/`resize_buffer`, `ShaderBufferData::Uninitialized` | Typing (`GpuBuffer<T>`), layout validated against the WGSL, automatic padding, double buffers, counters, indirect |
| Pipelines | `BindGroupLayoutDescriptor` in descriptors (layouts created on demand and cached), `SpecializedComputePipelines`, `RenderStartup`, `init_gpu_resource` | Layouts **generated from reflection**, specialization by declared variants, policy for pending pipelines |
| Materials | `bevy_material` crate; `Material`/`MaterialExtension` with `enable_prepass`, `enable_shadows`, `enable_oit`; `AsBindGroup` with `BindGroupBuilder`/`build_bind_group`; partial bindless (checks each material's actual needs) | `surface@1` contract (only the surface; the rest is generated), material as an asset with inheritance, globals, per-instance params, declarative variants |
| 2D | `Material2d`, **`MaterialExtension2d`/`ExtendedMaterial2d`**, sprites on `Mesh2d` with **`SpriteMeshMaterial`** | `SurfaceMaterial2d` and sprites with the same surface/asset/globals model |
| Post-process | **`FullscreenMaterial`** (0.18) with `schedule_configs(..)` (0.19) | `PostProcessMaterial` with standardized access to the scene (depth, normal, motion) and weight-based blending |
| GPU geometry | **Early mesh shaders** (`MeshPipelineDescriptor`, `draw_mesh_tasks`), not integrated with `StandardMaterial` | `GpuInstances` (instances and indirect draws driven by buffers), `GpuMesh`; mesh shaders with surface materials in the future |
| Robustness | **`RenderErrorHandler`** (`Recover`/`StopRendering`/`Ignore`); `FallbackErrorHandler` | Rebuild Prism's resources after a `DeviceLost` (re-upload, re-run of `RunOnce` jobs) |
| Extraction | `bevy_extract` crate, `SyncComponent<RenderApp>`, `#[extract_app(RenderApp)]` | Automatic differential extraction of jobs, params and globals |
| glTF | `bevy_gltf` with no dependency on `bevy_pbr`; produces **`GltfMaterial`** | **Remapping** of `GltfMaterial` to Prism materials at import time |
| Readback | `bevy::render::gpu_readback::{Readback, ReadbackOnce}` (2-frame latency; does **not** survive a recover — spike E/F) | Typed readback, `CpuMirror<T>`, exposed latency, custom recovery-tolerant path |

### The pain points that remain in 0.20

- **Compute is still a lot of work.** It got better (it's a system, not a `Node`), but it still requires `RenderApp`, pipeline resources in `RenderStartup`, specialization, bind groups in `Prepare`, a system with `RenderContext` and manual ordering. On top of that, the scheduler **cannot see** GPU dependencies: two systems that touch the same GPU buffer without an ECS conflict can be reordered by 0.20's weak ordering.
- **Customizing PBR** still requires `ExtendedMaterial` + internal functions, and in 0.20 all the paths changed (for example, `bevy_pbr::forward_io` became `bevy_pbr::render::forward_io`). This kind of breakage is exactly what the `surface@1` contract absorbs.
- **Bindings declared twice** (the `@binding(N)` in WESL and the `#[uniform(N)]` in Rust).
- **Missing: material instances, globals, per-object params, materials as data, a shader graph and debugging tools.**

---

## 2. Design principles

1. **Progressive disclosure, in 4 levels:**
   - **Data:** `.mat.ron`, graph.
   - **Typed API:** `derive`.
   - **Imperative API:** `GpuCommands`.
   - **Regular Bevy render system** with declared access.

   You can always drop down a level.
2. **Main world first:** common cases never require touching the `RenderApp`.
3. **A single source of truth:** Rust → WESL for types, and WESL → layout for bindings.
4. **Stable, versioned contracts:** `bevy_prism::surface@1` does not change when `bevy_pbr` changes.
5. **Native to Bevy 0.20:** the generated code is exactly what an expert would write by hand: systems in `Core3d`/`RenderGraph`, `Material`/`MaterialExtension`, `ShaderBuffer`, `FullscreenMaterial`, standard WESL (**no custom preprocessor**).
6. **Errors on par with the Rust compiler.**
7. **Hot reload for everything.**
8. **No hidden cost:** caches and benchmarks against equivalent hand-written code.

---

## 3. 5-minute tour (end-to-end example)

A field with 1 million grass blades. A compute shader does per-camera culling and writes the visible blades; an instanced material reads that buffer; the wind comes from a global parameter.

```rust
use bevy::prelude::*;
use bevy_prism::prelude::*;

// 1. Type shared Rust <-> WESL (generates the `game::grass` module)
#[gpu_type(module = "game::grass", auto_pad)]   // attribute: inserts padding (a derive can't)
#[derive(Clone, Copy, Default)]
struct Blade { position: Vec3, height: f32, facing: f32, stiffness: f32 }

// 2. Global parameters, visible in ALL shaders and kernels
#[derive(MaterialGlobals, Resource, Default)]
struct Weather { wind_dir: Vec2, wind_strength: f32 }

// 3. Culling kernel (runs PER CAMERA)
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass_cull.wesl", entry = "cull", scope = PerView)]
struct CullGrass {
    #[storage(read)]       all: GpuBuffer<Blade>,
    #[storage(write)]      visible: GpuBuffer<Blade>,
    #[storage(read_write)] args: GpuBuffer<DrawIndirectArgs>,
}

// 4. Surface material
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/grass.wesl", model = Lit, cull = None)]
struct Grass {
    #[param] base: LinearRgba,
    #[param] tip: LinearRgba,
    #[storage(read)] blades: GpuBuffer<Blade>, // fed by the compute
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut mats: ResMut<Assets<Grass>>,
         mut meshes: ResMut<Assets<Mesh>>) {
    let all     = gpu.buffer(generate_blades(1_000_000));
    let visible = gpu.buffer_uninit::<Blade>(1_000_000);   // ShaderBufferData::Uninitialized
    let args    = gpu.buffer(vec![DrawIndirectArgs::for_mesh_vertices(7)]);

    commands.spawn((
        CullGrass { all: all.clone(), visible: visible.clone(), args: args.clone() },
        Dispatch::per_element(&all),
        RunEvery::Frame,
        GpuStage::AfterPrepass,        // becomes a system in Core3d, after Core3dSystems::Prepass
    ));

    commands.spawn((
        Mesh3d(meshes.add(blade_mesh())),
        MeshMaterial3d(mats.add(Grass { base: DARK_GREEN, tip: LIME, blades: visible.clone() })),
        GpuInstances::indirect(&args),
    ));
}

fn wind(time: Res<Time>, mut w: ResMut<Weather>) {
    w.wind_strength = 0.5 + 0.3 * (time.elapsed_secs() * 0.7).sin();
}
```

```wesl
// assets/materials/grass.wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::globals::weather::weather;
import bevy_prism::noise::simplex2;
import bevy_prism::math::rotate_y;
import game::grass::Blade;
import prism_generated::grass::material;   // generated: params + blades, with the right @bindings

fn vertex(in: VertexInput) -> VertexOut {
    let b = material::blades[in.instance_index];
    var out = default_vertex(in);
    let bend = simplex2(b.position.xz * 0.1 + weather.wind_dir * in.time) * weather.wind_strength;
    out.world_position = b.position + rotate_y(in.position * vec3(1.0, b.height, 1.0), b.facing)
                       + vec3(weather.wind_dir.x, 0.0, weather.wind_dir.y) * bend * in.uv.y * in.uv.y;
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = mix(material::params.base.rgb, material::params.tip.rgb, in.uv.y);
    s.roughness  = 0.7;
    s.subsurface = 0.4;
    return s;
}
```

What does **not** appear anywhere: `RenderApp`, `RenderStartup`, `SpecializedComputePipelines`, `BindGroupLayoutDescriptor`, `@binding(N)`, render systems, `.before/.after`, prepass, shadow pass and OIT.

---

## 4. Architecture

```
bevy_prism            (umbrella + feature flags)
├── prism_shader      WESL module generation, reflection (naga), bevy_prism::* library, error mapping
├── prism_gpu         GpuType, GpuBuffer<T> (on top of ShaderBuffer), GpuTexture, DoubleBuffer, readback, capabilities, recovery
├── prism_compute     Kernel, ComputeJob, Dispatch, RunEvery, GpuCommands, ComputeSequence, PrismRenderSystem
├── prism_graph       GPU dependency graph → systems + ordering in RenderGraph/Core3d/Core2d
├── prism_material    SurfaceMaterial (on top of Material/MaterialExtension), 2D/sprite, post (on top of FullscreenMaterial)
├── prism_asset       .mat.ron / .kernel.ron / .pgraph, loaders, hot reload, save-back, glTF remapping
├── prism_std         ready-made GPU algorithms (scan, sort, reduce, compact, blur, mips, JFA…)
├── prism_debug       value watch, pixel/thread inspector, visualization modes, NaN detector
├── prism_inspector   UI (Feathers / bevy_ui; see §13)
├── prism_test        headless harness: kernels, golden images, schedule shuffle
├── prism_nodes       shader graph (final phase)
└── prism_vfx         GPU particles (showcase / dogfooding)
```

All interaction with Bevy's internal APIs is isolated in **`prism_bevy_compat`**, which maps to 0.20 and is the only part that has to be rewritten for each Bevy release.

---

## 5. `prism_shader`: the language layer (native WESL)

### 5.1 `GpuType`: shared types

In 0.20, `ShaderBuffer` uses **bytemuck** (`NoUninit`), no longer encase. That means the **Rust** memory layout is what goes to the GPU, and it has to match WGSL's alignment rules. `GpuType` takes care of that:

```rust
#[gpu_type(module = "game::boids", auto_pad)]   // attribute: rewrites the struct with _padN fields + generates Boid::new(..)
#[derive(Clone, Copy, Default)]
// alternative without rewriting: #[derive(GpuType)] + #[repr(C)] → only validates the layout
pub struct Boid {
    pub position: Vec3,   // WGSL: vec3<f32> has align 16 → the derive inserts 4 bytes after it if needed
    pub velocity: Vec3,
    pub flags: u32,
}
```

- Generates `#[repr(C)]` and padding fields, and implements `bytemuck::Pod` and `NoUninit`.
- **Without `auto_pad`:** if the Rust layout is illegal in WGSL, it produces a **compile error** with a suggestion (`use Vec3A`, `reorder`, or `add #[gpu(auto_pad)]`).
- Generates a **WESL module** from the actual layout, using `@size`/`@align` where needed to match byte for byte:

  ```wesl
  // generated: game/boids.wesl (embedded://game/boids.wesl → importable as game::boids)
  struct Boid { position: vec3<f32>, velocity: vec3<f32>, flags: u32 }
  const BoidState_Idle: u32 = 0u;
  ```
- `#[derive(GpuType)]` enums become `u32` constants.
- Registered via `embedded://`. 0.20 lets you import `embedded://crate/file.wesl` shaders as `crate::file`.
- The same content is written to `target/prism/wesl/` so wgsl-analyzer can resolve the imports in the editor.
- Compile-time asserts (`const _: () = assert!(size_of::<Boid>() == 48)`) compare against the size computed by the WGSL rules.

### 5.2 Reflection

`ShaderReflection` (cached by the hash of the module **after** WESL composition) contains:

- entry points and `@workgroup_size`;
- `override` constants;
- bindings (name, group, slot, type, access);
- structs;
- immediates.

It is the basis for generating 0.20's `BindGroupLayoutDescriptor`, validating typed and dynamic bindings, inferring dispatches and building the inspector UI.

### 5.3 Bindings without numbers (no preprocessor)

0.20 already resolves `constants::NAME` from `UInt` shader defs, for example `@binding(constants::MATERIAL_BIND_GROUP)`. Prism builds on that: for each material or kernel, it generates a **bindings module** with the full declarations.

```wesl
// generated: prism_generated/grass.wesl
import game::grass::Blade;
struct GrassParams { base: vec4<f32>, tip: vec4<f32> }
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: GrassParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> blades: array<Blade>;
```

The user's shader just does `import prism_generated::grass::material;` and uses `material::params`. **No numbers, no duplicated declarations, and it's 100% standard WESL.** Those who prefer can declare them by hand; Prism then only validates.

> ✅ **Confirmed in Phase 0 (spike A):** importing binding `var`s from a generated module works (`import prism_generated::grass::{params, blades};` or `import prism_generated::grass;` + `grass::params`), and `@group(constants::...)` works inside the generated module. Decision D4: bindings always generated, with a validated opt-out.

### 5.4 `bevy_prism::*` library

| Module | Contents |
|---|---|
| `bevy_prism::math` | remap, rotations, quat, matrices, `rotate_y` |
| `bevy_prism::random` | pcg, xxhash32, `rand_f32`, `rand_unit_sphere` |
| `bevy_prism::noise` | value, perlin, simplex 2/3/4D, worley, fbm, curl, domain warp |
| `bevy_prism::sdf` | primitives, ops (smooth union etc.), normal from SDF |
| `bevy_prism::color` | srgb↔linear, oklab, hsv, luminance, blackbody |
| `bevy_prism::uv` | triplanar, parallax, flipbook, polar |
| `bevy_prism::surface` | `Surface`, `SurfaceInput`, `VertexInput/Out`, defaults (§9) |
| `bevy_prism::scene` | depth, normals, motion, scene color, `world_pos_from_depth` (uses `bevy_pbr::prepass::utils` under the hood) |
| `bevy_prism::globals::*` | generated by `MaterialGlobals` |
| `bevy_prism::compute` | indices, bounds check, atomics, subgroups with fallback (`@if(SUBGROUPS)`) |
| `bevy_prism::debug` | `watch`, `is_selected_pixel/thread` (§12) |

The code is written in WESL with `@if` for platform variations, and the modules live in `embedded://bevy_prism/...`.

### 5.5 Errors

```
error[prism::binding]: incompatible type for binding `velocities`
  --> assets/shaders/boids.wesl:14:5
   |
14 |     var<storage, read_write> velocities: array<vec4<f32>>;
   |                                          ^^^^^^^^^^^^^^^^ shader expects 16 bytes/elem
  ::: src/boids.rs:22:5
   |
22 |     #[storage(read_write)] velocities: GpuBuffer<Vec3>,
   |                                        --------------- Rust provides 12 bytes/elem (bytemuck, no padding)
   = help: use GpuBuffer<Vec4>/Vec3A, or a #[derive(GpuType)] with auto_pad
```

- Positions are remapped to the original `.wesl` file **after** module composition. wesl 0.6 only has per-declaration source maps: syntax errors already point at the original, and type and name errors (which come from naga) use Prism's own mapping (declaration + line), prototyped in spike H.
- **Import of a nonexistent module:** Bevy doesn't fail (the shader stays in `ShaderImportNotYetAvailable` forever). Prism detects it and reports it as an error.
- Outputs: terminal, `ShaderError` event, in-game overlay and Bevy's `FallbackErrorHandler`, with no crash. The previous pipeline stays active until the fixed one compiles.

---

## 6. `prism_gpu`: resources

### 6.1 Typed buffers (on top of `ShaderBuffer`)

```rust
fn setup(mut gpu: GpuAssets) {
    let a: GpuBuffer<Boid> = gpu.buffer(vec![Boid::default(); 10_000]);     // ShaderBuffer::from(Vec<T>)
    let b: GpuBuffer<Boid> = gpu.buffer_uninit(10_000);                     // ShaderBufferData::Uninitialized
    let c: GpuBuffer<u32>  = gpu.buffer_desc(GpuBufferDesc::zeroed(1).usage(GpuUsage::STORAGE | GpuUsage::INDIRECT));
    let counter = gpu.counter();                       // GpuBuffer<u32> with atomics in the shader
    let ping    = gpu.double_buffer::<Boid>(10_000);   // DoubleBuffer<Boid>
}
```

- `GpuBuffer<T: GpuType>` = `Handle<ShaderBuffer>` + `PhantomData<T>`, cloneable and serializable.
- CPU access via 0.20's `cast_slice::<T>()` and `cast_slice_mut::<T>()`, **zero-copy**.
- `resize(n)` uses 0.20's `resize` (CPU+GPU) or `resize_buffer` (GPU only).
- `write_range(offset, &[T])` does a partial upload. `fill` and `copy` run as GPU commands.
- **Usages inferred** from the bindings (0.20's `buffer_usage`). Explicit is optional.
- **Recovery policy:**
  - A `GpuBuffer` with `keep_cpu_copy` (the default when there is initial data) is re-uploaded after a `DeviceLost`.
  - GPU-only buffers fire `GpuStateLost` so the app can reinitialize.

### 6.2 Textures

```rust
let field: GpuTexture = gpu.storage_texture_2d(UVec2::new(512, 512), TextureFormat::Rgba16Float);
let vol:   GpuTexture = gpu.storage_texture_3d(UVec3::splat(128), TextureFormat::R32Float);
// GpuTexture deref → Handle<Image>: usable in materials, UI, Sprite
```

### 6.3 Readback

```rust
commands.readback(&counter).once().observe(|t: On<GpuRead<u32>>| info!("alive: {}", t.data()[0]));
commands.readback(&stats).every_frame();
let data: Vec<Boid> = gpu_reader.read(&boids).await;
commands.spawn(CpuMirror::<Stats>::new(&stats_buf));   // .latest(), .frame_age()
```

> ✅ **Phase 0 (spike E):** `Readback`/`ReadbackOnce` exists in 0.20, with 2-frame latency (1M `u32`/frame, 340/340). Prism starts on top of it. ⚠️ **Spike F:** Bevy's staging pool does not survive a `DeviceLost`, so apps with recovery use Prism's own readback (staging ring recreated in `RenderStartup`).

### 6.4 Capabilities and recovery

- `Res<GpuCapabilities>` reports: compute, subgroups, mesh shaders (not supported on the web), timestamp queries, binding array limits (relevant for bindless on Metal) and storage formats.
- **Recovery:** Prism installs a wrapper around the user's `RenderErrorHandler`. On a `Recover` (for example `DeviceLost`):
  - invalidates the caches (layouts, pipelines, bind groups);
  - re-uploads buffers that have a CPU copy;
  - re-runs jobs marked with `rerun_on_recovery`;
  - emits `GpuStateLost`.

---

## 7. `prism_compute`: first-class compute

### 7.1 Level 1: dynamic, by name

```rust
let blur: Handle<Kernel> = assets.load("shaders/blur.wesl#blur_h");

commands.spawn((
    ComputeJob::new(blur)
        .bind("src", image_a.clone())
        .bind("dst", image_b.clone())
        .set("radius", 4.0_f32),       // uniform or override constant
    Dispatch::per_pixel(&image_a),
    RunEvery::Frame,
));
```

### 7.2 Level 2: typed

```rust
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/boids.wesl", entry = "simulate", constants(WG = 128))]
struct SimulateBoids {
    #[storage(ping_pong)] boids: DoubleBuffer<Boid>,   // generates `boids_in` (read) / `boids_out` (write)
    #[storage(read)]      obstacles: GpuBuffer<Obstacle>,
    #[uniform]            params: BoidParams,
    #[texture(sample)]    flow_field: Handle<Image>,
    #[variant]            use_obstacles: bool,         // shader def → `@if(USE_OBSTACLES)` in WESL
}
```

- The `derive` generates:
  - the `prism_generated::simulate_boids` module with the bindings (§5.3);
  - an `impl AsBindGroup` (with `build_bind_group`/`BindGroupBuilder`, the 0.20 API);
  - a `SpecializedComputePipeline` whose key is the `#[variant]`s;
  - access metadata for the graph.
- `Changed<SimulateBoids>` recreates only the bind group. Changing a `#[variant]` swaps the pipeline (cached).

### 7.3 Dispatch, scheduling and scope

```rust
Dispatch::threads(10_000) | ::threads_3d(..) | ::workgroups(..) | ::per_element(&buf) | ::per_pixel(&img) | ::indirect(&args, off)

RunEvery::Frame | RunEvery::FixedHz(60.0) | RunEvery::Fixed     // Fixed = follows FixedUpdate
RunOnce | RunOnChange | RunManual
Paused                                                          // marker

// WHERE it runs
GpuStage::FrameStart        // RenderGraph schedule, .before(camera_driver)
GpuStage::BeforePrepass     // Core3d, before Core3dSystems::Prepass  (per camera)
GpuStage::AfterPrepass      // Core3d, after Prepass, before MainPass
GpuStage::AfterMainPass     // Core3d, between MainPass and EarlyPostProcess
GpuStage::PostProcess       // Core3d, in PostProcess
GpuStage::FrameEnd          // RenderGraph, .after(camera_driver).in_set(RenderGraphSystems::Render)

// HOW MANY times
Scope::Global               // once per frame (default for FrameStart/FrameEnd)
Scope::PerView              // once per camera; the kernel receives the view (ViewQuery) → culling, screen effects
```

`Scope::PerView` builds on the 0.19+ model: the generated system runs inside `Core3d` (or `Core2d`) and receives `ViewQuery<..>`. `#[view]` bindings give access to that camera's view uniform, depth and prepass textures.

**Pending pipeline policy:** `SkipUntilReady` (default), `BlockOnFirstUse` or `Fallback(kernel)`.

### 7.4 Level 3: imperative (`GpuCommands`)

```rust
fn explode(mut gpu: GpuCommands, q: Query<&Emitter>, keys: Res<ButtonInput<KeyCode>>) {
    if keys.just_pressed(KeyCode::Space) {
        for e in &q {
            gpu.dispatch(SpawnBurst { particles: e.buffer.clone(), count: 500, origin: e.pos })
               .threads(500)
               .stage(GpuStage::FrameStart)
               .label("burst");
        }
    }
}
```

### 7.5 Multipass sequences

```rust
let sim = ComputeSequence::new("fluid")
    .step(Advect { .. },     Dispatch::per_pixel(&vel))
    .step(Divergence { .. }, Dispatch::per_pixel(&vel))
    .repeat(40, |s, _| s.step(Jacobi { .. }, Dispatch::per_pixel(&pressure)).swap(&pressure))
    .step(Project { .. },    Dispatch::per_pixel(&vel));
commands.spawn((sim, RunEvery::Frame));
```

### 7.6 Level 4: regular Bevy render systems, integrated into the graph

In 0.20, a custom pass **already is** a system with `RenderContext`. Prism doesn't invent a new trait: you write a regular system and declare what it accesses on the GPU.

```rust
fn my_pass(view: ViewQuery<&ViewTarget>, mut ctx: RenderContext, res: PrismResources) {
    let buf = res.buffer(&MY_BUFFER);            // GpuBuffer resolved to the wgpu::Buffer
    let enc = ctx.command_encoder();
    /* ... raw wgpu ... */
}

app.add_prism_render_system(
    Core3d,
    my_pass.gpu_reads(&input).gpu_writes(&output),  // joins Prism's dependency graph
);
```

### 7.7 Compute → render bridge

```rust
GpuInstances::count(10_000)                  // the shader reads the buffer by instance_index
GpuInstances::indirect(&draw_args)           // count decided by the GPU
GpuMesh::new(&vertices, &indices).indirect(&args)   // geometry generated on the GPU
```

Mesh shaders (introduced in 0.20, not integrated with `StandardMaterial` and not supported on the web) come in Phase 5 as `MeshTaskKernel` + surface material (§9.10).

### 7.8 Headless

```rust
App::new().add_plugins((MinimalPlugins, PrismHeadlessPlugin)).add_systems(Startup, run_sim).run();
```

Uses the 0.18+ feature collections (`default-features = false` + minimal render) for windowless GPGPU.

---

## 8. `prism_graph`: GPU dependencies → system ordering

In 0.20, **the order of render systems is the order of commands on the GPU**, and weak ordering (`chain_weak`, `before_weak`, `after_weak`) only orders systems with **conflicting ECS access**. GPU buffers don't show up as ECS access, so without Prism it's easy for the scheduler to reorder two dispatches that depend on each other.

Prism solves it like this:

1. **Collection:** gathers the jobs, sequences, commands and `add_prism_render_system` systems, plus the **consumers** (materials and `GpuInstances` that read buffers).
2. **Per-resource access:** `read`, `write` or `read_write` for each `GpuBuffer` and `GpuTexture`.
3. **DAG:** writer→reader, reader→writer (WAR) and writer→writer in submission order.
4. **Stage:** an explicit one is respected. Without one, it is inferred as "as late as possible before the first consumer" (for example, a compute that feeds a material's geometry goes before `Core3dSystems::Prepass`).
5. **Materialization:**
   - Each stage becomes a Prism **executor system** registered in the right schedule (`RenderGraph` or `Core3d`/`Core2d`), with **strong ordering** (`.after()`/`.before()`) relative to Bevy's systems (for example, `.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass)`).
   - Inside the executor, Prism records the dispatches in topological order and groups the ones with no dependencies into a single `ComputePass`.
   - User systems (§7.6) get `.after()`/`.before()` generated from the DAG.
6. **Conflicts:** cycles and ambiguous writes produce an error with the full path; `GpuOrder::after("label")` resolves them.
7. **Tests:** `prism_test` runs with 0.20's `ScheduleBuildSettings::shuffle_seed` (`debug` feature) to make sure no GPU dependency relies on accidental ordering.
8. **Observability:** per-node timestamps, labeled debug groups, DOT dump and visualization in the inspector.

---

## 9. `prism_material`: surface materials

### 9.1 The `bevy_prism::surface@1` contract

```wesl
struct SurfaceInput {
    world_position: vec3<f32>, world_normal: vec3<f32>, world_tangent: vec4<f32>,
    uv: vec2<f32>, uv_b: vec2<f32>, color: vec4<f32>,
    view_dir: vec3<f32>, screen_uv: vec2<f32>, frag_coord: vec4<f32>,
    is_front_facing: bool, instance_index: u32, time: f32,
}

struct Surface {
    base_color: vec3<f32>, alpha: f32,
    metallic: f32, roughness: f32, reflectance: f32,
    normal: vec3<f32>, normal_space: u32,       // tangent (default) | world
    emissive: vec3<f32>, occlusion: f32,
    clearcoat: f32, clearcoat_roughness: f32,
    anisotropy: f32, anisotropy_dir: vec2<f32>,
    transmission: f32, thickness: f32, ior: f32,
    subsurface: f32, subsurface_color: vec3<f32>,
    custom: vec4<f32>,
}

fn surface(in: SurfaceInput) -> Surface;          // required
fn vertex(in: VertexInput) -> VertexOut;          // optional
// custom varyings: optional `Varyings` struct in the user's module, detected via reflection
```

From the **same** `surface()`, Prism generates:

| Pass | In 0.20 |
|---|---|
| Prepass (depth/normal/motion) | Controlled by `Material::enable_prepass`; only computes `alpha` (if masked) + normal |
| Shadow | `Material::enable_shadows`; only `vertex()` + `alpha` |
| Forward | Calls Bevy's PBR via `import bevy_pbr::render::...` (0.20 paths) |
| Deferred | Packs `Surface` into Bevy's GBuffer |
| **OIT** | `Material::enable_oit`; Prism does the `@if(MATERIAL_OIT_ENABLED)` and calls `oit_draw` with **premultiplied** color (as 0.20 requires), supporting `Blend`/`Premultiplied`/`Add` |

> **Why it's stable:** the `bevy_pbr::*` paths changed in 0.20 (for example, `forward_io` moved to `bevy_pbr::render::forward_io`). With Prism, that change lives **only** in the generated template; the user's `surface()` doesn't change. Golden tests (§14) guarantee visual equivalence.

### 9.2 Declaration in Rust

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/rock.wesl", model = Lit, blend = Opaque)]
struct Rock {
    #[param] tint: LinearRgba,
    #[param(range = 0.0..=1.0, ui = "slider")] moss_amount: f32,
    #[texture(srgb)] albedo: Handle<Image>,
    #[texture(normal_map)] normal: Option<Handle<Image>>,   // None → @if(HAS_NORMAL) = false
    #[texture] moss: Handle<Image>,
    #[variant] triplanar: bool,                              // → @if(TRIPLANAR)
    #[variant] quality: Quality,                             // → @if(QUALITY_HIGH) / constants::QUALITY
    #[instance] wetness: f32,                                // per entity (§9.5)
}
```

```wesl
// assets/materials/rock.wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::uv::triplanar_sample;
import prism_generated::rock::material;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    @if(TRIPLANAR)
    let base = triplanar_sample(material::albedo, material::albedo_sampler, in.world_position, in.world_normal, 0.5).rgb;
    @else
    let base = textureSample(material::albedo, material::albedo_sampler, in.uv).rgb;

    let up   = saturate(in.world_normal.y);
    let moss = textureSample(material::moss, material::moss_sampler, in.uv).rgb;
    s.base_color = mix(base * material::params.tint.rgb, moss, up * material::params.moss_amount);
    s.roughness  = mix(0.8, 0.2, material::instance().wetness);
    return s;
}
```

> ✅ **Phase 0 (spike C):** `@if/@else` on consecutive `let`/`return` works. All imports (including conditional ones) must come before any declaration.

**Implementation:** `#[derive(SurfaceMaterial)]` generates an `impl Material` (`bevy_material` crate) with:

- the generated shaders;
- `enable_prepass`, `enable_shadows` and `enable_oit` derived from `blend` and the attributes;
- `specialize` from the `#[variant]`s;
- `AsBindGroup` (bindless when the material fits within the limits; 0.20 already decides this based on the material's actual needs).

### 9.3 Shading models

- `Lit`, `Unlit`.
- `Custom`: `fn light(s, l: LightSample, ctx) -> vec3` and `fn ambient(s, ctx) -> vec3`. Prism wraps Bevy's clustered light loop.

  > ✅ **Phase 0 (spike D):** feasible **without upstream changes**. The template reimplements the light loop (~90 lines) using only public functions (`clustering::*`, `shadows::fetch_*_shadow`, `getDistanceAttenuation`) and calls the user's `light()` per light; `light_std::standard()` reproduces PBR within 1/255. Still missing: verified spot lights, contact shadows, lightmaps, env maps and clearcoat.
- Built-in shading models in `prism_std`: `Toon`, `Foliage`, `Cloth`.

### 9.4 Blend and state

`blend = Opaque | Masked(0.5) | AlphaBlend | Premultiplied | Additive | Multiply`, mapped to `bevy_material`'s `AlphaMode`, plus `cull`, `depth_write`, `depth_test`, `sort_bias` and `oit: bool`.

### 9.5 Per-instance parameters

`#[instance]` fields go into a generated struct (`RockInstance`) stored in a per-instance buffer, indexed by 0.20's `MeshTag` (`MeshTag::new(slot)`). **Batching is not broken.**

```rust
commands.spawn((Mesh3d(m), MeshMaterial3d(rock.clone()), RockInstance { wetness: 0.9 }));
```

> ⚠️ verify whether using `MeshTag` as the index conflicts with the user's own uses of it. The alternative is a buffer indexed by the mesh's instance index.

### 9.6 Global parameters

```rust
#[derive(MaterialGlobals, Resource, Default)]
struct Weather { wind_dir: Vec2, wind_strength: f32, wetness: f32, snow: f32 }
app.add_material_globals::<Weather>();
```

- Available via `import bevy_prism::globals::weather::weather;` in every material and kernel.
- Extracted via `ExtractResource`. Since 0.19+ supports **immutable resources**, a global declared immutable is uploaded only once.

### 9.7 Variants and precompilation

- `#[variant]` accepts `bool`, enums and `Option<Handle>`, and becomes a shader def (`@if(NAME)` or `constants::NAME`).
- **Stripping:** only the variants in use are compiled.
- **Pre-warm:** `prism.prewarm(&handles)` + a persistent registry of seen variants (`prism_pipelines.ron`) + wgpu's pipeline cache where available.

### 9.8 Materials reading compute output

`#[storage(read)]` and `GpuBuffer`/`GpuTexture` in a material work just like in a kernel, and the graph (§8) guarantees the ordering.

### 9.9 Other material types

| Prism type | Built on (0.20) | User function |
|---|---|---|
| `PostProcessMaterial` | **`FullscreenMaterial`** + `schedule_configs` | `fn post(in: PostInput) -> vec4` with `bevy_prism::scene::*`; `#[post(stage = BeforeTonemap \| AfterTonemap)]`, `weight` |
| `SurfaceMaterial2d` | **`MaterialExtension2d` / `ExtendedMaterial2d`** on top of `ColorMaterial` | `fn surface2d(in) -> Surface2d` |
| `SpriteSurface` | **`SpriteMeshMaterial`** (sprites on `Mesh2d`, with `Sprite::alpha_mode`) | `fn sprite(in) -> vec4`, with access to `sample_sprite_texture`/`get_final_color` |
| `UiSurfaceMaterial` (its own derive: `UiMaterial` is another Bevy trait) | `UiMaterial` | `fn ui(in) -> vec4` |
| decals (a `SurfaceMaterial` attribute, not a derive; [decisions D8](decisions.md#d8--when-a-new-derive-is-justified)) | Bevy decals | `surface()` (the same hook) |
| `SkyMaterial` | skybox / atmosphere | `fn sky(dir) -> vec3` |

### 9.10 Future: surface in mesh shaders

When geometry comes from a `MeshTaskKernel` (task + mesh shader via `MeshPipelineDescriptor`), the same `surface()` is reused in the fragment stage. This is deferred to Phase 5+, because 0.20 does not yet integrate mesh shaders with materials.

---

## 10. `prism_asset`: materials and kernels as data

### 10.1 Base material and instances

```ron
// assets/materials/rock.mat.ron
(
    type: "game::Rock",
    params:   { tint: Rgba(0.6, 0.55, 0.5, 1.0), moss_amount: 0.3 },
    textures: { albedo: "textures/rock_a.ktx2", moss: "textures/moss.ktx2" },
    variants: { triplanar: true, quality: High },
)

// assets/materials/rock_mossy.mat.ron
( parent: "materials/rock.mat.ron", params: { moss_amount: 0.9 } )
```

- Same variants mean the same pipeline, and with bindless they go into the same batch.
- Editing via `Assets::get_mut`, which in 0.19+ returns `AssetMut` and only emits `Modified` when there is an actual change. Prism compares before writing to avoid needless re-uploads.

### 10.2 Dynamic material

```rust
let m: Handle<DynamicSurfaceMaterial> = assets.load("materials/lava.mat.ron");   // `shader: "..."` with no Rust type
dyn_mats.get_mut(&m).unwrap().set("flow_speed", 2.0)?;
```

### 10.3 glTF remapping

Since 0.19, glTF produces a `GltfMaterial` (with no dependency on PBR). Prism registers a mapper:

```rust
app.add_gltf_material_mapper(|gltf: &GltfMaterial, label: &str| -> Option<PrismMaterialRef> {
    if gltf.name.as_deref()?.starts_with("rock") { Some(load("materials/rock.mat.ron").with_texture("albedo", gltf.base_color_texture.clone()?)) }
    else { None }   // None → falls back to StandardMaterial (/std)
});
```

You can use rules by name, by glTF extension (`extras`) or a `gltf_material_map.ron` file. It's the equivalent of the "material remap" on import in Unity and Unreal.

### 10.4 Hot reload

| Change | Cost |
|---|---|
| Parameter | Uniform upload |
| Texture | Rebind |
| Variant | Pipeline swap (cached) |
| `.wesl` body | Recompiles the affected pipelines; the old one stays active until the new one is ready |
| Layout / bindings | Regenerates the `prism_generated::*` module, layouts and bind groups, and revalidates |
| Changed import | WESL module dependency graph; recompiles only the dependents |

Save-back: the inspector writes edits back to the `.mat.ron`.

> **Future:** once Bevy ships the `.bsn` loader, materials and kernels can also be declared in BSN, alongside scenes.

---

## 11. `prism_std`: ready-made algorithms

```rust
gpu.run(prism_std::scan::ExclusiveSum::new(&counts, &offsets));
gpu.run(prism_std::sort::RadixSort::new(&keys).values(&ids));
gpu.run(prism_std::reduce::Sum::new(&values, &out));
gpu.run(prism_std::compact::Compact::new(&src, &flags, &dst, &count));
gpu.run(prism_std::histogram::Histogram::new(&data, &bins));
gpu.run(prism_std::image::GaussianBlur::new(&img, 4.0));
gpu.run(prism_std::image::GenerateMips::new(&img));    // or reuse 0.20's DownsamplePipeline
gpu.run(prism_std::image::JumpFlood::new(&seeds, &sdf_out));
gpu.run(prism_std::indirect::ArgsFromCount::new(&count, &args, 64));
```

Uses subgroups via `@if(SUBGROUPS)`, with a shared-memory fallback. Each algorithm ships with a test against the CPU and a benchmark.

---

## 12. `prism_debug`

Since WESL is now standard, Prism does **not** use a custom preprocessor. Debugging is done with regular functions.

### 12.1 Value watch

```wesl
import bevy_prism::debug;
if debug::is_selected_thread() {           // thread or pixel picked in the inspector
    debug::watch(0u, b.velocity);          // up to N slots: f32, vec2/3/4, u32, i32
    debug::watch(1u, d);
}
```

```rust
commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]));
```

The values show up in the inspector and in the log. Everything sits inside `@if(PRISM_DEBUG)` and disappears in the release variant.

### 12.2 Pixel and thread inspector

- Clicking a pixel shows `SurfaceInput` and `Surface` at that pixel, plus the lighting result. It works through a debug variant that writes the values to a buffer when `frag_coord == selected`.
- For compute, you pick the `global_invocation_id`.

### 12.3 Visualization modes and other tools

- Modes: base color, normal, roughness, metallic, AO, emissive, overdraw, material and variant id, complexity.
- **NaN/Inf detector.**
- Automatic labels/debug groups on every pass (RenderDoc, PIX, Xcode).
- **Integration with render recovery:** the panel shows 0.19+'s typed GPU errors (`ErrorType::Validation` etc.) attributed to the job or material that caused them.

---

## 13. `prism_inspector` (UI)

| Panel | Contents |
|---|---|
| Materials | List, live parameters (typed via reflection), variants, preview, "Save" |
| Compute | Jobs and sequences: state, pause, frame step, timings, scope (global/per view) |
| Buffers | Struct-aware table (`GpuType`), histogram, plot |
| Textures | Channels, mip, 3D slice, exposure, value under the cursor |
| Graph | GPU DAG → generated systems and final order |
| Errors | Shader errors (clickable file:line) and GPU errors |

**UI:** 0.20 already has a mature **Feathers** (color input, list views, dropdowns, menus) and `EditableText`. Recommendation: build the inspector in **Feathers/bevy_ui** (native, no egui dependency, and aligned with Bevy's future editor), with a UI-less core (`prism_inspector_core`). egui remains an optional alternative.

---

## 14. `prism_test`

```rust
#[prism_test]   // skipped if there is no adapter; CI uses lavapipe/WARP
fn exclusive_sum_matches_cpu(gpu: &mut GpuTestContext) {
    let input = gpu.buffer(vec![1u32; 4096]);
    let out   = gpu.buffer_uninit::<u32>(4096);
    gpu.run(ExclusiveSum::new(&input, &out));
    assert_eq!(gpu.read(&out), (0..4096).collect::<Vec<u32>>());
}

#[prism_test(shuffle_seeds = 16)]   // 0.20's ScheduleBuildSettings::shuffle_seed
fn boids_order_independent(gpu: &mut GpuTestContext) { /* same result across 16 system orderings */ }

#[prism_test]
fn rock_material_golden(gpu: &mut GpuTestContext) {
    let img = gpu.render_material_preview::<Rock>("materials/rock.mat.ron", PreviewScene::Sphere);
    gpu.assert_golden("rock_sphere", &img, Tolerance::perceptual(0.01));
}
```

---

## 15. `prism_nodes`: shader graph

- The graph is an asset (`.pgraph`) that compiles to **standard WESL** using the `surface@1` contract.
- **Nodes defined by WESL functions with metadata in a sidecar** (`noise.nodes.ron`) or in doc comments (`/// @node(...)`, which are just comments and don't break WESL):

  ```wesl
  /// @node(category = "Noise", name = "FBM")
  /// @param(octaves, range = 1..8, default = 4)
  fn fbm(p: vec3<f32>, octaves: i32) -> f32 { ... }
  ```
- Subgraphs become functions; "Convert to code" exports WESL; there is a per-node preview.
- Compute graphs come later.
- **UI:** Feathers (pan/zoom, nodes and connections as widgets).

---

## 16. `prism_vfx` (showcase)

GPU particles built **only** with the public API: `spawn → update → compact → sort → draw (GpuInstances::indirect)`, plus collision with the prepass depth via `Scope::PerView`. It serves as dogfooding: if it's painful to write, that's a bug in the API.

---

## 17. How it all works in a frame (Bevy 0.20)

```
MAIN WORLD
 ├─ user systems: components (Kernel, Dispatch, materials), globals, GpuCommands
 ├─ PrismSystems::Prepare (PostUpdate)
 │    • validates bindings vs reflection (error → event; job marked "Error")
 │    • change detection → dirty bind groups/uniforms; RunOnce/OnChange/FixedHz → "dispatch this frame?"
 └─ ExtractSchedule (bevy_extract; SyncComponent<RenderApp>, #[extract_app(RenderApp)])
      • differential extraction of jobs, commands, params, globals, readbacks

RENDER WORLD
 ├─ RenderStartup: Prism base resources (init_gpu_resource), layouts of the embedded modules
 ├─ Render schedule
 │    • RenderSystems::Specialize → pipelines (SpecializedComputePipelines / Material specialize)
 │         pending → PipelinePolicy
 │    • RenderSystems::Prepare → bind groups (cache by layout + ids/generations), differential uploads
 │    • prism_graph: per-resource DAG → per-stage execution plan
 ├─ RenderGraph schedule (Begin → Render → Submit → Finish)
 │    • FrameStart executor   (.before(camera_driver))
 │    • Core3d / Core2d per camera:
 │         BeforePrepass → [Core3dSystems::Prepass] → AfterPrepass → [MainPass] → AfterMainPass
 │         → [EarlyPostProcess] → [PostProcess] (+ PostProcessMaterial via FullscreenMaterial)
 │      each executor = one system with RenderContext (+ ViewQuery for Scope::PerView),
 │      with STRONG ordering against Bevy's systems
 │    • FrameEnd executor → readback copies (staging ring)
 └─ async map → GpuRead<T> in the main world N frames later

ERRORS
 • shader error → ShaderError + overlay; old pipeline kept
 • GPU error → RenderErrorHandler (Prism wrapper) → Recover: invalidate caches, re-upload, re-run
```

---

## 18. Comparison

| Capability | Bevy 0.20 | Godot | Unity | Unreal | **Prism** |
|---|---|---|---|---|---|
| Surface-only material | ⚠️ ExtendedMaterial + internals | ✅ `fragment()` | ✅ Shader Graph | ✅ Material Editor | ✅ `surface()` |
| Custom lighting | ⚠️ hard | ✅ `light()` | ⚠️ | ⚠️ | ✅ `light()` |
| High-level post-process | ✅ `FullscreenMaterial` | ✅ | ✅ | ✅ | ✅ + standardized scene access |
| Customizable 2D/sprite materials | ✅ `MaterialExtension2d`, `SpriteMeshMaterial` | ✅ | ✅ | – | ✅ same model as 3D |
| Material instances | ❌ | ⚠️ | ✅ | ✅ | ✅ `.mat.ron` + parent |
| Per-object params without breaking batching | ⚠️ manual (`MeshTag`) | ✅ | ✅ MPB | ✅ | ✅ `#[instance]` |
| Global params | ❌ manual | ✅ | ✅ | ✅ MPC | ✅ `MaterialGlobals` |
| glTF material remapping | ⚠️ manual (`GltfExtensionHandler`) | ✅ | ✅ | ✅ | ✅ mapper/file |
| Compute in a few lines | ⚠️ better (system), still verbose | ⚠️ | ✅ | ⚠️ | ✅ |
| Automatic compute↔render ordering | ❌ (weak ordering can't see the GPU) | ❌ | ⚠️ | ✅ RDG | ✅ |
| Shared CPU↔GPU types | ❌ | ❌ | ❌ | ⚠️ | ✅ `GpuType` (bytemuck + WESL) |
| Language with modules | ✅ WESL | ⚠️ | ⚠️ HLSL includes | ⚠️ | ✅ WESL + `bevy_prism::*` |
| Device-lost recovery | ✅ `RenderErrorHandler` | ⚠️ | ✅ | ✅ | ✅ + restoring Prism's resources |
| Ready-made GPU algorithms | ❌ | ❌ | ⚠️ | ✅ | ✅ |
| Value debugging in shaders | ❌ | ❌ | ❌ | ⚠️ | ✅ `debug::watch` |
| Headless shader tests | ❌ | ❌ | ⚠️ | ⚠️ | ✅ (+ schedule shuffle) |
| Shader graph | ❌ | ✅ | ✅ | ✅ | ✅ (phase 6) |

---

## 19. Roadmap

Sizes are relative (S < M < L < XL). Each phase has an **acceptance demo**.

| Phase | Deliverable | Size | Acceptance demo |
|---|---|---|---|
| **0. Spikes on 0.20** ✅ complete | (a) WESL module generated via `embedded://` and importable; importing a binding `var` across modules; (b) executor system in `Core3d` and in `RenderGraph`, with strong ordering and `Scope::PerView` with `ViewQuery`; (c) `surface()` → template calling `bevy_pbr::render::*` (forward + prepass + OIT); (d) light loop with a `light()` callback; (e) existence and API of `Readback` in 0.20; (f) behavior of `RenderErrorHandler::Recover` with Prism resources | S–M | 6 prototypes + feasibility report |
| **1. Compute MVP** | `GpuType` (bytemuck + auto_pad + WESL), `GpuBuffer<T>`/`GpuTexture` on top of `ShaderBuffer`, `derive(Kernel)`, `Dispatch`, `RunEvery/Once`, `GpuStage`, typed readback, mapped errors | M | Game of Life + 100k boids with the count read back on the CPU, **< 80 lines of Rust** |
| **2. Full compute** | `ComputeJob`, `GpuCommands`, `DoubleBuffer`, sequences, indirect, `Scope::PerView`, per-resource graph, `add_prism_render_system`, `prism_std`, `prism_test` (+ shuffle), headless, recovery, timings | L | 2D fluid + 1M particles with sorting and depth collision |
| **3. Surface materials** | `SurfaceMaterial` (on top of `bevy_material`), `surface@1` (forward/deferred/prepass/shadow/OIT), Lit/Unlit, `vertex()`, blend, `#[instance]`, `MaterialGlobals`, variants, `GpuInstances` | L | Grass field (§3) + mossy rock + water |
| **4. Assets and tooling** | `.mat.ron`, instances, `DynamicSurfaceMaterial`, glTF remapping, full hot reload, inspector (Feathers), `debug::watch`, pixel/thread inspector, pre-warm | L | Edit a material live and save it; import a glTF with remapped materials; debug a NaN |
| **5. Expansion** | custom `light()`, `PostProcessMaterial` (on top of `FullscreenMaterial`), `SurfaceMaterial2d`/`SpriteSurface`, decal/sky/UI, `prism_vfx` v1, mesh shader experiment | L | Toon scene with outlines, a 2D game with custom sprites, particles |
| **6. Shader graph** | `.pgraph`, nodes from WESL, subgraphs, preview, export to code, Feathers UI | XL | Rock recreated in the graph with a pixel-identical result |
| **7. Upstream** | RFCs and PRs to Bevy: `GpuType`, GPU-resource ordering, surface contract, kernel API | – | Parts of Prism become official API |

---

## 20. Risks and mitigation

| Risk | Impact | Mitigation |
|---|---|---|
| 0.21 (probably in early 2027) changes the render APIs again; the pace is about 2 releases a year, with large renames (render graph, ShaderBuffer, WESL paths) | High | `prism_bevy_compat`; Prism version pinned per Bevy version; CI against Bevy's `main` to get ahead of changes |
| `surface@1` depends on internal WESL functions of `bevy_pbr` | High | Template maintained by Prism + golden tests; propose an official "surface hook" upstream |
| Custom lighting needs a hook in the light loop | Low (was Medium) | ✅ Spike D: reimplementation of the loop using public functions + golden test; optional upstream PR |
| Importing a binding `var` across WESL modules might not be supported | ✅ Resolved | Spike A: it works |
| WESL source maps for errors | Low | Spike H: custom per-declaration + line mapping, already prototyped |
| Bevy's `Readback` doesn't survive a recover | Medium | Spike F: custom recovery-tolerant readback (bead in Phase 2) |
| 0.20's weak ordering reordering Prism's systems | Medium | Executors with **strong** ordering + tests with `shuffle_seed` |
| No compute on WebGL2; no mesh shaders on the web | Low | `GpuCapabilities` + configurable policy |
| Bindless with `binding_array` slower on Metal (0.19 note) | Low | Prism respects Bevy's bindless decision; exposes `#[material(bindless = Auto \| Off)]` |
| Huge scope | High | Phases with demos; Phase 1 alone is already publishable |

---

## 21. Open decisions

1. **Name:** Prism? Something else?
2. **Versioning policy:** support only the latest stable Bevy release (recommended) or maintain two?
3. **Kernel:** asset, component or both? (Recommendation: definition = derive/asset; execution = component.)
4. **Inspector:** Feathers (recommended) or egui?
5. **Format:** `.mat.ron` now and migrate to BSN when the `.bsn` loader ships?
6. **Generated bindings (§5.3):** always or opt-in?
7. **Strategy:** ecosystem crate first and upstream later (recommended).

---

## 22. Suggested next steps

1. ~~Settle the decisions and run the Phase 0 spikes~~ ✅ (see `docs/phase-0.md` and `docs/decisions.md`).
2. Start Phase 1 (`bd ready`) with the boids demo as the goal.

---

## 23. Sources (0.20 baseline)

- [Bevy 0.20 (release notes)](https://bevy.org/news/bevy-0-20/): native WESL, mesh shaders, sprite materials, 2D material extension, Solari, weak ordering.
- [Migration guide 0.19 → 0.20](https://bevy.org/learn/migration-guides/0-19-to-0-20/): `.wesl`, `import ...;`, `@if`, `constants::`, `bevy_pbr::render::*` paths, `ShaderBuffer` with bytemuck, `BindGroupBuilder`, `enable_oit`, `SpriteMeshMaterial`, `bevy_extract`, `chain_weak`, `shuffle_seed`, `MeshTag::new`.
- [Bevy 0.19 (release notes)](https://bevy.org/news/bevy-0-19/): render graph → systems, render recovery, partial bindless.
- [Migration guide 0.18 → 0.19](https://bevy.org/learn/migration-guides/0-18-to-0-19/): `Core3dSystems`, `RenderContext` as a SystemParam, `bevy_material`, `ShaderStorageBuffer` → `ShaderBuffer`, `FullscreenMaterial::schedule_configs`, `GltfMaterial`.
- [Bevy 0.18 (release notes)](https://bevy.org/news/bevy-0-18/): `FullscreenMaterial`.
- [Migration guide 0.17 → 0.18](https://bevy.org/learn/migration-guides/0-17-to-0-18/): `BindGroupLayoutDescriptor` in pipelines, `enable_prepass`/`enable_shadows`, per-phase draw functions.
