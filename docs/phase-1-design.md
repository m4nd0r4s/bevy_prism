# Phase 1 — Implementation design (Compute MVP)

> Contract between the Phase 1 crates. The implementation must follow these public APIs. Changes are allowed as long as they are recorded here.
> Base: Bevy **0.20.1**. References: `docs/proposal.md` §5–§7 and §17, `docs/phase-0.md` (spike results) and the code in `spikes/`.

## 0. General rules

- **Phase 1 crates:** `prism_bevy_compat`, `prism_macros` (new, proc-macro), `prism_shader`, `prism_gpu`, `prism_compute`, `bevy_prism` (umbrella + examples).
- **Access to Bevy:** only `prism_bevy_compat` imports internal or unstable modules (low-level `bevy::render::*`, `bevy::core_pipeline::schedule`, `bevy::shader::ShaderResolver`, `gpu_readback`, `RenderErrorHandler`). The other crates use the stable public API (`prelude`, `App`, `Assets`, `Handle`, `Image`, `Shader`, `ShaderRef`) and whatever compat re-exports. The rule is checked by `crates/prism_bevy_compat/tests/boundary.rs`, which searches the other crates for `use bevy::render::render_resource` etc. outside an allowlist.
- **Recovery from day 1 (phase-0 §3.4):** GPU handles are only created in `RenderStartup` or per frame, and specialized pipelines use `init_gpu_resource`.
- **Ordering:** generated render systems always get **strong** edges (phase-0 §3.2).
- **Disk:** build with `CARGO_INCREMENTAL=0` when disk space is tight. Never `cargo clean` or `--release` without need.
- **GPU tests:** with no adapter available, they print `SKIP` and pass. Heavy tests live in `tests/` or in the examples, with `PASS`/`FAIL` output.
- **Quality:** `scripts/check.sh` green (fmt, clippy `-D warnings`, test, doc `-D warnings`).
- **Language:** public documentation (rustdoc) in Portuguese; identifiers in English. *(Superseded: English is now the official language for everything; see `AGENTS.md`.)*

## 1. `prism_bevy_compat`

Fixed modules, each with an owner during parallel implementation:

| Module | Contents | Owner |
|---|---|---|
| `schedule` | re-exports `camera_driver`, `Core3d`, `Core2d`, `Core3dSystems`, `Core2dSystems`, `RenderGraph`, `RenderGraphSystems`, `RenderStartup`, `Render`, `RenderSystems`, `RenderApp`, `ExtractSchedule` | gpu |
| `render` | re-exports `RenderContext`, `RenderDevice`, `RenderQueue`, `PipelineCache`, the needed `render_resource::*`, `RenderAssets`, `GpuImage`, `GpuShaderBuffer`, `ViewQuery`, `ViewUniformOffset`, `init_gpu_resource`, `ExtractResource` | gpu |
| `readback` | `Readback`, `ReadbackOnce`, `ReadbackComplete` | gpu |
| `shader` | `ShaderResolver`, `ShaderCacheError`, WESL composition types used by reflection | shader |
| `error` | `RenderErrorHandler`, `RenderErrorPolicy`, `ErrorType` | gpu |

## 2. `prism_macros` (proc-macro)

- **`#[derive(GpuType)]`** and the **`#[gpu_type(module = "...", auto_pad, uniform)]`** attribute: port `spikes/spike_g_gputype_derive`.
- **`#[derive(Kernel)]`**: comes in step 3 (owner: compute).
- **Paths:** use `proc-macro-crate`. If the user's crate depends on `bevy_prism`, emit `::bevy_prism::__private::{gpu, compute, shader}`; otherwise, `::prism_gpu` etc.

## 3. `prism_shader`

```rust
pub struct PrismShaderPlugin;                       // adds GeneratedModules, ShaderErrors, missing-import detection
#[derive(Resource)] pub struct GeneratedModules;     // registry of generated WESL modules
impl GeneratedModules {
    /// Registers/updates `<pkg>::<path>` (e.g. "game::boids") with `source`. Idempotent: same id → `Assets::insert` (hot reload).
    pub fn register(&mut self, shaders: &mut Assets<Shader>, module: &str, source: impl Into<String>) -> Handle<Shader>;
    pub fn get(&self, module: &str) -> Option<&Handle<Shader>>;
}
pub trait GeneratedModulesAppExt { fn register_wesl_module(&mut self, module: &str, source: impl Into<String>) -> &mut Self; }
#[derive(Resource)] pub struct PrismShaderSettings { pub mirror_dir: Option<PathBuf> } // default: Some("target/prism/wesl"); writes .wesl + wesl.toml

pub struct ShaderReflection { pub bindings: Vec<BindingInfo>, pub entry_points: Vec<EntryPointInfo>, pub overrides: Vec<OverrideInfo>, pub structs: Vec<StructInfo> }
pub struct BindingInfo { pub group: u32, pub binding: u32, pub name: String, pub kind: BindingKind, pub ty: String, pub size: Option<u64>, pub stride: Option<u64> }
pub enum BindingKind { Uniform, Storage { read_only: bool }, StorageTexture { format: TextureFormat, access: StorageAccess, dim: Dim }, Texture { dim: Dim, sample: SampleKind }, Sampler }
pub struct EntryPointInfo { pub name: String, pub stage: Stage, pub workgroup_size: [u32; 3] }

/// Composes the shader (same resolver as Bevy) with the given defs and reflects it with naga.
pub fn reflect(world_or_assets: &Assets<Shader>, shader: &Handle<Shader>, shader_defs: &[ShaderDefVal]) -> Result<ShaderReflection, ShaderDiagnostic>;

/// rustc-style error with the original file:line (per-declaration mapping from spike H).
pub struct ShaderDiagnostic { pub severity, pub message: String, pub file: Option<String>, pub line: Option<u32>, pub column: Option<u32>, pub notes: Vec<String>, pub help: Vec<String> }
impl Display for ShaderDiagnostic  // rustc format
#[derive(Message)] pub struct ShaderError(pub ShaderDiagnostic);
```

- **Missing import:** a system detects shaders stuck in `ShaderImportNotYetAvailable` (or `ResolveError::ModuleNotFound` in reflection) for more than N frames and emits `ShaderError`.
- **WGSLA bead:** check wgsl-analyzer, if it is installed; otherwise, document the setup and leave the bead open with a note.

### Deviations (implementation of §3)

- **Composition in compat:** `prism_bevy_compat::shader::compose(&Assets<Shader>, AssetId, &[ShaderDefVal]) -> Result<Composition, ComposeError>` replicates Bevy 0.20.1's `ShaderCache::get`: same `ShaderResolver` (wrapped only to give display names to the sourcemap), same `CompileOptions`, same `constants` and `@if` flags (including the `shader_defs` of imported modules). Only the shaders reachable through imports are cloned; a `ModuleNotFound` for a module that exists in `Assets` (an inline path that was not scanned) is added and the composition is redone. Compat also re-exports `naga`, `wesl`, `ShaderResolver`, `ShaderCacheError`, `ShaderDefVal`, `ShaderImport`, `TextureFormat` and gained the dependencies `wesl`, `naga` and `wgpu-naga-bridge` (naga → wgpu storage texture format).
- **`reflect`:** signature kept (`&Assets<Shader>`, `&Handle<Shader>`, defs). Added `reflect_with(.., AssetId, .., &ReflectOptions)` (naga capabilities; default `all()`) and `reflect_composition`. The Rust module is called `reflection` (`reflect` collided with the function).
- **Reflection types:** `BindingInfo` gained `module` (origin, `None` = root), `composed_name` (mangled name) and `location` (declaration in the original file); `name` and `ty` are demangled (`boids`, `array<Boid>`). `size` is `None` for dynamic arrays and opaque resources; `stride` also covers the trailing dynamic array of a struct. `BindingKind::Texture` gained `multisampled`, `Sampler` gained `comparison`, and there is `Other`. `ShaderReflection` gained `stripped_bindings` (vars with `@binding` removed by the strip) and `wgsl` (composed). `StructInfo`/`MemberInfo` carry size, alignment and offset.
- **`ShaderDiagnostic`:** besides the contract fields, `code` (`prism::binding`, `prism::missing_import`), `snippet` and `label` (for the rustc-style excerpt). The severity enum is called `ShaderSeverity` (Bevy's prelude already exports `Severity`).
- **Rust↔shader validation:** `validate_binding(&ExpectedBinding, &BindingInfo)` (by reference) and `ShaderReflection::require_binding(name)`, which errors with "did you mean" (edit distance) or a **warning** if the binding was removed by the strip.
- **Missing import:** `ShaderWatch` (resource) + `ShaderWatchAppExt::watch_shader`. Only registered shaders are watched (`prism_compute` registers the kernels' shaders); watching all of Bevy's shaders would generate noise, because many only compose with the pipeline's defs. Recomposition only happens on `AssetEvent<Shader>` or on registration; `ModuleNotFound` becomes a `ShaderError` after `missing_import_grace_frames` (default 60) consecutive frames; other errors are emitted immediately, once per distinct diagnostic. `ShaderWatch` also stores the reflection per `(shader, defs)`, which compute can use.
- **Mirror:** `PrismShaderPlugin` applies `PrismShaderSettings::mirror_dir` to `GeneratedModules` in `build` and whenever the resource changes (rewrites the already registered modules: `GeneratedModules::sync_mirror`). The `constants` stub is not generated yet (see `docs/guide/editor-wgsl-analyzer.md`).
- **WGSLA bead:** wgsl-analyzer not installed; setup documented in `docs/guide/editor-wgsl-analyzer.md`, bead stays open.

## 4. `prism_gpu`

```rust
pub trait GpuLayout: 'static { const SIZE: u64; const ALIGN: u64; const UNIFORM_ALIGN: u64; fn wgsl_type() -> Cow<'static, str>; }
pub unsafe trait GpuType: GpuLayout + bytemuck::Pod + Send + Sync {
    const MODULE: Option<&'static str>;   // "game::boids"
    fn wgsl_definitions() -> String;      // structs (deduplicated, dependencies first)
}
pub trait GpuTypeAppExt { fn register_gpu_type<T: GpuType>(&mut self) -> &mut Self; } // registers the module via GeneratedModules

#[derive(Clone, Debug, PartialEq, Eq, Hash)] pub struct GpuBuffer<T: GpuType> { handle: Handle<ShaderBuffer>, _m: PhantomData<T> }
impl<T> GpuBuffer<T> { pub fn handle(&self) -> &Handle<ShaderBuffer>; pub fn id(&self) -> AssetId<ShaderBuffer>; }

#[derive(SystemParam)] pub struct GpuAssets<'w> { buffers: ResMut<Assets<ShaderBuffer>>, images: ResMut<Assets<Image>> }
impl GpuAssets {
    pub fn buffer<T: GpuType>(&mut self, data: Vec<T>) -> GpuBuffer<T>;
    pub fn buffer_uninit<T: GpuType>(&mut self, len: u64) -> GpuBuffer<T>;           // ShaderBufferData::Uninitialized
    pub fn buffer_desc<T: GpuType>(&mut self, desc: GpuBufferDesc<T>) -> GpuBuffer<T>; // usage, keep_cpu_copy, label
    pub fn counter(&mut self) -> GpuBuffer<u32>;
    pub fn read<T>(&self, b: &GpuBuffer<T>) -> Option<&[T]>;                       // CPU copy (cast_slice)
    pub fn write_range<T>(&mut self, b: &GpuBuffer<T>, offset: u64, data: &[T]);
    pub fn resize<T>(&mut self, b: &GpuBuffer<T>, len: u64);
    pub fn len<T>(&self, b: &GpuBuffer<T>) -> Option<u64>;
    pub fn storage_texture_2d(&mut self, size: UVec2, format: TextureFormat) -> GpuTexture;
    pub fn storage_texture_3d(&mut self, size: UVec3, format: TextureFormat) -> GpuTexture;
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deref)] pub struct GpuTexture(pub Handle<Image>);

// Readback (on top of Bevy's Readback; phase-0 §3.4)
pub trait GpuReadbackCommandsExt { fn readback<T: GpuType>(&mut self, b: &GpuBuffer<T>) -> ReadbackBuilder<'_, T>; }
impl ReadbackBuilder { pub fn once(self) -> EntityCommands; pub fn every_frame(self) -> EntityCommands; }
#[derive(EntityEvent)] pub struct GpuRead<T: GpuType> { pub entity: Entity, data: Vec<u8>, pub frame_age: u32 } // .data() -> &[T]
#[derive(Component)] pub struct CpuMirror<T: GpuType> { .. } // CpuMirror::new(&buf); .latest() -> Option<&[T]>, .frame_age()
pub struct PrismGpuPlugin;
```

- **GTENC bead:** `GpuType` also generates `encase::ShaderType`, `ShaderSize` and `WriteInto` via byte copy, so it can be used in `AsBindGroup`'s `#[uniform]`. Test: identical bytes.
- **`keep_cpu_copy`:** defaults to `true` when there is initial data, which gives `RenderAssetUsages::default()`; without a copy, `RENDER_WORLD` (phase-0 §3.4).

**Deviations (implementation of step 2):**
- `GpuLayout: bytemuck::Pod + 'static` (the `Pod` bound guarantees the soundness of the generated `Pod`) and has `#[doc(hidden)]` consts/methods used by the derive (`WGSL_SIZE`, `KIND`, `UNIFORM_OK`, `ARRAY_STRIDE`, `collect_structs`). The `const` computation lives in the public module `prism_gpu::layout`.
- The derive uses the helper `#[gpu(module = "...", uniform)]` (and `#[gpu(pad)]` on padding fields); the `#[gpu_type(..)]` attribute generates that helper. The basic types and `[T; N]` also implement `GpuType` (with `MODULE = None`), which allows `GpuBuffer<u32>` etc. `Mat2` is supported (WGSL align 8; in glam it has align 16, which `check_layout` catches if it yields a different offset).
- `UNIFORM_OK` is computed: a storage struct whose layout is the same in both address spaces is also accepted in `#[uniform]`.
- `register_gpu_type` publishes dependencies from other modules in their own module and generates `import pkg::mod::Name;` in the module that uses them. State in `GpuTypeModules`.
- `GpuRead<T>` stores an aligned `Vec<T>` (Bevy's `Vec<u8>` does not guarantee `T`'s alignment) and has `into_data()`. `.once()` despawns the entity after firing the `GpuRead`. `frame_age` comes from the `ReadbackLatency` resource (2 with pipelined rendering, 1 without); it is not measured.
- `CpuMirror::frame_age()` is the age of the data when it arrived; there is also `updates()`. The component adds/removes the `Readback` via hooks and uses one global observer per type.
- `GpuBufferDesc<T>` has the fields `data`, `len`, `usage`, `keep_cpu_copy`, `label` and the constructors `from_data`/`uninit`. With `keep_cpu_copy` and no data, the CPU copy starts zeroed. Buffers without a CPU copy use `copy_on_resize`.
- `write_range` takes the offset in elements, re-uploads the whole buffer and only emits a warning for buffers without a CPU copy. `GpuAssets` also has `shader_buffers()`/`images()` as an escape hatch.
- `bevy_prism` gained `__private::gpu` (a re-export of `prism_gpu`), which is the path used by generated code.

## 5. `prism_compute` (after step 4)

```rust
pub trait Kernel: Component + Clone + Send + Sync + 'static {   // implemented by #[derive(Kernel)]
    fn shader() -> ShaderRef; fn entry_point() -> &'static str;
    fn bindings() -> &'static [KernelBinding];          // name, type, access (read/write/read_write), generated group/slot
    fn constants(&self) -> Vec<(String, f64)>;          // override constants
    fn variant_key(&self) -> u64; fn shader_defs(&self) -> Vec<ShaderDefVal>;  // #[variant]
    fn generated_module() -> (&'static str, String);    // prism_generated::<snake_name> with the bindings (decision D4)
    // + bind group preparation (resolve handles → GPU resources)
}
pub trait KernelAppExt { fn add_kernel<K: Kernel>(&mut self) -> &mut Self; }

#[derive(Component, Clone)] pub enum Dispatch { Threads(UVec3), Workgroups(UVec3), PerElement(UntypedHandle /*ShaderBuffer*/), PerPixel(Handle<Image>) }
impl Dispatch { pub fn threads(n: u32) -> Self; pub fn threads_3d(v: UVec3); pub fn workgroups(v: UVec3); pub fn per_element<T: GpuType>(b: &GpuBuffer<T>); pub fn per_pixel(img: &Handle<Image>); }
#[derive(Component, Clone, Copy, Default)] pub enum RunEvery { #[default] Frame }   // FixedHz/Fixed/OnChange/Manual: Phase 2
#[derive(Component, Clone, Copy)] pub struct RunOnce;   // runs 1× when the pipeline becomes ready; then the component is removed
#[derive(Component, Clone, Copy)] pub struct Paused;
#[derive(Component, Clone, Copy, Default, PartialEq, Eq, Hash)] pub enum GpuStage { #[default] FrameStart, BeforePrepass, AfterPrepass, AfterMainPass, PostProcess, FrameEnd }
#[derive(Component, Clone, Copy, Default)] pub enum PipelinePolicy { #[default] SkipUntilReady, BlockOnFirstUse /* , Fallback: Phase 2 */ }
#[derive(Component, Clone, Debug, Default)] pub enum JobStatus { #[default] Pending, Ready, Error(String) }   // synced from the render world
pub struct PrismComputePlugin;  // per-stage executors (table in phase-0 §3.2), strong edges, submission order within the stage
```

- **PerView stages:** `BeforePrepass`, `AfterPrepass`, `AfterMainPass` and `PostProcess` run once per 3D camera. In Phase 1, the kernel receives no view bindings (that is Phase 2, `Scope::PerView`); only per-camera execution is guaranteed.
- **Examples** (in `crates/bevy_prism/examples/`):
  - `game_of_life.rs`: two `GpuTexture`s, displayed in a `Sprite`, fewer than 50 lines of Rust;
  - `boids.rs`: 100k boids, count read on the CPU via `CpuMirror`/`GpuRead`, fewer than 80 lines of Rust not counting the shader.

  Both accept `--frames N` (or the `PRISM_EXIT_AFTER` env var) to exit on their own and print `PASS`.

### Deviations (implementation of §5 — beads P1_KER, P1_DIS, P1_STG, P1_POL, P1_ERR)

- **`Kernel`:** `const NAME` (snake_case) and `const MODULE` (`prism_generated::<name>`); `bindings() -> Vec<KernelBinding>` (not `&'static [..]`, because the WGSL type comes from `GpuLayout::wgsl_type()`), `resources(&self) -> Vec<KernelResource>` (ids of `ShaderBuffer`/`Image` + uniform bytes, resolved in the render world) and `register_types(app)` (publishes the `GpuType`s used). `generated_module()` and `variant_key()` (hash of the `shader_defs`) have default implementations; the module text comes from `generate_module_source` (regular code, tested on the CPU).
- **`#[derive(Kernel)]` also implements `Component`** (the proposal's example uses `#[derive(Kernel, Clone)]`); do not derive `Component` alongside it. Annotations: `#[kernel(shader, entry = "main" (default), constants(N = v, ..), name = "..")]`; fields `#[storage(read|write|read_write[, atomic])] GpuBuffer<T>`, `#[uniform] T` (`const` assert on `UNIFORM_OK`), `#[storage_texture(access, format = "..", dim = "2d|3d")]`, `#[texture(sampler, dim = ..)]` (the sampler becomes the `<field>_sampler` binding), `#[variant]`. Fields without annotations are ignored. Everything in `@group(0)`, slots in field order. `#[storage(write)]` becomes `var<storage, read_write>` (WGSL has no write-only storage). Sampled textures are filterable `texture_*<f32>`.
- **`#[variant]`:** via the new trait `prism_shader::ShaderDefSource` (`bool` → `Bool(FIELD)`, `u32`/`i32` → `UInt/Int`, `GpuType` enum → `UInt(FIELD, value)` + `Bool(FIELD_VARIANT, true)`, i.e. `@if(MODE_B)` or `constants::MODE`). `prism_shader` also gained `shader_def_name` and re-exports `ShaderDefVal`.
- **Reflection (`prism_shader`):** `EntryPointInfo::workgroup_size_overrides` (name of the `override` per dimension) + `resolve_workgroup_size(constants, overrides)`; `OverrideInfo::default: Option<f64>` (which is why `OverrideInfo` is no longer `Eq`). Only the constants that the composed shader declares are passed to the pipeline (the strip removes unused overrides and wgpu would reject the others).
- **Validation (P1_ERR):** in the main world (`PostUpdate`, `PrismComputeSystems::Plan`), once per variant and only when the composed WGSL changes: the `@compute` entry point (with "did you mean"), every shader binding must exist in Rust, at the assigned `@group(0) @binding(N)`, and pass `validate_binding`. Rust bindings not used by the shader are only a `debug!` (the layout may have extra entries). Error → `ShaderError` (once per message) + `JobStatus::Error`, and **the job is not even extracted**: the pipeline is only created after validation, so a wrong layout never reaches wgpu (pipeline creation errors are not caught by Bevy). Missing import: `ShaderWatch` emits the error; `JobStatus` becomes `Error` after the same grace period.
- **`Dispatch`:** `PerElement { buffer: Handle<ShaderBuffer>, elem_size }` (instead of `UntypedHandle`) and `per_pixel(impl AsImageHandle)` (accepts `&Handle<Image>` and `&GpuTexture`). Sizes are read in the render world (`GpuShaderBuffer::buffer.size()`, `GpuImage::texture_descriptor.size`), so GPU-only buffers and `resize` work. No 1D→2D folding for more than 65535 workgroups (Phase 2).
- **Execution:** with neither `RunEvery` nor `RunOnce`, the job runs every frame. `RunOnce`, once executed, is **replaced by `Paused`** in the main world (re-arm: `remove::<Paused>().insert(RunOnce)`); a generation ledger in the render world prevents a 2nd execution during the pipelined rendering delay. Required components of kernels: `JobStatus`, `JobSeq` (spawn order, global counter) and an internal `JobPlan`. `JobOrder(i32)` (lowest first; tie → spawn order).
- **Stages:** the per-view ones are registered in `Core3d` **and** in `Core2d` (same sets), with `ViewQuery<Entity>`; `PostProcess` runs `.in_set(PostProcess).before(tonemapping)` (compat re-exports `schedule::tonemapping`). One compute pass per stage (per view, for the per-view ones) with all dispatches in order.
- **Pipelines/bind groups:** `KernelPipelines<K>` via `init_gpu_resource` (layout + pipelines per `(variant, constants)` + bind groups per job). The bind group is reused as long as the wgpu ids (buffer/texture view/sampler) stay the same; uniforms are rewritten with `write_buffer` only when the bytes change. Changing the component → at most one new bind group; changing a `#[variant]` → another pipeline (cached).
- **`PipelinePolicy::BlockOnFirstUse`:** in `PrepareBindGroups`, calls `PipelineCache::process_queue()` in a loop until the pipeline leaves `Queued/Creating` (30 s timeout). It does not help if the shader has not loaded yet (but the job is only extracted after validation, when the shader already exists). `ResMut<PipelineCache>` in each kernel's prepare.
- **`JobStatus`:** an `Arc<Mutex<..>>` channel (`JobFeedback`) shared by both worlds; the render world reports `Pending/Ready/Error` from the pipeline state, applied in `PreUpdate` (`PrismComputeSystems::ApplyFeedback`); the main world's validation error takes priority.
- **`PrismComputePlugin`** adds `PrismShaderPlugin`/`PrismGpuPlugin` if missing; `add_kernel` adds `PrismComputePlugin` if missing and is idempotent. `add_kernel` must come after `DefaultPlugins` (it uses `Assets<Shader>` and `AssetServer`).
- **`GpuType` on enums (P1_GT):** `#[derive(GpuType)]` + `#[gpu(module = "..")]` + `#[repr(u32)]` on a fieldless enum implements the new trait `prism_gpu::GpuEnum` (`to_gpu`, `VARIANTS`, `wgsl_definitions` → `const Enum_Variant: u32 = Nu;`), `From<E> for u32` and `ShaderDefSource`; it is published with `app.register_gpu_enum::<E>()`. The enum is **not** a `GpuType` (it is not `Pod`): in structs, store a `u32`.
- **`bevy_prism`:** `PrismPlugins` (shader + gpu + compute), a `prelude` with the user-facing API of the three crates, `__private::{gpu, compute, shader}` and the re-exports `bevy_prism::{shader, gpu, compute}`.
- **Tests:** `crates/prism_compute/tests/gpu_kernels.rs` (GPU, `harness = false`, one `App` with 9 checks, shaders in `crates/prism_compute/assets/shaders/`) and `tests/kernel_cpu.rs` (CPU: module text, bindings, `shader_defs`, workgroups, validation with real composition).

### Deviations (examples, guide and wrap-up of Phase 1 — beads P1_GOL, P1_BOI, P1_DOC, RBPERF)

- **Example assets:** `crates/bevy_prism/assets/shaders/` (`cargo run -p bevy_prism --example ..` uses the package's `CARGO_MANIFEST_DIR`). `bevy_prism` gained the dev-dependency `bevy` with the `2d` feature (the examples display the texture in a `Sprite`).
- **Automatic exit:** instead of each example handling `--frames N`/`PRISM_EXIT_AFTER`, there is the public module (outside the prelude) `bevy_prism::example`: `PrismExamplePlugin` counts frames, prints the frame time (mean, p50, p95, excluding the first 25%) and `PASS`/`FAIL` (exit code ≠ 0) according to the `ExampleCheck` that the example updates; `PRISM_SCREENSHOT=file.png` saves a screenshot and `PRISM_NO_VSYNC=1` disables vsync. It lives in the crate, not in the examples, so it does not eat into the line budget and can serve any game as a smoke test.
- **Example formatting:** `crates/bevy_prism/examples/rustfmt.toml` uses `use_small_heuristics = "Max"` (struct literals on one line when they fit in 100 columns). The line counts (excluding blank lines and comments, after `cargo fmt`) are: `game_of_life.rs` 47, `boids.rs` 78.
- **Game of Life:** the ping-pong uses two jobs per frame (A→B and B→A, spawn order in `FrameStart`), plus a `RunOnce` with `#[variant] seed` that seeds the board. The input is `#[texture]` (`textureLoad`), because `read`/`read_write` storage textures in `rgba8unorm` are not portable, and the output is `#[storage_texture(write, format = "rgba8unorm")]`. Since there is no texture readback, the check uses two cumulative atomic counters (live cells and cells that changed), reduced per workgroup.
- **Boids:** a single `#[derive(Kernel)]` with `#[variant] pass: Pass` (a `GpuType` enum) generates four pipelines: `Seed` (`RunOnce`), `Clear` (`per_pixel`), `Bin` (a 64² grid of fixed-point atomic sums) and `Simulate` (alignment, cohesion and separation through the grid, `textureStore` and a count of the boids in the left half). The shader picks the `run` function with `@if(PASS_*)`.
- **Library fixes** (with tests):
  - `prism_shader`: naga error mapping looked for the line only in the **first** declaration with the given name; with `@if` alternatives (several `fn run`), the error pointed at the wrong alternative. Now all of them are tried (`tests/reflection.rs::error_in_second_if_alternative_maps_to_it`).
  - `prism_shader`: WESL errors without a span (`cannot find declaration of X`) get a file and line from the first occurrence of the identifier outside comments (`identifier_error_without_span_is_located`).
  - `prism_shader`: `ShaderWatch` emitted the same diagnostic once per watched variant (`shader_defs`); it now deduplicates within each pass (`tests/watch.rs::same_error_in_two_variants_reported_once`).
  - `prism_macros`: the enum `ShaderDefSource` emits `Bool(FIELD_VARIANT, v == current)` for **all** variants, not just `true` for the current one (`tests/kernel_cpu.rs::names_and_metadata`).
  - `prism_gpu`: `storage_texture_2d/3d` accept `impl Into<UVec2>`/`impl Into<UVec3>`; `TextureFormat` is re-exported (`prism_gpu::TextureFormat`, in the preludes).
- **Rustdoc:** `#![warn(missing_docs)]` in `prism_gpu`, `prism_shader`, `prism_compute` and `bevy_prism` (no warnings); compiling `no_run` examples on `Kernel`, `Dispatch`, `PrismPlugins`, in the `prism_compute` crate docs, on `GpuAssets` and on `CpuMirror`.
- **RBPERF:** `examples/readback_bench.rs` (1M `u32`s written per frame; `PRISM_READBACK=1` enables a `CpuMirror`; `PRISM_HEADLESS=1` runs without a window). Results in `docs/perf/readback.md`.
