# Advanced compute: graph, commands, sequences, views, instances and `prism_std`

This guide continues from the [first kernel](first-kernel.md) and covers what Phase 2 added: the GPU dependency graph, imperative jobs (`GpuCommands`), ping-pong sequences, run modes, per-camera kernels, instanced drawing, the built-in algorithms in `prism_std`, recovery, and GPU tests with `prism_test`. The examples mentioned live in [`crates/bevy_prism/examples/`](../../crates/bevy_prism/examples/), and the full API along with the deviations is in [`docs/phase-2-design.md`](../phase-2-design.md).

| `fluid` (ComputeSequence + multigrid) | `particles` (1M, sort + depth collision) |
|---|---|
| ![fluid](../img/phase-2/fluid.jpg) | ![particles](../img/phase-2/particles.jpg) |

> Baseline: Bevy **0.20.1** and Prism 0.2.0 (Phase 2). Everything shown here comes from `bevy_prism::prelude` (`prism_std` is in `bevy_prism::std_algos::prelude`). Not sure which derive you need? See [choosing a contract](contracts.md).

> Kernel fields use the same attribute vocabulary as the other contracts: `#[param]` for small CPU values (`#[uniform]` is an alias with the same meaning), `#[storage]`, `#[texture]`, `#[storage_texture]`, `#[variant]` and `#[view]`. [Choosing a contract](contracts.md) explains when to use `Kernel` and when a higher-level contract (`SurfaceMaterial`, `PostProcessMaterial`, `ParticleModule`) is enough.

## 1. The GPU graph: what runs before what

Every Prism job, command, sequence, render system and consumer (for example, a `GpuInstances`) becomes a **node** of the `PrismGraph`. Edges come from the accesses the kernel declares: `#[storage(read)]` reads, `write` writes and `read_write` does both. Spawn order does not matter:

```rust
// Spawned "backwards": the graph puts the producer before the consumer (RAW).
commands.spawn((Consume { data: d.clone(), out }, Dispatch::per_element(&d)));
commands.spawn((Produce { data: d.clone() }, Dispatch::per_element(&d)));
```

- **Data:** writer → reader (RAW), reader → next writer (WAR) and writer → writer (WAW), in submission order (`JobOrder`, then spawn order).
- **Stage:** if `GpuStage` is missing, it is **inferred**: as late as possible before the first consumer. A global job with no consumer goes to `FrameStart`, and a kernel with `#[view(depth)]` goes to `AfterPrepass`. To pin the stage, put the `GpuStage::AfterPrepass` component on the entity.
- **Explicit constraints:** `GpuLabel::new("reset")` names a node, and `GpuOrder::after("reset").and_before("draw")` forces the order. A cycle becomes `error[prism::gpu_cycle]` with the full path; two writers with no order between them become `warning[prism::gpu_ambiguity]` (`GraphSettings { ambiguity: AmbiguityPolicy::Deny, .. }` turns the warning into an error).
- **Inspection:** `Res<PrismGraph>`: `find("label")`, `plan(i)` (stage, position, batch), `depends_on(a, b)`, `diagnostics()` and `to_dot()` (Graphviz).
- **Batches:** consecutive dispatches with no direct edge between them share a compute pass.

Hand-written render systems join the same graph:

```rust
fn copy(mut ctx: RenderContext, res: PrismResources, b: Res<Bufs>) {
    let (Some(src), Some(dst)) = (res.buffer(&b.a), res.buffer(&b.b)) else { return };
    ctx.command_encoder().copy_buffer_to_buffer(src, 0, dst, 0, None);
}
app.add_prism_render_system(copy.gpu_reads(&bufs.a).gpu_writes(&bufs.b).gpu_label("copy_a_to_b"));
```

## 2. Imperative commands: `GpuCommands` and `GpuAlgorithm`

For work triggered by an event, or that changes every frame, record commands from any main-world system. They run **once**, in the frame they were recorded:

```rust
fn explode(mut gpu: GpuCommands, keys: Res<ButtonInput<KeyCode>>, e: Single<&Emitter>) {
    if keys.just_pressed(KeyCode::Space) {
        gpu.dispatch(SpawnBurst { particles: e.buffer.clone(), origin: e.pos.extend(1.0) })
            .threads(500)
            .stage(GpuStage::FrameStart)
            .label("burst");
    }
}
```

- Within the same stage, **recording order** is a hard constraint, even across different systems.
- `gpu.run(algorithm)` records a `GpuAlgorithm`, i.e. several **atomic** dispatches: either they all run in the frame or none do. The returned `RecordedRange` applies `.stage(..)`, `.label(..)` and `.after(..)` to all of them.
- A command whose shader is still loading is **deferred**, together with everything recorded after it (the queue is FIFO). If you record the same work every frame, `gpu.pending()` tells you whether the previous work is still queued. That way copies don't pile up while the shaders load:

```rust
fn frame_commands(mut gpu: GpuCommands, b: Res<Bufs>) {
    if gpu.pending() > 0 { return; }          // shaders are still loading
    gpu.run(Compact::new(&b.pairs, &b.flags, &b.alive, &b.count)).stage(GpuStage::AfterPrepass);
    gpu.run(RadixSort::new(&b.keys, &b.scratch).values(&b.vals)).stage(GpuStage::AfterPrepass);
}
```

Your own algorithm is an `impl GpuAlgorithm { fn record(self, gpu: &mut GpuCommands) {..} fn register(app) {..} }`, registered with `app.add_gpu_algorithm::<A>()`.

There is also the dynamic, by-name level, with no Rust struct: `ComputeJob::new(kernel_assets.load("shaders/x.wesl#entry")).bind("src", &buf).set("radius", 4.0)`.

## 3. Sequences and ping-pong

`DoubleBuffer<T>` and `DoubleTexture` are two resources with a shared parity. In the kernel, `#[storage(ping_pong)] x: DoubleBuffer<T>` generates `x_in` (read, the front) and `x_out` (write, the back); `#[storage_texture(ping_pong, format = "rgba16float")]` does the same with textures (`x_in: texture_2d<f32>`, `x_out: texture_storage_2d`).

- A **job** swaps the sides by itself after each run (auto-swap).
- A **`ComputeSequence`** is several dispatches in a single graph node, with no auto-swap: the swaps are the `.swap(&x)` calls you write.

The [`fluid.rs`](../../crates/bevy_prism/examples/fluid.rs) example has about 50 dispatches per frame in a single sequence:

```rust
let fluid = ComputeSequence::new("fluid")
    .step(Splat { vel: v.clone(), dye: dye.clone(), params: params.clone() }, grid.clone())
    .swap(&vel)
    .swap(&dye)
    .step(Advect { vel: v.clone(), params: params.clone() }, grid.clone())
    .swap(&vel)
    .step(Divergence { vel: v.clone(), div: div.clone(), p: pr.clone() }, grid.clone())
    .swap(&p)
    .repeat(40, |s, _| s.step(Jacobi { p: pr.clone(), rhs: div.clone(), n: 512 }, grid.clone()).swap(&pr))
    .step(Project { vel: v.clone(), p: pr.clone() }, grid.clone())
    .swap(&vel);
commands.spawn((fluid, RunEvery::Frame));
```

Notes:

- **Steps are immutable** once built. For parameters that change every frame (mouse, `dt`), use a small `GpuBuffer` with a CPU copy, rewritten with `gpu.write_range(&params, 0, &[p])`. Bevy reuses the GPU buffer (`write_buffer`), without recreating bind groups.
- **A kernel that only reads** a double resource still declares `ping_pong` and reads `x_in`. It **cannot** take `x.front().clone()`, because the front side is decided when the command is recorded, not when the sequence is built.
- Field names cannot be WGSL reserved words (`active`, `filter`, `final`, ..). The error shows up in the shader, with file and line.
- A pressure solve using Jacobi alone (40 iterations at 512²) only "diffuses" the divergence. That's why `fluid` uses the same 40 iterations as the smoother of a multigrid V-cycle, built in Rust with `ComputeSequence` (`PRISM_FLUID_SOLVER=jacobi` shows the difference).

## 4. When to run: `RunEvery`, `RunOnce`, `RunOnChange`, `RunManual`

| Component | Runs |
|---|---|
| `RunEvery::Frame` (default) | one per frame |
| `RunEvery::FixedHz(30.0)` | 30 per second of virtual `Time` (up to 16 in one frame) |
| `RunEvery::Fixed` | one per `FixedMain` run (follows `FixedUpdate`) |
| `RunOnce` | once (with `RerunOnRecovery`, again after a recover) |
| `RunOnChange` | when the kernel component changes or when a bound buffer/image receives `AssetEvent::Modified` (GPU writes don't count) |
| `RunManual` | one run per `gpu.trigger(entity)` |
| `Paused` | none |

They apply to jobs and to sequences. `PipelinePolicy::BlockOnFirstUse` makes the first frame wait for the pipeline to compile. The default, `SkipUntilReady`, skips frames until the pipeline is ready.

## 5. Per-camera kernels: `#[view]`

```rust
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/collide.wesl")]
struct Collide {
    #[storage(read_write)] particles: GpuBuffer<Particle>,
    #[view] view: ViewBinding,                 // var<uniform> view: View (bevy_render::view::View)
    #[view(depth)] depth: ViewBinding,         // texture_depth_2d (prepass)
    #[view(normal)] normal: ViewBinding,       // texture_2d<f32> (prepass normals, n*0.5+0.5)
}
commands.spawn((Collide { .. }, Dispatch::per_element(&particles), GpuStage::AfterPrepass));
commands.spawn((Camera3d::default(), Msaa::Off, DepthPrepass, NormalPrepass));
```

- The job runs **once per camera**, in `@group(1)`; never in the auxiliary views for point/spot light shadows, nor on a camera with `NoPrismViewJobs` (presentation/debug cameras that should not repeat the compute). The camera needs `DepthPrepass`/`NormalPrepass` and `Msaa::Off`: a multisampled texture won't do. Without those, the job doesn't run on that camera (with a warning, once).
- Depth is reversed-Z with infinite perspective: the view-space distance is `view.clip_from_view[3][2] / depth`.
- Screen-space collision only sees what the camera sees. In the `prism_particles` collision ([`crates/prism_particles/src/wesl/collide.wesl`](../../crates/prism_particles/src/wesl/collide.wesl), a `#[view]` kernel like this one, using `bevy_prism::scene::math`), the test thickness grows with the frame's displacement, and a particle below the ground where the depth knows nothing (off screen, behind an object) dies. Since v0.5.0 the [`particles.rs`](../../crates/bevy_prism/examples/particles.rs) example uses `prism_particles` and `prism_vfx` instead of its own kernels; the [particles](vfx.md) guide shows the API.
- Commands and sequences do **not** accept kernels with `#[view]`: spawn them as a job.

## 6. From compute to drawing: `GpuInstances`

```rust
commands.spawn((
    Mesh3d(meshes.add(Rectangle::new(1.0, 1.0))),
    GpuInstances::indirect_at(&draw, &count, 0),          // count = count[0], written on the GPU
    GpuInstanceMaterial::with_shader(assets.load("shaders/draw.wgsl"))
        .with_blend(InstanceBlend::Alpha),
));
```

- `GpuInstances::count(&buf, n)` uses a fixed count; `indirect(&buf, &args)` reads `instance_count` from draw arguments; `indirect_at(&buf, &counter, byte)` reads any `u32`.
- `GpuInstances` is a graph **consumer**: the kernels that write the instance buffer and the count run before the draw.
- The built-in material is Lambert or `unlit`. To draw the instances with a surface material (shadows, prepass, the lighting models), use `InstancedMaterial` ([materials](materials.md) §9); that's what `prism_vfx` does. `with_shader(..)` swaps the shader and keeps the binding contract (table in the `prism_instances` rustdoc). `InstanceBlend::{Opaque, Alpha, Additive}` controls blending: with `Alpha`/`Additive`, depth is tested but not written, and instances are drawn **in buffer order**. For correct transparency, sort back to front with `RadixSort`.

## 7. Built-in algorithms: `prism_std`

```rust
use bevy_prism::std_algos::prelude::*;

fn frame(mut gpu: GpuCommands, b: Res<Bufs>) {
    gpu.run(Compact::new(&b.all, &b.flags, &b.kept, &b.count));      // stream compaction
    gpu.run(ArgsFromCount::new(&b.count, &b.args, 256));              // indirect dispatch
    gpu.run(RadixSort::new(&b.keys, &b.scratch).values(&b.ids));      // LSD, stable
    gpu.run(ExclusiveSum::new(&b.counts, &b.offsets));
    gpu.run(Sum::new(&b.terms, &b.total));                             // u32 | f32; Min, Max, MinMax
}
```

There are also `Histogram`, `GaussianBlur`, `GenerateMips` and `JumpFlood`. The 1D algorithms read the buffer size on the GPU (`arrayLength`) and operate on the **whole** buffer. O(n) temporaries are yours to provide (`SortScratch::new(&mut gpu, n, true)`). To read a result on the CPU, use `CpuMirror::new(&b.total)`. That's how the `fluid` example checks the divergence and how `prism_vfx` counts live particles, order inversions and the ones that went through the ground (`ParticleEffectStats`). Timings in [`docs/perf/prism_std.md`](../perf/prism_std.md).

## 8. Recovery

```rust
use bevy_prism::gpu::recovery::{RenderErrorHandler, recover_on_device_lost};

app.insert_resource(RenderErrorHandler(recover_on_device_lost));        // Recover on DeviceLost
commands.spawn((Seed { .. }, Dispatch::per_element(&particles), RunOnce, RerunOnRecovery));
fn on_lost(mut ev: MessageReader<GpuStateLost>) { for e in ev.read() { warn!("GPU lost: {}", e.description); } }
```

Prism does not change Bevy's policy: the handler decides (`always_recover` is meant for tests). On recover, buffers with a CPU copy come back with their data; GPU-only buffers come back zeroed and are listed in `GpuStateLost::gpu_only_buffers`. Re-seed them with `RunOnce` + `RerunOnRecovery`. Readback (`CpuMirror`) survives the recover.

## 9. GPU tests: `prism_test`

```rust
use prism_test::{GpuTestContext, prism_test};

#[prism_test]
fn sum_doubles(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<Double>();
    let data = gpu.buffer(vec![1.0f32; 1024]);
    gpu.run(Double { data: data.clone() }, Dispatch::per_element(&data)); // waits for it to run
    assert!(gpu.read(&data).iter().all(|&v| v == 2.0));
}
```

Without an adapter (or with `PRISM_SKIP_GPU=1`), the test prints `SKIP` and passes. `update_until(what, max_frames, |w| ..)` waits for a condition. `#[prism_test(shuffle_seeds = N)]` shuffles the schedules (feature `prism_test/shuffle`) to prove the order comes from the graph and not from chance.

## 10. Jobs in a file: `.kernel.ron`

A `ComputeJob` (the kernel by name, with no Rust type) can be described in a file. Buffers and images are still created in code and are registered by name:

```rust
use prism_asset::prelude::*;
use prism_compute::GpuResourceNames;

app.add_plugins(KernelPresetPlugin);

fn setup(mut commands: Commands, server: Res<AssetServer>, mut gpu: GpuAssets,
         mut names: ResMut<GpuResourceNames>) {
    let heights = gpu.buffer(vec![0.0f32; 64 * 64]);
    names.insert("terrain.heights", &heights);
    // ...
    commands.spawn(KernelPresetJob(server.load("jobs/erosion.kernel.ron")));
}
```

```ron
// assets/jobs/erosion.kernel.ron
(
    kernel: "shaders/erosion.wesl#erode",
    set: ( rate: 0.3, iterations: U32(50), rain: (0.01, 0.0) ),
    bind: ( heights: "terrain.heights", water: "terrain.water", eroded: "terrain.eroded" ),
    defs: ( HIGH_QUALITY: true ),
    dispatch: PerElement("terrain.heights"),   // Threads(x, y, z), Workgroups(..), PerPixel("img")
    run: Every(Frame),                         // Every(FixedHz(30.0)), Every(Fixed), Once, Manual, OnChange
    stage: FrameStart, scope: Global,
)
```

- `set` follows the rules of `ComputeJob`'s `.set(..)`: `0.3` is `f32`, `(x, y)` is `vec2`, integers are `U32(..)`/`I32(..)`.
- A name that doesn't exist (in the shader or in `GpuResourceNames`) becomes a `ShaderError` with a "did you mean" hint, and the job stays stopped with `JobStatus::Error`.
- With hot reload, changing `set` only swaps values (same pipeline), changing `defs` creates a pipeline, and changing `kernel` swaps the shader.
- Hot reload of a `ComputeJob`'s `.wesl`: changing only the body recompiles the pipeline under the same id; changing the bindings (layout) creates a copy of the shader for the new layout, and the old pipeline stays valid. A copy with no job for `ComputeJobCache::keep_frames` frames (default 120) is released, along with the layout's pipeline core (v0.4.0, `hot_kernel_edits_free_copies`).
- The result is bit-for-bit identical to the job built in code (`tests/kernel_preset.rs`).

## 11. Measuring

- `PrismTimingSettings { enabled: true, diagnostics: true }`: GPU time per node in `Res<PrismTimings>` (and `prism/gpu/<node>` in the `DiagnosticsStore`). With timings enabled, batches are split up (one pass per dispatch).
- `PRISM_EXIT_AFTER=N PRISM_NO_VSYNC=1 cargo run --release --example ..`: frame time and `PASS`/`FAIL` for the examples.
- Prism's CPU cost against hand-written code: [`docs/perf/overhead.md`](../perf/overhead.md).
- Thread inspector (the values of one kernel thread and the elements it reads): [shader debugging](debug.md).
