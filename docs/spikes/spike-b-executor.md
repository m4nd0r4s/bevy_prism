# Spike B — Compute executor as Bevy 0.20 render systems

> Bevy 0.20.1 (wgpu 30), macOS / M4 Pro / Metal. Throwaway prototype, only for gathering evidence.

## Questions

1. **Global stage:** can a system in the `RenderGraph` schedule with `.before(camera_driver)` dispatch two kernels A→B (B reads A's output) with the correct result? What are the exact `RenderGraphSystems` sets, where does `camera_driver` live, and what is a good point for "FrameEnd"?
2. **Per-view stage:** does a compute system inside `Core3d`, between `Core3dSystems::Prepass` and `Core3dSystems::MainPass`, receiving the view through `ViewQuery<..>`, run once per camera?
3. **Ordering:** can two Prism systems that touch the same GPU buffer without an ECS conflict be reordered? Does a strong `.after()` preserve the order? Is the GPU recording order the same as the system order?
4. **Minimal boilerplate** for a dispatch (to guide the codegen).

## What was done

- `spikes/spike_b_executor/` (full Bevy app, window, 2 3D cameras with 320 and 400 physical px viewports):
  - `src/main.rs`: plugin with `RenderStartup` (pipelines) → `Render/PrepareBindGroups` (bind groups) → executors in `RenderGraph` (FrameStart: `frame_start → kernel_a → kernel_b`; FrameEnd: `frame_end`) and in `Core3d` (`per_view_system`).
  - `src/kernels.wesl` (A: `a[i]=2i`; B: `b[i]=a[i]+1`), `src/stamp.wesl` (order stamp), `src/per_view.wesl` (`import bevy_render::view::View;`, reads `view.viewport` with a dynamic offset).
  - **Measuring the real GPU order:** a `trace` buffer (atomic counter in `trace[0]`; each dispatch does `t = atomicAdd(&trace[0],1)` and writes its `STAGE` into `trace[1+t]`), zeroed with `clear_buffer` at FrameStart and read back with `Readback`. Each stamp's `STAGE` is an *override constant* (`ComputePipelineDescriptor::constants`). `a` and `b` are also zeroed at FrameStart, so if B ran before A the result would be `b[i]=1`.
- `spikes/spike_b_shuffle/` (only `bevy_ecs` with the `debug` feature, to use `ScheduleBuildSettings::shuffle_seed` without recompiling all of `bevy`): reproduces the `RenderContext` mechanism (a `Deferred<SystemBuffer>` that appends "commands" to a resource in `queue`) and tests 16 seeds.

Commands (from `spikes/`):

```sh
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- main          # Q1 + Q2
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- none   xy     # Q3: unordered pair, X inserted before Y
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- none   yx     #     ... Y inserted before X
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- weak   xy|yx  # Q3: X.before_weak(Y)
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- strong xy|yx  # Q3: X.before(Y)
CARGO_INCREMENTAL=0 cargo run -p spike_b_shuffle                   # Q3: 16 shuffle seeds
```

## Results

### Q1 — Global stage in `RenderGraph`: ✅ viable

Output (`main`):

```
[Q1] b[i] == 2i+1 for 4096 of 4096 elements (b[0..4]=[1, 3, 5, 7])
[GPU trace, last frame] START → A → B → VIEW(w=320) → VIEW(w=400) → END
[Q1] frames with START first, A before B, END last: 30/30
[Q2] frames with exactly 2 per-view dispatches from distinct views (after B): 30/30
PASS
```

`RenderGraph` structure (source):

- `bevy_render-0.20.1/src/renderer/mod.rs:48-79`: `RenderGraph::base_schedule()` configures `(Begin, Render, Submit, Finish).chain_weak()`. `RenderGraphSystems::{Begin, Render, Submit, Finish}`.
- `bevy_render-0.20.1/src/renderer/mod.rs:82-94`: `render_system` (in the `Render` schedule, set `RenderSystems::Render`) does `world.run_schedule(RenderGraph)`; **then** it creates its own encoder with the screenshot and **readback** copies (`gpu_readback::submit_readback_commands`) and does `queue.submit` (`mod.rs:96-107`), and only then `present`.
- `bevy_core_pipeline-0.20.1/src/lib.rs:64-71`: `camera_driver.in_set(RenderGraphSystems::Render)`; `(submit_pending_command_buffers, handle_uncovered_swap_chains).chain().in_set(RenderGraphSystems::Submit)`.
- `bevy_core_pipeline-0.20.1/src/schedule.rs:136-248`: `camera_driver` (exclusive system) walks `SortedCameras` (+ auxiliary `RootNonCameraView` views, e.g. shadows), inserts `CurrentView(entity)` and runs `world.run_schedule(camera.schedule)` (`Core3d`/`Core2d`/custom).
- `bevy_core_pipeline-0.20.1/src/schedule.rs:270-284`: `submit_pending_command_buffers` does `PendingCommandBuffers::finish()` + **one** `queue.submit` with all of the frame's command buffers.

Validated insertion points:

| Point | Registration | Note |
|---|---|---|
| **FrameStart** | `add_systems(RenderGraph, sys.before(camera_driver))` | Same as the examples `compute_shader_game_of_life.rs:110` and `compute_mesh.rs:60`. Implicitly in no set; the strong edge to `camera_driver` (exclusive) is enough. |
| **FrameEnd** | `add_systems(RenderGraph, sys.after(camera_driver).in_set(RenderGraphSystems::Render))` | Runs after all cameras and **before** `Submit` (`submit_pending_command_buffers` is exclusive, so the weak `Render→Submit` edge is kept). The commands go into the frame's same `queue.submit`. |
| After submit | `in_set(RenderGraphSystems::Finish)` | Only for CPU/finalization work; commands recorded via `RenderContext` here are **not** submitted this frame (the submit has already happened) — they would wait for the next `Submit`. Don't use for dispatch. |

### Q2 — Per-view stage in `Core3d`: ✅ viable

- Exact names (`bevy_core_pipeline-0.20.1/src/schedule.rs:36-73`): schedule `Core3d` (`bevy::core_pipeline::schedule::Core3d`), sets `Core3dSystems::{Prepass, MainPass, EarlyPostProcess, PostProcess}` chained with `chain_weak()`; **`auto_insert_apply_deferred: false`**. Same for `Core2d`/`Core2dSystems`.
- Registration used (same pattern as SSAO in `bevy_pbr-0.20.1/src/ssao/mod.rs:86-88` and `copy_deferred_lighting_id` in `bevy_core_pipeline-0.20.1/src/core_3d/mod.rs:159-161`):

```rust
render_app.add_systems(
    Core3d,
    per_view_system.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass),
);

fn per_view_system(view: ViewQuery<&ViewUniformOffset>, mut ctx: RenderContext, r: Option<Res<Ready>>) {
    let offset = view.into_inner();
    let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor::default());
    pass.set_pipeline(&r.per_view);
    pass.set_bind_group(0, &r.view_bind_group, &[offset.offset]); // ViewUniforms, dynamic
    pass.dispatch_workgroups(1, 1, 1);
}
```

- Evidence: `per_view_system called 236 times` over ~118 frames (= 2 per frame), and the trace shows `VIEW(w=320) → VIEW(w=400)`, i.e. each dispatch read the `View` uniform **of its own camera** (different widths), in camera order (`Camera::order`), after FrameStart and before FrameEnd.
- `ViewQuery<D, F>` (`bevy_render-0.20.1/src/renderer/render_context.rs:317-405`) reads the `CurrentView` resource and does `query.get(entity)`; if the view doesn't match the query, the system is **skipped** (`SystemParamValidationError::skipped`), not an error. This is useful for filtering cameras (e.g. `ViewQuery<.., With<PrismCompute>>`).
- Careful: auxiliary views (`RootNonCameraView`, point/spot light shadows) run **another** schedule (`schedule.rs:221-228`), not `Core3d`. A Prism `Scope::PerView` only sees cameras.

### Q3 — Ordering: ⚠️ viable with a rule (always use explicit edges; weak is safe only because of an implementation detail)

**(a) GPU order == topological system order.** Read in the code:

- `RenderContext` (`render_context.rs:233-239`) keeps the encoder in a `Deferred<RenderContextState>`. In `SystemBuffer::queue` (`render_context.rs:204-228`) the encoder is finished as pending and **appended** to `PendingCommandBuffers`.
- `Deferred` buffers are applied by the executor in **topological index order**: `multi_threaded.rs:764-770` (`for system_index in unapplied_systems.ones()`), at the end of the schedule (`multi_threaded.rs:297`) or at `ApplyDeferred` sync points. In `Core3d` (no automatic sync points) everything is applied at the end of each per-camera run, in topological order, even if the systems ran in parallel.
- `PendingCommandBuffers::finish` (`render_context.rs:117-148`) finishes encoders in parallel but **reorders by original index** (`sort_unstable_by_key(index)`), and `submit_pending_command_buffers` does a single `queue.submit` → the GPU executes in append order.
- Therefore: **GPU order = the schedule's topological order** (not the temporal order in which the threads ran). Confirmed empirically by the atomic trace in all modes.

**(b) Without an edge, the order is arbitrary.** In the real app, flipping only the insertion order:

```
none xy : ... B → rgY → rgX → c3Q → VIEW(w=320) → c3P → c3Q → VIEW(w=400) → c3P → END   (Y before X in 30/30 frames)
none yx : ... B → rgX → rgY → c3P → VIEW(w=320) → c3Q → c3P → VIEW(w=400) → c3Q → END   (X before Y in 30/30 frames)
```

In other words, two dispatches on the same GPU buffer, with no ECS conflict and no edge, come out in whatever order the toposort picks — which changes with irrelevant details (plugin registration order).

**(c) `before_weak`/`chain_weak` between systems with `RenderContext` is preserved — but because of a detail.** Empirical result:

```
weak xy  : X before Y in 30 frames; P before Q in 60 views
weak yx  : X before Y in 30 frames; P before Q in 60 views
strong xy/yx : same
```

Reason (`bevy_ecs-0.20.1/src/schedule/schedule.rs:1504-1527`, `systems_conflict`): weak edge resolution (`resolve_weak_edges`, `schedule.rs:1396-1431`) considers there to be a conflict if **`from_system.has_deferred()`** (line 1521). Since `RenderContext` contains a `Deferred`, **every weak edge leaving a system with `RenderContext` is kept**. In addition, in `RenderGraph` (`auto_insert_apply_deferred = true`) the sync point inserted between the two systems "breaks" the weak edge into two (`flat_node_edges`, comment at `schedule.rs:1475-1477`), which are no longer treated as weak. This is how Bevy itself keeps `Prepass → MainPass → ...` (`chain_weak` sets) correct.

**(d) Shuffle (16 seeds):** see the `spike_b_shuffle` output below.

Output of `cargo run -p spike_b_shuffle` (X/Y pair with read-only `Res<SharedGpuBuffer>`; "commands" appended in `SystemBuffer::queue`, like `RenderContext`):

```
--- auto_insert_apply_deferred = false (like Core3d/Core2d)
      none: XY= 8 YX= 8  (16 seeds)
      weak: XY=16 YX= 0  (16 seeds)
    strong: XY=16 YX= 0  (16 seeds)
weak_nodef: XY= 8 YX= 8  (16 seeds)
--- auto_insert_apply_deferred = true (like RenderGraph)
      none: XY= 8 YX= 8  (16 seeds)
      weak: XY=16 YX= 0  (16 seeds)
    strong: XY=16 YX= 0  (16 seeds)
weak_nodef: XY= 8 YX= 8  (16 seeds)
PASS (weak with Deferred and strong preserve X→Y across 16 seeds)
```

- `none`: reordered in 8/16 seeds → submission order follows the shuffled toposort.
- `weak` with `Deferred` (= `RenderContext`): kept 16/16 (`has_deferred` ⇒ conflict rule).
- `weak_nodef` (same weak edge, but the system writes into a `Mutex` inside a `Res`, with no `Deferred`): **dropped**, reordered in 8/16 → exactly the §8 scenario.
- `strong`: kept 16/16.

**Q3 conclusion:** the risk described in §8 is real for systems **with no edge at all** (the common case when two different plugins/jobs touch the same buffer) and for systems that record commands **without** `Deferred` (e.g. an encoder stored in a resource behind a `Mutex`). Weak edges leaving systems with `RenderContext` are kept today, but that depends on an implementation detail (`has_deferred` ⇒ conflict) — Prism should generate **strong edges** (`.after()/.before()`) from the resource DAG and not rely on weak. A strong `.after()` kept the order in every run and seed.

### Q4 — Minimal dispatch boilerplate: ✅ (basis for the codegen)

Per kernel, the hand-written code has 4 parts (≈ 60 lines in the spike):

1. **Main world → render world:** `ShaderBuffer`/`Image` handles in a `#[derive(Resource, ExtractResource, Clone)] #[extract_app(RenderApp)]` + `ExtractResourcePlugin::<T>`. Shader: `Assets<Shader>::add(Shader::from_wesl(src, "path.wesl"))` or `asset_server.load(..)`.
2. **`RenderStartup`** (re-run after recovery, see spike F): `BindGroupLayoutDescriptor::new(label, &BindGroupLayoutEntries::sequential(ShaderStages::COMPUTE, (storage_buffer_sized(false, None), uniform_buffer::<ViewUniform>(true), ..)))` and `pipeline_cache.queue_compute_pipeline(ComputePipelineDescriptor { layout: vec![layout], shader, entry_point: Some("main".into()), constants: vec![("WG".into(), 64.0)], shader_defs, .. })` → stores the `CachedComputePipelineId` in a `Resource`.
3. **`Render` / `RenderSystems::PrepareBindGroups`:** `RenderAssets<GpuShaderBuffer>::get(&handle)` → `gpu.buffer`; `pipeline_cache.get_compute_pipeline(id)` (None = pending); `render_device.create_bind_group(label, &pipeline_cache.get_bind_group_layout(&layout_desc), &BindGroupEntries::sequential((buf.as_entire_binding(), ..)))`. View-dependent bindings (`ViewUniforms::uniforms.binding()`) change buffers between frames → recreate per frame or cache by buffer id.
4. **Executor:** a system with `RenderContext` (+ `ViewQuery` for per-view): `ctx.command_encoder().begin_compute_pass(..)`, `set_pipeline`, `set_bind_group(0, bg, &dynamic_offsets)`, `dispatch_workgroups`.

Notes for the codegen:

- A single executor system per stage can record several dispatches in topological order, within one or more `ComputePass`es of the same encoder — wgpu inserts the barriers between dispatches in the same pass (A→B correct in the spike, including with A and B in separate passes of the same encoder).
- `clear_buffer` on the encoder (`CommandEncoder::clear_buffer(buf, 0, None)`) works like `fill(0)` on the GPU.
- *Override constants* (`override STAGE: u32;` + `ComputePipelineDescriptor::constants`) work with WESL in 0.20 → `#[kernel(constants(WG = 128))]` can map straight onto them.
- "SkipUntilReady" policy: the spike only inserts the `Ready` resource when **all** pipelines are compiled; the executors take `Option<Res<Ready>>` and return if `None`.
- System names only show up with the `debug` feature (`<Enable the debug feature to see the name>` without it) — relevant for the `prism_graph` dump/inspector.

## Implications for the proposal

`GpuStage` → schedule/sets mapping (replaces the "⚠️ verify exact point" notes in §7.3 and §17):

| `GpuStage` | Schedule | Registration | Default scope |
|---|---|---|---|
| `FrameStart` | `RenderGraph` | `.before(camera_driver)` (optionally `.in_set(RenderGraphSystems::Render)`) | Global |
| `BeforePrepass` | `Core3d` / `Core2d` | `.before(Core3dSystems::Prepass)` | PerView |
| `AfterPrepass` | `Core3d` / `Core2d` | `.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass)` | PerView |
| `AfterMainPass` | `Core3d` / `Core2d` | `.after(Core3dSystems::MainPass).before(Core3dSystems::EarlyPostProcess)` | PerView |
| `PostProcess` | `Core3d` / `Core2d` | `.in_set(Core3dSystems::PostProcess)` (before `tonemapping` if HDR is needed: `.before(tonemapping)`) | PerView |
| `FrameEnd` | `RenderGraph` | `.after(camera_driver).in_set(RenderGraphSystems::Render)` (before `Submit`) | Global |
| (readback) | — | Bevy's `Readback` copies **after** the whole `RenderGraph`, in `render_system` | — |

- §8: the central argument (the scheduler doesn't see GPU buffers) is **confirmed** for the no-edge case; fix the text: "weak ordering only orders systems with conflicting access — **and systems with `Deferred` buffers, like `RenderContext`, count as conflicting**". The recommendation that Prism materialize **strong edges** is still valid and is the only one that doesn't depend on an internal detail.
- §8.5: "the order of render systems is the order of commands on the GPU" should be narrowed to "**topological order** (index in the `SystemSchedule`), not temporal order".
- §8.7: the `shuffle_seed` test is feasible without recompiling all of `bevy` only if the test depends on `bevy_ecs` with `debug`; in a full app, `features = ["debug"]` on `bevy` recompiles everything (significant disk/time cost).
- §7.3 `Scope::PerView`: confirmed; `ViewQuery` filters cameras and skips the ones that don't match. Auxiliary views (shadows) don't go through `Core3d`.
- §17: the diagram can stay as is, replacing the ⚠️s with the table above; add that FrameEnd is still **inside** the frame's same submit and that `Readback` is appended after `RenderGraph`.

## API notes for the real implementation

- Imports: `bevy::core_pipeline::{Core3dSystems, schedule::{Core3d, camera_driver}}`, `bevy::render::renderer::{RenderContext, RenderGraph, RenderGraphSystems, ViewQuery, RenderDevice}`, `bevy::render::render_resource::binding_types::{storage_buffer_sized, uniform_buffer}`, `bevy::render::view::{ViewUniform, ViewUniformOffset, ViewUniforms}`, `bevy::render::{Render, RenderApp, RenderStartup, RenderSystems}`.
- `ComputePipelineDescriptor` (now in `bevy_material::descriptor`, re-exported in `render_resource`): fields `label, layout: Vec<BindGroupLayoutDescriptor>, immediate_size, shader, shader_defs, entry_point: Option<Cow<str>>, zero_initialize_workgroup_memory, constants: Vec<(Cow<str>, f64)>`.
- `pipeline_cache.get_bind_group_layout(&BindGroupLayoutDescriptor)` returns the cached `BindGroupLayout` (no need to create layouts by hand).
- `RenderContext::add_command_buffer` exists for pre-recorded buffers; `FlushCommands` allows submitting before `Submit` (not needed).
- Systems in `Core3d` have no automatic sync points: ECS commands (`Commands`) issued there are only applied at the end of each per-camera run.
