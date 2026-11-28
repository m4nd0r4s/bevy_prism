# Spike F — `RenderErrorHandler::Recover` with custom resources

> Bevy 0.20.1 (wgpu 30 / wgpu-core 30.0.2), macOS / M4 Pro / Metal.

## Questions

1. Where do `RenderErrorHandler`, `RenderErrorPolicy`, and `ErrorType` live in 0.20, and how does the flow work?
2. What does Bevy recreate on a `Recover`: the render world? `RenderDevice`? `PipelineCache`? `RenderAssets` (`GpuShaderBuffer`, `GpuImage`) re-uploaded from the main world's assets?
3. Which custom render-world resources (pipeline ids, bind groups, buffers created directly with `RenderDevice`) does Prism need to recreate?

## What was done

`spikes/spike_f_recovery/src/main.rs` (+ `fill.wesl`): a windowed app with a kernel `out[i] = frame + i` in `RenderGraph`, plus:

- A custom `RenderErrorHandler(handler)`: on the 1st error it returns `RenderErrorPolicy::Recover(RenderCreation::Automatic(Box::new(WgpuSettings::default())))`; on a 2nd error it returns `StopRendering` and exits.
- A **real** error triggered at frame 60, in two ways:
  - `validation`: `dispatch_workgroups(1_000_000, 1, 1)` (> 65535) → `ErrorType::Validation`;
  - `destroy`: `render_device.wgpu_device().destroy()` → a real `ErrorType::DeviceLost`.
- Observed resources: `gpu_only` (`ShaderBuffer` `RENDER_WORLD`, `Uninitialized`, written by the kernel), `rw_init` (`ShaderBuffer::new(vec![7; 1024], RENDER_WORLD)`), `both_init` (same data, `MAIN_WORLD | RENDER_WORLD`); pipeline + uniform (`RenderDevice::create_buffer`) created in `RenderStartup`; bind group recreated every frame (`good`) or created once with `.run_if(not(resource_exists::<..>))` (`stale`, the pattern from the `gpu_readback.rs` example).
- Content verification with a **manual** readback (`MAP_READ` staging + `map_async` + `poll(wait)`) at frames 50 and 200, and optionally with Bevy's `Readback`.
- `SPIKE_F_POLL=1`: a system calls `device.poll(PollType::Poll)` every frame (set `RenderGraphSystems::Finish`).

Commands (from `spikes/`; `SPIKE_F_VERBOSE=1` prints the full error description):

```sh
CARGO_INCREMENTAL=0 cargo build -p spike_f_recovery
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery validation good noreadback   # recovers
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery destroy    good noreadback   # recovers (real DeviceLost)
              ../target/debug/spike_f_recovery destroy    good noreadback   # DeviceLost only detected ~140 frames later
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery validation stale noreadback  # stale bind group → error/aliasing
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery validation good              # Bevy's Readback → 2nd error
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery destroy    good              # Bevy's Readback → panic
```

## Results

### Q1 — Types and flow: ✅ (read in the code and exercised)

`bevy_render-0.20.1/src/error_handler.rs` (`bevy::render::error_handler`):

- `pub enum RenderErrorPolicy { Ignore, StopRendering, Recover(RenderCreation) }` (`:20-35`).
- `#[derive(Resource)] pub struct RenderErrorHandler(pub for<'a> fn(&'a RenderError, &'a mut World /*main*/, &'a mut World /*render*/) -> RenderErrorPolicy)` (`:46-49`) — it's a **`fn` pointer**, with no captures: Prism's state has to come from the worlds/resources or from statics. It lives in the **main world** (`lib.rs:428-429`). Default: logs and exits the app (`:69-84`).
- `pub struct RenderError { ty: ErrorType, description: String, source: Option<WgpuErrorSource> }` (`:94-98`); `pub use wgpu_types::error::ErrorType` (`:9`) with `DeviceLost`, `OutOfMemory`, `Validation`, `Internal` (mapping at `:150-180`).
- Detection: `DeviceErrorHandler::new` registers `set_device_lost_callback` and `on_uncaptured_error` on the device (`:124-147`); it keeps **only the first** uncaptured error (`get_or_insert`) and gives DeviceLost precedence.
- State machine `RenderState { Initializing, Ready, Errored, Reinitializing }` (`:101-111`) advanced by `update_state` (`:189-236`), which runs **inside extract** (registered as an extraction function at `lib.rs:393-401`). `Recover` → `insert_future_resources` (creates a new instance/adapter/device/queue, `lib.rs:542-567`) → `Reinitializing` → when ready, `RenderResources::unpack_into` (`settings.rs:184-218`) → `Initializing` → **`RenderStartup` runs again** (`error_handler.rs:198-201`) → `Ready`.
- While it isn't `Ready`, the `Render` schedule doesn't run (`RenderRecovery` with `run_if(renderer_is_ready)`, `lib.rs:461-465`, `:510-512`).

### Q2 — What Bevy recreates: ✅ (evidence)

Output of `SPIKE_F_POLL=1 spike_f_recovery destroy good noreadback`:

```
[F] RenderStartup #1 (render frame None)
[F] own_readback frame 50: gpu_only   = [50, 51] (had_data=false)
[F] own_readback frame 50: rw_init    = [7, 7] (had_data=true)
[F] own_readback frame 50: both_init  = [7, 7] (had_data=true)
[F] frame 60: wgpu::Device::destroy()
ERROR bevy_render::error_handler: Caught DeviceLost error: Destroyed
[F] handler #1 at (main) frame 61: DeviceLost —
INFO bevy_render::renderer: AdapterInfo { name: "Apple M4 Pro", .. backend: Metal .. }
[F] MAIN world RenderDevice replaced at frame 62
[F] RenderStartup #2 (render frame Some(60))
[F] own_readback frame 200: gpu_only   = [200, 201] (had_data=false)
[F] own_readback frame 200: rw_init    = [0, 0] (had_data=false)
[F] own_readback frame 200: both_init  = [7, 7] (had_data=true)
[F] RenderStartup ran 2 times
[F] RenderErrorHandler called 1 times
[F] last frame with a kernel dispatch: 239
PASS (recovered and the kernel produced output again)
```

(`validation good noreadback` gives the same result, with `handler #1 .. Validation` and recovery in 2 frames.)

| Resource | Recreated? | Evidence / ref |
|---|---|---|
| Render world | ❌ **no** — it's the same `World`; only the resources below are swapped | `unpack_into`, `settings.rs:184-218` |
| `RenderDevice`, `RenderQueue`, `RenderAdapter`, `RenderAdapterInfo`, `RenderInstance` | ✅ new (render **and** main world) | `settings.rs:195-217`; "MAIN world RenderDevice replaced at frame 62" |
| `PipelineCache` | ✅ **new and empty** (all old `CachedComputePipelineId`s become invalid); reloads all `Assets<Shader>` (`needs_shader_reload: true`) | `settings.rs:209-212`, `pipeline_cache.rs:286`, `:952-963` |
| `DeviceErrorHandler` | ✅ new, registered on the new device | `settings.rs:213` |
| Everything that runs in `RenderStartup` (including `init_gpu_resource::<R>()`: `ViewUniforms`, `GlobalsBuffer`, `FallbackImage`, `TextureCache`, `MeshAllocator`, ...) | ✅ re-run | `lib.rs:249-271`; "RenderStartup #2" |
| `RenderAssets<A>` (`GpuShaderBuffer`, `GpuImage`, `RenderMesh`, ...) | ✅ emptied in `RenderStartup` and **re-extracted** from the main world | `collect_render_assets_to_reextract`, `render_asset.rs:143`, `:279-288`, `:293-345` |
| ↳ asset with `MAIN_WORLD \| RENDER_WORLD` and data | ✅ re-uploaded with the data | `both_init = [7, 7]` afterwards |
| ↳ asset **`RENDER_WORLD` only** with initial data | ⚠️ recreated **empty** (the data was taken from the main world on the 1st extraction by `take_gpu_data`; re-extraction yields `Uninitialized`) | `rw_init = [0, 0] (had_data=false)`; `storage.rs:313-330`, `gpu_image.rs:39-55` |
| ↳ GPU-only buffer written by compute | ⚠️ recreated empty; gets data again because the kernel runs again | `gpu_only = [200, 201]` |
| Surface/window | ✅ kept presenting (no error) | — |

### Q3 — What Prism needs to recreate: ⚠️ viable with strict rules

**Rule 1 — anything that holds a GPU handle must be born in `RenderStartup` (or be recreated every frame).** Custom resources created in `RenderStartup` (pipelines queued in the new `PipelineCache`, buffers via `RenderDevice::create_buffer`, layouts) were recreated automatically (`RenderStartup #2`). But a bind group created once outside `RenderStartup` (`run_if(not(resource_exists))`) is **not** recreated. Result (`validation stale noreadback`):

```
[F] RenderStartup #2 (render frame Some(60))
[F] handler #2 at (main) frame 64: Validation — ... The BindGroupLayout with 'StandardMaterial' label of current set
    BindGroup with 'StandardMaterial' label at index 0 is not compatible with the corresponding BindGroupLayout with
    'spike_f' label of ComputePipeline ...
```

The stale bind group **points at an object on the new device** (Bevy's `StandardMaterial` bind group!). wgpu-core stores resources in storage indexed by `(index, epoch)` (`wgpu-core-30.0.2/src/storage.rs:138-146`); a handle from the old hub used against the new hub can **alias** another resource, produce a validation error, or **panic** (`Cannot get non-existent resource`, observed in one of the runs at `storage.rs:143`). In other words: a stale handle after Recover isn't a clean error, it's undefined behavior from the app's point of view. Prism can't let any `Buffer`/`BindGroup`/`Texture`/`ComputePipeline` survive a Recover.

**Rule 2 — specialized pipeline caches.** `SpecializedComputePipelines<S>`/`SpecializedRenderPipelines<S>` store `Key → CachedPipelineId` (`pipeline_specializer.rs:105-108`). Bevy registers most of them with `init_gpu_resource` (e.g. `tonemapping/mod.rs:99`, `fxaa/mod.rs:97`), but not all (`wireframe.rs:97` uses `init_resource`). Prism should use `init_gpu_resource` for **all** of its caches (the ids point into the old `PipelineCache`).

**Rule 3 — detect DeviceLost in time.** Without `poll`, the device-lost callback was only delivered ~140 frames later (at the spike's first `poll(wait)`, frame 200); in that interval Bevy kept "rendering" on a destroyed device, with no errors:

```
(without SPIKE_F_POLL) [F] frame 60: wgpu::Device::destroy()
                   ... Caught DeviceLost error: Destroyed
                   [F] handler #1 at (main) frame 201: DeviceLost
                   [F] handler #2 at (main) frame 202: Validation — Validation Error
(with SPIKE_F_POLL)    [F] handler #1 at (main) frame 61: DeviceLost
```

With a non-blocking per-frame `device.poll(PollType::Poll)`, detection was immediate. (For a DeviceLost caused by the driver/OS rather than by `destroy()`, the delivery time may differ — not tested.)

**Rule 4 — the handler must tolerate a 2nd error right after the Recover.** Errors accumulated in the **old** `DeviceErrorHandler` are delivered in a later frame (`poll` first returns the DeviceLost and then the stored validation error), overwriting `Reinitializing` with `Errored` (`error_handler.rs:190-192`). Observed above (`handler #2 .. Validation` at frame 202). Prism's wrapper should, for example, answer `Recover` again (or ignore) for a short window after a `Recover`, instead of stopping.

**Rule 5 — Bevy's `Readback` doesn't survive a Recover.**

- `GpuReadbackBufferPool` and `GpuReadbacks` are plain `init_resource`s (`gpu_readback.rs:63-64`), not `init_gpu_resource`: the pool keeps staging buffers from the old device. After a validation Recover (`validation good`): `handler #2 .. Copy at offset 0 for 4096 bytes would end up overrunning the bounds of the Destination buffer of size 16` — the old 4096-byte staging buffer aliases a 16-byte buffer on the new device.
- On DeviceLost (`destroy good`), the `map_async` callback **panics** on a `ComputeTaskPool` thread: `gpu_readback.rs:411` (`get_mapped_range().unwrap()` → "Buffer with 'Readback Buffer' label has been destroyed") and `gpu_readback.rs:409` (`res.expect("Failed to map buffer")`).
- Consequence: until this is fixed in Bevy, Prism needs its **own** recovery-tolerant readback (or to remove every `Readback` before the Recover and clear the pool, which isn't possible from outside because the types are private).

## Implications for the proposal

§6.4 (Capabilities and recovery) — the design holds, with adjustments:

- "Prism installs a wrapper over the user's `RenderErrorHandler`": viable, but the handler is a `fn` with no captures; the wrapper stores the user's handler in a main-world resource (e.g. `PrismUserErrorHandler(fn ..)`) and Prism's `fn` reads that resource.
- "invalidates the caches (layouts, pipelines, bind groups)": it's enough to **register all of Prism's GPU resources with `init_gpu_resource`/systems in `RenderStartup`** — Bevy itself re-runs `RenderStartup` after reinitializing. Bind groups should be cached by (buffer id, device generation) and never persist beyond that. A `DeviceGeneration` counter incremented in a `RenderStartup` system is the cheap way to invalidate caches.
- "re-uploads buffers that have a CPU copy": Bevy already does this **if** the `ShaderBuffer`/`Image` has `RenderAssetUsages::MAIN_WORLD`. So `GpuBuffer` with `keep_cpu_copy` = `RenderAssetUsages::default()` (MAIN|RENDER); without `keep_cpu_copy` = `RENDER_WORLD`, which **comes back empty** → fire `GpuStateLost` and re-run the `rerun_on_recovery`/`RunOnce` jobs (confirmed: only the per-frame kernel restored `gpu_only`).
- Add: Prism should call `poll(PollType::Poll)` every frame (or some other mechanism) so DeviceLost is noticed quickly; and tolerate the 2nd error (Rule 4).
- §6.3/§17: a recovery-tolerant Prism readback (Rule 5); don't depend on Bevy's `Readback` in apps that use `Recover`.
- §14 (`prism_test`): the spike shows recovery can be tested deterministically: `wgpu_device().destroy()` (real DeviceLost) or an invalid dispatch (Validation), with a test `RenderErrorHandler`.

## API notes for the real implementation

- Imports: `bevy::render::error_handler::{RenderError, RenderErrorHandler, RenderErrorPolicy, ErrorType}`, `bevy::render::settings::{RenderCreation, WgpuSettings}`, `bevy::render::{RenderStartup, GpuResourceAppExt}` (`render_app.init_gpu_resource::<R>()`).
- `RenderCreation::Automatic(Box<WgpuSettings>)` uses the primary window (`PrimaryWindow` + `RawHandleWrapperHolder`) to pick the adapter; `RenderCreation::manual(..)` accepts ready-made resources.
- `RenderDevice::wgpu_device()` gives the `wgpu::Device`; `RenderDevice::poll(PollType)` exists (`render_device.rs:130`).
- `RenderStartup` runs with `SingleThreadedExecutor` (`lib.rs:456-460`, `set_executor(SingleThreadedExecutor)`); `FrameCount` already exists in the render world on the 2nd run (`Some(60)`), so `RenderStartup` systems can tell "first initialization" apart from "recovery".
- In the render world, `Res<RenderDevice>::is_changed()` also works for detecting the swap (the resource is reinserted).
