# Spike E — GPU readback in Bevy 0.20

> Bevy 0.20.1 (wgpu 30), macOS / M4 Pro / Metal, 320×200 window with `PresentMode::AutoNoVsync`, `PipelinedRenderingPlugin` active (`DefaultPlugins` default).

## Questions

1. Does `bevy::render::gpu_readback::Readback` exist in 0.20? What is the API (`Readback::buffer` / `::texture`, `ReadbackComplete` observer)?
2. What is the latency (in frames and in ms) of reading back a `ShaderBuffer` of 1M `u32`s written by a kernel every frame? What is the approximate cost?
3. What does the new `ShaderBuffer` API (bytemuck, `ShaderBufferData::Uninitialized`, `cast_slice`) look like in practice?

## What was done

- `spikes/spike_e_readback/src/main.rs` + `src/fill.wesl`: kernel `data[i] = frame + i` over a `ShaderBuffer` of 1,048,576 `u32`s (4 MiB), where `frame` is the main world's `FrameCount` extracted into the render world (a uniform written with `RenderQueue::write_buffer` in `RenderSystems::Prepare`). The kernel runs in `RenderGraph`, `.before(camera_driver)`.
- Main world: `commands.spawn(Readback::buffer(handle)).observe(on_readback)`. The observer reads `data[0]` (= the frame in which the GPU wrote), compares it with the current `FrameCount` and with the `Instant` at the start of that frame, and checks all 1M elements.
- Modes: `every` (readback every frame), `off` (no readback, baseline), `once` (`ReadbackOnce` at frame 120).

Commands (from `spikes/`):

```sh
CARGO_INCREMENTAL=0 cargo run -p spike_e_readback -- every
CARGO_INCREMENTAL=0 cargo run -p spike_e_readback -- off
CARGO_INCREMENTAL=0 cargo run -p spike_e_readback -- once
```

## Results

### Q1 — `Readback` API: ✅ exists and works (resolves the "⚠️ verify" in §1 and §6.3)

Source: `bevy_render-0.20.1/src/gpu_readback.rs`. `GpuReadbackPlugin` already ships in `RenderPlugin` (`bevy_render-0.20.1/src/lib.rs:416`); there's no need to add it.

| Item | 0.20 API | Ref |
|---|---|---|
| Component | `enum Readback { Texture(Handle<Image>), Buffer { buffer: Handle<ShaderBuffer>, start_offset_and_size: Option<(u64,u64)> } }` | `gpu_readback.rs:83-92` |
| Constructors | `Readback::texture(h)`, `Readback::buffer(h)`, `Readback::buffer_range(h, offset_bytes, size_bytes)` | `:94-116` |
| One-shot | `ReadbackOnce::{buffer, texture, buffer_range}(..)` → `(Readback, ReadbackOnce)` bundle; removed in `First` after the 1st result | `:118-149` |
| Event | `#[derive(EntityEvent)] ReadbackComplete { entity, data: Vec<u8> }` (Deref to `Vec<u8>`), `to_shader_type::<T: ShaderType>()` via `encase` | `:151-171` |
| Usage | `commands.spawn(Readback::buffer(h)).observe(\|ev: On<ReadbackComplete>, ..\| { .. })` (observer with system parameters) | example `examples/shader/gpu_readback.rs` |
| Requirement | the buffer needs `BufferUsages::COPY_SRC` (already in `ShaderBuffer`'s default usage: `STORAGE \| COPY_SRC \| COPY_DST`, `storage.rs:96-104`); a texture needs `TextureUsages::COPY_SRC` | |

Internal pipeline (to know where Prism fits in):

1. `prepare_buffers` in `RenderSystems::PrepareResources` (`gpu_readback.rs:70`, `:294-365`): takes a `MAP_READ | COPY_DST` staging buffer from a size-keyed pool (`GpuReadbackBufferPool`, `:182-247`).
2. `submit_readback_commands` is called by `render_system` **after** the whole `RenderGraph`, in its own encoder, together with screenshots (`renderer/mod.rs:96-107`, `gpu_readback.rs:367-394`) → captures the end-of-frame state (after compute, cameras, and FrameEnd).
3. `map_buffers` in `RenderSystems::Cleanup` (`:72`, `:401-421`): `map_async` with a callback that copies into a `Vec<u8>` and sends it through an `async_channel`.
4. `sync_readbacks` in `ExtractSchedule` (`:66`, `:275-292`): `try_recv` and `main_world.trigger(ReadbackComplete { .. })`.
5. Bevy does **not** call `device.poll` explicitly; the `map_async` callback is delivered by wgpu's implicit `poll` in subsequent submits.

### Q2 — Latency and cost: ✅ 2 frames, stable

Output (`every`):

```
[api] ShaderBuffer::from(Vec<u32>).cast_slice::<u32>() = [1, 2, 3, 4], buffer_size=16
=== spike_e_readback mode=every (N = 1048576 u32 = 4 MiB) ===
[time] mean frame time 11.149 ms, median 7.616 ms (340 frames)
[received] 398 readbacks in 400 frames (first at frame Some(4)); 0 with inconsistent content
[latency] frames (FrameCount on receipt − frame written): histogram [(2, 340)]
[latency] ms since the start of the frame that produced the data: mean 18.23, median 16.79, p95 23.07
[CPU cost] cast_slice + verification of 1M u32 in the observer: mean 4893.3 µs
PASS
```

`once`:

```
[once] ReadbackOnce triggered at frame 120
[once] received at frame 123 with data[0]=121 (frame written by the GPU)
[once] received: 1 (expected 1); latency [2]
```

- **Latency = 2 main-world frames, in 100% of the 340 measured frames** (plus 1 frame between the `spawn` and the first frame rendered with the component in the `once` case: requested at 120 → data from 121 → received at 123). One frame comes from pipelined rendering (the render world renders frame N while the main world runs N+1) and the other from `map_async` (mapped in frame N's `Cleanup`, delivered in the following frame's extract).
- In time: ~17–22 ms (median) from the start of the frame that produced the data to the observer, with 4–16 ms frames.
- **Every frame delivers a result** (398/400; the 2 missing ones are startup); no result with inconsistent content (the staging buffer isn't overwritten before it's read: the pool only reuses returned buffers).
- **Cost:** the frame-time difference with/without a 4 MiB/frame readback was **within the noise** on this machine (repeated runs: `off` 6.2–14.8 ms vs `every` 11.1–15.5 ms mean; other builds were running in parallel, which makes the measurement unreliable). The fixed CPU cost per readback is a 4 MiB copy into a `Vec<u8>` in the map callback (pool thread) + a fresh allocation every frame (the `Vec` isn't reused). Verifying 1M elements in the observer (~4.9 ms) is the spike's cost at `opt-level=0`, not the readback's.
- ⚠️ Cost conclusion: acceptable for small/medium data every frame; for 4 MiB/frame it's worth measuring in release and on an idle machine before promising "cheap continuous readback". The new `Vec<u8>` every frame is the thing to optimize in a `CpuMirror<T>` (Prism can keep its own staging ring and reuse memory).

### Q3 — `ShaderBuffer` in 0.20: ✅

Used in the spike (source `bevy_render-0.20.1/src/storage.rs`):

- GPU-only: `ShaderBuffer::with_size(bytes, RenderAssetUsages::RENDER_WORLD)` → `ShaderBufferData::Uninitialized(bytes)` (`storage.rs:129-135`).
- With data: `ShaderBuffer::from(Vec<T: bytemuck::NoUninit>)` / `ShaderBuffer::new(vec, usage)` → `ShaderBufferData::Initialized { data: AlignedVec, buffer_size }` (`:118-126`, `:268-273`).
- Zero-copy read on the CPU: `cast_slice::<T: AnyBitPattern>() -> Option<&[T]>` and `cast_slice_mut` (`:190-215`) — `[1, 2, 3, 4]` in the spike. Only works while the data is still in the main world (with `RENDER_WORLD` only, `take_gpu_data` replaces `data` with `Uninitialized(len)` during extraction, `:313-330`).
- `resize` (CPU+GPU) and `resize_buffer` (GPU only) at `:221-258`; `copy_on_resize` preserves the contents on the GPU (`:395-409`).
- Render side: `RenderAssets<GpuShaderBuffer>::get(&handle)` → `GpuShaderBuffer { buffer, label, buffer_usage, had_data }` (`:293-302`).
- In the readback response: `bytemuck::cast_slice::<u8, u32>(&ev.data)` works directly (the `Vec<u8>` came from an aligned mapping); `ev.to_shader_type::<Vec<u32>>()` also works (via `encase`, with a copy).

## Implications for the proposal

- §1 (table, Readback row) and §6.3: remove the ⚠️. `Readback` exists and Prism should **build on top of it** for the simple case: `commands.readback(&buf).once()` → `ReadbackOnce::buffer`; `.every_frame()` → `Readback::buffer`; `GpuRead<T>` = `ReadbackComplete` + `bytemuck::cast_slice`.
- **Exposed latency:** document `frame_age = 2` (pipelined) for `CpuMirror<T>::frame_age()`; with `PipelinedRenderingPlugin` disabled, 1 is expected (not measured).
- §17: the diagram says "FrameEnd executor → readback copies (staging ring)". With Bevy's `Readback`, the copy happens **after** the whole `RenderGraph` (in `render_system`), not at FrameEnd; Prism's FrameEnd only needs to exist if Prism runs its own ring (e.g. to reuse memory, read a dynamic *range*, or read mid-frame).
- Limitations that justify a Prism-specific path in the future: a new `Vec<u8>` per result; no memory reuse; `Readback::Buffer` only accepts `Handle<ShaderBuffer>` (not a `wgpu::Buffer` created directly by Prism); the internal pool doesn't survive a device recovery and the callback **panics** on device lost (see spike F) → Prism needs a "recovery-tolerant readback" mode.

## API notes for the real implementation

- Imports: `bevy::render::gpu_readback::{Readback, ReadbackComplete, ReadbackOnce}`, `bevy::render::storage::{ShaderBuffer, ShaderBufferData, GpuShaderBuffer}`, `bevy::diagnostic::FrameCount` (`FrameCount` is extracted into the render world by `bevy_render::globals`, `globals.rs:32`).
- Observer with parameters: `.observe(|ev: On<ReadbackComplete>, frame: Res<FrameCount>, mut s: ResMut<S>| ..)`.
- To read only a part: `Readback::buffer_range(h, offset_bytes, size_bytes)` (panics if it goes past the end of the buffer, `gpu_readback.rs:338-347`).
- The pool discards unused staging buffers after `max_unused_frames` (10 by default; `GpuReadbackPlugin { max_unused_frames }` is private, so the default is fixed by `RenderPlugin`).
