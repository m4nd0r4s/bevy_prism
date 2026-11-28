# Phase 0 — Feasibility report (Bevy 0.20.1)

> **Date:** 2026-11-24 · **Hardware:** Apple M4 Pro (Metal) · **Bevy:** 0.20.1 (`default-features = false, features = ["3d"]`)
> **Verdict:** ✅ **GO for Phase 1.** Every technical risk in the proposal was tested with code that runs and verifies itself. None is a blocker. Two require Prism's own implementation (error mapping and recovery-tolerant readback), and none requires changes to Bevy.

Detailed reports for each spike: [`docs/spikes/`](spikes/). Decisions: [`docs/decisions.md`](decisions.md).

---

## 1. Spike summary

| Spike | Question | Verdict | Main evidence |
|---|---|---|---|
| **A** — generated WESL modules | Is a module generated in Rust importable? Are binding `var`s too? And hot reload? | ✅ | `Shader::from_wesl(src, "embedded://game/boids.wesl")` → `import game::boids::Boid;`. Importing `var`s works; replacing the module recompiles the 4 dependent pipelines within 3 frames. Byte-by-byte readback: 6/6 PASS. |
| **B** — executor as a render system | Where and how to dispatch compute, and is ordering guaranteed? | ✅ / ⚠️ | A→B order correct (4096/4096); atomic GPU trace `START→A→B→VIEW→VIEW→END` in 30/30 frames. PerView runs 1× per camera. ⚠️ GPU order is the schedule's **topological order**: with no edges, 8 of 16 seeds reorder; with a strong `.after()`, 16/16 are correct. |
| **C** — `surface()` → PBR template | Does a user `surface()` reproduce Bevy's PBR in every pass? | ✅ | Compared to `StandardMaterial`: forward 2/255, MSAA 1/255, deferred 0/255, OIT 1/255, masked 2/255 (no-shadow control: 191/255). Works both with a custom `Material` and with `ExtendedMaterial`. `vertex()`: 6/255 on 3 of 256k px (`sin` precision). |
| **D** — custom `light()` | Can the BRDF be swapped for custom lighting while keeping clusters and shadows? | ✅ | Option (a): the light loop is reimplemented using only **public** `bevy_pbr` functions, **with no upstream PR**. `light_std::standard()` reproduces PBR within 1/255; toon demo with shadows from both lights (`spikes/img/spike_d_toon.png`). |
| **E** — readback | Does `Readback` exist in 0.20? What is the latency? | ✅ | `bevy::render::gpu_readback::Readback`; 1M `u32` per frame with a latency of **exactly 2 frames** (340/340). Cost still to be measured in release. |
| **F** — recovery | What survives `RenderErrorHandler::Recover`? | ⚠️ | **Real** `Validation` and `DeviceLost` errors were recovered. Works under 5 rules (§3.4). Bevy's `Readback` does **not** survive a recover. |
| **G** — `GpuType` (bytemuck ↔ WGSL) | Can the layout be guaranteed at compile time? | ✅ | Validation via const-eval with the `GpuLayout` trait; errors with field, offsets and a suggestion; byte-by-byte GPU round-trip in 7 cases + 1 negative control (the struct without `GpuType` reads wrong values). |
| **H** — reflection + errors | Post-composition reflection; do errors point to the original `.wesl`? | ✅ / ⚠️ | Prism composes with `bevy::shader::ShaderResolver` (same result as Bevy) → full reflection. ⚠️ Type errors come from naga and point to the composed WGSL; Prism's own per-declaration mapping was implemented and gets both tested cases right. Stride 16 vs 12 detected. |

**Independent verification:** spikes A, B, C (forward, OIT, masked), D (check), E, G and H were re-run by the coordinator at the end, and all PASS. The `spikes/` workspace compiles with no warnings.

## 2. Decisions made

| # | Decision |
|---|---|
| D1 | Only the latest stable Bevy version (0.20.x); compat isolated in `prism_bevy_compat`. |
| D2 | Definition = `#[derive(Kernel)]` / `Handle<Kernel>`; execution = `Dispatch` component + `RunEvery` or `GpuCommands`. |
| D3 | Inspector in Feathers/bevy_ui + UI-less `prism_inspector_core`. |
| D4 | Bindings **always generated** (`prism_generated::<name>`, importable `var`), with a validated opt-out. |
| D5 | Name Prism; umbrella `bevy_prism` (free on crates.io); sub-crates published as `bevy_prism_*`. |
| D6 | `.mat.ron` now; BSN when Bevy ships the `.bsn` loader. |
| D7 | MIT OR Apache-2.0. |

## 3. What changes in the proposal

### 3.1 Language (§5)
- **`GpuType`:** a `derive` cannot add fields. The API takes two forms:
  - `#[derive(GpuType)]` with `#[repr(C)]`, which only validates;
  - the `#[gpu_type(module = "...", auto_pad)]` attribute, which rewrites the struct with `_padN` fields and generates a `const fn new(..)`.
- **Types:** `Mat3` cannot be supported (36 vs 48 B); use `Mat3A`. Likewise `[Vec3; N]` → `[Vec3A; N]`/`[Vec4; N]` and `bool` → `u32`.
- **Uniforms still use encase:** `AsBindGroup`'s `#[uniform]`, `storage_buffer::<T: ShaderType>` and `ReadbackComplete::to_shader_type` go through encase. For typed uniforms, `GpuType` needs to generate a `ShaderType` that copies bytes; for storage, `storage_buffer_sized(.., T::SIZE)` is enough.
- **Generated modules:** `Assets<Shader>::add(Shader::from_wesl(src, "embedded://<pkg>/<mod>.wesl"))`, no macro. Hot reload is automatic: an `insert` on the same id is enough.
- **Generated bindings (§5.3):** the ⚠️ goes away. Importing a `var` works, and `@group(constants::...)` also works inside the generated module.
- **Reflection (§5.2):** comes from **Prism's own composition** with Bevy's `ShaderResolver`, because Bevy does not expose the composed module. Dead-code stripping removes whatever is unused, so "declared in Rust but unused in the shader" should be a warning, not an error.
- **Errors (§5.5):** wesl 0.6 only has a per-declaration source map. Syntax errors already point to the original; type and name errors need Prism's own mapping (declaration + line). **New:** an import of a nonexistent module does not fail (the shader stays in `ShaderImportNotYetAvailable` forever), so Prism must report it as an error.
- **Editor:** write `wesl.toml` + a `constants` stub in `target/prism/wesl/` and document `[package.metadata.wgsl-analyzer]`. This has not been verified with the LSP yet; it became a bead.

### 3.2 Executor and graph (§7, §8, §17): mapping confirmed

| `GpuStage` | Schedule | Registration | Default scope |
|---|---|---|---|
| `FrameStart` | `RenderGraph` | `.before(camera_driver)` | Global |
| `BeforePrepass` | `Core3d`/`Core2d` | `.before(Core3dSystems::Prepass)` | PerView |
| `AfterPrepass` | `Core3d`/`Core2d` | `.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass)` | PerView |
| `AfterMainPass` | `Core3d`/`Core2d` | `.after(Core3dSystems::MainPass).before(Core3dSystems::EarlyPostProcess)` | PerView |
| `PostProcess` | `Core3d`/`Core2d` | `.in_set(Core3dSystems::PostProcess)` (`.before(tonemapping)` for HDR) | PerView |
| `FrameEnd` | `RenderGraph` | `.after(camera_driver).in_set(RenderGraphSystems::Render)` (before `Submit`) | Global |

- The order of commands on the GPU is the schedule's **topological order**, not temporal order. Prism **always generates strong edges**.
- Bevy currently keeps weak edges when the source system has a `RenderContext` (deferred buffers count as a conflict), but that is an implementation detail and Prism must not rely on it.
- Auxiliary views (shadows) do not go through `Core3d`.
- `bevy`'s `debug` feature recompiles everything, so the shuffle tests should use `bevy_ecs` with `debug` in a separate test crate.
- Override constants (`ComputePipelineDescriptor::constants`) work with WESL.

### 3.3 Materials (§9)
- **Templates:** forward, prepass, shadow, deferred and OIT confirmed, with the **same** `surface()`, both via a custom `Material` and via `ExtendedMaterial`.
- **Generated `specialize`:** must set `cull_mode` in **every** pass, because Bevy's prepass and shadow come with no culling by default. Without it, a masked material lets back faces show through the holes. It must also add the `NORMAL` attribute in prepass/shadow when there is a `vertex()`.
- **`compat` (~150 lines):** concentrates what changes with each Bevy version:
  - the SSAO block copied from `pbr_fragment.wesl:537-546`;
  - the prepass `globals` (binding 1 instead of 11), which needs its own declaration;
  - the import paths;
  - the flags (`StandardMaterialFlags`) passed in a hidden uniform field.
- **User imports:** Prism needs to explicitly load (`asset_server.load`) the user module that the template imports.
- **Custom lighting (§9.3):** ✅ **no upstream changes**.
  - The light loop (~90 lines) lives in the per-material generated template.
  - The contract gains `LightInput.shadow` and the `light_std::standard()` helper.
  - Still missing: verified spot lights, contact shadows, lightmaps, env maps, clearcoat and `ambient()`.
- **`vertex()` golden:** use a larger tolerance (≤ 8/255 per pixel).

### 3.4 Resources, readback and recovery (§6)
- **Readback (§6.3):** start **on top of Bevy's `Readback`** (`ReadbackOnce`/`Readback::buffer`), with `frame_age = 2` exposed. The recovery path needs Prism's own readback, because Bevy's pool keeps buffers from the old device and breaks at `gpu_readback.rs:409/411`.
- **Recovery (§6.4):** five rules.
  1. Every GPU handle is created in `RenderStartup` or per frame, never kept across frames unless it can be recreated.
  2. Specialized pipeline caches use `init_gpu_resource`.
  3. Poll the device every frame; without it, `DeviceLost` was only noticed about 140 frames later.
  4. Tolerate a residual 2nd error right after the recover.
  5. Prism's own recovery-tolerant readback.
- **`keep_cpu_copy`:** means `RenderAssetUsages::default()` (MAIN|RENDER). Without a copy it is `RENDER_WORLD`, and the data comes back empty after the recover.
- **Handler wrapper:** `RenderErrorHandler` is a non-capturing `fn`, so the wrapper stores the user's handler in a resource.

## 4. Risks: before and after

| Risk | Before | After |
|---|---|---|
| Custom lighting needs an upstream hook | High | **Low**: reimplementation with public functions + golden test |
| Importing `var` across WESL modules | Medium | **Resolved** |
| Source maps for errors | Medium | **Medium→Low**: Prism's own mapping works; still lacks robustness with reformatted code |
| `Readback` removed or changed | Low | **Resolved**, but ⚠️ does not survive a recover |
| Weak ordering reorders systems | Medium | **Confirmed and mitigated** with strong edges |
| `surface@1` depends on `bevy_pbr` internals | High | **Medium**: compat surface measured (~150 + ~90 WESL lines) |
| Disk/build time | — | **New**: the Bevy build takes ~3 min and `target` ~3 GB; `CARGO_INCREMENTAL=0` in the spikes |

## 5. Open items converted into beads
- Verify wgsl-analyzer with generated modules (`wesl.toml` + `[package.metadata.wgsl-analyzer]`).
- Measure the cost of reading back 1M `u32`/frame in release on an idle machine.
- `GpuType`: generate an encase `ShaderType` impl that copies bytes, for `#[uniform]`.
- Prism's own recovery-tolerant readback.
- Technical notes attached to the affected Phase 1–5 beads (GpuType, executor, readback, recovery, material derive, golden tests, custom lighting).

## 6. How to reproduce

```bash
cd spikes
export CARGO_INCREMENTAL=0
cargo run -p spike_a_wesl_modules
cargo run -p spike_b_executor
cargo run -p spike_c_surface -- forward   # msaa | deferred | oit | masked | vertex
cargo run -p spike_d_light -- check       # toon
cargo run -p spike_e_readback
cargo run -p spike_f_recovery             # see doc for the modes
cargo run -p spike_g_gputype
cargo run -p spike_h_reflection
```
