# Prism overhead vs hand-written compute (X6, Phase 2, wave 4)

**Measured on:** 2026-11-24, Apple M4 Pro (14 cores, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1, release. The machine **was not idle** (load average ≈ 10–15: other builds running). That is why the numbers are medians of 3 interleaved runs and only the differences between modes matter.

## Method

Example [`bench_raw_vs_prism.rs`](../../crates/bevy_prism/examples/bench_raw_vs_prism.rs). The workload is the boids step from the `boids` example: 100 thousand boids, clearing the 1024² image and the grid, binning into the grid and simulating. That is 3 dispatches per frame, plus the seed on the first one. The modes use the **same WESL** (`shaders/boids.wesl`) and the same dispatch sizes:

| Mode | What it is |
|---|---|
| `empty` | The windowless render plugins (the same as `PrismHeadlessPlugin`, without Prism), no compute. It is the frame floor. |
| `raw` | The hand-written reference, in the style of Bevy's `compute_shader_game_of_life.rs`: `RenderStartup` (layout + 4 pipelines with shader defs), `PrepareBindGroups` (cached bind group and a uniform rewritten every frame) and a system in the `RenderGraph` schedule before `camera_driver`, with the 3 dispatches in one compute pass. The shader is `boids.wesl` with the `import`s replaced by hand-written declarations. |
| `idle` | `PrismHeadlessPlugin` (shader + gpu + compute + `prism_std`) **with no jobs at all**. It is the plugins' fixed cost. |
| `prism` | `#[derive(Kernel)]` + 4 jobs, as in the `boids` example. |

- **CPU:** without a window and without pipelined rendering, the frame is CPU only (main world + extract + render world) and the GPU does not set the pace. We measure the frame time (`Time<Real>`) and the duration of the `Render` schedule (from `ExtractCommands` to `Cleanup`, which includes the `RenderGraph` with the dispatches). That is 3000 frames, minus the first 500, and each mode runs in its own process.
- **GPU:** with timestamp queries. In `raw`, at the start and end of the compute pass. In `prism`, through `PrismTimings` (sum of the nodes). With timings enabled, Prism records one pass per dispatch.

```sh
cargo run --release -p bevy_prism --example bench_raw_vs_prism          # the 4 modes, 3 runs + GPU
cargo run --release -p bevy_prism --example bench_raw_vs_prism -- prism # a single mode
PRISM_BENCH_SYSTEMS=1 cargo run --release -p bevy_prism --example bench_raw_vs_prism -- prism  # number of systems
```

## Results

### CPU (ms per frame; medians of 3 runs)

| Mode | Frame (mean) | Frame (p50) | `Render` (mean) | `Render` (p50) |
|---|---|---|---|---|
| empty | 0.278 | 0.275 | 0.142 | 0.138 |
| raw | 0.352 | 0.346 | 0.220 | 0.216 |
| idle (Prism without jobs) | 0.449 | 0.450 | 0.189 | 0.187 |
| prism | 0.535 | 0.538 | 0.243 | 0.240 |

| Comparison (p50) | raw | prism | Difference |
|---|---|---|---|
| Whole frame | 0.346 | 0.538 | **+0.192 ms (+55%)** |
| Compute only (frame − `empty`) | 0.071 | 0.263 | +0.192 ms |
| ... of which plugins' fixed cost (`idle` − `empty`) | — | 0.175 | |
| ... of which cost of the 4 jobs (`prism` − `idle`) | 0.071 | 0.088 | +0.017 ms (+24%) |
| Render world (`Render`) | 0.216 | 0.240 | +0.024 ms (+11%) |

### GPU (ms per frame)

| Mode | GPU | Samples |
|---|---|---|
| raw (1 pass, 3 dispatches) | 0.381 | 79 |
| prism (sum of the 3 nodes, 1 pass per node) | 0.413 | 2591 |

The GPU work is the same shader with the same dispatches. The difference (≈ 8%) is within what changes between one pass with the 3 dispatches and 3 passes timed one by one. It does not come from extra work by Prism.

## Honest reading

- **The "< 5% CPU overhead over hand-written code" target was not met in this case.** In a nearly empty frame, Prism costs **+0.19 ms** of CPU per frame (+55% over `raw`). Relative to a 60 fps frame budget (16.7 ms), that is **1.2%**. At 144 fps (6.9 ms), it is 2.8%.
- **The cost is almost entirely fixed, not per job.** `idle` (Prism with no jobs at all) already costs 0.175 ms more than `empty`. The 4 jobs cost 0.088 ms, against 0.071 ms for the hand-written code (+0.017 ms). In the render world, preparing and recording cost +0.024 ms (+11%).
- **Where the fixed cost comes from:** the number of systems. With `PRISM_BENCH_SYSTEMS=1`, the main world goes from 45 to 105 systems, mostly in `PostUpdate`, which goes from 23 to 70. `ExtractSchedule` goes from 35 to 59. Each registered kernel has its own `plan_jobs::<K>`, `extract_jobs::<K>` and `prepare_jobs::<K>`, and `prism_std` registers about 20 kernels. The profile (macOS `sample`) shows the time in Bevy's multithreaded executor (waking threads, queues, mutexes), not in Prism code.
- **Optimizations done in this wave** (`prism` frame p50 from 0.610 to 0.538 ms, −12%):
  1. `extract_jobs::<K>` does nothing for a kernel without jobs: it does not take the `JobFeedback` lock or insert the resource via `Commands`. The previous frame's resource is reused instead.
  2. `build_graph` reuses the `PrismGraph` when the input (nodes + `GraphSettings`) equals the previous frame's, without marking a change. Commands recorded every frame change the input (new seq), so they still rebuild the graph.
- **Recommended next step (done in wave 5, below):** merge the per-kernel systems into one system per phase (plan, extract and prepare) that walks a type-erased kernel registry.

## Wave 5 (prism-3xc.7): fixed cost per kernel

**Measured on:** 2026-11-25, same machine, load average ≈ 3–7. Before and after were measured **interleaved** (the previous `HEAD` binary and the current one, alternating per mode, 5 runs, medians), so that machine load affects both equally. The `nocompute` (shader + gpu only) and `nostd` (without `prism_std`) variants of `idle` and the process CPU column (`ps -o cputime`, after warm-up) came from a local, unversioned copy of the example. The final run of the versioned `bench_raw_vs_prism` gives the same numbers (prism 0.416 vs raw 0.332, +25.5%).

### Profile before the change

Layer by layer (`idle`, p50): shader + gpu = +0.016 ms over `empty`; `PrismComputePlugin` without kernels = +0.061 ms; the 19 `prism_std` kernels = **+0.110 ms**, all without jobs. Each kernel registered 4 systems per frame: `mark_changed::<K>` and `plan_jobs::<K>` in `PostUpdate`, `extract_jobs::<K>` in `ExtractSchedule` and `prepare_jobs::<K>` in `Render`. That was ≈ 77 systems that did nothing and cost ≈ 1.4 µs each in the multithreaded executor. The macOS `sample` in `prism` mode also showed repeated per-job work **every frame**, even with no changes: `Kernel::variant_key`, the hash of each variant's whole WGSL, `ShaderWatch::status` (which allocates the key) and a new `JobPlan` with clones of defs and constants. That came to ≈ 8 µs/frame with 4 jobs. In addition, `plan_erased_entities` created a `QueryState` per frame (≈ 3 µs/frame, even without `ComputeJob`).

### What changed

1. **Type-erased registry per phase** (`prism_compute/src/registry.rs`). `add_kernel::<K>()` no longer adds systems: the kernel's systems (`BoxedSystem`) go into a per-phase registry, with a `fn` gate. One system per phase walks the registry: `plan_kernels` in `PrismComputeSystems::Plan`, `run_phase::<ExtractPhase>` in `ExtractSchedule` and, inside `prepare_erased`, the preparation in `PrismRenderSystems::Prepare`. A kernel without jobs costs one atomic read (a counter of `K` entities maintained by `Add`/`Remove` observers) or a resource lookup. The `mark_changed` of `ComputeJob`/`ComputeSequence` uses the same registry. The public system sets did not change.
2. **Plan without repeated work.** `plan_jobs::<K>` skips the job if `K` and `Dispatch` did not change (Bevy change detection), if the stage is the same and if no variant of the kernel changed its result (`PlanMemo`). Variants only query `ShaderWatch` when it changed (new `ShaderWatch::generation`, `#[doc(hidden)]`) or while they are pending. The validation frame counter became global (`PlanFrame`), because sequences and commands validate against it even without typed jobs.
3. **`plan_erased_entities`** uses a cached `QueryState` and exits early without type-erased jobs.
4. **On-demand registration of the `prism_std` kernels was not done.** With the registry, a kernel without jobs costs ≈ 0 (`idle` with and without `prism_std` came out the same, see below), and registering on the first `gpu.run` would delay shader loading until first use.

### Results (ms per frame, p50, medians of 5 interleaved runs)

| Mode | Before | After |
|---|---|---|
| empty | 0.271 | 0.276 |
| raw | 0.339 | 0.332 |
| idle without compute (`nocompute`) | 0.287 | 0.288 |
| idle without `prism_std` (`nostd`) | 0.348 | 0.359 |
| idle (Prism without jobs) | 0.458 | 0.354 |
| prism | 0.546 | 0.423 |
| **prism − raw** | **+0.207 (+61%)** | **+0.091 (+27%)** |
| fixed cost (`idle` − `empty`) | 0.187 | 0.078 |
| cost of the 4 jobs (`prism` − `idle`) | 0.088 | 0.069 (raw: 0.056–0.061) |
| prism `Render` p50 | 0.244 | 0.205 (raw: 0.200) |
| Process CPU, prism (ms/frame, all threads) | 1.176 | 0.808 (raw: 0.592) |

Systems (`PRISM_BENCH_SYSTEMS=1`, `prism` mode): main world from 108 to 67 (`PostUpdate` from 72 to 31), `ExtractSchedule` from 60 to 41, and the 20 `prepare_jobs::<K>` left `Render`. Registering one more kernel adds no systems.

### Honest reading: the < 5% target is still not met

- **+0.09 ms** (+27%) remains against `raw`. In a 16.7 ms frame, that is 0.5% (it was 1.2%).
- **`prism_std` now costs ≈ 0.** `idle` with and without `prism_std` gives 0.354 vs 0.359 ms. For the jobs, Prism costs only ≈ 0.01 ms more than the hand-written code, and the render world is on par with `raw`.
- **What remains is the fixed cost of `PrismComputePlugin` itself**, ≈ 0.07 ms (`nostd` − `nocompute`), plus ≈ 0.01 ms from shader + gpu. That is ≈ 15 systems in the main world, 5 in `ExtractSchedule`, 4 in `RenderGraph` and ≈ 8 in `Render`: returning `JobStatus`, timings, recovery, capability fallback, `RunEvery`/triggers, graph, readback and per-stage executors. The `sample` of `idle` without `prism_std` shows the bodies of these functions at ≈ 0 samples (they all exit early without jobs). The time is in Bevy's multithreaded executor (scheduling, waking threads, synchronizing), ≈ 2 µs per system. `raw` pays none of this because it does not have these functions.
- **To get to < 5%** we would need to remove ≈ 0.075 ms, i.e. almost the whole base plugin. That would require merging systems **across** public sets (`PrismComputeSystems::{Plan, PlanDynamic, Runs, Graph}`, `ApplyFeedback`, `PrismRenderSystems`), which other plugins and users hook into (`prism_instances` runs before `Graph`). It would also require running only when there are jobs, which changes the Phase 2 API/contract. Not done in this wave. A compatible alternative, to be evaluated, is a cheap run condition ("is any Prism job alive?") on the base systems, which would bring `idle` close to `nocompute`, but does not change the case with jobs.

## v0.3.1 (prism-3xc.9): base systems only when there is work

**Measured on:** 2026-11-25, same machine, load average ≈ 5–6. The before binary (without the change) and the after binary ran **interleaved** (5 runs, alternating the order each run; medians), with `BEVY_ASSET_ROOT` pointing at `crates/bevy_prism` (without it, running the binary outside `cargo run`, the `prism` shader does not load and the mode dispatches nothing). The example gained the `nocompute` mode (the `empty` plugins + `PrismShaderPlugin` + `PrismGpuPlugin`), so `idle − nocompute` is the cost of `PrismComputePlugin` + `prism_std` without jobs.

### What changed

`prism_compute::activity`: the base sets (`ApplyFeedback`, `Plan`, `PlanDynamic`, `Runs`, `Graph`) and the plugin's loose systems (recovery, `reset_fixed_runs`, `count_fixed_run`) have the `compute_active` run condition; in the render world, extraction, the `PrismRenderSystems::*` sets, the executors (`RenderGraph`, `Core3d`, `Core2d`) and `map_timing` have `render_compute_active`. There is work when there is a live job entity (any typed kernel, `ComputeJob`, `ComputeSequence`, counted by the observers that already existed in the registry), a `GpuCommands` command to plan or an enabled Prism render system. The systems keep running for 8 frames after the last work (`GRACE_FRAMES`: graph rebuilt empty, render world cleanup, `JobStatus` return). `prism_std`'s `track_subgroups` now only runs when `GpuCapabilities` changes. The public sets did not change.

### Results (ms per frame, p50, medians of 5 interleaved runs)

| Mode | Before | After |
|---|---|---|
| empty | 0.247 | 0.245 |
| raw | 0.324 | 0.325 |
| nocompute | 0.260 | 0.259 |
| idle (Prism without jobs) | 0.319 | **0.271** |
| prism | 0.398 | 0.402 |
| **idle − nocompute** (compute without jobs) | **+0.059** | **+0.011** |
| idle − empty (all Prism plugins without jobs) | +0.072 | +0.025 |
| prism − raw | +0.074 (+22.9 %) | +0.077 (+23.8 %) |
| idle `Render` p50 | 0.146 | 0.132 (nocompute: 0.131) |

A second measurement of the new binary only (9 interleaved `nocompute`/`idle`/`empty` runs) gave `idle − nocompute` = **+0.015 ms** (0.2747 vs 0.2596). `prism` GPU (timings): 0.376 ms per frame.

### Honest reading

- **The bead's criterion (idle ≤ 0.01 ms) landed at the limit, not below it:** +0.011 to +0.015 ms, against +0.059 before (−75 to −80 %). The idle `Render` is already at the `nocompute` level; what remains is in the main world.
- **Where the rest comes from:** the systems remain in the schedule (66 in the main world, as before; the run condition only keeps them from running), and Bevy's multithreaded executor still does the bookkeeping for each skipped system and evaluates the conditions. Registering the `KernelAsset` asset (Bevy's asset systems) accounts for ≈ 0.002 ms (measured by disabling it). Removing the rest would require taking the systems out of the schedule when there are no jobs (for example, a dedicated schedule run by a single system), which changes the public sets other plugins hook into. Recorded as a pending item.
- **With jobs, nothing changes:** `prism − raw` stays at ≈ +0.075 ms (+23 %), within the noise between the two measurements. The < 5 % target against hand-written code is still not met, as in wave 5.
