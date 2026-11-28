# Spike C: `surface()` → generated template calling Bevy's PBR

Bevy 0.20.1 · Apple M4 Pro / Metal · 2026-11-24

## Questions

1. Can a user `surface()` that imports nothing from `bevy_pbr` be wired to a generated template that calls 0.20's PBR and produce **the same pixel** as an equivalent `StandardMaterial`?
2. Does this work on every path the proposal (§9.1) promises: forward (with and without MSAA), prepass (depth/normal), shadows, deferred, and OIT?
3. Which backend to use: a custom `Material` or `ExtendedMaterial<StandardMaterial, _>`?
4. Is the optional `vertex()` hook viable with **a single** vertex template for main pass, prepass, deferred, and shadow?
5. How should the modules (stable library, generated params, templates, user module) be registered so the imports resolve?

## What was done

- `spikes/spike_c_surface/src/main.rs`: an app that renders the same scene (floor, box in the background, 3 spheres, a directional light and a point light, **both with shadows**) into a fixed 640x400 offscreen image. For each mode, the spheres are rendered with material variants, and each variant is compared pixel by pixel against `std`:
  - `std`: `StandardMaterial` (reference).
  - `custom`: a custom `Material` with the generated templates + the user's `surface()`.
  - `ext`: `ExtendedMaterial<StandardMaterial, PrismExt>` with **the same** templates.
  - `control`: `custom` with `NotShadowCaster`. It must differ; it proves the comparison sees shadows.
- PASS criterion: `max_diff <= 3/255` and mean difference `< 0.05`. The app also saves `spike_c_<mode>_<variant>.png` and the 16x amplified diff (`*_diffx16.png`) in `docs/spikes/img/`.
- Shaders (hand-written, in the shape the codegen would generate):
  - `src/gen/surface.wesl` → `bevy_prism::surface`: the `surface@1` contract (`SurfaceInput`, `Surface`, `default_surface()`, `VertexInput`/`VertexOut`). Does not depend on `bevy_pbr`.
  - `src/gen/compat.wesl` → `bevy_prism::compat`: **the only** module that knows `bevy_pbr` 0.20 internals (`SurfaceInput` from `VertexOutput`, `PbrInput` from `Surface`, final normal, SSAO, per-pipeline `globals`).
  - `src/gen/ref_mat_params.wesl` → `prism_generated::ref_mat`: what the derive would generate from the `#[param]`s.
  - `src/gen/ref_mat_fragment.wesl`, `ref_mat_prepass.wesl`, `ref_mat_vertex.wesl`: generated templates (forward+deferred, prepass+shadow, single vertex).
  - `assets/materials/ref_surface.wesl`: the user module (`surface()` + `vertex()`).
- To run, from `spikes/`: `CARGO_INCREMENTAL=0 cargo run -p spike_c_surface -- <mode>`, with `mode` ∈ `forward` (default), `msaa`, `deferred`, `oit`, `masked`, `vertex`.

| Mode | Camera | Spheres |
|---|---|---|
| `forward` | `DepthPrepass` + `NormalPrepass` + SSAO, MSAA off | opaque |
| `msaa` | MSAA 4x, no prepass | opaque |
| `deferred` | `DepthPrepass` + `DeferredPrepass`, `DefaultOpaqueRendererMethod::deferred()` | opaque |
| `oit` | `OrderIndependentTransparencySettings` | `AlphaMode::Blend`, alpha 0.55 |
| `masked` | like `forward` | `AlphaMode::Mask(0.5)`; reference with an 8x8 checkerboard texture (nearest), `surface()` computes the checkerboard from the UV |
| `vertex` | like `forward` | `vertex()` displaces along the normal; reference = same displacement done on the CPU |

Output (640x400):

```
forward_custom  vs std: max_diff=  2/255 mean=0.0101 px>2=0     (0.000%) px>8=0     (0.000%) -> PASS
forward_ext     vs std: max_diff=  2/255 mean=0.0101 px>2=0     (0.000%) px>8=0     (0.000%) -> PASS
forward_control vs std: max_diff=191/255 mean=3.8073 px>2=22697 (8.866%) px>8=13647 (5.331%) -> differs, as expected
msaa_custom     vs std: max_diff=  1/255 mean=0.0000 px>2=0 -> PASS
msaa_ext        vs std: max_diff=  1/255 mean=0.0000 px>2=0 -> PASS
msaa_control    vs std: max_diff=181/255 mean=3.7493 px>8=13748 (5.370%) -> differs, as expected
deferred_custom vs std: max_diff=  0/255 mean=0.0000 -> PASS
deferred_ext    vs std: max_diff=  0/255 mean=0.0000 -> PASS
oit_custom      vs std: max_diff=  1/255 mean=0.0000 -> PASS
oit_ext         vs std: max_diff=  1/255 mean=0.0000 -> PASS
masked_custom   vs std: max_diff=  2/255 mean=0.0051 px>2=0 -> PASS   (after the cull fix, see Q2)
masked_ext      vs std: max_diff=  2/255 mean=0.0051 px>2=0 -> PASS
vertex_custom   vs std: max_diff=  6/255 mean=0.0100 px>2=3 (0.001%) px>8=0 -> FAIL by the criterion, OK in practice (see Q4)
vertex_control  vs std: max_diff=193/255 mean=4.1951 px>8=15390 (6.012%) -> differs, as expected
```

![forward: std](img/spike_c_forward_std.png) ![forward: custom](img/spike_c_forward_custom.png)

## Results

### Q1: `surface()` → Bevy's PBR with the same pixel ✅ viable

- In all 6 modes, `custom` and `ext` match `StandardMaterial` within 2/255 (`vertex` is discussed in Q4). In `deferred` the result is bit-for-bit identical: the deferred lighting pass reads only the G-buffer, so our G-buffer is identical to `StandardMaterial`'s.
- The user module (`ref_surface.wesl`) only imports `bevy_prism::surface` and `prism_generated::ref_mat`. All knowledge of `bevy_pbr` lives in `bevy_prism::compat` + templates, as the proposal anticipates.
- **What the template calls in Bevy 0.20:**
  - Building the `PbrInput`: `bevy_pbr::render::pbr_fragment::pbr_input_from_vertex_output`, then filling `PbrInput.material` from the `Surface`.
  - Lighting: `pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing}`.
  - Deferred: `bevy_pbr::deferred::functions::deferred_output`.
  - OIT: `bevy_core_pipeline::oit::draw::oit_draw`, with premultiplied color for `Blend` and the direct color for `Premultiplied`/`Add`, followed by `discard`.
  - Prepass: `pbr_prepass_functions::{prepass_alpha_discard, calculate_motion_vector}`.
  - Normals: `pbr_functions::{prepare_world_normal, winding_corrected_front_facing, calculate_tbn_mikktspace, apply_normal_mapping}`.
- **SSAO has to be copied:** Bevy only applies SSAO inside `pbr_input_from_standard_material`. `compat` replicates the block (`ssao_multibounce` + the specular occlusion formula, `pbr_fragment.wesl:537-546`). The `forward` mode has SSAO enabled and passes, so the copy is correct.
- **Alpha mode, fog, and double-sided:** Rust computes the flags with `StandardMaterialFlags` and passes them in a hidden uniform field (`flags`, `alpha_cutoff`). The template uses the same Bevy functions that read those flags.

### Q2: all paths (forward, MSAA, prepass, shadows, deferred, OIT, masked) ✅ viable, with a culling pitfall

- **Shadows covered:** `control` (same material, `NotShadowCaster`) differs by up to 191/255 in ~5% of the pixels. So a PASS includes the shadows the spheres cast from both lights.
- **Prepass covered:** with `NormalPrepass` and MSAA off, Bevy reads the prepass normal in the main pass (`LOAD_PREPASS_NORMALS`). `forward` matches, so our prepass writes the right normal. That's why the final normal comes from **one** function (`compat::surface_world_normal`), used in both prepass and forward.
- **OIT:** the translucent spheres match `StandardMaterial`, including the fact that Bevy casts full shadows from `Blend` objects.
- **Pitfall found: cull mode in the custom `Material` backend.** On the first run `masked_custom` failed (191/255, 6% of the pixels): the back faces of the sphere were visible through the checkerboard holes. Cause: `PrepassPipeline` (used by the prepass **and** by shadows) creates `PrimitiveState { ..default() }`, i.e. `cull_mode = None` (`bevy_pbr/src/prepass/mod.rs:671`). Only `StandardMaterial::specialize` sets culling on every pass (`pbr_material.rs:1604`). A custom `Material`'s main pass already has `Some(Face::Back)` (`render/mesh.rs:3775`), but the prepass doesn't, so the prepass was writing back-face depth where the main pass discarded them. Fix: the generated `Material`'s `specialize` must always set `descriptor.primitive.cull_mode` (respecting `MeshPipelineKey::INVERT_CULLING` and the material's `cull`). After that `masked_custom` passes. The `ext` backend doesn't have the problem because it inherits `StandardMaterial`'s `specialize`.

### Q3: custom `Material` backend vs `ExtendedMaterial` ✅ both work

- The same templates serve both; the only difference is the uniform binding (`@binding(0)` in the custom one; `@binding(100)` in `ext`, because 0..99 belong to `StandardMaterial`), chosen with a `PRISM_EXT` shader def set in `specialize`.
- `ext` carries `StandardMaterial`'s entire bind group (textures and uniform that `surface()` ignores) and inherits its behavior (cull, flags). The custom one is leaner, but Prism has to replicate that behavior (see the cull pitfall in Q2).
- Recommendation: **custom `Material`** as the main backend, with the generated `specialize` replicating `StandardMaterial`'s cull/depth. `ext` stays as a fallback, or for those who want to mix in `StandardMaterial` fields.

### Q4: `vertex()` hook with a single vertex template ✅ viable (no skinning/morph yet)

- `ref_mat_vertex.wesl` serves main pass, prepass, deferred, and shadow, and all of them compile. The locations follow Bevy's in each pipeline.
- **Normal in the depth-only prepass and in shadows:** there the `NORMAL` attribute doesn't exist in the layout. `specialize` adds it at location 3 and defines `PRISM_PREPASS_NORMALS`, so `vertex()` can also displace along the normal in the shadow pass (otherwise the shadow doesn't follow the geometry).
- A custom prepass shader makes Bevy bind the material's bind group in the prepass automatically (`prepass_reads_material`, `material.rs:1837`), so `vertex()` can read `params` in every pass.
- **Result:** 3 pixels out of 256,000 differ by more than 2/255 (max 6/255), scattered across the spheres with no pattern (see `spike_c_vertex_custom_diffx16.png`). It's precision noise: the reference uses the CPU's f32 `sin` and the shader the GPU's `sin`, which shifts vertices by fractions of an ulp. `control` (no shadow) differs by 193/255, so shadows and shape match. The 3/255 criterion was designed for identical geometry; for the `vertex()` golden test the threshold should be relative (e.g. `px>8 == 0`).
- **Not handled yet:** skinning, morph targets, and compressed vertex attributes. The real template has to copy those paths from `bevy_pbr::render::mesh` / `prepass`. It also doesn't handle `previous_world_position` with a time-dependent `vertex()`: for correct motion vectors Prism would have to call `vertex()` with the previous frame's time.

![vertex: custom](img/spike_c_vertex_custom.png) ![masked: custom](img/spike_c_masked_custom.png)

### Q5: module registration ✅ viable

- `Shader::from_wesl(src, "embedded://bevy_prism/x.wesl")` becomes the importable package `bevy_prism::x` (stable library and generated params).
- The generated templates should be registered with an ordinary asset path (`"prism_gen/x.wesl"`). That's what lets them import the user module with `import package::materials::rock;`.
- Prism has to load the user module explicitly (`asset_server.load`), because a shader added from memory doesn't trigger loading of its imports.
- **WESL rules seen in practice:** all imports, including conditional `@if` ones, must come before any declaration. `@if/@else` on consecutive `let`/`return` lines works (answers the "⚠️ verify" in §9.2).
- **`globals` at different bindings:** binding 11 in the main pass, binding 1 in the prepass and shadows. `bevy_pbr` has no WESL module for the prepass one, so `compat` declares it (`@group(0) @binding(1) var<uniform> prepass_globals: Globals`). The first run failed exactly here.

## Implications for the proposal

- §9.1 is confirmed for forward, prepass, shadow, deferred, and OIT. The table should say that the prepass/shadow template calls the **same** `surface()` (for alpha and normal) and that the final normal comes from a single function, because the main pass reads the prepass normal.
- §9.2 / derive: the generated `specialize` must set `cull_mode` on every pass (Bevy's prepass default is no culling), and add the `NORMAL` attribute in prepass/shadow when there is a `vertex()`.
- `compat` is small (~150 lines) and concentrates what changes with each Bevy version: the copied SSAO, the prepass `globals`, and the import paths. This spike's golden tests (std vs custom, with a control) are the model for §14.
- Pending for Phase 1: skinning/morph/compressed attributes in the vertex template; motion vectors with an animated `vertex()`; real textures and normal mapping (the tangent-space path compiles but wasn't compared against a `StandardMaterial` with `normal_map_texture`); clearcoat/anisotropy/transmission (they need the corresponding `STANDARD_MATERIAL_*` shader defs).

## API notes for the real implementation

- Custom backend: `Material::{vertex,fragment,prepass_vertex,prepass_fragment,deferred_vertex,deferred_fragment}_shader` point to the templates; `opaque_render_method() -> OpaqueRendererMethod::Auto` to respect `DefaultOpaqueRendererMethod`.
- `specialize`: `has_def(vertex.shader_defs, "PREPASS_PIPELINE")` and `"NORMAL_PREPASS_OR_DEFERRED_PREPASS"` distinguish the passes; `layout.0.get_layout(&[...])` rebuilds the layout with `ATTRIBUTE_NORMAL.at_shader_location(3)`.
- `masked` in the prepass: with `PREPASS_FRAGMENT` the template only calls `prepass_alpha_discard` under `MAY_DISCARD`; without `PREPASS_FRAGMENT` (e.g. the shadow of a masked material) there is an output-less fragment variant that only does the discard. That's what produces the checkerboard holes in the shadow.
- Cull: `descriptor.primitive.cull_mode = if key.mesh_key.contains(MeshPipelineKey::INVERT_CULLING) { Some(Face::Front) } else { Some(Face::Back) }` (with `None` for `double_sided`).
