# The `bevy_prism::surface@1` contract

> Source of truth for the surface material contract (bead prism-aov.3). Full design: `docs/phase-3-design.md` §2.
> WESL module: `crates/prism_material/src/wesl/surface.wesl`, registered as `embedded://bevy_prism/surface.wesl` (module `bevy_prism::surface`) by `PrismMaterialPlugin`, and mirrored to `target/prism/wesl/bevy_prism/surface.wesl` for wgsl-analyzer.
> The test `crates/prism_material/tests/contract.rs` checks that this doc and the module declare the same version and the same fields.

```wesl
const SURFACE_CONTRACT_VERSION: u32 = 1u;
```

## 1. What the user writes

A WESL module (an asset, e.g. `assets/materials/rock.wesl`) that imports **only** `bevy_prism::surface` (and, optionally, `prism_generated::<material>` and the `bevy_prism::*` library). Nothing from `bevy_pbr`.

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = rock::params.tint.rgb;
    s.roughness = 0.8;
    return s;
}
```

| Signature | Required | Notes |
|---|---|---|
| `fn surface(in: SurfaceInput) -> Surface` | yes | Called in forward, in deferred, in the prepass (alpha/normal) and in the shadows of masked materials. |
| `fn vertex(in: VertexInput) -> VertexOut` | no | A single function for all passes. Without it, the template uses `default_vertex`. |
| `struct Varyings { … }` + `fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut` + `fn surface(in: SurfaceInput, v: Varyings) -> Surface` | no | `f32`/`i32`/`u32` scalars/vectors (integers become `@interpolate(flat)`); at most 6 fields (locations 10–15). Prism v0.3 (prism-aov.11). |

## 2. Types

### 2.1 `SurfaceInput` (input of `surface()`)

| Field | Type | Semantics |
|---|---|---|
| `world_position` | `vec3<f32>` | fragment position in world space |
| `world_normal` | `vec3<f32>` | geometric normal, normalized, already corrected for double-sided/back face |
| `world_tangent` | `vec4<f32>` | world-space tangent; `(1,0,0,1)` without tangents |
| `uv` | `vec2<f32>` | `UV_0`; `(0,0)` without UVs |
| `uv_b` | `vec2<f32>` | `UV_1`; equal to `uv` without `UV_1` |
| `color` | `vec4<f32>` | vertex color; `(1,1,1,1)` without colors |
| `view_dir` | `vec3<f32>` | from the fragment to the camera (Bevy's `V`) |
| `screen_uv` | `vec2<f32>` | `[0,1]` over the viewport |
| `frag_coord` | `vec4<f32>` | `@builtin(position)` |
| `is_front_facing` | `bool` | |
| `instance_index` | `u32` | **user** instance index: `GpuInstances` → instance; regular mesh → 0 |
| `tag` | `u32` | `MeshTag` (or the `#[instance]` slot) |
| `time` | `f32` | Bevy's `globals.time` |

### 2.2 `Surface` (output of `surface()`)

Always created by `default_surface()`, which has the defaults of `StandardMaterial::default()`.

| Field | Type | Default | Feature |
|---|---|---|---|
| `base_color` | `vec3<f32>` | `(1,1,1)` | |
| `alpha` | `f32` | `1` | |
| `metallic` | `f32` | `0` | |
| `roughness` | `f32` | `0.5` (perceptual) | |
| `reflectance` | `f32` | `0.5` | |
| `normal` | `vec3<f32>` | `(0,0,1)` | |
| `normal_space` | `u32` | `NORMAL_SPACE_TANGENT` (0); `NORMAL_SPACE_WORLD` = 1 | |
| `emissive` | `vec3<f32>` | `(0,0,0)` | |
| `occlusion` | `f32` | `1` | |
| `clearcoat`, `clearcoat_roughness` | `f32` | `0`, `0.5` | `clearcoat` |
| `anisotropy`, `anisotropy_dir` | `f32`, `vec2<f32>` | `0`, `(1,0)` | `anisotropy` |
| `transmission`, `thickness`, `ior` | `f32` | `0`, `0`, `1.5` | `transmission` |
| `subsurface` | `f32` | `0` (= diffuse transmission) | `subsurface` |
| `custom` | `vec4<f32>` | `(0,0,0,0)` | free: read by `light()` (Phase 5) and by the inspector; ignored by the `Lit` model |

With `normal_space = NORMAL_SPACE_TANGENT`, `normal` is a normal map value already in `[-1,1]` (`texture * 2 - 1`); `(0,0,1)` = no perturbation. Without tangents on the mesh, the tangent-space normal is ignored.

### 2.3 `VertexInput` (input of `vertex()`)

| Field | Type | Semantics |
|---|---|---|
| `local_position` | `vec3<f32>` | local position (morph targets already applied) |
| `local_normal` | `vec3<f32>` | `(0,1,0)` if the mesh has no normals |
| `local_tangent` | `vec4<f32>` | `(1,0,0,1)` without tangents |
| `uv`, `uv_b`, `color` | | as in `SurfaceInput` |
| `world_from_local` | `mat4x4<f32>` | skinning already applied, if any |
| `normal_from_local` | `mat3x3<f32>` | inverse-transpose (non-uniform scale) |
| `instance_index`, `tag` | `u32` | as in `SurfaceInput` |
| `time` | `f32` | in the motion-vector prepass: the previous frame's time |

### 2.4 `VertexOut` (output of `vertex()`), in **world** space

`world_position: vec3<f32>`, `world_normal: vec3<f32>`, `world_tangent: vec4<f32>`, `uv: vec2<f32>`, `uv_b: vec2<f32>`, `color: vec4<f32>`. Always created by `default_vertex(in)`.

### 2.5 Functions

| Function | What it does |
|---|---|
| `default_surface() -> Surface` | the defaults above |
| `default_vertex(in: VertexInput) -> VertexOut` | transforms local → world with the input's matrices (what Bevy would do without a hook) |
| `local_to_world(in, p: vec3<f32>) -> vec3<f32>` | `world_from_local * vec4(p, 1)` |
| `local_to_world_normal(in, n: vec3<f32>) -> vec3<f32>` | `normalize(normal_from_local * n)` (a zero normal stays zero) |
| `local_to_world_tangent(in, t: vec4<f32>) -> vec4<f32>` | `xyz` through the 3×3 part of `world_from_local`, `w` preserved |

## 3. Stable shader defs

The user module can use these with `@if`:

| Def | When |
|---|---|
| `PRISM_FORWARD` | forward main pass (opaque, masked, transparent) |
| `PRISM_DEFERRED` | G-buffer fragment (deferred) |
| `PRISM_PREPASS` | prepass (depth/normal/motion) **and** shadows |
| `PRISM_OIT` | fragment with OIT (`MATERIAL_OIT_ENABLED`) |
| `PRISM_GPU_INSTANCES` | instanced path (`GpuInstances`, wave 3) |
| `<VARIANT>` | the material's `#[variant]` (wave 2) |
| `HAS_<FIELD>` | `Option<Handle<Image>>` present (wave 2) |

Telling a **shadow** apart from a **depth prepass** is not part of v1 (Bevy does not set a dedicated def for shadows).

## 4. `Surface` → `PbrInput` mapping (in `compat`, **not** in the contract)

Done by `bevy_prism::compat::pbr_input_from_surface` (`crates/prism_bevy_compat/src/wesl/compat.wesl`). It may change with every Bevy version; the differential golden tests against `StandardMaterial` are the safety net.

| `Surface` | `PbrInput` (Bevy 0.20.1) | Condition |
|---|---|---|
| `base_color`, `alpha` | `material.base_color = vec4(base_color, alpha)` | always; `alpha_discard` applies `Mask`/opaque |
| `metallic` | `material.metallic` | |
| `roughness` | `material.perceptual_roughness` | |
| `reflectance` | `material.reflectance = vec3(reflectance)` | Bevy uses `vec3` (specular tint); v1 exposes a scalar |
| `normal`, `normal_space` | `N` via `compat::surface_world_normal` | with `LOAD_PREPASS_NORMALS`, `N` comes from the prepass, written by the same function |
| `emissive` | `material.emissive = vec4(emissive, 0)` | `.a` = exposure weight |
| `occlusion` | `diffuse_occlusion = vec3(occlusion)`, `min` with SSAO + `specular_occlusion` | |
| `clearcoat`, `clearcoat_roughness` | `material.clearcoat`, `material.clearcoat_perceptual_roughness`, `clearcoat_N = N` | def `STANDARD_MATERIAL_CLEARCOAT` |
| `anisotropy`, `anisotropy_dir` | `material.anisotropy_strength/rotation` | def `STANDARD_MATERIAL_ANISOTROPY` + tangents |
| `transmission`, `thickness`, `ior` | `material.specular_transmission`, `thickness`, `ior` | defs `STANDARD_MATERIAL_SPECULAR_TRANSMISSION` (only with `VIEW_TRANSMISSION_TEXTURE`) |
| `subsurface` | `material.diffuse_transmission` | def `STANDARD_MATERIAL_DIFFUSE_TRANSMISSION`; forces `Forward` |
| `custom` | not mapped | |
| (Rust) `blend`, `double_sided`, `fog`, `Unlit` | `material.flags` + `alpha_cutoff` (hidden fields of the `params` uniform) | |

`Unlit`: compat adds `emissive` to the base color and the forward pass skips `apply_pbr_lighting` (like `pbr.wesl`).

## 5. Stability and versioning

- **Stable within `@1`:** the names, types and semantics of the fields above; the signatures of `surface()`/`vertex()`; `default_surface()`/`default_vertex()` and the functions in §2.5; the defs in §3; the module names `bevy_prism::surface` and `prism_generated::<name>`.
- **Compatible change (v1.x):** adding fields with a default to `Surface`/`SurfaceInput`/`VertexInput`, new functions and defs. **Rule for the user:** always create `Surface`/`VertexOut` via `default_surface()`/`default_vertex()`. A literal constructor (`Surface(...)`) is not supported and breaks across minors.
- **Incompatible (v2):** removing, renaming or changing the type of a field; changing space semantics (tangent/world, local/world); changing signatures. v2 becomes a new module, `bevy_prism::surface2`, and the material picks it with `#[material(contract = 2)]` (default `1`). Both coexist for at least one Prism minor version.
- **Not part of the contract:** `compat`, the templates, Bevy's bindings and the order of passes. They change with Bevy.

## 6. Differences from the proposal

- `VertexOut` in **world** space (the proposal and spike C used local space): needed for instances that position themselves (grass) and to avoid hiding skinning.
- `subsurface_color` left out of v1 (Bevy 0.20 has no equivalent; diffuse transmission uses the base color).
- `local_to_world_tangent` added to the contract functions (used by `default_vertex`).

## 7. The `bevy_prism::light@1` light contract (Phase 5)

> WESL module: `crates/prism_material/src/wesl/light.wesl`, registered as `embedded://bevy_prism/light.wesl` (module `bevy_prism::light`) by `PrismMaterialPlugin`. It imports nothing from Bevy. Design: `docs/phase-5-design.md` §2. The test `crates/prism_material/tests/contract.rs` checks the version and the fields of this section.

```wesl
const LIGHT_CONTRACT_VERSION: u32 = 1u;
```

With `#[material(model = Custom)]` (or `Toon`/`Foliage`/`Cloth`, §7.4) the generated fragment replaces Bevy's `apply_pbr_lighting` with a custom lighting loop (a copy of `apply_pbr_lighting` 0.20.1, in the template `prism_bevy_compat/src/wesl/templates/light.wesl.in`) that calls the module's `light()` once per light and `ambient()` once per fragment:

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{lambert, standard_ambient};

fn surface(in: SurfaceInput) -> Surface { return default_surface(); }

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    // Two diffuse bands, binarized shadow.
    var l2 = l;
    l2.shadow = step(0.5, l.shadow);
    return lambert(l2, s) * step(0.3, dot(l.N, l.L)) / max(dot(l.N, l.L), 1e-4);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s) * 0.5;
}
```

| Signature | Required | Notes |
|---|---|---|
| `fn light(l: LightInput, s: Surface) -> vec3<f32>` | yes (`Custom`) | radiance reflected by this light, before exposure. Wrong or missing signature: a `prism::light` error with `file:line` when the module loads (log, `SurfaceDiagnostics`, `ShaderError`, hot reload gate) |
| `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` | no | the indirect term (env map, irradiance volume, ambient); without it, `bevy_prism::light_std::standard_ambient` |

**Final color** (in the template, like `StandardMaterial`): `view.exposure × (Σ light + ambient) + emissive × mix(1, exposure, emissive.a)`, then fog, tonemapping and OIT (`main_pass_post_lighting_processing`).

### 7.1 `LightInput`

| Field | Type | Semantics |
|---|---|---|
| `kind` | `u32` | `LIGHT_KIND_DIRECTIONAL` (0), `LIGHT_KIND_POINT` (1), `LIGHT_KIND_SPOT` (2), `LIGHT_KIND_RECT` (3) |
| `index` | `u32` | opaque: index into Bevy's buffers (only for the `light_std` helpers) |
| `L` | `vec3<f32>` | normalized direction from the fragment to the light (rect: to the center of the rectangle) |
| `radiance` | `vec3<f32>` | color × intensity × attenuation (× cone² for spot), before exposure; following Bevy's convention, `light()` multiplies by the BRDF and by `N·L` (Lambert = `diffuse_color / π × radiance × N·L`) |
| `shadow` | `f32` | shadow map visibility [0,1] (× contact shadows, × `directional_shadow_factor`); **raw** (the user decides, e.g. `step(0.5, shadow)`) |
| `N` | `vec3<f32>` | world-space shading normal (with the normal map) |
| `V` | `vec3<f32>` | from the fragment to the camera |
| `world_position` | `vec3<f32>` | |

**Rect lights** (`RectLight`, only with the `bevy_prism` feature `area_lights`, finding C12): `L` and `radiance` are approximated by a small source at the center (`color × width × height × cos θ_light / d² × falloff`); `light_std::standard` uses the exact LTC via `index`. Measured error of the approximation (diffuse, `SpheresRow` scene with the 1.6×0.8 rect at ~2.2 m): max 24/255, mean 0.16/255, 1.3% of pixels > 2, 0.26% > 8 (the rect alone changes 9.5% of pixels > 8) — `docs/phase-5-design.md`, "Deviations (Wave 2)".

### 7.2 `AmbientInput`

| Field | Type | Semantics |
|---|---|---|
| `N`, `V`, `world_position` | `vec3<f32>` | as in `LightInput` |
| `diffuse_occlusion` | `vec3<f32>` | `Surface.occlusion` × SSAO (combined as in Bevy) |
| `specular_occlusion` | `f32` | |
| `screen_uv` | `vec2<f32>` | `[0,1]` over the viewport (`standard_ambient` reconstructs the cluster from it) |

### 7.3 `bevy_prism::light_std` helpers (compat side)

They import `bevy_pbr` (and change with Bevy); the user only calls them.

| Function | What it does |
|---|---|
| `standard(l, s) -> vec3<f32>` | `StandardMaterial` BRDF for the light (× `l.shadow`); rect via the exact LTC. `light = standard` + `ambient = standard_ambient` = `StandardMaterial` at 0/255 (`light_custom_equals_standard`) |
| `standard_diffuse(l, s)` | only the diffuse part of `standard` (Burley; rect: Lambert via LTC) |
| `standard_ambient(a, s)` | the indirect term of `apply_pbr_lighting`: irradiance volume > env map (specular yields to SSR) + ambient |
| `lambert(l, s)` | `diffuse_color / π × radiance × saturate(N·L) × shadow` |
| `half_lambert(l, s)` | Lambert with `(N·L × 0.5 + 0.5)²` |
| `specular_ggx(l, s)` | only the specular lobe of `standard` (GGX, height-correlated Smith, Fresnel with multiscatter) with the `LightInput` radiance |
| `fresnel_schlick(f0, VdotH) -> vec3<f32>` | Schlick with f90 = 1 |

### 7.4 Restrictions and built-in shading models

- `model = Custom | Toon | Foliage | Cloth` **forces `Forward`** (`render_method = Deferred` is a derive error) and does not accept `features(clearcoat | anisotropy | transmission | subsurface)` (derive error). Lightmaps: the loop ignores Bevy's per-light `enable_diffuse` (direct diffuse is added on top of the lightmap). Prepass, shadows and the instanced path (`GpuInstances`) work as in `Lit`.
- The dynamic `.mat.ron` accepts `model: Custom` (and the built-in ones).
- Built-in shading models (`bevy_prism::shading::<model>`, ready-made `light()` and `ambient()`, parameters in `Surface.custom`): see §7.5.
- **Stability:** like `surface@1` (§5): new fields with a default in a v1.x; `LightInput`/`AmbientInput` are only created by the template (the user reads them, or copies one and changes a field).

### 7.5 Built-in shading models (`bevy_prism::shading::*`)

`#[material(model = Toon | Foliage | Cloth)]`: the user module only writes `surface()`; `light()` and `ambient()` come from `bevy_prism::shading::<model>` (WESL in `crates/prism_material/src/wesl/shading/`, with no Bevy import; the pure terms live in `bevy_prism::shading::brdf`). Per-fragment parameters in `Surface.custom`; **component 0 = default** (to turn a term off, use a tiny value, e.g. `1e-6`).

| Model | `light()` | `ambient()` | `Surface.custom` (default) |
|---|---|---|---|
| `Toon` | diffuse (Lambert) with `N·L` in `bands` steps (edge smoothed by `smoothstep` over a fraction of the step), binarized shadow (`step(0.5, shadow)`), hard highlight (`N·H ≥ 1 − size`, F0 color), rim on the directional light (`1 − N·V ≥ 0.7`) | `standard_ambient` in 2 levels: the ambient color seen from above, full or halved depending on whether the fragment's luminance exceeds half of it | `x` bands (3), `y` highlight size (0.04), `z` rim strength (0.5), `w` edge softness (0.08) |
| `Foliage` | wrap `(N·L + w)/(1 + w)` + back translucency (`saturate(−N·L) × base × y / thickness`) + GGX × `z`, all × shadow | `standard_ambient` | `x` wrap (0.5), `y` translucency (0.6), `z` specular (0.3); `Surface.thickness` (0 → 1) |
| `Cloth` | Lambert + Charlie sheen (Estevez & Kulla) with Neubelt visibility | `standard_ambient` + irradiance × sheen color × 0.15 × (1 − roughness/2) | `rgb` sheen color (√base), `w` sheen roughness (0.5) |

The BRDFs are checked against the CPU in a kernel (`tests/shading_brdf.rs`, ≤ 1e-4) and each model has a golden (`tests/shading_models.rs`); the `shading_models` example shows the five models with the same `surface()`.
