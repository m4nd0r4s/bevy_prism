# Phase 3 — Design and plan (Surface materials)

> Implementation contract for Phase 3. The implementation must follow these APIs. Changes are allowed as long as they are recorded here, in a **"Wave N — API and deviations"** section per wave (as in Phase 2).
> Base: v0.2.0 (Phase 2) and Bevy **0.20.1**. Vision: `docs/proposal.md` §3, §5.4, §9, §14. Proof of feasibility: `docs/spikes/spike-c-surface.md`, `docs/spikes/spike-d-light.md` and the new spike **P3** (§0.2). Actual API of the previous phases: `docs/phase-1-design.md` and `docs/phase-2-design.md` (with the "Deviations").
> Convention: paths `bevy_pbr/…`, `bevy_render/…` etc. are relative to `~/.cargo/registry/src/index.crates.io-*/<crate>-0.20.1/src/`. Anything not confirmed in the code or at runtime is marked **unverified**.

## 0. Summary and what changes relative to the proposal

### 0.1 Findings in the Bevy 0.20.1 code

| # | Finding | Evidence | Consequence for the proposal |
|---|---|---|---|
| A1 | The `Material` trait lives in **`bevy_pbr`**, not in `bevy_material`. `bevy_material` only has the type-erased part: `MaterialProperties`, `AlphaMode`, `OpaqueRendererMethod`, `RenderPhaseType`, keys and `specialize::*`. | `bevy_pbr/material.rs:147`; `bevy_material/lib.rs:20-…` | §9.2 ("impl Material (crate `bevy_material`)") is wrong: the derive generates `impl bevy::pbr::Material`. The compat re-exports it. |
| A2 | `enable_prepass()`, `enable_shadows()` and `enable_oit()` are **functions without `&self`** (per type, not per instance). `alpha_mode(&self)`, `depth_bias(&self)`, `opaque_render_method(&self)` and `reads_view_transmission_texture(&self)` are per instance. | `bevy_pbr/material.rs:162-212` | Per-instance `blend` cannot enable/disable prepass/shadows; those are **type** attributes (`#[material(shadows = false)]`). Per entity, use `NotShadowCaster`. |
| A3 | The prepass and the shadows use the **same** `PrepassPipelineSpecializer` and call the user's `specialize`; the prepass `PrimitiveState` comes with `..default()` (no cull). | `bevy_pbr/prepass/mod.rs:378-386`, `:671-676` | Confirms spike C's pitfall: the generated `specialize` always sets `cull_mode`. |
| A4 | With a custom prepass, Bevy also binds the material bind group in the depth-only prepass (`prepass_reads_material`), and loses that case's batching shortcut. | `bevy_pbr/material.rs:1833-1844`; `prepass/mod.rs:430-438` | Cost accepted; documented. |
| A5 | OIT is applied in `MaterialPipelineSpecializer` only for `Blend`/`Premultiplied`/`Add` with `MeshPipelineKey::OIT_ENABLED` and `enable_oit()`; it removes the target's blend, disables depth write and defines `MATERIAL_OIT_ENABLED`. `Multiply` does not use OIT. A camera with MSAA + OIT only produces a warning. | `bevy_pbr/material.rs:541-563`; `bevy_core_pipeline/oit/mod.rs:136` | OIT template identical to `pbr.wesl` (§3.5). |
| A6 | **`GpuComponentArrayBuffer`** (new in 0.20): component → shared `ShaderBuffer`, indexed by `MeshTag`, managed by Bevy. Overwrites a user `MeshTag` with a warning; only **one** per entity. | `bevy_render/gpu_component_array_buffer.rs:36-226`; `bevy_mesh/components.rs:183-205`; example `examples/shader/gpu_component_array_buffer.rs` | §9.5 is ready: `#[instance]` = generated `GpuComponentArrayBuffer`. The "⚠️ check conflict with `MeshTag`" is answered: the conflict exists and Bevy itself detects it. |
| A7 | `AsBindGroup` bindless does **not** support plain buffers (only `uniform(.., binding_array)` and storage with `binding_array`), and is only enabled with `#[bindless]`. Bindless textures become indices into a global `binding_array`. | `bevy_render/render_resource/bind_group.rs:364-392`; `material_bind_groups.rs:2198-2205` | §9.2 ("bindless when it fits") does not apply to Phase 3: materials with `#[storage]`/globals/`#[instance]` are **non-bindless**. Bindless stays opt-in and for later (R6). |
| A8 | The material uses `@group(3)`; groups 0 (view), 1 (view binding arrays) and 2 (mesh) belong to Bevy. WebGPU limits to 4 groups. | `bevy_pbr/material.rs:75`, `:581-588` | Globals and per-instance data **must** go into the material bind group (group 3). There is no free group. |
| A9 | The shadow passes (`per_view_shadow_pass`/`shared_shadow_pass`) run **inside `Core3d`**, ordered only against the construction of the indirect parameters, and **not** against `Core3dSystems::Prepass`. | `bevy_pbr/lib.rs:411-430`; `bevy_pbr/render/gpu_preprocess.rs:540-576`; `bevy_core_pipeline/core_3d/mod.rs:146-166` | Prism's `BeforePrepass` executor (`.before(Core3dSystems::Prepass)`, `prism_compute/src/render.rs:158` in the current working tree; 153 at HEAD) does **not** guarantee running before the shadows. Fix in the compat (§3.7, R2). |
| A10 | `GpuShaderBuffer` registers in `RenderChangedShaderBuffers` when the wgpu buffer changes identity (resize), and the material bind group allocator invalidates the bind groups that use it. | `bevy_render/storage.rs:280-290`; `material_bind_groups.rs:698-719` | `GpuBuffer::resize` on a material `#[storage]` works without Prism code. |
| A11 | `forward_io::{Vertex, decompress_vertex}` and `prepass::io::{Vertex, decompress_vertex}` are importable and handle 0.20's **compressed** attributes. `mesh.wesl` shows the skinning/morph path to copy. | `bevy_pbr/render/forward_io.wesl:1-90`; `prepass/io.wesl:1-80`; `render/mesh.wesl:34-100` | Resolves spike C's "compressed attributes" open item (vertex template). |
| A12 | `deferred_gbuffer_from_pbr_input` packs base color (8-bit sRGB), roughness, reflectance, metallic, occlusion, clearcoat (outside WebGL2), emissive (rgb9e5) and octahedral normal. It does **not** store anisotropy, transmission or alpha. `StandardMaterial` forces `Forward` with diffuse transmission. | `bevy_pbr/deferred/functions.wesl:21-86`; `pbr_material.rs:1426-1440` | Materials with transmission/anisotropy/subsurface leave deferred automatically (§3.4). |
| A13 | `pbr_input_from_standard_material` reads the `StandardMaterial` bindings; for a custom `Material`, the path is `pbr_input_from_vertex_output` + filling `PbrInput.material` (as in spike C). SSAO is only applied inside the former. | `bevy_pbr/render/pbr_fragment.wesl:34-68`, `:71-78`, `:537-546` | Keeps spike C's `compat`. |
| A14 | Bevy's `pbr.wesl` also calls `visibility_range_dither` and `apply_decals` (clustered decals), which spike C's template did not call. | `bevy_pbr/render/pbr.wesl` (fragment) | The final template calls both (§3.2). |
| A15 | The `compute_mesh` example writes a render-only `Mesh` directly into the `MeshAllocator` slabs (`MeshAllocatorSettings::extra_buffer_usages = STORAGE`) and draws it with any material. | `bevy/examples/shader_advanced/compute_mesh.rs`; `bevy_render/mesh/allocator.rs:72` | Recommended path for `GpuMesh` (prism-qzi.26), with PBR, prepass and shadows for free (§3.8). |

### 0.2 Spike P3 (`spikes/spike_p3_material`) ✅

Run on 2026-11-24 (M4 Pro, Metal), `CARGO_TARGET_DIR=target/spikes3 CARGO_INCREMENTAL=0` (cold Bevy build: 3 min 05 s):

```
quad 0: pixel [188, 0, 0] expected [188, 0, 0] -> diff 0
quad 1: pixel [0, 188, 0] expected [0, 188, 0] -> diff 0
quad 2: pixel [0, 0, 188] expected [0, 0, 188] -> diff 0
PASS spike_p3_material
```

It proves, in a single app, against Bevy 0.20.1:

1. **`AsBindGroup` by delegation:** the material implements `AsBindGroup` by delegating every method to a shadow struct with `#[derive(AsBindGroup)]`. That way Prism's derive does not reimplement `BindGroupBuilder`.
2. **Globals in the material group:** a shared `ShaderBuffer`, bound as `var<storage, read>` with `@group(constants::PRISM_GLOBALS_GROUP) @binding(constants::PRISM_GLOBAL_WEATHER)`. Both values are `UInt` shader defs set by `specialize`. The same WESL module works for any pipeline (`bevy_shader/shader_cache.rs:249-286` turns every `UInt`/`Int` def into `constants::`).
3. **`#[instance]` via `GpuComponentArrayBuffer`:** three entities with the **same** material and different colors, read with `mesh_functions::get_tag(instance_index)` in the fragment. The `Changed<…>` filter works.
4. **User varyings:** the template declares its own IO (Bevy fields at the same locations + flattened varyings starting at location 10), the user's `vertex()` receives a `ptr<function, Varyings>` across modules, and the fragment rebuilds `forward_io::VertexOutput` to call `pbr_input_from_vertex_output` + `apply_pbr_lighting`. The vertex template uses `forward_io::{Vertex, decompress_vertex}`.

**Unverified in spike P3:** that the three entities come out in a single draw (the Bevy example claims so); the same custom IO in the prepass.

## 1. General rules (the same as Phases 1–2, plus these)

- **Phase 3 crates:** `prism_material` (core), `prism_macros` (new derives), `prism_shader` (WESL library), `prism_bevy_compat` (new `material` module + `compat` WESL), `prism_test` (golden), `prism_instances` (GpuMesh + instanced path), `prism_compute` (globals in kernels and shadow edges), `bevy_prism` (umbrella, examples).
- **Boundary:** only `prism_bevy_compat` imports `bevy::pbr::{MaterialPipeline, MaterialPipelineKey, MeshPipelineKey, StandardMaterialFlags, …}`, `bevy::render::render_resource::*`, `bevy::render::gpu_component_array_buffer::*` and `bevy::render::storage::*`. All WESL that imports `bevy_pbr::*` or `bevy_core_pipeline::*` lives in `prism_bevy_compat/src/wesl/` (the generated templates too). `tests/boundary.rs` gains an equivalent check for `.wesl`: outside the compat, no `import bevy_pbr` / `import bevy_core_pipeline`.
- **Recovery:** no GPU handles kept between frames (the material pipeline belongs to Bevy; Prism only creates `ShaderBuffer`s and `Shader`s, which are assets).
- **Disk:** `CARGO_INCREMENTAL=0`, never `cargo clean`, stop with less than 3 GB free, no commits. GPU tests print `SKIP` without an adapter.
- **Language:** rustdoc and WESL comments in Portuguese; identifiers in English. *(Superseded: English is now the official language for everything; see `AGENTS.md`.)*
- `./scripts/check.sh` green at the end of each wave.

## 2. The `bevy_prism::surface@1` contract

### 2.1 WESL module (stable)

Registered as `embedded://bevy_prism/surface.wesl` (module `bevy_prism::surface`). It imports **nothing** from Bevy. Source in `crates/prism_material/src/wesl/surface.wesl`, also published to `target/prism/wesl/` for wgsl-analyzer.

```wesl
// bevy_prism::surface — surface@1 contract
const SURFACE_CONTRACT_VERSION: u32 = 1u;

const NORMAL_SPACE_TANGENT: u32 = 0u;   // default: tangent-space normal map, (0,0,1) = no perturbation
const NORMAL_SPACE_WORLD: u32 = 1u;

struct SurfaceInput {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,      // geometric, normalized, already corrected for double-sided/back face
    world_tangent: vec4<f32>,     // (1,0,0,1) without tangents
    uv: vec2<f32>,                // (0,0) without UV_0
    uv_b: vec2<f32>,              // = uv without UV_1
    color: vec4<f32>,             // (1,1,1,1) without vertex color
    view_dir: vec3<f32>,          // from the fragment to the camera (Bevy's V)
    screen_uv: vec2<f32>,         // [0,1] in the viewport
    frag_coord: vec4<f32>,        // @builtin(position)
    is_front_facing: bool,
    instance_index: u32,          // the USER's instance index: GpuInstances → instance; plain mesh → 0
    tag: u32,                     // MeshTag (or the #[instance] slot)
    time: f32,                    // Bevy's globals.time
}

struct Surface {
    base_color: vec3<f32>,  alpha: f32,
    metallic: f32,          roughness: f32,   reflectance: f32,
    normal: vec3<f32>,      normal_space: u32,
    emissive: vec3<f32>,    occlusion: f32,
    clearcoat: f32,         clearcoat_roughness: f32,          // feature `clearcoat`
    anisotropy: f32,        anisotropy_dir: vec2<f32>,         // feature `anisotropy`
    transmission: f32,      thickness: f32,     ior: f32,      // feature `transmission`
    subsurface: f32,                                           // feature `subsurface` (= diffuse transmission)
    custom: vec4<f32>,      // free: read by light() (Phase 5) and by the inspector; ignored by Lit
}

fn default_surface() -> Surface;   // same defaults as StandardMaterial (pbr_types::standard_material_new)

struct VertexInput {
    local_position: vec3<f32>,
    local_normal: vec3<f32>,      // (0,1,0) if the mesh has no normals
    local_tangent: vec4<f32>,
    uv: vec2<f32>, uv_b: vec2<f32>, color: vec4<f32>,
    world_from_local: mat4x4<f32>,     // already skinned, if applicable
    normal_from_local: mat3x3<f32>,    // inverse-transpose (with non-uniform scale)
    instance_index: u32,               // same meaning as in SurfaceInput
    tag: u32,
    time: f32,                         // in the motion-vector prepass: previous frame's time (§3.3)
}

struct VertexOut {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    world_tangent: vec4<f32>,
    uv: vec2<f32>, uv_b: vec2<f32>, color: vec4<f32>,
}

fn default_vertex(in: VertexInput) -> VertexOut;   // transforms local → world with the input's matrices
fn local_to_world(in: VertexInput, p: vec3<f32>) -> vec3<f32>;
fn local_to_world_normal(in: VertexInput, n: vec3<f32>) -> vec3<f32>;
```

**User functions** (in the module pointed to by `#[material(shader = "...")]`), detected by reflection:

| Signature | Required | Notes |
|---|---|---|
| `fn surface(in: SurfaceInput) -> Surface` | yes | Called in forward, deferred, prepass (alpha/normal) and shadows of masked materials. |
| `fn vertex(in: VertexInput) -> VertexOut` | no | A single function for all passes. Without it, the template uses `default_vertex`. |
| `struct Varyings { … }` + `fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut` + `fn surface(in: SurfaceInput, v: Varyings) -> Surface` | no | `f32`/`i32`/`u32` scalars/vectors (integers become `@interpolate(flat)`); at most **6** fields (locations 10–15; WebGPU guarantees 16). Proven in spike P3. |

**Deviation from the proposal (§3/§9.1):** `VertexOut` is in **world space** (as the grass example uses) and `VertexInput` carries the matrices. Spike C used local space; world space is needed for instances that position themselves (grass) and so as not to hide skinning.

**Deviation:** `subsurface_color` is dropped from v1 (Bevy 0.20 has no equivalent; diffuse transmission uses the base color). It may come back in a v1.x as a new field (see §2.4).

### 2.2 `Surface` → `PbrInput` mapping (in the `compat`, not in the contract)

| `Surface` | `PbrInput` (Bevy 0.20.1, `pbr_types.wesl:3-31`, `:96-124`) | Condition |
|---|---|---|
| `base_color`, `alpha` | `material.base_color = vec4(base_color, alpha)` | always; `alpha_discard` applies `Mask`/opaque |
| `metallic` | `material.metallic` | |
| `roughness` | `material.perceptual_roughness` | |
| `reflectance` | `material.reflectance = vec3(reflectance)` | Bevy uses `vec3` (specular tint); v1 exposes a scalar |
| `normal`, `normal_space` | `N` via `compat::surface_world_normal` (`calculate_tbn_mikktspace` + `apply_normal_mapping` with `s.normal*0.5+0.5`) | with `LOAD_PREPASS_NORMALS`, `N` comes from the prepass, written by the same function (spike C) |
| `emissive` | `material.emissive = vec4(emissive, 0.0)` | `.a` = exposure weight (0, like the `StandardMaterial` default) |
| `occlusion` | `diffuse_occlusion = vec3(occlusion)`, then `min` with SSAO + `specular_occlusion` (block copied from `pbr_fragment.wesl:537-546`) | |
| `clearcoat`, `clearcoat_roughness` | `material.clearcoat`, `material.clearcoat_perceptual_roughness`, `clearcoat_N = N` | def `STANDARD_MATERIAL_CLEARCOAT` |
| `anisotropy`, `anisotropy_dir` | `material.anisotropy_strength/rotation` + `anisotropy_T/B` (block copied from `pbr_fragment.wesl:629-680`) | def `STANDARD_MATERIAL_ANISOTROPY` + tangents |
| `transmission`, `thickness`, `ior` | `material.specular_transmission`, `thickness`, `ior` | defs `STANDARD_MATERIAL_SPECULAR_TRANSMISSION` (only with `MeshPipelineKey::VIEW_TRANSMISSION_TEXTURE`) and `…_DIFFUSE_OR_SPECULAR_TRANSMISSION`; `reads_view_transmission_texture() = true`; removes `LOAD_PREPASS_NORMALS` (like `pbr_material.rs:1587-1597`) |
| `subsurface` | `material.diffuse_transmission` | defs `STANDARD_MATERIAL_DIFFUSE_TRANSMISSION` + `…_OR_…`; forces `Forward` |
| `custom` | not mapped | |
| (Rust) `blend`, `double_sided`, `fog`, `Unlit` model | `material.flags` (`StandardMaterialFlags`) + `alpha_cutoff`, in a hidden uniform field | as in spike C |

`Unlit`: the compat sets `STANDARD_MATERIAL_FLAGS_UNLIT_BIT` and `base_color = base_color + emissive`; forward skips `apply_pbr_lighting` (like `pbr.wesl`) and deferred writes the color into the emissive channel (`deferred/functions.wesl:54-58`).

### 2.3 Stable shader defs (part of the contract)

The user module can use with `@if`: `PRISM_PREPASS` (prepass and shadows), `PRISM_DEFERRED`, `PRISM_FORWARD`, `PRISM_OIT`, `PRISM_GPU_INSTANCES`, the material's `#[variant]`s (§4.3) and `HAS_<FIELD>` for the `Option<Handle<Image>>`s. Distinguishing **shadow** from **depth prepass** is **unverified** (`PrepassPipeline` does not set its own def for shadows; `prepass/mod.rs:400-600`). It stays out of v1.

### 2.4 Stability and versioning

- **Stable within `@1`:** names, types and semantics of the fields above; `surface()`/`vertex()` signatures; `default_surface()`/`default_vertex()`; the defs in §2.3; the module names `bevy_prism::surface` and `prism_generated::<name>::material` (§4.2).
- **Compatible change (v1.x):** adding fields to `Surface`/`SurfaceInput`/`VertexInput` with a default, new functions and defs. **Rule for the user:** always create `Surface`/`VertexOut` via `default_surface()`/`default_vertex()`. A literal constructor (`Surface(...)`) is not supported and breaks between minors.
- **Incompatible (v2):** removing/renaming/changing the type of a field, changing space semantics (tangent/world, local/world), changing signatures. v2 becomes a new module, `bevy_prism::surface2`, and the material chooses with `#[material(contract = 2)]` (default `1`). Both coexist for at least one Prism minor version.
- **Not part of the contract:** the `compat`, the templates, Bevy's bindings, the pass order. They change with Bevy; the golden tests (§6) are the safety net.
- **Source of truth:** `docs/surface-contract.md` (deliverable of prism-aov.3) with this section, the §2.2 table and the policy above. The `SURFACE_CONTRACT_VERSION` constant lets a test check that doc and module agree.

## 3. Codegen per pass

### 3.1 Files

| Module / file | Registration | Owner | Contents |
|---|---|---|---|
| `bevy_prism::surface` | `embedded://bevy_prism/surface.wesl` | `prism_material` | contract (§2.1) |
| `bevy_prism::compat` | `embedded://bevy_prism/compat.wesl` | `prism_bevy_compat/src/wesl/compat.wesl` | `surface_input`, `pbr_input_from_surface`, `surface_world_normal`, `time()`, `prepass_globals` (binding 1 in the prepass), SSAO, anisotropy; an evolution of `spikes/spike_c_surface/src/gen/compat.wesl` (148 lines) |
| `prism_generated::<name>` | `embedded://prism_generated/<name>.wesl` | generated by the derive | structs, bindings, `material::*`, template IO (§4.2) |
| per-material templates | asset path `prism_gen/<name>_{vertex,fragment,prepass}.wesl` (so they can import `package::<user module>`, spike C Q5) | generated from `prism_bevy_compat/src/wesl/templates/*.wesl.in` | §3.2–3.6 |

The templates are text with markers (`{{USER_MODULE}}`, `{{GEN_MODULE}}`, `{{VARYINGS_FIELDS}}`, `{{VARYINGS_PACK}}`/`{{VARYINGS_UNPACK}}`, `{{HAS_VERTEX_HOOK}}`) filled in from Rust by `prism_material::codegen` (testable on the CPU). A material with neither `vertex()` nor `Varyings` uses the same templates with empty markers. The user module is loaded explicitly with `asset_server.load` (spike C Q5).

### 3.2 Forward (`*_fragment.wesl`, also used in deferred)

```wesl
@fragment
fn fragment(pin: PrismVertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let in = gen::to_bevy_vertex_output(pin);                  // rebuilds forward_io::VertexOutput (spike P3)
    @if(VISIBILITY_RANGE_DITHER) pbr_functions::visibility_range_dither(in.position, in.visibility_range_dither);
    gen::set_tag(pin);                                          // material::instance() (§4.4)
    let s = user::surface(compat::surface_input(in, is_front) /*, varyings */);
    var p = compat::pbr_input_from_surface(in, is_front, s, gen::params.flags, gen::params.alpha_cutoff);
    p.material.base_color = pbr_functions::alpha_discard(p.material.flags, p.material.alpha_cutoff, p.material.base_color);
    decal::clustered::apply_decals(&p);
    @if(PREPASS_PIPELINE)  { return deferred::functions::deferred_output(in, p); }
    var out: FragmentOutput;
    out.color = select(pbr_functions::apply_pbr_lighting(p), p.material.base_color, unlit(p));
    out.color = pbr_functions::main_pass_post_lighting_processing(p, out.color);
    @if(MATERIAL_OIT_ENABLED) { /* §3.5 */ }
    return out;
}
```

Bevy functions called (0.20.1 paths): `bevy_pbr::render::pbr_fragment::pbr_input_from_vertex_output`, `bevy_pbr::render::pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing, visibility_range_dither, prepare_world_normal, winding_corrected_front_facing, calculate_tbn_mikktspace, apply_normal_mapping, calculate_view}`, `bevy_pbr::decal::clustered::apply_decals`, `bevy_pbr::ssao::utils::ssao_multibounce`, `bevy_pbr::render::pbr_lighting::perceptualRoughnessToRoughness`, `bevy_pbr::render::mesh_view_bindings::{view, globals, screen_space_ambient_occlusion_texture}`, `bevy_pbr::render::mesh_bindings::mesh`.

### 3.3 Vertex (`*_vertex.wesl`, a single one for main, prepass, deferred and shadow)

- Input: `forward_io::Vertex` + `decompress_vertex` in the main pass; `prepass::io::Vertex` + `decompress_vertex` in the prepass (`@if(PREPASS_PIPELINE)`). This covers 0.20's compressed attributes (A11).
- Morph and skinning: copied from `render/mesh.wesl:10-60` (`morph::{morph_position, morph_normal, morph_tangent}`, `skinning::{skin_model, skin_normals}`). The resulting `world_from_local` goes into `VertexInput`.
- Calls `user::vertex(in[, &vary])` or `default_vertex(in)`. Writes `world_position`, `position = view_transformations::position_world_to_clip(..)`, normal/tangent/uv/color according to the pipeline defs, `instance_index` and the varyings.
- **Motion vectors** (`MOTION_VECTOR_PREPASS`): calls the hook a second time with `mesh_functions::get_previous_world_from_local` and `time = globals.time - globals.delta_time` → `previous_world_position`. Resolves spike C's open item (animated vertex). Cost: the hook runs 2× only in that prepass.
- **Normal in the depth-only prepass/shadow:** `specialize` adds `ATTRIBUTE_NORMAL` at location 3 and the `PRISM_PREPASS_NORMALS` def (spike C), only when the material has `vertex()`.
- `cull_mode` in every pass in `specialize` (A3).

### 3.4 Prepass, shadow and deferred

| Pass | Shader | `Material::` | What runs |
|---|---|---|---|
| Depth/normal/motion prepass | `prepass_vertex_shader` = vertex template; `prepass_fragment_shader` = `*_prepass.wesl` | `enable_prepass()` = `#[material(prepass = true)]` (default) | With `PREPASS_FRAGMENT`: `surface()` → `prepass_alpha_discard` (under `MAY_DISCARD`), normal via `compat::surface_world_normal`, motion vector via `pbr_prepass_functions::calculate_motion_vector`, `frag_depth` under `UNCLIPPED_DEPTH_ORTHO_EMULATION`. Without `PREPASS_FRAGMENT` (masked material shadow): an output-less variant that only does the discard (spike C). |
| Shadow | same shaders as the prepass (Bevy uses `PrepassPipeline` for shadows, `prepass/mod.rs:624-662`) | `enable_shadows()` = `#[material(shadows = true)]` (default) | `vertex()` + discard if masked. |
| Deferred | `deferred_vertex_shader` = vertex template; `deferred_fragment_shader` = `*_fragment.wesl` with `PREPASS_PIPELINE` | `opaque_render_method()` | `deferred::functions::deferred_output(in, pbr_input)`. Bit-for-bit identical to `StandardMaterial` in spike C. |

`opaque_render_method()`: `Auto` (respects `DefaultOpaqueRendererMethod`), but **`Forward`** if the material has the `transmission`, `subsurface` or `anisotropy` features, or `#[material(render_method = Forward)]` (A12).

### 3.5 OIT

Same as `bevy_pbr/render/pbr.wesl`: with `MATERIAL_OIT_ENABLED`, `Blend` → `oit_draw(in.position, vec4(rgb * a, a))`; `Premultiplied`/`Add` → `oit_draw(in.position, color)` (`premultiply_alpha` has already premultiplied); then `discard`. Import: `bevy_core_pipeline::oit::draw::oit_draw`. `enable_oit()` = `#[material(oit = true)]` (default). The camera needs `OrderIndependentTransparencySettings` and `Msaa::Off` (A5). `Multiply` stays in the sorted `Transparent3d`.

### 3.6 Generated `specialize` (Rust, in `prism_material`, via compat)

In order: (1) the pass's `PRISM_*` defs (§2.3) and `PRISM_GLOBALS_GROUP = 3` + `PRISM_GLOBAL_<NAME> = slot` (§5); (2) `STANDARD_MATERIAL_*` defs for the declared features (and only with `VIEW_TRANSMISSION_TEXTURE` for specular transmission); (3) `#[variant]` defs from `key.bind_group_data`; (4) `cull_mode` (from `cull`, `double_sided` and `MeshPipelineKey::INVERT_CULLING`, like `pbr_material.rs:1600-1613`); (5) `depth_stencil`: `depth_write_enabled`, `depth_compare` (`depth_test = false` → `Always`; Bevy uses reversed Z, `GreaterEqual`) and `bias.constant`; (6) vertex layout with `NORMAL` in the prepass when there is a `vertex()`; (7) the user's `#[material(specialize = my_fn)]` hook, last.

### 3.7 Materials that read compute (`#[storage]`) and the graph

- Each material **asset** with `#[storage]`/`#[storage_texture]` gets a hidden entity (`MaterialConsumer<M>`, one per `AssetId<M>`, created/updated/removed by a system in `PostUpdate` before `PrismComputeSystems::Graph`) with `GpuConsumer { stage, reads }`. It is one entity per material, not per mesh: 1000 rocks with the same material are one graph node.
- `stage = BeforePrepass` if the material has prepass or shadows (`vertex()`/`surface()` run in them); otherwise `AfterPrepass` (main pass only). By Phase 2's inference rules, a **global** job that writes the buffer goes to `FrameStart` (before all cameras and shadows).
- **Required fix (A9):** the `BeforePrepass` executor gains `.before(per_view_shadow_pass::<false>)` and `.before(shared_shadow_pass::<false>)` (public systems, `bevy::pbr::*`), in the compat (`prism_bevy_compat::schedule::shadow_passes()`), registered in `prism_compute/src/render.rs`. Without it, a **per-camera** job that feeds the geometry (grass) may run after the shadows. Verified in the code; **unverified** at runtime → GPU test in wave 3.
- **Deviation from proposal §3:** grass culling cannot be in `GpuStage::AfterPrepass` if the grass has prepass or shadows (its own prepass/shadow would read the buffer before the culling). Two documented options: `BeforePrepass` (the example's default), or `AfterPrepass` + `#[material(prepass = false, shadows = false)]` for occlusion culling with the depth.
- Shadows use the buffer that the **camera's** culling produced: blades outside the camera frustum cast no shadow. Document it. **v0.3.2:** resolved with per-cascade culling (`RunInShadowViews` + `GpuInstances::per_view`; see "Deviations (v0.3.2)").

### 3.8 `GpuInstances` and `GpuMesh` with surface materials

- **`GpuMesh` (prism-qzi.26), recommended via the `compute_mesh` example's path (A15):** `GpuMesh::new(capacity_vertices, capacity_indices, layout)` creates a `RENDER_WORLD` `Mesh` at the maximum size; Prism enables `MeshAllocatorSettings::extra_buffer_usages |= STORAGE`; a graph node resolves, in the render world, `MeshAllocator::mesh_vertex_slice/mesh_index_slice` and hands the kernel a `#[mesh(write)] out: GpuMeshBinding` binding (slab + `DataRanges`) with write access to `GpuResource::Mesh(AssetId<Mesh>)` (new variant in `prism_graph`). The draw is a plain `Mesh3d`: any material, PBR, prepass and shadows. Limits: fixed count (the unused tail gets degenerate triangles; there is **no** indirect count on this path); manual AABB (`Aabb`) or `NoFrustumCulling`; uncompressed layout. **Unverified:** whether `MeshAllocator` preserves a render-only mesh's data when the slab is reallocated (if not, the job must run again; use `RerunOnRecovery` + a Prism event).
- **`GpuInstances` + `SurfaceMaterial` (grass):** Bevy's mesh pipeline **cannot** be used. The `instance_index` builtin indexes `mesh[]` (`MeshUniform`); a draw with `instance_count = N` would read `mesh[i+1..]` from other entities, and WGSL has no `first_instance`. Recommendation: `prism_instances` specializes `MeshPipeline` with the material layout in group 3, swaps group 2 for its own (`world_from_local`, flags and the instance buffer) and compiles the **same** templates with `PRISM_GPU_INSTANCES` (the `compat` reads transform/flags from Prism's group instead of `mesh[]`, and `SurfaceInput.instance_index` becomes the instance index). In v0.3: main pass only (a `Transparent3d` item without blend, as in Phase 2, receiving light and shadows with full PBR), **without** prepass and **without** casting shadows. Prepass/shadow (binned phases `Opaque3d`/`Shadow`) go into a new bead. **Unverified**; it is the phase's biggest risk (R1). **v0.3.2 (prism-aov.22):** done, with `NonMesh` items in the binned phases `Shadow`/`Opaque3dPrepass`/`AlphaMask3dPrepass`/`Opaque3dDeferred`/`AlphaMask3dDeferred` (see "Deviations (v0.3.2)").

## 4. `#[derive(SurfaceMaterial)]`

### 4.1 Attributes

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/rock.wesl",          // user module (asset)
    model = Lit,                              // Lit | Unlit   (Custom: Phase 5)
    blend = Opaque,                           // Opaque | Masked(0.5) | AlphaBlend | Premultiplied | Additive | Multiply | AlphaToCoverage
    cull = Back,                              // Back | Front | None
    double_sided = false, fog = true,
    depth_write = true, depth_test = true, depth_bias = 0.0, sort_bias = 0.0,
    prepass = true, shadows = true, oit = true,          // per TYPE (A2)
    render_method = Auto,                     // Auto | Forward | Deferred
    features(clearcoat, anisotropy, transmission, subsurface),   // enables the STANDARD_MATERIAL_* (cost)
    globals(Weather),                         // MaterialGlobals bound to this material (§5)
    contract = 1,
    name = "rock",                            // default: the type's snake_case → prism_generated::rock
    specialize = my_specialize,               // optional, runs last
)]
struct Rock { .. }
```

| Field attribute | Field type | Generates |
|---|---|---|
| `#[param]` / `#[param(range = a..=b, ui = "slider")]` | `GpuLayout` + `UNIFORM_OK` (`f32`, `Vec2..4`, `LinearRgba` → `vec4`, `u32`, `Mat4`, `GpuType` structs) | field in the `<Name>Params` uniform (binding 0); `range`/`ui` are metadata for the inspector (Phase 4) |
| `#[texture]`, `#[texture(srgb)]`, `#[texture(normal_map)]`, `#[texture(dim = "cube", sampler = "nearest")]` | `Handle<Image>` / `Option<Handle<Image>>` | `var <field>: texture_2d<f32>` + `<field>_sampler`; `Option` → def `HAS_<FIELD>` and `FallbackImage`; `srgb`/`normal_map` only validate the format (warning) |
| `#[storage(read)]` | `GpuBuffer<T>` (`T: GpuType`) | `var<storage, read> <field>: array<T>`; consumer node in the graph (§3.7) |
| `#[storage_texture(read)]` | `GpuTexture` | `texture_storage_2d<fmt, read>` (format from reflection/attribute) |
| `#[variant]` | `bool`, `GpuEnum` enum, `u32` | shader def via `ShaderDefSource` (Phase 1): `@if(NAME)` / `constants::NAME`; part of the specialize key |
| `#[instance]` | any `GpuType` | field of `<Name>Instance` (generated component, §4.4) |
| `#[blend]` | `Blend` | overrides the type's `blend` per instance (`alpha_mode(&self)`) |
| no attribute | any | ignored by the GPU (CPU-only data) |

Writing to storage from a material (`#[storage(read_write)]`) is not supported in v0.3 (vertex/fragment with writes require features and break batching); compile error with a suggestion.

### 4.2 What the derive generates

For `Rock` (§4.5):

```rust
// (hidden) shadow struct; Bevy's AsBindGroup by delegation (spike P3)
#[derive(AsBindGroup)] #[bind_group_data(RockKey)]
struct __RockBindings {
    #[uniform(0)] params: RockParams,                 // generated GpuType: #[param] fields + flags: u32 + alpha_cutoff: f32
    #[texture(1)] #[sampler(2)] albedo: Handle<Image>,
    #[texture(3)] #[sampler(4)] normal: Option<Handle<Image>>,
    #[texture(5)] #[sampler(6)] moss: Handle<Image>,
    #[storage(100, read_only)] instances: Handle<ShaderBuffer>,   // GpuComponentArray<RockInstance>
    #[storage(110, read_only)] g_weather: Handle<ShaderBuffer>,   // globals, slots 110..
}
#[derive(Clone, PartialEq, Eq, Hash)] struct RockKey { variants: u64 /* + cull, depth etc. */ }
impl AsBindGroup for Rock { /* delegates to self.__bindings() */ }
impl bevy::pbr::Material for Rock { /* generated shaders, alpha_mode, enable_*, opaque_render_method, depth_bias, specialize */ }
impl prism_material::SurfaceMaterial for Rock { const NAME: &str = "rock"; fn generated_module() -> String; fn templates() -> Templates; fn consumer(&self) -> Option<GpuConsumer>; .. }
#[derive(Component, Clone, Copy)] struct RockInstance { wetness: f32 }   // + impl GpuComponentArrayBuffer (QueryFilter = Changed<Self>)
```

Binding ranges in group 3: **0–99** user fields, in declaration order (uniform at 0; texture and sampler consecutive); **100** instances; **110–125** globals (in `globals(..)` order). Registration: `app.add_surface_material::<Rock>()` (adds `MaterialPlugin<Rock>`, `GpuComponentArrayBufferPlugin<RockInstance>`, registers the modules, loads the user module and enables validation).

The generated WESL module (`prism_generated::rock`):

```wesl
// GENERATED — prism_generated::rock (do not edit)
import game::rock::Wetness;   // if some type comes from another GpuType module
struct RockParams { tint: vec4<f32>, moss_amount: f32, alpha_cutoff: f32, flags: u32 }
struct RockInstance { wetness: f32 }

@group(constants::MATERIAL_BIND_GROUP) @binding(0)   var<uniform> params: RockParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)   var albedo: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2)   var albedo_sampler: sampler;
@if(HAS_NORMAL) @group(constants::MATERIAL_BIND_GROUP) @binding(3) var normal: texture_2d<f32>;
@if(HAS_NORMAL) @group(constants::MATERIAL_BIND_GROUP) @binding(4) var normal_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5)   var moss: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6)   var moss_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage, read> instances: array<RockInstance>;

var<private> __tag: u32;
fn instance() -> RockInstance { return instances[__tag]; }
fn instance_at(tag: u32) -> RockInstance { return instances[tag]; }

// Template IO (only when there are Varyings; Bevy fields at the same locations, spike P3)
struct PrismVertexOutput { /* ... */ }
```

The user writes `import prism_generated::rock as material;` (or `import prism_generated::rock;` and `rock::params`). **Naming deviation from the proposal:** the proposal uses `import prism_generated::rock::material;`, which would require a `material` submodule; Bevy 0.20's WESL (wesl 0.6) has no **verified** module alias, so the guaranteed form is `import prism_generated::rock;` + `rock::params` (spike A). `as` remains **unverified**; if it works, it becomes the documented form.

`material::instance()` uses a `var<private>` that the template fills in before calling `surface()`/`vertex()`. **Unverified** (assigning to a `var<private>` imported from another module); guaranteed fallback: `instance_at(in.tag)` (`SurfaceInput.tag` already exists).

### 4.3 Variants and key

`RockKey` = hash of the `#[variant]`s + `HAS_*` + render state that changes the pipeline (cull, depth, blend). It is the `AsBindGroup::Data` (`bind_group_data`), hence `MaterialPipelineKey::bind_group_data` (`bevy_pbr/material.rs:488-491`); new variant → new `specialize`; variant already seen → cached pipeline. The defs go into the vertex **and** fragment of every pass.

### 4.4 `#[instance]`

`RockInstance` is a component that implements `GpuComponentArrayBuffer` (A6) with `QueryFilter = Changed<Self>`, and the material binds `GpuComponentArray<RockInstance>::buffer` at binding 100. Bevy assigns the `MeshTag`; the template reads `mesh_functions::get_tag(instance_index)` and puts it into `SurfaceInput.tag`/`__tag`. Batching does not break (same material and same pipeline; the result was proven in spike P3; the single draw is **unverified**). Limitations inherited from Bevy: one `GpuComponentArrayBuffer` per entity; a user `MeshTag` is overwritten with a warning; the whole buffer is re-uploaded when any instance changes (`ShaderBuffer` has asset granularity). Prism documents this and exposes `MeshTag` in `SurfaceInput.tag` for those not using `#[instance]`.

### 4.5 Complete examples

**Mossy rock** (prism-aov.18):

```rust
#[derive(GpuEnum, Clone, Copy, Default, PartialEq, Eq, Hash)] #[repr(u32)] #[gpu(module = "game::rock")]
enum Quality { Low, #[default] High }

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/rock.wesl", model = Lit, blend = Opaque)]
struct Rock {
    #[param] tint: LinearRgba,
    #[param(range = 0.0..=1.0, ui = "slider")] moss_amount: f32,
    #[texture(srgb)] albedo: Handle<Image>,
    #[texture(normal_map)] normal: Option<Handle<Image>>,
    #[texture(srgb)] moss: Handle<Image>,
    #[variant] triplanar: bool,
    #[variant] quality: Quality,
    #[instance] wetness: f32,
}

fn setup(mut commands: Commands, mut rocks: ResMut<Assets<Rock>>, assets: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>) {
    let m = rocks.add(Rock { tint: LinearRgba::WHITE, moss_amount: 0.6, albedo: assets.load("rock.ktx2"),
                             normal: Some(assets.load("rock_n.ktx2")), moss: assets.load("moss.ktx2"),
                             triplanar: true, quality: Quality::High, wetness: 0.0 });
    let mesh = meshes.add(Sphere::new(1.0).mesh().ico(4).unwrap());
    for i in 0..1000 {
        commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(m.clone()),
                        RockInstance { wetness: (i as f32 / 999.0) }, Transform::from_xyz(..)));
    }
}
// app.add_surface_material::<Rock>()
```

```wesl
// assets/materials/rock.wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::uv::triplanar_sample;
import prism_generated::rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    @if(TRIPLANAR)
    let base = triplanar_sample(rock::albedo, rock::albedo_sampler, in.world_position, in.world_normal, 4.0).rgb;
    @else
    let base = textureSample(rock::albedo, rock::albedo_sampler, in.uv).rgb;
    let up = saturate(in.world_normal.y);
    let moss = textureSample(rock::moss, rock::moss_sampler, in.uv).rgb;
    s.base_color = mix(base * rock::params.tint.rgb, moss, up * rock::params.moss_amount);
    let wet = rock::instance().wetness;            // fallback: rock::instance_at(in.tag).wetness
    s.roughness = mix(0.8, 0.2, wet);
    s.base_color *= mix(1.0, 0.6, wet);
    @if(HAS_NORMAL)
    s.normal = textureSample(rock::normal, rock::normal_sampler, in.uv).xyz * 2.0 - 1.0;
    return s;
}
```

**1M grass** (prism-aov.17):

```rust
#[gpu_type(module = "game::grass", auto_pad)] #[derive(Clone, Copy, Default)]
struct Blade { position: Vec3, height: f32, facing: f32, stiffness: f32 }

#[derive(MaterialGlobals, Resource, Default, Clone)]   // generates bevy_prism::globals::weather
struct Weather { wind_dir: Vec2, wind_strength: f32 }

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass_cull.wesl", entry = "cull", globals(Weather))]
struct CullGrass {
    #[storage(read)] all: GpuBuffer<Blade>,
    #[storage(write)] visible: GpuBuffer<Blade>,
    #[storage(read_write, atomic)] args: GpuBuffer<u32>,
    #[view] view: ViewBinding,                   // per camera → PerView
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/grass.wesl", model = Lit, cull = None, double_sided = true,
           features(subsurface), globals(Weather))]
struct Grass {
    #[param] base: LinearRgba,
    #[param] tip: LinearRgba,
    #[storage(read)] blades: GpuBuffer<Blade>,
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut mats: ResMut<Assets<Grass>>, mut meshes: ResMut<Assets<Mesh>>) {
    let all = gpu.buffer(generate_blades(1_000_000));
    let visible = gpu.buffer_uninit::<Blade>(1_000_000);
    let args = gpu.indirect_buffer(vec![7u32, 0, 0, 0]);          // DrawIndirectArgs as u32
    commands.spawn((CullGrass { all: all.clone(), visible: visible.clone(), args: args.clone(), view: ViewBinding },
                    Dispatch::per_element(&all), GpuStage::BeforePrepass));   // §3.7: not AfterPrepass
    commands.spawn((Mesh3d(meshes.add(blade_mesh())),
                    MeshMaterial3d(mats.add(Grass { base: DARK_GREEN.into(), tip: LIME.into(), blades: visible.clone() })),
                    GpuInstances::indirect_at(&visible, &args, 4)));
}
```

```wesl
// assets/materials/grass.wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::globals::weather::weather;
import bevy_prism::noise::simplex2;
import bevy_prism::math::rotate_y;
import game::grass::Blade;
import prism_generated::grass;

struct Varyings { height01: f32 }

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    let b = grass::blades[in.instance_index];
    var out = default_vertex(in);
    let bend = simplex2(b.position.xz * 0.1 + weather.wind_dir * in.time) * weather.wind_strength;
    let h = in.local_position.y;
    out.world_position = b.position + rotate_y(in.local_position * vec3(1.0, b.height, 1.0), b.facing)
                       + vec3(weather.wind_dir.x, 0.0, weather.wind_dir.y) * bend * h * h;
    out.world_normal = rotate_y(in.local_normal, b.facing);
    (*v).height01 = h;
    return out;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    s.base_color = mix(grass::params.base.rgb, grass::params.tip.rgb, v.height01);
    s.roughness = 0.7;
    s.subsurface = 0.4;
    return s;
}
```

With `GpuInstances`, the material runs on the instanced path (§3.8: no prepass and no shadow in v0.3). For the grass to cast shadows, the new binned-phases bead would be needed.

**Simple water** (prism-aov.19):

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/water.wesl", model = Lit, blend = Opaque, features(transmission),
           prepass = false, shadows = false, render_method = Forward)]   // no prepass: the depth read is the bottom's, not the water's
struct Water {
    #[param] shallow: LinearRgba,
    #[param] deep: LinearRgba,
    #[param] wave_amp: f32,
    #[param] fade_distance: f32,
    #[texture] ripples: Handle<Image>,
}
// Camera: DepthPrepass + Msaa::Off + Camera3d { screen_space_specular_transmission_steps: 1, .. }
```

```wesl
// assets/materials/water.wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::scene::{scene_depth_linear, fragment_depth_linear};   // minimal part of bevy_prism::scene (prism-aov.19)
import bevy_prism::noise::fbm2;
import prism_generated::water;

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    let p = out.world_position.xz;
    let h = sin(p.x * 0.8 + in.time * 1.3) * cos(p.y * 0.6 + in.time) * water::params.wave_amp;
    out.world_position.y += h;
    // analytic normal of the two waves (partial derivatives)
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let depth = scene_depth_linear(in.frag_coord) - fragment_depth_linear(in.frag_coord);
    let fade = saturate(depth / water::params.fade_distance);
    s.base_color = mix(water::params.shallow.rgb, water::params.deep.rgb, fade);
    s.roughness = 0.05;
    s.metallic = 0.0;
    s.transmission = 1.0 - 0.7 * fade;
    s.ior = 1.33;
    s.thickness = 0.5;
    let r = textureSample(water::ripples, water::ripples_sampler, in.world_position.xz * 0.2 + in.time * 0.02).xy;
    s.normal = normalize(vec3(r * 2.0 - 1.0, 4.0));   // tangent space (default)
    return s;
}
```

`bevy_prism::scene::scene_depth_linear` uses `bevy_pbr::prepass::utils::prepass_depth` (requires `DEPTH_PREPASS` in the main pass, `bevy_pbr/render/mesh.rs:3583`, `prepass/utils.wesl:3-9`) + `view_transformations`. It lives in the compat (it imports `bevy_pbr`). **Unverified:** specular transmission with a custom `Material` (only the `StandardMaterial` path was seen in the code).

## 5. `MaterialGlobals` and the WESL library

### 5.1 `MaterialGlobals` (prism-aov.14)

```rust
#[derive(MaterialGlobals, Resource, Default, Clone)]
#[globals(name = "weather", immutable = false)]   // default: the type's snake_case
struct Weather { wind_dir: Vec2, wind_strength: f32, wetness: f32, snow: f32 }

pub trait MaterialGlobals: Resource + Clone {
    const NAME: &'static str;               // "weather" → module bevy_prism::globals::weather, def PRISM_GLOBAL_WEATHER
    type Gpu: GpuType;                       // generated struct with the WGSL layout (auto_pad)
    fn to_gpu(&self) -> Self::Gpu;
}
pub trait MaterialGlobalsAppExt { fn add_material_globals<G: MaterialGlobals>(&mut self) -> &mut Self; }
#[derive(Resource)] pub struct GlobalsBuffer<G> { pub buffer: GpuBuffer<G::Gpu> }   // one ShaderBuffer per type
```

- **Generated module:** `bevy_prism::globals::weather` with the struct and `@group(constants::PRISM_GLOBALS_GROUP) @binding(constants::PRISM_GLOBAL_WEATHER) var<storage, read> weather: Weather;` (proven in spike P3).
- **Materials:** `#[material(globals(Weather))]` binds the buffer at slot `110 + i` of group 3 and sets both defs in `specialize`. **Kernels:** `#[kernel(globals(Weather))]` uses **group 2** (0 is the kernel's, 1 the views') and slots `0 + i`. Requires a change in `prism_compute` (layout with group 2; validation accepts group-2 bindings that are declared globals).
- **Why opt-in per material, and not "in all of them":** the `AsBindGroup` layout is static (`bind_group_layout_entries` without world access), each global is a storage buffer, and WebGPU only guarantees 8 storage buffers per stage. Reflection-based validation flags `import bevy_prism::globals::x` without `globals(X)` in Rust, with the suggested fix.
- **Upload:** a system in `PostUpdate` copies `to_gpu()` to the `ShaderBuffer` when the resource changes (`is_changed`, with a byte comparison to avoid needless re-uploads). `immutable = true` → the resource is inserted as immutable (0.19+) and the upload happens once. **Latency:** the value set up to frame F's `PostUpdate` is what frame F's render kernels and materials read (neither earlier nor later), with and without pipelined rendering (`tests/globals.rs`, `globals_changed_every_frame_arrive_on_their_frame`, v0.3.2).
- **Graph:** the buffer is written by the CPU; it is not a graph node.
- **Why storage and not uniform:** an `AsBindGroup` `#[uniform]` copies the data into each material's bind group, and a global that changes every frame (wind) would force rebuilding all bind groups. The `ShaderBuffer` handle avoids that. Downside: no storage in the fragment on WebGL2 (Prism already requires compute; WebGL2 goes without `MaterialGlobals`, with a clear error).

### 5.2 The `bevy_prism::*` library (prism-aov.1, prism-aov.2)

It lives in `prism_shader` (`src/wesl/lib/*.wesl`), registered by `PrismShaderPlugin`, with no Bevy dependencies: kernels and materials import it the same way. Everything `f32`, no `bool` in structs. Signatures (v1, stable under the same policy as §2.4):

| Module | Functions |
|---|---|
| `bevy_prism::math` | `PI`, `TAU`, `HALF_PI`, `INV_PI`; `remap(x, a0, a1, b0, b1)`, `remap01`, `saturate3`; `rotate_x/y/z(p: vec3, a: f32) -> vec3`; `rotate2(p: vec2, a) -> vec2`; `quat_mul`, `quat_rotate(q: vec4, v: vec3)`, `quat_from_axis_angle`; `rotation_y(a) -> mat3x3`; `look_at(dir, up) -> mat3x3`; `inverse_lerp`, `smootherstep` |
| `bevy_prism::random` | `pcg(v: u32) -> u32`, `pcg2d(v: vec2<u32>)`, `pcg3d(v: vec3<u32>)`, `xxhash32(v: u32) -> u32`, `xxhash32_2(v: vec2<u32>)`; `rand_f32(seed: ptr<function, u32>) -> f32` (advances the state), `hash_f32(v: u32) -> f32`, `hash21(p: vec2<f32>) -> f32`, `hash22`, `hash33`; `rand_unit_sphere(seed: ptr<function, u32>) -> vec3`, `rand_unit_disk`, `rand_cosine_hemisphere(n, seed)` |
| `bevy_prism::color` | `srgb_to_linear(c: vec3)`, `linear_to_srgb`; `linear_to_oklab`, `oklab_to_linear`, `oklch`↔`oklab`; `rgb_to_hsv`, `hsv_to_rgb`; `luminance(c: vec3) -> f32` (Rec. 709); `blackbody(kelvin: f32) -> vec3` (analytic approximation, linear) |
| `bevy_prism::noise` | `value2/3`, `perlin2/3/4`, `simplex2/3/4` (gradient in `[-1,1]`), `worley2/3 -> vec2` (F1, F2), `fbm2/3(p, octaves: i32, lacunarity, gain)`, `ridged2/3`, `curl2(p) -> vec2`, `curl3(p) -> vec3`, `domain_warp2(p, amount)`; all deterministic (hash from `random`, no texture) |
| `bevy_prism::sdf` | primitives `sd_sphere`, `sd_box`, `sd_round_box`, `sd_capsule`, `sd_torus`, `sd_cylinder`, `sd_plane`; ops `op_union`, `op_subtract`, `op_intersect`, `op_smooth_union(a, b, k)`, `op_smooth_subtract`, `op_smooth_intersect`, `op_round`, `op_onion`; `sdf_normal` (by central differences; since WGSL has no function pointers, it is a 6-line **template** the user copies, documented; or `sdf_normal_from_samples(d_px, d_nx, d_py, d_ny, d_pz, d_nz, eps)`) |
| `bevy_prism::uv` | `triplanar_weights(n, sharpness) -> vec3`; `triplanar_sample(t: texture_2d<f32>, s: sampler, p: vec3, n: vec3, sharpness) -> vec4` (texture as a function parameter: allowed by WGSL for `texture_2d`/`sampler`); `triplanar_normal(..)` (whiteout blend); `parallax_offset(uv, view_ts: vec3, height: f32, scale: f32) -> vec2` (simple offset) and `parallax_occlusion(t, s, uv, view_ts, scale, steps: i32) -> vec2`; `flipbook_uv(uv, frame: f32, cols: u32, rows: u32) -> vec2`, `flipbook_blend(..) -> vec4`; `polar(uv, center) -> vec2`, `rotate_uv(uv, center, angle)`, `tile_uv(uv, tiles)` |

`textureSample` can only be called in uniform control flow and in the fragment: `triplanar_sample`/`parallax_occlusion` document this, and each has a `*_level`/`*_grad` version for vertex/compute.

## 6. Golden tests (prism-aov.16)

### 6.1 API (`prism_test`)

```rust
pub enum PreviewScene { Sphere, SpheresRow, MaskedChecker, OitStack, Floor }  // fixed scenes, shadow-casting lights
pub struct PreviewSettings { pub size: UVec2 /* 256x256 */, pub msaa: Msaa /* Off */, pub prepass: PrepassSet,
                             pub deferred: bool, pub oit: bool, pub tonemapping: Tonemapping /* None */, pub frames: u32 /* wait */ }
impl GpuTestContext {
    pub fn add_surface_material<M: SurfaceMaterial>(&mut self) -> &mut Self;
    pub fn render_material_preview<M: Material>(&mut self, mat: M, scene: PreviewScene) -> Image;
    pub fn render_preview_with(&mut self, scene: PreviewScene, settings: &PreviewSettings, spawn: impl FnOnce(&mut World, &PreviewAnchors)) -> Image;
    pub fn assert_golden(&self, name: &str, img: &Image, tol: Tolerance);           // compares against the file
    pub fn assert_images_match(&self, a: &Image, b: &Image, tol: Tolerance) -> ImageDiff; // differential
}
pub enum Tolerance { Exact, MaxDiff { max: u8, mean: f32 }, Outliers { threshold: u8, max_fraction: f32 }, Perceptual(f32) }
pub struct ImageDiff { pub max: u8, pub mean: f32, pub over_2: u32, pub over_8: u32, pub total: u32 }
```

- **Headless render:** `GpuTestContext` (already windowless and without pipelined rendering) + camera `RenderTarget::Image(Image::new_target_texture(w, h, Rgba8UnormSrgb))` + `Screenshot::image(handle)` with a `ScreenshotCaptured` observer (the pattern from `prism_instances/tests/gpu_instances.rs:385`). Waits for the pipelines with `update_until(|w| pipelines_ready)` instead of a fixed time; at least 3 frames after they are ready (stable shadows and SSAO).
- **PNG:** dev-dependency `image` (`png`) in `prism_test`; the workspace's Bevy does not enable the `png` feature.

### 6.2 Two kinds of test

1. **Differential (main oracle, runs on any GPU):** the same frame with `StandardMaterial` and with the equivalent `SurfaceMaterial`; `assert_images_match`. Each test has a **control** that **must** fail (e.g. the same material with `NotShadowCaster`), to prove the comparison sees the difference (spike C's model).
2. **File (regression across Bevy versions):** `assert_golden` against `crates/<crate>/tests/golden/<adapter>/<name>.png`, where `<adapter>` is the slug of `adapter_name()`. No file: writes it and prints `SKIP (golden created)`; `PRISM_UPDATE_GOLDEN=1` rewrites. With `PRISM_GOLDEN_STRICT=1` (CI), a missing file becomes a failure. Files ≤ 64 KB (256², PNG).

### 6.3 Tolerances

| Case | Tolerance | Origin |
|---|---|---|
| Prism vs `StandardMaterial`, forward/MSAA/OIT/masked | `MaxDiff { max: 3, mean: 0.05 }` | spike C: 1–2/255 |
| Prism vs `StandardMaterial`, deferred | `MaxDiff { max: 1, mean: 0.01 }` | spike C: 0/255 |
| Prism forward vs Prism deferred (prism-aov.6 criterion) | `Outliers { threshold: 8, max_fraction: 0.005 }` | G-buffer quantization (8-bit sRGB, octahedral normal); **unverified** |
| `vertex()` vs CPU displacement | `Outliers { threshold: 8, max_fraction: 0.0 }` + `over_2 ≤ 0.01 %` | spike C: 3 px out of 256k with 6/255 |
| Control (must differ) | `over_8 ≥ 1 %` of the pixels | spike C: 5–6 % |
| File golden, same machine | `MaxDiff { max: 2, mean: 0.02 }` | |
| A frame with an **effect**, run against run (`Tolerance::VFX_RUN_TO_RUN`, `Tolerance::with_vfx()`) | `MaxDiff { max: 3, mean: 0.05 }` | the particle pipeline is not bit-deterministic (atomics): Studio spike g, at most 3/255 on a few thousand pixels of 960 by 600; `prism_vfx/tests/renderers.rs` `an_effects_frames_vary_within_the_vfx_tolerance`: at most 1/255 on up to 671 of 65,536 pixels. Per check: the file golden stays `max: 2`. Capture with `capture_target_once` (the stable capture waits for two equal frames, which an effect never gives) |
| File golden, another adapter | not compared (directory per adapter) | different drivers |
| WESL library (test kernels vs Rust) | hash/`pcg`/`xxhash`: exact `u32` equality; `color`/`math`: abs error ≤ 1e-5; `noise`/`sdf`: ≤ 1e-4 | CPU reference in `prism_shader/tests/lib_reference.rs` |

`Perceptual(p)` = `Outliers { threshold: 8, max_fraction: p }` (proposal §14 uses `perceptual(0.01)`; this is the definition).

### 6.4 Minimum matrix (bead criterion)

Opaque Lit (forward), Lit + SSAO + normal prepass, MSAA 4x, masked (with the checkerboard's shadow), deferred, OIT (overlapping `Blend` and `Premultiplied`), Unlit, `vertex()`, `#[instance]` (3 colors, 1 material), `#[variant]` (the two variants ≠ and each one = its reference), clearcoat (feature), `GpuMesh` (pixels), instanced grass (pixels, not golden).

## 7. Implementation waves

Principle: each wave has owners per **crate/file**, so parallel agents do not conflict; the interfaces between them are the ones in this doc. Shared files (`lib.rs`, `plugin.rs`) get only one `mod`/`add_plugins` line per owner, merged at the end of the wave.

| Wave | Agent | Beads | Files (owner) | Depends on |
|---|---|---|---|---|
| **0** | Contract | prism-aov.3 | `docs/surface-contract.md`; `prism_material/src/wesl/surface.wesl`; `prism_material/src/contract.rs` (module registration) | — |
| **1** | Templates | prism-aov.4, prism-aov.5, prism-aov.6, prism-aov.7 | `prism_bevy_compat/src/material.rs` (re-exports: `Material`, `MaterialPipeline`, `MaterialPipelineKey`, `MeshPipelineKey`, `StandardMaterialFlags`, `MaterialPlugin`, `OpaqueRendererMethod`, `GpuComponentArray*`, `ShaderBuffer`, `AsBindGroup` and friends); `prism_bevy_compat/src/wesl/{compat.wesl, templates/*.wesl.in}`; `prism_material/src/codegen/` (template filling); a **hand-written reference material** (no derive) in `prism_material/tests/` | Wave 0 |
| 1 | Library | prism-aov.1, prism-aov.2 | `prism_shader/src/wesl/lib/*.wesl`, `prism_shader/src/library.rs`, `prism_shader/tests/lib_*.rs` | — |
| 1 | Golden | prism-aov.16 (part 1: harness) | `prism_test/src/golden.rs`, `prism_test/src/preview.rs` (scenes with `StandardMaterial`) | — |
| 1 | Globals | prism-aov.14 | `prism_material/src/globals.rs`, `prism_macros/src/globals.rs`, `prism_compute` (kernel group 2: `kernel.rs`/`render.rs`, only what's needed) | — |
| **2** | Derive | prism-aov.8, prism-aov.9, prism-aov.10, prism-aov.12 | `prism_macros/src/surface_material.rs`; `prism_material/src/{material.rs, specialize.rs, plugin.rs}` | Wave 1 (Templates, Globals) |
| 2 | Vertex | prism-aov.11 | `prism_material/src/codegen/{vertex.rs, varyings.rs}` (reflection of `Varyings`/`vertex()`), `templates/vertex.wesl.in` | Wave 1 (Templates) |
| 2 | GpuMesh | prism-qzi.26 | `prism_instances/src/mesh.rs`, `prism_bevy_compat/src/mesh_render.rs` (`MeshAllocatorSettings`, slices), `prism_graph` (`GpuResource::Mesh`) | — (Phase 2 only) |
| **3** | Graph | prism-aov.15 + shadow edges (A9) | `prism_material/src/consumer.rs`; `prism_bevy_compat/src/schedule.rs` (`shadow_passes()`); `prism_compute/src/render.rs` (2 lines) + GPU test | Wave 2 (Derive) |
| 3 | Instance | prism-aov.13 | `prism_material/src/instance.rs`; `prism_macros/src/surface_material.rs` (only the `#[instance]` part, after Derive) | Wave 2 (Derive) |
| 3 | Instanced | new bead "GpuInstances + SurfaceMaterial" (part of prism-aov.17) | `prism_instances/src/surface.rs`, `prism_bevy_compat/src/wesl/compat.wesl` (`@if(PRISM_GPU_INSTANCES)`, coordinated with the Templates owner) | Wave 2 (Derive, Vertex) |
| 3 | Golden | prism-aov.16 (part 2: §6.4 matrix) | `prism_material/tests/golden_*.rs` | Wave 2 |
| **4** | Examples | prism-aov.17, prism-aov.18, prism-aov.19 | `bevy_prism/examples/{grass, rock, water}.rs` + `assets/materials/*.wesl`; minimal `bevy_prism::scene` in the compat (water) | Waves 1–3 |
| 4 | Milestone | prism-aov.20 | `CHANGELOG`, README, `docs/guide/materials.md`, local tag `v0.3.0` | everything |

Existing bead graph (checked with `bd show`): aov.3 → aov.4 → {aov.5, aov.6, aov.7, aov.8, aov.11}; aov.8 → {aov.9, aov.10, aov.12, aov.13, aov.15, aov.16}; aov.1 → aov.2 → aov.18; aov.14, aov.15, aov.11, qzi.8, qzi.10 → aov.17; aov.10, aov.11 → aov.19. The waves respect these edges. **Suggested bead adjustments** (not made):
- split prism-aov.16 into "harness" (not depending on aov.8) and "matrix";
- create "GpuInstances + SurfaceMaterial (instanced path, main pass)" blocking aov.17;
- create "GpuInstances surface: prepass and shadows (binned phases)" for after v0.3;
- create "BeforePrepass executor before the shadow passes (A9)" blocking aov.15;
- change aov.6's criterion to "Prism deferred = Standard deferred (≤ 1/255); forward vs deferred within `Outliers(8, 0.5 %)`";
- change aov.17's criterion "1M at 60 fps" to include the configuration (M4 Pro, 1280×720, no grass shadow).

## 8. Risks and open questions

| # | Risk / question | Impact | Recommendation |
|---|---|---|---|
| R1 | **`GpuInstances` with a surface material does not fit Bevy's mesh pipeline** (`instance_index` indexes `mesh[]`; no `first_instance` in WGSL). | High (grass demo) | Own path in `prism_instances` reusing `MeshPipeline::specialize` + material layout + templates with `PRISM_GPU_INSTANCES`; v0.3 main pass only. Do a short spike (1 day) at the start of wave 3. **Unverified.** |
| R2 | The `BeforePrepass` executor is not ordered against the shadow passes (A9). | High (silent ordering bug) | `.before(per_view_shadow_pass::<false>)`/`shared_shadow_pass::<false>` edges in the compat + GPU test with shuffle (`prism_test/shuffle`). |
| R3 | The `compat` grows with the features (SSAO, anisotropy, transmission, decals, dither, skinning/morph, motion vectors) and needs reviewing with every Bevy release. | Medium | Everything in one file (`compat.wesl` + templates), with one differential golden per feature. Target: ≤ 400 lines of WESL. Upstream: "surface hook" RFC (prism-blr.4). |
| R4 | Imported `var<private>` for `material::instance()`; `import … as` in Bevy's WESL. | Low | Test in wave 2; if it fails, document `instance_at(in.tag)` and `import prism_generated::rock;`. |
| R5 | WebGPU limit of 8 storage buffers per stage: `#[storage]` + instances + globals + Bevy's own in the fragment (clustered lights, OIT). | Medium | Validate in `add_surface_material` against `GpuCapabilities::max_storage_buffers_per_stage` with a clear error; globals opt-in per material. Counting Bevy's per camera: **unverified**. |
| R6 | No bindless: different materials (different assets) do not go into the same multi-draw. | Low/Medium | Accepted in v0.3. Same material + `#[instance]` covers the "thousand rocks" case. Opt-in bindless (`#[material(bindless)]`, only textures + uniform via `binding_array`) for Phase 4, with generated accessors that hide the `@if(BINDLESS)`. |
| R7 | `GpuComponentArrayBuffer` re-uploads the whole buffer when one instance changes and scans the changed entities; the user's `MeshTag` is overwritten. | Low | Document; `Changed<Self>` in the filter; Bevy's own warning. For instances that change en masse every frame, recommend a compute-written `#[storage]`. |
| R8 | Motion vectors with a time-dependent `vertex()`: calling the hook 2× may diverge if the hook uses data that has no "previous frame" (compute buffers). | Low | Document; compute buffers with `DoubleBuffer` provide the previous state. |
| R9 | `GpuMesh` on top of the `MeshAllocator` slabs: data may be lost if the slab is reallocated; no indirect count. | Medium | Verify in wave 2 (test: add meshes after generating); if lost, re-run the job on the reallocation event. Indirect count only via the `GpuInstances` path. |
| R10 | `#[material(shadows/prepass)]` per type (A2): a material with per-instance `blend` does not get correct prepass/shadow if it mixes opaque and transparent. | Low | Bevy already filters phases by `alpha_mode`; document `NotShadowCaster`. |
| R11 | File golden depends on the adapter; CI without a GPU. | Medium | Differential oracle as the main test; files per adapter; lavapipe/WARP in CI waits until there is CI. |
| R12 | Specular transmission (water) with a custom `Material` and `Transmissive3d`. | Medium | Dedicated differential test in wave 3 against a `StandardMaterial` with `specular_transmission`. **Unverified.** |
| P1 | Should `Surface.reflectance` become a `vec3` (Bevy 0.20's specular tint)? | — | Not in v1; add `specular_tint: vec3<f32>` in a v1.x if requested. |
| P2 | Distinguish shadow from depth prepass in `surface()`/`vertex()` (shadow LOD)? | — | Out of v1 (Bevy has no def); maybe via `MeshPipelineKey` in `specialize` (**unverified**). |
| P3 | Is the `ExtendedMaterial<StandardMaterial, _>` backend (spike C) still useful? | — | Not in v0.3: the custom `Material` is the only backend. Re-evaluate if someone asks to mix with `StandardMaterial` fields. |

## 9. How to reproduce spike P3

```bash
df -h ~                                   # ≥ 6 GB free
cd spikes
export CARGO_TARGET_DIR=../target/spikes3 CARGO_INCREMENTAL=0
cargo run -p spike_p3_material            # PASS spike_p3_material
```

## Deviations (Wave 0–1)

Done on 2026-11-25: prism-aov.3 (contract), prism-aov.24 (golden harness), prism-aov.4 (forward), prism-aov.5 (prepass/shadow), prism-aov.6 (deferred), prism-aov.7 (OIT). `./scripts/check.sh` green; `boids` and `particles` (release, `PRISM_EXIT_AFTER=300`) print PASS.

### Measured results (M4 Pro, Metal, 256×256)

All Prism vs `StandardMaterial` differentials came out **0/255** (bit-for-bit): forward, MSAA 4x, depth+normal+motion prepass + SSAO, masked (shadows and prepass+SSAO), deferred (opaque and masked), OIT (`Blend`, `Premultiplied`, `Add` and mixed), identity `vertex()` hook. Prism forward vs Prism deferred on the same camera: max 4/255, 0.175 % > 2, **0 % > 8** (criterion `Outliers(8, 0.5 %)`). Controls: no shadow 6.4 % > 8; masked vs solid 12.7 %; OIT vs sorted transparency 3.6 %; different opacity 11.4 %. File golden: 0/255 in 3 consecutive runs (harness and materials).

### Contract (`crates/prism_material/src/wesl/surface.wesl`, `docs/surface-contract.md`)

- Added `local_to_world_tangent(in, t)` (used by `default_vertex`).
- `default_surface().clearcoat_roughness = 0.5` (Rust's `StandardMaterial::default()`); WESL's `standard_material_new()` uses 0.0. Only matters with the `clearcoat` feature.
- `SurfaceInput.instance_index = 0` and `tag = mesh_functions::get_tag(..)` for plain meshes (the `GpuInstances` path belongs to wave 3).

### Templates and compat (`crates/prism_bevy_compat/src/{material.rs, wesl/}`)

- The templates **do not import** the user module or the generated one: they use inline qualified paths (`package::materials::rock::surface(..)`, `prism_generated::rock::params.flags`). This avoids the name clash between `package::materials::rock` and `prism_generated::rock` (the §4.5 example would have both as `rock`) and between the user's `vertex()` and the entry point.
- Markers: `{{MATERIAL_NAME}}`, `{{USER_MODULE}}`, `{{GEN_MODULE}}`, `{{HAS_VERTEX_HOOK}}` and the sections `{{#VERTEX_HOOK}}…{{/VERTEX_HOOK}}` / `{{^VERTEX_HOOK}}…{{/VERTEX_HOOK}}`. **Not yet:** `{{VARYINGS_*}}` and `PrismVertexOutput` (prism-aov.11).
- Without a hook, the vertex template repeats Bevy's `mesh.wesl`/`prepass.wesl` (it does not go through `default_vertex`); that is why it gives 0/255. With a hook, it builds the `VertexInput` (`normal_from_local` from the `MeshUniform` or `inverse_transpose_3x3m` with skinning), calls `vertex()` and applies the determinant's sign to the tangent's `w`. In the motion-vector prepass the hook runs again with the previous matrix and `time - delta_time`.
- **Not yet:** the `NORMAL` attribute in the depth-only prepass/shadow for the hook (`PRISM_PREPASS_NORMALS`, §3.3). Today, in those passes, the hook receives `local_normal = (0,1,0)`. Deferred to prism-aov.11.
- `compat::surface_input` also receives `flags` (double-sided corrects the back-face normal).
- The normal prepass writes the normal **unnormalized** (`compat::surface_prepass_normal`), like `pbr_prepass.wesl`. With a normalized normal, prepass+SSAO gave 4/255 on 16 pixels.
- `Unlit` (color + emissive) and the features (`clearcoat`, `anisotropy`, `transmission`, `subsurface`) are already mapped in the `compat`. There is no differential test and `specialize` does not yet set the `STANDARD_MATERIAL_*` defs (wave 2).

### `prism_material`

- `codegen` (`SurfaceTemplateSpec`, `generate`/`fill`, `insert_templates`, `SurfaceTemplatesAppExt::add_surface_templates`). The generated shaders' handles are stable UUIDs derived from the name (`template_handle`), for the `Material::*_shader()` functions (no `&self`). The user module is loaded by the `AssetServer` and kept in `SurfaceUserModules`.
- `specialize.rs` brought forward from wave 2, because the hand-written material needs it. It only does steps (1) `PRISM_FORWARD/DEFERRED/PREPASS/OIT` defs, (4) `cull_mode` in every pass and (5) `depth_bias`. Left for wave 2: globals, `STANDARD_MATERIAL_*`, variants, `depth_write`/`depth_compare`, vertex layout and the user hook.
- `PrismMaterialPlugin` registers `bevy_prism::surface` and `bevy_prism::compat` and was added to `PrismPlugins`. Re-export: `bevy_prism::material`.
- The hand-written reference material is in `crates/prism_material/tests/surface_reference.rs` (`RefMat`, `RefMatHook`), and the user module in `assets/materials/ref_surface.wesl`.

### Golden (`crates/prism_test/src/{golden.rs, preview.rs}`)

- Renders return `Rgba8Image` (RGBA8 without padding), not `Image`. `assert_golden`/`assert_images_match` take a name. `assert_images_differ` was added for the controls. `add_surface_material` is left for wave 2, because it depends on the `SurfaceMaterial` trait.
- PNG via the `png` crate directly: enabling `image`'s `png` feature would recompile all of Bevy.
- The wait is the `PipelineCache` queue empty for 4 consecutive frames (minimum 6), plus `frames` (3), and the capture only counts when two consecutive captures are identical. A pipeline in `Err` panics with the message.
- `PreviewScene::MaskedChecker` has the same geometry as `SpheresRow`; the mask is the `PreviewAnchors::checker` texture. `row_materials(..)` gives spike C's three `StandardMaterial`s.
- The camera uses `DebandDither::Disabled`. Failures write the obtained image and the ×16 difference to `target/prism/golden/<adapter>/`.
- Goldens in the repo: `crates/prism_test/tests/golden/apple_m4_pro_metal/` (6) and `crates/prism_material/tests/golden/apple_m4_pro_metal/` (8), ≤ 27 KB each.

### Boundary (`crates/prism_bevy_compat/tests/boundary.rs`)

- Forbidden outside the compat (§1): `bevy::pbr::{MaterialPipeline, MaterialPipelineKey, MeshPipelineKey, StandardMaterialFlags}` and `bevy::render::gpu_component_array_buffer`. The allowlist remains empty.
- New WESL test: outside the compat, no `.wesl`/`.wgsl`/`.wesl.in` in `src/`, `assets/` or `tests/` mentions `bevy_pbr::` or `bevy_core_pipeline::`.

## Deviations (Wave 1–2)

Done on 2026-11-25: prism-aov.1 (`math`/`random`/`color` library), prism-aov.14 (`MaterialGlobals`), prism-aov.8 (`#[derive(SurfaceMaterial)]`), prism-aov.9 (`#[variant]`), prism-aov.10 (blend and render state), prism-aov.12 (Unlit) and the `surface_basic` example (`docs/img/phase-3/surface_basic.jpg`). `./scripts/check.sh` green; `boids`, `particles` and `surface_basic` (release, `PRISM_EXIT_AFTER=300`) print PASS.

### Measured results (M4 Pro, Metal, 256×256)

- **Library** (`crates/prism_shader/tests/lib_{math,random,color}.rs`, kernel vs CPU): `math` max error 1.2e-6; `color` 2.0e-6; `random`: hashes (`pcg*`, `xxhash32*`, `hash*`, `rand_f32`) bit-for-bit identical, sampling 8.6e-7. All within 1e-5 (§6.3).
- **Derive** (`crates/prism_material/tests/surface_derive.rs`): `DerivedRef` (the derived equivalent of the hand-written `RefMat`) gives **0/255** against `StandardMaterial` and is **bit-for-bit identical** (`Tolerance::Exact`) to the hand-written material's goldens: `prism_forward`, `prism_prepass_ssao`, `prism_masked_shadows`, `prism_deferred`, `prism_oit_{blend,premultiplied,add}`. Also 0/255 against Standard: MSAA 4x; all `Blend`s with sorted transparency (`AlphaBlend`, `Premultiplied`, `Additive`, `Multiply`) and `AlphaToCoverage` with MSAA; `cull = Front` with prepass + SSAO; `#[texture]` masked by the checkerboard's alpha (main pass, prepass, shadows) and both `#[variant]` variants; `model = Unlit`; `globals(Tint)` + `#[storage(read)]`. Controls that must differ: `AlphaBlend` vs `Additive`/`Multiply`, `Front` vs `Back`, variant with vs without texture, Unlit vs Lit, global changed at runtime.
- **Globals in a kernel** (`crates/prism_material/tests/globals.rs`): the kernel reads `Weather` and sees the resource change on the next frame.

### Library (`crates/prism_shader/src/{library.rs, wesl/lib/*.wesl}`)

- Registered by `PrismShaderPlugin` (`library::register_library`). Only `math`, `random` and `color` (`noise`/`sdf`/`uv` is prism-aov.2).
- Conventions fixed: quaternions are `vec4` xyzw (= glam); right-handed `rotate_*` (= `Quat::from_rotation_*`); `look_at(dir, up)` returns the columns (right, up, forward) and takes local +Z to `dir`; `rand_unit_sphere` samples the **surface**; `f32` `hash*` use the bits (`bitcast`); `[0, 1)` with 24 bits. `blackbody` is Tanner Helland's approximation in sRGB, converted to linear. Added `cbrt`, `u32_to_unit` and `xxh_finalize` (public, outside the §5.2 table).
- The Oklch test compares hue as arc length `C·Δh` (hue is undefined for grays and ill-conditioned at low chroma).

### `MaterialGlobals` (`crates/prism_gpu/src/globals.rs`, `crates/prism_macros/src/globals.rs`)

- **Lives in `prism_gpu`**, not in `prism_material`: `prism_compute` (kernels) cannot depend on `prism_material`. `prism_material::globals` and the `prelude` re-export it.
- The trait requires `Default` (`add_material_globals` inserts the resource if missing). The buffer is a `ShaderBuffer` at a **stable handle** derived from the name (`globals_handle::<G>()`), so the material's `AsBindGroup` and the kernel resources bind it without `World` access. `add_material_globals` is idempotent and is called automatically by `add_surface_material` and `add_kernel`.
- `#[globals(immutable)]` only skips installing the upload system (it does not use Bevy's immutable resource).
- The derive declares the GPU struct (same name in WGSL, `#[gpu_type(auto_pad)]`) in a child module with `use super::*`: the type must be in a module, not inside a function.
- **Kernels: `@group(0)`, not group 2.** `#[kernel(globals(G))]` adds a read-only storage binding in the slot after the fields, with `KernelBinding::external = true` (it goes into the layout, not into the `prism_generated::<kernel>` module), and sets `PRISM_GLOBALS_GROUP = 0`. This avoided touching `prism_compute`'s layout/executor.

### `#[derive(SurfaceMaterial)]` (`crates/prism_macros/src/surface_material.rs`, `crates/prism_material/src/{material.rs, plugin.rs, specialize.rs}`)

- Generates, in a hidden module `__prism_surface_<name>` (`use super::*`): `<Type>Params` (`#[gpu_type(auto_pad, uniform)]`: the `#[param]`s + `alpha_cutoff` + `flags`), the shadow struct `Bindings` (Bevy's `#[derive(AsBindGroup)]`, by delegation as in spike P3) and the `Key`. Registration: `app.add_surface_material::<M>()` (`SurfaceMaterialAppExt`).
- **The key stores the values, not a hash:** `Key { state: SurfaceRenderState, has: u32 /* HAS_* bits */, <#[variant] fields> }`. `specialize` (no `&self`) needs to rebuild the defs. `#[variant]` types need `Clone + Eq + Hash`. Per-instance blend is not part of the key (Bevy already puts it in the mesh key).
- `Option<Handle<Image>>`: the binding is **always** declared (`AsBindGroup` binds the `FallbackImage`); `HAS_<FIELD>` only informs the shader. The `@if(HAS_X)` on the declaration (§4.2) is not used.
- The `vertex()` hook is detected by **text scanning** the user module (`fn vertex(` outside comments) when it loads or changes (`AssetEvent<Shader>`), and the templates are regenerated (`SurfaceHooks`). There is no reflection-based validation (bindings, `import bevy_prism::globals::x` without `globals(X)`): left for wave 3.
- `SurfaceRenderState` gained `depth_write` (only disables; Bevy already disables it for transparent ones) and `depth_compare` (`depth_test = false` → `Always`). `sort_bias` = `Material::depth_bias`. The features set the `STANDARD_MATERIAL_*` defs only in the fragment, like `StandardMaterial`; there is no GPU test for them yet.
- Accepted and ignored: `#[param(range, ui)]` (inspector, Phase 4), `#[texture(srgb, normal_map, sampler = ..)]`. `#[texture(dim = "cube" | "3d" | "2d_array")]` works.
- `#[storage(read)] GpuBuffer<T>` binds the buffer (`var<storage, read> x: array<T>`), but **without** the consumer node in the graph (prism-aov.15). `#[instance]` is a compile error with the suggestion `MeshTag`/`SurfaceInput.tag` (prism-aov.13).
- **Unlit:** the contract (§2.2) is `color = base_color + emissive`; `StandardMaterial { unlit: true }` ignores emissive in forward. The test gives the Standard reference `base_color = base + emissive` (0/255).
- prism-aov.9 ("switching variant switches the pipeline, cached"): verified via the key (same variant → equal key; other → different) and via the image (going back to the first variant gives the same image, `Exact`). It does not count pipelines (Bevy internals).
- `prism_test::GpuTestContext::add_surface_material` was not created: `prism_test` would depend on `prism_material` and, in `prism_material`'s tests, there would be two `prism_material`s. Tests call `gpu.app().add_surface_material::<M>()`.
- The compat also re-exports `RenderDevice`, `BindGroupLayoutEntry`, `DepthStencilState`, `DepthBiasState`, `StencilState` and `TextureFormat`; `prism_material::__private` re-exports what the generated code uses. `bevy_prism::prelude` includes `prism_material::prelude`.

### `surface_basic` example

- The `#[texture]` texture is painted once by a Prism kernel (`GpuTexture` `rgba8unorm`, `bevy_prism::{random, color}`): the workspace's Bevy lacks the `png` feature. PASS requires all 256² pixels painted (atomic probe read via `CpuMirror`) and the user module loaded.
- The window requests 1200×640, but the window manager may impose another aspect ratio; the example fixes the **horizontal** field of view (~62°).

### Open items

prism-aov.2 (`noise`/`sdf`/`uv`), .11 (`Varyings`, `NORMAL` in the prepass with a hook), .13 (`#[instance]`), .15 (`#[storage]` consumer node and shadow edges), .16 part 2 (features, non-identity `vertex()`, `#[instance]`, `GpuMesh`), reflection-based validation of the user module and the per-stage storage buffer limit (R5).

## Deviations (Wave 2–3)

Done on 2026-11-25: prism-aov.11 (`vertex()` + `Varyings`), prism-aov.2 (`noise`/`sdf`/`uv`), prism-aov.23 (A9), prism-aov.15 (materials in the graph) and prism-aov.13 (`#[instance]`). `./scripts/check.sh` green; `boids`, `particles` and `surface_basic` (release, `PRISM_EXIT_AFTER=300`) print PASS.

### Measured results (M4 Pro, Metal, 256×256)

- **Non-identity `vertex()`** (`crates/prism_material/tests/surface_vertex.rs`): a wave along the local normal (`amp·sin(freq·y)`) against the same sphere displaced on the CPU with `StandardMaterial`: **0/255** in forward (main + directional and point shadows), depth-only prepass, depth+normal+motion+SSAO and deferred. With `Varyings { tint: vec3<f32>, band: u32 }` against vertex color: **0/255** in the same four. Controls: wave vs smooth sphere 12.8 % > 8; no shadow 8.3 %. Without `PRISM_PREPASS_NORMALS` (verified separately) forward gives 3.2 % > 8 (wrong shadow).
- **Library** (`crates/prism_shader/tests/lib_{noise,sdf_uv}.rs`): `noise` max error 4.6e-6 (curl 1.8e-5); `sdf`+`uv` 1.6e-5; `noise_quadrants` golden GPU vs CPU ≤ 1/255. Triplanar (`crates/prism_material/tests/surface_library.rs`): sphere with zeroed UV = original (`Exact`); UV-mapped control 14 % > 8; goldens `triplanar` and `uv_extras` (`triplanar_normal`, `parallax_occlusion`, `flipbook_blend` in the fragment).
- **A9 + submission order** (`crates/prism_material/tests/surface_graph.rs`): `BeforePrepass` job → directional and point shadow of the same frame **0/255**. Without the edges the point shadow is wrong (3.7 % > 2); with the order forced the other way, the directional one (2.4 % > 8).
- **Materials in the graph**: writer without `GpuStage` inferred as `FrameStart`, consumer `BeforePrepass`, `depends_on` true, image **0/255** (main, prepass with SSAO, shadows). `AfterMainPass` writer → `MaterialGraphReport.lagging` + warning; image differs.
- **`#[instance]`** (`crates/prism_material/tests/surface_instance.rs`): 3 spheres, 1 material, per-entity colors = 3 `StandardMaterial`s **0/255**. `Opaque3d` phase batches: the scenario is 1 multidraw batch set; +1000 entities with the same material and 1000 values → **+1**; control with 3 assets → +3.

### `vertex()` and `Varyings` (prism-aov.11)

- **Detection via the WESL AST** (`prism_material::codegen::varyings::reflect_user_module`, the `wesl` crate's parser, the same as Bevy's), not via naga reflection: the user module has no entry point (composition would strip everything) and imports `prism_generated::<name>`. Validates signatures (`surface(in[, v])`, `vertex(in[, v: ptr<function, Varyings>])`), types (f32/i32/u32 scalars/vectors; integers `flat`) and ≤ 6 fields, with an error and suggested fix. If the module can't be parsed, it falls back to text scanning (no varyings) and the syntax error is left to Bevy's compiler.
- **Custom IO** (`prism_bevy_compat/src/wesl/templates/io.wesl.in`): `PrismVertexOutput` with Bevy's fields at the same locations (forward and prepass) + varyings from 10 on, and `prism_to_vertex_output`. It only kicks in with `Varyings`; without them the templates are wave 1's (bit-for-bit identical). New markers: `{{PRISM_IO}}`, `{{VERTEX_OUTPUT}}`, `{{FRAGMENT_INPUT}}`, `{{VARYINGS_DECL|PTR|PREV_DECL|PREV_PTR|PACK|UNPACK|ARG}}`, `{{VARYINGS_FIELDS}}`. In the motion vector pass the hook runs again with a discarded `Varyings`.
- **Normal in the depth-only prepass and in shadows:** `prism_bevy_compat::material::add_prepass_normal_attribute` (step 6 of `specialize`) adds `ATTRIBUTE_NORMAL` at location 3 of the existing buffer (offset from a single attribute's layout), with `PRISM_PREPASS_NORMALS` (+ `_COMPRESSED`). **Always**, with or without a hook: the hook is detected when the module loads, and Bevy recompiles an existing pipeline with the old descriptor when the shader changes. Cost: one extra attribute in the shadows. The normal does not get morph targets in those passes.

### Library (prism-aov.2)

- Out of v1: `perlin4`/`simplex4`. Added `cell_hash2/3`, `cell_grad2/3`, `sd_circle`, `sd_box2`, `sd_round_box2`, `sd_segment`, `triplanar_sample_level`, `triplanar_normal_level`, `flipbook_blend_level`.
- Ranges: value/perlin/simplex ~[-1, 1] (perlin2 ×√2, simplex2 ×99, simplex3 ×32); `fbm`/`ridged` normalized by the sum of amplitudes (`ridged` in [0, 1], `(1-|perlin|)²`). Table gradients (8 2D directions, 12+4 3D edges), no trigonometry (identical on the CPU).
- `curl2/3`: central differences with `eps = 0.05` (with 0.01, Metal's FMA exceeded 1e-4); `curl3` potentials with small offsets (smaller coordinates, more precision).
- `parallax_offset(uv, view_ts, depth, scale)`: `depth` (0 = surface), not height. `parallax_occlusion` uses `textureSampleLevel` level 0 (sampling inside a loop). The texture functions are tested in a material, because `#[derive(Kernel)]` has no sampler.

### A9 and submission order (prism-aov.23)

- `prism_bevy_compat::schedule::before_shadow_passes` orders the `BeforePrepass` executor before `per_view_shadow_pass::<EARLY|LATE>` and `shared_shadow_pass::<EARLY|LATE>`. The LATE shadow was already after the prepass (via `early_downsample_depth`); the EARLY one (which draws without occlusion culling) and the shared ones were not.
- **Bigger bug found:** `Core3d`/`Core2d` disable sync points (`auto_insert_apply_deferred: false`), so Bevy's passes only queue their command buffers **at the end of the schedule**, while Prism's (exclusive) executor queues them **immediately**. Every per-view stage (`BeforePrepass`…`PostProcess`) went to the GPU **before** all of that camera's passes: an `AfterMainPass` job was seen by the main pass itself, and a `PostProcess` read the previous frame. Fix: `prism_bevy_compat::render::submit` (`capture_commands` + `DeferredCommands`) and, in `prism_compute/src/render.rs`, each per-view `exec_stage::<S>` captures the commands and a `flush_stage::<S>` (`Deferred`) chained right after it returns them at the topological position. Without this the A9 edges changed nothing.
- Jobs without `#[view]` in per-view stages run **once per root view**, including in each auxiliary point/spot light view (which runs before the cameras). This feeds the point shadows, but multiplies the cost; the test separates the lights so as not to mask the directional one. Jobs with `#[view]` do not run in auxiliary views: point shadows see what the previous camera wrote.
- Bevy 0.20.1's natural order had already put the shadow passes after the executor in this scenario; the edge turns that into a guarantee. There is no schedule shuffle in the test (`prism_test/shuffle` recompiles Bevy with `debug`); sensitivity was checked by removing the edge and inverting it.

### Materials in the graph (prism-aov.15)

- `prism_material::consumer`: one hidden entity per asset (`MaterialConsumer` + `GpuConsumer` + `GpuLabel("material:<name>#<n>")`), maintained via `AssetEvent<M>` in `PostUpdate` before `PrismComputeSystems::Graph`. Stage: `BeforePrepass` with prepass or shadows, otherwise `AfterPrepass`. `SurfaceMaterial::gpu_reads()` (generated) lists the `#[storage(read)]`s and the `#[texture]`s over `GpuTexture`.
- **`GpuTexture` via `#[texture]` (sampled), not `#[storage_texture(read)]`:** it is the common case (kernel writes, material samples) and does not require a compile-time format. `#[storage_texture]` is left for later.
- **Fix in `prism_graph`:** a reader whose previous writer (in spawn order) cannot come before it (stage) ended up **with no edge**. It now falls into the "reader before all writers" path (RAW from those that can, WAR for the others). `cross_frame_read_with_explicit_stages` now has the WAR `r → w`; new test `consumer_is_fed_when_last_spawned_writer_comes_later`.
- One-frame lag: `check_material_lag` (after the graph) warns once per pair when the consumer has a WAR to a writer and no RAW on the same resource, and records it in `MaterialGraphReport`. An intentional `FrameEnd` writer ("for the next frame") also warns.
- `prism_material` now depends on `prism_compute` and `prism_graph`.

### `#[instance]` (prism-aov.13)

- **Without Bevy's plugin:** 0.20.1's `GpuComponentArrayBufferPlugin` panics when several entities with the component are despawned in the same frame (it queues `insert(MeshTag)` on a moved entity that was also despawned). `prism_bevy_compat::instance_array::PrismComponentArrayPlugin` is a port with the same contract (`GpuComponentArrayBuffer` trait, `MeshTag` = index, swap-remove), `try_insert` and a stable handle provided by whoever registers (`prism_material::instance::instances_handle`).
- The derive generates `<Type>Instance` (a component **without** padding, constructible by literal), a `GpuType` twin with `auto_pad` in the hidden module (the `Out`, same name in WGSL), `instance_at(tag)` in the generated module and `Material::default_instance()` (the material's `#[instance]` fields become the default component).
- `material::instance()` with `var<private>` (R4) was not done: the documented form is `<name>::instance_at(in.tag)`.
- **Batching verified** via `prism_bevy_compat::material::opaque_3d_batches` (counts multidraw batch sets, bins and unbatched entities of the `Opaque3d` phase in the render world) and `GpuTestContext::render_preview_probe` (new: inspects the render world before teardown). Each batch set's internals are `pub(crate)` in Bevy: the test asserts "+1 batch set" and "no unbatched entity", not the number of bins.

### Open items

prism-aov.16 part 2 (`clearcoat`/`anisotropy`/`transmission`/`subsurface` features with a differential test, `GpuMesh`, instanced grass), `#[storage_texture]`, `perlin4`/`simplex4`, reflection-based validation of the user module's bindings (`import bevy_prism::globals::x` without `globals(X)`) and the per-stage storage buffer limit (R5). `prism_test/shuffle` does not run in `check.sh`.

## Deviations (Wave 3)

Done on 2026-11-25: prism-aov.21 (`GpuInstances` + surface material), prism-qzi.26 (`GpuMesh`) and prism-aov.16 part 2 (§6.4 matrix features). `./scripts/check.sh` green after each step; `boids`, `particles`, `instances` and `surface_basic` (release, `PRISM_EXIT_AFTER=300`) print PASS.

### Measured results (M4 Pro, Metal, 256×256)

- **Instanced path** (`crates/prism_instances/tests/surface_instances.rs`): 5 instances of a `GpuInstances` with `InstancedMaterial` = the same 5 spheres as 5 entities with the **same** material asset (`MeshTag(i)`, `NotShadowCaster`): **0/255**. Control (shadow-casting reference): 11.7 % > 8. Indirect count written by a kernel (`instance_count = 3` in a buffer of 5) = 3 entities **0/255**; ≠ 5 entities (10.0 % > 8); `instance_count = 5` = 5 entities **0/255**. Golden `instanced_surface`.
- **`GpuMesh`** (`crates/prism_instances/tests/gpu_mesh.rs`): a 33×33 grid generated by a kernel (`RunOnce`) = the same grid built on the CPU: **0/255** with `StandardMaterial` and with a surface material (which uses the generated UV), in forward and with depth + normal prepass + SSAO (shadows included). Control (without the kernel): 42 % > 8. Golden `gpu_mesh_grid`.
- **Allocator reallocation (R9):** after the first capture, 60 new meshes with the same layout make the slab grow (the `GpuMesh` slab's `BufferId` changes: 2702 → 3287 in the recorded run); before and after **0/255** against the CPU.
- **Features** (`crates/prism_material/tests/surface_features.rs`, against the equivalent `StandardMaterial`): `clearcoat` **0/255** in forward and with prepass + SSAO (control: 12 % > 2; the effect is in the highlights); `transmission` (specular, `Transmissive3d`) **0/255** (control 17.4 % > 8); `subsurface` (diffuse transmission) **1/255** (control 17.4 % > 8); `anisotropy` **0/255**, but see below.
- **Stability:** all file goldens (prism_test, prism_material, prism_instances) passed in 3 consecutive runs (`check.sh` plus two more runs of the GPU tests), without rewriting any.

### `GpuInstances` + surface material (prism-aov.21)

- **API:** `InstancedMaterial::new(handle)` on the `GpuInstances` entity, **not** `MeshMaterial3d` (with it, Bevy would draw the entity once via the plain path). Per-instance data come from a material `#[storage(read)]` bound to the same `GpuBuffer`, indexed by `in.instance_index` (as in §4.5); `world_from_local` is the entity's, and it is `vertex()` that positions each instance. `tag = 0`.
- **Pipeline** (`prism_bevy_compat::instanced_material`): `MeshPipeline::specialize` + the `MaterialPipelineSpecializer` steps (`MATERIAL_BIND_GROUP` def, material layout in group 3, OIT, bindless) + the material's `specialize`, with the instanced shaders and the `PRISM_GPU_INSTANCES` def; removes `LOAD_PREPASS_NORMALS` (the instances are not in the prepass). The view key comes from Bevy's `ViewKeyCache` (the same view layout as the main pass).
- **Group 2:** the **same layout** as Bevy's (`mesh_layouts.model_only`), but Prism binds a `mesh[]` with **one** `MeshUniform` (the entity's transform, `SHADOW_RECEIVER` unless `NotShadowReceiver`, allocator metadata or Bevy's fallback). There was no need to swap group 2 or the `compat`: the template reads `mesh[0]` (`ii = 0`).
- **Templates:** two extra shaders per material (`prism_gen/<name>_instanced_{vertex,fragment}.wesl`), generated from the same `vertex.wesl.in`/`fragment.wesl.in` with new markers (`{{MESH_INDEX}}`, `{{USER_INSTANCE}}`, `{{INSTANCE_PACK}}`, `{{INSTANCE_UNPACK}}`, `{{INSTANCE_FIELD}}`). The instance goes to the fragment in a `flat` varying at location 8 (the custom IO is always on in the instanced variant). The plain shaders did not change (earlier goldens remain bit-for-bit).
- **Material (group 3):** found by the asset id in `ErasedRenderAssets<PreparedMaterial>` + `MaterialBindGroupAllocators`, without `RenderMaterialInstances`.
- **`Transparent3d` phase**, sorted by the entity's center; indirect draw with the `instance_count` copied by Phase 2's `prism_instances::count` system (which now also covers this path).
- **Limitations (documented in `prism_instances::surface`):** forward main pass only; no depth/normal/motion prepass, deferred, cast shadows, or SSAO/TAA for the instances (prism-aov.22); no morph targets/skinning; no Bevy frustum culling.

### `GpuMesh` (prism-qzi.26)

- **Deviation from A15/§3.8:** the kernel does **not** write directly into the mesh allocator slab. It writes into plain `GpuBuffer<GpuMeshVertex>` + `GpuBuffer<u32>` (normal kernels, no new `#[mesh(write)]` binding nor `GpuResource::Mesh`), and the render system `prism_instances::gpu_mesh` (`FrameStart`, after the writers via the graph) copies GPU → GPU to the mesh's **current** position in the allocator, **every frame**. That way slab reallocation (R9) never loses or delays the geometry and `MeshAllocatorSettings` does not change. Cost: double the memory and `32·V + 4·I` bytes copied per frame.
- `GpuMeshVertex` (`bevy_prism::mesh`): `position: array<f32,3>`, `normal: array<f32,3>`, `uv: array<f32,2>` (32 bytes, Bevy's interleaved order). `u32` indices relative to the mesh, `TriangleList`. Fixed count (degenerate tail); no indirect count.
- Culling: `GpuMesh` sets `NoFrustumCulling` (`on_insert` hook), or `Aabb` + `NoAutoAabb` with `with_bounds`.
- Verified in Bevy 0.20.1's code: slab growth copies the old contents on the GPU (`SlabAllocator::reallocate_slab`); with Prism's per-frame copy this is not needed.

### §6.4 matrix (prism-aov.16 part 2)

- **`compat` bugs found by the differentials:** (1) anisotropy only set `material.anisotropy_*`; `PbrInput.anisotropy_strength/T/B` were missing (block copied from `pbr_fragment.wesl`); (2) thickness did not scale with the transform (`thickness * length(transpose(world_from_local) * N)`); (3) with `LOAD_PREPASS_NORMALS` Bevy leaves `clearcoat_N` at `pbr_input_new()`'s default, and Prism set it equal to `N` (prepass + SSAO + clearcoat gave 118/255 on 0.12 % of pixels); now same as Bevy. (4) In `specialize`, `STANDARD_MATERIAL_DIFFUSE_OR_SPECULAR_TRANSMISSION` now applies with `transmission` even without the view's transmission texture, as in `StandardMaterial`.
- **Anisotropy not verifiable in this workspace:** Bevy 0.20.1 only compiles anisotropy with the `pbr_anisotropy_texture` cargo feature (def `PBR_ANISOTROPY_TEXTURE_SUPPORTED`), disabled here (enabling it would recompile Bevy). The test ensures equality with Standard, but the control cannot differ. Left for when the feature is enabled.
- Already covered earlier: Lit forward, prepass + SSAO, MSAA 4x, masked, deferred, OIT, Unlit, `vertex()`, `#[instance]`, `#[variant]`. Now also `GpuMesh` and instanced grass (pixels). Untested: clearcoat in deferred.
- Harness: `GpuTestContext::render_preview_twice` (two captures, with scene changes between them). Compat: `mesh_render::mesh_vertex_location` (for the tests).

### Open items

prism-aov.22 (prepass/shadows for the instanced path), anisotropy with `pbr_anisotropy_texture`, clearcoat in deferred, indirect count and direct slab writes for `GpuMesh`, plus the items from earlier waves (`#[storage_texture]`, reflection-based validation, R5).

## Deviations (Wave 4)

Done on 2026-11-25: prism-aov.18 (`rock`), prism-aov.17 (`grass`), prism-aov.19 (`water`) and the documentation for milestone prism-aov.20 (guide [`docs/guide/materials.md`](guide/materials.md), CHANGELOG 0.3.0, README and screenshots `docs/img/phase-3/{rock,grass,water}.jpg`). The `v0.3.0` tag and the commit are left to the author. The workspace version stays `0.0.0`, as in Phases 1 and 2 (the earlier milestones did not change `Cargo.toml`).

### Measured results (M4 Pro, Metal, release)

- **`grass`**: 1280×720 logical window (2560×1440 px, 2× scale; `resizable: false` so AeroSpace does not resize it), `PRISM_NO_VSYNC=1`, 900 frames, no grass shadow (the instanced path does not cast shadows) and with the terrain shadows. Result: **111.6 and 120.7 fps** average over two runs (8.96 and 8.29 ms; p50 8.19 and 5.91 ms; p95 17.0 and 16.8 ms), with 322–346 thousand of the 1M blades visible per frame. Prism GPU (reset + culling + audit, `PRISM_GPU_TIMINGS=1`): 0.56 ms/frame. The "1M at 60 fps" criterion was met in this configuration. Not measured at 1× scale (1280×720 px).
- **`rock`**, with the camera and light still and only the front rock changing:
  - moss (`MOSSY` → material without moss): the top's "green" drops from +0.051 to +0.037;
  - wetness (`wetness = 1`): luminance ×0.62;
  - another rock: Δ 0.0000.
- **`water`**, with the camera still:
  - waves: the water changes 0.011 between two captures and the sky 0.0000;
  - depth fade: the shallow water's green is 0.56 versus 0.21 in the deep part;
  - transmission: the buoy seen through the water gives rgb (0.18, 0.10, 0.10), with red dominant.

### `rock` (prism-aov.18)

- The textures (albedo, normal map, moss; 512², tileable via periodic noise) are painted by a `RunOnce` kernel (the workspace's Bevy does not read PNG/KTX2). The `Repeat` sampler is set on the `Image` right after `storage_texture_2d`, before the first extraction.
- The rocks are icospheres cut by planes and deformed by noise on the CPU, with smooth normals summed per position (the icosphere duplicates vertices at the UV seam). The cavity goes into the vertex color and drives the moss and occlusion.
- Variants on screen:
  - `triplanar` (rocks) and UV (ground);
  - `mossy` on and off;
  - `HAS_NORMAL`: the ground has no normal map.
- The §4.5 `Quality` was not used.
- `#[instance] wetness`: the rocks use `material.default_instance()`. Without it, the material field produces the `field never read` warning in a binary (the generated method is `pub`, but dead), and clippy with `-D warnings` fails. Not changed in the derive; documented in the guide (troubleshooting).
- The check only runs with `PRISM_EXIT_AFTER`: it swaps the front rock's material for about 2 s.

### `grass` (prism-aov.17)

- Deviations from §4.5:
  - **Culling.** The kernel tests a conservative sphere against the 5 planes (reversed Z, no far plane) extracted from `view.clip_from_world`. It also thins blades with distance (14 → 70 m, keeps 12 %, stable hash of the index) and widens the remaining ones (`1/√keep`, up to 2.5×).
  - **Order.** A `CullReset` in `FrameStart` zeroes `args[1]` (the `instance_count`) and the audit counter. The culling (`#[view]`) runs in `BeforePrepass`.
  - **Wind.** The per-blade gust is computed **in the kernel** and written into the visible copy's `Blade.sway` field. `vertex()` reads `sway` and `weather` (direction and flutter). `Weather` gained `time` (the scene clock, which the check pauses).
  - **Material.** `prepass = false, shadows = false`: the material consumer goes to `AfterPrepass`, after the culling, with no one-frame lag (`MaterialGraphReport.lagging` empty, checked in the PASS).
- `AuditGrass`, also per camera and after the culling, counts the blades in `visible[0..count]` outside the frustum (with slack) or with invalid data. It measures 0 in every frame. A bug in the seed (the reserved word `patch` in WESL) was caught by it: everything ended up at the origin and the audit counted ~1M.
- A single camera only: `visible`/`args` is shared. With several cameras, each needs its own buffer, because one camera's draw would see the last one's culling.
- Check:
  - 3 captures with the camera still (wind 0 → 1.2 → 0): the wind difference is 0.27; 0 → 0 gives 0.00000;
  - the kernel's wind echo equals one of the last values the CPU set, in every frame;
  - the visible count changes with the camera.

### `water` (prism-aov.19)

- **Minimal `bevy_prism::scene`** (`prism_bevy_compat/src/wesl/scene.wesl`, registered by `PrismMaterialPlugin`) has `scene_depth_linear`, `fragment_depth_linear`, `has_scene_depth` and `SCENE_DEPTH_NONE`. It uses `bevy_pbr::prepass::utils::prepass_depth` and `bevy_pbr::render::view_transformations::depth_ndc_to_view_z`, only with `DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED`; otherwise it returns `SCENE_DEPTH_NONE`. There is no dedicated GPU test: the `water` PASS (depth fade) is the check.
- **Finding:** specular transmission **with the scene** requires `ScreenSpaceTransmission` on the camera. In Bevy 0.20.1 it is an optional component, and without it only the environment map is refracted (the water came out black). The `transmission_matches_standard` test (wave 3) compares Prism and Standard **without** that component, so it only covers the environment map path. Both sides are bit-for-bit identical, but scene refraction was not tested there. Documented (CHANGELOG, guide); a differential with `ScreenSpaceTransmission` remains an open item.
- `thickness` does not visibly change the image in this scene. The shallow water looks light and milky over the sand because, without an environment map, the specular reflection of `GlobalAmbientLight` is white. The material mitigates this with `occlusion = 0.35` (outside the foam) and `reflectance = 0.35` (F0 ≈ 0.02).
- Waves: three directional sinusoids with an analytic normal (not Gerstner). The fine ripples are the gradient of `fbm2` + `simplex2` in the fragment, without a texture.

### Infra

- `bevy_prism::example`: `ExampleCaptures` (named window captures via `Screenshot`), `mean_color` and `world_to_capture`.
- No infra bug was fixed in this wave. The missing `ScreenSpaceTransmission` is described above.

### Open items

- prism-aov.22 (shadows/prepass for the instances);
- transmission differential with `ScreenSpaceTransmission`;
- grass with several cameras (one buffer per view);
- measuring `grass` at 1× scale;
- full `bevy_prism::scene` (prism-0cz.3);
- the items from earlier waves (`#[storage_texture]` in materials, reflection-based validation, R5, anisotropy with `pbr_anisotropy_texture`, clearcoat in deferred).

## Deviations (v0.3.1)

Done on 2026-11-25, patch milestone prism-aov.33: prism-aov.25, .27, .28, .29, .30, .31, .32, prism-3xc.8, prism-3xc.9 and prism-r9i.16. `./scripts/check.sh` green (GPU tests without `SKIP`). Examples (release, `PRISM_EXIT_AFTER=300`, one at a time): `boids`, `game_of_life`, `fluid`, `particles`, `instances`, `headless_sum` and `surface_basic` print PASS; `rock`, `grass` and `water` gave FAIL **with the Mac's screen locked** (`CGSSessionScreenIsLocked = true`, display off since 16:34): every window capture comes back black (`boids`, which passes, also captures black; forcing prism-3xc.9's run conditions changes nothing). The parts that do not depend on capture pass (in `grass`: visible counts, frustum audit and wind echo). `grass` passed with capture at 15:58, before the lock (but before prism-3xc.9). ~~Re-run the three with the screen unlocked before the tag.~~ Resolved with offscreen captures (prism-aov.35, below): all three pass with the screen locked. The `v0.3.1` tag and the commit are left to the author.

### Measured results (M4 Pro, Metal)

- **Transmission with `ScreenSpaceTransmission`** (prism-aov.25, `surface_features.rs::transmission_with_screen_space_matches_standard`): transmissive spheres in front of colored bars, Prism vs `StandardMaterial` **0/255** (criterion ≤ 1/255). Controls: the same Prism without `ScreenSpaceTransmission` (environment map only) 16.0 % > 8; `transmission = 0` 17.0 % > 8. New `PreviewSettings::transmission` in the harness. Golden `feature_transmission_screen_space`.
- **Clearcoat in deferred** (prism-aov.30): Prism deferred vs Standard deferred **0/255** (criterion ≤ 1/255); control (clearcoat 0) 12.0 % > 2. Deferred was really used: forward vs deferred of the same material gives 3/255 (G-buffer quantization). Golden `feature_clearcoat_deferred`. No Bevy limitation.
- **`#[storage_texture]`** (prism-aov.29, `surface_storage_texture.rs`): a kernel writes `GOOD` (inferred stage) and a `FrameEnd` job spoils it with `BAD`; the material reads with `textureLoad` in the same frame and gives **0/255** against `StandardMaterial` with the `GOOD` color; `MaterialGraphReport.lagging` empty. Control (`AfterMainPass` writer): 5.3 % > 8. Golden `storage_texture_same_frame`.
- **Grass at 1×** (prism-aov.32, [`docs/perf/grass.md`](perf/grass.md)): 1280×720 px **160–166 fps** (6.0–6.2 ms); 2560×1440 px 122–123 fps (8.1–8.2 ms); Prism GPU 0.41 ms. Three interleaved runs per scale, load ≈ 6–8.
- **Compute cost without jobs** (prism-3xc.9, [`docs/perf/overhead.md`](perf/overhead.md)): `idle − nocompute` from **+0.059 to +0.011 ms** (5 interleaved rounds) and +0.015 ms (9 rounds, new binary only). With jobs, nothing changes (`prism − raw` ≈ +0.075 ms).
- **R5** (prism-aov.28): the M4 Pro's Metal gives `max_storage_buffers_per_shader_stage = 29`. In the preview's main pass, Bevy itself uses **4 storage buffers in the fragment** (`mesh_view_layout` 8, 9, 10 and `mesh[]`) and **3 in the vertex** (`mesh_view_layout` 14, `mesh_layout` 0 and 9); in the prepass, 1 in the fragment. At the WebGPU limit (8), **4** remain for a material in the main pass fragment (`#[storage]` + instances + globals).

### User module validation (prism-aov.27)

- **Via the WESL AST, not naga** (like `vertex()`/`Varyings`): the user module has no entry point. `prism_material::codegen::validate::validate_user_module` compares hand-written `var`s with `@group/@binding` against the generated layout (`SurfaceMaterial::bindings()` + `SurfaceMaterial::globals()`, new): group ≠ 3, nonexistent binding, resource type, WGSL type (`array<T>`, `texture_<dim>`, `texture_storage_*`), write access and name. It also flags `import bevy_prism::globals::x` without `globals(X)` and `<name>::item` / `prism_generated::<name>::item` that the generated module does not declare (with "did you mean").
- The diagnostics (`prism::binding`, `file:line:column` + snippet) go to the log, to `SurfaceDiagnostics` (new resource, per material) and as a `ShaderError`, when the module loads or changes (before any pipeline). The pipeline is not blocked: Bevy's compiler error still shows up afterwards.
- **Not covered:** struct fields (`rock::params.wrong_field` only fails in Bevy's compiler) and the type of the `struct` inside the uniform (only the type name is compared).

### R5: storage buffer limit (prism-aov.28)

- `prism_gpu::capabilities::storage_buffer_limit()` (the device's `max_storage_buffers_per_shader_stage`, published in `finish`/when the device changes) and `set_storage_buffer_limit_override` (to validate the web limit on desktop, `WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE = 8`). It is **process-global**: the material's `specialize` has no access to the `World`.
- **Kernels** (typed and `ComputeJob`): counted during variant validation; above the limit, `JobStatus::Error`/`ShaderError` with the list (`@group @binding `name`: type (file.rs:line)`), without reaching wgpu. Each variant's validation is memoized by WGSL: changing the override at runtime does not revalidate an already-validated kernel (the test uses two kernel types).
- **Materials:** the generated `specialize` calls `prism_material::specialize::check_storage_buffer_limit::<M>` with the full descriptor (all 4 groups, already with the material layout), counts per stage (vertex/fragment) and lists Bevy's and the material's by name. Above the limit, it records the message (log + `storage_limit_reports()`), swaps the shaders for one that does not compile (`prism_storage_buffer_limit_exceeded_see_log`) and empties the layout: Bevy's `PipelineCache` marks the pipeline as an error without reaching wgpu. **Deviation:** Bevy 0.20.1's `SpecializedMeshPipelineError` only has the `MissingVertexAttribute` variant (private fields), so `specialize` cannot return its own error. `vertex.buffers` cannot be empty (`SpecializedMeshPipelines` indexes `buffers[0]`; panic verified).
- **Not counted:** the per-stage storage **textures** limit (4 in WebGPU), which now also applies to `#[storage_texture]`.

### `#[storage_texture]` (prism-aov.29)

- `#[storage_texture(read, format = "rgba8unorm")]` (+ `dim = "3d"`) on `GpuTexture` or `Handle<Image>`: `var <field>: texture_storage_<dim><format, read>` in the generated module (`MaterialBindingKind::StorageTexture`, new variant), visible in vertex and fragment, read with `textureLoad`. `GpuTexture` becomes a consumer in the graph (like `#[texture]`). Writing (`write`/`read_write`) is a compile error. The format needs read-only storage support (wgpu validates `STORAGE_READ_ONLY` in the layout).
- **Finding in the test:** the control with the writer in `AfterMainPass` only differs without the point light's shadow: its auxiliary views run before the camera and execute the jobs without `#[view]` of the per-view stages (already recorded in wave 2–3). The test disables that shadow.

### Reserved words (prism-3xc.8)

- `prism_macros::wgsl_names`: WGSL's keyword and reserved-word lists (the same as `naga`'s and `wgsl-parse`'s, which includes WESL's) plus a leading `__`. Checked: fields of `GpuType`/`gpu_type`, of `Kernel` (except `#[variant]`, which becomes an uppercase def), of `MaterialGlobals` and of `SurfaceMaterial` (except `#[variant]`/`#[blend]`), and the kernel, globals and material names. Message: "the field `active` goes to the shader, but it is a WGSL/WESL reserved word; rename it (e.g. `active_` or `is_active`)". `compile_fail` doctest in `prism_gpu`.
- **Findings when enabling the check:** three uses that would only break at runtime, none on a GPU-tested path: the `target` field in `prism_compute/tests/kernel_cpu.rs` (CPU-only test) and in the `Kernel` docs' `no_run` examples, and the `Pass` kernel (module `prism_generated::pass`) in the `GpuAlgorithm` example. Renamed.

### `#[instance]` without warning (prism-aov.31)

- The generated `__prism_bindings` (always reachable via `AsBindGroup`) reads the `#[instance]` fields (`let _ = &self.field;`). `rock` creates the component by literal (`RockInstance { wetness: 0.0 }`), without `default_instance()`, and compiles without warnings (release and clippy `-D warnings`). Troubleshooting line removed from the guide.

### Base systems only when there is work (prism-3xc.9)

- `prism_compute::activity` (`ComputeActivity`, `compute_active`, `render_compute_active`, `GRACE_FRAMES = 8`). The job count reuses the kernel registry's `Add`/`Remove` observers; the state is an `Arc` shared with the render world, and the grace window uses Bevy's `FrameCount` (without it, everything always runs).
- **Criterion at the limit:** see the numbers above and the "honest reading" in `docs/perf/overhead.md`. The rest is the executor's bookkeeping for the skipped systems (which stay in the schedule) and `KernelAsset`'s asset systems (≈ 0.002 ms).
- The `bench_raw_vs_prism` example gained the `nocompute` mode and `PRISM_BENCH_ROUNDS`.

### wgsl-analyzer (prism-r9i.16)

- Verified with the `wgsl-analyzer 0.11.538-standalone` server (binary from the `2026-11-02` release), via a scripted LSP client, against the real mirror in `target/prism/wesl` (`docs/guide/editor-wgsl-analyzer.md`): go to definition (material → `prism_generated/rock.wesl`, library → `bevy_prism/uv.wesl`, kernel → `prism_generated/boids.wesl` and `boids/types.wesl`), member autocomplete (`rock::params.` → the 6 fields), diagnostic for a nonexistent item, no false diagnostics (the generated modules' `constants::` needs no stub).
- **Unverified:** the VS Code extension (server only), other editors. **Analyzer limitations:** autocomplete after `rock::` does not list the module's items; empty hover.

### Infra

- `PrismExamplePlugin`: `PRISM_SCALE_FACTOR=f` fixes the window scale, and the output prints the window's logical/physical size.
- **Measurement pitfall:** running `target/release/examples/<x>` directly (outside `cargo run`) does not find the assets without `BEVY_ASSET_ROOT=crates/bevy_prism`. `grass` gives FAIL and the benchmark's `prism` mode dispatches nothing (no visible error in the `RESULT`).

### Wrap-up: prism-aov.35, .36 and .37

Done on 2026-11-25, **with the Mac's screen locked** (`CGSSessionScreenIsLocked = true`). The 10 examples (release, `PRISM_EXIT_AFTER=300`, one at a time) print PASS, including `rock`, `grass` and `water` with offscreen captures:

- `rock`: textures 262144 pixels; moss: top green +0.037 → +0.051; wetness ×0.62; another rock Δ 0.0000 (the same numbers as v0.3.0).
- `grass`: visible 333973..345008 of 1M; outside the frustum 0; wind echo 293 ok; captures: wind 0→1.2 changes 0.2720, 0→0 changes 0.00000, green +0.117.
- `water`: waves 0.022 (sky 0.0000); depth fade 0.554 vs 0.208; submerged buoy rgb (0.17, 0.08, 0.09).

**prism-aov.35 (captures):**
- `ExampleCaptureCamera` (marker for the main camera): under `PRISM_EXIT_AFTER` (without `PRISM_CAPTURE=window`) `PrismExamplePlugin` swaps its `RenderTarget` for an `Image` of the window's physical size, and a 3D presentation camera (orthographic, unlit quad on layer 31, `Tonemapping::None`, `NoPrismViewJobs`) shows the image in the window. `ExampleCaptures::request` and `PRISM_SCREENSHOT` use `Screenshot::image`. A second camera, not a copy of the main one: copying arbitrary camera components (fog, transmission, prepasses) is fragile, and swapping the camera's own target keeps everything.
- **Finding (Bevy 0.20.1):** `ImageRenderTarget { scale_factor: 2.0 }` comes out **all black** (minimal camera with red clear: scale 1 → red; scale 2 → black). The image uses scale 1, and `world_to_capture` now reads the scale from the camera's target (`logical_target_size`), not from the window.
- **Finding:** the presentation camera repeated the `#[view]` jobs (`grass`'s culling ran again with its frustum: "outside the frustum: 324869"). Hence `prism_compute::NoPrismViewJobs` (extracted by its own system; in per-view stages the executor runs nothing on that camera). The camera queries of `rock`, `grass` and `water` filter by `ExampleCaptureCamera`.
- An all-black capture (RGB = 0 in every pixel), or one requested and not received, with the check failing: `SKIP (capture unavailable: <reason>; check: ...)`, exit code 77 (`SKIP_EXIT_CODE`). `ExampleCheck::skip` to skip explicitly. Before the scale problem was found, the offscreen `rock` printed exactly that `SKIP` (and not `FAIL`).
- **Finding:** the examples ignored the `AppExit` from `App::run()`: `FAIL` exited with code 0. Now `main` returns `AppExit` (10 examples + `readback_bench`).
- **`water` and the frame rate:** with the screen locked the loop runs at 60 Hz (unlocked, 120 Hz), so the wave phase at the capture frame changes; the buoy sample (0.12 m below the waterline, amplitude 0.07 m) fell into the foam: rgb (0.24, 0.18, 0.17), a legitimate FAIL of a fragile check. Under `PRISM_EXIT_AFTER`, `TimeUpdateStrategy::ManualDuration(1/120 s)`: the result no longer depends on the screen.
- **Unverified:** the presentation in the window (the screen was locked; only the offscreen image was seen, via `PRISM_SCREENSHOT`).

**prism-aov.36 (assets):** `bevy_prism::example::asset_root_error(&App)` checks `FileAssetReader::get_base_path()` + `AssetPlugin::file_path`. `PrismExamplePlugin` prints `ERROR (prism): assets folder not found: <path> (base = BEVY_ASSET_ROOT | CARGO_MANIFEST_DIR | executable folder). Outside cargo run, point BEVY_ASSET_ROOT ...` in `build`, and the final result becomes `FAIL` with the same message (code 1); `bench_raw_vs_prism` exits with code 1. Verified by running `target/release/examples/surface_basic` directly (FAIL with the message) and with `BEVY_ASSET_ROOT=crates/bevy_prism` (PASS).

**prism-aov.37 (global jobs in auxiliary views):**
- `exec_stage` (`prism_compute/src/render.rs`): in per-view stages, nodes without `#[view]` run **once per frame** (`PreparedJobs::global_done`, reset in `begin_frame`): in `BeforePrepass`, on the first root view (which may be an auxiliary shadow view; that way the writer keeps feeding the point shadows in the same frame, and `before_prepass_job_feeds_shadow_passes_same_frame` stays green); in the other stages, on the first camera (an auxiliary view has no main pass). `RootNonCameraView` re-exported in `prism_bevy_compat::render`.
- **Contract change:** with several cameras, a job without `#[view]` in a per-camera stage runs 1× per frame (it was 1× per camera since Phase 1). Scenario 3 of `gpu_kernels` now expects 2 cameras → 1. Per-camera work is `#[view]`.
- **Finding:** the wave 2–3 text above ("Jobs with `#[view]` do not run in auxiliary views") was wrong: `prepare_view_groups` creates bind groups for every `ExtractedView`, including the shadow faces, and the `#[view]` job ran on them. Now `#[view]` nodes and render systems only run on cameras.
- Test `prism_compute/tests/shadow_views.rs`: 3 shadow-casting point lights (18 auxiliary views), 2 cameras + 1 with `NoPrismViewJobs`, one `RunEvery::Frame` and one `RunOnce` job per stage counting with `atomicAdd`. With the fix: `[28, 28, 28, 28, 28, 28]` over 28 frames, `RunOnce` = 1 per stage, `#[view]` = 56 (2 per frame). Without the fix (code from commit 7a57bca): `[24, 480, 480, 480, 480, 24]` (20 views per frame).

### New open items (for beads)

1. Residual compute cost without jobs (≈ 0.01–0.015 ms): remove the base systems from the schedule when there are no jobs (a dedicated schedule run by a system), without breaking the public sets.
2. R5 for storage **textures** (4 per stage in WebGPU) and for uniform buffers, in the same `check_storage_buffer_limit`.
3. R5 with more views/variants: OIT and other Bevy features add storage buffers in the fragment; counting in `specialize` already covers it, but there is no test with OIT.
4. User module validation: struct fields (`rock::params.field`) and uniform struct types.
5. Jobs without `#[view]` in per-view stages (`AfterMainPass`, ...) also run in the point/spot lights' auxiliary views, before the camera (wave 2–3; rediscovered in the `#[storage_texture]` test). **Done:** prism-aov.37.
6. `bench_raw_vs_prism`/`grass` run as a binary: fail with a clear message when the shader does not load (today the benchmark's `prism` mode measures a frame without dispatch). **Done:** prism-aov.36 (missing assets folder; a shader that exists but does not compile still has no message of its own in the benchmark).
7. Examples with window capture (`rock`, `grass`, `water`): with the screen locked the captures come back black and the example gives FAIL with zeroed numbers; detect an all-black capture and say "capture unavailable" instead of a silent FAIL. **Done:** prism-aov.35 (offscreen captures + `SKIP`).
8. wgsl-analyzer: check the VS Code extension and follow path autocomplete (`rock::`) and hover in upcoming versions.
9. See the offscreen presentation camera in the window with the screen unlocked (quad orientation, colors) and also run `rock`/`grass`/`water` with `PRISM_CAPTURE=window`.
10. `ImageRenderTarget` with `scale_factor ≠ 1` comes out black in Bevy 0.20.1: isolate the cause and report upstream (or record it as a Bevy limitation).
11. `#[view]` jobs no longer feed the point/spot shadows (they don't run in auxiliary views): if a use case needs per-shadow-face culling, offer it explicitly (opt-in per job).

## Deviations (v0.3.2)

Done on 2026-11-25, patch milestone prism-aov.34: prism-aov.22, .41, .26, .38 and .39 (prism-aov.40 is left to the author: it needs the screen unlocked). `./scripts/check.sh` green. The 10 examples (release, `PRISM_EXIT_AFTER=300`, one at a time, **screen locked**) print PASS. The `v0.3.2` tag and the commit are left to the author.

### Measured results (M4 Pro, Metal)

- **Instanced path in the prepass and shadows** (`crates/prism_instances/tests/surface_instances.rs`, against 5 plain entities with the same material, all casting shadows; directional light with cascades + shadow-casting point light): forward **0/255**; depth + normal prepass + SSAO **0/255**; deferred **0/255**; indirect count written by a kernel (3 of 5) **0/255**. Controls: `NotShadowCaster` on the instances 11.7 % > 8; SSAO changes 5.2 % of pixels > 2 in this scene. With no shadow on either side, it is still 0/255 (v0.3's main pass did not change). Goldens `instanced_surface` (rewritten: now with shadows), `instanced_surface_ssao`, `instanced_surface_deferred`.
- **Per-view list** (same file): `GpuInstances::per_view` + a `#[view(info)]` kernel with `RunInShadowViews` = 5 entities with shadows, **0/255** (cascades **and** point light faces); the same job without `RunInShadowViews` = instances without shadow, 0/255 (control against the reference: 11.7 % > 8).
- **Jobs in shadow views** (`crates/prism_compute/tests/shadow_views.rs`): 3 point lights + 1 directional, 2 cameras with jobs + 1 with `NoPrismViewJobs`. With `RunInShadowViews`, executions `[camera, cascade, point face, spot] = [36, 144, 324, 0]` (exactly 2 : 8 : 18 per frame); without, `[36, 0, 0, 0]`. Slots: cameras, then the cascades, then the faces (verified via `seen[slot] = kind`).
- **R5** (`crates/prism_material/tests/storage_limit.rs`): the preview's main pass fragment = 4 Bevy storage buffers without OIT and **7 with OIT** (`mesh_view_layout:oit_enabled` 8, 9, 10, 28, 29, 30 + `mesh[]`): a transparent material with 4 `#[storage]` fits in 8 without OIT and does not fit with it. Bevy uniform buffers in the main pass fragment: 4 (+ the material's `params` = 5; in the vertex, 3). 5 `#[storage_texture]` exceed the WebGPU limit (4) in vertex and fragment, in the main pass and in the prepass.
- **`grass`** (release, `PRISM_EXIT_AFTER=300`): PASS with the camera seeing 334–345 thousand blades, 0 outside the frustum, lists for the 4 cascades of 127–440 thousand blades, 0 outside their frustum, 0 blades without room in the list; the capture without the grass shadow (`NotShadowCaster`) is ×1.27 brighter in the bottom half. Split screen (`PRISM_GRASS_CAMERAS=2`): camera 0 sees 198–207 thousand, camera 1 222–226 thousand, **0 outside each one's frustum**, both cameras' cascades 76–424 thousand, 0 outside.
- **Prism GPU in `grass`** (`PRISM_GPU_TIMINGS=1`, one compute pass per dispatch, 1× and 2×): without shadow culling (`PRISM_GRASS_SHADOWS=camera` or `off`) **0.27 ms**/frame; with per-cascade culling (default) **1.16–1.20 ms** (≈ +0.9 ms: 4 culls of 1M blades and 4 audits); two cameras with both cameras' cascades **3.65–3.72 ms** (10 views).
- **fps** (screen unlocked, 120 Hz, `PRISM_NO_VSYNC=1`, 1280×720 logical; prism-aov.42): in the default check mode (offscreen), `cascades` 88–99 fps at 1× and 83–85 at 2×, `camera` 84–99 and 86–87, `off` 134–136 and 87–92; with `PRISM_CAPTURE=window`, `cascades` 108–112 and 85–89, `camera` 116–121 and 89–94, `off` 158–162 and 120–122 (= v0.3.1). The frame is GPU-bound (drawing ≈ 1M blade instances in the 4 cascades: GPU ≈ 4.5 → 11.5 ms at 1× in the window) and quantized by the composited window's 8.33 ms interval; the CPU waits on the swapchain. Details in [`docs/perf/grass.md`](perf/grass.md) and in "Screen unlocked" below.

### Shadow culling: the choice (prism-aov.41)

Three options, all on top of the same grass culling kernel:

1. **`#[view]` job per shadow view, opt-in (`RunInShadowViews`)**, with one list per cascade/face. **Chosen.** Each cascade draws only the blades inside its side planes (including those between the light and the near plane, because Bevy clamps the depth of directional shadows), including the off-screen ones that cast shadows into it. The shadow LOD uses the distance to the owning camera (`PrismViewInfo.camera_position`), not to the cascade, and the remaining blades are a subset of the ones the camera draws (same hash). Measured cost: ≈ +0.9 ms of GPU per frame for 4 cascades and 1M blades (≈ 0.22 ms per cascade), and 16.6 MB of list per slot (`CAP` = 520 thousand × 32 bytes). Generalizes without new code to point/spot light faces.
2. **The camera's list in the cascades (`ShadowSlots::Camera`)**: zero compute cost (0.27 ms, same as without shadows), but only what the camera sees casts shadows: with a low sun, blades just below and beside the frame (off-screen) would cast shadows into it and don't, and shadows pop in/out at the edges when the camera turns. Each cascade draws the camera's whole list (≈ 340 thousand blades × 4). It remains as a `GpuInstances` option (and `PRISM_GRASS_SHADOWS=camera` in the example). In the check's captures the difference does not show (the grass shadow darkens the scene ×1.279 versus ×1.275), because the check's still camera has the sun behind it.
3. **Combined frustum (the camera's, extended in the light direction)**: a single list for all cascades, with one extra culling instead of four. Discarded: each cascade would draw the union (the same vertex problem as option 2), the extended volume's geometry is specific to directional lights (point lights would need another path) and the compute gain (≈ 0.7 ms) does not make up for the draw cost, which could not be measured with the screen locked.

What remains of (1) is the per-view compute: with two cameras, 10 views × 1M blades gives 3.65 ms. Hierarchical culling (field cells tested before the blades) would reduce that for all views; left as an open item.

### `GpuInstances` in the prepass and shadows (prism-aov.22)

- **Binned phases, `NonMesh` items** (`prism_instances::surface::queue_surface_instances_depth`): Bevy 0.20.1's binned phases are retained across frames; Prism removes (`BinnedRenderPhase::remove`) and re-adds its items every frame. Keys: `ShadowBatchSetKey`/`OpaqueNoLightmap3dBatchSetKey` with the pipeline, the draw function, the material bind group index and the mesh's real slabs; bin = mesh id.
- **Pipeline** (`prism_bevy_compat::instanced_material::InstancedPrepassSpecializer`): Bevy's `PrepassPipelineSpecializer` with a copy of the `MaterialProperties` in which `Prepass{Vertex,Fragment}Shader` and `Deferred{Vertex,Fragment}Shader` are the instanced ones. **Finding:** `MaterialProperties` is not `Clone` in Bevy 0.20.1; the compat copies it field by field (breaks if Bevy adds a field). The view key comes from `LightKeyCache` (shadows) and `ViewKeyPrepassCache` (prepass), always with `PREPASS_READS_MATERIAL` (`vertex()` reads the material) and `MAY_DISCARD` for non-opaque materials, like Bevy's `specialize_shadows`/`specialize_prepass_material_meshes`.
- **Draw:** Bevy's `SetPrepassViewBindGroup<0>` + `SetPrepassViewEmptyBindGroup<1>`, and the same command as the main pass for groups 2 (the one-element `mesh[]`) and 3 (material).
- **Template:** new shader `prism_gen/<name>_instanced_prepass.wesl`. In the prepass IO, location 7 (Bevy's `instance_index`, always 0 on the instanced path) carries the draw's instance (`prism_instance`), because the prepass/deferred locations 0–9 are taken and the varyings go from 10 to 15. `prism_to_vertex_output` returns `instance_index = 0`. The prepass now also calls `surface()` with the instance's `SurfaceInput.instance_index`.
- **Order:** the indirect count of a draw whose material goes into the prepass or shadows is copied in `BeforePrepass` (`prism_instances::count_depth`), which also runs in the point/spot shadows' auxiliary views (`PrismRenderSystem::in_shadow_views`, new): they run **before** the cameras. The copy is idempotent; each execution copies all slots.
- The main pass keeps `LOAD_PREPASS_NORMALS` when the material has a prepass. A deferred material on a deferred camera does not go into the main pass (as in Bevy).
- **Not done:** motion vectors from the entity's movement (`previous_world_from_local` = the current one).

### View slots, `#[view(info)]` and `RunInShadowViews` (prism-aov.41, prism-aov.26)

- `PrismViewSlots` (render world, `RenderSystems::PrepareViews`, after `prepare_lights` creates the shadow views): cameras without `NoPrismViewJobs` by `(Camera::order, entity)`, then each camera's cascades (in `ViewLightEntities` order), then the point/spot faces (by light and face). One uniform buffer with a `PrismViewInfo` (32 bytes) per slot, at the device's offset alignment; each view has its own `@group(1)` bind group.
- `RunInShadowViews` (a job component) is extracted with the job; in the `BeforePrepass` executor, on a camera the dispatch repeats for each of its cascades (each one's `@group(1)`), and on an auxiliary view (point/spot face) only the nodes with `RunInShadowViews` run, with that view. The other stages never run in shadows.
- `GpuInstances::per_view`: the indirect draw has one entry per slot with `first_instance = slot × capacity` (requires `INDIRECT_FIRST_INSTANCE`; without it, a warning and nothing is drawn). `@builtin(instance_index)` includes `first_instance`, so `vertex()` reads the buffer directly. **Finding:** the §3.8 text ("WGSL has no `first_instance`") holds for Bevy's `mesh[]`; for a user buffer, `first_instance` solves it.
- Cameras with `NoPrismViewJobs` (the examples' presentation camera) have no slot: the per-view draw skips them. **Finding:** Bevy creates and draws the directional shadow cascades **per camera**, including for the offscreen presentation camera (the terrain and trees go into them); extra GPU cost that only exists with `PRISM_EXIT_AFTER`.

### `grass` (prism-aov.26 and the milestone's visual part)

- One list per slot (`CAP` = 520 thousand; 5 slots with one camera = 83 MB, 10 with two = 166 MB). Culling in a cascade uses only the 4 side planes, discards beyond 40 m from the camera (the cascades' `maximum_distance`) and thins more with distance (`keep × (1 − 0.8 · smoothstep(6, 40, d))`, widening up to 4×). Without this LOD, the largest cascade exceeded 770 thousand blades.
- The audit runs on each view with a list (cameras and cascades), in `CAP` threads with early exit; it counts the blades outside the frustum and those that did not fit in the list.
- Seven trees (`StandardMaterial`) cast shadows on the grass; light at ≈ 18° above the horizon, from behind the initial camera. Check: besides the three wind captures, a fourth with `NotShadowCaster` on the grass (wind 0, still camera) must be > 3 % brighter in the bottom half; it measures ×1.27.
- `PRISM_GRASS_CAMERAS=2` splits the screen (viewports) with two cameras on opposite orbits; pixel captures are off in this mode (the second camera does not go to the offscreen image) and the check is each camera's audit. `PRISM_GRASS_SHADOWS=cascades|camera|off`.
- New screenshot `docs/img/phase-3/grass.jpg` (1280×720 offscreen, downscaled to 900 px): the shadow of an off-frame tree covering the foreground, the trees' shadows in the background, the grass darkening between the blades.

### R5 with storage textures and uniforms (prism-aov.38)

- `prism_gpu::capabilities::StageResource` (`StorageBuffers`, `StorageTextures`, `UniformBuffers`), `stage_limit`/`set_stage_limit_override` per resource (the old storage buffer functions remain, on top of these). `GpuCapabilities` gained the two new limits.
- Material: `check_stage_limits::<M>` (the generated `specialize` calls this one; `check_storage_buffer_limit` became an old name for it) counts all three in the full layout and names `#[storage]`, `#[storage_texture]` and the `params` uniform. Kernel: `check_stage_limits` counts `#[storage]`, `#[storage_texture]`, `#[uniform]` and the uniform `#[view]`/`#[view(info)]`s.
- **Finding:** a rejected pipeline stays in that `App`'s Bevy specialization cache; restoring the limit does not rebuild it (the uniforms test uses MSAA 4x to get a different key). This already held for storage buffers.

### Field validation (prism-aov.39)

- `validate_user_module` reads the fields of the generated struct (`StructDef::source`, without the `@align`/`@size` attributes) of a uniform or of a storage's element, and checks `material::binding.field` and `material::binding[..].field` (balanced brackets). The diagnostic points at the field's column, suggests the closest name and lists the fields. It does not follow local variables (`let b = material::buf[i]; b.field`) or nested fields.

### Infra

- **Finding (measurement):** with the screen locked, the example loop stays at 60 Hz even with `PRISM_NO_VSYNC=1` and without the presentation camera (tested and reverted), and `ioreg`'s "Device Utilization %" reads ≈ 100 % even in `surface_basic`: it is useless as a measure. Bevy's `RenderDiagnosticsPlugin` only gives CPU times on this Metal (the GPU spans use timestamps inside the encoder). v0.3.2's fps is left for a session with the screen unlocked.

### Screen unlocked (prism-aov.40, prism-aov.42; 2026-11-25)

- **`grass` failed the "wind echo" (6 of 291 frames) with the screen unlocked: the check was wrong, not `MaterialGlobals`.** The check compared the wind echoed by the kernel (`stats[0]`, from `CpuMirror`) with the **last 8** winds set by the CPU, every frame. Two flaws: (1) the fixed 8-frame window assumes the readback is never more than 7 frames old, but the readback age varies: 3–4 frames in steady state and 6–10 frames in the first ≈ 15 frames, when the CPU (without the locked screen's 60 Hz cap) runs ahead of the GPU, which is still compiling pipelines and seeding 1M blades; (2) the mirror repeats the last readback until the next one arrives, and each repetition was checked again against a window that had already moved, so a correct 8-frame-old readback failed on several consecutive frames. Instrumented: in all 292 frames of a failing run, the echoed value was **exactly** the wind the CPU set in the frame tagged by the readback (`CpuMirror::frame()`); the 4–6 failures were readbacks aged 8–10, all in frames 12–14. At 60 Hz the CPU didn't get that far ahead and always passed.
- **Fix (the check became stricter, not looser):** the example stores each frame's wind (`FrameCount`) and checks each **new** readback (`CpuMirror::updates`) once, against the wind of the frame it tags, bit for bit; any late or early frame fails. The output shows the largest age checked ("readbacks up to N frames old": 6–10). PASS 5/5 without `PRISM_NO_VSYNC`, 2/2 with it, and also with `PRISM_GRASS_CAMERAS=2`, `PRISM_GRASS_SHADOWS=camera` and `off`.
- **Library-side regression test:** `crates/prism_material/tests/globals.rs::globals_changed_every_frame_arrive_on_their_frame` changes `Weather` every frame (headless, no vsync) to a value that encodes the `FrameCount` and requires each `CpuMirror` readback to carry the value of its own tagged frame (230 readbacks without pipelining, 202 with). Mutation checked: with the upload in `First` (one frame late) the test fails ("the kernel saw frame 1's Weather in frame 2's readback").
- **prism-aov.40 (visual check):** with `PRISM_EXIT_AFTER` (offscreen camera + presentation quad) the window of `rock`, `grass` and `water` shows the scene in the right orientation (sky on top) and with the normal run's colors: in `rock`, the sky and the ground measure exactly the same mean sRGB in both modes (sky `(139, 159, 172)`, ground `(136, 137, 84)`), with no gamma applied twice. `surface_basic` and `grass` running normally (without `PRISM_EXIT_AFTER`) are correct (spheres with the materials, shadows; grass with shadows from the trees and from the grass itself). `rock`, `grass` and `water` with `PRISM_CAPTURE=window PRISM_EXIT_AFTER=300`: PASS.
- **Finding (fps):** even with `PresentMode::AutoNoVsync`, macOS's composited window only releases a drawable at the display interval (8.33 ms at 120 Hz): frame time gets quantized to 1, 2 or 3 intervals as soon as the GPU goes past ≈ 8.3 ms, and the average fps stops being proportional to the cost (1× ≈ 2× and `camera` ≈ `cascades` in check mode). To compare costs, use GPU time (Metal HUD), not fps.
- **Finding (cost):** the grass shadow costs ≈ 4–7 ms of GPU per frame (drawing ≈ 1M blade instances in the 4 cascades; ≈ 1.35M with `ShadowSlots::Camera`), much more than per-cascade culling (0.9 ms). `camera` and `cascades` tie on GPU time (11.4 and 11.6 ms at 1× in the window). The CPU is not the limit: main world 1.2 ms, render world 2.8 ms of work + 5 ms waiting for the drawable (`prepare_windows`); Prism's systems < 0.2 ms.
- **Finding (check mode):** `PRISM_EXIT_AFTER`'s default offscreen mode costs ≈ 17 % at 1× without grass shadows (162 → 135 fps; the presentation camera draws its own cascades, prism-aov.47). Performance measurements should use `PRISM_CAPTURE=window`.
- **Wrap-up of this session:** `./scripts/check.sh` green; the 10 examples (release, `PRISM_EXIT_AFTER=300`) print PASS. The screen locked again before this last round (`ioreg` started returning 1): the PASSes hold, but no fps numbers were taken with it locked; all the measurements above are from before, with the screen unlocked.

### New open items (beads created)

1. **prism-aov.42** (milestone v0.3.2): measure v0.3.2 `grass` fps at 1× and 2× with the screen unlocked (grass shadow on, `camera` and `off`), and the cascades' draw cost.
2. **prism-aov.43** (v0.4.0): hierarchical culling (field cells before the blades) so the per-view cost does not grow with the number of views (2 cameras = 3.7 ms of compute).
3. **prism-aov.44** (v0.4.0): `RunInShadowViews` for `ComputeJob` (reflection).
4. **prism-aov.45** (v0.4.0): motion vectors from entity movement on the instanced path (`previous_world_from_local`).
5. **prism-aov.46** (v0.4.0): `MaterialProperties` copied field by field in the compat (breaks on a Bevy update that adds a field): a test that compares the fields, or an upstream request for `Clone`.
6. **prism-aov.47** (v0.4.0): the examples' offscreen presentation camera renders its own shadow cascades (cost only under `PRISM_EXIT_AFTER`): disable shadows on it (or use a 2D camera).
