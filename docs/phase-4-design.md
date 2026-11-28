# Phase 4 — Design and plan (Assets and tools)

> Implementation contract for Phase 4. The implementation must follow these APIs. Changes are allowed as long as they are recorded here, in a **"Deviations (Wave N)"** section per wave (as in Phases 2 and 3).
> Baseline: v0.3.2 (Phase 3) and Bevy **0.20.1**. Vision: `docs/proposal.md` §10 (`prism_asset`), §12 (`prism_debug`), §13 (inspector). Actual API of the previous phases: `docs/phase-2-design.md` and `docs/phase-3-design.md` (with their "Deviations"). Decisions D3 (Feathers) and D6 (`.mat.ron` now, BSN later) in `docs/decisions.md`.
> Convention: paths `bevy_pbr/…`, `bevy_render/…` etc. are relative to `~/.cargo/registry/src/index.crates.io-*/<crate>-0.20.1/src/`; `ron/…` is `ron-0.12.3/src/` and `wgpu/…` is `wgpu-30.0.2/src/`. Everything not confirmed in the code or at runtime is marked **unverified**.

## 0. Summary and what changes relative to the proposal

### 0.1 Findings in the Bevy 0.20.1 code (and in `ron`)

| # | Finding | Evidence | Consequence |
|---|---|---|---|
| B1 | **On macOS the `PipelineCache` compiles pipelines synchronously**: `create_pipeline_task` always does `block_on` on `target_os = "macos"`, `wasm32` or without `multi_threaded`. On other platforms creation is a task and the draw is skipped (`RenderCommandResult::Skip`) while the state is not `Ok`. | `bevy_render/render_resource/pipeline_cache.rs:1063-1090`; `bevy_render/render_phase/mod.rs:2272-2277` | On the Mac (the project's machine), swapping a shader does not make the material disappear: it costs a **hitch** in that frame (spike S3). The proposal's "the old one stays until the new one is ready" (§10.4) is only a problem on Linux/Windows. Pre-warm measures hitches, not empty frames. |
| B2 | When a `Shader` changes, the `ShaderCache` clears the shader and **all of its dependents** (imports), and the affected pipelines go back to `Queued` **under the same id**: the old pipeline is discarded. If the new source does not compile, the state becomes `Err` and the material disappears until the next change (the error is only logged; there is no crash, because the module is created inside an error scope). | `bevy_render/render_resource/pipeline_cache.rs:517-534`, `:152-178`, `:913-935`; `bevy_shader/shader_cache.rs:356-374`, `:378-435` | An invalid WESL saved in the editor wipes out the material (measured in spike S3). Prism needs a **validation gate with rollback** (§3.2) before extract. "Changed import → recompile only the dependents" is already provided by Bevy. |
| B3 | The `PipelineCache` **does not deduplicate** descriptors (`queue_render_pipeline` always pushes a new pipeline), but it exposes `pipelines()`, `get_render_pipeline_state` and `get_render_pipeline_descriptor`. | `pipeline_cache.rs:237-243`, `:294-374`, `:432-447` | The inspector lists states/errors by label without hooks. Pre-warm has to go through Bevy's **same specialization cache** (`SpecializedMeshPipelines`, key = vertex layout + `ErasedMaterialPipelineKey`), otherwise it compiles twice (§3.4). |
| B4 | **Type-erased material with per-asset layout and shaders:** `PreparedMaterial.properties: Arc<MaterialProperties>` carries `material_layout`, `shaders`, `draw_functions` and the specialize functions **per asset**; the specializer reads the shaders and the layout from the properties; the non-bindless allocator receives the layout on every allocation. The official `manual_material` example does this without `impl Material`. | `bevy_material/lib.rs:53-113`; `bevy_pbr/material.rs:509-540`, `:1545-1563`, `:1740-1790`; `bevy_render/material_bind_groups.rs:2411-2438`; `bevy/examples/shader_advanced/manual_material.rs` | `DynamicSurfaceMaterial` can have an **exact** layout per asset (no "max-size uniform"). The cache key includes `type_id` + `material_key`, so the dynamic material's key needs the definition id (§2.4). |
| B5 | The per-entity pipeline caches (`SpecializedMaterialPipelineCache`, `SpecializedPrepassMaterialPipelineCache`, `SpecializedShadowMaterialPipelineCache`) and `DirtySpecializations` (`pub` fields) are public render-world resources. The binned phases are **retained**: the pipeline id stays in the bin until the entity is marked dirty. | `bevy_pbr/material.rs:895-908`, `:1189-1290`; `bevy_pbr/prepass/mod.rs:898`; `bevy_pbr/render/light.rs:2358`; `bevy_render/camera.rs:838-855` | A "hold" of the old pipeline on asynchronous platforms is possible through compat (§3.3), but it cannot be tested on a Mac (B1): it is deferred, with its own bead. |
| B6 | **Loader dependencies:** `LoadContext::read_asset_bytes` (and `load_builder().load_value`) registers `loader_dependencies`; with the watcher enabled, changing the dependency **reloads the dependent** (`queue_ancestors`). `AssetServer::reload(path)` does **not** propagate to dependents. A plain `load()` only creates a handle dependency (no reload). | `bevy_asset/loader.rs:578-617`, `:681-695`; `bevy_asset/server/mod.rs:776-800`, `:1950-1996` | The `.mat.ron` `parent` is read with `read_asset_bytes` inside the same loader: the whole chain is resolved at once, cycles are detected locally and editing the parent reloads the children (§2.3). |
| B7 | **Hot reload testing without `notify`:** the `file_watcher` feature pulls in `notify-debouncer-full`, which is **not** in the lockfile or in the local registry. Bevy's own tests use an in-memory source (`MemoryAssetReader` + `Dir`) with a fake watcher that hands over the `Sender<AssetSourceEvent>`, and `watch_for_changes_override: Some(true)`. | `bevy_asset/Cargo.toml:40-41`; `bevy_asset/lib.rs:2590-2625`, `:246`, `:368` | Prism's hot reload harness (§6.1) uses this pattern. The `file_watcher` feature is opt-in in the examples (`bevy_prism/hot_reload`), and enabling it requires network access once. |
| B8 | Loader selection is **first by the type** of the requested asset and only then by extension (the last one registered wins). | `bevy_asset/server/loaders.rs:155-235` | A per-material typed loader **with no extension** (`MatLoader<Rock>`) + an untyped loader with the `mat.ron` extension (`MatFile`) coexist without ambiguity (§2.2). |
| B9 | `Assets::get_mut` returns `AssetMut`; `into_inner()` forces `Modified`, `bypass_change_detection()` avoids it. | `bevy_asset/assets.rs:440-460`, `:628-668` | Toggling the debug variant or rebinding a texture = touching the material assets with `into_inner()` (§3.1, §4.1). |
| B10 | **No path in Bevy 0.20.1 rebuilds a material's bind group when an `Image` changes** (only `ShaderBuffer` has that: `RenderChangedShaderBuffers`). **Corrected in wave 2:** with the same descriptor (size/format), `GpuImage::prepare_asset` reuses the previous texture and does `write_texture` on it, so the material already shows the new content; only when the descriptor changes is a new texture created, and the bind group keeps the old one. | search for `AssetEvent<Image>` in `bevy_pbr`/`bevy_render`; `bevy_render/texture/gpu_image.rs:70-101, 149-162`; tests `hot_texture_content_same_size` and `hot_texture_content_control` | Touching the materials (§3.1) is only needed when the size/format changes; Prism always touches (cost: one re-prepare per material that uses the image). |
| B11 | **glTF:** the glTF `StandardMaterial` is created by a `GltfExtensionHandler` in `bevy_pbr` (label `<material>/std` + `MeshMaterial3d` in `on_spawn_mesh_and_material`). The loader also puts `GltfMaterialName` and `GltfMaterialExtras` on the entity. The `on_material`/`on_spawn_*` hooks are **synchronous**. | `bevy_pbr/gltf.rs:95-155`; `bevy_gltf/loader/extensions/mod.rs:62-230`; `bevy_gltf/loader/mod.rs:1729-1762`; `bevy_gltf/assets.rs:336-346`; `bevy_pbr/lib.rs:140`, `:250-252` | Remapping does not need a loader hook: it post-processes the entities with `MeshMaterial3d<StandardMaterial>` whose handle has a `…/std` label (public API only). The `/std` becomes the fallback and shows while the Prism material loads (§2.7). |
| B12 | **GPU errors:** Bevy installs `on_uncaptured_error` and keeps **only the first** error until the next `poll`; the `RenderErrorHandler` receives `RenderError { ty, description, source }`. wgpu 30 error scopes are **per thread**. | `bevy_render/error_handler.rs:47-48`, `:120-194`; `wgpu/api/device.rs:506-545` | Attribution to a job/material is **by label** in the error description (Prism already labels `prism_kernel_*`, `prism_compute/src/render.rs:771`) and by the `Err` state of each known pipeline (B3). Prism's own error scopes do not catch encoder errors, because Prism records into Bevy's encoder (§4.6). |
| B13 | **Feathers 0.20.1** has: button, checkbox, radio, toggle_switch, slider (`f32`, `min`/`max`), number_input (`f64`, units, limits, precision), text_input (`EditableText`), color_input/color_plane/color_slider/color_wheel/swatches, select, menu, dialog, disclosure_toggle, listview, scrollbar, and the pane/subpane/group containers. Widgets are `bsn!` scenes. `listview` instantiates **all** rows. Tabs exist only unstyled (`bevy_ui_widgets::tabs`). There is no table, tree, chart, texture viewer or graph editor. | `bevy_feathers/controls/mod.rs:1-74`; `controls/slider.rs:56-70`; `controls/listview.rs:38-60`; `controls/number_input.rs:100-620`; `bevy_ui_widgets/tabs.rs:34-93`; `bevy_ui/widget/viewport.rs:43` (`ViewportNode`) | §5.2: Prism builds a virtualized table, chart, texture viewer, read-only graph and styled tabs on top of the Feathers tokens. |
| B14 | `bevy_dev_tools` 0.20.1 already has a renderer buffer overlay (`RenderDebugMode`: `Depth`, `Normal`, `MotionVectors`, `Deferred*`, `DepthPyramid`) and a frame time graph. | `bevy_dev_tools/render_debug.rs:48-80`, `:373-387`; `bevy_dev_tools/frame_time_graph/` | Prism's view modes (§4.5) cover what only `surface()` knows (`Surface` channels, material/variant id, NaN) and delegate depth, normal and motion vectors to that overlay. |
| B15 | **RON:** in `ron 0.12.3`, `{ moss_amount: 0.3 }` is **not** a string map. In a `HashMap<&str, _>` it gives `ExpectedString`; in a `ron::Value` the key becomes `Unit`, so all keys collapse into one, with no error. The anonymous-struct syntax `( moss_amount: 0.3 )` read with `deserialize_struct` yields keys and `&RawValue` **borrowed from the input**, with exact positions. | spike S1; `ron/value/raw.rs:93-160` | The syntax from proposal §10.1 changes to `params: ( … )` (§2.1). Save-back edits only the value's span and preserves the rest byte for byte (§2.5). |

### 0.2 Spikes (run on 2026-11-26, M4 Pro, Metal)

The spike code is **not in the repository** (it lives in the session scratchpad); §9 has the essential snippets to redo them. Build: `CARGO_TARGET_DIR=target/spikes4` (2.7 GB; cold Bevy build 3 min 35 s, incremental Feathers 1 min 40 s).

| Spike | Question | Result |
|---|---|---|
| **S1** `spike_ron` (only `ron 0.12.3` + `serde`) | Can a `.mat.ron` be edited while preserving comments and formatting? | **PASS.** `Fields<'a>(Vec<(&'a str, &'a RawValue)>)` via `deserialize_struct`; offset = pointer of `RawValue::trim().get_ron()` − pointer of the input. Changing `moss_amount` changes **one** line; inserting `roughness` adds one line with the neighbor's indentation; `// color`, `/* moss */` and the top comment are kept; rewriting the same value gives identical output; the reparse checks out. Finding B15. |
| **S2** `spike_wesl` (`wesl 0.6.0` + `naga 30.0.2`, CPU only) | `var<private>` declared in the debug module, assigned by the template and read by the user module; `import … as`; `read_write` binding only with `@if(PRISM_DEBUG)`. | **PASS** with and without `PRISM_DEBUG` (composes and validates in naga). This solves Phase 3's R4 at the wesl level: an argument-less `debug::is_selected()` is possible. `import package::gen as material;` also composes. **Bevy's import discovery** (`Shader::imports`) with `as` remains **unverified**. |
| **S3** `spike_pixel` (Bevy 0.20.1, headless, 64×64 image) | (a) Does a material with a `read_write` `#[storage(0, visibility(fragment))]` in group 3 write only at the selected pixel? (b) For how many frames does the material disappear when the shader or the key is swapped? (c) And with an invalid shader? | (a) **PASS**: two overlapping quads, **both** fragments of pixel (32, 32) are written (list with `atomicAdd`), `frag = (32.5, 32.5, z)` with z = 0.0333 (near) and 0.025 (far, reversed Z). No early-Z culling the hidden fragment. (b) **0 frames without a draw** out of 40, both when swapping the `Shader` and when changing `bind_group_data` (B1: synchronous compilation on the Mac); the swap frame costs **+1.1 ms** (2.7 ms vs. a median of 1.6 ms) with a trivial shader; the app's first frame, which compiles everything, costs 96 ms. (c) Invalid shader: Bevy logs `failed to create shader module` and the material **disappears in every following frame** (2 reads with a draw, then 0). |
| **S4** `spike_feathers` (Bevy 0.20.1 + `ui` + `bevy_feathers`, headless) | Does Feathers compile offline with Prism's lockfile? Do the Materials panel widgets mount without a window? | **PASS.** Compiles offline. `FeathersSlider{min,max}`, `FeathersNumberInput`, `FeathersColorInput`, `FeathersCheckbox`, `FeathersTextInput` and `FeathersButton` spawn via `bsn!` and can be queried (the number and color inputs contain their own text input/button: counts 2 and 2). |

### 0.3 Deviations from the proposal

1. **`.mat.ron` syntax:** `params: ( name: value )` (anonymous struct), not `{ name: value }` (B15). Same for `textures` and `variants`.
2. **`debug::watch` has one function per type** (`watch_f32`, `watch_vec2`, `watch_vec3`, `watch_vec4`, `watch_u32`, `watch_i32`): WGSL/WESL has no overloading. A generic `debug::watch(0u, x)`, as in §12.1, does not exist.
3. **"Old pipeline until the new one is ready"** becomes (a) a **validation gate with rollback**: invalid source never reaches the `PipelineCache`, on every platform; (b) on the Mac, a valid swap is synchronous (B1) and costs a hitch; (c) the "hold" on asynchronous platforms goes into a Phase 5 bead, because it cannot be tested here (B1, B5).
4. **Runtime layout/bindings** only exist in `DynamicSurfaceMaterial` and in dynamic kernels (`ComputeJob`). In a typed material, the layout comes from the derive and only changes by recompiling the Rust.
5. **glTF:** no `add_gltf_material_mapper` inside the loader (the hooks are synchronous, B11). The mapper runs in the main world over the already-spawned entities and has access to the `World`.
6. **`.mat.ron` and `#[storage]`:** GPU fields (`#[storage]`, `#[storage_texture]`) do not come from the file; they come from the type's `Default`. The recommended path for compute data in file-based materials is `MaterialGlobals`.

## 1. General rules (the same as Phases 1–3, plus these)

- **Phase 4 crates:** `prism_asset` (`.mat.ron`, inheritance, registry, `DynamicSurfaceMaterial`, save-back, `.kernel.ron`, glTF, hot reload), `prism_debug` (WESL module `bevy_prism::debug`, debug buffer, pixel/thread inspectors, modes, NaN), `prism_inspector_core` (model and commands, no UI), `prism_inspector` (Feathers), `prism_bevy_compat` (new modules `dynamic_material`, `prewarm`, `pipeline_hold` (skeleton only), `gltf`, `debug_overlay`), `prism_material`/`prism_macros` (hidden debug fields, `MatFields`), `prism_compute` (debug variant of the kernels, `RunInShadowViews` for `ComputeJob`), `prism_test` (hot reload harness, pipeline counter, UI script), `bevy_prism` (umbrella, features, examples).
- **Boundary (`tests/boundary.rs`, new prefixes):** `bevy::pbr::{SpecializedMaterialPipelineCache, SpecializedPrepassMaterialPipelineCache, SpecializedShadowMaterialPipelineCache, PreparedMaterial, base_specialize, prepass_specialize, MaterialFragmentShader, MaterialVertexShader, DrawMaterial, ViewKeyCache}`, `bevy::material::MaterialProperties`, `bevy::render::{erased_render_asset, material_bind_groups}`, `bevy::render::camera::DirtySpecializations`, `bevy::gltf::extensions` and `bevy::dev_tools::render_debug`. The stable public API of glTF (`GltfMaterial`, `GltfMaterialName`, `GltfMaterialExtras`, `GltfAssetLabel`) and of the asset server (`AssetServer`, `LoadContext`, `AssetEvent`) may be used outside compat.
- **`bevy_prism` (cargo) features:** `assets` (default), `debug` (enables the debug binding in materials and kernels; default only in the examples), `inspector` (pulls in `bevy/ui` + `bevy/bevy_feathers`; implies `debug`), `hot_reload` (`bevy/file_watcher`; needs network access once to download `notify`). Without `debug`, nothing in this phase costs GPU: no binding, no def, no variant.
- **Recovery:** the debug buffer and the inspector buffers are `ShaderBuffer`/`GpuBuffer` (assets), as in Phase 2; no GPU handle kept across frames.
- **Disk:** `CARGO_INCREMENTAL=0`, never `cargo clean`, stop with less than 3 GB free, no spike commits. GPU tests print `SKIP` without an adapter.
- **Language:** rustdoc, WESL and UI in Portuguese; identifiers in English. *(Superseded: English is now the official language for everything; see `AGENTS.md`.)*
- `./scripts/check.sh` green at the end of each wave.

## 2. Materials as data (`prism_asset`)

### 2.1 The `.mat.ron` format

```ron
// assets/materials/rock.mat.ron
(
    type: "game::Rock",                     // TypePath or the #[material(name)] ("rock"); optional with load::<Rock>
    params: (
        tint: Rgba(0.6, 0.55, 0.5, 1.0),    // LinearRgba; Srgba(..) and Hex("#99928a") too
        moss_amount: 0.3,
    ),
    textures: ( albedo: "textures/rock_a.ktx2", moss: "textures/moss.ktx2" ),   // None for an Option with no texture
    variants: ( triplanar: true, quality: High ),
    blend: Masked(0.5),                     // only if the type has a #[blend] field
)

// assets/materials/rock_mossy.mat.ron
( parent: "materials/rock.mat.ron", params: ( moss_amount: 0.9 ) )
```

Value grammar (`prism_asset::value::MatValue`, a trait implemented for each type accepted in `#[param]`, `#[variant]` and `#[blend]`):

| Rust type | Accepted RON | Written by save-back |
|---|---|---|
| `f32` | `0.3`, `1` | `0.3` (`ron::to_string`) |
| `u32`, `i32` | `3`, `-2` | `3` |
| `Vec2`/`Vec3`/`Vec4` | `(x, y)`, `(x, y, z)`, `(x, y, z, w)` | same |
| `LinearRgba` | `Rgba(r, g, b, a)` (linear), `Srgba(r, g, b, a)`, `Srgb(r, g, b)`, `Hex("#rrggbb[aa]")` | `Rgba(..)` with 4 decimal places |
| `Mat4` | `((..),(..),(..),(..))` by columns | same |
| `bool` (variant) | `true`/`false` | same |
| `GpuEnum` enum (variant) | variant name: `High` | same |
| `Handle<Image>` / `Option<Handle<Image>>` | `"path"` / `None` | same |
| `Blend` | `Opaque`, `Masked(0.5)`, `AlphaBlend`, … | same |

Unknown fields are an error with a "did you mean" (the same `suggest` as the shader diagnostics). Missing fields come from the parent and, ultimately, from the type's `Default`.

### 2.2 Typed loader and registry

```rust
// generated by the derive (#[derive(SurfaceMaterial)]) when the type is Default:
impl prism_asset::MatFields for Rock {
    fn apply(&mut self, f: &MatDoc<'_>, ctx: &mut MatLoadCtx<'_, '_>) -> Result<(), MatError>;  // params/textures/variants/blend
    fn read(&self) -> MatSnapshot;                 // current values, by name (inspector and save-back)
    fn set(&mut self, name: &str, v: &MatValue) -> Result<Changed, MatError>;   // compares before writing
    fn schema() -> &'static MatSchema;             // names, types, range/ui from #[param(range, ui)], variants
}

pub trait SurfaceMaterialAssetExt {
    fn add_surface_material_asset<M: SurfaceMaterial + MatFields + Default>(&mut self) -> &mut Self;
}
app.add_surface_material::<Rock>().add_surface_material_asset::<Rock>();
let rock: Handle<Rock> = asset_server.load("materials/rock.mat.ron");          // typed loader (B8)
let any: Handle<MatFile> = asset_server.load("materials/rock.mat.ron");        // untyped loader
```

- **`MatLoader<M>`** (one per type, `extensions() = &[]`, B8): reads the chain (§2.3), starts from `M::default()`, applies from the oldest ancestor down to the file and returns `M`. Textures via `load_context.load` (handle dependency). If `type` is present and is not `M`, it is an error.
- **`MatFileLoader`** (extension `mat.ron`): returns `MatFile { type_name, chain: Vec<AssetPath>, doc: Arc<str> }` without building the material. Used by the inspector ("open file"), by glTF (§2.7) and by save-back.
- **`SurfaceMaterialRegistry`** (resource, filled by `add_surface_material_asset`): per type name, monomorphized functions `load(&AssetServer, path) -> UntypedHandle`, `insert_mesh_material(&mut EntityWorldMut, UntypedHandle)`, `snapshot(&World, UntypedAssetId) -> MatSnapshot`, `set(&mut World, id, name, MatValue)`. It is the type-erased interface that the inspector, glTF and `DynamicSurfaceMaterial` all use alike.
- **Criterion for prism-sjr.1 ("identical to one created in code"):** a `Rock` from `rock.mat.ron` and the same `Rock` built in Rust have equal `bind_group_data()`, equal `params` uniform bytes (`__prism_bindings().params`), the same texture `AssetPath`s and an equal **`Exact` differential golden** (`assert_images_match(.., Tolerance::Exact)`).

### 2.3 Inheritance (`parent`) and cycles

- The loader reads the parent with `load_context.read_asset_bytes(parent)`, parses the same format and walks up to the root, keeping a `Vec<AssetPath>` of the chain. A repeated path is `MatError::Cycle { chain: "a.mat.ron → b.mat.ron → a.mat.ron" }` (the asset fails with `AssetLoadFailedEvent`; the inspector and the overlay show it). Maximum depth: 16.
- Each `read_asset_bytes` becomes a `loader_dependency` (B6): editing `rock.mat.ron` with the watcher enabled reloads `rock_mossy.mat.ron`.
- `type` comes from the first file in the chain that declares it; children and parents with a different `type` is an error.
- **Instances share a pipeline when the variants match:** this is the natural behavior (key = `bind_group_data`). Test: `rock_mossy` does not create a new pipeline (pipeline counter, §6.2).

### 2.4 `DynamicSurfaceMaterial`

A material with no Rust type, for materials defined only by a file, by the inspector and, in Phase 6, by the shader graph.

```ron
// assets/materials/lava.mat.ron
(
    shader: "materials/lava.wesl",       // instead of `type`
    model: Lit, blend: Opaque, cull: Back,
    params: ( flow_speed: 2.0, tint: Rgba(1.0, 0.3, 0.05, 1.0), uv_scale: (4.0, 4.0), steps: U32(8) ),
    textures: ( noise: "textures/noise.ktx2" ),
    variants: ( hot: true ),
    ui: ( flow_speed: Range(0.0, 8.0) ),  // optional: inspector metadata
)
```

```rust
pub struct DynamicSurfaceDef {           // the "definition": becomes the layout and the generated module
    pub name: String, pub shader: Handle<Shader>, pub info: SurfaceMaterialInfo,
    pub params: Vec<ParamDecl>, pub textures: Vec<TextureDecl>, pub variants: Vec<VariantDecl>,
}
#[derive(Asset, TypePath, Clone)]
pub struct DynamicSurfaceMaterial { def: Arc<DynamicSurfaceDef>, values: ParamValues, textures: Vec<Option<Handle<Image>>>, variants: VariantValues }
impl DynamicSurfaceMaterial {
    pub fn set(&mut self, name: &str, v: impl Into<MatValue>) -> Result<Changed, MatError>;   // type checked against the def
    pub fn get(&self, name: &str) -> Option<MatValue>;
    pub fn set_texture(&mut self, name: &str, h: Option<Handle<Image>>) -> Result<(), MatError>;
    pub fn set_variant(&mut self, name: &str, v: impl Into<MatValue>) -> Result<Changed, MatError>;
}
#[derive(Component)] pub struct DynamicMaterial3d(pub Handle<DynamicSurfaceMaterial>);
```

- **Param types:** inferred from the literal (`2.0` → `f32`, 2–4 tuple → `vecN<f32>`, `Rgba/Srgba/Hex` → linear `vec4<f32>` color); explicit integers `U32(..)`/`I32(..)` (a bare `8` would be ambiguous). The parent can declare and the child only override values; changing a param's type in the child is an error.
- **Codegen:** the same generation as the derive (`prism_material::codegen`) from the `DynamicSurfaceDef`: module `prism_generated::<name>` with `struct <Name>Params`, `@binding(0)` uniform bindings, consecutive textures/samplers and the `forward`/`prepass`/`vertex` templates with the user module. The user module imports `prism_generated::lava` just as in the typed case.
- **Backend (B4):** type-erased path, like `manual_material`, in `prism_bevy_compat::dynamic_material`: `impl ErasedRenderAsset for DynamicSurfaceMaterial` builds `MaterialProperties` **per asset** (the def's layout, the def's shaders, main/prepass/shadow/deferred draw functions copied from `MaterialPlugin<M>`'s `prepare_asset` in `bevy_pbr/material.rs:1673-1790`, Bevy's `base_specialize`/`prepass_specialize` and Prism's `user_specialize`, which applies Phase 3 §3.6). Key: `ErasedMaterialKey::new(DynKey { def_id: u64 /* hash of the def */, variants: u64, state })`. Extraction into `RenderMaterialInstances` and dirty specializations as in the example (`DirtySpecializationSystems::{CheckForChanges, CheckForRemovals}`).
- **v0.4 limits:** no `#[storage]`, `#[storage_texture]`, `#[instance]` or `globals(..)` in the dynamic material (they come in a v1.x). Non-bindless.
- **Layout change** (param/texture added or removed in the file) = new def (different `def_id`): module regenerated, new layout, new bind group, re-specialize. This is the "layout" row of hot reload (§3.1).
- **Risks:** porting `MaterialPlugin<M>`'s `prepare_asset` (~200 lines in compat, fragile against Bevy changes; R2). Spike **P4a** opens wave 1 (§7).
- **Criterion:** the same `rock.wesl` as a `DynamicSurfaceMaterial` (def with the same params) = typed `Rock`, `Exact` golden, in forward, prepass, shadow and deferred; `set("moss_amount", 0.9)` at runtime changes the pixels without creating a pipeline; two dynamic materials with different layouts in the same frame.

### 2.5 Save-back (preserving formatting)

`prism_asset::ron_doc` (spike S1, no new dependency beyond the `ron 0.12.3` that Bevy already uses):

```rust
pub struct MatDocEdit { src: String }
impl MatDocEdit {
    pub fn parse(src: &str) -> Result<Self, MatError>;
    pub fn set(&mut self, section: Section /* Params|Textures|Variants|Root */, name: &str, value_ron: &str) -> Result<(), MatError>;
    pub fn remove(&mut self, section: Section, name: &str) -> Result<(), MatError>;   // "go back to inheriting from the parent"
    pub fn text(&self) -> &str;
}
pub fn save_material(world: &mut World, id: UntypedAssetId) -> Result<SaveReport, MatError>;
```

- `set` replaces **only** the value's `RawValue::trim()` span; if the key does not exist, it inserts `name: value,` after the section's last field, with that field's indentation; if the section does not exist, it inserts `section: ( name: value ),` before the final `)`. After every edit, a reparse is mandatory (failure = nothing is written).
- **What gets saved:** only the fields whose value differs from the **parent's** effective value (or from `Default`, with no parent). A field equal to the inherited one that is already in the file stays there (it does not erase user intent); `remove` is explicit in the inspector.
- **Writing:** path resolved by the `AssetServer` (`Default` file source); writes to `<file>.tmp` and renames. With hot reload enabled, the save itself triggers a reload: Prism keeps the hash of the saved text and ignores the `Modified` that brings it back, so as not to lose edits made in between.
- **Criterion for prism-sjr.6:** (a) round-trip without edits = identical bytes; (b) editing a value changes exactly one line; (c) comments (`//`, `/* */`) and field order preserved; (d) inserting a new field adds one line; (e) the saved file, reloaded = the edited material (`Exact` golden).

### 2.6 `.kernel.ron` (`ComputeJob` presets)

```ron
// assets/jobs/erosion.kernel.ron
(
    kernel: "shaders/erosion.wesl#erode",
    set: ( rate: 0.3, iterations: U32(50), rain: (0.01, 0.0) ),
    bind: ( heights: "terrain.heights", water: "terrain.water" ),   // names of resources registered in code
    defs: ( HIGH_QUALITY: true ),
    dispatch: PerElement("terrain.heights"),    // or Threads(1024, 1024, 1), PerPixel("img")
    run: Every(Frame),                          // Once, Manual, OnChange
    stage: FrameStart, scope: Global,
)
```

- `KernelPresetLoader` produces `KernelPreset` (asset); `commands.spawn(KernelPresetJob(asset_server.load("jobs/erosion.kernel.ron")))` creates and updates the `ComputeJob` (level 1, `prism_compute/src/dynamic.rs:338-450`) with `.set`/`.bind`/`.shader_def` by name. The `bind` names come from a `GpuResourceNames` (new resource: `names.insert("terrain.heights", &buffer)`).
- Hot reload: changing `set` = values only (no pipeline); changing `defs` = new pipeline; changing `kernel` = a different shader. Name errors become a `ShaderError` with "did you mean", as in `ComputeJob`.
- **Criterion for prism-sjr.7:** a test erosion kernel (`prism_asset/tests/assets/erosion.wesl`, 1 step of simplified hydraulic erosion on a 64×64 heightmap) configured by the `.kernel.ron` = the same job built in code (final buffer bit for bit), and editing `rate` in the file changes the result on the frame after the reload. The bead cited a "§10.5" that does not exist in the proposal; the reference is now this section.

### 2.7 glTF remapping

```rust
app.add_gltf_material_remap(GltfRemap::new()
    .by_name("rock*", MaterialRef::of::<Rock>("materials/rock.mat.ron").texture_from_gltf("albedo", GltfTex::BaseColor))
    .by_extras("prism_material", |value| MaterialRef::path(value))       // extras: { "prism_material": "materials/x.mat.ron" }
    .file("gltf_material_map.ron"));                                       // rules in a file (hot reload)
```

```ron
// gltf_material_map.ron
( rules: [
    ( name: "rock*", material: "materials/rock.mat.ron", textures: ( albedo: BaseColor ) ),
    ( extras_key: "prism_material" ),
] )
```

- **How it works (B11, public API only):** a system in `PostUpdate` (after scene spawning) queries `(Entity, &MeshMaterial3d<StandardMaterial>, Option<&GltfMaterialName>, Option<&GltfMaterialExtras>)` with `Added<MeshMaterial3d<StandardMaterial>>`; the handle's path (`AssetServer::get_path`) with a label ending in `/std` identifies the glTF material (`GltfAssetLabel::Material`) and gives the `Handle<GltfMaterial>` (the label without `/std`). The first matching rule produces a `MaterialRef` (type + path + textures taken from the `GltfMaterial`: `base_color_texture`, `normal_map_texture`, `metallic_roughness_texture`, `occlusion_texture`, `emissive_texture`).
- **Derived material:** with glTF textures, Prism creates a new asset = the `.mat.ron` material + the textures, one per `(AssetId<GltfMaterial>, rule)` pair, cached (all instances in the scene share it). Without glTF textures, it uses the `.mat.ron` handle directly.
- **Swap:** the entity keeps the `/std` (visible fallback) until the Prism material is `LoadedWithDependencies`; then `insert_mesh_material` (registry, §2.2) and removes the `MeshMaterial3d<StandardMaterial>`. With no matching rule: the `/std` stays (it is the proposal's fallback). Requires `PbrPlugin { gltf_enable_standard_materials: true }` (default); with `false`, Prism warns once.
- `gltf_material_map.ron` is an asset: with hot reload, it reapplies the rules to all entities marked `GltfRemapped`.
- **Why not a `GltfExtensionHandler`:** the hooks are synchronous (the `.mat.ron`'s `type` cannot be read, nor the asset awaited), the `/std` is created anyway by `bevy_pbr`'s handler, and the post-processing has the `World` for user closures. The handler remains a future option in compat (`prism_bevy_compat::gltf`) if the material needs to be swapped **before** the first frame.
- **Criterion for prism-sjr.4:** a test `assets/models/rocks.glb` (3 primitives, materials `rock_a`, `rock_b`, `grass`) loaded: `rock_*` become `Rock` (with the glTF albedo), `grass` stays `StandardMaterial`; golden against the same scene built in code with `Rock`; the control without the rule must differ.

## 3. Workflow: hot reload and pre-warm

### 3.1 The table from proposal §10.4, with the actual mechanism

| Change | Detection | Path | Cost (Mac, B1) | Test (wave 2, harness §6.1) |
|---|---|---|---|---|
| **Parameter** (`.mat.ron` or `set` in the inspector) | `.mat.ron` reload → `AssetEvent<M>::Modified`; or `AssetMut` with compare-before-write | Bevy re-prepares the material (new bind group, uniform re-uploaded); the key does not change | no new pipeline | `hot_param`: pixels change; pipeline counter `+0`; `set` with the same value does not emit `Modified` |
| **Texture** (path in the `.mat.ron`) | same | new handle → re-prepare → rebind | no new pipeline | `hot_texture_path`: pixels = golden of the new texture; `+0` pipelines |
| **Texture** (image file content) | `AssetEvent<Image>::Modified` | Prism touches (`into_inner`, B9) the materials in the image → materials index (built by `MatLoader` and the registry) to rebuild the bind group (B10) | no new pipeline | `hot_texture_content` + a **control** without the touch (it must show the old image; if it does not, the touch goes away and B10 is corrected in this doc) |
| **Variant** | same (`variants` in the file or `set_variant`) | new `bind_group_data` → specialize → cached pipeline if already seen | 1st time: synchronous compilation; afterwards: `+0` | `hot_variant`: 1st swap `+N` (N = the material's passes), back `+0` |
| **`.wesl` body** (user module) | watcher → `AssetEvent<Shader>::Modified` | the **gate** (§3.2) validates the composition of every Prism pipeline that includes the module; valid → Bevy recompiles in place; invalid → rollback, error in the inspector/overlay | hitch = compilation of the affected pipelines | `hot_body_valid` (pixels change), `hot_body_invalid` (pixels do **not** change, 1 error with file:line, no frame without a draw) |
| **Layout / bindings** | dynamic: `.mat.ron` with a new param/texture; dynamic kernel: new reflection of the `.wesl` | dynamic: new def (§2.4) → `prism_generated::<name>` regenerated, layout, bind groups, re-specialize, revalidation; kernel: the `ComputeJob` re-resolves (layout from reflection) | new pipelines | `hot_layout_dynamic` (added param shows up in `schema()` and in the pixels), `hot_layout_kernel` (new binding resolved by name) |
| **Changed import** | `AssetEvent<Shader>::Modified` of the imported module | the `ShaderCache` re-queues only the dependents (B2); the gate validates the Prism dependents | hitch only for the dependents | `hot_import`: material A (imports `common`) changes, material B (does not import it) keeps the same pipeline id and `Ok` state |

Notes:
- **Typed vs. dynamic:** in a typed material, "layout" only changes by recompiling the Rust; the row above applies to the dynamic material and to `ComputeJob`.
- **`parent`:** editing the parent reloads the children (B6); test `hot_parent`.
- **Typed kernels:** the kernel's shader is a Bevy `Shader`; the gate applies the same way and the `PipelineCache` re-queues the compute pipeline (Prism's `queue_compute_pipeline`, B2).

### 3.2 Validation gate with rollback

- `prism_shader::watch::ShaderWatch` (which already composes and reflects per `(shader, defs)`, `prism_shader/src/watch.rs`) gains `ShaderGate`: for each `Shader` that belongs to the import closure of some Prism material/kernel, it keeps the **last good source**.
- System `gate_shader_changes` in `PostUpdate`, after `AssetEventSystems` and before extract: for each `AssetEvent<Shader>::Modified { id }` in the closure, it recomposes on the CPU (`prism_bevy_compat::shader::compose`, the same composition as the `ShaderCache`) **all** the dependent Prism pipelines, with the defs of every variant seen so far, and validates in naga + `validate_user_module` (bindings and fields, Phase 3 v0.3.2). Cost: milliseconds per variant, only when a shader changes.
- **Invalid:** `Assets<Shader>::insert(id, last_good)` in the same frame. Bevy's extract sees two `Modified` and reads the final value, which is the good one (`pipeline_cache.rs:947-990` clones from `Assets` on the event). The error goes to `ShaderError` with file:line (Phase 1 diagnostics). Cost: one recompile of the old one (on the Mac, a hitch; no frame without a draw).
- **Valid:** it becomes the new "last good".
- Spike S3(c) shows what the gate prevents: without it, the material disappears in every frame.

### 3.3 Platforms with asynchronous compilation (outside v0.4)

On Linux/Windows the new pipeline stays `Creating` and the draw is skipped (B1). A "hold" is feasible through compat (B5): versioned shaders (a new asset per version, instead of changing the same id, so the old pipeline stays `Ok`) + an epoch field in the key + a system between `RenderSystems::Specialize` and `QueueMeshes` that keeps the old id in the three specialization caches and marks the entity in `DirtySpecializations.changed_renderables` until the new one is `Ok`. It cannot be tested on a macOS machine (the `cfg` forces synchronous), so it goes into a Phase 5 bead. v0.4 documents the behavior.

### 3.4 Pre-warm and `prism_pipelines.ron`

```rust
app.insert_resource(PipelineRecord::file("prism_pipelines.ron"));       // record and read back
commands.prewarm(&[rock.untyped(), lava.untyped()]);                    // on demand (loading screen)
```

```ron
// prism_pipelines.ron (generated; versioned by the game)
( bevy: "0.20.1", prism: "0.4.0", adapter: "apple-m4-pro-metal",
  entries: [ ( material: "game::Rock", key: "…hash…", variants: ( triplanar: true, quality: High ),
               mesh_key: 0x0000_0402_0000_1003, vertex_layout: [Position, Normal, Uv0, Tangent], pass: Main ) ] )
```

- **Recording:** the generated `specialize` (which receives `MaterialPipelineKey { mesh_key, bind_group_data }` and the vertex layout) records the tuple in a global `Mutex`; passes inferred from the prepass/shadow/deferred bits of `mesh_key`. On `AppExit`, or with `PipelineRecord::save()`, it writes the file. Entries from another Bevy/Prism version or from another adapter are discarded on read.
- **Replay (B3):** `prism_bevy_compat::prewarm` rebuilds `ErasedMaterialPipelineKey { type_id, mesh_key, material_key }` (the `material_key` from the asset's `PreparedMaterial`) and the `MeshVertexBufferLayoutRef` (via `MeshVertexBufferLayouts` with the recorded attributes) and calls Bevy's `base_specialize`/`prepass_specialize` (`bevy_pbr/material.rs:1545-1600`). Since the result goes into the **same** `SpecializedMeshPipelines`, the first real appearance finds the id ready. `commands.prewarm(handles)` does the same for all entries whose material is one of the handles (or, without a file, for the current views × layouts of the meshes already seen with that material).
- **Metric (B1):** on the Mac, "no hitch" = the frame of the first appearance of a pre-warmed material ≤ 1.5 × the median of the previous 30 frames; without pre-warm, that same frame exceeds it (control). On asynchronous platforms: 0 frames without a draw (not testable here).
- **Criterion for prism-sjr.8:** test `prewarm_no_hitch` (headless): 3 materials × 2 variants recorded in one run; in the second run, with the file, spawning the materials after 60 frames does not create a new pipeline (counter `+0`) and does not exceed the hitch metric.

## 4. Shader debugging (`prism_debug`)

### 4.1 The `debug` feature, binding and defs

- With the `debug` feature, the derive adds to the shadow struct `#[storage(127, visibility(fragment))] __prism_debug: Handle<ShaderBuffer>` (fixed handle, `prism_debug::debug_buffer_handle()`) and a hidden `debug_id: u32` in the `params` uniform (a stable id per material asset, assigned by `prism_debug`). Visibility **fragment only**: storage writes in the vertex stage require `VERTEX_WRITABLE_STORAGE`. R5 (`check_stage_limits`) counts this storage buffer in the fragment stage and, if the limit is exceeded, says "disable the `debug` feature or reduce the `#[storage]`s".
- **Debug variant:** the material key gains `debug: DebugKey { on: bool, view_mode: u8 }`, read in `bind_group_data()` from a global `AtomicU32` (`prism_debug::DEBUG_STATE`). Enabling the inspector or switching modes updates the atomic and touches the assets of all Prism materials (`into_inner`, B9): Bevy re-specializes once (a hitch on the Mac; pre-warm can cover it).
- `specialize` sets `PRISM_DEBUG`, `PRISM_DEBUG_GROUP = 3`, `PRISM_DEBUG_BINDING = 127` and `PRISM_DEBUG_VIEW = n` **only in the fragment defs** of the main pass. In vertex, prepass and shadow, `bevy_prism::debug` compiles as a no-op.
- **Kernels:** with debug enabled for the job, the pipeline layout gains `@group(3) @binding(0)` (groups 0 and 1 belong to the kernel and the views, `prism_compute/src/kernel.rs:33-39`), with the same defs (`PRISM_DEBUG_GROUP = 3`, `PRISM_DEBUG_BINDING = 0`). One new pipeline key per job in debug.
- Without the feature: no binding, no def, the `bevy_prism::debug` module remains importable and everything is a no-op (user code does not change between debug and release).

### 4.2 The `bevy_prism::debug` WESL API

```wesl
import bevy_prism::debug;

// fragment (inside surface()): the template calls debug::begin_fragment(frag_coord, viewport) beforehand
if debug::is_selected() {                     // the inspector's pixel (var<private> set by the template; spike S2)
    debug::watch_vec3(0u, n);
    debug::watch_f32(1u, roughness);
}

// compute: the kernel marks its own thread
@compute @workgroup_size(64) fn step(@builtin(global_invocation_id) gid: vec3<u32>) {
    if debug::select_thread(gid) {            // compares with the chosen thread and stores it in a var<private>
        debug::watch_vec4(0u, b.velocity);
    }
    debug::watch_f32(1u, d);                  // also works outside the if: only writes on the chosen thread
}
```

```rust
commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]));        // slot names in the inspector/log
commands.insert_resource(DebugSelection::Thread { job, gid: UVec3::new(10, 0, 0) });
commands.insert_resource(DebugSelection::Pixel { camera, pos: UVec2::new(640, 360) });
```

`DebugBuffer` (WGSL, one per app, 8 KB): `header { selected: vec2<u32>, viewport: vec4<f32>, thread: vec3<u32>, job: u32, enabled: u32, frame: u32, nan_count: atomic<u32>, nan_first: atomic<u32>, count: atomic<u32> }`, `watch: array<WatchSlot, 16>` (`{ kind: u32, value: vec4<f32> }`) and `records: array<PixelRecord, 16>`. The CPU rewrites the header and zeroes the atomics every frame (as in spike S3) and reads the buffer through Prism's readback (`prism_gpu::readback`, recovery-tolerant). The values show up in the inspector and, with `DebugWatch::log()`, in the log on every new read.

### 4.3 Pixel inspector (the riskiest item)

- **Where it writes:** in the `fragment.wesl.in` template (Phase 3, §3.2), under `@if(PRISM_DEBUG)`, after `apply_pbr_lighting` and `main_pass_post_lighting_processing`: `debug::record_pixel(in.position, sin, s, pbr_input, lit, out.color)`. Available there are `SurfaceInput` (`sin`), `Surface` (`s`), the already-built `PbrInput` (`N`, `V`, occlusions) and the color before/after post-processing.
- **Selection:** `begin_fragment` compares `vec2<u32>(in.position.xy)` with `header.selected` **and** the view's viewport (`mesh_view_bindings::view.viewport`) with `header.viewport`, so as not to mix cameras in split screen. The cursor becomes a physical pixel of the camera's target (`Camera::viewport_to_*`, window scale).
- **Multiple fragments (spike S3):** each selected fragment does `atomicAdd(count)` and writes a `PixelRecord` (up to 16): `debug_id`, `pass`, `frag_coord`, `is_front`, `SurfaceInput` (13 fields), `Surface` (19 fields), `N`, `V`, `diffuse_occlusion`, `lit`, `out`. The CPU sorts by `frag_coord.z` and marks as **visible** the opaque one with the largest z (reversed Z); transparent ones and OIT appear in a list, with their depth order. The spike showed that the hidden fragment is also written (no early-Z with side effects): this becomes overdraw information, not an error.
- **Deferred:** the G-buffer fragment (same template with `PREPASS_PIPELINE`) writes `SurfaceInput`/`Surface`; lighting happens in Bevy's lighting pass, which Prism does not instrument → `lit = n/a (deferred)`. To see the lighting of a deferred material, the inspector offers forcing `Forward` on that camera (`DefaultOpaqueRendererMethod`).
- **Instanced path (`GpuInstances`):** the same template with `PRISM_GPU_INSTANCES`; `SurfaceInput.instance_index` identifies the blade.
- **Does not cover:** non-Prism materials (`StandardMaterial`: they show up as "fragment without a record"; `bevy_picking`'s CPU picking gives the entity).
- **Criterion for prism-sjr.10:** GPU test `pixel_inspector_fields`: a sphere with a known `Rock`; the center pixel's record has `base_color`/`roughness`/`normal` equal to the values set (error ≤ 1e-5), `world_position` equal to the ray–sphere intersection on the CPU (≤ 1e-3), two overlapping quads give 2 records and the visible one is the one with the largest z; with the feature disabled, the material's shader does not have binding 127 (reflection).

### 4.4 Compute thread inspector

- **Selection:** `DebugSelection::Thread { job, gid }`; only the chosen job runs the debug variant (§4.1). For `#[view]`/`PerView` jobs, the selection also stores the view slot.
- **"Bindings read" without instrumenting the shader:** through the kernel's reflection (Phase 1), the inspector knows every `var<storage>` and the element type (`GpuLayout`). For the chosen `gid`, it reads element `linear(gid)` of each array (range readback, `Readback::buffer_range`) **before** (previous frame) and **after** the dispatch, and shows it struct-aware (`GpuType` fields). Works with any kernel; the default "linear" is `gid.x + gid.y * dispatch.x * wg.x + …`, overridable via `DebugWatch::index(|gid| ..)`.
- **Internal values:** `debug::watch_*` as in §4.2.
- **Criterion for prism-sjr.11:** test `thread_inspector_boids`: 1k boids; choosing thread 10 shows `boids[10]` before and after equal to the full readback, and both `watch`es match the same thread's computation on the CPU (≤ 1e-5).

### 4.5 View modes and NaN/Inf detector

| Mode (`PRISM_DEBUG_VIEW`) | Output (Prism materials only; everything else draws normally) |
|---|---|
| 0 `Lit` | normal |
| 1 `BaseColor`, 2 `Normal` (world, `N*0.5+0.5`), 3 `Roughness`, 4 `Metallic`, 5 `Occlusion`, 6 `Emissive`, 7 `Alpha` | the `Surface` channel, unlit |
| 8 `MaterialId`, 9 `VariantId` | color by hash of the `debug_id` / of the variant key |
| 10 `Overdraw` | `specialize` switches the main pass blend to additive (0.1 per fragment) and the depth compare to `Always` |
| 11 `NanInf` | magenta where some `Surface` field, the lit color or the output has NaN/Inf; everything else in gray |
| 12 `Complexity` | color by the size of the variant's composed WGSL (static, from reflection), not by GPU time |
| `Depth`, `MotionVectors`, `Deferred*` | delegated to `bevy_dev_tools`'s `RenderDebugOverlay` (B14), enabled via compat |

- **Reliable NaN/Inf:** `(bitcast<u32>(x) & 0x7f800000u) == 0x7f800000u` per component (does not rely on `x != x`, which the compiler may fold). In mode 11, besides the color: `atomicAdd(nan_count)` and `atomicMin(nan_first, (y << 16) | x)`. The CPU shows "N pixels with NaN, first at (x, y), material `debug_id`" and the inspector can select that pixel directly in the pixel inspector (this is the demo script, §7, wave 5).
- **Buffers:** the Buffers panel looks for NaN/Inf in the readback's `f32`s (CPU).
- Default keys: `F5` cycles the modes, `F6` enables the detector, `F7` selects the first NaN; all also via `InspectorCommand`.
- **Criterion for prism-sjr.12:** goldens per mode in the `SpheresRow` scene (modes 1–9 and 11); `NanInf` with a material that produces NaN in a known quadrant: `nan_count` = number of pixels in the quadrant (±1 border row) and `nan_first` at the expected corner; without NaN, `nan_count = 0`.

### 4.6 GPU errors and attribution

- **Sources:** (1) Prism's `ShaderError` (gate, reflection, binding validation: file:line:column); (2) pipelines in `CachedPipelineState::Err` (scanning `PipelineCache::pipelines()` only when the `ShaderWatch` changes generation; label → owner); (3) `RenderError` from the `RenderErrorHandler` (B12).
- **Labels:** every Prism pipeline carries `prism_material_<name>_<pass>` (the generated `specialize` sets `descriptor.label`) or `prism_kernel_<name>` (already exists); compute passes and dispatches already have debug groups (`prism_compute/src/render.rs:12`). The `prism_error_handler` wrapper (`prism_gpu/src/recovery.rs:190`) looks for `prism_(material|kernel|job)_[a-z0-9_]+` in the `description` and attributes it; whatever does not match becomes "Bevy error/no owner".
- **Quarantine (only with `debug`):** a `Validation` attributed to a job puts `Paused` + `JobStatus::Error("quarantine: …")` on the job and the handler returns `Ignore`; one attributed to a material swaps the entities' material for an error material (magenta checkerboard, Unlit) until its next hot reload. Without attribution, the policy stays Phase 2's (recover). This avoids the "strobing" that Bevy itself warns about (`error_handler.rs:20-40`).
- **Why not error scopes:** they are per thread (wgpu 30) and encoder errors only show up at `finish` of Bevy's encoder (B12). They are used only where Prism creates and validates on the same thread (which is already what the `PipelineCache` does with the shader module).
- **Unverified:** the exact format of wgpu 30's `description` with the labels. The wave 4 test triggers a real `Validation` (dispatch with `workgroups.x > max_compute_workgroups_per_dimension` on a test kernel) and checks the attribution.

## 5. Inspector

### 5.1 `prism_inspector_core` (no UI, queryable by tests)

```rust
pub struct InspectorCorePlugin;          // registers the model; no UI, no Feathers
#[derive(SystemParam)]
pub struct Inspector<'w, 's> { /* model reading */ }
impl Inspector<'_, '_> {
    pub fn materials(&self) -> impl Iterator<Item = MaterialEntry> + '_;    // typed (registry §2.2) and dynamic
    pub fn jobs(&self) -> impl Iterator<Item = JobEntry> + '_;              // state, scope, stage, timings, pause, error
    pub fn buffers(&self) -> impl Iterator<Item = BufferEntry> + '_;        // name, GpuLayout, len, consumers
    pub fn textures(&self) -> impl Iterator<Item = TextureEntry> + '_;
    pub fn graph(&self) -> &GraphSnapshot;                                   // nodes, edges, generated systems, final order
    pub fn errors(&self) -> impl Iterator<Item = ErrorEntry> + '_;          // origin (material/job/kernel/asset), file:line, count
    pub fn pixel(&self) -> Option<&PixelReport>;  pub fn thread(&self) -> Option<&ThreadReport>;
    pub fn nan(&self) -> Option<&NanReport>;
}
#[derive(Message, Clone)]
pub enum InspectorCommand {              // the UI and the tests use the same path
    SetParam { material: UntypedAssetId, name: String, value: MatValue },
    SetVariant { .. }, SetTexture { .. }, ResetParam { .. }, Save { material: UntypedAssetId },
    PauseJob(Entity), ResumeJob(Entity), StepFrame, SelectPixel { camera: Entity, pos: UVec2 },
    SelectThread { job: Entity, gid: UVec3 }, ViewMode(DebugView), NanDetector(bool), SelectFirstNan,
    ReadBuffer { buffer: BufferId, range: Range<u64> }, ReadTexel { image: AssetId<Image>, pos: UVec2, mip: u32, layer: u32 },
    OpenInEditor { file: PathBuf, line: u32, col: u32 },
}
pub struct MaterialEntry { pub id: UntypedAssetId, pub type_name: &'static str, pub name: String, pub path: Option<AssetPath<'static>>,
    pub params: Vec<ParamInfo>, pub textures: Vec<TextureInfo>, pub variants: Vec<VariantInfo>, pub pipelines: Vec<PipelineInfo>, pub unsaved: bool }
pub struct ParamInfo { pub name: String, pub ty: MatType, pub value: MatValue, pub range: Option<(f64, f64)>, pub ui: UiHint, pub source: ValueSource /* File | Inherited(path) | Default */ }
```

- `PauseJob`/`StepFrame`: use the `Paused` component that already exists (`prism_compute/src/job.rs`; the graph filters `Without<Paused>`, `graph.rs:59`); `StepFrame` removes `Paused` for one frame from the jobs paused by the inspector.
- `OpenInEditor`: `$PRISM_EDITOR` (default: `code -g {file}:{line}:{col}`), via `std::process::Command`.
- The model is updated in `Last` only when the inspector is enabled (`InspectorEnabled`) or a test asks for it (`Inspector::refresh_now`).
- **Criterion for prism-sjr.13:** `inspector_core_*` tests with no UI and no window: materials/jobs/buffers/graph/errors of the reduced `grass` scenario; `SetParam` changes the pixels; `Save` writes the file (§2.5); an injected shader error shows up with file:line.

### 5.2 Feathers: what exists and what Prism builds

| Need | Feathers 0.20.1 (B13) | Prism builds (`prism_inspector::widgets`) |
|---|---|---|
| `f32` parameter with a range | `FeathersSlider { min, max }` | — |
| `f32`/`u32`/`i32` without a range | `FeathersNumberInput` (+ `HardLimit`, `NumberInputPrecision`) | — |
| `vec2/3/4` | — | `vec_input`: a row of N `FeathersNumberInput` labeled x/y/z/w |
| Color | `FeathersColorInput` (+ plane/slider/wheel) | — |
| bool / enum variant | `FeathersCheckbox`, `FeathersToggleSwitch` / `FeathersSelect` | — |
| Texture (path) | `FeathersTextInput` | thumbnail (`ImageNode`) |
| Lists of materials/jobs/errors | `FeathersListView` (instantiates all rows) | fine up to ~500 rows; above that, `virtual_list` |
| Buffer table (100k+ elements) | — | `virtual_table`: fixed row height, only visible rows spawned, columns from the `GpuLayout` fields |
| Tree (nested structs) | `FeathersDisclosureToggle` + `group` | `tree` by composition |
| Panel tabs | unstyled `bevy_ui_widgets::{TabList, Tab}` | `tabs` with the theme tokens |
| Chart (timings, histogram) | — (dev_tools' `frame_time_graph` is specific) | `plot`: `UiMaterial` with samples in a storage buffer (lines and bars) |
| Texture viewer | `ImageNode` (bevy_ui) | `texture_view`: `UiMaterial` with channel, mip (`textureSampleLevel`), layer/3D slice and exposure; value under the cursor via `ReadTexel` |
| Material preview | `ViewportNode` (bevy_ui) | its own camera on a dedicated `RenderLayers` + `PreviewScene::Sphere` (the golden scene) |
| Graph (DAG) | — | read-only `graph_view`: layers by topological sort, boxes = nodes, lines via `UiMaterial`; simple pan/zoom. Basis for the Phase 6 editor (prism-c9z.7) |
| Monospaced text (errors) | embedded `FiraMono` font | — |
| Error overlay | — | §5.4 |

### 5.3 Panels (`prism_inspector`)

| Panel | Content | Commands |
|---|---|---|
| Materials | list (typed + dynamic, with path and "unsaved"); params with a widget per `MatType`/`UiHint` and origin (file/inherited/default, with "go back to inheriting"); textures; variants; pipelines (passes, state); preview; **Save** | `SetParam`, `SetVariant`, `SetTexture`, `ResetParam`, `Save` |
| Compute | jobs and sequences: state, scope (global/per view), stage, timings (average and chart), pause, frame step, errors | `PauseJob`, `ResumeJob`, `StepFrame`, `SelectThread` |
| Buffers | struct-aware table (`GpuLayout`), histogram of a field, NaN/Inf, range | `ReadBuffer` |
| Textures | channels, mip, slice/layer, exposure, value under the cursor | `ReadTexel` |
| Graph | `prism_graph` DAG → generated systems and final order (the `GraphSnapshot`) | — |
| Errors | shader errors (clickable file:line) and GPU errors, with owner and count; "quarantine" button | `OpenInEditor` |
| Debug (bar) | view modes, NaN, pixel selection by click (ignores clicks over the UI), pixel/thread report | `ViewMode`, `NanDetector`, `SelectFirstNan`, `SelectPixel` |

`F12` shows/hides. The UI is an entity tree updated from the model (§5.1) with `Changed` and does not read the render world.

### 5.4 In-game error overlay

Without the inspector open: a stack of up to 5 notices in the top-left corner (Feathers tokens, no keyboard focus), with owner ("material `rock`", "job `grass_cull`"), short message and count; disappears 10 s after the last one. A click opens the Errors panel. Lives in `prism_inspector` (feature `inspector`); with only `debug`, the same errors go to the log. **Criterion for prism-sjr.15:** saving an invalid `.wesl` with `grass` running shows the notice with file:line, the grass stays visible (gate, §3.2) and the app does not close.

## 6. Tests

### 6.1 Hot reload harness (`prism_test`)

```rust
let mut gpu = GpuTestContext::with_config(GpuTestConfig { hot_reload: true, ..default() })?;
let fs = gpu.hot_assets();                     // HotAssets { dir: Dir, sender: Sender<AssetSourceEvent> }
fs.write("materials/rock.mat.ron", SRC);       // inserts into the in-memory Dir
fs.modify("materials/rock.wesl", NEW_SRC);     // writes and sends AssetSourceEvent::ModifiedAsset (B7)
gpu.update_until(|w| ..);
```

`Default` source = `MemoryAssetReader` + fake watcher, as in `bevy_asset/lib.rs:2590-2625`; the embedded modules (`embedded://`) stay in the `embedded` source. It is the same path as the real watcher (`queue_ancestors` included), without `notify`.

### 6.2 Pipeline and state counter

`prism_bevy_compat::pipelines::snapshot(render_world) -> PipelineSnapshot { by_label: Vec<(String, State)> }` over `PipelineCache::pipelines()` (B3). `+N`/`+0` assertions by label prefix (`prism_material_rock_`), and "same id, `Ok` state" for the import test.

### 6.3 UI script (examples)

The examples with `PRISM_EXIT_AFTER` gain `PRISM_INSPECTOR_CHECK=1`: the script opens each panel, checks that it was populated (counts > 0 from widget queries, as in spike S4), sends `InspectorCommand`s and `ValueChange` events from real widgets, and prints PASS/FAIL. Without a window, the UI part runs headless (S4).

## 7. Implementation waves

Principle (the same as Phase 3): each wave has owners by **crate/file**, so parallel agents do not conflict; shared files (`lib.rs`, `plugin.rs`, `Cargo.toml`) get only one line per owner, merged at the end of the wave. The order follows dependencies and risk: what the code showed to be cheap and shared (RON parser, save-back) comes early; glTF and `.kernel.ron` only depend on the loader and run in parallel with hot reload.

| Wave | Agent | Beads | Files (owner) | Depends on |
|---|---|---|---|---|
| **1** | Spike P4a | prism-sjr.18 | local `spikes/` (not versioned) → result in this doc | — |
| 1 | Format and loader | prism-sjr.1, prism-sjr.2 | `prism_asset/src/{value.rs, doc.rs, loader.rs, registry.rs, chain.rs}`; `prism_macros/src/mat_fields.rs` (+1 line in `surface_material.rs`) | — |
| 1 | Save-back | prism-sjr.6 | `prism_asset/src/{ron_doc.rs, save.rs}` | Format (only `doc.rs`) |
| 1 | Harness | prism-sjr.19 | `prism_test/src/hot.rs`, `prism_bevy_compat/src/pipelines.rs` | — |
| 1 | Dynamic | prism-sjr.3 | `prism_asset/src/dynamic.rs`; `prism_bevy_compat/src/dynamic_material.rs`; `prism_material/src/codegen/` (entry via `DynamicSurfaceDef`) | P4a, Format |
| **2** | Hot reload | prism-sjr.5, prism-sjr.20 | `prism_shader/src/{watch.rs, gate.rs}`; `prism_asset/src/hot.rs` (image → materials index, ignoring its own save); tests `prism_asset/tests/hot_*.rs` | Wave 1 (Harness, Format) |
| 2 | Pre-warm | prism-sjr.8 | `prism_material/src/record.rs` (+ call in the generated `specialize`); `prism_bevy_compat/src/prewarm.rs`; `prism_asset/src/pipelines_file.rs` | Wave 1 (Format) |
| 2 | glTF | prism-sjr.4 | `prism_asset/src/gltf.rs`; `prism_asset/tests/assets/models/rocks.glb` | Wave 1 (Format, registry) |
| 2 | Kernel presets | prism-sjr.7 | `prism_asset/src/kernel_preset.rs`; `prism_compute/src/names.rs` (`GpuResourceNames`) | Wave 1 (Format) |
| **3** | Debug WESL + buffer | prism-sjr.9 | `prism_debug/src/{lib.rs, buffer.rs, wesl/debug.wesl}`; `prism_macros` (binding 127, `debug_id`); `prism_material/src/specialize.rs` (defs only in the fragment, R5) | Wave 2 (gate) |
| 3 | Pixel | prism-sjr.10 | `prism_bevy_compat/src/wesl/templates/fragment.wesl.in` (`@if(PRISM_DEBUG)` block); `prism_debug/src/pixel.rs` | Debug WESL |
| 3 | Thread | prism-sjr.11, prism-aov.44 | `prism_debug/src/thread.rs`; `prism_compute/src/{render.rs, dynamic.rs}` (debug group 3; `RunInShadowViews` for `ComputeJob`) | Debug WESL |
| 3 | Modes and NaN | prism-sjr.12, prism-aov.45 | `prism_debug/src/view_modes.rs`; `prism_bevy_compat/src/debug_overlay.rs` (`RenderDebugOverlay`); `prism_instances/src/surface.rs` + `prism_bevy_compat/src/instanced_material.rs:550` (motion vectors) | Pixel |
| **4** | Core | prism-sjr.13 | `prism_inspector_core/src/*` | Wave 3 |
| 4 | Widgets | prism-sjr.21 | `prism_inspector/src/widgets/*` | — (Feathers only) |
| 4 | Panels | prism-sjr.14, prism-aov.47 | `prism_inspector/src/panels/*`; `bevy_prism/src/example.rs` (presentation camera → `Camera2d` + `ImageNode`, which is also the UI camera) | Core, Widgets |
| 4 | Errors | prism-sjr.15 | `prism_gpu/src/recovery.rs` (attribution, quarantine); `prism_inspector/src/overlay.rs`; `prism_material` (labels `prism_material_*`) | Core |
| **5** | Demo | prism-sjr.16 | `bevy_prism/examples/material_lab.rs` + `assets/{materials, models}/` | Waves 1–4 |
| 5 | Milestone | prism-sjr.17 | `CHANGELOG`, README, `docs/guide/{assets.md, debug.md, inspector.md}`, local tag `v0.4.0` | everything |

### Acceptance criteria per wave

**Wave 1 — Core assets.**
- *P4a (spike, first day):* two `DynamicSurfaceMaterial`s with different layouts (1 param vs 3 params + texture) in the same frame, via the type-erased path, in forward, prepass (normal + SSAO) and shadow; PASS = `Exact` golden against the typed equivalents. If it fails, fallback plan (plan B) recorded in this doc: dynamic as a typed `Material` with a fixed maximum layout (512 B uniform, 4 textures; shaders swapped in `specialize` by `def_id`).
- `mat_typed_equals_code` (sjr.1, §2.2): Key, `params` bytes and `Exact` golden equal. `mat_unknown_field` with "did you mean".
- `mat_parent_chain` + `mat_parent_cycle` (sjr.2): `rock_mossy` inherits and overrides; `+0` pipelines against `rock` (same variants); cycle `a → b → a` gives `AssetLoadFailedEvent` with the chain in the text.
- `ron_doc_*` (sjr.6, §2.5 a–e), including the saved file reloaded = edited material.
- `dynamic_*` (sjr.3, §2.4): `set` at runtime changes pixels without a new pipeline; dynamic = typed `Exact` in all 4 passes.
- Harness (sjr.19): `hot_smoke` (a `.mat.ron` modified through the in-memory source arrives as `Modified` and the parent reloads the child).
- `./scripts/check.sh` green; the 10 examples PASS as in v0.3.2.

**Wave 2 — Workflow.**
- The 8 tests from the §3.1 table (`hot_param`, `hot_texture_path`, `hot_texture_content` + control, `hot_variant`, `hot_body_valid`, `hot_body_invalid`, `hot_layout_dynamic`, `hot_layout_kernel`, `hot_import`) + `hot_parent` (sjr.5, sjr.20).
- `prewarm_no_hitch` with control (sjr.8, §3.4).
- `gltf_remap_by_name` with golden and control; `gltf_remap_extras`; `gltf_map_file_reload` (sjr.4, §2.7).
- `kernel_preset_equals_code` + `kernel_preset_reload` (sjr.7, §2.6).
- The `rock` example gains a documented `--features hot_reload` (manual, needs network access once); otherwise nothing changes in the examples.

**Wave 3 — Shader debugging.**
- `debug_watch_material` and `debug_watch_kernel` (sjr.9): `watch_*` values of a chosen pixel/thread show up in the `Inspector` and in the log (`DebugWatch::log()`); **without the `debug` feature**, the material's reflection has no binding 127 and the kernel's has no `@group(3)`.
- `pixel_inspector_fields` (sjr.10, §4.3), including the instanced case (reduced `grass`) and the deferred one (`lit = n/a`).
- `thread_inspector_boids` (sjr.11, §4.4).
- Mode goldens and `nan_detector_quadrant` (sjr.12, §4.5).
- `compute_job_shadow_views` (aov.44): a `ComputeJob` (reflection) with `#[view]` and `RunInShadowViews` = the same `[camera, cascade, point face, spot]` executions as v0.3.2's `shadow_views` test.
- `instanced_motion_vectors` (aov.45): moving `GpuInstances` = N entities with `MotionVectorPrepass`, differential on `RenderDebugMode::MotionVectors` (≤ 1/255), with a stationary control.
- R5: `storage_limit` updated with the debug binding.

**Wave 4 — Inspector.**
- `inspector_core_*` (sjr.13, §5.1).
- `grass` with `PRISM_EXIT_AFTER=300 PRISM_INSPECTOR_CHECK=1` (sjr.14): the six panels open and are populated (Materials ≥ 2 materials; Compute ≥ 2 jobs with timings; Buffers with the blade list in a virtualized table; Textures with one texture; Graph with the `grass_cull` nodes and the material; Errors empty); a `ValueChange` on the grass wind/color slider changes the capture's pixels; `SelectPixel` over the grass returns a record with `instance_index`. PASS/FAIL printed.
- `gpu_error_attribution` (sjr.15, §4.6): invalid dispatch on a test kernel → `ErrorEntry` with owner `prism_kernel_<name>`, job quarantined, app alive; invalid `.wesl` in `grass` → overlay + grass visible.
- `presentation_camera_no_shadow_views` (aov.47): in the render world, the presentation camera has no `ViewLightEntities` with cascades (shadow view count = only the scene camera's); the 10 examples PASS with and without `PRISM_CAPTURE=window`.

**Wave 5 — Demo and milestone.**
- `material_lab` (sjr.16), a recordable script, also as an automated check with `PRISM_EXIT_AFTER`: (1) opens the inspector, selects `rock`, changes `moss_amount` on the slider and **saves**; the `.mat.ron` on disk has one changed line and the comments intact; reloading gives the same frame (`Exact` golden). (2) Imports `rocks.glb` with `gltf_material_map.ron`: the rocks use `Rock` with the glTF albedo, the rest `/std`. (3) A `lava` (dynamic) material with a planted NaN (`sqrt(-x)` in a branch controlled by `variants: ( broken: true )`): `F6` reports N pixels, `F7` selects the first one, the pixel inspector shows which `Surface` field is NaN; fixing the variant in the inspector zeroes the detector.
- Milestone (sjr.17): all of the phase's beads closed or with a milestone (milestone rule); each wave's "Deviations" become beads; local tag `v0.4.0` by the author.

**Bead graph (checked with `bd show`, after the §7.1 changes):** sjr.1 → {sjr.2, sjr.3, sjr.4, sjr.5, sjr.6}; sjr.18 → sjr.3; sjr.19 → sjr.5; sjr.20 → sjr.5; sjr.9 → {sjr.10, sjr.11, sjr.12}; sjr.13 → {sjr.14, sjr.15}; sjr.3 → sjr.14; sjr.21 → sjr.14; {sjr.4, sjr.5, sjr.6, sjr.10, sjr.12, sjr.14} → sjr.16; {sjr.2, sjr.7, sjr.8, sjr.11, sjr.15, sjr.16, aov.44, aov.45, aov.47} → sjr.17. The waves respect these edges.

### 7.1 Bead changes made with this design

- **New (children of prism-sjr, milestone v0.4.0 = they block sjr.17 through the chain):** prism-sjr.18 (spike P4a), prism-sjr.19 (hot reload harness + pipeline counter), prism-sjr.20 (validation gate with rollback), prism-sjr.21 (custom widgets on top of Feathers).
- **New in the Phase 5 epic (prism-0cz):** prism-0cz.18, "hold" of the old pipeline on platforms with asynchronous compilation (§3.3). **Updated in wave 1 (decision 5 of §8):** it is no longer in the v0.5.0 milestone; it blocks prism-blr.6 (validation on Linux and Windows before the v1 release, Phase 7 epic).
- **New edges:** sjr.3 ← sjr.18; sjr.5 ← {sjr.19, sjr.20}; sjr.14 ← sjr.21; sjr.12 ← sjr.9.
- **Notes:** prism-aov.44 and prism-aov.45 in wave 3, prism-aov.47 in wave 4.
- **Updated (description/acceptance pointing to this doc):** sjr.1, sjr.3, sjr.4, sjr.5, sjr.6, sjr.7 (the "§10.5" reference did not exist), sjr.8, sjr.9, sjr.10, sjr.12, sjr.14, sjr.15, sjr.16.

## 8. Risks and open questions

| # | Risk / question | Impact | Recommendation |
|---|---|---|---|
| R1 | **Pixel inspector:** cost of the debug variant (a `read_write` storage in the fragment stage of every Prism material, R5) and the re-specialization when enabling it. | Medium | S3 proved the mechanism. Only with the `debug` feature; enabling the inspector re-specializes once (a hitch; pre-warm covers it); R5 warns about materials at the limit. |
| R2 | **`DynamicSurfaceMaterial` via the type-erased path** copies ~200 lines from `MaterialPlugin<M>` into compat (draw functions for all passes, extraction, dirty specializations). | High | Spike P4a on the first day of wave 1, with the fallback plan (plan B: fixed maximum layout) described. Differential golden dynamic = typed in every pass as a safety net on each Bevy release. |
| R3 | "Old until the new one is ready" is not testable outside the Mac (B1). | Medium | Gate + rollback applies on every platform; the hold goes into prism-0cz.18, validated on Linux/Windows only before v1 (prism-blr.6, decision 5 of §8). Document the behavior in the guide. |
| R4 | B10 (a modified image does not rebuild the bind group) was deduced by searching the code. | Low | The `hot_texture_content` test has a control: if Bevy already rebuilds it, the touch goes away. |
| R5 | **Feathers is new** (`bsn!` scenes, `SceneComponent`) and may change in 0.21; the crate's own docs say the look is meant for tools, not games. | Medium | Prism widgets only in `prism_inspector::widgets`, on top of the theme tokens; the core (`prism_inspector_core`) does not depend on UI and is what the tests use. |
| R6 | Large tables/lists in `bevy_ui` (`listview` instantiates everything). | Medium | Custom `virtual_table`/`virtual_list`; target: 1M `GpuBuffer` elements navigable at 60 fps in `grass`. |
| R7 | The format of wgpu 30 error `description`s may not include the labels in every case (unverified). | Medium | Test with a real error in wave 4; without a label, it falls into "no owner" without breaking anything. |
| R8 | `prism_pipelines.ron` depends on the `MeshPipelineKey` bits (unstable across Bevy versions). | Low | File stamped with versions and adapter; invalid entries are discarded, never cause an error. |
| R9 | Save-back during hot reload (race between an external editor and the inspector). | Low | Atomic write (`.tmp` + rename), hash of the saved text to ignore its own reload; if the file changed since it was loaded, the inspector asks before overwriting. |
| R10 | `import … as` and Bevy's import discovery (S2 only proved wesl). | Low | Use `import prism_generated::rock;` in the examples; test `as` in wave 3 together with the debug module. |

### 8.1 Resolved questions (by the author, 2026-11-26, before wave 1)

| # | Question | Decision |
|---|---|---|
| P1 | Should the name in `type:` be the `TypePath` (`game::Rock`) or the `#[material(name)]` (`rock`)? | **Both.** The loader accepts the type's Rust path and the material's short name; save-back keeps whatever was already written and "save as" writes the `TypePath`. Implemented in wave 1 (`chain::type_matches`, tests `mat_type_wrong_type_is_an_error` and `save_as_new_file_for_code_material`). |
| P2 | Should the inspector edit typed materials created in code (with no file)? | **Yes, live.** "Save" on a material with no file offers "save as a new `.mat.ron`" (all fields). The API is from wave 1 (`prism_asset::save_material_as`); the UI comes in wave 4 (prism-sjr.14). |
| P3 | `debug` feature enabled by default under `cfg(debug_assertions)`? | **No:** explicit opt-in (cost R1); the examples enable the feature. |
| P4 | Error overlay also without the `inspector` feature (only `bevy_ui`, no Feathers)? | **No:** the overlay requires Feathers; there is no fallback without Feathers in v0.4. With only `debug`, errors go to the log. |
| P5 | When to validate on Linux/Windows (hold of the old pipeline, asynchronous compilation, B1)? | **Only before the v1 release.** prism-0cz.18 blocks prism-blr.6 (validation on real Linux and Windows adapters, Phase 7 epic), not the v0.5.0 milestone (§7.1). |

## 9. How to reproduce the spikes

The code was not versioned (a task rule). To redo them (≥ 6 GB free; `CARGO_TARGET_DIR=target/spikes4`, `--offline`, `Cargo.lock` copied from Prism):

- **S1 (`ron = "=0.12.3"`, `serde`):** `Fields<'a>(Vec<(&'a str, &'a RawValue)>)` with a manual `Deserialize` calling `d.deserialize_struct("Fields", &[], V)` and `visit_map` reading `next_key::<&str>()`/`next_value::<&RawValue>()`; `Options::default().with_default_extension(Extensions::IMPLICIT_SOME)`; offset = `v.trim().get_ron().as_ptr() - src.as_ptr()`. Prints `PASS spike_ron`.
- **S2 (`wesl = "=0.6.0"`, `naga = "=30.0.2"`):** `wesl::resolver::VirtualResolver` with the modules `debug` (`@if(PRISM_DEBUG)` binding + `var<private> selected_here`), `user` (`import package::gen as material;`, reads `debug::is_selected()`), `gen` and `template` (calls `debug::begin(p)` before `user::surface`); `wesl::compile` with and without the flag; `naga::front::wgsl::parse_str` + `Validator::new(all, all)`.
- **S3 (Bevy 0.20.1, `features = ["3d"]`, workspace profile):** material `#[derive(AsBindGroup)] #[bind_group_data(Key)]` with `#[storage(0, visibility(fragment))] dbg: Handle<ShaderBuffer>` and `#[uniform(1)] color`; fragment in `@group(constants::MATERIAL_BIND_GROUP)` with `atomicAdd` at pixel `all(vec2<u32>(in.position.xy) == dbg.selected)`; app with no window and no pipelined rendering, camera rendering into a 64×64 `Image`; CPU zeroes the header every frame; `Readback::buffer`; swaps the `Shader` with `Assets<Shader>::insert` and the key's `epoch`; measures `app.update()`. Prints `PASS spike_pixel`.
- **S4 (Bevy 0.20.1, `features = ["3d", "ui", "bevy_feathers"]`):** `FeathersPlugins` + `UiTheme(create_dark_theme())`, a `bsn!` scene with the six widgets, `app.update()` ×3 and counting by query.

## Deviations (Wave 1)

Done on 2026-11-26: prism-sjr.18 (spike P4a), prism-sjr.19 (harness), prism-sjr.1 (typed `.mat.ron`), prism-sjr.2 (inheritance), prism-sjr.3 (`DynamicSurfaceMaterial`), prism-sjr.6 (save-back). `./scripts/check.sh` green. The 10 examples print PASS (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; in the debug build `rock` and `grass` are still verifying at 200 frames and pass with `PRISM_EXIT_AFTER=600`).

### Spike P4a: PASS, main path (the fallback plan was not used)

- `Pebble` (1 param) and `Rock` (3 params + texture + variant) **dynamic in the same frame** = the same typed materials, **0/255** (`Tolerance::Exact`) in forward with both preview shadows (directional and point), prepass depth + normal + SSAO, and deferred. Goldens `dynamic_forward`, `dynamic_prepass_ssao` and `dynamic_deferred` in `crates/prism_asset/tests/golden/apple_m4_pro_metal/`.
- The spike code did not stay in `spikes/`: it went straight into `prism_bevy_compat::dynamic_material` (versioned), because the proven backend is the same one sjr.3 needs. The evidence is the `crates/prism_asset/tests/dynamic_material.rs` suite.
- **Orphan rule:** the design said `impl ErasedRenderAsset for DynamicSurfaceMaterial` in compat, but the type lives in `prism_asset` and the trait in Bevy. Compat became generic: trait `ErasedSurfaceSource` (per-asset description: bindings, exact layout via `layout_for`, shaders, render state and the key; plus specialization) + marker `ErasedSurface<T>` (like Bevy's `MeshMaterial3d<M>`) + `ErasedSurfacePlugin<T, C>` (extraction into `RenderMaterialInstances`, sweeps, `DirtySpecializations`, `mark_meshes_changed`).
- `bevy_pbr`'s `prepass_specialize` is **private**: compat has a copy (20 lines; `PrepassPipelineSpecializer` has public fields). The `DefaultOpaqueRendererMethod` field is private: read via reflection. `RenderMaterialBindings::unload_material` requires `AsBindGroup`: compat frees the binding directly.
- Bevy's `user_specialize` is a function pointer with no context: the key (`DynKey`) carries an `Arc` with the `def_id`, the `SurfaceMaterialInfo` and the def names; `Eq`/`Hash` only by `def_id`, state, `HAS_*` bits and variant values.
- Bind group: non-bindless allocator per `TypeId`, with the asset's layout on each allocation; every `prepare` frees and reallocates (without `MaterialPlugin`'s `try_update_data` shortcut). `set` at runtime: pixels change and the `prism_material_rock_*` pipelines stay at 3 → 3.
- Size: `dynamic_material.rs` is ~650 lines (with rustdoc), more than the ~200 estimated in R2; the fragile part is still the port of `prepare_asset` and the extractions.

### Typed `.mat.ron` (prism-sjr.1)

- **`MatFields` lives in `prism_material::fields`**, not in `prism_asset`: the derive generates the impl for **every** surface material (a derive cannot know whether the type is `Default`; `Default` is only required by `MatLoader<M>`). `prism_asset` re-exports it. Methods: `mat_schema`, `mat_get`, `mat_set` (compares before writing), `mat_read`; the design's `apply` became generic (`chain::apply_file`, on top of `mat_set`). Types are recognized by the last path segment; whatever is not in the §2.1 table (`GpuType` struct param, `GpuTexture` texture) is left out of the schema, with no compile error (prism-c9z.10). `range`/`ui` from `#[param]` go into the schema.
- `GpuEnum::from_gpu` added (generated by the derive) to read enum variants by name.
- **Values:** a custom parser (`value::Lit`) instead of `ron::Value`, which discards tuple-struct names (`Rgba(..)` = `Srgba(..)`). Keys and spans still come from `deserialize_struct` with borrowed `&RawValue` (spike S1).
- Errors: `MatError::{At { file, line, col }, Cycle, TooDeep, Io, Field, Other}`; the message starts with `file:line:column` (e.g. ``materials/bad_field.mat.ron:3:15: `params`: unknown field `mos_amount` (did you mean `moss_amount`?)``).
- `type:` accepts the Rust path (`TypePath`) and the material name (decision P1). `shader`, `model`, `cull` and `name` in a typed file are an error; `ui` is ignored.
- Paths (`parent`, textures, `shader`) are from the asset source root, like `asset_server.load`; `./` and `../` are relative to the file.
- `SurfaceMaterialRegistry`: `RegistryEntry` with `load`, `insert_mesh_material`, `snapshot`, `set` (equal value → `Changed::No` without `get_mut`, hence no `Modified`), `defaults` and `effective` (values of a chain, used by save-back). `add_surface_material_asset` calls `add_surface_material` if missing.
- `mat_typed_equals_code`: `bind_group_data()`, uniform bytes, texture `AssetPath` and golden `mat_typed_rock` **0/255**; the dynamic `lava.mat.ron` gives the same golden.

### Inheritance (prism-sjr.2)

- `rock_mossy` inherits and overrides; with `rock` and `rock_mossy` in the scene, `prism_material_rock_*` stays at 3 → 3. Cycle: `AssetLoadFailedEvent` with `cycle in material inheritance: materials/cycle_a.mat.ron → materials/cycle_b.mat.ron → materials/cycle_a.mat.ron`. A different `type` between child and parent is a positioned error.

### `DynamicSurfaceMaterial` (prism-sjr.3)

- **Name** (`prism_generated::<name>`): the file's `name:` or the shader's file name (§2.4 did not say). A typed and a dynamic material with the same name and the same layout share the module and templates (the generated text is identical, test `dynamic_module_equals_derived_module`). Two dynamic materials with the same name and different definitions at the same time: today the last one wins (prism-sjr.22).
- Every texture of the dynamic material is optional in the shader (def `HAS_<NAME>` always present); in the typed one only the `Option`s. The extra def does not change the pixels (0/255). Only `texture_2d`; `bool`/`U32`/`I32` variants (no enum); `blend` belongs to the instance and is not part of the `def_id` (prism-c9z.10 for the rest).
- Uniform built with `prism_gpu::layout::struct_layout_dyn` (runtime twin of the const `struct_layout`); bytes equal to the typed ones (`dynamic_uniform_bytes_equal_typed`).
- Registration of the module and templates in `PostUpdate` (`sync_defs`, on `Added`/`Modified` `AssetEvent`s), via `GeneratedModules` and `insert_templates`; the `vertex()` hook and the user module validation go into `prism_material`'s `SurfaceHooks`/`SurfaceValidation`.
- `ui: ( x: Range(a, b) )` lives in `DynamicSurfaceDef::ui`.

### Save-back (prism-sjr.6)

- `MatDocEdit` as in §2.5, plus `get`. Insertion: in a multi-line section, a new line with the last field's indentation (adding any missing comma); in a single-line section, `, name: value`; a missing section becomes a new top-level entry.
- **Floats** are written in the shortest format that reads back equal, always with a decimal point (`0.85`, `1.0`), and not with "4 decimal places": with 4 places criterion (e), reload = edited with an `Exact` golden, would fail for colors.
- `save_material(world, id)`: only what differs from the parent (or from `Default`); a field already in the file is updated in place (even if it equals the inherited one) and is only rewritten if the value changed (it compares the reparsed value, not the text), which is why a round-trip without edits gives identical bytes. Also works for the dynamic material (integers as `U32(..)`).
- `save_material_as(world, id, path)`: a new file with all fields and `type:` = `TypePath` (decision P2).
- Writing through a `MatStore` trait (resource `MatSaveStore`; default `FileStore` in the `assets/` folder, writes `.tmp` and renames); the tests use the harness's `Dir`. The hash of the saved text is kept in `SavedHashes`; ignoring the `Modified` from the save itself is wave 2's job (`prism_asset/src/hot.rs`, prism-sjr.5).
- Tests: `ron_doc_*` (unit) and `tests/mat_save.rs` (a–e, inheritance, save as, dynamic); golden `save_reload` 0/255.

### Harness (prism-sjr.19)

- `GpuTestConfig::hot_reload` + `GpuTestContext::hot_assets() -> Option<&HotAssets>` (`write`, `modify`, `read`, `remove`, `*_bytes`). The files in `<crate>/assets/` are copied into memory. Bevy's `Sender` is kept in a closure (no direct dependency on `async_channel`).
- `prism_bevy_compat::pipelines::snapshot` returns `PipelineSnapshot { entries: [id, label, state] }` with `count`/`with_prefix`/`by_label`.
- **Labels `prism_material_<name>_<main|prepass|deferred>`** brought forward from wave 4 (prism-sjr.15) for the counter: set in `specialize_surface_material` (shadows use the `prepass` label, Bevy's same prepass pipeline). The existing goldens did not change.
- `hot_smoke`: the modified file itself arrives as `Modified`; the modified parent reloads the child, which keeps its own value.

### Other

- Boundary: the §1 prefixes went into `tests/boundary.rs` (the allowlist is still empty).
- `bevy_prism` gained the `assets` feature (default): `bevy_prism::asset` and the `prism_asset` prelude. The `debug`, `inspector` and `hot_reload` features are left for waves 2–4.
- Decisions P1–P5 recorded in §8.1; prism-0cz.18 now blocks prism-blr.6 (§7.1).
- Guide: section "File-based materials: `.mat.ron`" in `docs/guide/materials.md`.

### What remains (beads)

- prism-sjr.22 (milestone v0.4.0): two dynamic materials with the same name and different definitions.
- prism-c9z.10 (Phase 6): types missing from `.mat.ron` and from the dynamic material.

## Deviations (Wave 2)

Done on 2026-11-26/28: prism-sjr.20 (gate), prism-sjr.5 (hot reload), prism-sjr.8 (pre-warm), prism-sjr.4 (glTF), prism-sjr.7 (`.kernel.ron`). `./scripts/check.sh` green (with the caveat about the author's unversioned files, below).

### Validation gate (prism-sjr.20)

- Lives in `prism_shader/src/gate.rs` (`ShaderGate`, an exclusive system in `PostUpdate`, set `ShaderGateSystems` after `AssetEventSystems`); `check_watched_shaders`, `validate_user_modules` and `sync_vertex_hooks` run after it.
- **Seen variants:** they come from the render world, not from a registry in `specialize`. `prism_bevy_compat::pipelines::PipelineShaders` (a tap in `Render`, `RenderSystems::Cleanup`) reads the stages (vertex/fragment/compute) and the `shader_defs` of the `prism_*` pipelines from the `PipelineCache`, plus the global defs the cache adds to every shader (a replica of `PipelineCache::new`: `AVAILABLE_STORAGE_BUFFER_BINDINGS*`). It covers materials, dynamic materials and kernels alike.
- **Import closure via composition:** the templates call the user module by a qualified path (`package::materials::rock::surface`), which Bevy's import scan does not see. `prism_bevy_compat::shader::import_closure` returns the closure of the actual composition (even when it fails).
- **Retry:** the rejected source is kept and reinserted when another shader in the same closure is accepted (the `hot_layout_dynamic` case: the `.wesl` uses a param before the `.mat.ron` declares it). §3.2 did not anticipate this.
- The binding validator (`validate_user_module`) comes in as a `GateValidator` registered by `prism_material`.
- `Modified` events are read with a dedicated `MessageCursor`: in the test app, `iter_current_update_messages` returned the same event in two frames.
- **Limit:** removing the `vertex()`/`Varyings` hook in a hot reload is validated against the old templates and rejected (prism-sjr.23).

### Hot reload (prism-sjr.5)

Results (§3.1 table, `crates/prism_asset/tests/hot_reload.rs`, 13 tests):

| Test | Result |
|---|---|
| `hot_param` | pixels change; `prism_material_rock_*` 3 → 3; `set` with the same value does not emit `Modified` |
| `hot_texture_path` | 0/255 against the `Rock` built with the new texture; +0 |
| `hot_texture_content` (16×16 → 32×32, with touch) | = the material with the new image; +0 |
| `hot_texture_content_control` (size changes, no touch) | the old image stays (B10 holds) |
| `hot_texture_content_same_size` (same size, no touch) | shows the new image (B10 does not hold; see the §0.1 table) |
| `hot_variant` | 1st swap 3 → 6 (+3 = the material's passes), back +0, same pixels |
| `hot_body_valid` | pixels change; same ids, `Ok` |
| `hot_body_invalid` | one capture per frame from the modify until 8 frames after the rollback: all equal; 1 `ShaderError` at `materials/rock.wesl:18`; same ids, `Ok`; the fix applies |
| `hot_layout_dynamic` | `.wesl` with `boost` rejected (same pixels), `.mat.ron` with `boost` accepted and the `.wesl` retried; schema `["tint", "boost"]`; `glow` 3 → 6 |
| `hot_layout_kernel` | the job reports `extra` as unbound; binding it by name resolves it (2 and 7 read); 1 → 2 pipelines |
| `hot_import` | only `prism_material_rock_main` recomposed; `pebble` keeps its ids and `Ok` |
| `hot_parent` | the child inherits the new color; +0 |
| `hot_save_ignored` | the reload from the save itself is ignored (the edit made after the save stays); a different text reloads normally |

- **A kernel with a new binding crashed the app:** the `ComputeJob`'s old pipeline was re-queued (B2) with the new source and the old layout → "Error matching shader requirements against the pipeline" (an uncaptured validation error; Bevy exits). Now `ComputeJob` uses a **copy of the shader per layout** (`prism_compute::dynamic::KernelShaderCopies`, sibling module path `.../x__prism_l<layout>`): a new body updates the copy for the same layout, a new layout creates another one, and the old pipeline stays valid. The gate validates the original with the copy's defs (`ShaderGate::alias`). The copies are never freed (prism-3xc.12).
- **Ignoring the save itself:** a `Modified` does not say whether it came from a reload or from an in-memory `set`. The `.mat.ron` loaders record the hash of each loaded text (`LoadLog`); only a `Modified` preceded by a load with the saved hash is the save's echo. The material goes back to the value copied in `First` of that frame (edits in `Update` of the same frame are lost; rare).
- **Image → materials index:** there is no index; on an `AssetEvent<Image>::Modified` (rare) Prism walks the registered file-based materials and the dynamic ones.
- Harness: `prism_test` gained the preview session (`preview_begin`/`preview_capture`/`preview_capture_until`/`preview_end`) and `HotAssets::notify`; the preview no longer despawns resource entities (in Bevy 0.20 resources are entities).
- `bevy_prism`'s `hot_reload` feature = `bevy/file_watcher`; it added `notify-debouncer-full` and friends to `Cargo.lock` (downloaded once). Verified by hand with `rock`: a broken `.wesl` is rejected with file:line and the rock stays; the example prints PASS. `BEVY_ASSET_ROOT` must be **absolute** with the watcher (if relative, Bevy looks for `crates/bevy_prism/crates/bevy_prism/assets` and panics).

### Pre-warm (prism-sjr.8)

- Recording in `prism_material::record` (global registry), called by the generated `specialize` and by the dynamic material's. The key is the hash (`FixedHasher`) of the `bind_group_data`'s `ErasedMaterialKey`, the same one the replay computes from the `PreparedMaterial`; there are no readable "variants" in the file.
- Vertex layout: the attribute id is private in `MeshVertexAttributeId`; compat reads it via `Debug` and rebuilds it with `MeshVertexAttribute::new`. The layout comes back through `MeshVertexBufferLayouts` (same `Arc`, so the `SpecializedMeshPipelines` cache hits).
- Replay in `prism_bevy_compat::prewarm` (render world, between `PrepareAssets` and `Specialize`), calling the `MaterialProperties`' `base_specialize`/`prepass_specialize`.
- Automatic: with `PipelineRecord::file`, each material that appears as an asset (`Added`) is pre-warmed with the entries for the same key. `commands.prewarm(handles)` uses the file's entries and those from this run; without the exact key, it uses the type's entries with the material's key.
- **Measured** (`tests/prewarm.rs`, 3 types × 2 variants, 18 pipelines; test build): control without a file 0 → 18 pipelines and spawn frame ~240-255 ms (~60× the median of ~4 ms); with the file 18 → 18 (+0) and ~5.0-6.0 ms (1.16-1.45× the median). The margin to 1.5× is small (spawn work that is not pipeline work): the test warms up the spawn path with 6 `StandardMaterial` spheres and gives the timing metric up to 3 attempts; the `+0` is deterministic and has no retries.
- The file path is a filesystem path (it is not an asset). The dynamic material's pre-warm records and replays, but has no test (prism-sjr.25).

### glTF (prism-sjr.4)

- As in §2.7, with: `MaterialRef::path(&str)` (fn pointer for `by_extras`); a `.mat.ron` with no type in the rule is resolved via `MatFile` (`type:` from the registry, or `shader:` → dynamic).
- **The swap runs in `Update`**, not in `PostUpdate`: swapping `MeshMaterial3d<StandardMaterial>` for `MeshMaterial3d<Rock>` after Bevy's `check_entities_needing_specialization` leaves one frame with the `StandardMaterial` pipeline and the `Rock` bind group (a validation error; the app exits). Entity detection stays in `PostUpdate`. The same risk applies to any type swap (prism-sjr.24).
- `rocks.glb` is generated in the test itself (3 spheres; external images `../textures/moss*.png`; extras on `grass`) and written into the in-memory source; there is no versioned file (prism-sjr.26, for the demo).
- `gltf_remap_by_name`: 0/255 against the scene built in code (glTF meshes, `Rock` with the `GltfMaterial`'s texture) and golden `gltf_remap_by_name`; the control without the rule differs. In Bevy 0.20 `SceneRoot` became `WorldAssetRoot`.
- The registry gained `remove_mesh_material` and `add_asset`; the rules file uses `IMPLICIT_SOME` and the `( field: BaseColor )` textures are read as an anonymous struct (B15).

### `.kernel.ron` (prism-sjr.7)

- `prism_asset::kernel_preset` (`KernelPreset`, `KernelPresetLoader`, `KernelPresetJob`, `KernelPresetPlugin`, the latter **not** added automatically) and `prism_compute::GpuResourceNames` (with `NamedGpuResource`, which also provides the "per element/pixel" dispatch for `PerElement("name")`/`PerPixel("name")`).
- Parsing reuses the `.mat.ron` positioned reader (`doc::fields`, anonymous struct) and `value::infer`; errors with file:line and "did you mean" (keys, stages). `scope` is checked against `stage` (`ComputeJob` derives the scope from the stage).
- The test kernel is `crates/prism_asset/assets/shaders/erosion.wesl` (not `tests/assets/`, because the harness copies `assets/`); it reads `heights` and `water` and writes `eroded` (no state across frames, so the result is deterministic).
- Results: `kernel_preset_equals_code` bit for bit (2960 of 4096 cells change); `kernel_preset_reload` follows the new `rate` within 2 frames with `prism_kernel_erode` 1 → 1, and a new `defs` 1 → 2; `kernel_preset_unknown_name` with "did you mean `terrain.water`?".

### Other

- `docs/guide/materials.md`: short `type:` (portable) vs. Rust path; sections on hot reload, pre-warm and glTF. `docs/guide/advanced-compute.md` §10: `.kernel.ron`.
- This wave's `check.sh` ran only on the versioned files: the author's unversioned `n_body*.rs`/`.wesl` (created during the wave) do not compile with Bevy 0.20 (`PointLight::shadows_enabled`) and break the workspace's `cargo clippy --all-targets`/`cargo test`.

### What remains (beads)

- prism-sjr.23 (v0.4.0): removing `vertex()`/`Varyings` in a hot reload.
- prism-sjr.24 (v0.4.0): swapping the material type on an entity (`check_entities_needing_specialization` ordering).
- prism-sjr.25 (v0.4.0): test for the dynamic material's pre-warm.
- prism-sjr.26 (blocks sjr.16): versioned `rocks.glb` for the demo.
- prism-3xc.12 (cross-cutting, revisited in v0.4.0): `ComputeJob`'s per-layout shader copies are never freed.
- Pipeline error attribution (an incompatible layout still crashes the app on other paths): already covered by prism-sjr.15 (wave 4).


## Deviations (Wave 3)

Done on 2026-11-28: prism-sjr.9 (`debug::watch_*`), prism-sjr.10 (pixel inspector), prism-sjr.11 (thread inspector), prism-sjr.12 (modes and NaN/Inf), prism-aov.44 (`RunInShadowViews` on `ComputeJob`) and prism-aov.45 (motion vectors on the instanced path). Commits 305ceab..74b5413.

The full `./scripts/check.sh` does not run: the author's unversioned `n_body*` files do not compile (§ "Other" of wave 2). The same steps were run on the versioned code only:

- fmt: `git ls-files 'crates/*.rs' | xargs rustfmt --edition 2024 --check`;
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` (with and without `--features bevy_prism/debug`);
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings` (with and without the feature);
- tests:
  - `cargo test --workspace --lib --tests`: 61 suites, 305 tests;
  - the same with `--features bevy_prism/debug`: 66 suites, 315 tests;
  - `cargo test --workspace --doc`: 72 tests.

The 10 examples print PASS with and without `--features debug`: debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200` (600 for `rock` and `grass`).

### Structure (`prism_debug` and what depends on it)

- **Layers:** `prism_material`, `prism_compute`, `prism_asset` and `prism_instances` depend on `prism_debug`, not the other way around.
  - The part of the thread inspector that knows about jobs (the `@group(0)` buffers, the linear index) lives in `prism_compute/src/debug.rs`, not in `prism_debug/src/thread.rs` as §7 said. `prism_debug` holds the report types (`ThreadReport`, `ThreadBinding`).
  - `prism_debug` has no system `pixel.rs`: the record is written by the template and decoded in `buffer.rs`/`pixel.rs`.
- **Two WESL modules:**
  - `bevy_prism::debug` is the user-facing one: `begin_fragment`, `is_selected`, `select_thread`, `is_selected_thread`, `watch_*`, `is_bad_*` and `report_nan`. It imports nothing, so a kernel can import it without the `surface@1` contract.
  - `bevy_prism::debug_surface` is the templates' one: `record_pixel`, `view_color` and `surface_is_bad`. It imports `bevy_prism::surface` and is registered by `prism_material`.
- **Extra API:**
  - `select_thread(gid)` marks the thread and `is_selected_thread()` returns the mark.
  - `DebugSelection`, `DebugSettings` (`view`, `nan_detector`, `keep_variant`, `camera`), `DebugReports` (`pixel`, `thread`, `nan`) and `DebugCommand` (wave 4's `InspectorCommand` will forward to it).
- **Feature:** `bevy_prism`'s `debug` feature enables the `debug` feature of `prism_debug`, `prism_material`, `prism_compute`, `prism_instances` and `prism_asset`. Without it, `prism_debug` only registers the WESL module and the resources; no system runs.
- **Binding 127 only with the feature:** the derive cannot see `prism_material`'s features. So it generates **two** shadow structs, `Bindings` and `BindingsDebug` (the latter with `#[storage(127, visibility(fragment))]`), and `AsBindGroup` uses `prism_debug::Pick<Bindings, BindingsDebug>`, an alias resolved by the feature. The `Key` gains `debug: DebugKey`, which without the feature is an empty type.
- **`debug_id` per type, not per asset:** the id is the `name_id` (FNV-1a) of the material name, put in the `PRISM_DEBUG_MATERIAL` def. It does not go in the `params` uniform, because `AsBindGroup::build_bind_group` does not receive the `AssetId` and the uniform would change even without the feature. The variant id is the hash of the key, in the `PRISM_DEBUG_VARIANT` def. Tracked in prism-0cz.20.
- **11,392-byte buffer, not 8 KB:**
  - Each fragment record has its own 16 `watch` slots (172 words per record). This way, overlapping fragments do not overwrite each other's `watch`es: `begin_fragment` reserves the record before `surface()`.
  - The layout is in 32-bit words, with `bitcast` (no struct alignment). A test checks `layout.rs` against both `.wesl` files.
  - The internal mirrors are `CpuMirror<DebugWord>`. Finding in `boids`: an internal `CpuMirror<u32>` broke the example's `Single<&CpuMirror<u32>>`.

### Pixel inspector (prism-sjr.10)

- The fragment template calls `debug::begin_fragment(in.position, view.viewport, material, variant, pass)` before `surface()` and `debug_surface::record_pixel(..)` after lighting. The record has `state = 1` at the start and `2` at the end: a fragment discarded after `surface()` shows up as incomplete.
- The results (`crates/prism_material/tests/debug_inspector.rs`):
  - the `Surface` fields equal the values set (0 error; the limit was 1e-5);
  - `world_position` is **1.7e-4** from the ray–sphere intersection on the CPU (limit 1e-3; the difference comes from the 64×40 UV mesh);
  - two overlapping quads give `fragments = 2`, 2 records, and the visible one is the one with the largest z (0.0186 vs. 0.0158). The hidden fragment is also written, as in spike S3;
  - in deferred, the record comes from the G-buffer with `lit = None`.
- **Instanced:** the test uses `prism_instances`' 5-instance `InstancedMat`, not the "reduced grass" (`tests/debug_instanced.rs`). The pixel of instance 1 gives `instance_index = 1` and its color.
- **Dynamic** (not in §4.3; wave 5's `lava` demo needs it): compat gained `ErasedBinding::FragmentStorage` (`read_write` storage only in the fragment stage), and `DynKey` gained the `DebugKey` (`tests/debug_dynamic.rs`).
- **Viewport:** comes from `Camera::physical_viewport_rect`. Cursor → physical pixel is left for wave 4's panel.

### Thread inspector (prism-sjr.11)

- **Pipeline of the chosen job:** gains `@group(3) @binding(0)` with the debug buffer and the `PRISM_DEBUG*` defs. Groups 1 and 2 come in empty when missing (an empty bind group is set on each). The pipeline key gains `debug: bool`. The other jobs do not change.
- **"Bindings read":**
  - each `var<storage>` in the job's `@group(0)` gets a mirror (`CpuMirror`) of the **whole** buffer while the thread is selected;
  - `before` is the previous frame's read and `after` the current frame's. It is the buffer at the end of the frame: if another job writes the same buffer afterwards, `after` includes that;
  - §4.4 asked for a range read around the dispatch (prism-0cz.21);
  - the per-struct fields (`fields`) are empty, because `StructDef` only has the source (prism-sjr.29).
- **Result** (`crates/bevy_prism/tests/thread_inspector_boids.rs`, the kernel and shader from the `boids` example, 1024 boids, thread 10 of `Simulate`):
  - `boids[10]` before and after = the same element from an independent full readback, in the same frames;
  - the two `watch`es (3×3 neighbors and the vector to the center) = the CPU computation, exact (the limit was 1e-5);
  - `hits = 1`.
- **`ComputeJob`:** `tests/debug_thread.rs` with `debug_watch_kernel`, and without the feature, no `@group(3)`.
- The `boids` example with `--features debug` follows thread 10 and requires the report for PASS. `boids.wesl` gained `select_thread`/`watch_*`, which are no-ops without the feature.

### View modes and NaN/Inf (prism-sjr.12)

- **Modes 1–11** in the fragment stage of the **main pass** (forward). In deferred, the template writes the record and counts NaN, but the color comes out of Bevy's lighting pass (prism-0cz.19). The `Overdraw` mode switches the main pass blend to additive and depth to `Always`, with no writes.
- **Outside this wave:**
  - mode 12 (`Complexity`): prism-sjr.30;
  - `Depth`/`MotionVectors`/`Deferred*` via `RenderDebugOverlay`: the plugin requires the `bevy_dev_tools` feature, which pulls in UI and text (finding from aov.45), and comes in with the `inspector` feature in wave 4 (prism-sjr.31).
- **Goldens** `debug_view_*` (modes 1–11) on `SpheresRow`: 0/255 on re-run. `Lit` with the variant enabled = the render without debug, **0/255**.
- **`nan_detector_quadrant`** (a quad with `sqrt(-x)` at `u, v < 0.5`):
  - `nan_count` = **4356**, which is also the number of pixels in the quadrant projected on the CPU and the number of magenta pixels in `NanInf` mode;
  - `nan_first` = (62, 65), which is the first magenta pixel and the top corner of the quadrant;
  - without NaN, `nan_count = 0`.
- **Finding:** a `roughness = NaN` in the `Surface` does not reach the color, because Bevy's PBR clamps roughness (`lit` comes out finite). The detector catches the NaN through the `Surface` fields.
- The detector counts **fragments**: with overlap, a pixel can count more than once.
- **Keys** `F5`/`F6`/`F7` via `DebugCommand` (`debug_keys`). `F7` takes the pixel inspector to the first NaN, and the record reports `["roughness"]` in `surface.bad_fields()`.

### R5 and cost

- **R5:** the debug binding enters the fragment storage buffer count as "`debug (feature `debug`)`", with the hint "disable the `debug` feature or reduce the `#[storage]`s". `tests/storage_limit.rs` runs with and without the feature: with it, the material with 4 `#[storage]` already exceeds the limit of 8 without OIT.
- **Without the feature:**
  - there is no binding 127 in the layout and no `@group(3)` in the kernels (`debug_binding`, `kernel_debug_group_only_with_feature`);
  - there are no defs, and the pipeline key has an empty field;
  - no per-frame system runs;
  - the composed fragment WGSL with the new template has the same declarations and the same byte count (74,481 in the main pass and 24,244 in deferred) as with wave 2's template. **Finding:** the declaration order in the WGSL composed by `wesl` changes between two compositions of the same source, so the comparison was by content, not byte for byte.
  - Cost in release: zero (nothing new reaches the GPU).
- **With the feature and nothing selected:**
  - the material's layout has binding 127 (one more storage buffer in the fragment stage, see R5);
  - the shaders and pipelines are the same;
  - the existing goldens did not change (the full `prism_material`, `prism_instances` and `prism_asset` suites pass with the feature).

### `RunInShadowViews` for `ComputeJob` (prism-aov.44)

- `ComputeJob` (reflection) gained per-view resources in `@group(1)`, recognized by type, without `.bind`:
  - `var<uniform> x: View`;
  - `var<uniform> x: PrismViewInfo` (32 bytes, declared in the shader itself);
  - `texture_depth_2d` (prepass depth);
  - `texture_2d<f32>` (prepass normals).

  A `.bind` on a `@group(1)` name, any other type there, or a group ≥ 2 becomes a `ShaderError`.
- **Deviation:** the design said "a `ComputeJob` with `#[view]`". There is no attribute in a reflection job: the "`#[view]`" is the binding in `@group(1)`.
- **Scope:** with any of these bindings, the job spawned as an entity has per-camera scope. Without `GpuStage`, it goes to `BeforePrepass` (or `AfterPrepass` if it reads the prepass). In a global stage, it is an error, as in the typed case. In `ComputeSequence`/`GpuCommands` it is still unsupported (same as typed).
- **Result** (`crates/prism_compute/tests/compute_job_shadow_views.rs`, the `shadow_views` scenario):
  - `[camera, cascade, point face, spot] = [44, 176, 396, 0]` (2 : 8 : 18 per frame), equal to the typed kernel running alongside, with the same slots;
  - without `RunInShadowViews`: `[44, 0, 0, 0]`.

### Motion vectors on the instanced path (prism-aov.45)

- The `MeshUniform` in `GpuInstances`' own `mesh[]` uses `PreviousGlobalTransform` as `previous_world_from_local`. The change is in `prism_bevy_compat::instanced_material::instance_mesh_uniform`.
- **Deviation:** the differential does not use the `RenderDebugMode::MotionVectors` overlay, because the plugin requires the `bevy_dev_tools` feature. The test reads the motion vector texture with its own compute in the render world (the texture has no `COPY_SRC`). It then applies the overlay's same mapping (`sign(v)·|v|^0.2·0.5 + 0.5`, 8 bits).
- **Result** (`crates/prism_instances/tests/instanced_motion_vectors.rs`):
  - instanced = 5 entities moved the same way: max 1/255, 0 pixels > 1;
  - stationary: 0/255;
  - control (moving vs. stationary): 60/255;
  - without the fix: 60/255 in 26.7% of the pixels.
- **Finding:** the stationary scene has motion vectors of up to 1.8e-7, which `|v|^0.2` amplifies. That is why the "stationary" criterion uses |v| < 1e-5.

### What remains (beads)

- Milestone v0.4.0 (they block prism-sjr.17):
  - prism-sjr.29: per-struct fields in the thread inspector's bindings;
  - prism-sjr.30: `Complexity` mode;
  - prism-sjr.31: `bevy_dev_tools` depth, motion vectors and deferred overlay (also blocks prism-sjr.14).
- Phase 5 (prism-0cz):
  - prism-0cz.19: modes in deferred;
  - prism-0cz.20: per-asset `debug_id`;
  - prism-0cz.21: range read before and after the dispatch, sequence steps and view slot in the thread inspector;
  - prism-sjr.27: motion vectors per instance moved in the buffer;
  - prism-sjr.28: WESL module with `PrismViewInfo`.
- prism-sjr.23 and prism-sjr.24 (wave 2, v0.4.0) did not block this wave and remain open.

## Deviations (Wave 4)

Done on 2026-11-28: prism-sjr.13 (`prism_inspector_core`), prism-sjr.21 (widgets), prism-sjr.31 (`bevy_dev_tools` overlay), prism-aov.47 (presentation camera), prism-sjr.14 (panels), prism-sjr.15 (error attribution and overlay), prism-sjr.24 (material swap in `Update`) and prism-sjr.29 (per-field thread inspector). Commits c10aa06..2b1acd5. prism-sjr.30 (`Complexity` mode) is left for wave 5, still in the v0.4.0 milestone.

The full `./scripts/check.sh` still does not run because of the author's unversioned `n_body*` files. The same steps as wave 3 were run on the versioned code only:

- fmt: `git ls-files 'crates/*.rs'` with `rustfmt --edition 2024 --check`; the examples with their own `rustfmt.toml`.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, without features, with `bevy_prism/debug` and with `bevy_prism/inspector`.
- tests:
  - `cargo test --workspace --lib --tests`: 67 suites, 327 tests;
  - with `bevy_prism/debug`: 72 suites, 337 tests;
  - with `bevy_prism/inspector`: 72 suites, 337 tests;
  - `cargo test --workspace --doc`: 74 tests.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, without features and with `inspector`.

The 10 examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`, 600 for `rock` and `grass`):
- PASS in offscreen mode, without features and with `--features inspector`;
- with `PRISM_CAPTURE=window`: 7 PASS and 3 SKIP (`grass`, `rock`, `water`: the screen was locked and the window capture comes back black).

### Structure

- **`prism_inspector_core`** (no UI) and **`prism_inspector`** (Feathers). `bevy_prism`'s `inspector` feature pulls in `bevy/ui`, `bevy/bevy_feathers` and `render_dev_tools` (via compat) and implies `debug` and `assets`. With it, `PrismPlugins` includes the `InspectorPlugin`, which does not need to be registered separately.
- **`SurfaceMaterial: MatFields`** (new supertrait). The derive already generated `MatFields` for every type. `add_surface_material` registers each type in `prism_material::SurfaceMaterialTypes` (schema, ids, read and write by name, user module).
  - Reason: `prism_asset`'s `SurfaceMaterialRegistry` only has the types with `.mat.ron`, which require `Default`. The example's `Grass` has `#[storage]` and is not `Default`.
  - `save_material_as` also falls back to this registry, so a code material without a `.mat.ron` can be "saved as".
- **`StandardMaterial` in the model.** The panel lists and edits seven fields (color, roughness, metallic, reflectance, emissive, base texture, `unlit`), without save. It was not in the design; it went in because the "Materials ≥ 2" criterion on `grass` only had one Prism material.
- **Model types.** Params, textures and variants use a single type, `ParamInfo`, with `section`, instead of `ParamInfo`/`TextureInfo`/`VariantInfo`.
  - `ValueSource` gained `Code`, for a material with no file.
  - `blend` appears among the variants.
- **`InspectorCommand`:**
  - Added: `SaveAs`, `AssignMaterial` (swaps an entity's material in `Update`), `StopReadBuffer`, `ClearSelection` and `ClearErrors`.
  - `ReadBuffer` uses `rows` (element indices), not bytes.
  - The debug commands forward to `DebugCommand` (wave 3 decision).
- **Range read:** `prism_gpu::GpuBytesMirror`, an untyped mirror of a byte range. Prism's readback ring gained `range`. The element type comes from `prism_gpu::buffer_element(id)`, a global registry filled by `GpuAssets`; buffers created outside it show up without fields.
- **Per-struct fields:** `prism_shader::struct_members_wgsl` parses the `GpuType`'s WGSL declaration with naga. The Buffers panel table and the thread inspector (prism-sjr.29) use this function.
- **Pipelines:** a render-world system (`RenderSystems::Cleanup`) copies the `prism_*` pipelines from the `PipelineCache` to the main world: every frame with the inspector open, every 30 frames when closed (for errors). The UI does not read the render world.
- **Jobs:** `prism_compute`'s `JobSchedule` became public. It is the node name, the same one used for timings, and the stage.

### Widgets (prism-sjr.21)

- As in the §5.2 table: `tabs`, `vec_input` (N `FeathersNumberInput`), `virtual_table`/`virtual_list`, `tree`, `plot` and `texture_view`, the last two with `UiMaterial` and embedded WESL, and `graph_view`. Plus `controls` (shortcuts to spawn `FeathersButton/Checkbox/Slider/NumberInput` as children of an entity from `Commands`).
- **The panel builds the tree in Rust and only the Feathers controls in `bsn!`** (`commands.spawn_scene(..).insert(ChildOf(..))`). The virtual table's rows are plain nodes with `bevy_ui_widgets::Button`.
- `plot` keeps up to 128 samples in a uniform, not in a storage buffer as §5.2 said.
- `texture_view` only accepts filterable 2D. Layer/3D slice and the texel value read from the GPU are in prism-0cz.24.
- `graph_view` stacks the layers top to bottom, because the panel is narrow. The edges are thin nodes rotated with `UiTransform`, not a `UiMaterial`.
- **Fonts:** the Feathers ones (FiraSans/FiraMono) do not have `▸ ▾ ↺ ✓`. The markers became ASCII (`+`/`-`, "inherit", "ok:").
- **Finding (Feathers 0.20.1):** `FeathersCorePlugin` does `init_resource::<UiTheme>()` with an empty theme, and the whole UI comes out magenta. `UiTheme(create_dark_theme())` has to go in **before** `FeathersPlugins`.
- **Tests** (`crates/prism_inspector/tests/widgets.rs`): six headless tests, one per widget. `plot` and `texture_view` are also rendered into an image and checked per pixel. The virtual table with 1M rows spawns 20 rows and 40 cells, scrolls to 500,000 and clamps at `max_first`.
- **1M blades at 60 fps:** on `grass` in release, scrolling the 1M-blade table to a new position every frame gives 16.69 ms/frame, the same as the stationary table (60 fps, vsync). Each frame only reads the 16 visible rows (512 bytes).

### Panels (prism-sjr.14)

- The six panels and the Debug bar, as in §5.3, with these deviations:
  - **no material preview** (prism-0cz.22);
  - enum variants and `blend` only as text, and "save as" with a fixed path `materials/<name>_inspector.mat.ron`, no dialog (prism-0cz.25);
  - the passes of the instanced `Grass` do not show up under "pipelines" (prism-0cz.26).
- **Pixel selection by click:** a left click outside the UI (via picking's `HoverMap`) sends `SelectPixel` to the active `Camera3d` with the lowest `order` whose viewport contains the cursor.
  - `cursor_to_pixel` converts the logical window position into a physical pixel of the camera's **target**, using the target/window ratio.
  - Works for the Retina window and for the offscreen image; the unit test covers split screen.
- `PRISM_INSPECTOR=1` (or `=<panel>`) opens the inspector at startup.
- **Script (`PRISM_INSPECTOR_CHECK=1`, §6.3):** lives in `crates/bevy_prism/examples/support/grass_inspector.rs`, not in a crate. It runs after the `grass` screenshots (frames 240–600) and so needs `PRISM_EXIT_AFTER=640` in the debug build, not 300. Result (PASS):
  - Materials: 5 materials (`Grass` and 4 `StandardMaterial`s);
  - Compute: 4 jobs, 3 with GPU time (`SeedGrass` is `RunOnce` and stays paused);
  - Buffers: the 1M blades with 6 fields;
  - Textures: 20 textures;
  - Graph: `cull_grass` and the `material:grass` consumer;
  - Errors: 0;
  - a real `ValueChange` on the R slider of the `tip` color changes the bottom half of the capture by 0.27 (control 0);
  - `SelectPixel` at (1280, 1224) returns 12–16 fragments, with the visible one being the grass, `instance_index` ≈ 190,000.
- **Screenshots:** `docs/img/phase-4/inspector_{materials,compute,buffers,textures,graph,errors,pixel,error_overlay}.jpg`, checked by eye.
  - With the `inspector` feature and offscreen mode, the presentation (scene + UI) goes to a second image, which `PRISM_SCREENSHOT`/`PRISM_INSPECTOR_SHOTS` reads, and a minimal `Camera2d` shows it in the window.
  - That way the UI screenshots work with the screen locked. The per-pixel checks still read the scene-only image.

### Errors and overlay (prism-sjr.15)

- **Finding (R7 confirmed):** wgpu 30's validation message for an invalid dispatch **does not include the label**: `In a CommandEncoder, label = '<Enable the debug feature to see the name>'` / `In a dispatch command … ([70000, 2, 1]) must be less or equal to 65535`.
  - **Fallback plan (plan B):** the render world records the last 512 direct dispatches (`prism_gpu::RecentDispatches`, node name + workgroups), and the handler finds the owner by the workgroups quoted in the message (`prism_job_<node>`).
  - The label (`prism_kernel_*`/`prism_material_*`) is still the first attempt.
- **Quarantine:** `GpuErrorQuarantine { enabled }` is enabled by `InspectorCorePlugin` with the `debug` feature.
  - A validation error with an owner becomes `RenderErrorPolicy::Ignore`.
  - `prism_compute` puts `Paused` + `Quarantined` + `JobStatus::Error("quarantine: …")` on the job; the panel's "Resume" removes it.
  - **Material** quarantine did not make it in (prism-0cz.23).
- `gpu_error_attribution` (`crates/prism_inspector_core/tests/`): dispatch `70000×2×1` → owner `prism_job_boom_kernel#…`, job quarantined, 30 frames later the other job is still correct and there is no new error, and the model has the GPU `ErrorEntry` with `quarantined`.
- **Overlay:** as in §5.4. It does not show with the inspector open, because the Errors panel already shows everything.
  - On `grass`, the script injects a `grass.wesl` with a nonexistent variable. The effect is the same `AssetEvent::Modified` as the watcher's, via `Assets<Shader>::insert`.
  - The gate rejects it, the notice shows `material grass · materials/grass.wesl:46:19`, the grass stays the same (difference 0.00000) and the app ends with PASS.
- `ErrorLog` groups by (origin, owner, message). The owner of a `ShaderError` is the material whose user module is the file.

### `bevy_dev_tools` overlay (prism-sjr.31)

- `prism_bevy_compat::debug_overlay` (compat's `dev_tools` feature = `bevy/bevy_dev_tools` + `bevy/render_dev_tools`; without `render_dev_tools` the `render_debug` module does not exist). The `OverlayMode` type is Prism's. The overlay is set per camera, only on those that have the mode's prepass.
- `F5` with the inspector belongs to `prism_inspector::view`: Prism's 12 modes, then the supported overlay modes, and back to `Lit`. `prism_debug` gained the `ExternalViewCycle` resource, so `F5` is not handled twice.
- Test `debug_overlay_in_view_cycle` with golden `debug_overlay_depth` (new, in `crates/prism_inspector/tests/golden/apple_m4_pro_metal/`). No existing golden changed.

### Presentation camera (prism-aov.47)

- **With the `inspector` feature:** fullscreen `Camera2d` + `ImageNode` (`IsDefaultUiCamera`), as in §7.
- **Without it** (no `bevy_ui`): the `Camera3d` with the quad on its own layer remains.
- `example::spawn_presentation_camera` is public, for the test.
- **Finding:** `presentation_camera_no_shadow_views` gives 4 cascades for the scene camera and **0** shadow views for the presentation **in both versions**.
  - The 3D one already had none: `prepare_lights` only creates cascade views when the light's and the view's layers intersect (`light.rs:1460`), and the presentation is on layer 31.
  - The v0.3.2 "finding" does not reproduce in the render world. `build_directional_light_cascades` still computes cascades for every active camera, in the main world and only on the CPU.
  - Where the ~17% measured in v0.3.2 came from is left in prism-0cz.27.

### Material swap (prism-sjr.24)

- `prism_asset::swap_mesh_material(world, entity, handle)` removes the known `MeshMaterial3d`s (registry types, `StandardMaterial`, `DynamicMaterial3d`) and inserts the new one.
- `MaterialSwaps::queue` applies it in the next `Update`, from any schedule.
- The ordering is documented in `RegistryEntry::insert_mesh_material`. The inspector's `AssignMaterial` uses the swap.
- Test `material_swap_rock_standard_round_trip`: requested from `PostUpdate`, applied in `Update`; `Rock` ↔ `StandardMaterial` five times, 0/255 against the capture from before.

### Inspector cost

`grass` in release, with the screen locked, is pinned at 60 Hz (16.67 ms in every case). So the measurement was the main world's CPU time, from `First` to the end of `Last`, which the examples' output now prints:

| State | Main world CPU per frame |
|---|---|
| inspector closed | 1.52 ms |
| open on the Materials panel | 2.22 ms |
| open on the Buffers panel | 2.42 ms |
| open on the Graph panel | 2.22 ms |

When open, per-job GPU timings are enabled, which costs one compute pass per dispatch. The render frame stayed at 16.67 ms in every case.

### What remains (beads)

- Milestone v0.4.0: prism-sjr.30 (`Complexity` mode, wave 5).
- Phase 5 (prism-0cz):
  - prism-0cz.22: material preview;
  - prism-0cz.23: material quarantine;
  - prism-0cz.24: texels of GPU-only textures, arrays/3D;
  - prism-0cz.25: enum/blend widgets, "save as" dialog, wide graph;
  - prism-0cz.26: instanced path pipelines in the panel;
  - prism-0cz.27: cost of offscreen mode in the examples.
- Per-field `ComputeJob` test: sjr.29 has the test on the typed kernel (boids). `ComputeJob` uses the same path via the buffer's `buffer_element`, but without its own struct test (the existing test uses `f32`). Covered by the `struct_members_wgsl` unit test.

### To decide before wave 5

- The demo script (`material_lab`, §7) uses the Materials panel's "Save". Today "save as" writes to a fixed path, with no dialog. Decide whether the demo needs the dialog (prism-0cz.25) or the fixed path is enough.
- The demo criterion asks for `F7` → pixel inspector → "which `Surface` field is NaN". The Debug bar already lists the visible fragment's `bad_fields()`. It remains to decide whether the demo also needs the record's full tree (the `tree` widget exists, but the panel does not use it yet).

## Deviations (Wave 5 and v0.4.0)

Done on 2026-11-28: prism-sjr.26 (versioned `rocks.glb`), prism-sjr.25 (dynamic material pre-warm), prism-sjr.23 (removing `vertex()`/`Varyings`), prism-sjr.22 (dynamic materials with the same name), prism-3xc.12 (`ComputeJob` shader copies), prism-sjr.30 (`Complexity` mode) and prism-sjr.16 (`material_lab` demo). Commits 144e4ae..HEAD. All of prism-sjr.17's blockers are closed; the milestone stays open for the author to check, tag `v0.4.0` and close.

**Decisions on the wave 4 questions (by the author):** "save as" with a fixed path (`materials/<name>_inspector.mat.ron`) is enough, the dialog stays in prism-0cz.25; the record summary in the Debug bar (`NaN/Inf in Surface: <fields>`) is enough, the tree is optional and did not go in.

The full `./scripts/check.sh` still does not run because of the author's unversioned `n_body*` files. The same steps as waves 3 and 4 were run on the versioned code only:

- fmt: `git ls-files 'crates/*.rs'` (without the examples) with `rustfmt --edition 2024 --check`; the versioned examples with their own `rustfmt.toml`.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, without features, with `bevy_prism/debug` and with `bevy_prism/inspector` (`material_lab` only with `inspector`).
- tests:
  - `cargo test --workspace --lib --tests`: 67 suites, 332 tests;
  - with `bevy_prism/debug`: 72 suites, 343 tests;
  - with `bevy_prism/inspector`: 72 suites, 343 tests;
  - `cargo test --workspace --doc`: 74 tests;
  - no SKIP; new in this wave: `rocks_glb_versioned`, `prewarm_dynamic`, `hot_vertex_hook_removed`, `dynamic_same_name_conflict`, `hot_kernel_edits_free_copies` and (with `debug`) `view_complexity`.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, without features and with `inspector`.

The versioned examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass` and `material_lab`; offscreen capture, screen locked):
- without features: the 11 that verify print PASS (`material_lab` requires `inspector`); the benchmarks `bench_raw_vs_prism` and `std_bench` exit 0 with their tables (they do not print PASS, as before);
- with `--features inspector`: the 12 that verify print PASS, including `material_lab` and `grass` with `PRISM_INSPECTOR_CHECK=1` (`PRISM_EXIT_AFTER=640`); the two benchmarks exit 0;
- `PRISM_CAPTURE=window` was not run: the screen was locked (the window capture comes back black and becomes SKIP, as in wave 4).

### `rocks.glb` (prism-sjr.26)

- The generator stays in `crates/prism_asset/tests/gltf_remap.rs` (3 UV spheres of radius 0.6, materials `rock_a`, `rock_b` and `grass`). The new test `rocks_glb_versioned` (no GPU) requires `crates/bevy_prism/assets/models/rocks.glb` to be its output, byte for byte, and the referenced textures (`textures/moss.png`, `moss_b.png`, copied to `crates/bevy_prism/assets/textures/`) to be `prism_asset`'s. `PRISM_UPDATE_GOLDEN=1` rewrites them. All generated by us.
- Because it is the same generator, the glTF "rocks" are spheres; the demo's deformed rock is the `.mat.ron` one (an icosphere deformed on the CPU).

### Dynamic material pre-warm (prism-sjr.25)

- `prewarm_dynamic` (`tests/prewarm.rs`): the 6 materials from `prewarm_no_hitch` as `DynamicSurfaceMaterial` (the same definitions and `.wesl`). Control 0 → 18 pipelines, spawn frame 240.9 ms (54× the median); recording: 18 `DynamicSurfaceMaterial` entries in the file; with the file 18 → 18 (**+0**), 6.0 ms (1.29×), same image.
- Finding: the specialization record (`prism_material::record`) is process-global and the tests in the same binary run in parallel across contexts; the three tests that clear or enable it now run one at a time (`RECORD_LOCK`).

### Removing `vertex()`/`Varyings` (prism-sjr.23)

- **Mechanism:** `prism_shader::GatePreview` (`ShaderGate::add_preview`). Before validating a new source, the gate asks the registered previews for the derived shaders that would change with it; it swaps them in `Assets<Shader>` **without an event** (`get_mut_untracked`), validates, and puts the old ones back. `prism_material` registers the templates' preview (the spec with the new hooks, `generate`); the one that actually applies the templates is still `sync_vertex_hooks`, after acceptance.
- `hot_vertex_hook_removed`: without the fix, rejected with ``module `package::materials::rock` has no declaration `Varyings` `` in `prism_gen/rock_vertex.wesl`; with it, accepted, pixels = `rock.wesl` without the hook (Exact), and the hook back = the start (Exact), 0 rejections. With the new templates, the removal only recomposes `main` (the hookless prepass no longer depends on the user module).

### Dynamic materials with the same name (prism-sjr.22)

- The criterion accepted "a clear warning naming both files **or** both draw correctly"; the warning went in. Drawing both would require one `prism_generated` module per definition and one copy of the user module per definition (the `.wesl` imports `prism_generated::<name>`): prism-c9z.11 (Phase 6).
- **Finding:** with two alive, "last one wins" alternated the registered module on every `Modified` (the test saw the two warnings flip-flopping in consecutive frames). Now the definition registered first stays in effect and the new one is ignored (`DynamicDefs::conflicts`, `DefConflict { name, active, ignored }`, warning once per pair). It is only a conflict if **another** live asset uses the old definition; a layout change of the same asset (hot reload) still has no warning (`hot_layout_dynamic` checks this).
- Test `dynamic_same_name_conflict` (`glow.mat.ron` × `glow_boost.mat.ron`).

### `ComputeJob` shader copies (prism-3xc.12)

- `KernelShaderCopies` marks each copy's last frame of use; a system in `PostUpdate`, **outside** the sets with `run_if` (so it also releases after the last job is gone), releases copies unused for `ComputeJobCache::keep_frames` (optional resource, default 120): the copy is removed from `Assets<Shader>` **explicitly** (the `PipelineCache` descriptors hold strong handles to the copy, so dropping Prism's handle was not enough; a finding from the test), the gate forgets the alias (`ShaderGate::forget`) and the render world drops the layout's pipeline core (`sync_dynamic_cores`, in extract).
- Bevy 0.20.1's `PipelineCache` does not remove pipelines. With the shader removed, `remove_shader` sends the copy's pipelines back to the queue (`pipeline_cache.rs:527-534`), which drops the wgpu pipeline; the entry stays waiting for the shader (`ShaderNotLoaded` → retry, `pipeline_cache.rs:911-917`). The rest is in prism-3xc.13 (cross-cutting).
- **Change beyond the bead:** the `ComputeJob` pipeline key no longer includes the WGSL hash. With the hash, every body edit created one more pipeline, and every subsequent edit recompiled all the previous ones (they use the same copy, B2). Without the hash, a body edit recompiles under the same id, as with a typed kernel.
- `hot_kernel_edits_free_copies` (50 edits): 25 body edits, 1 → 1 pipeline; 25 layout edits, at the end 1 copy, 1 core, 1 `Ok` pipeline (26 entries in the cache, 25 queued without wgpu). Control with infinite `keep_frames`: 26 copies, 26 cores, 26 `Ok` pipelines. `compute_job_shader_copies`/`compute_job_pipeline_cores` for diagnostics.

### `Complexity` mode (prism-sjr.30)

- **Path:** `specialize` does not compose shaders, so the measurement happens in the main world. With the mode enabled, `prism_material::complexity` reads the new `prism_material_*_main` pipelines from the tap (`PipelineShaders::stages_since`, a non-consuming read: `take_new` still belongs to the gate), composes the fragment with the variant's defs minus the `PRISM_DEBUG*` ones plus the cache's globals, and stores the size in `prism_debug::complexity` (key: material id + hash of the defs). `specialize_debug` reads the table and puts the size (KB) in the `PRISM_DEBUG_COMPLEXITY` def. A new measurement advances an epoch (bits 16..32 of the debug state, in `DebugKey` only in mode 12) and touches the materials: they re-specialize once. The first frame in the mode comes out dark gray (no measurement).
- Color: "jet" ramp on `log2(KB / 32) / 3` (32 KB blue, 256 KB red). Absolute scale, not relative to the scene, so a material's color does not depend on the others.
- `view_complexity` (golden `debug_view_complexity`): `DbgMat` 74,481 bytes (73 KB, cyan) and `DbgHeavy` (the same Surface with noises, worley, curl, color and SDF from the library) 84,626 bytes (83 KB, warmer): at the center of the spheres, R − B = −162 vs. −57; the re-run golden gives 0/255. The 74,481 is the same main pass size measured in wave 3. The goldens for modes 1–11 did not change (0/255). `view_color` gained an argument; the def goes into every debug fragment (value 0 outside the mode).
- Not checked on the instanced path or with a dynamic material (the same `specialize_debug`): prism-0cz.30.

### `material_lab` demo (prism-sjr.16)

- `crates/bevy_prism/examples/material_lab.rs` (`required-features = ["inspector"]`), assets in `assets/materials/lab/` (`rock.mat.ron`/`.wesl`, `lava.mat.ron`/`.wesl`) and `assets/models/` (`rocks.glb`, `gltf_material_map.ron`).
- **Script** (`PRISM_EXIT_AFTER`), with real events: `ValueChange` on the `moss_amount` slider, `Activate` on Save, `KeyboardInput` F6/F7, `ValueChange<bool>` on the `broken` checkbox. Material and tab selection is via `InspectorUiCommand` (not by clicking the list). Result (debug build, screen locked, offscreen capture):
  - Save: `rock_check.mat.ron`, 1 changed line (`moss_amount: 0.85,` with the line's comment), comments unchanged;
  - slider: the image changes (141,749 bytes); reloading the saved file = the edited frame, **0 bytes** of difference (control: the old in-memory value differs by 141,749);
  - glTF: `rock_a` → `Rock` with albedo `textures/moss.png`, `rock_b` → `Rock` with `textures/moss_b.png` (the same handle as the `/std`'s base texture), `grass` → `StandardMaterial`;
  - F6: 127,816 fragments with NaN/Inf; F7: pixel (1676, 552), material `lava`, `NaN/Inf in Surface: ["emissive"]`; disabling `broken`: 127,816 → 0.
- **Deviations from the §7 criterion:**
  - "reloading gives the same frame (`Exact` golden)": the comparison is capture vs. capture within the example itself (the examples have no goldens on disk), byte for byte, with a control.
  - The script works on a **copy** (`materials/lab/rock_check.mat.ron`, in `.gitignore`, deleted at the end) so as not to touch the versioned file. Without `PRISM_EXIT_AFTER`, the example loads and saves the real `rock.mat.ron`.
  - To reload, the script removes its own save's hash from `SavedHashes` before `AssetServer::reload`: hot reload deliberately ignores the echo of its own save (wave 2).
  - The lava plants the NaN in `emissive` (`sqrt` of a negative in the cracks), not in roughness: a `roughness = NaN` does not reach the color (wave 3 finding), and the demo wants the NaN visible in `NanInf` mode too.
- **Findings:**
  - The Buffers panel requests `ReadBuffer` for the first buffer with the inspector open on any tab; in the demo that buffer was the debug one (a UUID handle), and `get_strong_handle` returns `None` for UUIDs: the bar showed "buffer … does not exist". Fixed in `prism_inspector_core` (UUID handle directly); reading with the tab closed is in prism-0cz.29.
  - The list's `*` (unsaved) does not go away when the file is reloaded (prism-0cz.28).
  - The Debug bar shows the mode from the inspector's `CurrentView`; changing the mode directly via `InspectorCommand::ViewMode` does not update it. The demo uses the inspector's `ViewCommand`.
- Screenshots (`PRISM_INSPECTOR_SHOTS`, checked by eye): `docs/img/phase-4/material_lab_{2_slider,3_saved,4_gltf,5_nan,6_pixel,6_pixel_bar,7_fixed}.jpg`.

### Milestone (prism-sjr.17)

- The guides that §7 listed as `docs/guide/{assets.md, debug.md, inspector.md}`: there is no `assets.md`; materials as data have been in `docs/guide/materials.md` §12 since wave 1 (`.mat.ron`, dynamic, save, hot reload, pre-warm, glTF), and `.kernel.ron` in `advanced-compute.md` §10. The demo went into `inspector.md` §6.
- `CHANGELOG.md` (`[0.4.0]`), README (status, guides, example, screenshots, phases) and the guides updated for v0.4.0.
- Milestone rule: all of prism-sjr's children are closed, except the milestone itself; the leftovers from waves 1–4 were already in beads with a milestone (future phase) and this wave's went in below. Cross-cutting (`prism-3xc`) reviewed: prism-3xc.4, 3xc.5, 3xc.9, 3xc.10, 3xc.11 and prism-aov.46 remain ongoing, unchanged; 3xc.13 was added.

### What remains (beads)

- Phase 5 (prism-0cz): prism-0cz.28 (`*` after reload), prism-0cz.29 (Buffers panel reading with another tab), prism-0cz.30 (`Complexity` on the instanced path and the dynamic material). Already there: 0cz.18–0cz.27 and sjr.27/sjr.28 (reparented in wave 3).
- Phase 6 (prism-c9z): prism-c9z.11 (dynamic materials with the same name drawing correctly).
- Cross-cutting (prism-3xc): prism-3xc.13 (the released copies' pipelines left in the `PipelineCache` queue).
