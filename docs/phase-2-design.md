# Phase 2 — Design and plan (full Compute)

> Base: v0.1.0 (Phase 1) and Bevy 0.20.1. The vision is in `docs/proposal.md` §6–§8, §11 and §14; the actual Phase 1 API is in `docs/phase-1-design.md` (including the "Deviations" sections).
> Each wave adds a section here, **"Wave N — API and deviations"**, with the final public API.

## Waves and owners

| Wave | Agent | Beads | Crates (owner) |
|---|---|---|---|
| 1 | Graph | E2_DAG, E2_SYS, E2_VIEW, E2_TIM, E2_IND | `prism_graph` (new logic), `prism_compute/src/render*` (executor) |
| 1 | Robustness | E2_REC, RBREC, latency bug, E2_CAP, E2_TEST, E2_HDL | `prism_gpu` (readback/recovery/capabilities), `prism_test`, `prism_bevy_compat/src/error.rs` |
| 2 | Jobs API | E2_JOB, E2_CMD, E2_DBL, E2_SEQ, E2_RUN | `prism_compute` (job/plugin/kernel), `prism_macros/src/kernel.rs` |
| 2 | Instances | E2_INST | `prism_compute/src/instances*` or its own crate |
| 3 | std | E2_SCAN, E2_RED, E2_SORT, E2_CMP, E2_IMG | `prism_std` |
| 4 | Examples | E2_FLU, E2_PAR, X6, M2 | `bevy_prism/examples`, `docs/` |

## Rules (the same as Phase 1)

- Low-level access to Bevy goes only through `prism_bevy_compat`; `tests/boundary.rs` must stay green.
- Follow the recovery rules (phase-0 §3.4) and always generate strong edges.
- Rustdoc in Portuguese *(superseded: English is now the official language; see `AGENTS.md`)*, no `missing_docs` warnings.
- Self-checking GPU tests that print `SKIP` without an adapter.
- `CARGO_INCREMENTAL=0`; never `cargo clean`; stop if the disk has less than 3 GB free; do not make commits.
- Finish with `./scripts/check.sh` green.

## Wave 1 — Graph: API and deviations

Beads E2_DAG, E2_SYS, E2_VIEW, E2_TIM, E2_IND. Crates: `prism_graph` (new, pure logic), `prism_compute` (executor in the render world, main world glue), `prism_macros` (`#[view]`), `prism_bevy_compat::render` (re-exports).

### Public API

**`prism_graph`** (no GPU, testable on the CPU; depends on `bevy`, `prism_bevy_compat` and `prism_gpu` only for the types):

```rust
pub enum GpuStage { FrameStart, BeforePrepass, AfterPrepass, AfterMainPass, PostProcess, FrameEnd } // moved from prism_compute (re-exported there)
pub enum Access { Read, Write, ReadWrite }                       // moved from prism_compute::kernel (re-exported)
pub enum Scope { Global, PerView }
pub enum GpuResource { Buffer(AssetId<ShaderBuffer>), Image(AssetId<Image>) } // From<&GpuBuffer<T>>, &GpuTexture, &Handle<Image>, ..
#[derive(Component)] pub struct GpuLabel(pub Cow<'static, str>);
#[derive(Component)] pub struct GpuOrder { pub after: Vec<String>, pub before: Vec<String> } // GpuOrder::after("x").and_before("y")
#[derive(Component)] pub struct GpuConsumer { pub stage: GpuStage, pub reads: Vec<GpuResource> } // materials/GpuInstances (Phase 3)
#[derive(Component)] pub struct GpuAccesses { pub accesses, pub scope, pub min_stage, pub kind_name } // accesses of an executable node
pub struct GpuNode { name, labels, kind: NodeKind, scope, stage: Option<GpuStage>, min_stage, order, seq, accesses, after, before } // + builder
pub enum NodeKind { Dispatch, RenderSystem, Consumer, Other(&'static str) }
#[derive(Resource)] pub struct GraphSettings { pub ambiguity: AmbiguityPolicy /* Ignore | Warn (default) | Deny */, pub batching: bool }
#[derive(Resource)] pub struct PrismGraph;
impl PrismGraph {
    pub fn build(nodes: Vec<GpuNode>, &GraphSettings) -> Self;
    pub fn nodes(), edges() -> &[GraphEdge /* from, to, kind: RAW|WAR|WAW(res)|Order(label) */], plan(i) -> NodePlan { stage, rank, batch, inferred },
           stage_order(stage), batches(stage), diagnostics() -> &[GraphDiagnostic], has_errors(), find(label), depends_on(to, from), to_dot();
}
pub struct GraphDiagnostic { severity, code /* prism::gpu_cycle | gpu_ambiguity | gpu_unknown_label | gpu_stage */, message, path, notes, help } // rustc-style Display
```

**`prism_compute`** (new items; the prelude re-exports the user-facing ones):

```rust
Dispatch::indirect(&args, byte_offset)            // Dispatch::Indirect { buffer, offset }
pub fn fold_workgroups(UVec3, max) -> Result<UVec3, String>
#[derive(GpuType)] DispatchIndirectArgs, DrawIndirectArgs, DrawIndexedIndirectArgs   // WESL module `bevy_prism::indirect`
pub trait IndirectAssetsExt for GpuAssets { indirect_dispatch_args, indirect_draw_args, indirect_counter /* [0,1,1] u32 + INDIRECT */, indirect_buffer }
// WESL `bevy_prism::dispatch::linear_index(global_id, num_workgroups, wg_x)` (registered by the plugin)

pub struct ViewBinding;                            // marker for #[view] fields
// #[view] / #[view(uniform)] → @group(1) var<uniform> v: View;  #[view(depth)] → texture_depth_2d;  #[view(normal)] → texture_2d<f32>
pub enum ViewResource { Uniform, Depth, Normal }; KernelBindingKind::View(..); KernelBinding { group, .. }; VIEW_BIND_GROUP = 1
pub fn view_bind_group_layout(..), kernel_accesses(bindings, resources)

pub trait PrismRenderSystemAppExt { fn add_prism_render_system<M>(&mut self, impl IntoPrismRenderSystem<M>) -> &mut Self; }
pub trait IntoPrismRenderSystem<M> { gpu_reads, gpu_writes, gpu_read_writes, gpu_stage, gpu_label, gpu_after, gpu_before } // on any system fn
pub struct PrismRenderSystem (+ per_view(), gpu_order(i32)); pub struct RenderSystemDesc; #[derive(Resource)] RenderSystemRegistry { get_mut(name) }
#[derive(SystemParam)] pub struct PrismResources { buffer(&GpuBuffer<T>), buffer_by_id, image(id), texture_view(&GpuTexture), texture(&GpuTexture) }

#[derive(Resource)] pub struct PrismTimingSettings { pub enabled: bool, pub diagnostics: bool }   // default: off
#[derive(Resource)] pub struct PrismTimings { supported: Option<bool>, inside_encoders, nodes: Vec<NodeTiming { name, stage, gpu_ms, runs }>, frames }
PrismComputeSystems::Graph                         // PostUpdate, after Plan: builds the PrismGraph
```

```rust
// Example: a render system between two kernels.
fn copy(mut ctx: RenderContext, res: PrismResources, b: Res<Bufs>) { /* copy_buffer_to_buffer(res.buffer(&b.a)?, .., res.buffer(&b.b)?) */ }
app.add_prism_render_system(copy.gpu_reads(&bufs.a).gpu_writes(&bufs.b).gpu_label("copy_a_to_b"));
commands.spawn((Count { .. }, Dispatch::per_element(&input), GpuOrder::after("reset"), GpuLabel::new("count")));
```

### Graph semantics (`PrismGraph::build`)

1. **Hard constraints:** explicit stages (7 barrier nodes: `B_s → node → B_{s+1}`) and `GpuOrder` (matches `GpuLabel`, the node name or `Kernel::NAME`). A cycle is `error[prism::gpu_cycle]` with the full path (including the barriers, e.g. `‹start of BeforePrepass›`) and a note per edge; the constraint that closes the cycle is ignored and the frame continues.
2. **Data**, per resource, in submission order `(JobOrder, spawn)`: WAW between consecutive writers; a reader after the last preceding writer (RAW) and before the next one (WAR). A reader that comes before **all** writers reads this frame's result (RAW from each writer) — this is what reorders a producer/consumer created in reverse — unless that closes a cycle (ping-pong), in which case it becomes WAR (the previous frame's value). Data edges that contradict hard constraints or explicit stages are dropped (cross-frame read), without an error.
3. **Stage inference** (nodes without a `GpuStage`, from consumers to producers): bounds from the reachable barriers; `Global` → the latest of `FrameStart`/`FrameEnd` that fits before the first consumer (e.g. a job that feeds a per-camera consumer goes to `FrameStart`; one that feeds a `FrameEnd` node goes to `FrameEnd`); `PerView` (kernels with `#[view]`) → the latest per-camera stage before the consumer, or, with no consumer, the earliest ≥ `min_stage` (`AfterPrepass` with depth/normal, otherwise `BeforePrepass`). With no consumer, `Global` stays in `FrameStart` (compatible with Phase 1). No possible stage: `warning[prism::gpu_stage]`.
4. **Ambiguity:** two writers with the same `JobOrder`, at least one write-only, with no other path between them → `warning[prism::gpu_ambiguity]` (`Deny` → error). `read_write`/`read_write` accumulation is not reported.
5. **Order:** Kahn with priority `(stage, JobOrder, spawn)`; **batches:** consecutive dispatches with no direct edge between them share a compute pass; render systems are kept isolated.
6. Diagnostics are logged once each (`error!`/`warn!`) and kept in `PrismGraph::diagnostics()`.

### Deviations

- **Executor (E2_DAG/E2_SYS):** each stage still has a single executor with strong edges in Bevy's schedule (same table as phase-0 §3.2), but it is now an **exclusive system** that walks the nodes in graph order: each batch becomes a compute pass recorded by a one-shot system with `RenderContext` (`run_system_cached_with`) and each user system runs as a one-shot (`register_boxed_system` in the render world) between them. Since `run_system` applies the `RenderContext`'s `Deferred` right after each run, the order of command buffers is the graph's. Consequence: `add_prism_render_system` systems do **not** enter Bevy's schedule and do not get `.after()/.before()` — their position is guaranteed by construction, independently of the scheduler (stronger than edges). That is why `add_prism_render_system` takes only the system (the stage goes in `.gpu_stage(..)`, or is inferred), and not `(Core3d, system)` as in proposal §7.6. In per-camera stages, the system runs once per camera (`CurrentView`/`ViewQuery` work; a `ViewQuery` that does not match = system skipped).
- **Where the graph is built:** in the **main world** (`PostUpdate`, `PrismComputeSystems::Graph`), from the valid jobs (`GpuAccesses`, computed in each kernel's `plan_jobs`), the `GpuConsumer`s and the `RenderSystemRegistry`. The plan of each job (internal component `JobSchedule`: stage, position, batch, name) and that of the systems (`RenderSystemSchedule`) are extracted; the render world only sorts by position. This way `PrismGraph` is a main world resource (inspector) with no extra channel.
- **`JobOrder`** is now a **preference** of the graph: it decides the direction of data dependencies and breaks ties; for hard constraints, use `GpuOrder`. A `GpuStage` without the component is now **inferred** (before: always `FrameStart`).
- **`GpuStage` and `Access`** moved to `prism_graph` (re-exported at the same path in `prism_compute`). `KernelBinding` gained `group`; `Kernel::resources()` still covers only `@group(0)` (the `#[view]` ones have no per-instance resource).
- **`#[view]` (E2_VIEW):** `ViewBinding` marker fields (`#[view]`, `#[view(uniform)]`, `#[view(depth)]`, `#[view(normal)]`), in `@group(1)`; the view uniform is `bevy_render::view::View` with a dynamic offset (`ViewUniformOffset`); depth/normal come from `ViewPrepassTextures` (`DepthPrepass`/`NormalPrepass` on the camera). Bind group per (kernel, camera), cached by wgpu ids. A camera with MSAA (multisampled texture) or without the requested texture: the job does not run on it (warning once). A kernel with `#[view]` in an explicit global stage → `JobStatus::Error`. Auxiliary views (shadows) do not go through `Core3d` (phase-0).
- **Indirect/folding (E2_IND):** `Dispatch::indirect` validates `BufferUsages::INDIRECT` and the offset (error → `JobStatus::Error` with a clear message) and counts as a read of the buffer in the graph. Folding (> `max_compute_workgroups_per_dimension`) applies to 1D `threads*`/`per_element`/`per_pixel`: `y = ceil(x/max)`, `x = ceil(x/y)`; the shader **must** linearize with `num_workgroups` (`bevy_prism::dispatch::linear_index`) and test the bound. 2D/3D above the limit → `JobStatus::Error`. `Dispatch::workgroups` is passed through as is (the Robustness recovery test uses 1,000,000 workgroups to trigger a real validation error).
- **Timings (E2_TIM):** custom implementation (Bevy's `RenderDiagnosticsPlugin` only measures on the GPU on Vulkan/DX12). A `QuerySet` of 512 timestamps + 3 resolve/readback slots (an `init_gpu_resource` resource, recreated on recover); resolve in the `RenderGraph` after the `FrameEnd` executor, `map_async` in `RenderSystems::Cleanup`, read on the following frame. With timings enabled, batches are undone (one pass per dispatch) to measure per node; user systems are only measured with `TIMESTAMP_QUERY_INSIDE_ENCODERS` (Metal on the M4 Pro does not have it: no row for `copy_a_to_b`). `PrismTimingSettings::diagnostics` publishes `prism/gpu/<node>` (ms) to the `DiagnosticsStore`. Debug groups: pass `prism_<stage>/batch<N>` (or `/<node>`), and `push_debug_group(<node>)` per dispatch.
- **Compat:** `render` gained `CurrentView`, `ViewUniform`, `ViewUniforms`, `ViewPrepassTextures` and `wgpu_extra::{QuerySet, QuerySetDescriptor, QueryType, ComputePassTimestampWrites}` (the `wgpu` dependency was added by Robustness).
- **Schedule shuffle:** not run. The order within a stage no longer depends on the scheduler (a single exclusive system records everything in sequence), and the executors keep the same strong edges as Phase 1. The cheap equivalent is in `prism_graph/tests/dag.rs::input_order_does_not_change_plan` (input permutations → same plan). Running with `#[prism_test(shuffle_seeds = N)]` requires the `prism_test/shuffle` feature (recompiles all of Bevy): left for when disk/time allow.

### Tests

- `crates/prism_graph/tests/dag.rs` (19 CPU tests): RAW with reversed spawn, chain, ping-pong (with and without seed), WAR between writers, reader before all writers with `GpuOrder`, `JobOrder`→spawn tie-break, direction from `JobOrder`, invariance to input order, `GpuOrder` cycle with the path, `GpuOrder` against an explicit stage, cross-frame read, inference (FrameEnd, per-camera consumer, chained PostProcess, no consumer, `min_stage`, after `AfterMainPass`), `PerView` in a global stage, batches, ambiguity (`Warn`/`Deny`/`Ignore` and the non-ambiguous cases), unknown label with suggestion, DOT.
- `crates/prism_compute/tests/gpu_graph.rs` (GPU, `harness = false`, `SKIP` without an adapter):

```
PASS DAG: producer before consumer (reversed spawn, no JobOrder)
PASS render system interleaved between two kernels
PASS PrismGraph order (produce → copy → consume; view_probe in AfterPrepass)
PASS #[view] + #[view(depth)]: each camera reads its own data (64, 96)
PASS Dispatch::indirect with args written by a kernel (reset → count → fill)
PASS Dispatch::threads > 65535 workgroups folded into Y
PASS per-node GPU timings
```

- `gpu_kernels.rs` (Phase 1) still passes its 9 `PASS` checks on the new executor; `prism_test --test recovery` (Robustness) passes (`device_lost` and `validation`); the `boids` and `game_of_life` examples with `PRISM_EXIT_AFTER=200`: `PASS`, with no graph diagnostics.

## Wave 1 — Robustness: API and deviations

Beads: E2_REC (prism-qzi.12), RBREC (prism-qzi.24), latency bug (prism-qzi.25), E2_CAP (prism-qzi.13), E2_TEST (prism-qzi.14), E2_HDL (prism-qzi.15).

### Custom readback (`prism_gpu::readback`, RBREC)

```rust
#[derive(Resource, Default)] pub enum ReadbackBackend { #[default] Prism, Bevy }  // read when the readback is created
pub const READBACK_RING_SLOTS: usize = 3;
pub struct GpuRead<T> { pub entity, data, pub frame_age: u32, pub frame: u32 }      // + frame (new)
impl CpuMirror<T> { pub fn frame(&self) -> u32; /* latest, frame_age, updates as before */ }
#[derive(Resource)] pub struct ReadbackLatency(pub u32);                            // last measured age
```

- `GpuRead`/`CpuMirror` **always** use Prism's path (Bevy's remains available for comparison with `ReadbackBackend::Bevy`). The public API (`commands.readback(&b).once()/.every_frame()`, `CpuMirror::new`) did not change.
- Flow: request extracted → in `RenderSystems::Cleanup` (after the frame's submit), `copy_buffer_to_buffer` into a free `MAP_READ` staging buffer from the request's ring + its own `submit` + `map_async` → in the next `ExtractSchedule`, a non-blocking `poll` and a direct copy from the staging buffer to the destination in the main world (`MainWorld`, new re-export in `compat::readback`): the `CpuMirror`'s `Vec<T>` is reused; `GpuRead<T>` is fired in `PreUpdate`. With all staging buffers in flight, the request skips that frame's copy.
- The ring is `init_gpu_resource` (recreated in `RenderStartup`). The `map_async` callback only writes an atomic state; `get_mapped_range` (which returns a `Result` in wgpu 30) runs outside the callback and inside a `catch_unwind`. On `DeviceLost`, the staging buffer becomes "failed" and is discarded, without panicking (proven in `prism_test/tests/recovery.rs`, which reads through `CpuMirror` before, during and after the recover).
- **Performance** (`readback_bench`, 1M `u32`/frame, headless, release; details in `docs/perf/readback.md`): without readback p50 ≈ 1.09 ms; Prism ≈ 1.20 ms; Bevy ≈ 1.54 ms. Prism's path is cheaper than Bevy's, which is why it is always the default (not only with recovery).

### Real latency (bug prism-qzi.25)

- Each copy carries the tag extracted `FrameCount` − 1 (= the main world frame whose state was rendered); on delivery, `frame_age = current FrameCount − tag`. It is measured, not estimated.
- Measurement (`prism_test/tests/readback_latency.rs`, a kernel that writes `FrameCount` on the GPU, 300 frames, `frame_age == FrameCount − written value` in 100% of arrivals): Prism without pipelined → 2 (some 3); Prism with pipelined → 2 or 3 (depending on whether the GPU finishes before the next extract). Bevy's path arrives at **3** with and without pipelined (the old estimate said 2/1); the `ReadbackLatency` estimate for the Bevy backend is now 3.

### Recovery (`prism_gpu::recovery`, E2_REC)

```rust
pub fn prism_error_handler(..) -> RenderErrorPolicy;    // installed by PrismGpuPlugin::finish
#[derive(Resource)] pub struct UserRenderErrorHandler(pub RenderErrorHandlerFn);
pub fn recover_on_device_lost(..); pub fn always_recover(..);   // ready-made handlers
#[derive(Resource)] pub struct GpuRecoverySettings { residual_window_frames: u32 /*3*/, max_recoveries: u32 /*8*/, wgpu_settings: WgpuSettings }
#[derive(Resource)] pub struct GpuRecoveryState;        // recoveries(), residual_errors(), is_recovering()
#[derive(Resource)] pub struct GpuDeviceGeneration;     // .get(): +1 on each RenderStartup (Arc in both worlds)
#[derive(Message)] pub struct GpuStateLost { error: ErrorType, description, recovery: u32, gpu_only_buffers: Vec<AssetId<ShaderBuffer>> }
// prism_compute:
#[derive(Component)] pub struct RerunOnRecovery;        // in the prelude
```

- The wrapper delegates to the handler that was installed (the user's or Bevy's default, which exits the app). If the user inserts another `RenderErrorHandler` later, a system in `First` moves it into `UserRenderErrorHandler` and reinstalls the wrapper. In other words, **Prism does not change the policy**: to recover, the user's handler returns `Recover` (or uses `recover_on_device_lost`/`always_recover`).
- On `Recover`: emits `GpuStateLost` (buffers without `MAIN_WORLD` go into `gpu_only_buffers`) and opens the tolerance window. An error that arrives while the recover has not finished, or up to `residual_window_frames` afterwards, is **residual** (rule 4): it becomes another silent `Recover`, with no new message. Above `max_recoveries`, it returns `StopRendering` and `AppExit::error()`.
- A non-blocking `poll` per frame in `Render` (`Cleanup`), in addition to the readback extract's `poll` (rule 3). With it, the `DeviceLost` from a `destroy()` is handled on the very next frame.
- `keep_cpu_copy`: verified. `params` (with a CPU copy) comes back with its data; the GPU-only buffer comes back zeroed and is re-seeded by `RunOnce` + `RerunOnRecovery`.
- Hooks in `prism_compute` (its own file `src/recovery.rs`; one line in `plugin.rs`, `mod`/`pub use` in `lib.rs`): `rerun_after_recovery` (on `GpuStateLost`, `RerunOnRecovery` + `Paused` jobs without `RunOnce` get `RunOnce` again), `apply_compute_disabled` and `init_kernel_render_resources::<K>(app)` (`#[doc(hidden)]`: initializes `KernelPipelines<K>` when the kernel is registered after `RenderStartup`, used by `prism_test`).
- Test (`cargo test -p prism_test --test recovery`): 100k particles, `RecSeed` (`RunOnce` + `RerunOnRecovery`) on a GPU-only buffer, `RecClear` + `RecStep` per frame, `CpuMirror` of the counter. Scenario `device_lost` (real `wgpu::Device::destroy()`) and `validation` (job with 1,000,000 workgroups). Both give `PASS`: `GpuStateLost` with the right buffer, device generation 1 → 2, `RecSeed` ran 2×, 100,000 valid particles and the tick advancing 30 frames later, and `params` read back equal. In `device_lost`, the residual validation error from the destroyed device was absorbed (`residuals 1`).

### Capabilities (`prism_gpu::capabilities`, E2_CAP)

```rust
#[derive(Resource)] pub struct GpuCapabilities { has_device, adapter_name, backend, compute, subgroups, subgroup_min_size, subgroup_max_size,
    mesh_shaders, timestamps, timestamps_inside_passes, texture_binding_arrays, buffer_binding_arrays, storage_binding_arrays,
    max_binding_array_elements, max_workgroups_per_dimension, max_invocations_per_workgroup, max_workgroup_size: UVec3,
    max_workgroup_storage_bytes, max_storage_buffer_binding_size, max_storage_buffers_per_stage, storage_formats: Vec<StorageFormatSupport> }
impl GpuCapabilities { fn none(); fn from_parts(..); fn from_device(&RenderDevice, Option<&RenderAdapter>, Option<&RenderAdapterInfo>); fn storage_format(fmt) }
#[derive(Resource, Default)] pub enum ComputeFallback { Error, #[default] Warn, Disable }
impl ComputeFallback { pub fn decide(self, &GpuCapabilities) -> FallbackAction }   // pure logic
#[derive(Resource)] pub struct ComputeDisabled { pub reason: String }
```

- The resource is computed in `PrismGpuPlugin`'s `finish` (it already exists in `Startup`) and recomputed in `First` when the main world's `RenderDevice` changes (recover). No device: `GpuCapabilities::none()`.
- `Error` → `error!` + `AppExit::error()`; `Warn` → warning; `Disable` → inserts `ComputeDisabled`, and `prism_compute` pauses all jobs (with `JobStatus::Error`) and unpauses them if compute comes back.
- GPU-less tests: fake WebGL2 profile (`WgpuLimits::downlevel_webgl2_defaults`, without `COMPUTE_SHADERS`), fake desktop, `decide` and the systems (insert/remove `ComputeDisabled`, emit `AppExit`).
- Compat (`error.rs`) gained: `RenderAdapter`, `RenderAdapterInfo`, `RenderDevice`, `WgpuFeatures`/`WgpuLimits`/`DownlevelFlags`/`DownlevelCapabilities`/`TextureFormatFeatureFlags`, `poll_device`, `destroy_device` (tests), `downlevel_capabilities`, `texture_format_features` and `probe_adapter`. For this, compat depends on `wgpu` 30.0.2 directly (same version and features as Bevy, no recompilation).

### `prism_test` (E2_TEST)

```rust
pub struct GpuTestContext;   // headless App: DefaultPlugins without window/winit, without PipelinedRenderingPlugin (default) + Prism plugins
impl GpuTestContext {
    fn new() -> Option<Self>; fn with_config(GpuTestConfig { pipelined, shuffle_seed }) -> Option<Self>;
    fn buffer<T>(Vec<T>) -> GpuBuffer<T>; fn buffer_uninit<T>(n) -> GpuBuffer<T>; fn buffer_desc(desc); fn assets(|&mut GpuAssets| ..);
    fn add_kernel::<K>(); fn run<K: Kernel>(kernel, dispatch);   // RunOnce + BlockOnFirstUse, waits for it to run; panics with the JobStatus::Error
    fn read<T>(&GpuBuffer<T>) -> Vec<T>; fn update(); fn update_n(n); fn update_until(what, max_frames, |&mut World| bool) -> u32;
    fn spawn(bundle) -> Entity; fn app(); fn world(); fn world_mut(); fn adapter_name(); fn set_frame_budget(n);
}
#[prism_test] fn t(gpu: &mut GpuTestContext) { .. }                  // prism_macros/src/prism_test.rs; the body may return Result<(), E>
#[prism_test(shuffle_seeds = N)] fn t(gpu: &mut GpuTestContext) { .. }
```

- **Deviation:** `gpu.run(kernel, dispatch)` takes the `Dispatch` (the proposal's example did not have it). Kernels can be registered after the first frame (`init_kernel_render_resources`).
- SKIP: `PRISM_SKIP_GPU`, or `probe_adapter()` with no adapter, or no render world → `None`; `#[prism_test]` prints `SKIP <name>` and passes. A global mutex serializes the contexts of the same binary; `LogPlugin` is only added to the first one. Waits fail immediately if the app asks to exit (a render error with the default handler), instead of waiting for the timeout.
- **Shuffle:** `ScheduleBuildSettings`'s `shuffle_seed` only exists with `bevy_ecs`'s `debug` feature. The opt-in feature `prism_test/shuffle` enables `bevy/debug` (a direct dependency on `bevy_ecs` would break Bevy's derives in the crate, because `BevyManifest` would then resolve `bevy_ecs`). With it, each seed creates a new context and applies `shuffle_seed` to **all** schedules of the main and render worlds. Without it, the test runs 1× and warns. Measured cost: enabling the feature creates a second set of Bevy artifacts (`cargo test -p prism_compute --features prism_test/shuffle --test prism_test_kernels`: 40 s and +0.35 GB with this `target/`'s cache, which already had artifacts with `debug`; phase-0 estimates a cold Bevy build at ~3 min and ~3 GB). That is why it is not in `check.sh`. Result: `produce_consume_order_is_schedule_independent` ok with 4 seeds.
- Migration: `crates/prism_compute/tests/prism_test_kernels.rs` rewrites scenarios 1 (produce/consume order with `JobOrder`, with `shuffle_seeds = 4`), 2 (`RunOnce` + `override WG`) and 4 (`#[variant]`) from `gpu_kernels.rs` with `#[prism_test]` (`gpu_kernels.rs` stays, because it covers running the scenarios simultaneously in a single app). `prism_compute` gained the dev-dependency `prism_test` (a dev-dependency cycle, allowed by Cargo).
- Bead prism-aov.16 (golden images, Phase 3) remains open. The TODO is in `prism_test`'s rustdoc.

### Headless (E2_HDL)

```rust
pub struct PrismHeadlessPlugin;   // bevy_prism (and prelude): App::new().add_plugins((MinimalPlugins, PrismHeadlessPlugin))
```

- Adds whatever is missing among `WindowPlugin` (no window, `ExitCondition::DontExit`), `AssetPlugin`, `ImagePlugin`, `MeshPlugin`, `CameraPlugin`, `RenderPlugin`, `CorePipelinePlugin` and the three Prism plugins. **Deviation from §7.8:** using only the minimal render setup is not possible. `RenderPlugin` needs `Assets<Mesh>` (`MeshPlugin`) and `ClearColor` (`CameraPlugin`), and the `RenderGraph`'s command buffers are only submitted by `CorePipelinePlugin`'s `submit_pending_command_buffers`. Without it, dispatches are recorded and marked as executed, but never reach the GPU (the result came back zeroed).
- Example `crates/bevy_prism/examples/headless_sum.rs` (`-- --len N`): 100M `u32`s in 4 buffers of 25M (`keep_cpu_copy = false`), 4 `RunOnce` jobs with per-workgroup reduction and a 64-bit atomic counter (carry from the old value returned by `atomicAdd`). In release: `sum on the GPU: 12751085686 (281 ms since start)`, `PASS: GPU == CPU (100000000 numbers)`, 1.3 s in total.

### Other deviations and notes

- `readback_bench` accepts `PRISM_READBACK_BACKEND=bevy`.
- `PrismGpuPlugin` now registers readback, recovery and capabilities. The initial `ReadbackLatency` is 2 (Prism) or 3 (Bevy).

## Wave 2 — Instances: API and deviations

Bead E2_INST (prism-qzi.10). New crate `prism_instances` (in `PrismPlugins` and in `bevy_prism`'s prelude); compat: new module `prism_bevy_compat::mesh_render`. Not a single line in `prism_compute` (it only uses the public API: `GpuConsumer`, `add_prism_render_system`, `RenderSystemRegistry`, `PrismResources`).

### Public API

```rust
#[derive(GpuType)] #[gpu(module = "bevy_prism::instances")]
pub struct InstanceTransform { pub position_scale: Vec4 /* xyz local pos, w scale */, pub color: Vec4 } // ::new(pos, scale, color)
#[derive(Component)] #[require(NoFrustumCulling, NoAutomaticBatching)]
pub struct GpuInstances;   // together with Mesh3d(handle)
impl GpuInstances {
    fn count<T: GpuType>(&GpuBuffer<T>, n: u32) -> Self;
    fn indirect<T: GpuType, A: DrawArgs>(&GpuBuffer<T>, args: &GpuBuffer<A>) -> Self;   // A = DrawIndirectArgs | DrawIndexedIndirectArgs | u32
    fn indirect_at<T, A>(&GpuBuffer<T>, count_buffer: &GpuBuffer<A>, byte_offset: u64) -> Self; // e.g. an atomic counter (0)
    fn set_count(&mut self, n); fn instances(); fn instance_count() -> &InstanceCount; fn consumer() -> GpuConsumer;
}
pub enum InstanceCount { Fixed(u32), Indirect { args: Handle<ShaderBuffer>, byte_offset: u64 } }
pub trait DrawArgs: GpuType { const INSTANCE_COUNT_OFFSET: u64 = 4; }
#[derive(Component, Default)] pub struct GpuInstanceMaterial { pub lighting: InstanceLighting /* Unlit | Lambert { direction, ambient } */, pub shader: Option<Handle<Shader>> }
// ::unlit(), ::with_shader(h)
pub struct PrismInstancesPlugin;  pub const INSTANCES_SHADER: Handle<Shader>; pub const INSTANCES_SHADER_SOURCE: &str; pub const COUNT_COPY_LABEL = "prism_instances::count";
```

```rust
// GPU culling (tests/gpu_instances.rs): reset → cull (atomicAdd on args[1]) → indirect draw.
let args = gpu.indirect_buffer(vec![0u32; 5]);          // DrawIndexedIndirectArgs as u32 (atomics)
commands.spawn((Mesh3d(cube), GpuInstances::indirect(&visible, &args), GpuInstanceMaterial::unlit()));
commands.spawn((Cull { all, visible, args: args.clone(), bounds }, Dispatch::per_element(&all), GpuOrder::after("reset")));
commands.spawn((CullReset { args }, Dispatch::threads(1), GpuLabel::new("reset")));
```

### How it works

- **Graph:** a system in `PostUpdate` (before `PrismComputeSystems::Graph`) inserts/updates the `GpuConsumer::new(AfterPrepass)` that reads the instance buffer and the count buffer (removed together with `GpuInstances`). A global job without a `GpuStage` that writes these buffers is inferred to `FrameStart` (in the test: `reset FrameStart#0, cull FrameStart#1, copy AfterPrepass#2`).
- **Indirect count:** the argument buffer that the draw uses is **internal** (per entity, rebuilt every frame) with the correct `index_count`/`first_index`/`base_vertex` for the mesh's position in Bevy's `MeshAllocator` (meshes live in shared slabs: arguments written by the user would not have the right offsets). The render system `prism_instances::count` (registered with `add_prism_render_system`, stage `AfterPrepass`) copies **only** the 4 bytes of `instance_count` from the user's buffer (`copy_buffer_to_buffer`). Its accesses (reads of all count buffers) are updated per frame via `RenderSystemRegistry::get_mut`, and it is turned off when there are no indirect instances. The graph orders it after the kernels that write the count (RAW). The user only needs `COPY_SRC` (the `GpuBuffer` default), not `INDIRECT`.
- **Render:** a custom `SpecializedMeshPipeline` (key: camera target format, MSAA, topology, shader); `@group(0)` = `ViewUniform` (dynamic offset), `@group(1)` = `instances` (storage) + `InstanceParams` (the entity's `world_from_local`, light, flags). Only the vertex position (`@location(0)`) is used; the normal is flat, from the position derivatives in the fragment (works with any mesh). Always `draw_indexed_indirect`/`draw_indirect` (also for the fixed count). One `Transparent3d` item (`add_transient`) per entity and camera.
- **Phase 3 hook:** `GpuInstances` only describes the source (buffer + count); the material decides the draw. `GpuInstanceMaterial::shader` already allows swapping the shader while keeping the binding contract (table in the crate's rustdoc). Phase 3's `SurfaceMaterial` should read the same source (the render world's `PreparedInstances` already has, per entity, the `@group(1)` bind group and the arguments) and swap only the pipeline.
- **Recovery:** the pipeline and the specialization cache are `init_gpu_resource`; argument/parameter buffers and bind groups are rebuilt per frame.

### Deviations

- **Its own crate** instead of `prism_compute/src/instances*`: zero conflict with the "Jobs API" wave, and `prism_compute` does not come to depend on the 3D pipeline.
- **Minimal built-in material, not PBR:** Lambert with a fixed directional light (or `Unlit`); scene lights, shadows and tonemapping in the shader (cameras without HDR) are not applied.
- **`Transparent3d` phase, not `Opaque3d`:** the item is sorted and writes/tests depth, but it is drawn after the opaques and does not enter the prepass (no depth/normal prepass, no SSAO/TAA motion vectors). Binned `Opaque3d` requires the `DirtySpecializations`/`PendingQueues` protocol and is left for Phase 3 with `SurfaceMaterial`.
- **Bevy's culling disabled:** `#[require(NoFrustumCulling)]` (the mesh's AABB says nothing about where the instances are); `NoAutomaticBatching` prevents Bevy's batching from merging two `GpuInstances` with the same mesh into a single item (the second one would be skipped). `Visibility` and `RenderLayers` are respected (a view queues the item only if its layers intersect the entity's; before prism-3xc.27 the item went to all 3D cameras).
- **`GpuMesh::new(&vertices, &indices).indirect(&args)` not implemented** (GPU-generated geometry; needs vertex pulling from storage buffers). TODO in `prism_instances`'s rustdoc and a note on bead prism-qzi.10.

### Tests

- `crates/prism_instances/tests/gpu_instances.rs` (GPU, `harness = false`, `SKIP` without an adapter; 3 cameras with an `Image` target, `Msaa::Off`, pixel checks on the `Screenshot::image`s):

```
plan: reset FrameStart#0, cull FrameStart#1, copy AfterPrepass#2
PASS GPU culling + GpuInstances::indirect: instance_count = Some(5000) (expected 5000), left half 66.0% covered, right half 0 px
PASS GpuInstances::count(&buf, 4): 4 green quadrants true, center [0, 0, 0, 255] (5th instance not drawn)
PASS GpuInstanceMaterial::with_shader (Vec4 instances): center [255, 0, 255, 255], corner [0, 0, 0, 255]
PASS graph: reset → cull → instance_count copy (prism_instances::count)
```

- Example `crates/bevy_prism/examples/instances.rs`: 100,489 cubes (317² grid) animated by a kernel (wave), `GpuInstances::count`, Lambert. `PRISM_EXIT_AFTER=300 PRISM_NO_VSYNC=1`, release, M4 Pro, 1280×720 window (2× scale): mean 6.25 ms (160 fps), p50 5.71 ms, p95 15.02 ms; `PASS: 100489 instances; height of cube 0 = 0.65 (219 distinct values)`. Screenshot: `docs/img/phase-2/instances.jpg`.

![instances](img/phase-2/instances.jpg)

## Wave 2 — Jobs API: API and deviations

Beads E2_JOB, E2_CMD, E2_DBL, E2_SEQ, E2_RUN. Crates: `prism_compute` (new files `dynamic.rs`, `commands.rs`, `double.rs`, `sequence.rs`, `runs.rs`, `step.rs`; `render.rs`/`plugin.rs`/`graph.rs`/`kernel.rs`/`job.rs` changed) and `prism_macros/src/kernel.rs` (`ping_pong`). No existing public item was renamed (`GpuStage`, `Access`, `GpuConsumer`, `PrismResources`, `Dispatch`, `DrawIndirectArgs` stay the same).

### Public API

```rust
// E2_JOB — level 1, dynamic by name
#[derive(Asset)] pub struct KernelAsset { pub shader: Handle<Shader>, pub entry: String, pub path: Option<String> }
#[derive(SystemParam)] pub struct KernelAssets;   // .load("shaders/x.wesl#entry") -> Handle<KernelAsset> (without #: "main"), .add, .get
pub fn load_kernel_asset(&mut World, &str) -> Handle<KernelAsset>;
#[derive(Component)] pub struct ComputeJob;       // requires JobStatus etc. (like kernels)
impl ComputeJob { new(h), bind(name, &GpuBuffer|&GpuTexture|&Handle<Image>|JobResource::sampler(..)), bind_sampler,
                  bind_double(name, &DoubleBuffer) /* name_in/name_out */, bind_double_texture, set(name, f32|u32|i32|bool|VecN|UVecN|IVecN|Mat4),
                  set_uniform(name, &T: GpuType), shader_def(ShaderDefVal), named(..) }
pub fn resolve_compute_job(name, entry, &ComputeJob, &ShaderReflection) -> Result<ResolvedJob, ShaderDiagnostic>; // pure logic, tested on the CPU

// E2_CMD — level 3, imperative
#[derive(SystemParam)] pub struct GpuCommands;
impl GpuCommands { dispatch(impl IntoComputeStep) -> DispatchBuilder, swap(&impl Swappable), run(impl GpuAlgorithm) -> RecordedRange, trigger(Entity) }
impl DispatchBuilder { threads, threads_3d, workgroups, per_element, per_pixel, indirect, with(Dispatch), stage, label, after, before, order, policy }
impl RecordedRange { stage, label, after, before, len }        // applies to all of the algorithm's commands
pub trait GpuAlgorithm { fn record(self, &mut GpuCommands); fn register(&mut App) {} }
pub trait GpuAlgorithmAppExt { fn add_gpu_algorithm<A: GpuAlgorithm>(&mut self) }
pub trait IntoComputeStep  /* K: Kernel, ComputeJob, ComputeStep */;  pub struct ComputeStep;  // type-erased kernel

// E2_DBL — ping-pong
pub struct DoubleBuffer<T>;  // new(a, b), front(), back(), buffers(), swap(), swap_state(), resources()
pub struct DoubleTexture;    // same, with GpuTexture
pub struct SwapState;        // shared parity (Arc); front_index(), swap()
pub enum PingPongSide { In, Out };  pub trait Swappable;  pub trait DoubleAssetsExt for GpuAssets { double_buffer, double_buffer_uninit, double_texture_2d, double_texture_3d }
// #[storage(ping_pong)] x: DoubleBuffer<T>                      → x_in: var<storage, read> + x_out: var<storage, read_write>
// #[storage_texture(ping_pong, format = "..")] x: DoubleTexture → x_in: texture_2d<f32> + x_out: texture_storage_2d<fmt, write>
// KernelResource::{DoubleBuffer, DoubleImage} { ids, swap, side }

// E2_SEQ
#[derive(Component)] pub struct ComputeSequence;  // new(name), step(k, Dispatch), step_labeled(label, k, Dispatch), swap(&x), repeat(n, |s, i| ..), len()

// E2_RUN
pub enum RunEvery { Frame, FixedHz(f32), Fixed }   // lost `Eq` (f32)
#[derive(Component)] pub struct RunOnChange;  #[derive(Component)] pub struct RunManual;
PrismComputeSystems::{PlanDynamic, Runs}            // new sets in PostUpdate: Plan → PlanDynamic → Runs → Graph
```

### How it works

- **Type-erased steps (`step.rs`).** `ComputeJob`, `ComputeSequence` and `GpuCommands` use the same mechanism: a step stores the kernel without its type (`Box<dyn StepKernel>`, implemented for every `K: Kernel` and for `ComputeJob`). In the main world, the step validates its variant (the same per-variant validation/cache as typed jobs — `plan_variant::<K>` was pulled out of `plan_jobs` — or the by-name resolution of `ComputeJob`) and produces an `ExtractedStep`; in the render world, the `ExtractedStep` carries the function that prepares it with its kernel's pipeline core (`PipelineCore`, shared with the typed path). Typed jobs spawned as entities stay on the per-kernel path (`prepare_jobs::<K>`).
- **`PipelineCore` (render).** What used to be `KernelPipelines<K>` became a non-generic core (layouts, pipelines per variant + entry point + constants, bind groups per `(key, parity combination)`, view bind groups). Bind groups not used in the previous frame are discarded (before: per live entity). Dynamic kernels have cores in `DynamicPipelines` (`init_gpu_resource`, recreated on recover), per shader + entry + layout.
- **Ping-pong.** The parity of each double resource is an `Arc` shared by both worlds, but **only the render world flips it**: when recording a dispatch, the bind groups for the 2^N parity combinations (N ≤ 4 distinct double resources) are already prepared and the executor picks the one for the current parity; after the dispatch it applies the swaps (auto-swap and `.swap()`). That is why it is exact with pipelined rendering, with several runs in the same frame and between sequence steps. `DoubleBuffer::swap()` in the main world is queued and applied in `ExtractSchedule` (main world stopped → no race). In the graph, both sides count as `ReadWrite`.
- **Runs (`runs.rs`).** Internal component `JobRuns` (required on every job), decided in `PrismComputeSystems::Runs`. `Frame`/`FixedHz`/`Fixed` = N runs this frame (lost if the pipeline is not ready); `RunOnChange`/`RunManual` = a monotonic request counter, and the render world stores per entity how many it has already run (the same `JobFeedback` channel as `RunOnce`), so a request never runs twice or gets lost. Jobs with 0 runs are still extracted (the pipeline is prepared and `JobStatus` becomes `Ready` before the first trigger). Several runs in a frame = the same dispatch repeated back to back in the same node. Priority: `RunOnce` > `RunManual` > `RunOnChange` > `RunEvery`. `FixedHz` uses virtual `Time` (max. 16 per frame); `Fixed` counts `FixedMain` runs (a system in `FixedFirst`, reset in `First`). `RunOnChange` = `Changed<component>` (including on creation) or `AssetEvent::Modified` for a bound buffer/image (`PrismComputeSystems::Plan` now runs after `AssetEventSystems`); GPU writes do not count; changes before running coalesce.
- **Sequence.** Decision: **one node** in the graph (accesses = union of the steps; stage from the entity's `GpuStage` or inferred). In the render world the steps become consecutive dispatches with the same `rank`/batch (one compute pass; stable sorting keeps the order), repeated if the sequence runs more than once in the frame. All or nothing: it only runs if all steps are ready; `JobStatus` = the worst of the steps. Within a sequence there is **no auto-swap** (the swaps are the `.swap()`s written out, as in the example in proposal §7.5). `ComputeSequence::new(name)` inserts `GpuLabel(name)` if missing; timings are per step with the name `"<sequence>/<kernel>"` (repetitions add up in `PrismTimings`, `runs` = number of runs).
- **Commands.** `GpuCommands` records into a resource (`GpuCommandQueue`); `plan_commands` (`PlanDynamic`) plans, and each command becomes a graph node with the kernel's accesses. Recording order = a hard constraint between commands with the same stage (explicit or both inferred), via hidden labels `__prism_cmd_<seq>`; across systems, the order in which they ran applies. They run once, in the frame in which they were planned (recorded before `PlanDynamic`; after it, in the next one). Default policy `BlockOnFirstUse`. A command's bind group cache is keyed by (name, n-th command with that name in the frame), stable across frames.

### Deviations

- **`Handle<Kernel>` → `Handle<KernelAsset>` via `KernelAssets::load`**, not `asset_server.load("x.wesl#entry")`: in Bevy 0.20, with a label in the path the loader is chosen by extension (`AssetLoaders::find`), which would collide with the `.wesl` `ShaderLoader`. `load` loads the `Shader` and creates the asset right away (same path → same handle).
- **`ComputeJob` only uses `@group(0)`**; sampled textures only filterable `f32` without multisampling; no atomic storage texture nor `sampler_comparison`. Every binding of the composed shader (from all entry points in the file) needs a `.bind` — reflection does not say which ones the entry point uses. Uniforms are not bound to buffers: they are assembled from the `.set` calls (members without a value = 0). Resolution runs every frame (cheap; no per-job cache).
- **`.set` on an override accepts any scalar** (converted to the constants' `f64`, with an integer/sign check for `u32`/`i32`); on a uniform, the WGSL type and the size must match exactly.
- **Commands/sequences do not accept kernels with `#[view]`** (error in `JobStatus`/log). Typed kernels used by them must be registered with `add_kernel` (a `GpuAlgorithm` does this in `register`).
- **A command whose shader has not loaded yet is discarded** (`debug!`), not deferred. *(Changed in wave 3: it is now deferred, see "Wave 3 — prism_std".)*
- **Ping-pong in per-camera stages**: the auto-swap happens on each recorded run, i.e. once per camera.
- **`KernelBinding::name` is still `&'static str`**: the names discovered by reflection are interned (one per distinct name in the process).
- `TriggerGpu` as `EntityCommands` was not done: triggering is `GpuCommands::trigger(e)`.

### Tests

- `crates/prism_compute/tests/jobs_api.rs` (`#[prism_test]`, 7 tests; shaders `dyn_scale`, `dyn_seed`, `append`, `pp_inc`, `jacobi`, `tick` in `crates/prism_compute/assets/shaders/`):

```
PASS dynamic ComputeJob: bind/set by name (uniform, member, override)
PASS ComputeJob: wrong name → ShaderError with "did you mean"
PASS RunEvery::FixedHz(30): 29.8 runs/s
PASS RunEvery::Fixed: 64 runs for 64 FixedUpdate
PASS GpuCommands: recording order across two systems ([1, 2, 3, 1, 2, 3, 1, 2, 3])
PASS DoubleBuffer: 39 runs, front = 39, back = 38
PASS DoubleBuffer: explicit swap and 3 runs in the same frame (front = 42)
PASS RunManual: only runs on trigger (2 + 1 triggers → 3 runs)
PASS RunOnChange: 3 runs (creation, component, buffer) in 80+ frames
PASS ComputeSequence: Jacobi 40 iterations == CPU (max error 0e0)
PASS ComputeSequence: per-step timings (jacobi/jacobi × 40)
```

- `tests/kernel_cpu.rs`: `ping_pong_generates_in_out_bindings` and `compute_job_resolution_by_name` (bind/set/override, accesses, "did you mean", unbound binding, wrong type, entry point). Unit tests in `double.rs`, `runs.rs`, `render.rs`.
- `gpu_kernels.rs`, `gpu_graph.rs`, `prism_test_kernels.rs` and `prism_test --test recovery` stay green; `PRISM_EXIT_AFTER=200` on `boids` and `game_of_life`: `PASS`. `./scripts/check.sh` green.

## Wave 3 — prism_std: API and deviations

Beads E2_SCAN, E2_RED, E2_SORT, E2_CMP, E2_IMG. Crate `prism_std` (in `PrismPlugins` and in `PrismHeadlessPlugin`; re-exported as `bevy_prism::std_algos`, also in the prelude, so as not to shadow Rust's `std`). It only uses the public API of the other crates, plus a fix in `prism_compute::commands` (below).

### Public API

```rust
pub struct PrismStdPlugin;                    // = add_gpu_algorithm for all of them (idempotent)
pub const MAX_ELEMENTS: u32 = 1 << 28;        // limit of the 1D algorithms (sums arena)
pub fn subgroups_enabled() -> bool;           // GpuCapabilities::subgroups of the current device
// all 1D algorithms: .subgroups(bool) forces the path with/without subgroups

scan::{ExclusiveSum, InclusiveSum}::new(&input: GpuBuffer<u32>, &output)          // wrapping
reduce::{Sum, Min, Max}::<T>::new(&input: GpuBuffer<T>, &out: GpuBuffer<T>)       // T: u32 | f32 (ReduceElement)
reduce::MinMax::<T>::new(&input, &out: GpuBuffer<T::Pair>)                       // UVec2 | Vec2, 1 element
sort::SortScratch::new(&mut GpuAssets, capacity, with_values)
sort::RadixSort::new(&keys: GpuBuffer<u32>, &scratch).values(&vals: GpuBuffer<T /* 4 bytes */>)
compact::Compact::<T>::new(&src: GpuBuffer<T>, &flags: GpuBuffer<u32>, &dst, &count: GpuBuffer<u32>)  // T: multiple of 4 bytes
indirect::ArgsFromCount::new(&count, &args: GpuBuffer<A>, workgroup_size).count_index(i).args_index(j)
histogram::Histogram::new(&data: GpuBuffer<u32>, &bins: GpuBuffer<u32>).shift(s).accumulate()
image::StdImageFormat { Rgba8Unorm, Rgba16Float (default), Rgba32Float }
image::GaussianBlur::new(&DoubleTexture, sigma).format(f)  |  ::with_scratch(&img, &tmp, sigma)
image::MipChain::new(&mut GpuAssets, &base, size, format, levels /* 0 = full */); GenerateMips::new(&chain)
image::JfaScratch::new(&mut GpuAssets, size); JumpFlood::new(&seeds, &sdf_out /* r32float */, &scratch).empty_distance(d)
image::gaussian_radius(sigma) -> u32
prelude::*   // the types above
```

```rust
fn frame(mut gpu: GpuCommands, b: Res<Bufs>) {
    gpu.run(Compact::new(&b.all, &b.visible, &b.kept, &b.count));
    gpu.run(ArgsFromCount::new(&b.count, &b.args, 64));
    gpu.run(RadixSort::new(&b.keys, &b.scratch).values(&b.ids));
    gpu.run(ExclusiveSum::new(&b.counts, &b.offsets)).label("offsets");
}
```

### How it works

- **Embedded shaders.** Each internal kernel is a `#[derive(Kernel)]` with `shader = "embedded://prism_std/k/<kernel>.wesl"`. The WESL comes from a template in `src/shaders/*.wesl` (`include_str!`): `{{K}}` becomes the kernel's generated bindings module and `{{ENTRY}}` the entry points with and without subgroups. The result is registered in the `EmbeddedAssetRegistry`. A single template serves, for example, the three blur formats. Shared code (workgroup scan, constants) lives in the `prism_std::common` module (`register_wesl_module`). Nothing depends on the user's `assets` folder.
- **Sizes on the GPU.** The 1D algorithms start with a 1-thread dispatch (`setup`). It reads the input's `arrayLength` (or `256 × tiles`, in the sort's digit histogram) and writes `n`, the blocks per level and the indirect arguments, folded into Y above 65,535. The following passes use `Dispatch::indirect`. The CPU never needs to know `n`, and the algorithm operates on the whole buffer.
- **Arena with constant handles.** `info` (8 slots × 4 `u32`), `args` (8 slots × 2 levels × 3 `u32`, `INDIRECT`), `sums` (2¹⁹ + 4096 `u32`, ≈ 2 MB) and two dummy buffers. They are `ShaderBuffer`s in constant `uuid_handle!`s, created by the plugin, so `record` (with no access to the `World`) references them via `GpuBuffer::from_handle`. Algorithms recorded in the same frame use the arena in sequence: recording order is a hard constraint between commands and the graph orders by accesses. The slots are scan/reduce/compact (0), sort keys (1), sort digit histogram (2) and histogram (3).
- **Scan** (blocks of 1024 = 256 threads × 4): setup, block sums for levels 0 and 1, scan of level 2 (1 workgroup), of level 1 and of level 0 with the offset. That is 6 dispatches. The workgroup scan uses `subgroupInclusiveAdd` plus a serial scan of the subgroup totals (any subgroup size) with `@if(SUBGROUPS)`; without subgroups, Hillis-Steele in shared memory.
- **Reduce:** the same level structure over `(x, y)` pairs as `u32` bits. `FLOAT` does `bitcast<f32>`, and `constants::OP` picks sum, min, max or min+max. With subgroups, the workgroup reduction is a butterfly with `subgroupShuffleXor`; without them, a tree in shared memory.
- **Compact:** setup, the per-block sums of the flags (`p.z = 1`: value = `flag != 0`), their scan, and a pass that redoes the scan of the flags within the block and copies `size_of::<T>() / 4` words. No O(n) temporary. The thread of the last element writes `count[0]`.
- **Radix sort** (LSD, 4 passes of 8 bits, tiles of 4096 keys): `count` (digit histogram in shared memory → `hist[digit × tiles + tile]`), the exclusive scan of `hist` (the same scan, slot 2) and `scatter`. In `scatter`, each chunk of 256 keys is sorted by digit in shared memory with stable 1-bit splits (8 workgroup scans; an extra bit in the incomplete chunk moves the invalid ones to the end). Each key goes to `offset[digit, tile]` + the keys with the same digit already written in the tile + the position in the chunk. The keys (and values) go back and forth between the user's buffer and the `SortScratch`, and end up in the user's buffer.
- **Histogram:** clear (optional) and counting per tiles of 4096. With ≤ 4096 bins, shared-memory atomics summed into global memory at the end; above that, global atomics.
- **Images:** inputs as `#[texture]` (`textureLoad`, no sampler) and outputs as `#[storage_texture(write)]` with the format in the kernel (`StdBlurRgba8/16f/32f`, `StdDown*`). The blur does two passes (front → back → front). The JFA uses `#[storage(ping_pong)]` with auto-swap at each step: `init`, steps `2^(k-1)..1` plus an extra step of 1 (JFA+1) and `final` (Euclidean distance → `r32float`).

### Library fix (prism_compute, `commands.rs`)

- **Bug:** a command whose shader (or a new variant) was not ready yet was **discarded** in `plan_commands`. In a `GpuAlgorithm` with several dispatches, this caused only **part** of the algorithm to run: the passes that were already ready ran with another frame's intermediate data, or with garbage. Every new variant (for example `.subgroups(true)`, `inclusive`) starts out pending for one frame. So any `gpu.run(algorithm)` recorded once, at startup or with a new variant, was lost or corrupted.
- **Fix:** the commands of a `GpuCommands::run` form an **atomic group** (`RecordedCommand::group`, also applied to swaps). The plan processes blocks (a group or a standalone command). A pending block goes back into the queue **together with everything after it** (FIFO: recording order is preserved) and runs on the first frame in which it is ready. A block with an error is discarded entirely. After `MAX_COMMAND_DEFER_FRAMES` (600) frames pending, the command is discarded with `warn!`. `GpuCommandQueue::len()/is_empty()` count the deferred ones: after `PostUpdate`, `is_empty()` means "everything that was recorded runs this frame". That is what the tests use to wait for an algorithm.
- Documented consequence: a command recorded **every frame** before the shader loads accumulates and runs N times on the first ready frame.
- Test: `prism_compute/tests/jobs_api.rs::gpu_algorithm_deferred_until_shader_ready`, with no warm-up. It records `TwoTags` (2 dispatches) plus a standalone command before the shader loads and checks `[3, 1, 2, 3]` (count 3, order 1, 2, 3). Before the fix, the log stayed empty.

### Deviations

- **O(n) temporaries belong to the caller** (CUB style): `RadixSort::new(&keys, &scratch)` instead of `RadixSort::new(&keys)`, and `JumpFlood::new(&seeds, &sdf, &scratch)`. `record` has no access to the `World` (assets cannot be created there) and does not know `n` (`GpuBuffer` does not store the size). Everything that is O(1) or bounded stays in the internal arena.
- **`GaussianBlur::new(&DoubleTexture, sigma)`** instead of `(&img, sigma)`: the back texture is the intermediate one (or `with_scratch(&img, &tmp, sigma)`). The format goes in `.format(..)`, because `GpuTexture` does not say its format and the format is part of the kernel.
- **`GenerateMips::new(&MipChain)` with levels in separate textures**, not the mips of a single `Image`: Prism only binds the whole view of an image (there is no binding of a single mip level as a storage texture), and Bevy's `DownsamplePipeline` runs outside Prism's commands/graph. TODO for Phase 3: `KernelResource` with a per-mip-level view; then `GenerateMips::new(&img)` will write the mips of the `Image` itself.
- **Subgroups decided at record time:** a global `AtomicBool` copied from `GpuCapabilities::subgroups` in `First`. `record` does not read resources. In a process with two different devices, the one from the last updated `App` wins; `.subgroups(bool)` forces it.
- **Limits:** 2²⁸ elements in the 1D algorithms; `Rgba32Float` needs `FLOAT32_FILTERABLE` to be read; JFA up to 65,535 px per side (16-bit coordinates).
- **Sort performance:** ≈ 1 Gkey/s at 16M (17 ms). The 1-bit splits in `scatter` are the bottleneck; per-subgroup multisplit (ballot) remains a TODO.

### Tests

`crates/prism_std/tests/std_algorithms.rs` (`#[prism_test]`, 9 tests; with and without subgroups when the device has them; `n ∈ {1, 31, 256, 1000, 65537, 1M}`; auxiliary texture I/O shaders in `crates/prism_std/assets/shaders/`):

```
PASS exclusive/inclusive scan (shared|subgroups) n = [1, 31, 256, 1000, 65537, 1000000]
PASS reduce Sum/Min/Max/MinMax u32 and f32 (shared|subgroups)     // f32: |error| ≤ 1e-5 · Σ|x|
PASS RadixSort stable key-value (shared|subgroups) + duplicates/equal/reversed/sorted
PASS RadixSort keys only (n = 70000)
PASS Compact<u32> (shared|subgroups); PASS Compact<Vec4> (n = 5000, 715 kept)
PASS ArgsFromCount (0, 1, 1000, 64×65535, 64×65536 → folded into Y)
PASS Histogram (256 local bins, 10000 global, accumulate, shift)
PASS GaussianBlur rgba16float 64×48 σ=2 / 37×53 σ=4 / 130×9 σ=0.8: max error ≤ 8.9e-4; rgba8unorm 40×30: 3.3e-3
PASS GenerateMips 64×64 (7 levels) and 40×24 (6 levels): max error 4.3e-4 vs 2×2 average
PASS JumpFlood 64×48 (12 seeds), 100×37 (40), 33×65 (1): max error 0.000 px vs brute force, 100% exact
PASS Compact → RadixSort → Histogram → ExclusiveSum → Sum in the same frame (n = 300000)
```

Performance: example `crates/bevy_prism/examples/std_bench.rs` (`PrismTimings`, 1M and 16M; 1024² and 4096² images). Debug and release tables in [`docs/perf/prism_std.md`](perf/prism_std.md). In release, 16M: scan 1.02 ms, sum 0.43 ms, compact 1.17 ms, histogram 0.86 ms, sort 17 ms (keys) / 17–25 ms (key+value). At 4096²: blur σ=4 7.0 ms, mips 0.92 ms, JFA 20 ms.

## Wave 4 — Examples: deviations

Beads E2_FLU, E2_PAR and X6, plus the documentation. Examples in `crates/bevy_prism/examples/` (`fluid.rs`, `particles.rs`, `bench_raw_vs_prism.rs`), shaders in `crates/bevy_prism/assets/shaders/{fluid,particles}/`. The examples only use `bevy_prism::prelude` (and `std_algos::prelude`). `bench_raw_vs_prism` uses Bevy's internal APIs on purpose, because it is the Prism-free reference (examples are outside `tests/boundary.rs`). That is why `bevy_prism` gained the dev-dependency `prism_bevy_compat`, for the stopwatch's `QuerySet`.

### Library changes (with tests)

- **`InstanceBlend::{Opaque, Alpha, Additive}`** (`prism_instances`, field `GpuInstanceMaterial::blend` + `with_blend`). Before, drawing was opaque only, which made sorting particles back to front pointless. With `Alpha`/`Additive`, the pipeline blends (`BlendState::ALPHA_BLENDING` / additive), tests depth but does not write it, and the built-in shader returns the instance's alpha (`flags.y`). The draw order is the buffer's. The specialization key gained `blend`. Test: scenario 4 of `prism_instances/tests/gpu_instances.rs` (`PASS InstanceBlend::Alpha (50% red over green): center [188, 188, 0, 255]`).
- **`GpuCommands::pending()`** (`prism_compute`): number of commands in the queue, deferred or recorded this frame. Whoever records the same work every frame (`particles`) waits for `pending() == 0` so as not to pile up copies while the shaders load. Without this, they would all run together on the first ready frame. `GpuCommandQueue` cannot be used for this inside a system that already has `GpuCommands`, because the access conflicts (B0002). Unit test: `commands::tests::pending_counts_recorded_items`.
- **An unregistered kernel in a sequence/command is now logged.** `StepPlan::Error` was treated as "already reported", but "not registered: call app.add_kernel" was not logged anywhere: it only showed up in `JobStatus`. New variant `StepPlan::Unreported`.
- **Fixed CPU cost** (see X6): `extract_jobs::<K>` exits early for kernels with no jobs (no `JobFeedback` lock, no `Commands::insert_resource`; the resource is reused in place), and `build_graph` reuses the `PrismGraph` when the nodes and the `GraphSettings` have not changed (without marking a change). The existing graph and GPU tests stay green.
- **`PRISM_GPU_TIMINGS=1`** in `PrismExamplePlugin`: enables `PrismTimings` and prints the mean GPU time per frame in the output.

### E2_FLU — `fluid`

- A `ComputeSequence` (`RunEvery::Frame`) with splat → velocity advection → divergence (+ zeroes the pressure) → pressure → projection → dye advection → measurement. Velocity and pressure are `DoubleBuffer`s (`Vec2`/`f32`), the dye is an `rgba16float` `DoubleTexture`, and the `Sprite` shows a third `rgba8unorm` texture, written by the measurement. The swaps are the `.swap(..)` calls. Per-frame parameters (mouse/script, `dt`) live in a `GpuBuffer<FluidParams>` rewritten with `write_range`, because the steps of a sequence are immutable.
- **Discretization:** a collocated grid treated as "staggered" (forward-difference divergence, backward gradient). This way `div(∇p)` is exactly Jacobi's 5-point Laplacian, and the divergence measured after projection is the solver's residual. **Damped** Jacobi (ω = 0.8): plain Jacobi does not damp the checkerboard mode.
- **Deviation: multigrid.** With 40 Jacobi iterations at 512², the projection removes practically no divergence. Jacobi only "diffuses" it: Σ|div| after/before = 97% per frame, and the field ends up with Σ|div| ≈ 59% of Σ(|∂u/∂x|+|∂v/∂y|). Confirmed in a numpy simulation of the same discretization (0.88–0.90 with 40 iterations starting from zero). The **same 40 iterations** became the smoother of a V-cycle (512² → 16²: 3 + 3 iterations on 5 levels and 10 on the coarsest; `MgRestrict` sums the residual in 2×2 blocks, `MgProlong` interpolates bilinearly). The V-cycle is assembled in Rust with `ComputeSequence` (≈ 50 dispatches). The `Jacobi` kernel takes the grid side (`#[uniform] n`) and serves all levels. `PRISM_FLUID_SOLVER=jacobi` goes back to the plain Jacobi from proposal §7.5 (the check fails on purpose).
- **Cold start:** pressure starts at 0 every frame. Reusing the previous frame's pressure re-applied a gradient that had already been subtracted (it got worse: after/before ≈ 1.0).
- **Check** (`Sum<f32>` × 4 per frame via `GpuCommands`, read with `CpuMirror` and matched by `frame`): with jets, Σ|div| after/before projection < 40%; without jets, Σ|div| < 1% of Σ(|∂u/∂x|+|∂v/∂y|); dye mass after the script in [0.7; 1.1]. Semi-Lagrangian advection does not conserve mass: −17% over 450 frames.
- `GpuType` field names that are WGSL reserved words (`active`) break the generated module. The error comes out well (file, line and column), but only at runtime: TODO for Phase 3, warn in the `derive`.

```
PASS: projection: with jets Σ|div| after/before = 33% (mean over 141 frames); without jets Σ|div| ≤ 0.15% of Σ(|∂u/∂x|+|∂v/∂y|) (428 frames); dye mass 0.833..1.000 × 45569
```

Release, `PRISM_NO_VSYNC=1`, 600 frames, M4 Pro, loaded machine (load 10–16): **157–165 fps** (6.1–6.4 ms mean, p50 4.3–4.9 ms) in the cleanest runs and 96–112 fps in the most loaded ones. GPU (`PRISM_GPU_TIMINGS=1`): **0.57 ms/frame** for the ≈ 50 dispatches (one pass per dispatch). In debug: ≈ 120 fps (vsync).

### E2_PAR — `particles`

- 1,048,576 particles (`Particle { pos, age, vel, life }`, 32 bytes). `Simulate` is global, with inferred stage `FrameStart`: particles spawn with a per-frame probability, it integrates gravity and kills them by age or by the cutoff plane. `Collide` is a **per-camera** job (`#[view]` + `#[view(depth)]` + `#[view(normal)]`, `GpuStage::AfterPrepass`; camera with `DepthPrepass`, `NormalPrepass` and `Msaa::Off`). Then, commands in `AfterPrepass`, in recorded order: `Compact::<KeyId>` of the live ones → `Split` (keys/values, tail with the max key) → `RadixSort` → `ArgsFromCount` → `Gather` (`Dispatch::indirect`, live ones only, `linear_index`) → `Stats` + 3 × `Sum<u32>`. Drawing: `GpuInstances::indirect_at(&draw, &count, 0)` with a custom billboard shader (`draw.wgsl`, soft disc) and `InstanceBlend::Alpha`.
- **Key:** view distance quantized to 24 bits, inverted (distant ones first: back to front). Dead ones get the max key.
- **Deviation: the sort sorts the whole buffer (N), not only the live ones.** The `prism_std` 1D algorithms use `arrayLength`. Compaction removes the dead ones from the **draw** (indirect count) and from `Gather`. `Split` puts the max key after `count[0]`.
- **Collision:** surface distance = `clip_from_view[3][2] / depth` (reversed Z, infinite perspective). If the particle is behind the surface within a thickness, it is moved back to it and bounces along the prepass normal (restitution 0.35, friction 0.85). The thickness is `0.3 + 4·|v|·dt`. A fixed thickness (0.6 m) let hundreds of particles through per frame on slow frames (larger dt, grazing ray), seen with a per-category diagnostic counter. **Particles below the floor where the depth knows nothing** (off screen, or behind an object by more than the thickness) die in `Collide`. Screen-space collision has no way to hold them.
- **Check:** 0 inversions in key order (`unsorted[k] = keys[k] > keys[k+1]`, over the whole buffer); `tunnel` (alive, below the floor, at a pixel where the depth shows the floor) ≤ 10 per frame, measured 0; live ones below the floor anywhere ≤ 0.1% (measured 0); plausible live count; graph without errors.

```
PASS: 579 frames: alive 545263..1047012 of 1048576; inversions in key order: 0; crossed the visible floor: max 0 per frame; alive below the floor: max 0
```

Release, `PRISM_NO_VSYNC=1`, 600 frames, 1M particles (≈ 1.04M alive), 1152×1914 px window (the window manager resizes it), loaded M4 Pro: **≈ 90–99 fps** (10.1–11.1 ms mean, p50 8.3–9.0 ms) in the cleanest runs and ≈ 60–70 fps in the most loaded ones. Compute-only GPU time (`PRISM_GPU_TIMINGS=1`): **3.2 ms/frame** (p50), half of that in the 1M key+value `RadixSort`. The rest of the frame is drawing 1M alpha-blended quads. Screenshot: `docs/img/phase-2/particles.jpg`.

### X6 — `bench_raw_vs_prism`

Details in [`docs/perf/overhead.md`](perf/overhead.md). Same WESL and same dispatches (boids 100k, 3 dispatches per frame), no window, release, medians of 3 runs. CPU p50: `empty` 0.275 ms, `raw` 0.346, `idle` (Prism with no jobs) 0.450, `prism` 0.538. **Prism costs +0.19 ms of CPU per frame (+55%) versus hand-written code: the < 5% target was not met.** That is 1.2% of a frame at 60 fps. The cost is almost entirely fixed, in the number of systems: the main world goes from 45 to 105 and `ExtractSchedule` from 35 to 59. The 4 jobs cost +0.017 ms more than the hand-written code, and the render world +0.024 ms. This wave's optimizations brought `prism` down from 0.610 to 0.538 ms. GPU: raw 0.38 ms versus prism 0.41 ms (the same work; the difference comes from 1 pass versus 3 measured passes). Next step: one system per phase with a type-erased kernel registry, instead of three systems per kernel.

### Documentation

New guide [`docs/guide/advanced-compute.md`](guide/advanced-compute.md); README (status, examples table), CHANGELOG 0.2.0, [`docs/perf/overhead.md`](perf/overhead.md) and screenshots `docs/img/phase-2/{fluid,particles}.jpg` (≤ 200 KB).

### Pending items

- Merge the per-kernel systems (fixed CPU cost, X6).
- Warn in `derive(GpuType)`/`derive(Kernel)` about WGSL reserved names.
- Conservative advection (MacCormack) in `fluid`, if mass matters.
- The examples' window follows the macOS window manager (portrait-aspect screenshots on this machine).
