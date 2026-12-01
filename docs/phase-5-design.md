# Phase 5 — Design and plan (Expansion: lighting, post-processing, 2D and VFX)

> Implementation contract for Phase 5. The implementation must follow these APIs. Changes are allowed as long as they are recorded here, in a **"Deviations (Wave N)"** section per wave (as in Phases 2–4).
> Base: v0.4.0 + a3b8e8d (Phase 4) and Bevy **0.20.1**. Vision: `docs/proposal.md` §5.4 (`bevy_prism::scene`), §9.3 (shading models), §9.9 (other material types), §9.10 (mesh shaders), §16 (`prism_vfx`), §19 (roadmap) and §20 (risks). Surface contract: `docs/phase-3-design.md` §2–§3 and `docs/surface-contract.md`. Bevy findings already recorded (B1–B15 and the "Deviations") in `docs/phase-4-design.md`; spike D's light loop in `docs/spikes/spike-d-light.md`.
> Convention: paths `bevy_pbr/…`, `bevy_core_pipeline/…`, `bevy_sprite_render/…` etc. are relative to `~/.cargo/registry/src/index.crates.io-*/<crate>-0.20.1/src/`. Anything not confirmed in the code or at runtime is marked **unverified**.

## 0. Summary and what changes relative to the proposal

### 0.1 Findings in the Bevy 0.20.1 code

| # | Finding | Evidence | Consequence |
|---|---|---|---|
| C1 | **`apply_pbr_lighting` is monolithic, with no per-light hook.** In a single function it builds the `LightingInput`, runs the direct loops (point, spot, directional, rect), adds the indirect term (lightmap, irradiance volume, env map with the SSR detour, ambient), emissive, transmission and exposure. Each loop calls `lighting::{point_light, spot_light, directional_light, rect_light}` directly. | `bevy_pbr/render/pbr_functions.wesl:325-863` (loops `:462`, `:516`, `:583`, `:644`; indirect `:694-760`; emissive `:821`; total `:848`); `render/pbr_lighting.wesl:633`, `:795`, `:842`, `:1042` | The user's `light()` and `ambient()` require the loop to be **reimplemented in the template** (as in spike D), not a def or a swapped import. There is no way to "turn off only the direct part" of `apply_pbr_lighting`. |
| C2 | Since spike D (Phase 0) the loop has gained **rect lights** (`AREA_LIGHT_LUTS`, LTC, `RectLight` in `bevy_light/rect_light.rs:21`) and `point_light` gained a 4th argument, `enable_texture`. `LightingInput` changes shape with `STANDARD_MATERIAL_CLEARCOAT`/`_ANISOTROPY`. | `pbr_functions.wesl:643-681`; `pbr_lighting.wesl:633-638`, `:48-110` | Spike D needs to be redone against 0.20.1 with spot, rect and env map before the lighting wave (spike P5b, prism-0cz.34). Clearcoat/anisotropy/transmission stay out of the `Custom` model in v0.5 (§2.3). |
| C3 | **`FullscreenMaterial` has a fixed layout:** group 0 = screen texture + sampler + the component itself as a dynamic uniform. The specializer only changes the target format; there are no shader defs, `view`, globals or prepass textures. The component is `Copy + ShaderType` (no `Handle<Image>`). `schedule()`/`schedule_configs()` exist (default: `Core3dSystems::PostProcess`, before `tonemapping`). | `bevy_core_pipeline/fullscreen_material.rs:80-101`, `:118-135`, `:143-153`, `:310` | `PostProcessMaterial` **cannot** be built on top of `FullscreenMaterial` (the outline needs depth and normals). Prism has its own executor, following the same pattern as Bevy's effects (§3.3). The idea of `schedule_configs` and `post_process_write()` are reused. |
| C4 | Bevy's own effects read the prepass in post-processing: motion blur runs in `Core3dSystems::PostProcess` with `ViewQuery<(&ViewTarget, &ViewPrepassTextures, &ViewDepthStencilTexture, ..)>` and binds the texture in a bind group created in the system itself; to read the main depth, it adds `TEXTURE_BINDING` to `Camera3d::depth_texture_usages`. | `bevy_post_process/motion_blur/mod.rs:179-260`, `:271-277`; `bevy_core_pipeline/prepass/mod.rs:126-151` | Path for Prism's executor (§3.3), validated in spike P5 (a). |
| C5 | **Post-processing order:** `Core3d`/`Core2d` have the sets `Prepass → MainPass → EarlyPostProcess → PostProcess` (`chain_weak`); `tonemapping` is in `PostProcess` and `upscaling` comes after it. Bloom, DoF, motion blur and the effect stack (`ChromaticAberration`, `LensDistortion`, `Vignette`) are in `PostProcess` before `tonemapping`. | `bevy_core_pipeline/schedule.rs:50-69`, `:89-108`; `core_3d/mod.rs:165-166`; `core_2d/mod.rs:87-88`; `bevy_post_process/effect_stack/mod.rs:170-172`, `effect_stack/vignette.rs:31` | Prism stages: `Early` (in `EarlyPostProcess`), `BeforeTonemap` (after Bevy's effect stack, before `tonemapping`) and `AfterTonemap` (after `tonemapping`, before `upscaling`). Bevy's `Vignette` becomes a differential reference for a user vignette (§6). |
| C6 | **Scene color for materials** = `view_transmission_texture` (binding 24 of group 0), which only exists with `ScreenSpaceTransmission` on the camera (the key's `VIEW_TRANSMISSION_TEXTURE`) and is only read by materials with `reads_view_transmission_texture()`, drawn in the `Transmissive3d` phase (after opaques). Prepass depth/normal/motion are bindings 20–22 (with a multisampled variant); `prepass_utils::{prepass_depth, prepass_normal, prepass_motion_vector}` read one texel. | `bevy_pbr/render/mesh_view_bindings.wesl:66-85`; `render/mesh.rs:501-503`; `material.rs:1744-1750`; `transmission/mod.rs:30-56`; `prepass/utils.wesl:3-28` | `bevy_prism::scene::color()` in a material requires `#[material(reads_scene_color)]` (it goes to `Transmissive3d`) and the camera with `ScreenSpaceTransmission`; without that, `has_scene_color() = false` and it falls back (§3.1). |
| C7 | **2D:** `Material2d` is a direct trait (vertex/fragment, `alpha_mode: AlphaMode2d`, `depth_bias`, `specialize`), material in `@group(2)` with the `MATERIAL_BIND_GROUP` def. The 2D view bindings are only `view`, `globals` and the tonemapping LUT: **no lights and no prepass**. `Mesh2d` has a `tag` (`mesh2d::functions::get_tag`). `ExtendedMaterial2d<B, E>` just adds up the base and extension bindings. | `bevy_sprite_render/mesh2d/material.rs:148-187`, `:217`, `:326`, `:519`; `mesh2d/view_bindings.wesl:4-9`; `mesh2d/functions.wesl:46`; `mesh2d/extended_material.rs:21`, `:77-138` | The 2D derive generates `impl Material2d` directly (§4.1), just as the 3D one generates `impl Material`. The `surface2d` contract has no lighting. `#[instance]` works through `MeshTag` as in 3D. |
| C8 | **Sprites with a material:** the 0.20 path is `SpriteMaterial<M>` (component) + `SpriteMaterialPlugin<M>` with `M: Asset + MaterialExtension2d`; Bevy wraps it in `ExtendedMaterial2d<SpriteMeshMaterial, SpriteMaterialExtension<M>>` (`SpriteExt<M>`), with a per-sprite cache. `SpriteMeshMaterial`'s bindings are 0–2 (non-bindless) and 10 (bindless): the user's start higher (Bevy's example uses 20). The public functions are `bevy_sprite_render::sprite_mesh::functions::{sample_sprite_texture, get_final_color, sample_final_color}`. | `bevy_sprite_render/sprite_mesh/sprite_extended_material.rs:40-75`, `:160-221`, `:295-330`; `sprite_mesh/bindings.wesl`; `sprite_mesh/functions.wesl`; `sprite_mesh/mod.rs:37-80` | `SpriteSurface` = a derive that generates `impl MaterialExtension2d` with bindings starting at **100** and a template that calls the user's `sprite()` (§4.3). Validated in spike P5 (b). |
| C9 | **Cargo features:** the workspace uses `bevy = { default-features = false, features = ["3d"] }`. 2D needs `bevy_sprite` + `bevy_sprite_render` (part of `2d_api`/`2d_bevy_render`); both are already in `Cargo.lock` (they come in through Feathers' `ui`). | `bevy/Cargo.toml:2706-2753`; workspace `Cargo.toml` | Opt-in `2d` feature in `bevy_prism` (§1). Enabling it recompiles `bevy_internal` and whatever depends on it (spike P5: cold Bevy build with 3d + 2d in 2 min 00 s, 1.7 GB, offline). |
| C10 | **Pipeline creation errors are not captured:** `PipelineCache` only opens an error scope around `create_shader_module`; `create_render_pipeline`/`create_compute_pipeline` go to the uncaptured-error handler (the `RenderErrorHandler`). The text `<Enable the debug feature to see the name>` from Phase 4's R7 is Bevy's `DebugName` (feature `bevy/debug`), not wgpu's. | `bevy_render/render_resource/pipeline_cache.rs:152-166`, `:640-656`, `:700-716`; `bevy_utils/debug_info.rs:11` | Material quarantine (prism-0cz.23) attributes by the pipeline's **descriptor label** (`prism_material_<name>_<pass>`), which wgpu puts in the `create_render_pipeline` message (**unverified**: the test triggers a real error, §5.7). |
| C11 | **Mesh shaders, UI, decals and sky exist, but nothing connects them to materials:** `PipelineDescriptor::MeshPipelineDescriptor` + `draw_mesh_tasks(_indirect)` with no `Material` integration; `UiMaterial`; `ForwardDecal` (= `ExtendedMaterial<B, ForwardDecalMaterialExt>`) and `ClusteredDecal`; skybox and atmosphere with their own pipelines. None of the Phase 5 acceptance demos need them. | `bevy_material/descriptor.rs:136-150`; `bevy_render/render_phase/draw_state.rs:288`, `:314`; `bevy_ui_render/ui_material.rs:103`; `bevy_pbr/decal/forward.rs:60-75`; `bevy_light/cluster/mod.rs:235`; `bevy_core_pipeline/skybox/`, `bevy_pbr/atmosphere/` | They go to milestone v0.5.2 (§0.3, §7.1). |

### 0.2 Spikes (run on 2026-11-28, M4 Pro, Metal)

The spike code **is not in the repository** (it lives in the session scratchpad); §9 has the essentials to redo them. Build: standalone crate with Prism's `Cargo.lock`, `--offline`, its own `CARGO_TARGET_DIR` (cold: **2 min 00 s, 1.7 GB**), Bevy 0.20.1 with `features = ["3d", "bevy_sprite", "bevy_sprite_render"]`, headless (no winit and no pipelined rendering), `Image` target 128×128 `Rgba8UnormSrgb`, `Tonemapping::None`, `Msaa::Off`, capture via `Screenshot::image`.

| Spike | Question | Result |
|---|---|---|
| **P5 (a)** `post` | Can a custom post-processing pass (not `FullscreenMaterial`) in `Core3dSystems::PostProcess` `.before(tonemapping)` read the prepass depth and normals (`ViewPrepassTextures::depth_only_view()` + `normal.texture.default_view`) and write via `post_process_write()`? | **PASS.** Gray unlit cube on a white background, `DepthPrepass` + `NormalPrepass`; outline by depth discontinuity (> 0.002) and normal discontinuity (dot < 0.8) over 4 neighbors. Control without the effect: black 0, gray 4531, white 11,853; with the effect: **black 724**, gray 4048, white 11,612. Pipeline via `PipelineCache::queue_render_pipeline` with `FullscreenShader::to_vertex_state()`, layout filterable `texture_2d` + sampler + `texture_depth_2d` + non-filterable `texture_2d`; bind group created in the system every frame (like motion blur). |
| **P5 (b)** `sprite` | With `bevy_sprite` + `bevy_sprite_render` (offline, Prism lockfile), does a `SpriteMaterial<M>` (`M: MaterialExtension2d`, `#[uniform(100)]`) with WESL that imports `bevy_sprite_render::sprite_mesh::functions::{sample_sprite_texture, get_final_color}` draw and discard? | **PASS.** White 128×128 sprite tinted by `(1, 0.5, 0.25)` covering the 2D camera; threshold 0: 16,384 tinted pixels, 0 others; threshold 0.5: **8192 black and 8192 tinted**, first tinted pixel of the middle row at x = 64, 0 pixels outside the two classes. The classic sprite path does not draw underneath (the discarded half keeps the background color). The `MATERIAL_BIND_GROUP` def and the `bevy_sprite_render::mesh2d::vertex_output` module resolve in WESL. |
| **P5b** `light` (prism-0cz.34, wave 1) | Does spike D's loop, ported to the current `fragment.wesl.in` (`custom_lighting(pbr_input, s)` in place of `apply_pbr_lighting`), with `light = light_std::standard` and `ambient = light_std::standard_ambient`, equal `StandardMaterial` within ≤ 1/255 with directional + point + spot with shadows, `RectLight` and `GeneratedEnvironmentMapLight`? | **PASS, exact (0/255) — fallback plan unnecessary.** `prism_test`'s `SpheresRow` scene (256×256; directional + point with the preview's shadow) plus, per case, a `SpotLight` with shadow, a 1.6×0.8 `RectLight` and a `GeneratedEnvironmentMapLight` (procedural 64×64×6 `Rgba8UnormSrgb` cubemap, intensity 1500) on the camera. `Custom` vs `StandardMaterial`: **max 0/255, 0 px > 0** in all five cases (base, spot, rect, env, everything together). Controls: ignoring the shadow differs in 0.85–1.55 % of pixels > 8 (max 18–44/255; with rect/env the shadowed area is lighter, which is why the shadow-control criterion is ≥ 0.5 %); `light()` returning 0 only for `LIGHT_KIND_RECT` differs in 10.6–11.9 % (max 192–223); `ambient()` = 0 differs in 11.8–15.9 % (max 198–206). See finding C12 below and "Deviations (Wave 1)". |

**C12 (P5b).** `RectLight` only works with Bevy's **`area_light_luts`** cargo feature (`bevy_light/rect_light.rs:17`; without it the `AREA_LIGHT_LUTS` def is missing and Bevy logs "RectLight will not work properly…"), which Prism's workspace does not enable (`features = ["3d"]`). P5b ran with `cargo test -p prism_material --features bevy/area_light_luts`; without the feature, the `rect` case also gives 0/255 (neither of the two draws the light). Wave 2 decides how to expose this (an `area_lights` feature in `bevy_prism` that enables Bevy's, and the `light_custom_equals_standard` test with the rect case under it).

### 0.3 v0.5.0 scope

The epic had 34 open beads. Prism's quality bar (differential golden, guide, demo with `PRISM_EXIT_AFTER`) makes that too large for one milestone. The criterion was **value for the three acceptance demos** (toon scene with outline, 2D game with sprites, particles; proposal §19) and **risk**: everything the demos require goes in, as does anything that fixes something already published and is cheap. The rest goes into two patch milestones inside the epic, like Phase 3's v0.3.1/v0.3.2.

| Milestone | Beads | Why |
|---|---|---|
| **v0.5.0** (prism-0cz.13) | 0cz.1 lighting, 0cz.2 Toon/Foliage/Cloth, 0cz.3 `scene` (absorbs 0cz.17), 0cz.4 post-processing, 0cz.5 `SurfaceMaterial2d`, 0cz.6 `SpriteSurface`, 0cz.10 `prism_vfx` v1, 0cz.12 demos; fixes 0cz.31 (warning at startup), 0cz.28 (`*` after reload), 0cz.29 (Buffers reading with another tab open), 0cz.23 (material quarantine), 0cz.26 (instanced-path labels); new 0cz.34 (spike P5b) and 0cz.35 (2D and post-processing preview in `prism_test`) | The demos need lighting + post-processing + `scene` (toon), 2D + sprite (2D game) and `prism_vfx` (particles). 0cz.31 affects the new templates (registration before load). 0cz.26 goes in because `prism_vfx` draws through `InstancedMaterial` and the quarantine (0cz.23) and the pipeline counter need its labels. 0cz.28/0cz.29 are visible bugs in the published inspector. |
| **v0.5.1** (prism-0cz.32, new) | 0cz.19, 0cz.20, 0cz.21, 0cz.22, 0cz.24, 0cz.25, 0cz.27, 0cz.30, 0cz.15, 0cz.16, prism-aov.43, prism-sjr.27, prism-sjr.28 | They refine what exists (inspector, debug, `grass` performance, 4D noise, anisotropy with the Bevy feature). No demo depends on them. |
| **v0.5.2** (prism-0cz.33, new) | 0cz.7 UI, 0cz.8 decal, 0cz.9 sky, 0cz.11 mesh shaders, 0cz.14 `GpuMesh` directly in the allocator | Priority P4 (or experiment); C11: nothing in Bevy connects them to materials, each is a new backend. 0cz.14 goes together with the mesh shader experiment (both write geometry from compute). |
| **pre-v1** (prism-blr.6) | 0cz.18 (pipeline hold on async platforms), reparented to the Phase 7 epic | It no longer blocked 0cz.13 (Phase 4 decision P5); now its parent is also the Linux/Windows validation one. |

Pushback on the initial suggestion: the suggestion moved 0cz.26 out of v0.5.0 as an "inspector nicety". It stays, for the reason above. The rest of the suggestion was kept.

### 0.4 Deviations from the proposal

1. **`PostProcessMaterial` is not "on top of `FullscreenMaterial`"** (C3): it is its own executor in the compat crate. The API (`#[post(stage, ..)]`, `weight`) remains the one from proposal §9.9.
2. **`SurfaceMaterial2d` is not "on top of `ExtendedMaterial2d<ColorMaterial>`"** (C7): it is a direct `impl Material2d`. Extending `ColorMaterial` would only bring its bindings 0–2, which `surface2d()` does not use.
3. **`SpriteSurface` is on top of `SpriteMaterial<M>`** (C8), the actual 0.20.1 name; the proposal talked about `SpriteMeshMaterial`, which is the **base** of the extension.
4. **Built-in shading models do not go into `prism_std`** (the compute algorithms crate): they live in `prism_material`'s WESL (`bevy_prism::shading::*`, §2.4) and are selected with `#[material(model = Toon)]`.
5. **`bevy_prism::scene` in kernels** consists of pure functions (projection, linear depth, world position) that take the kernel's `#[view]`/`#[view(depth)]` bindings as arguments; WGSL accepts textures as parameters. Kernel binding names belong to the user (`prism_generated::<kernel>::depth`), so the module cannot read them on its own.
6. **UI, decal, sky and mesh shaders** move out of the main Phase 5 (v0.5.2, §0.3).

## 1. General rules (the same as Phases 1–4, plus these)

- **Phase 5 crates:** `prism_material` (`Custom` model, built-in shading models, `SurfaceMaterial2d`, `SpriteSurface`, `PostProcessMaterial` on the derive and WESL side), `prism_macros` (new attributes), `prism_bevy_compat` (new `post` and `material2d` modules; templates `light.wesl.in`, `fragment2d.wesl.in`, `sprite.wesl.in`, `post.wesl.in`; `light_std.wesl`, full `scene.wesl`), `prism_vfx` (a real new crate), `prism_test` (2D and post-processing preview), `prism_asset` (0cz.31, 0cz.28), `prism_inspector_core`/`prism_inspector` (0cz.26, 0cz.28, 0cz.29), `prism_gpu` (0cz.23), `bevy_prism` (umbrella, features, examples).
- **Boundary (`tests/boundary.rs`, new prefixes only in compat):** `bevy::core_pipeline::{FullscreenShader, prepass::ViewPrepassTextures, tonemapping::tonemapping, Core3dSystems, Core2dSystems, schedule}`, `bevy::render::view::{ViewTarget, ViewUniforms, ViewUniformOffset, ViewDepthStencilTexture}`, `bevy::render::renderer::{RenderContext, ViewQuery}`, `bevy::sprite_render::{Material2d, Material2dKey, Material2dPipeline, MaterialExtension2d, AlphaMode2d, Material2dPlugin, SpriteMaterialPlugin}`. The public component API (`Sprite`, `SpriteMaterial`, `Mesh2d`, `MeshMaterial2d`, `Camera2d`, `ScreenSpaceTransmission`, `DepthPrepass`/`NormalPrepass`/`MotionVectorPrepass`) may be used outside compat. All WESL that imports `bevy_pbr::*`, `bevy_core_pipeline::*` or `bevy_sprite_render::*` lives in `prism_bevy_compat/src/wesl/` (Phase 3's `.wesl` check gains `bevy_sprite_render`).
- **`prism_vfx` is dogfooding:** it only depends on Prism's public crates (`prism_compute`, `prism_gpu`, `prism_std`, `prism_instances`, `prism_material`), **never** on compat; its own boundary test checks the `Cargo.toml` and the `use`s.
- **`bevy_prism` (cargo) features:** `2d` (new: `bevy/bevy_sprite` + `bevy/bevy_sprite_render` + the `2d` features of `prism_material`/`prism_bevy_compat`; without it, nothing 2D is compiled and the 3D build does not change); `vfx` (new: `prism_vfx`; enabled by default, because it only uses compute + instances). Post-processing and lighting have no feature (they come with `prism_material`).
- **Recovery:** as before, no GPU handle across frames. Post-processing bind groups are recreated every frame (spike P5) or cached by `TextureViewId` (Bevy's `PostProcessBindGroupCache`), never outside the render world.
- **Disk:** `CARGO_INCREMENTAL=0`, never `cargo clean`, stop with less than 3 GB free, no spike commits. The workspace `target/` exceeds 58 GB: enabling the `2d` feature adds a second `bevy_internal` tree; if space runs out, delete `target/debug` (with the hook's warning), never the `target/spikes*` of a wave in progress. GPU tests print `SKIP` without an adapter.
- **Language:** rustdoc, WESL and UI in Portuguese; identifiers in English. *(Superseded: English is now the official language for everything; see `AGENTS.md`.)*
- **Author's files:** `crates/bevy_prism/examples/n_body*.rs`, `crates/bevy_prism/assets/shaders/n_body*.wesl`, `website/` and `.obsidian/` are not Prism's: never format, stage or commit them; `check.sh` runs as in waves 3–5 of Phase 4 (versioned code only) while they don't compile.
- `./scripts/check.sh` (or the same steps over the versioned code) green at the end of each wave, with no feature, with `debug`, with `inspector` and with `2d`.

## 2. Custom lighting (`light@1`) and built-in shading models

### 2.1 Contract `bevy_prism::light@1`

Registered as `embedded://bevy_prism/light.wesl` by `prism_material`. It does **not** import anything from Bevy (like `surface@1`). It consolidates spike D (`docs/spikes/spike-d-light.md` Q3) with the ambient term.

```wesl
// bevy_prism::light — contract light@1
const LIGHT_CONTRACT_VERSION: u32 = 1u;
const LIGHT_KIND_DIRECTIONAL: u32 = 0u;
const LIGHT_KIND_POINT: u32 = 1u;
const LIGHT_KIND_SPOT: u32 = 2u;
const LIGHT_KIND_RECT: u32 = 3u;

struct LightInput {
    kind: u32,
    index: u32,                 // opaque: index into Bevy's buffers (only for the light_std helpers)
    L: vec3<f32>,               // direction to the light (rect: to the rectangle's center)
    radiance: vec3<f32>,        // color × intensity × attenuation (× cone for spot), before exposure
    shadow: f32,                // shadow map visibility [0,1] (× contact shadows, × directional_shadow_factor)
    N: vec3<f32>, V: vec3<f32>, world_position: vec3<f32>,
}

struct AmbientInput {
    N: vec3<f32>, V: vec3<f32>, world_position: vec3<f32>,
    diffuse_occlusion: vec3<f32>, specular_occlusion: f32,   // Surface occlusion × SSAO (already combined as in Bevy)
    screen_uv: vec2<f32>,
}

// User functions (in the same module as surface()), with #[material(model = Custom)]:
fn light(l: LightInput, s: Surface) -> vec3<f32>;      // required: radiance reflected for this light
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>;  // optional: without it, light_std::standard_ambient
```

- **The shadow goes to the user raw** (spike D, Q4: toon binarizes `l.shadow`).
- **Exposure, emissive, fog, tonemapping and OIT** stay with the template: `color = view.exposure × (Σ light + ambient) + emissive × mix(1, exposure, emissive.a)`, then `main_pass_post_lighting_processing` (`pbr_functions.wesl:821-863`, `:978-1010`). Units are the same as `StandardMaterial`'s.
- **Rect lights:** `kind = LIGHT_KIND_RECT`, `L`/`radiance` approximated by the rectangle's center (Bevy integrates via LTC, `pbr_lighting.wesl:1042`); `light_std::standard` uses the exact LTC through `index`. The approximation is **unverified** and is documented.
- **Compatibility:** same policy as `surface@1` (`docs/phase-3-design.md` §2.4): new fields with defaults in a v1.x; `LightInput` is only created by the template. `docs/surface-contract.md` gains a `light@1` section.

### 2.2 `bevy_prism::light_std` helpers (compat side)

`prism_bevy_compat/src/wesl/light_std.wesl` (imports `bevy_pbr`; the user only calls it):

```wesl
fn standard(l: LightInput, s: Surface) -> vec3<f32>;            // StandardMaterial's BRDF for one light (with l.shadow); rect via LTC
fn standard_ambient(a: AmbientInput, s: Surface) -> vec3<f32>;  // the indirect part of apply_pbr_lighting: irradiance volume, env map (+ SSR), ambient
fn lambert(l: LightInput, s: Surface) -> vec3<f32>;             // pure diffuse
fn half_lambert(l: LightInput, s: Surface) -> vec3<f32>;
fn specular_ggx(l: LightInput, s: Surface) -> vec3<f32>;        // only the standard specular lobe
fn fresnel_schlick(f0: vec3<f32>, VdotH: f32) -> vec3<f32>;
```

`standard_ambient` is a copy of the `pbr_functions.wesl:683-760` block (lightmap excluded, §2.3), with the same "lightmap > irradiance volume > env map" priority. The P5b criterion (prism-0cz.34) is `light = standard` + `ambient = standard_ambient` = `StandardMaterial` within ≤ 1/255.

### 2.3 Codegen for the `Custom` model

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/toon_rock.wesl", model = Custom)]
struct ToonRock { #[param] tint: LinearRgba, #[param(range = 1.0..=5.0)] bands: f32 }
```

- **Where the loop lives:** in the per-material generated template (WESL has no function pointers; spike D Q1). `prism_bevy_compat/src/wesl/templates/light.wesl.in` generates `prism_gen/<name>_light.wesl` with `fn custom_lighting(p: PbrInput, s: Surface) -> vec4<f32>`: the point/spot (clusters), directional and rect loops, with shadows and contact shadows (`CONTACT_SHADOWS && DEPTH_PREPASS`, a copy of `pbr_functions.wesl:288-323`), calling `{{LIGHT_FN}}(l, s)` per light and `{{AMBIENT_FN}}(a, s)` once. `{{LIGHT_FN}}` = `package::<module>::light` for `Custom`, `bevy_prism::shading::toon::light` for `Toon`, etc.
- **Fragment:** `fragment.wesl.in` replaces `apply_pbr_lighting(pbr_input)` with `custom_lighting(pbr_input, s)` in a `{{#CUSTOM_LIGHT}}` section. The rest (alpha discard, decals, OIT, debug) stays the same.
- **Reflection** (like `vertex()`, `SurfaceHooks`): `light` required with the exact signature; `ambient` optional; errors with file:line and "did you mean".
- **v0.5 restrictions (derive compile error):** `model = Custom` (and the built-in ones) **forces `render_method = Forward`** (deferred's lighting pass belongs to Bevy); `features(clearcoat | anisotropy | transmission | subsurface)` is an error ("model = Custom does not support …"); meshes with `Lightmap` use the same loop without the per-light `enable_diffuse` (documented). Prepass, shadows and the instanced path (`GpuInstances`) do not change: the instanced template uses the same `fragment.wesl.in`.
- **Cost:** the loop is the same as Bevy's; the `Custom` variant is one pipeline per material, as today.
- **Quantization after the sum** (`fn resolve(acc, s)`, an idea from spike D): out of v1 (question P3, §8.1).

### 2.4 Built-in shading models (`bevy_prism::shading`)

`model = Toon | Foliage | Cloth` = `Custom` with `light()`/`ambient()` from the `bevy_prism::shading::<model>` module (WESL in `prism_material/src/wesl/shading/`, no Bevy import). Per-fragment parameters in `Surface.custom` (the contract field already reserved for this, `docs/phase-3-design.md` §2.1):

| Model | `light()` | `ambient()` | `Surface.custom` |
|---|---|---|---|
| `Toon` | diffuse in `bands` steps with an edge smoothed by `fwidth`, binarized shadow (`step(0.5, l.shadow)`), hard highlight, rim on the directional | `standard_ambient` with the color quantized to 2 levels | `x` = bands (default 3), `y` = highlight size, `z` = rim strength, `w` = edge softness |
| `Foliage` | wrap lighting (`(N·L + w)/(1 + w)`) + back translucency (`saturate(-N·L)` × `base_color` × `thickness`) with the shadow | `standard_ambient` | `x` = wrap, `y` = translucency, `z` = specular strength |
| `Cloth` | Charlie sheen (Estevez & Kulla) + Lambert, Neubelt visibility; Bevy 0.20.1 has no sheen (search for `sheen` in `bevy_pbr`: nothing) | `standard_ambient` + an approximate sheen term | `rgb` = sheen color, `w` = sheen roughness |

With `Surface.custom` unwritten (zero), each model uses the defaults from the table. **Criterion (prism-0cz.2):** a golden for each one on `SpheresRow` (directional + point with shadow), BRDFs evaluated by a test kernel against the same computation on the CPU in 64 directions (≤ 1e-4), `shading_models` example.

## 3. Scene and post-processing

### 3.1 Full `bevy_prism::scene` (prism-0cz.3, absorbs 0cz.17)

`prism_bevy_compat/src/wesl/scene.wesl` grows from the water's minimal module (`has_scene_depth`, `scene_depth_linear`, `fragment_depth_linear`). Three "backends" selected by the pipeline def; the same API for the user:

| Function | Material (main pass) | Post-processing (`PRISM_POST`) | Fallback |
|---|---|---|---|
| `has_depth()`, `depth_raw(frag)`, `depth_linear(frag)` | `prepass_utils::prepass_depth` (requires `DepthPrepass`, `prepass = false` on the material, no MSAA) | post-processing depth binding | `SCENE_DEPTH_NONE` (1e9) |
| `fragment_depth_linear(frag)` | `frag.z` → view z | — | 0 |
| `has_normal()`, `normal(frag)` (world) | `prepass_utils::prepass_normal` (`NormalPrepass`) | post-processing normal binding | `(0, 0, 0)` |
| `has_motion()`, `motion(frag)` (uv/frame) | `prepass_utils::prepass_motion_vector` | post-processing motion binding | `(0, 0)` |
| `has_color()`, `color(uv)` | `view_transmission_texture` (C6; `#[material(reads_scene_color)]` + `ScreenSpaceTransmission`) | the post-processing source texture | `(0, 0, 0)` |
| `world_position(frag)` | `view.world_from_clip` × (ndc, depth) | post-processing `view` | position on the far plane |
| `screen_uv(frag)` | `(frag.xy − viewport.xy) / viewport.zw` | same | — |

- `#[material(reads_scene_color)]` enables `reads_view_transmission_texture()` (the material goes to `Transmissive3d`, `material.rs:1744-1750`) and, like the water, must disable the material's prepass (otherwise the depth read is its own). The derive warns when `reads_scene_color` and `prepass = true` are combined.
- **Kernels (pure functions, §0.4 item 5):** `scene::math::{ndc_from_uv, uv_from_ndc, linear_depth(ndc_z, near), world_position(world_from_clip, uv, ndc_z), project(clip_from_world, p) -> vec3}`. `particles::collide` and `prism_vfx` (§5.3) start using them with the `view` and `depth` from `#[view]`.
- The guide `docs/guide/materials.md` §10 is rewritten for the full module.

### 3.2 `PostProcessMaterial`: API

```rust
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/outline.wesl", stage = BeforeTonemap, reads(depth, normal))]
struct Outline {
    #[param] color: LinearRgba,
    #[param(range = 0.5..=4.0)] thickness: f32,
    #[param] depth_threshold: f32,
    #[texture] paper: Option<Handle<Image>>,      // None → @if(HAS_PAPER) = false
    #[variant] use_normals: bool,
}
app.add_post_process_material::<Outline>();
commands.spawn((Camera3d::default(), DepthPrepass, NormalPrepass, Msaa::Off,
                Outline { .. }, PostWeight(1.0), PostOrder(10)));
```

```wesl
// assets/post/outline.wesl
import bevy_prism::post::PostInput;
import bevy_prism::scene;
import prism_generated::outline;

fn post(in: PostInput) -> vec4<f32> {               // in.uv, in.frag_coord, in.color (= scene::color(in.uv)), in.time
    let d = scene::depth_linear(in.frag_coord);
    // ... 4 neighbors, scene::normal(..) if USE_NORMALS
    return select(in.color, outline::params.color, edge);
}
```

- **Per camera, as a component** (like `Bloom` and `FullscreenMaterial`), not an asset: parameters change per camera. `Handle<Image>` is allowed (the component is `Clone`, not `Copy`).
- **`stage`:** `Early` (`EarlyPostProcess`), `BeforeTonemap` (default; after Bevy's effect stack, `.after(post_processing).before(tonemapping)`), `AfterTonemap` (`.after(tonemapping).before(upscaling)`; the color is already in output space). Applies to `Core3d` and `Core2d` (`#[post(core = 2d)]` or both).
- **`reads(depth, normal, motion)`** sets the `PRISM_POST_DEPTH`/`_NORMAL`/`_MOTION` defs and the bindings; if the camera lacks the matching prepass, the effect is skipped with a per-camera warning (it does not break the frame). `reads(..)` with `Msaa` ≠ `Off`: warning and skipped in v0.5 (the multisampled variant is left for later; question P4).
- **`PostWeight(f32)`** (optional component, default 1): the template returns `mix(in.color, post(in), weight)`; 0 = no effect (and the system does not even draw). **`PostOrder(i32)`**: the order among Prism effects of the same stage on the same camera (tie: type name).
- **Inspector and `.mat.ron`:** out of v0.5 (question P5).

### 3.3 Executor (compat, `prism_bevy_compat::post`)

- **One system per stage** (`Core3d`/`Core2d`), not one per type: `post_executor::<Stage>` with `ViewQuery<(&ViewTarget, Option<&ViewPrepassTextures>, &ViewUniformOffset, &PrismPostStack)>`; the (extracted) `PrismPostStack` lists the camera's effects in order (`PostOrder`), each with its specialized pipeline, material bind group and weight. The effects run in sequence, each with `post_process_write()` (`ViewTarget` ping-pong, C3/C4).
- **Groups:** `@group(0)` = Prism's, for the view: source texture, linear sampler, `view` (dynamic uniform from `ViewUniforms`), `globals`, and the requested prepass textures (depth `texture_depth_2d`, normal/motion non-filterable `texture_2d`), as in spike P5 (a). `@group(1)` = the material (the `AsBindGroup` generated by the derive, same generation as surface: `params` uniform + textures + `#[storage]` + globals).
- **Pipeline:** one `SpecializedRenderPipelines` per type, key = (target format, `reads` defs, HDR, variants). Label `prism_post_<name>` (error attribution, pipeline counter, inspector).
- **Template:** `post.wesl.in` → `prism_gen/<name>_post.wesl` with the `@fragment` that builds the `PostInput`, calls `{{USER_MODULE}}::post(in)` and applies the weight; Bevy's `fullscreen_vertex_shader` for the vertex stage.
- **Main depth × prepass:** post-processing reads the **prepass** depth (`ViewPrepassTextures`), not the `ViewDepthStencilTexture` (which would require `TEXTURE_BINDING` in the camera's depth usages, C4). Documented: `reads(depth)` requires `DepthPrepass`.
- **Prism graph:** a `PostProcessMaterial` with `#[storage]` (e.g. a job's histogram) is a `GpuConsumer` in the `AfterMainPass` stage, like a material (Phase 3 §3.7).

### 3.4 v0.5 post-processing examples

- `outline` (depth + normal, for the toon demo) and `vignette` (written by the user, with the same formula as Bevy's `Vignette` in `bevy_post_process/effect_stack/vignette.wesl`, for the differential test).
- A 2D effect (`pixelate` or `crt`) in `sprite_game` (§4.4), to prove `Core2d`.

### 3.5 Criteria (prism-0cz.3, prism-0cz.4)

- `post_vignette_matches_bevy`: Prism vignette (`AfterTonemap` off; `BeforeTonemap` over the preview scene) = Bevy's `Vignette` with the same parameters, ≤ 1/255 (the order within `PostProcess` differs only in what Bevy does after it).
- `post_outline_edges`: the count and position of edges over the `SpheresRow` scene with `DepthPrepass` + `NormalPrepass` (golden) and a control without the effect (0 edge pixels), as in spike P5 (a).
- `post_weight_zero` = no effect, 0/255; `post_order` (two non-commutative effects: order A,B ≠ B,A, and each equal to its golden).
- `post_core2d`: an effect on a `Camera2d` (feature `2d`).
- `scene_*`: each function against the CPU (linear depth and `world_position` of a sphere ≤ 1e-4 in m; normal ≤ 1e-3; motion of a quad moved by a known amount), in a material **and** in post-processing; `scene_color_water`: water with `reads_scene_color` + `ScreenSpaceTransmission` shows the distorted buoy (golden) and the control without the component differs (this is the differential test that Phase 3 left pending).

## 4. 2D: `SurfaceMaterial2d` and `SpriteSurface` (feature `2d`)

### 4.1 Contract `bevy_prism::surface2d@1`

```wesl
struct Surface2dInput {
    world_position: vec2<f32>, uv: vec2<f32>, color: vec4<f32>,   // vertex color (1,1,1,1 if none)
    screen_uv: vec2<f32>, frag_coord: vec4<f32>,
    instance_index: u32, tag: u32, time: f32,
}
struct Surface2d { color: vec3<f32>, alpha: f32, emissive: vec3<f32>, custom: vec4<f32> }
fn default_surface2d() -> Surface2d;           // opaque white
fn surface2d(in: Surface2dInput) -> Surface2d; // the user's
// optional, as in 3D: fn vertex2d(in: Vertex2dInput) -> Vertex2dOut (2D world), Varyings
```

No lighting (C7: Bevy's 2D has no lights); `emissive` is simply added (useful with 2D bloom). Output = `vec4(color + emissive, alpha)`, with `mesh2d`'s tonemapping/sRGB when the def asks for it (`TONEMAP_IN_SHADER`, as in `sprite_material.wesl`).

### 4.2 `SurfaceMaterial2d`

```rust
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone)]
#[material2d(shader = "materials/water2d.wesl", blend = AlphaBlend)]
struct Water2d { #[param] tint: LinearRgba, #[texture] noise: Handle<Image>, #[variant] foam: bool }
app.add_surface_material_2d::<Water2d>();
commands.spawn((Mesh2d(quad), MeshMaterial2d(mats.add(Water2d { .. }))));
```

- The derive generates `impl Material2d` (C7) + the `AsBindGroup` shadow struct in `@group(2)` (same generation as 3D, with `MATERIAL_BIND_GROUP`), `bind_group_data` with the variants, and `specialize` (defs, `cull`, blend → `AlphaMode2d`: `Opaque`, `Mask(c)`, `Blend`).
- `#[instance]` through `MeshTag` (`mesh2d::functions::get_tag`), `MaterialGlobals`, `#[storage]` (GPU graph) and `MatFields` (inspector, `.mat.ron`) as in 3D. **Out of v0.5:** 2D `DynamicSurfaceMaterial`, debug/pixel inspector in 2D (the template has no `PRISM_DEBUG` block; question P6).
- Templates: `vertex2d.wesl.in` (or `mesh2d`'s vertex with no hook) and `fragment2d.wesl.in` in `prism_bevy_compat/src/wesl/templates/`.

### 4.3 `SpriteSurface`

```rust
#[derive(SpriteSurface, Asset, TypePath, Clone)]
#[sprite(shader = "sprites/dissolve.wesl")]
struct Dissolve { #[param] amount: f32, #[param] edge: LinearRgba, #[texture] noise: Handle<Image> }
app.add_sprite_surface::<Dissolve>();         // = SpriteMaterialPlugin::<Dissolve> (C8) + Prism registration
commands.spawn((Sprite::from_image(img), SpriteMaterial(dissolves.add(Dissolve { .. }))));
```

```wesl
import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};   // wraps sample_sprite_texture/get_final_color
import prism_generated::dissolve;
fn sprite(in: SpriteInput) -> vec4<f32> {
    let n = textureSample(dissolve::noise, dissolve::noise_sampler, in.uv).r;
    if n < dissolve::params.amount { discard; }
    return sprite_final(in, sprite_texture(in));       // the Sprite's atlas, flip, slicing, tint and alpha
}
```

- The derive generates `impl MaterialExtension2d` with **all** bindings starting at 100 (C8; Bevy uses 0–2 and 10). `bevy_prism::sprite` (compat) re-exports the functions from `bevy_sprite_render::sprite_mesh::functions` with the `instance_index` embedded in `SpriteInput`.
- Bevy's cache creates one `SpriteExt<M>` per combination (image, atlas, color, flip, size…) × material: many different sprites with the same `SpriteSurface` mean many material assets (Bevy behavior; documented).
- `#[variant]` goes through the extension's `bind_group_data` (`SpriteMaterialExtension::data`, `sprite_extended_material.rs:295-330`).

### 4.4 Criteria (prism-0cz.5, prism-0cz.6)

- `material2d_golden` (variant on/off, texture, `#[instance]` with 3 entities and one draw), `material2d_blend` (opaque/mask/alpha) against the preview's 2D scene (prism-0cz.35).
- `sprite_dissolve`: like spike P5 (b) with a noise texture: threshold 0 = whole sprite, threshold 1 = nothing, golden in between; `sprite_atlas_flip`: a 2×2 atlas with `flip_x` gives the expected frame (Bevy's functions still apply).
- Without the `2d` feature: `cargo tree -e features` for `bevy_prism` has no `bevy_sprite_render` coming from Prism, and the 3D goldens do not change.

## 5. `prism_vfx` v1 and robustness

### 5.1 What `prism_vfx` reuses

Phase 2's `particles` example (`crates/bevy_prism/examples/particles.rs`, 357 lines) already does the whole pipeline in user code: `Simulate` (global job) → `Collide` (`#[view]` job with `#[view(depth)]` and `#[view(normal)]`, `AfterPrepass`) → `GpuCommands` with `Compact` → `Split` → `RadixSort` → `ArgsFromCount` → indirect `Gather` → `GpuInstances::indirect_at(&draw, &count, 0)` with `InstanceBlend::Alpha`. `prism_vfx` packages this:

| Piece | From Prism (public API) |
|---|---|
| spawn/update/collision | typed kernels (`derive(Kernel)`), `#[view]`/`#[view(depth)]` (Phase 2), `scene::math` (§3.1) |
| alive, sort, args | `prism_std::{Compact, RadixSort + SortScratch, ArgsFromCount, ExclusiveSum}` (`prism_std/src/{compact,sort,indirect,scan}.rs`) |
| GPU ordering | `ComputeSequence`/`GpuCommands` + the per-resource graph (inferred stages) |
| draw | `GpuInstances::indirect_at` + **`InstancedMaterial`** with a `SurfaceMaterial` (`prism_instances/src/surface.rs:113`), not the example's own shader: `vertex()` does the billboard and `surface()` the color (dogfooding the instanced path; `Transparent3d` phase, sorted by the GPU) |
| CPU readback | `CpuMirror` (counts for the tests and the inspector) |

### 5.2 API

```rust
#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks { #[param] gravity: Vec3, #[param] drag: f32, #[param] bounce: f32 }

commands.spawn((
    ParticleEffect::new(effects.add(Sparks { .. }))
        .spawn_rate(2_000.0)                                  // or .burst(500) / .on_death_of(parent, n)
        .render(VfxRender::Billboard { material: spark_mat }) // a SurfaceMaterial (Unlit, Additive/AlphaBlend)
        .sort(VfxSort::BackToFront),                          // None for additive
    Transform::from_xyz(0.0, 1.0, 0.0),
));
```

```wesl
// assets/vfx/sparks.wesl
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random3};
import prism_generated::sparks;
fn spawn(in: SpawnInput) -> Particle { var p = in.particle; p.vel = random3(in.seed) * 4.0; p.life = 1.5; return p; }
fn update(in: UpdateInput, p: Particle) -> Particle { var q = p; q.vel += sparks::params.gravity * in.dt; return q; }
```

- `Particle` is fixed in v1 (`pos`, `age`, `vel`, `life`, `color: vec4`, `size`, `custom: vec4`), a `GpuType` from `prism_vfx`; user attributes go in `custom`.
- **Pipeline per effect** (one `ComputeSequence` generated per type): `spawn` (indirect, from the spawn counter) → `update` (+ per-view collision if `collide = Depth`: the same `#[view]` kernel as `particles`) → mark alive and events → `Compact` → (`RadixSort` by depth if `BackToFront`) → `ArgsFromCount` → draw.
- **Sub-emitters (fireworks):** `on_death_of(parent, n)`: the parent's `update` does an `append` (atomic counter) of the position/velocity of each death into an event buffer; the child's `spawn` reads `n` particles per event via indirect dispatch (`ArgsFromCount` over the counter). All in the same frame, ordered by the graph (the child reads the buffer the parent writes).
- **Scope:** no trails/ribbons, no per-particle meshes, no distance LOD, no inter-particle physics in v1.

### 5.3 Criteria (prism-0cz.10)

- `vfx_spawn_count`: rate × time = alive (CpuMirror, ±1 frame); `vfx_burst_death`: a burst of N dies at `life` and the counter returns to 0.
- `vfx_sub_emitter`: each parent death spawns `n` children in the following frame (exact count).
- `vfx_sort`: no depth inversion in the drawn list (like the `particles` check).
- `vfx_collide_depth`: 0 particles going through the visible floor (`particles`' `tunnel` check).
- `particles` rewritten on top of `prism_vfx`: same checks PASS and the example's Rust lines ≤ half of the current 357.
- Boundary: `prism_vfx` without `prism_bevy_compat` in `Cargo.toml` or in the `use`s.

### 5.4 Instanced-path labels (prism-0cz.26)

`InstancedMaterial` starts putting `prism_material_<name>_instanced_<main|prepass|deferred>` in the descriptors (`prism_bevy_compat/src/instanced_material.rs`). That way the `grass` Materials panel lists the passes, the `+N/+0` counter applies to `prism_vfx`, and the quarantine (§5.6) finds the owner. **Criterion:** the `grass` script (`PRISM_INSPECTOR_CHECK=1`) requires `Grass`'s passes with state `Ok`.

### 5.5 Inspector: `*` after reload and Buffers with another tab (prism-0cz.28, prism-0cz.29)

- **0cz.28:** `InspectorState.unsaved` is cleared when a material's `AssetEvent::Modified` comes from a load (the hot reload `LoadLog`, Phase 4 wave 2) and the in-memory value matches the file again (same comparison as save, `MatSnapshot`). Test `inspector_core_unsaved_cleared_on_reload`.
- **0cz.29:** `panels::buffers::update` only requests `ReadBuffer` while the Buffers tab is visible; switching tabs sends `StopReadBuffer`. Test: with the Materials tab, zero reads for 30 frames; the `grass` script still PASSes.

### 5.6 Material quarantine (prism-0cz.23)

- **Attributable sources:** (1) a `create_render_pipeline` error (C10) with the label `prism_material_<name>_<pass>` or `prism_post_<name>` in the description; (2) a Prism pipeline in `CachedPipelineState::Err` (already read by the pipeline tap). Pass errors without a label remain "ownerless" (Phase 2 policy).
- **Action (only with the `debug` feature, like the job one):** the handler returns `Ignore`; entities with the material switch to `ErrorMaterial` (magenta checkerboard, Unlit, `prism_material`) through `MaterialSwaps` (swap in `Update`, Phase 4 sjr.24); the next `Modified` of the material or of the user module undoes the swap. Quarantined post-processing = effect disabled on the camera. The Errors panel shows "quarantine" and the "restore" button.
- **Test `material_quarantine`:** a test material whose `specialize` (user hook) declares an extra color target that the fragment does not write — naga accepts it, wgpu rejects it at pipeline creation; expected: the `ErrorEntry` with owner `prism_material_<name>`, the entities in checkerboard, app alive for 30 frames, and the fix (hot reload of the module) restoring the material. **Unverified:** that the description includes the label; if it does not, the fallback plan (plan B) is the `Err` state of the pipeline with the same label (source 2), which is already deterministic.

### 5.7 Import warning at startup (prism-0cz.31)

`prism_asset::dynamic::register_def` (`crates/prism_asset/src/dynamic.rs:791-850`) inserts the templates into `Assets<Shader>` even when the user's `.wesl` has not loaded yet; Bevy's `ShaderCache` logs "unresolved import" until it arrives. Fix: keep the spec in a `PendingTemplates` and insert the templates once the user module is in `Assets<Shader>` (`sync_vertex_hooks` already reacts to that load). The same goes for the new templates (lighting, 2D, sprite, post-processing): all of them go through this path. **Test:** log capture (`tracing` with a test layer) in the reduced `material_lab` and in the dynamic tests and those of one typed material: no "unresolved import" in the first 60 frames.

## 6. Tests

### 6.1 2D and post-processing preview (prism-0cz.35)

- `GpuTestContext::render_preview_2d(scene: PreviewScene2d, spawn)` with `PreviewScene2d::{Quad, SpriteRow, Atlas}` on an offscreen `Camera2d` (128×128 or 256×256, `Tonemapping::None`, `Msaa::Off`), `prism_test`'s `2d` feature.
- `PreviewSettings::post(..)`: inserts post-processing components on the preview camera; `PreviewSettings::prepass` gains `motion`.
- Goldens in `crates/<crate>/tests/golden/apple_m4_pro_metal/`, `PRISM_UPDATE_GOLDEN=1` as before.

### 6.2 Tolerances

| Test | Tolerance |
|---|---|
| `Custom(standard)` vs `StandardMaterial` (P5b, §2.2) | ≤ 1/255, 0 px > 2 (spike D's) |
| Prism vignette vs Bevy's `Vignette` | ≤ 1/255 |
| new goldens (models, post-processing, 2D, sprite, vfx) | `Exact` on re-run |
| `scene` against the CPU | 1e-4 (depth, position), 1e-3 (prepass 10-bit normal) |
| built-in shading model BRDFs against the CPU | 1e-4 |

### 6.3 Examples and scripts

New examples with `PRISM_EXIT_AFTER` → PASS/FAIL and offscreen screenshots (`docs/img/phase-5/`): `shading_models`, `post_effects`, `material2d`, `vfx` and the demos (§7, wave 6). `particles` switches to `prism_vfx` (§5.3).

## 7. Implementation waves

Principle (the same as Phases 3–4): owners by **crate/file**; shared files (`lib.rs`, `plugin.rs`, `Cargo.toml`) get one line per owner, merged at the end of the wave. **One agent at a time** (the author's request): the "Agent" column is the order within the wave, not parallelism. The order follows risk: the lighting spike and test infrastructure first; 2D and post-processing do not depend on lighting.

| Wave | Agent | Beads | Files (owner) | Depends on |
|---|---|---|---|---|
| **1** | Spike P5b | prism-0cz.34 | local `spikes/` (not versioned) → result in this doc | — |
| 1 | Harness | prism-0cz.35 | `prism_test/src/{preview.rs, preview2d.rs}` | — |
| 1 | Fixes | prism-0cz.31, prism-0cz.28, prism-0cz.29, prism-0cz.26 | `prism_asset/src/dynamic.rs`, `prism_material/src/codegen/mod.rs`; `prism_inspector_core/src/{model.rs, refresh.rs}`; `prism_inspector/src/panels/buffers.rs`; `prism_bevy_compat/src/instanced_material.rs` | — |
| 1 | `scene` | prism-0cz.3 (material backend + `scene::math`) | `prism_bevy_compat/src/wesl/scene.wesl`; `prism_macros` (`reads_scene_color`); tests `prism_material/tests/scene_*.rs` | Harness |
| **2** | Lighting | prism-0cz.1 | `prism_material/src/wesl/light.wesl`; `prism_bevy_compat/src/wesl/{light_std.wesl, templates/light.wesl.in, templates/fragment.wesl.in}`; `prism_material/src/{codegen, material.rs, specialize.rs}`; `prism_macros/src/surface_material.rs`; `docs/surface-contract.md` | P5b |
| 2 | Models | prism-0cz.2 | `prism_material/src/wesl/shading/{toon,foliage,cloth}.wesl`; `shading_models` example | Lighting |
| **3** | Post-processing | prism-0cz.4 (+ 0cz.3's post-processing backend) | `prism_bevy_compat/src/post.rs` + `wesl/templates/post.wesl.in`; `prism_material/src/post.rs`; `prism_macros/src/post_material.rs`; `post_effects` example | Wave 1 (`scene`, harness) |
| **4** | 2D | prism-0cz.5 | `prism_bevy_compat/src/material2d.rs` + `wesl/templates/{vertex2d,fragment2d}.wesl.in`; `prism_material/src/{material2d.rs, wesl/surface2d.wesl}`; `prism_macros/src/surface_material_2d.rs`; `2d` feature; `material2d` example | Harness |
| 4 | Sprite | prism-0cz.6 | `prism_bevy_compat/src/wesl/{sprite.wesl, templates/sprite.wesl.in}`; `prism_material/src/sprite.rs`; `prism_macros/src/sprite_surface.rs` | 2D |
| **5** | VFX | prism-0cz.10 | `prism_vfx/src/*` + `wesl/vfx.wesl`; `prism_macros/src/vfx_module.rs`; examples `vfx`, `particles` (rewritten) | `scene::math`, labels (0cz.26) |
| 5 | Quarantine | prism-0cz.23 | `prism_gpu/src/recovery.rs`; `prism_material/src/error_material.rs`; `prism_inspector_core/src/errors.rs` | labels (0cz.26) |
| **6** | Demos | prism-0cz.12 | `bevy_prism/examples/{toon_scene, sprite_game, vfx}.rs` + assets | Waves 1–5 |
| 6 | Milestone | prism-0cz.13 | `CHANGELOG`, README, `docs/guide/{lighting.md, post-processing.md, 2d.md, vfx.md}` and `materials.md` §10; local tag `v0.5.0` by the author | everything |

### Acceptance criteria per wave

**Wave 1 — Foundations.**
- *P5b (spike, first day):* spike D's loop ported to the current templates, with `light = light_std::standard` and `ambient = light_std::standard_ambient`, = `StandardMaterial` ≤ 1/255 (0 px > 2) in a scene with directional + point + spot with shadows, a `RectLight` and `GeneratedEnvironmentMapLight` (procedural cubemap in code, `bevy_light/probe.rs:269`); a control (shadow ignored) differs. **Fallback plan (plan B)** if rect or env map don't match: rect lights and the indirect term leave `light()`/`ambient()` and go through Bevy's exact path (`light_std` called by the template, not by the user), recorded in this doc.
- `render_preview_2d` and the post-processing preview (0cz.35): new goldens 0/255 on re-run; no existing golden changes.
- 0cz.31: no "unresolved import" in the first 60 frames (dynamic and typed). 0cz.28 and 0cz.29 with the tests from §5.5. 0cz.26: the `grass` script with `Grass`'s passes.
- Material `scene_*` tests (§3.5), including `scene_color_water` with and without `ScreenSpaceTransmission`.
- The 12 examples PASS as in v0.4.0.

**Wave 2 — Lighting.**
- `light_custom_equals_standard` (the P5b test, now in the suite) and `light_ambient_user` (a constant `ambient()` changes only the indirect term: with all lights off, color = ambient × exposure).
- Derive errors: `Custom` + `features(transmission)`; `light` with the wrong signature (file:line).
- `Custom` on the instanced path (`GpuInstances`) = N entities (0/255).
- Models: one golden per model + BRDF against the CPU; `shading_models` PASS.
- Inspector: a `Custom` material shows up with its model, and the pixel inspector records the `lit` from the custom loop.

**Wave 3 — Post-processing.**
- The post-processing tests from §3.5 (`post_vignette_matches_bevy`, `post_outline_edges`, `post_weight_zero`, `post_order`) and `scene_*` on the post-processing backend.
- `post_missing_prepass`: camera without `NormalPrepass` with `reads(normal)`: one warning, effect skipped, frame normal.
- `post_effects` PASS; `prism_post_*` pipeline counter `+0` when only parameters change.

**Wave 4 — 2D.**
- All of §4.4, with and without the `2d` feature (without it, the 3D goldens are unchanged and `bevy_sprite_render` is absent from the `cargo tree` coming from Prism).
- `material2d` PASS.

**Wave 5 — VFX and quarantine.**
- All of §5.3; `vfx` and `particles` PASS; the GPU cost of `particles` (`PRISM_GPU_TIMINGS=1`) gets no more than 10 % worse than v0.4.0.
- `material_quarantine` (§5.6) and Phase 4's `gpu_error_attribution` still PASS.

**Wave 6 — Demos and milestone.**
- `toon_scene` (prism-0cz.12): characters/objects with `model = Toon` with directional + point shadows, `Outline` + a user vignette; `PRISM_EXIT_AFTER` script: edges present (count > threshold on the known silhouettes), bands (luminance histogram with ≤ bands+2 peaks on the toon objects), control without post-processing has no edges.
- `sprite_game` (prism-0cz.12): `Camera2d`, sprites with `SpriteSurface` (dissolve on death, flash on taking damage), background with an animated `SurfaceMaterial2d` and a 2D post-processing effect; script: an enemy dissolves in N frames (sprite pixels → 0), the background changes between screenshots, the 2D post-processing is applied.
- `vfx` (prism-0cz.12): fireworks (sub-emitter) + sparks with collision; script: the §5.3 checks in a windowed example.
- Milestone (prism-0cz.13): milestone rule (Deviations become beads with a milestone; v0.5.1/v0.5.2 reviewed), guides, CHANGELOG `[0.5.0]`, README, screenshots; local tag `v0.5.0` by the author.

**Bead graph (checked with `bd dep list`, after the changes in §7.1):** 0cz.34 → 0cz.1 → 0cz.2 → 0cz.12; 0cz.35 → {0cz.4, 0cz.5}; 0cz.3 → {0cz.4, 0cz.10}; 0cz.5 → 0cz.6 → 0cz.12; 0cz.4 → 0cz.12; 0cz.10 → 0cz.12; 0cz.26 → 0cz.23; {0cz.1, .2, .3, .4, .5, .6, .10, .12, .23, .26, .28, .29, .31, .34, .35} → 0cz.13 → 0cz.32 (v0.5.1) → 0cz.33 (v0.5.2). The waves respect these edges.

### 7.1 Bead changes made with this design

- **Closed as duplicate:** prism-0cz.17 (→ prism-0cz.3, which received the water/glass criterion with scene color and normal).
- **New (children of prism-0cz):** prism-0cz.32 (milestone v0.5.1), prism-0cz.33 (milestone v0.5.2), prism-0cz.34 (spike P5b, v0.5.0), prism-0cz.35 (2D and post-processing preview, v0.5.0).
- **Milestone v0.5.0 (`bd dep list prism-0cz.13`):** 0cz.1, .2, .3, .4, .5, .6, .10, .12, .23, .26, .28, .29, .31, .34, .35. Removed from it: 0cz.7, .8, .9, .11 (→ v0.5.2).
- **Milestone v0.5.1 (depends on 0cz.13):** 0cz.15, .16, .19, .20, .21, .22, .24, .25, .27, .30, prism-aov.43, prism-sjr.27, prism-sjr.28.
- **Milestone v0.5.2 (depends on 0cz.32):** 0cz.7, .8, .9, .11, .14.
- **Reparented:** prism-0cz.18 → prism-blr (blocks prism-blr.6; does not block 0cz.13).
- **New edges:** 0cz.1 ← 0cz.34; 0cz.4 ← 0cz.35; 0cz.5 ← 0cz.35; 0cz.23 ← 0cz.26; 0cz.10 ← 0cz.3.
- **Updated (title/description/acceptance pointing to this doc):** 0cz.1, .2, .3, .4 (title: own executor), .5 (title: direct `impl Material2d`), .6 (title: `SpriteMaterial<M>`), .10, .12, .13, .23, .31.

## 8. Risks and open questions

| # | Risk / question | Impact | Recommendation |
|---|---|---|---|
| R1 | **Copied light loop** (~250 lines with the indirect term) drifts out of sync with `apply_pbr_lighting` on each Bevy release (C1, C2). | High | Golden `light_custom_equals_standard` with spot, rect and env map as a safety net (prism-0cz.34); every Bevy update runs this test first. The official hook remains in RFC prism-blr.4. |
| R2 | Rect lights in `light()` via a center approximation (§2.1). | Medium | P5b's fallback plan: rect through the exact path, outside `light()`. |
| R3 | **Own post-processing executor** (`ViewTarget` bind groups, ping-pong, MSAA, HDR) is more code in compat than a `FullscreenMaterial`. | Medium | Spike P5 (a) proved the path; use Bevy's `PostProcessBindGroupCache`; MSAA out of v0.5. |
| R4 | **The `2d` feature** recompiles `bevy_internal` and doubles part of `target/` (58 GB today, 19 GB free). | Medium | Opt-in feature; 2D tests only with `--features 2d`; delete `target/debug` before wave 4 if disk runs short. |
| R5 | `SpriteMaterial<M>` creates one material asset per sprite combination (C8); many distinct sprites = many bind groups. | Low | Bevy behavior; document and measure in `sprite_game` (count of `SpriteExt<M>`). |
| R6 | `prism_vfx` using only the public API may expose gaps (the goal of dogfooding). | Medium | Each gap becomes a bead in the right epic, not a shortcut through compat; the boundary test prevents the shortcut. |
| R7 | The `create_render_pipeline` error description may not include the label (C10, unverified). | Low | Fallback plan: the pipeline's `Err` state (§5.6). |
| R8 | `Custom` forces `Forward`: a deferred scene with toon materials mixes paths. | Low | Same as what Bevy does with transmission; documented in the guide. |
| R9 | Phase 5 scope still large (15 beads, 6 waves). | Medium | Possible cuts without losing the demos, in this order: `Cloth` and `Foliage` (only `Toon` is in the demo) → `Core2d` in post-processing → sub-emitters (fireworks become two independent emitters). Any cut becomes a deviation with a bead in v0.5.1. |

### 8.1 Questions for the author (with the suggested answer)

**Decided (2026-11-28):** the author accepted the suggested answers to all eight questions (P1–P8); they stand as Phase 5 decisions.

| # | Question | Suggestion |
|---|---|---|
| P1 | Are the two patch milestones (v0.5.1 tooling, v0.5.2 expansion II) right, or should UI/decal/sky/mesh shaders go after Phase 6? | **v0.5.1 right after v0.5.0; v0.5.2 decided when v0.5.1 closes.** If the shader graph is a priority, v0.5.2 runs after Phase 6 without changing the graph (0cz.33 does not block the Phase 6 epic). *Decided (2026-11-28): suggested answer accepted.* |
| P2 | Do all the built-in shading models (`Toon`, `Foliage`, `Cloth`) go into v0.5.0? | **Yes**, they are ~40 lines of WESL each once `light()` exists, and they validate the contract against three different BRDFs; they are the first cut if the phase gets tight (R9). *Decided (2026-11-28): suggested answer accepted.* |
| P3 | Does `fn resolve(acc, s)` (quantize after summing the lights) go into `light@1`? | **No** in v1: `Toon` quantizes per light, as in spike D. It goes into a v1.x if the demo shows too much banding. *Decided (2026-11-28): suggested answer accepted.* |
| P4 | Post-processing with MSAA (`reads(depth)` with a multisampled prepass)? | **Not in v0.5:** warning and effect skipped. The demos use `Msaa::Off` (SSAO and OIT already require it). *Decided (2026-11-28): suggested answer accepted.* |
| P5 | `PostProcessMaterial` in the inspector and in `.mat.ron`? | **Not in v0.5.** A bead in v0.5.1 if useful for the toon demo. *Decided (2026-11-28): suggested answer accepted.* |
| P6 | Debug (pixel inspector, modes) in 2D? | **Not in v0.5**; bead in v0.5.1. *Decided (2026-11-28): suggested answer accepted.* |
| P7 | `prism_vfx` with a fixed `Particle` (extra attributes in `custom`) or a user layout (own `GpuType`)? | **Fixed in v1:** sort, compaction and drawing stay with a known type; user layout in a v2. *Decided (2026-11-28): suggested answer accepted.* |
| P8 | The `vfx` feature enabled by default in `bevy_prism`? | **Yes:** it pulls in nothing from Bevy beyond what compute already uses. *Decided (2026-11-28): suggested answer accepted.* |

## 9. How to reproduce the spikes

The code was not versioned (task rule). To redo it (≥ 4 GB free):

- **Crate:** `[package] spike_p5`, empty `[workspace]`, `bevy = { version = "0.20.1", default-features = false, features = ["3d", "bevy_sprite", "bevy_sprite_render"] }`, `[profile.dev] debug = false` and `[profile.dev.package."*"] opt-level = 2`; copy Prism's `Cargo.lock`; `CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=<scratch>/target cargo build --offline`.
- **Headless app:** `DefaultPlugins` with `WindowPlugin { primary_window: None, exit_condition: DontExit, close_when_requested: false }`, `AssetPlugin { file_path: <crate>/assets }`, `.disable::<WinitPlugin>().disable::<PipelinedRenderingPlugin>()`; wait for `plugins_state()` to leave `Adding`, `finish()`, `cleanup()`, 30 `update()`s; capture with `Screenshot::image(target)` + an `On<ScreenshotCaptured>` observer.
- **(a) `post`:** `Image::new_target_texture(128, 128, Rgba8UnormSrgb)`; unit cube `StandardMaterial { unlit: true, base_color: 0.5 }` rotated (`EulerRot::YXZ, 0.6, 0.5, 0`); `Camera3d` at z = 3, white `clear_color`, `Tonemapping::None`, `Msaa::Off`, `DepthPrepass`, `NormalPrepass` and an extracted marker component (`ExtractComponent`). In the render app: `RenderStartup` creates the layout (`texture_2d(Float{filterable:true})`, `sampler(Filtering)`, `texture_depth_2d()`, `texture_2d(Float{filterable:false})`) and `queue_render_pipeline` with `FullscreenShader::to_vertex_state()`; a system in `Core3d` `.in_set(Core3dSystems::PostProcess).before(tonemapping)` with `ViewQuery<(&ViewTarget, &ViewPrepassTextures), With<Marker>>`, bind group (`post_process_write().source`, sampler, `depth_only_view()`, `normal.texture.default_view`) and `draw(0..3)`. WESL: `import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput`; edge if |Δdepth| > 0.002 or the normals' dot < 0.8 over the 4 neighbors. Counts black/gray/white pixels with and without the marker.
- **(b) `sprite`:** `SpriteMaterialPlugin::<Dissolve>`, `#[derive(AsBindGroup, Asset, Reflect, Clone)] struct Dissolve { #[uniform(100)] params: Vec4 }`, `impl MaterialExtension2d` with `fragment_shader() = "shaders/dissolve.wesl"`; `Camera2d` on the 128×128 target, black background, `Tonemapping::None`; `Sprite { image: <white 4×4>, custom_size: 128×128 }` + `SpriteMaterial(handle)`. WESL: `import bevy_sprite_render::mesh2d::vertex_output::VertexOutput; import bevy_sprite_render::sprite_mesh::functions::{sample_sprite_texture, get_final_color};` binding `@group(constants::MATERIAL_BIND_GROUP) @binding(100)`, `discard` if `uv.x < params.x`, color × `(1, 0.5, 0.25)`. Thresholds 0 and 0.5; counts black/tinted pixels and the first tinted pixel of the middle row.
- Prints `PASS spike_p5 post` and `PASS spike_p5 sprite`.

## Deviations (Wave 1)

Done on 2026-11-28 (commits c97929b..HEAD): §8.1 questions decided (suggested answers accepted), prism-0cz.34 (spike P5b, exact PASS, no fallback plan), prism-0cz.35 (harness), prism-0cz.31, prism-0cz.28, prism-0cz.29, prism-0cz.26 (fixes) and prism-0cz.3's material backend + `scene::math` (the bead stays open for the post-processing backend, wave 3). New bead: prism-0cz.36 (`reads_scene_color` in `.mat.ron`, milestone v0.5.1).

**Gate** (versioned code only, as in waves 3–5 of Phase 4; the author's `n_body*` files do not compile):
- fmt: `rustfmt --edition 2024 --check` on the versioned `crates/*.rs` (without the examples) and on the versioned examples with their `rustfmt.toml`: clean.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, with no feature, with `bevy_prism/debug` and with `bevy_prism/inspector` (+ `material_lab`); `cargo clippy -p prism_test --all-targets --features 2d`: clean.
- tests (`cargo test --workspace --lib --tests`): with no feature **71 suites, 348 tests**; with `bevy_prism/debug` **76 suites, 359**; with `bevy_prism/inspector` **76 suites, 359**; `--doc` **75**; `prism_test --features 2d` **5 suites, 21**. No SKIP, no failures; no existing golden changed. New: `golden_2d` (4), `std_row_post_vignette_golden`, `std_row_prepass_motion_golden`, `startup_imports` (3), `inspector_core_unsaved_cleared_on_reload`, `buffers_panel_reads_only_when_visible`, `instanced_labels`, `scene_material` (3), `lib_scene_math` (2).
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, with no feature and with `inspector`: clean.
- Examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass` and `material_lab`; 640 for `grass` with `PRISM_INSPECTOR_CHECK=1`; offscreen capture): with `--features inspector` the **12 that self-check print PASS** (`grass` with the inspector script); with no feature, the 11 (`material_lab` requires `inspector`); `bench_raw_vs_prism` and `std_bench` exit 0. No "unresolved import" in any log.
- Disk: `target/debug` (71 GB) was deleted in the middle of the wave (free space dropped to 5 GB); the rebuild left ~66 GB free.

### Spike P5b (prism-0cz.34)

- **Result:** exact PASS (0/255 in all cases, §0.2); the **fallback plan was not applied**: rect lights and the indirect term (generated env map, ambient) go through the user's `light()`/`ambient()` as in §2.1, with `light_std::standard` using the exact LTC through `index` (`unpack_clustered_rect_light` + `rect_light`) and `light_std::standard_ambient` calling Bevy's `environment_map::environment_map_light` and `irradiance_volume::irradiance_volume_light`.
- **Code:** `spikes/p5b_light/` (not versioned, like the P5 spikes): `light.wesl` (`light@1` with `LIGHT_KIND_RECT` and `AmbientInput`), `light_std.wesl` (`standard`, `standard_ambient`), `loop.wesl.in` (the `custom_lighting`), `fragment_light.wesl.in` (= `fragment.wesl.in` with the loop and the `apply_pbr_lighting` swap), `user.wesl` (modes 0–3) and `spike_p5b.rs`, a `prism_material` test built like `surface_reference.rs` (hand-written material + `codegen::fill` over the new template). To run: `ln -s ../../../spikes/p5b_light/spike_p5b.rs crates/prism_material/tests/` and `cargo test -p prism_material --features bevy/area_light_luts --test spike_p5b -- --nocapture` (the symlink was deleted afterwards).
- **`AmbientInput` has no `frag_coord`:** `standard_ambient` needs the cluster index (env map and irradiance volume come per cluster) and reconstructs it from `screen_uv × viewport.zw + viewport.xy` (pixel center; never lands on a cluster boundary). It gave 0/255; wave 2 can keep it that way or add an opaque field.
- **Rect radiance in `LightInput`:** small-source approximation through the center, `color × width × height × cos θ_light / d² × getRangeFalloff` (in the point-light convention, where `light()` multiplies by `N·L`/π). Still **unverified** (P5b only exercises `standard`, which ignores `l.radiance`); left for wave 2 (§2.1).
- **Shadow control:** the `assert_images_differ` criterion (≥ 1 % of pixels > 8) is not met with rect/env enabled (the shadowed area is lighter: 0.85–0.94 %); the spike uses ≥ 0.5 % for the shadow and adds two controls that require ≥ 1 %: without the rect in `light()` and without `ambient()` (≥ 10 %). Wave 2's `light_custom_equals_standard` should inherit all three controls.
- **`area_light_luts`:** finding C12 (§0.2). Without the Bevy feature, `RectLight` does not draw even with `StandardMaterial`.

### Harness (prism-0cz.35)

- **API:** `GpuTestContext::render_preview_2d(scene, spawn)` and `render_preview_2d_with(scene, &PreviewSettings2d, spawn)` in `prism_test::preview2d` (`prism_test`'s `2d` feature = `bevy/bevy_sprite` + `bevy/bevy_sprite_render`). `PreviewSettings2d` is its own struct (default size **128×128**, background `srgb(0.1, 0.1, 0.12)`, `Tonemapping::None`, `Msaa::Off`, `DebandDither::Disabled`), not the 3D `PreviewSettings` (lighting, prepass and deferred make no sense in 2D). Orthographic camera with 1 unit = 1 pixel, origin at the center. `PreviewAnchors2d` provides the anchors, `quad_size` (¼ of the target), a `Rectangle` for `Mesh2d`, a white 4×4 image and the 2×2 atlas of 16×16 (red, green, blue, yellow, with the top-left corner texel white so the `flip` shows) with its `TextureAtlasLayout`.
- **Post-processing:** `PreviewSettings::post(bundle)` / `PreviewSettings2d::post(bundle)` store a `PreviewPost` (list of cloneable inserts) applied to the camera after it is built; it works for any component (`Vignette`, `Bloom`, wave 3's `PostProcessMaterial`).
- **`PrepassSet` "gains motion":** the `motion_vector` field already existed (Phase 3); the wave only added the `PrepassSet::DEPTH_NORMAL_MOTION` constant (depth + normal + motion, no SSAO) for the `scene` tests.
- **New goldens** (`crates/prism_test/tests/golden/apple_m4_pro_metal/`): `std_row_post_vignette` and `std_row_prepass_motion` (`golden_harness.rs`), `preview2d_quad`, `preview2d_sprite_row`, `preview2d_atlas_1_flip`, `preview2d_post_vignette` (`golden_2d.rs`, `required-features = ["2d"]`), all with `Tolerance::Exact` and 0/255 on re-run; the six existing `prism_test` goldens remain 0/255. Finding: the preview with `NormalPrepass` differs from forward without prepass in 4 pixels (max 3/255), due to the quantized normal that the main pass re-reads (`LOAD_PREPASS_NORMALS`); the test uses `Outliers(2, 0.1 %)` for that comparison.
- **Bevy's `Vignette` also runs in `Core2d`** (`effect_stack/mod.rs:170`, `.after(bloom).before(tonemapping)`): `preview2d_post_vignette` already uses it as the reference 2D post-processing effect.

### Import warning at startup (prism-0cz.31)

- **Cause:** besides the dynamic path's `register_def` (§5.7), the **typed** path also inserted the templates in `add_surface_material`, before the user's `.wesl` loaded. The warning only shows up when a pipeline compiles in that window (race: in the windowed `material_lab` it happened on the lava; in the headless tests, it did not).
- **Fix (in `prism_material`, not in `prism_asset`):** `plugin::register_templates(world, spec, user)` puts the entry into `SurfaceHooks` and inserts the templates only when `user_module_ready` (recursive state `Loaded` or `Failed` in the `AssetServer`; a shader put directly into `Assets<Shader>` counts as ready); until then the name stays in the `PendingTemplates` resource, which the `flush_pending_templates` system (`PostUpdate`, after `ShaderGateSystems` and before `sync_vertex_hooks`) drains, with the hooks (`vertex()`, `Varyings`) already read from the source. Both the typed and the dynamic (`register_def`) paths go through it; the new Phase 5 templates must too. `sync_vertex_hooks` ignores pending ones. `codegen::generate` still runs at registration, so that a template error fails early. `SurfaceTemplatesAppExt::add_surface_templates` (tests only, hand-written material) still inserts immediately.
- **Test:** `prism_asset/tests/startup_imports.rs` (dynamic via `.mat.ron`, dynamic in code, typed): on each of the first 60 frames, no material with its generated fragment in `Assets<Shader>` without the user module loaded (a deterministic invariant: it failed on frame 0 before the fix) and, at the end, no "unresolved import" in the log. For the log, `prism_test` gained `GpuTestContext::logs()`/`logs_containing()` (`logs` module: a `tracing` `Layer` installed into `LogPlugin` via `custom_layer`, which keeps the process's `WARN`/`ERROR`; each context reads what came after it). §5.7's "reduced `material_lab`" became a run of the example itself: before, 1 warning (`prism_gen/lava_fragment.wesl … package::materials::lab::lava`), after, 0, and PASS.

### `*` after reload (prism-0cz.28)

- **"Comes from a load":** the `LoadLog` was drained by `ignore_own_saves` and only kept saved files. `MatHotReloadPlugin` gained a `ReloadTracker` (paths already loaded once; a second load of the same path is a reload) and the public message **`prism_asset::MaterialReloaded(UntypedAssetId)`**, written when that material's `Modified` arrives (also on the echo of its own save, which the plugin undoes).
- **Comparison:** `prism_asset::unsaved_fields(world, id)` = the fields `save_material` would write now, without writing (`save_material` became `plan_save` + `finish`). The `prism_inspector_core` system `clear_unsaved_on_reload` (`Last`, before `Refresh`, also runs with the inspector closed) removes the material from `unsaved` when the list comes back empty. It does not use `MatSnapshot` directly: the save comparison already resolves inheritance and texture paths.
- **Test:** `inspector_core_unsaved_cleared_on_reload` (edit, reload another file: `*` stays; reload its own: disk value and `*` disappears). Without the `remove`, the test fails (checked).

### Buffers with another tab (prism-0cz.29)

- `buffers::update` only requests `ReadBuffer` with `ui.panel == Panel::Buffers` (the list stays populated). The buffer being read moved from the system's `Local` to `InspectorUi::buffer_read` (`pub(crate)`), and a new system, `buffers::stop_when_hidden`, **always** runs (also with the inspector closed, when the panels don't run) and sends `StopReadBuffer` when the tab is hidden or the inspector closes; when returning to the tab, the detail view is rebuilt with a new `ReadBuffer`.
- **Test:** `prism_inspector/tests/buffers_hidden.rs` (Materials tab: 0 `GpuBytesMirror` for 30 frames; Buffers tab: 1; back to Materials: 0 for 30 frames; closed: 0). Fails without the fix (checked). The `grass` script (`PRISM_INSPECTOR_CHECK=1`, `PRISM_EXIT_AFTER=640`) still PASSes, with the Buffers tab read (512 bytes read).

### Instanced-path labels (prism-0cz.26)

- `prism_bevy_compat::instanced_material::instanced_label`: after the material's `specialize` (which sets `prism_material_<name>_<pass>`), `InstancedMaterialSpecializer` and `InstancedPrepassSpecializer` replace the label with `prism_material_<name>_instanced_<pass>` (`main`, `prepass` — which includes shadows — or `deferred`); a material without a Prism label keeps the old names (`prism_instanced_material_pipeline`/`_prepass_pipeline`). The `prism_material_<name>_` prefix does not change, so the Materials panel, the pipeline counter and `prism_gpu`'s error attribution already find the owner; `owner_of_label` without the registered types strips the `_instanced`.
- **`grass` script:** the Materials step requires a `*_instanced_main` and all of `Grass`'s passes with `PipelineStatus::Ok`. Result: `["prism_material_grass_instanced_prepass", "prism_material_grass_instanced_main"] (all Ok)`, PASS.

### `scene` — material backend and `scene::math` (prism-0cz.3, partial)

- **API (`prism_bevy_compat/src/wesl/scene.wesl`):** the one from §3.1 (`has_depth`, `depth_raw`, `depth_linear`, `fragment_depth_linear`, `has_normal`, `normal`, `has_motion`, `motion`, `has_color`, `color`, `world_position`, `screen_uv`, `SCENE_DEPTH_NONE`); Phase 3's `has_scene_depth`/`scene_depth_linear` remain as aliases (`water` still PASSes). `depth_raw` (NDC, 0 without prepass) was not in the table and was added because `world_position` and post-processing need it. The `world_position` fallback is the point on the pixel's ray at `SCENE_DEPTH_NONE` m along the view (the "far plane" of an infinite perspective is at infinity).
- **`has_color()` comes from the camera, not the material:** Bevy sets the `VIEW_TRANSMISSION_TEXTURE` def on **every** mesh pipeline of a camera with `ScreenSpaceTransmission` (`mesh.rs:501`, view key). Without `#[material(reads_scene_color)]` the material draws before the copy (opaque phase) and reads garbage; documented in `scene.wesl`.
- **`scene::math` lives in `prism_shader`** (the `bevy_prism::*` library, registered by `PrismShaderPlugin`), not in compat: it is pure (no `bevy_pbr`) and needs to exist in a compute-only app (`particles`, `prism_vfx`). Functions: `ndc_from_uv`, `uv_from_ndc`, `perspective_near(clip_from_view)` (an extra one: `near` comes from the kernel's `view`), `linear_depth(ndc_z, near)`, `world_position(world_from_clip, uv, ndc_z)`, `project(clip_from_world, p) -> (uv.x, uv.y, ndc_z)` and `DEPTH_NONE`. `scene.wesl` uses its `world_position`.
- **`#[material(reads_scene_color)]`:** a new boolean derive argument (`SurfaceMaterialInfo::reads_scene_color`; `reads_view_transmission_texture()` = transmission **or** it, also in `DynamicSurfaceMaterial`). The "derive warning" with `prepass = true` became a `warn!` in `add_surface_material` (a proc-macro cannot emit warnings on stable Rust). Dynamic `.mat.ron` does not have the option (no demo needs it).
- **Tests (`prism_material/tests/scene_material.rs`):** a hand-written probe (the derive does not let a material write `storage`) writes `scene` at the center of each 16×16 cell of 256×256; the CPU recasts the ray against the triangles of the scene's meshes. Result with depth + normal + motion: 256 cells, **depth 2.5e-5 m, position 2.6e-5 m, distance to the tangent plane 4.1e-5 m, normal 1.15e-3, motion 6e-7 uv, `screen_uv` 0, `fragment_depth_linear` 3e-7**. Tolerance deviations: (1) depth/position ≤ 1e-4 only in cells with |n·v| ≥ 0.5 (76 grazing ones are excluded): on the floor and the top of the wall, at ~8 m and |n·v| ≈ 0.17, the rasterizer's vertex snapping (1/512 px ≈ 4.5e-5 m) becomes ~1.2e-4 m along the ray; distance to the tangent plane ≤ 1e-4 holds in every cell. (2) Normal ≤ **2/1023** (one step of the prepass's `Rgb10a2`), not 1e-3: 0 is not even representable (512/1023 decodes to 9.78e-4). Motion: a background plane sliding within its own plane (x += 0.01 per frame) keeps the pixels covered and gives the expected `uv(P) − uv(P − Δ)`. Without prepass: flags 0 and all the fallbacks. `scene_color_water`: `Unlit` water with `reads_scene_color` shows the distorted spheres (exact golden, 0/255 on repeat); without `ScreenSpaceTransmission`, only the fallback tint (differs in 13 % of pixels). Kernel: `prism_shader/tests/lib_scene_math.rs` against glam, relative error 9.7e-6.
- **What remains in 0cz.3:** the post-processing backend (wave 3, with `PostProcessMaterial`), `particles::collide`/`prism_vfx` using `scene::math` (wave 5) and the `materials.md` §10 guide (wave 6). The bead stays open.

## Deviations (Wave 2)

Done on 2026-11-28 (commits ef42835..HEAD): prism-0cz.1 (lighting, `light@1`) and prism-0cz.2 (Toon, Foliage, Cloth), both closed. New beads (milestone v0.5.1, dependencies of prism-0cz.32): prism-0cz.37 (rect via representative point), prism-0cz.38 (lighting models via `.mat.ron`, untested).

**Gate** (versioned code only, as in wave 1; the author's `n_body*` files do not compile):
- fmt: `rustfmt --edition 2024 --check` on the versioned `crates/*.rs` (without the examples) and on the versioned examples with their `rustfmt.toml`: clean.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, with no feature, with `bevy_prism/debug` and with `bevy_prism/inspector` (+ `material_lab`); `cargo clippy -p prism_material --lib --tests --features area_lights`: clean.
- tests (`cargo test --workspace --lib --tests`): with no feature **75 suites, 360 tests**; with `bevy_prism/debug` **80, 371**; with `bevy_prism/inspector` **81, 372**; `--doc` **79**; `prism_material --features area_lights` **18 suites, 89** (with the `rect`/`full` case and `rect_radiance_approximation`). No SKIP, no failures; no existing golden changed. New: `light_custom` (2; 3 with `area_lights`), `surface_validation::custom_light_wrong_signature_is_reported`, `contract` (+2), `surface_instances_custom`, `inspector_custom` (feature `debug`), `shading_brdf`, `shading_models`, codegen/validation/model unit tests (+4) and two derive `compile_fail` tests.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, with no feature and with `inspector`: clean.
- Examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass` and `material_lab`; 640 for `grass` with `PRISM_INSPECTOR_CHECK=1`): with `--features inspector` the **12 from wave 1 + `shading_models` print PASS**; with no feature, the 11 + `shading_models`; `bench_raw_vs_prism` and `std_bench` exit 0. No "unresolved import". Screenshot: `docs/img/phase-5/shading_models.png`.
- Disk: 35 GB free at the start, 20 GB at the end (the tree with `area_light_luts` already existed from P5b).

### Lighting (prism-0cz.1)

- **Where the loop lives:** there is no separate `prism_gen/<name>_light.wesl` (§2.3). `templates/light.wesl.in` (P5b's `custom_lighting`) is inserted **inside** the generated fragment, via the `{{CUSTOM_LIGHTING}}` marker in a `{{#CUSTOM_LIGHT}}` section of `fragment.wesl.in` (with the loop's imports), and the calls via `{{LIGHT_FN}}`/`{{AMBIENT_FN}}` (full WESL paths). One more module per material would mean one more handle, one more asset waiting in `PendingTemplates` (0cz.31) and one more source of "unresolved import"; inlined, the instanced path got the loop with no changes (same template). `SurfaceTemplateSpec` gained `model: ShadingModel` and `ambient_hook` (detected from the AST like `vertex()`, and regenerated on hot reload when it changes).
- **`ShadingModel`** gained `Custom`, `Toon`, `Foliage`, `Cloth` (`custom_light()`, `builtin_module()`, `from_name()`); `opaque_render_method()` returns `Forward` for all four. Dynamic `.mat.ron` accepts the names (untested: prism-0cz.38).
- **Errors:** the derive rejects `features(..)` and also `render_method = Deferred` with the custom lighting models (the doc only asked for the former; the latter avoids a silently ignored `Deferred`). The `light()`/`ambient()` signature is checked by `codegen::validate::validate_light_functions` (code `prism::light`, `file:line` at the `fn`, "did you mean" if `light` is missing) through the same path as the bindings: `SurfaceDiagnostics`, log, `ShaderError` and the hot reload gate (`UserModuleLayout::validate`, which gained the `model` field).
- **`light_std`** gained `standard_diffuse` (it was not in §2.2): the diffuse part of `standard` (rect: `rect_light` with and without diffuse), needed to measure the rect approximation against LTC. The built-in shading models do not use `light_std` in `light()` (only in `ambient()`): the pure terms live in `bevy_prism::shading::brdf`.
- **C12 — decision:** opt-in **`area_lights`** feature in `bevy_prism` → `prism_material/area_lights` → `prism_bevy_compat/area_lights` → `bevy/area_light_luts` (compat remains the only crate that talks to the Bevy feature). Not a default: it enables the LTC LUTs in the binary and recompiles `bevy_internal`. Without it, the loop skips rects (`@if(AREA_LIGHT_LUTS)`), like `StandardMaterial`; the `rect` and `full` cases of `light_custom_equals_standard` only run with it (without it, a `spot_env` case runs instead). With it: **0/255 on base, spot, env, rect and full**; controls as in P5b (shadow ignored 0.85–1.76 % > 8; without `ambient()` 11.8–15.9 %; without rect 10.6–11.9 %).
- **Rect approximation (measured, §2.1 and R2):** `light()` with Lambert diffuse over the center-based `l.radiance` vs Bevy's exact diffuse (Lambert via LTC), with only the rect differing, on `SpheresRow` with the 1.6×0.8 `RectLight` at ~2.2 m: **max 24/255, mean 0.16/255, 1.26 % of pixels > 2, 0.26 % > 8** (the rect alone changes 9.5 % of pixels > 8). The error concentrates on the floor near the light, where the source stops being small. It stays as is in v0.5.0 (documented in `surface-contract.md` §7.1); the representative point goes to prism-0cz.37. The `rect_radiance_approximation` test requires mean < 1/255 and < 1 % > 8.
- **`AmbientInput` without `frag_coord` — decision: kept.** `standard_ambient` reconstructs the pixel center from `screen_uv` (0/255 on env and full); an extra contract field would only serve the helper, and the user already has `screen_uv`.
- **`light_ambient_user`:** with no lights (directional and point despawned), the spheres with a constant `ambient()` = ambient × exposure within 0.45/255 on the worst channel (11,444 pixels); with lights, the difference vs `ambient() = 0` is ambient × exposure on 22,042 channels (0 outside ±2/255) and nothing outside the spheres changes.
- **Instanced path:** `surface_instances_custom` (prism_instances): a `GpuInstances` of 5 spheres with `model = Custom` = 5 entities with `MeshTag`, **0/255** (directional and point shadows); a `Lit` control differs.
- **Inspector:** `SurfaceMaterialType::model` and `MaterialEntry::model` (`None` for `StandardMaterial`), a "model" row in the Materials panel. Test `inspector_custom` (`prism_inspector_core`, feature `debug`): zero direct light + constant ambient → the pixel inspector's `lit` = ambient × exposure within ≤ 1e-4 (it came from the custom loop), and the model shows up as `Custom`.
- **No change:** `debug` already recorded `lit` after `custom_lighting` (the template's `prism_lit = out.color`).

### Models (prism-0cz.2)

- **Modules:** `bevy_prism::shading::{brdf, toon, foliage, cloth}` (`prism_material/src/shading.rs`, registered by `PrismMaterialPlugin`). Parameters in `Surface.custom` per component, **0 = default** (table in `surface-contract.md` §7.5).
- **Toon without `fwidth`:** the band edge is a `smoothstep` over a fraction of the step (`w`, default 0.08), not `fwidth` (§2.4): `light()` runs inside the per-cluster loops, non-uniform control flow, where WGSL does not allow derivatives. The highlight uses the F0 color and the rim is a threshold on `1 − N·V ≥ 0.7`, only on the directional. The "2-level" `ambient()` is the ambient color seen from above, full or halved depending on whether the fragment's ambient luminance exceeds half of it (ambient has no absolute scale without exposure, which the contract does not expose).
- **Foliage:** wrap + translucency × `1/thickness` (`Surface.thickness`, 0 → 1) + GGX × strength; **Cloth:** Charlie sheen + Neubelt + Lambert, default sheen √base; the sheen term in `ambient()` is an approximation (irradiance of a white material × sheen color × 0.15 × (1 − roughness/2)), not an integral.
- **BRDF against the CPU** (`shading_brdf`): kernel with 64 directions (¼ with the light behind) × 2 surfaces (defaults and explicit parameters); max relative error **toon 6e-8, foliage 5.8e-5, cloth 1e-7** (≤ 1e-4); no sample landed within < 1e-3 of a Toon step. The kernel composes with `bevy_prism::light_std` in the import graph (via `ambient()`) without issues.
- **Goldens** (`prism_material/tests/golden/apple_m4_pro_metal/`): `shading_toon`, `shading_foliage`, `shading_cloth` (`SpheresRow`, directional + point with shadow) and `shading_toon_spot` (+ `SpotLight` with shadow, 0cz.1's "Toon with directional, point and spot shadows" acceptance), all `Tolerance::Exact` and 0/255 on re-run; each differs from `StandardMaterial` in 14.8–15.8 % of pixels > 8.
- **`shading_models` example:** five spheres with the same `surface()` (`assets/materials/shading/*.wesl`) and the models `Lit`, `Custom` (half-Lambert + `specular_ggx`), `Toon`, `Foliage`, `Cloth`. Script: modules loaded, the five models with different colors (smallest difference 0.086, Custom × Toon) and Toon with far fewer tones in a column of the sphere than Lit (58 vs 171). PASS with and without `inspector`.

### For wave 3 (post-processing)

Nothing from wave 2 blocks post-processing. `toon_scene` (wave 6) uses `model = Toon` with wave 3's `Outline`; if per-light banding turns out to be too much with several lights, question P3 (`resolve()`) comes back as v1.x.

## Deviations (Wave 3)

Done on 2026-11-28 (commits 4a0f17c..HEAD): prism-0cz.4 (`PostProcessMaterial`, closed) and prism-0cz.3's post-processing backend (the bead stays open: `particles::collide`/`prism_vfx` on top of `scene::math` belongs to wave 5 and the `materials.md` §10 guide to wave 6, with no bead of its own). New beads (milestone v0.5.1, dependencies of prism-0cz.32): prism-0cz.39 (`#[storage]`/GpuConsumer and validation of the user module in post-processing), prism-0cz.40 (ordering against Bevy's effect stack/DoF/AA), prism-0cz.41 (MSAA variant, decision P4).

**Gate** (versioned code only, as in waves 1–2; the author's `n_body*` files do not compile):
- fmt: `rustfmt --edition 2024 --check` on the versioned `crates/*.rs` (without the examples) and on the versioned examples with their `rustfmt.toml`: clean.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, with no feature, with `bevy_prism/debug` and with `bevy_prism/inspector` (+ `material_lab`); `cargo clippy -p prism_test --all-targets --features 2d`: clean.
- tests (`cargo test --workspace --lib --tests`): with no feature **76 suites, 372 tests**; with `bevy_prism/debug` **81, 383**; with `bevy_prism/inspector` **82, 384**; `--doc` **80**. No SKIP, no failures; no existing golden changed. New: `post_process` (8), `scene_material` (+2: `scene_post_probe_matches_cpu`, `scene_post_probe_fallbacks_without_reads`), `prism_material::post` unit tests (2) and a doctest.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, with no feature and with `inspector`: clean.
- Examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass` and `material_lab`; 640 for `grass` with `PRISM_INSPECTOR_CHECK=1`): with `--features inspector` the 13 from wave 2 + `post_effects` print PASS; with no feature, the 12 + `post_effects`; `bench_raw_vs_prism` and `std_bench` exit 0. No "unresolved import". Screenshot: `docs/img/phase-5/post_effects.png`.
- Disk: 20 GB free at the start, 25 GB at the end (nothing deleted).

### Executor (prism-0cz.4, `prism_bevy_compat::post`)

- **As in §3.3**, with these differences: `PrismPostStack` became a render world resource (`PostStacks`: view → the frame's effects), built in `PrepareBindGroups` by one system per type (`prepare_post::<T>`) and sorted in the executor; the executors are six instances of `post_executor::<CORE, STAGE>` (Core3d/Core2d × three stages). `@group(0)` is recreated per effect and per frame (like motion blur, without `PostProcessBindGroupCache`); `@group(1)` stays in the render world (`PreparedPost<T>`) and is only recreated when the component (or `PostWeight`) changes — or every frame if the effect has textures (the image may have been swapped). `AsBindGroupError::RetryNextUpdate` (image still loading) skips the effect for that frame.
- **Stages:** `Early` = `in_set(EarlyPostProcess)`; `BeforeTonemap` = `in_set(PostProcess).after(bloom).before(tonemapping)`; `AfterTonemap` = `in_set(PostProcess).after(tonemapping)` (`upscaling` already runs after the set). Ordering against Bevy's effect stack (`post_processing`: vignette, aberration, distortion) and `depth_of_field` is **not** guaranteed: both systems are `pub(crate)` in 0.20.1 and cannot be named (prism-0cz.40). The same goes for FXAA/SMAA/CAS in `AfterTonemap`.
- **`core`:** `#[post(core = "3d" | "2d" | "both")]` (`PostCore`; an unquoted `3d` is also accepted, which Rust reads as the integer 3 with a `d` suffix). `Core2d` always exists in `bevy_core_pipeline`, so `post_core2d` (a `Camera2d` with only the background color and a `both` effect) runs without the `2d` feature; the 2D effect in `sprite_game` is left for wave 4/6.
- **Weight and order — deviation from the §3.2 API:** `PostWeight`/`PostOrder` as camera components cannot distinguish two effects on the same camera (`post_order` needs different orders). What we ended up with: `#[weight]` (`f32`) and `#[order]` (`i32`) fields on the effect itself, `#[post(order = N)]` as the type's default, and the camera's `PostWeight(f32)` as a multiplier for all of its Prism effects. There is no `PostOrder`. The weight goes in the uniform (`params.post_weight`, reserved in the derive); weight ≤ 0 = the effect does not even enter the stack (no `post_process_write`, no pipeline).
- **`reads(..)` without the prepass, or with MSAA (P4):** the effect is skipped in `prepare`, with **one** `warn!` per (camera, effect, reason) — the message says what is missing (`NormalPrepass`, `Msaa ≠ Off`). Effects without `reads` run with MSAA (`post_process_write` reads the resolved texture).
- **Pipeline counter:** `PostPipelineCount` (main world, an `Arc<AtomicUsize>` updated in the render world's `Cleanup` by counting the `prism_post_*` labels in the `PipelineCache`): the example reads it without access to the render world.
- **Boundary:** new prefixes in `tests/boundary.rs`: `FullscreenShader`, `ViewPrepassTextures`, `tonemapping`, `ViewTarget`, `ViewUniforms`, `ViewUniformOffset`, `ViewDepthStencilTexture`, `bevy::render::globals` and `bevy::post_process::bloom::bloom`.

### Derive and registration (`prism_material::post`, `prism_macros::post_material`)

- **API:** `#[derive(PostProcessMaterial, Component, Clone)]` + `#[post(shader, name, stage, core, reads(..), order)]`, fields `#[param]`, `#[texture]` (with `Option` and `HAS_*`), `#[variant]`, `#[weight]`, `#[order]`; `app.add_post_process_material::<T>()`. The derive generates the `AsBindGroup` shadow struct (`params` uniform at binding 0, textures/samplers after it) and implements two traits: `prism_bevy_compat::post::PostEffect` (what the executor uses; it can be implemented by hand, like the `scene` probe) and `prism_material::post::PostProcessMaterial` (name, info, bindings of the generated module). `@group(1)` uses `constants::MATERIAL_BIND_GROUP` = 1 (pipeline def), so `generate_material_module` works unchanged.
- **Out of v0.5:** `#[storage]`/`#[storage_texture]` (derive error with the reason; GpuConsumer in the graph, §3.3) and validation of the user module against the generated layout — prism-0cz.39. Inspector and `.mat.ron` (P5) as decided.
- **`PostInput` gained `size`** (target size in pixels; Bevy's vignette uses the source's `textureDimensions`). The `bevy_prism::post` module also exposes `sample_source(uv)` and `load_source(p)` (the names `sample`/`load` were avoided as a precaution against WGSL reserved words).
- **Template:** `post.wesl.in` → `prism_gen/<name>_post.wesl` (stable handle by name); vertex = `FullscreenShader::to_vertex_state()`. With weight ≥ 1 it returns `post(in)` directly (no `mix`, so the vignette matches exactly); otherwise `mix(in.color, post(in), weight)`. Insertion waits for the user module to load (`PendingPostTemplates`, the same criterion as prism-0cz.31).

### `scene` on the post-processing backend (prism-0cz.3)

- `scene.wesl` gained the `PRISM_POST` def: with it the `bevy_pbr` imports go away and the functions read the `bevy_prism::post` bindings (`textureLoad` of depth/normal/motion at the pixel; `color(uv)` = the effect's source, `has_color()` always true; `fragment_depth_linear` = 0). Linear depth uses the computation from Bevy's `depth_ndc_to_view_z` with the post-processing `view` (perspective `−near/ndc`, orthographic via the matrix).
- **Test:** the Wave 1 probe as a hand-written post-processing effect (`PostProbe<const READS: bool>` with a writable `storage`; `add_post_templates` for the fragment), against the same CPU: **depth 2.5e-5 m, position 2.6e-5 m, plane 4.1e-5 m, normal 1.15e-3, motion 6e-7, `screen_uv` 0** — identical to the material backend. Without `reads`, the fallbacks (flags = color only, `color(in.uv)` = `in.color`).

### Tests and numbers

- `post_vignette_matches_bevy`: **0/255** (max 0, no differing pixel) against Bevy's `Vignette` (intensity 0.8, radius 0.6, smoothness 3, center (0.45, 0.55), sRGB color (0.1, 0, 0.2)). **Finding:** Bevy 0.20.1 sends the **sRGB** components of the vignette color to the shader (`color.to_srgba().to_vec4()` in `effect_stack/mod.rs`), not the linear ones; the test converts the same way.
- `post_outline_edges`: exact golden (0/255 on repeat), 2328 edge pixels on `SpheresRow` (depth + normal), 0 in the control, no pixel changed outside the edges; the variant without normals (`#[variant] use_normals`) gives fewer edges.
- `post_weight_zero`: `#[weight] = 0` and `PostWeight(0)` = no effect, 0/255; weight 0.5 falls between the two (max 54 and 80 vs 131 between 0 and 1).
- `post_order`: scale × 0.5 and add 0.25 in swapped orders differ in 100 % of pixels (max 38); each order has an exact golden; order tie = by name.
- `post_missing_prepass` and `post_msaa_skipped`: 0/255 against the camera without the effect and exactly one warning; `post_core2d`: scale 0.5 on a `Camera2d`; `post_params_no_new_pipeline`: `prism_post_vignette_user` still has 1 pipeline after changing parameters (in `PipelineSnapshot` and in `PostPipelineCount`).
- **`post_effects` example:** three `model = Toon` objects with `Outline` (`reads(depth, normal)`, `BeforeTonemap`) and a user vignette in `AfterTonemap`; the script captures without effects (`PostWeight(0)`) and with them, and animates thickness/intensity/radius for 50 frames. PASS: 2508 black pixels with the effects and 0 without, corner 0.23× and center 0.86× the luminance without effects, `prism_post_*` = 2 before and after the animation (+0).

### For wave 4 (2D)

Nothing blocks. The executor already runs in `Core2d` (`core = "2d" | "both"`); `sprite_game`'s 2D effect (§3.4) only needs a `PostProcessMaterial` without `reads` (the 2D camera has no prepass: with `reads`, warning and effect skipped). Wave 4 can replace `post_core2d` with a test on top of `render_preview_2d`.

## Deviations (Wave 4)

Done on 2026-11-28 (commits afcaef4..HEAD): prism-0cz.5 (`SurfaceMaterial2d`) and prism-0cz.6 (`SpriteSurface`), both closed. New beads (milestone v0.5.1, dependencies of prism-0cz.32): prism-0cz.45 (example scripts independent of the actual window size; `shading_models` failed the gate because of it), prism-0cz.42 (debug in 2D, decision P6), prism-0cz.43 (inspector and `.mat.ron`/dynamic 2D), prism-0cz.44 (`Varyings` in `vertex2d()`, `#[storage]`/`#[instance]`/globals on sprites, gate preview for the 2D hook, `@group(2)` in the validation messages).

**Gate** (versioned code only, as in waves 1–3; the author's `n_body*` files do not compile):
- fmt: `rustfmt --edition 2024 --check` on the versioned `crates/*.rs` (without the examples) and on the versioned examples with their `rustfmt.toml`: clean.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, with no feature, with `bevy_prism/debug`, with `bevy_prism/inspector` (+ `material_lab`) and with `bevy_prism/2d,prism_test/2d` (+ `material2d`): clean.
- tests (`cargo test --workspace --lib --tests`): with no feature **76 suites, 372 tests** (same as wave 3: everything new is `cfg(feature = "2d")`); with `bevy_prism/debug` **81 suites, 383**; with `bevy_prism/inspector` **82, 384**; with `bevy_prism/2d,prism_test/2d` **79, 387**; `--doc` **80** (with `bevy_prism/2d`: **83**). No SKIP, no failures; no existing golden changed (the 3D ones also run with the `2d` feature enabled). New: `material2d` (5), `sprite_surface` (2), unit tests for `prism_material::material2d` (3) and `prism_bevy_compat::material2d` (1), two doctests.
- `cargo tree -p bevy_prism -e normal,features`: `bevy_sprite_render` absent with no feature and with `debug`; present with `2d` and with `inspector` (the latter via `bevy_ui`/Feathers, as before: C9).
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, with no feature, with `inspector` and with `2d`: clean.
- Examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass` and `material_lab`; 640 for `grass` with `PRISM_INSPECTOR_CHECK=1`): midway through the gate the Mac window manager started opening windows at **864×957** logical instead of the requested 1200×640 (the offscreen image follows the window). With `--features inspector`: the 14 from wave 3 print PASS **except `shading_models`** (FAIL: the perspective camera crops the spheres at the ends and the script compares two spheres outside the image; environmental, no change to the 3D code — prism-0cz.45, v0.5.1), plus `material_lab` and `grass` with the inspector script; with no feature, the 13 from wave 3 except `shading_models`; `bench_raw_vs_prism` and `std_bench` exit 0. `material2d` PASS with `--features 2d` and with `2d,inspector` (the first PASS was at 1200×640; after the window change the script failed because the water sample fell outside the view, and the camera switched to `ScalingMode::AutoMin` 1200×640: PASS at 864×957 too). No "unresolved import" in any log. Screenshot: `docs/img/phase-5/material2d.png`.
- Disk: 25 GB free at the start; the `bevy_internal` tree with `bevy_sprite_render` (tests and examples with `2d`) brought free space down to 9.1 GB, and `target/debug/examples` was deleted twice during the gate (back to 16 GB).

### Features and boundary

- **`2d`** in `bevy_prism` → `prism_material/2d` → `prism_bevy_compat/2d` → `bevy/bevy_sprite` + `bevy/bevy_sprite_render` (compat remains the only crate that enables Bevy features). `prism_material`'s 2D tests also require `prism_test`'s preview (`--features 2d,prism_test/2d`): a feature cannot enable a dev-dependency's feature.
- **Boundary:** `bevy::sprite_render::{Material2d, Material2dKey, Material2dPipeline, Material2dPlugin, MaterialExtension2d, AlphaMode2d, SpriteMaterialPlugin}` and `bevy::core_pipeline::core_2d::Opaque2d` only in compat; `bevy_sprite_render::` was added to `FORBIDDEN_WESL` (the WESL that imports it — `templates/{vertex2d,fragment2d,sprite}.wesl.in` and `sprite.wesl` — lives in compat). `Sprite`, `SpriteMaterial`, `Mesh2d`, `MeshMaterial2d` and `Camera2d` remain unrestricted.

### `SurfaceMaterial2d` (prism-0cz.5)

- **As in §4.1–4.2**, with a direct `impl Material2d`. Modules: `prism_bevy_compat::material2d` (re-exports, `templates2d`, `alpha_mode_flags`, `opaque_2d_batches`) and `prism_material::material2d` (contract `bevy_prism::surface2d@1`, `SurfaceMaterial2dInfo`, `Template2dSpec`, registration). Generated shaders: `prism_gen/<name>_vertex2d.wesl` and `_fragment2d.wesl` (their own stable handles, distinct from the 3D ones).
- **`#[material2d(..)]`:** `shader`, `name`, `blend = Opaque | Masked(c) | AlphaBlend` (any other mode is a derive error; a `#[blend]` with another mode becomes `AlphaMode2d::Blend` at runtime), `depth_bias` (= `Material2d::depth_bias`), `globals(..)`, `specialize`, `contract = 1`. `model`, `cull`, `features`, `prepass` etc. are errors with the reason (no lighting, prepass or shadows).
- **Alpha:** the uniform carries `flags` (mode in bits 0–1: opaque, mask, blend) and `alpha_cutoff`; the template sets `alpha = 1` for opaque and discards below the cutoff with `MAY_DISCARD` (the def Bevy enables for `Mask`), like `color_material.wesl`.
- **Vertex always generated:** `vertex2d.wesl.in` is the vertex shader of Bevy's `mesh2d.wesl` with the optional hook `fn vertex2d(in: Vertex2dInput) -> Vertex2dOut` (detected by a text scan, regenerated on hot reload by `sync_2d_hooks`). `Vertex2dOut` has `world_position: vec3` (z = order) and `uv`; vertex color does not go through the hook. **No `Varyings`** in v0.5 (prism-0cz.44).
- **`Surface2dInput.instance_index` = 0** (the user's instance index, as in 3D without `GpuInstances`); `tag` comes from `mesh2d::functions::get_tag`, so `#[instance]` works through `MeshTag` with no change to `instance_array`.
- **`#[storage(read)]` and `#[texture]` over `GpuTexture`** become consumers in the graph (stage `AfterPrepass`: 2D has no prepass): the body of `sync_material_consumers` became `consumer::sync_consumers`, shared. `#[storage_texture]` in 2D is an error (left for when someone asks).
- **MatFields:** generated (as in 3D), but the 2D types do not go into `SurfaceMaterialTypes` nor into `prism_asset` (prism-0cz.43). Validation of the user module's bindings: the same as 3D (`SurfaceValidation`); the hand-written binding message mentions `@group(3)` (prism-0cz.44).
- **Labels:** `prism_material_<name>_2d` (the inspector's `owner_of_label` already strips the suffix).
- **"unresolved import" at startup:** besides the user module (prism-0cz.31), the 2D templates wait for the Bevy modules they import (`REQUIRED_2D_MODULES`/`REQUIRED_SPRITE_MODULES` in compat): `bevy_sprite_render::mesh2d::bindings` is only loaded by the `AssetServer` in `RenderStartup` (`load_mesh2d_bindings`), and inserting the template earlier logged the warning. The tests check the log (no warning).
- **Tests (`prism_material/tests/material2d.rs`, 2D preview):** `material2d_matches_color_material` — a fixed-color `surface2d()` = `ColorMaterial` with the same color, **0/255** (the §4.4 "golden" criterion also became a differential test against Bevy); `material2d_golden` — a row of plain/`STRIPES` variant/`HAS_PATTERN` texture, exact golden and 0/255 on repeat, each variation changes ≥ 400 pixels and the plain one none; `material2d_instance` — 3 quads, one asset, `#[instance]` = 3 assets with the colors (0/255), **1 draw** in `Opaque2d` vs 3 with three assets; `material2d_blend` — alpha = uv.x: fully opaque, `Masked(0.5)` cuts exactly in the middle, `AlphaBlend` as a gradient (exact golden); `material2d_vertex_hook` — `vertex2d()` offsetting by (16, −8) = the quad moved by `Transform`, 0/255.
- **`render_preview_2d_probe`** was added to `prism_test::preview2d` (like the 3D `render_preview_probe`) to read the render world with the scene built.

### `SpriteSurface` (prism-0cz.6)

- **As in §4.3:** `impl MaterialExtension2d` with the uniform at binding **100** and textures from 101 on; `add_sprite_surface::<M>()` = `SpriteMaterialPlugin::<M>` + Prism registration; `bevy_prism::sprite` (`SpriteInput { uv, world_position, frag_coord, screen_uv, instance_index, time }`, `sprite_texture`, `sprite_texture_at(in, uv)` — an extra one —, `sprite_final`). The vertex shader is Bevy's sprite one; the generated fragment is `prism_gen/<name>_sprite.wesl`; label `prism_material_<name>_sprite`.
- **The key (`AsBindGroup::Data`) must be `Copy` and `Reflect`:** `ExtendedMaterial2d`'s `CombinedBindGroupData` is `repr(C, packed)` (`Clone`/`Hash`/`Eq` derives on a packed struct require `Copy`), and Bevy's `SpriteMaterialExtension<M>` derives `Reflect` with `M::Data` as a field. The derive generates `#[derive(Clone, Copy, .., Reflect)] #[reflect(opaque, Clone)]`; a sprite's `#[variant]`s must be `Copy`. `add_sprite_surface` requires `SpriteMaterialPlugin<M>: Plugin` in the `where` clause (Bevy's bound mentions the private type `SpriteExt<M>`). Spike P5 (b) did not see this because its key was `()`.
- **Fields:** only `#[param]`, `#[texture]` and `#[variant]` (with no `#[param]` at all, the uniform gets a `_prism_pad: u32`); `#[instance]`, `#[storage]`, `#[blend]` and globals are derive errors (prism-0cz.44). No `MatFields` (prism-0cz.43).
- **Tests (`prism_material/tests/sprite_surface.rs`):** `sprite_dissolve` (noise = 16×1 horizontal gradient): threshold 0 = the `Sprite` without a material (**0/255**), threshold 1.01 = background only (0/255), 0.5 = exact golden with exactly the left half cut away (2048 pixels, the others equal to the sprite), the `GLOW` variant (another pipeline) paints the cut band; `sprite_atlas_flip`: `sprite_final(in, sprite_texture(in))` with the 2×2 atlas, `flip_x` and tint = Bevy's `Sprite`, **0/255**.

### `material2d` example

A `Water2d` background (repeatable 128×128 procedural noise, `in.time`, `FOAM` variant), five `Tile2d` tiles (**one** asset, colors via `Tile2dInstance`, corners via `Masked(0.5)`), a `Glass2d` pane (`AlphaBlend`, `vertex2d()` swaying; still under the script) and three gem `Sprite`s + `SpriteMaterial<Dissolve>` (one with `flip_x`). Camera with `ScalingMode::AutoMin` 1200×640 (the offscreen target has the window's physical size, which the window manager may change). Script: capture at frame 60, sprite 0 dissolves up to 0.5 at 70, capture at 130. PASS: water changes 0.12 between captures (0.03 at 864×957); tiles outside the glass with error 0.004 against `#[instance]` (1 material asset); 69 % of sprite 0's box changed; sprite 2's center changed 0.

### For wave 5 (VFX and quarantine)

Nothing from wave 4 blocks. `sprite_game` (wave 6) uses `SurfaceMaterial2d` + `SpriteSurface` as they are; if it wants `#[instance]` or a per-sprite flash without one asset per sprite, that is prism-0cz.44. Quarantine (prism-0cz.23) attributes by label: the 2D pipelines already have `prism_material_<name>_2d`/`_sprite`.

## Deviations (Wave 5)

Done on 2026-11-28 (commits 66f46ca..HEAD): prism-0cz.45 (window-independent scripts), prism-0cz.10 (`prism_vfx` v1) with the rest of prism-0cz.3 (`particles`/`prism_vfx` on top of `scene::math`) and prism-0cz.23 (material quarantine). New beads: see "What remains" below.

**Gate** (versioned code only, as in waves 1–4; the author's `n_body*` files do not compile):
- fmt: `rustfmt --edition 2024 --check` on the versioned `crates/*.rs` (without the examples) and on the versioned examples with their `rustfmt.toml`: clean.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, with no feature, with `bevy_prism/debug`, with `bevy_prism/inspector` (+ `material_lab`) and with `bevy_prism/2d,prism_test/2d` (+ `material2d`): clean.
- tests (`cargo test --workspace --lib --tests`): with no feature **79 suites, 383 tests** (wave 4: 76, 372); with `bevy_prism/debug` **84, 394**; with `bevy_prism/inspector` **85, 395**; with `bevy_prism/2d,prism_test/2d` **82, 398**; `--doc` **81**. No SKIP, no failures; no existing golden changed. New: `prism_vfx` `vfx` (6: `vfx_spawn_count`, `vfx_burst_death`, `vfx_sub_emitter`, `vfx_sort`, `vfx_collide_depth`, `vfx_collide_control`) and `boundary` (3), `material_quarantine`, `error_material::tests::label_owner`.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, with no feature, with `inspector` and with `2d`: clean.
- Examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass` and `material_lab`; 640 for `grass` with `PRISM_INSPECTOR_CHECK=1`), with the window opened at **864×957** by the window manager: with `--features inspector` the **15 from wave 4 + `vfx` print PASS** (`shading_models` passes again; `grass` with the inspector script, `material_lab`), with no feature the 14 + `vfx`, `material2d` PASS with `--features 2d`; `bench_raw_vs_prism` and `std_bench` exit 0. No "unresolved import". Screenshot: `docs/img/phase-5/vfx.png`.
- Disk: 16 GB free at the start; `target/debug/examples` was deleted once (7.5 GB → 15 GB).

### Window-independent scripts (prism-0cz.45)

- **Cause:** the offscreen capture image followed the **window**'s physical size; with the Mac on its built-in screen only, the window manager opens 864×957 instead of 1200×640, the perspective camera (vertical fov) crops the spheres at the ends of `shading_models`, and the script compares two spheres outside the image.
- **Fix in `PrismExamplePlugin`, not in the scripts:** the offscreen image has the size **requested** by the example (`WindowPlugin::primary_window.resolution`, read in `finish`) × the window's scale factor (`offscreen_size`); with no request, the window's size as before. The scripts always see the scene they were written to see (by pixel or via `world_to_capture`), on any screen. The window presentation shows the whole image at its own aspect ratio (quad `aspect × 1` and `ScalingMode::AutoMin`, black bars; with the inspector the `ImageNode` stretches, cosmetic only). `PRISM_SCREENSHOT` comes out at the requested size (with `PRISM_SCALE_FACTOR=1`, 1200×640). The output prints `captures: offscreen image WxH px`.
- **`grass`:** the split screen used the window size for the viewports; now each camera splits its own target (`physical_target_size`). `material2d` keeps wave 4's `ScalingMode::AutoMin` (no effect now under the script).

### `prism_vfx` v1 (prism-0cz.10)

- **API as in §5.2**, with these differences:
  - `VfxRender::billboard(material)` instead of `VfxRender::Billboard { material }` (the material is generic: a `SurfaceMaterial` that implements **`VfxMaterial`** — `set_instances(GpuBuffer<InstanceTransform>)`, called when the effect creates the buffers — and reads the instances from a `#[storage(read)]`). One material asset **per effect**. `vertex()` uses `bevy_prism::vfx::draw::billboard(in, inst)`; the particle color is read in `surface()` through the instance (`<material>::instances[in.instance_index].color`): the quad has no color attribute and the `VertexOut` vertex color does not reach the fragment.
  - For the billboard, `bevy_prism::scene` (compat, prism-0cz.3) gained `camera_position()`, `camera_right()`, `camera_up()`, `camera_forward()` (both backends): `VertexInput` does not have the view.
  - Collision does not call user code: `collide = Depth` in `#[vfx]` selects the kernel; the response belongs to the effect, `ParticleEffect::collision(VfxCollision { bounce, friction, thickness, floor })` (`bounce` is not a `#[param]`). `floor: Some(y)` reproduces Phase 2 `particles`' policy: below the floor where depth sees nothing, it dies; `ParticleEffectStats::tunnel` counts those that ended up below the visible floor.
  - `ParticleEffect` is a single component (the effect type comes from the `Handle<M>`; `add_vfx_module::<M>()` registers the type's systems); `.burst(n)`, `.spawn_rate(r)`, `.on_death_of(parent, n)`, `.sort(..)`, `.with_stats()` (CPU counters: `ParticleEffectStats { alive, inversions, tunnel, born, deaths }`), `.seed(..)`; `VfxRuntime::spawned_until(frame)` (requested spawns, for checking counts).
  - `bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, random3, random_direction, random_in_sphere, hash_seed, life01}`; `Particle` is an `alias` of `bevy_prism::vfx::types::Particle` (the `GpuType` registers the `types` module). `SpawnInput` has `particle` (default), `index`, `seed`, `time`, `dt`, `origin`, `world_from_local`, `from_event`, `parent`. `prism_vfx` integrates `pos += vel * dt`, ages and kills (`age >= life`) **after** `update()`.
- **Per frame** (recorded by a single system in `PreUpdate`, all phases of all effects in order): `vfx_begin` (one thread: counters) → spawns (`frame.spawn_n` from rate × dt + burst, into the slots of a **dead list on the GPU**) → `update` (rebuilds the list with one global `atomicAdd` per workgroup; writes death events if the effect has children) → per-event spawns of the children (`ArgsFromCount` over the parent's counter + indirect dispatch; **in the same frame**, not the next) → per camera (`AfterPrepass`) collision/key → `Compact` → `vfx_split` → `RadixSort` → `ArgsFromCount` → `vfx_gather` → `GpuInstances::indirect_at` + `InstancedMaterial`. The simulation is **one** kernel per type (`VfxSim<M>`, `Kernel` implemented by hand, phase in a uniform), with the `prism_generated::<effect>` bindings module (what the user module imports for `params`); the generated shader (`prism_gen/vfx_<effect>.wesl`) goes into `Assets<Shader>` with a stable handle like the material templates (under `embedded://` the user module's `package::` resolves to the wrong package). With no camera that needs it (no collision and no sorting), `Compact` gathers the alive indices directly (no keys) and everything runs in `FrameStart`.
- **Performance (criterion ≤ +10 %):** the particle lives in **two buffers** (`ParticleCore` 32 B: pos/age/vel/life, what collision and sorting read; `ParticleLook`: color, size, custom, which `update` only writes if the user changed it — bit comparison). With the 80 B `Particle` in a single buffer, `particles` took 4.25 ms. `PRISM_GPU_TIMINGS=1`, `PRISM_EXIT_AFTER=600`, same machine and window: **v0.4.0 3.62–3.66 ms, Wave 5 3.68 ms** (+0.5–1.7 %), with alive 526k..1045k (v0.4.0: 545k..1046k; rate 400,000/s). Per node: `update` 0.65 ms vs `simulate` 0.63; collision 0.37 vs 0.34; `gather` 0.87 vs 0.49 (reads two buffers); `sort/scatter` 1.29 vs 1.29; v0.4.0's three `Sum`s + `stats` became a single `vfx_stats` at 0.06 ms.
- **`particles` rewritten:** 166 lines (≤ 178). Same checks, minus one: "alive below the floor ≤ N/1000" (informational in Phase 2, it also counted off-screen ones) was removed; what remains is 0 inversions, `tunnel ≤ 10` per frame (measured 0) and plausible alive counts. It gained `ExampleCaptureCamera` (offscreen capture). The old shaders (`assets/shaders/particles/*`) were deleted; the `advanced-compute.md` guide still mentions them (wave 6).
- **`vfx` example:** rockets (`Rocket`) with a sub-emitter of 160 sparks (`Burst`, `collide = Depth`) and a spark grinder (`Sparks`) against three blocks. Script: 0 inversions, 0 tunnel, alive sparks up to ~9400, **explosion spawns = 160 × rocket deaths** (accumulated `born`/`deaths` counters, read from the same frame). Screenshot: `docs/img/phase-5/vfx.png` (1200×640).
- **Tests (`crates/prism_vfx/tests/vfx.rs`, fixed dt 1/60):** `vfx_spawn_count` (600/s: alive = requested up to the frame read, ±10, over 120 reads); `vfx_burst_death` (500 → 0 on the frame where `age ≥ life`; a second burst of the full capacity fits: the slots went back to the list); `vfx_sub_emitter` (100 deaths → exactly 300 children, in the death frame or the next; `deaths = 100`, `born = 300`); `vfx_sort` (0 inversions over ~80 reads and the drawn list read back in non-increasing depth); `vfx_collide_depth` (rain over the floor with `DepthPrepass` + `NormalPrepass`: 0 tunnel, 0 alive below the floor) and the control `vfx_collide_control` (no collision, 79 % below).
- **Boundary:** `prism_vfx/tests/boundary.rs` — neither `Cargo.toml` nor the code mention `prism_bevy_compat`, and the crate's WESL does not import `bevy_pbr`/`bevy_core_pipeline`/`bevy_sprite_render`. No public API gap needed a shortcut (R6).
- **`vfx` feature** in `bevy_prism`, default (P8): `bevy_prism::vfx`, `PrismVfxPlugin` in `PrismPlugins` and the prelude.
- **v1 limits:** the simulation uses 8 storage buffers (WebGPU's default limit); sorting and collision assume a single camera (the steps after the per-camera kernel run once); children spawned from events enter the draw on the next frame when the effect has no per-camera kernel.

### `scene::math` in `particles` and `prism_vfx` (prism-0cz.3)

`prism_vfx`'s collision (`collide.wesl`) uses `bevy_prism::scene::math::{uv_from_ndc, linear_depth, perspective_near}` with the `view` and `depth` from `#[view]`; `particles` uses `prism_vfx`. With that, only the `materials.md` §10 guide remains from the bead (wave 6, together with prism-0cz.13).

### Material quarantine (prism-0cz.23)

- **Where:** `prism_material::error_material` (`prism_gpu`'s handler already attributed and returned `Ignore` since Phase 4; unchanged). Per type (`add_surface_material::<M>()`), a system reads new errors from the `GpuErrorLog` marked `quarantined` whose owner is a label of `M` (`prism_material_<name>_{main,prepass,deferred,instanced_*,2d,sprite}`, `owns_label`) and swaps the entities' `MeshMaterial3d<M>` for the **`ErrorMaterial`** (an unlit `StandardMaterial` with an 8×8 magenta/black checkerboard, nearest) + `MaterialQuarantine { owner, material }`. The swap is done directly in `Update` (not via `prism_asset`'s `MaterialSwaps`, which `prism_material` does not know about). It reverts on `Modified` of the material asset or of the user's WESL module, or with the `RestoreQuarantined` message (`InspectorCommand::RestoreMaterials`, **Restore** button in the Errors panel for a quarantined material error). If the error persists, the quarantine comes back.
- **C10 measured:** the pipeline with an extra color target that the fragment does not write is **accepted** at creation; the error comes at the draw's `set_pipeline` ("Render pipeline targets are incompatible with render pass … RenderPipeline with 'prism_material_broken_target_main' label …") — with the label, so source (1) from §5.6 is enough and the fallback plan (`Err` state) was not needed.
- **Test `material_quarantine`** (`prism_inspector_core`): two entities in the checkerboard, GPU `ErrorEntry` with owner `material broken_target` in quarantine, 30 frames without leaving it and with no new errors; **the fix is editing the material** (`#[variant] broken = false`, which changes the key and re-specializes), not the module: the error is in the Rust `specialize`, which a WESL hot reload does not change. Then, broken again → quarantine again → the inspector's "Restore" brings the material back. Phase 4's `gpu_error_attribution` still PASSes.
- **Out:** the instanced path (`InstancedMaterial`), 2D, sprite and post-processing do not swap materials yet (the labels are recognized, but there is no swap) — bead in v0.5.1. The "user module `Modified`" path has no test.

### What remains (beads)

- **prism-0cz.46** (v0.5.1): quarantine on the instanced path, 2D, sprite and post-processing; test for the "user module modified" path.
- **prism-0cz.47** (v0.5.1): `prism_vfx` with multiple cameras (per-view ordering) and a ready-made billboard material / instance color without going through `surface()`; user particle layout (P7) is left for v2.
- **prism-0cz.48** (v0.5.0, blocks prism-0cz.13): guides — `advanced-compute.md` mentions `particles`' deleted shaders; `vfx.md`; `materials.md` §10 (the rest of prism-0cz.3, closed).

### For wave 6 (demos and milestone)

Nothing blocks. The `vfx` demo (prism-0cz.12) already exists as an example with a script (fireworks with sub-emitter + sparks with collision); wave 6 can polish the scene and reuse the script. `toon_scene` and `sprite_game` use what waves 2–4 delivered; the scripts should use the requested window size (`PrismExamplePlugin` takes care of the offscreen image).

## Deviations (Wave 6 and v0.5.0)

Done on 2026-11-28 (commits b520d2e..HEAD): prism-0cz.12 (the three demos) and prism-0cz.48 (guides, with the `materials.md` §10 that remained from prism-0cz.3), both closed; CHANGELOG `[0.5.0]`, README and screenshots. Milestone prism-0cz.13 is ready (all dependencies closed); the local tag `v0.5.0` is the author's. New bead: prism-0cz.49 (`resolve()` in `light@1.x`, milestone v0.5.1).

**Gate** (versioned code only, as in waves 1–5; the author's `n_body*` files do not compile):
- fmt: `rustfmt --edition 2024 --check` on the versioned `crates/*.rs` (without the examples) and on the versioned examples with their `rustfmt.toml`: clean.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, with no feature, with `bevy_prism/debug`, with `bevy_prism/inspector` (+ `material_lab`) and with `bevy_prism/2d,prism_test/2d` (+ `material2d`, `sprite_game`): clean.
- tests (`cargo test --workspace --lib --tests`): with no feature **79 suites, 383 tests**; with `bevy_prism/debug` **84, 394**; with `bevy_prism/inspector` **85, 395**; with `bevy_prism/2d,prism_test/2d` **82, 398** (same as wave 5: wave 6 did not touch the crates); `--doc` **81** (with `bevy_prism/2d`: **84**). No SKIP, no failures; no golden changed. (Careful when running the gate: `BEVY_ASSET_ROOT` exported for the examples breaks `prism_asset`'s tests, which read their own assets; set it only for the examples.)
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, with no feature, with `inspector` and with `2d`: clean.
- Examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass` and `material_lab`; 640 for `grass` with `PRISM_INSPECTOR_CHECK=1`): with `--features inspector` the **15 that self-check since wave 5 + `toon_scene` (16) print PASS** (`boids`, `fluid`, `game_of_life`, `grass` and the inspector script, `headless_sum`, `instances`, `particles`, `post_effects`, `readback_bench`, `rock`, `shading_models`, `surface_basic`, `vfx`, `water`, `material_lab`); with no feature, the same minus `material_lab`; with `--features 2d`, `material2d` and `sprite_game` PASS; `bench_raw_vs_prism` and `std_bench` exit 0. No "unresolved import" in any log.
- Disk: 10 GB free at the start (`target/debug` at 69 GB); `target/debug/examples` was deleted three times during the gate (6/6/5 GB → 9 GB); 9.5 GB at the end.

### Demo `toon_scene` (prism-0cz.12)

- **Scene:** three characters (spherical body and head, striped hat, nose) and two objects (torus, cube), all `model = Toon` (`ToonPaint`, `assets/materials/toon_scene.wesl`, 3 bands in `Surface.custom.x`); `StandardMaterial` floor; directional and point with shadow; `Outline` and the user vignette with the same `assets/post/{outline,vignette}.wesl` as `post_effects`. Outside the script the characters sway and the point light circles the scene; Space toggles post-processing (`PostWeight`).
- **Black vignette**, not `post_effects`' color: in `AfterTonemap` the vignette color is blended into the output, and a linear (0.05, 0.02, 0.08) lightened the outline near the edges up to ~0.1 in sRGB, which confused the black-pixel count.
- **Script:** capture with only the directional, without post-processing (frame 50; the point light starts off under the script); turn on the point light; capture without post-processing (90, the control); turn on post-processing; capture with it (140). The silhouettes are those of the six spheres (bodies and heads) projected with `world_to_capture`. PASS: **smallest ratio of black pixels in the silhouette ring / perimeter 2.7** with post-processing and **0 black pixels** without it; luminance histogram peaks within 0.8 r of each body: **[4, 4, 4] with only the directional** (criterion: 2 ≤ peaks ≤ bands + 2 = 5) and **[5, 6, 6] with both lights** (reported only).
- **Per-light banding (P3) — deviation from the criterion:** §7 asks for ≤ bands + 2 peaks "on the toon objects"; with directional and point it gives 5–6, because `Toon` quantizes per light and the bands of the two add up (with the point light's attenuation varying within a band). As decided in P3, `light@1` did not change: the script requires the limit under one light (what the contract guarantees) and reports the two-light case; `resolve()` after the sum became **prism-0cz.49** (v0.5.1). The `lighting.md` guide documents the effect.
- Screenshot: `docs/img/phase-5/toon_scene.png` (1200×640, frame 200, both lights and post-processing).

### Demo `sprite_game` (prism-0cz.12, feature `2d`)

- **Scene:** `Camera2d` (`ScalingMode::AutoMin` 1200×640, `Msaa::Off`); five enemies with original art — a one-eyed jellyfish (domed bell, eye with pupil, three wavy tentacles), drawn via SDF into a 96×72 texture with smoothed alpha (tinted `Sprite` + `SpriteMaterial<EnemySkin>`, one asset per enemy: independent flash and dissolve); the player (a crescent glider, also via SDF, 88×48) and the shots are plain `Sprite`s; `Sky2d` sky (`SurfaceMaterial2d` without a texture: gradient, descending bands and three layers of hashed stars, animated by `in.time`); 2D post-processing `Crt` (`core = "2d"`, `AfterTonemap`, **no `reads`**: 2 px scanlines at 0.7 and a tint). Outside the script the player shoots, each enemy dies after three hits and respawns.
- **Script without shots** (deterministic): the script lands the hits on enemy 0 at frames 70, 80 and 90; under the script flash and dissolve count in frames (dissolve from 0 to 1.05 over 40 frames). Screenshots: 60 (before), 71 (flash), 140 (dissolve finished), 152 (`PostWeight(0)`). PASS: **19,013 pixels of enemy 0 (magenta tint) → 0** in 40 frames, the neighbor 19,013 → 19,163; **18,275 white pixels** in the box on the hit; the sky changes 0.019 in a region without sprites; dark/bright line luminance ratio **0.83–0.84 with post-processing and 1.00 without**.
- **R5 (cost of `SpriteExt<M>`):** Bevy's type is private and was not counted; the script reports the user's assets (5 `EnemySkin`). The behavior is documented in `2d.md`; a single asset per type, with `#[instance]` on sprites, remains in prism-0cz.44.
- **Original art (after v0.5.0):** the enemies were an almost faithful copy of the "crab" alien from a classic arcade game, and the ship followed the same style; they were replaced by the jellyfish and glider above, with no resemblance to characters from existing games. The mechanics and the script thresholds did not change.
- Screenshot: `docs/img/phase-5/sprite_game.png` (1200×640, downscaled from the 2400×1280 offscreen image; `PRISM_EXIT_AFTER=112`: enemy 0 mid-dissolve, with the edge glowing; the script has not finished at that frame, so that run prints FAIL "waiting for screenshots" — it only serves for the image).

### Demo `vfx` (prism-0cz.12)

- Wave 5's example already had the requested scene (rockets with sub-emitter and sparks with collision). The script now covers all of §5.3: besides ordering (0 inversions), collision (0 tunnel) and sub-emitter (spawns = 160 × deaths), **spawned = requested** for both rate-based emitters (`ParticleEffectStats::born` against `VfxRuntime::spawned_until(frame)`, the "rate × time" of `vfx_spawn_count`) and **alive rockets = spawned − dead** (each rocket dies at the end of its life, `vfx_burst_death` on a continuous emitter). PASS: 196 reads, error 0 over 392 checks, conservation always exact. Wave 5's `vfx.png` screenshot still applies.

### Guides (prism-0cz.48)

- New: `docs/guide/lighting.md` (`model = Custom`, `LightInput`/`AmbientInput`, `light_std`, built-in shading models, per-light banding, restrictions), `post-processing.md` (`PostProcessMaterial`, attributes, `reads` and MSAA, 2D post-processing), `2d.md` (`SurfaceMaterial2d`, `#[instance]`, `vertex2d()`, `SpriteSurface`) and `vfx.md` (`prism_vfx`: module, spawns and sub-emitters, collision, drawing with `VfxMaterial`, counters, cost, limits).
- `materials.md` §10 rewritten for the full `bevy_prism::scene` (function table, requirements, `reads_scene_color`, `scene::math`); §5 lists the new models; links to the Phase 5 guides.
- `advanced-compute.md`: the code samples no longer mention `shaders/particles/{collide.wesl,draw.wgsl}` (deleted in wave 5); collision points to `crates/prism_vfx/src/wesl/collide.wesl` and the particles guide.

### Milestone rule

- **Deviations from waves 1–6 → beads** (all with a milestone): wave 1 prism-0cz.36; wave 2 prism-0cz.37, .38; wave 3 prism-0cz.39, .40, .41; wave 4 prism-0cz.42, .43, .44 (and .45, closed in wave 5); wave 5 prism-0cz.46, .47 (and .48, closed here); wave 6 prism-0cz.49. All are dependencies of prism-0cz.32 (v0.5.1).
- **Milestone v0.5.1 (prism-0cz.32), revised:** 0cz.15, .16, .19, .20, .21, .22, .24, .25, .27, .30, .36, .37, .38, .39, .40, .41, .42, .43, .44, .46, .47, .49, prism-aov.43, prism-sjr.27, prism-sjr.28.
- **Milestone v0.5.2 (prism-0cz.33), revised with no change:** 0cz.7, .8, .9, .11, .14 (and depends on 0cz.32).
- Every open bead in the prism-0cz epic is in one of the three milestones. The Cross-cutting epic (prism-3xc: .4, .5, .9, .10, .11, .13, prism-aov.46) was reviewed and nothing changes.

## Deviations (closing session, v0.5.0)

Done on 2026-11-28/29 (commits 142af64..HEAD): the four bugs that blocked prism-0cz.13, all closed — prism-0cz.54 (Buffers panel crash), prism-0cz.53 (panels do not scroll), prism-0cz.52 (windows not resizable) and prism-0cz.51 (scripts that depend on the frame rate). New bead: prism-0cz.55 (v0.5.1). The tag `v0.5.0` is still the author's.

### Buffers panel crash (prism-0cz.54)

- **Cause:** `MaterialGlobals` buffers (`prism_globals_*`) were created with `STORAGE | COPY_DST`; the readback encoded `copy_buffer_to_buffer` from them, and the validation error makes Bevy 0.20 quit the app.
- **Fix, two layers:** globals buffers now also have `COPY_SRC`. (Audit: `GpuBuffer`'s default usage, the debug buffer, `GpuComponentArrayBuffer`'s default and the `prism_vfx` buffers — built with `GpuAssets` — already had it; a user who overrides `GpuBufferDesc::usage` can still drop it.) Prism's readback (`copy_readbacks`) checks `gpu.buffer.usage()` before encoding: without `COPY_SRC` it encodes nothing, logs one warning per request and the next extract inserts `prism_gpu::ReadbackError::NoCopySrc` on the request entity (`CpuMirror`, `GpuBytesMirror` or `GpuRead`). The Buffers panel (`BufferView::error`) and the thread inspector (`ThreadBinding::error`) show "not readable (no COPY_SRC)". `ReadbackError` is `#[non_exhaustive]`.
- **Not covered:** the opt-in `ReadbackBackend::Bevy` path (Bevy's `Readback`) has no guard → prism-0cz.55. The inspector never uses it.
- **Tests:** `prism_inspector_core/tests/buffers_readback.rs` (globals values read; a buffer without `COPY_SRC` reports the error, 30 frames with no `AppExit` and no "Caught rendering error"), `prism_inspector/tests/buffers_readable.rs` (the same through the Buffers panel, selecting the buffer; the text shows the values' header or the message) and `prism_compute/tests/debug_thread.rs::debug_thread_binding_without_copy_src`. Without the `COPY_SRC` change the globals test fails.

### Panels scroll (prism-0cz.53)

- **Cause, two problems:** nothing updated `ScrollPosition` (`Overflow::scroll_y()` alone does not react to the wheel), and the panel was not bounded: `main`/body had no `min-height: 0` and the body (a row with `align-items: center`) did not stretch its scroll area, so the area was as tall as its content (1192 px in a 400 px window in the test) and the Debug bar went out of sight.
- **Fix (`panels/mod.rs`):** each panel body is a row of [scroll area, Feathers scrollbar]; the scroll area (`ScrollArea` from `bevy_ui_widgets`, `Overflow::scroll_y()`) holds the list **and** the details (so a small window can still reach the details), with `flex_shrink: 0` on the list and the details. `InspectorUi::scroll_area(panel)` exposes it. The wheel/trackpad handler is Bevy's (`ScrollAreaPlugin`, in `DefaultPlugins`); the table keeps its own wheel handler (it stops propagation). Auto-hiding `FeathersScrollbar` (8 px) next to each area. `InspectorUi::body(panel)` is still the container shown/hidden by the tabs.
- **Test `prism_inspector/tests/panel_scroll.rs`:** a material with 24 `f32` params in a "window" of 400 px (an image target): the root and scroll area stay within 400 px, the last param's widget starts below the panel, a `PointerScroll` triggered on a deep child (it propagates up to the area) brings it inside the area's rect, scrolling back returns to 0; after resizing the image to 250 px the area follows and still scrolls to the last param; every panel has a bounded `ScrollArea`. Not tested with a real trackpad; `material_lab` (screenshot) shows the scrollbar and the Debug bar inside the window.

### Resizable windows (prism-0cz.52)

- `resizable: false` removed from `water`, `rock`, `grass` and `material_lab` (the only ones). `PrismExamplePlugin` toggles `WindowMode::BorderlessFullscreen(MonitorSelection::Current)` with `F11` (`toggle_fullscreen`).
- **Checked:** unit test `offscreen_size_ignores_the_window_size` (the capture size is the requested one × scale, whatever the window's size) and a throwaway run of `water` that resized the window to 640×360 and 1500×900 and went fullscreen during the script: still `PASS`, `captures: offscreen image 2560x1440 px`. The patch to `water` was not kept. The inspector follows the window (point above).

### Scripts independent of the frame rate (prism-0cz.51)

- **Cause:** `particles`, `vfx` and `sprite_game` mix frame counts with time-based simulation (the fountain's fill, the rockets' lifetimes and the sky's `in.time` follow `Time`).
- **Fix:** `bevy_prism::example::fixed_step_under_check(app, step)`: under `PRISM_EXIT_AFTER` (or `--frames`), `Time` advances exactly `step` per frame (`TimeUpdateStrategy::ManualDuration`, the mechanism `water` already used by hand); the three examples use 1/60 s. Without a check, real time. The checks and their thresholds did not change. Result at 1/60 s/frame: `particles` counts 83–98 frames (needs 30), `vfx` has 4 rockets dead and the exact sub-emitter, `sprite_game` sky change 0.017 (needs 0.01) — the same values at any fps.
- **Side effect handled:** the harness's frame time (`PRISM_EXIT_AFTER` output) came from `Time<Real>`, which the manual step makes constant; it now uses the wall clock (`Instant`), so the fps printed is real.
- **Verification** (3 runs each in debug and `--release`, plus 2 `--release` runs with `PRISM_NO_VSYNC=1`; wall fps 86–159): all PASS, with identical numbers where they are deterministic.

### Gate

Versioned code only (the author's `n_body*` files do not compile).
- fmt: `rustfmt --edition 2024 --check` on the versioned `crates/*.rs` (without the examples) and on the versioned examples with their `rustfmt.toml`: clean.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <each versioned example> -- -D warnings`, with no feature, `bevy_prism/debug`, `bevy_prism/inspector` (+ `material_lab`) and `bevy_prism/2d,prism_test/2d` (+ `material2d`, `sprite_game`): clean.
- tests (`cargo test --workspace --lib --tests`): with no feature **82 suites, 391 tests**; with `debug` **87, 402**; with `inspector` **88, 403**; with `2d` **85, 406**; `--doc` **81** (with `bevy_prism/2d`: **84**). No SKIP, no failures; no golden changed (+3 suites and +8 tests over v0.5.0). A first run failed in `debug` and `inspector`: `buffers_panel_reads_globals_buffer` selected the buffer before the model listed it, and with `debug` the debug buffer (sorted first) became the default pick; the test now waits for the model.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, with no feature, `inspector` and `2d`: clean.
- Examples (debug build, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass`, `material_lab`; 640 for `grass` with `PRISM_INSPECTOR_CHECK=1`): with `--features inspector` all 16 + `grass` (both ways) + `rock` + `material_lab` print PASS; the same with no feature (minus `material_lab`) and with `--features 2d` (+ `material2d`, `sprite_game`); `bench_raw_vs_prism` and `std_bench` exit 0; no "unresolved import".
- Disk: 16 GB free at the start; `target/debug/examples` (13 GB) was deleted once at 6.9 GB free.

## Deviations (v0.5.1 session 1)

Inspector beads of the v0.5.1 milestone (prism-0cz.22, .24, .25, .27), in this order.

### Drop-downs, path dialog and wide graph (prism-0cz.25)

- **Drop-downs:** `widgets::controls::select` (`FeathersSelect`, `ValueChange<Entity>` with the row's `OptionIndex`) for `MatType::Enum` and `MatType::Blend`. A `Masked` blend adds a cutoff slider (`Part::BlendCutoff`). A drop-down has no "set selected" path, so the detail pane is rebuilt when an enum/blend value changes (the key includes it). The Feathers popup is `GlobalZIndex(100)`, below the inspector root (1000): `raise_popups` lifts every new `FeathersMenuPopup` to 1100.
- **Path dialog:** the bead said "a path dialog". It is a small modal built by the inspector (`panels::save_as`, a root node at `GlobalZIndex(1050)` with a Feathers text input and two buttons), **not** Feathers' `FeathersDialog`: that one needs the scene's content as a `SceneList`, and the panel needs the entities (input, buttons) to wire observers and tests. `SaveButton::save_as` now means "default path": the button opens the dialog. `Esc` closes it; Save overwrites an existing file (the status line says so).
- **Graph:** `graph_view::fit` computes zoom (never above 1, floor 0.12) and a horizontal centering offset from the laid-out content and the view size; the viewer stops fitting when the user pans or zooms (`GraphView::user`; **Fit** resets). The offset now means `screen = zoom * p + offset`: `UiTransform` scales around the center of the (4000 px) canvas, so `canvas_transform` compensates. No automatic wrapping of a wide layer into rows: the zoom is what the bead asked for.
- **Tests:** `prism_inspector/tests/materials_widgets.rs` (drop-downs, cutoff slider, dialog: cancel, typed path, written file), `widget_graph_view_fits_a_wide_layer`, unit tests for `fit`/`canvas_transform`/`normalize_path`; `material_lab` checks the lava's `blend` drop-down, the dialog and the written file (screenshots `lab_8..lab_10`), `grass` checks the graph fit.

### Texel readout of GPU-only textures and the array/3D/non-filterable viewer (prism-0cz.24)

- **Deviation from the bead text ("readback de 1 texel"):** the first implementation was `copy_texture_to_buffer` of one texel. It needs `COPY_SRC`, and the usual render-target recipe (`Image::new_target_texture`: `TEXTURE_BINDING | COPY_DST | RENDER_ATTACHMENT`, the one the examples use) does not have it. Recreating the texture with `COPY_SRC` would re-upload the initial fill over a GPU-written texture. So the probe is a one-thread compute pass that `textureLoad`s the texel into a 16-byte storage buffer, copied to a staging buffer and mapped without blocking; the texture only needs `TEXTURE_BINDING`. WGSL is generated per (view dimension, sample kind): 2D/float, uint, sint, depth; 2D array and 3D/float, uint, sint (10 pipelines, compiled on first use; the request waits for the pipeline). One request at a time, the newest wins (`TexelProbe`, shared with the render world like `PrismPipelines`; the staging resource is `init_gpu_resource`, so a device recover recreates it).
- **CPU vs GPU:** `ReadTexel` reads the CPU copy only for a plain image at `mip 0` whose format `get_color_at` knows; otherwise the GPU. `TexelValue` has `source`, `channels` and `integer`; the value arrives 2-3 frames later (`Pending`).
- **Viewer:** three `textureLoad` materials besides the filtering one; the three `texture_view_*.wesl` files repeat the same shading tail (WESL imports between embedded shaders were not worth the risk). The unfilterable layout also binds filterable textures, so arrays and 3D always use it. Cube maps (view dimension `Cube`) are not drawn: their GPU view is `Cube`, which none of the four layouts matches → prism-0cz.56 (v0.5.2).
- **Default texture:** plain 2D first, then arrays/3D (they have a viewer now), then font atlases.
- **Tests:** `prism_inspector_core/tests/texel_readback.rs` (values that encode their coordinates in `R32Float`, a 2D array, a 3D texture, `R32Uint`; mip 1 and 2; out of range; no `TEXTURE_BINDING`; newest request wins), `inspector_core_textures_atlas_and_render_target` (updated: the render target now returns a GPU value), `prism_inspector/tests/texture_viewers.rs` (pixels of the three viewers), `textures_panel.rs` (panel: viewer kind, layer control, manual readout of `R32Float`, array layer and `R32Uint`); `grass` reads a texel of its offscreen render target (GPU) and draws a 3D LUT (screenshot `textures_3d`).

### Material preview (prism-0cz.22)

- **Where it lives:** the scene and the command are in `prism_inspector_core::preview` (headless: the model and the tests use the same path as the UI); the Materials panel only shows the camera's image in a `ViewportNode` (`panels::materials::PreviewNode`, 180 px) and keeps the selection in sync (`preview_sync`: the selected material while the Materials panel is visible, `None` otherwise).
- **Scene:** `PreviewScene::Sphere` (UV sphere with generated tangents), one `DirectionalLight` without shadows and a camera-level `AmbientLight`, all on `RenderLayers::layer(30)`; the camera is `Camera3d` with order -100, an `Image` target (`ViewportNode` resizes it to the node), `Msaa::Off`, and `NoPrismViewJobs` (the preview does not repeat `#[view]` jobs such as grass culling). The mesh gets the material through `swap_mesh_material` with a **strong handle to the live asset** (new `prism_asset::strong_handle` / `RegistryEntry::strong_handle`; the existing `clone_asset`/`add_asset` copy the material, which would not follow `SetParam`).
- **Deviation from the bead text:** the preview is lazily built (first request) and its camera is inactive when hidden, instead of always rendering; only `PreviewScene::Sphere` exists. The extra `Camera3d` can break a `Single<&Camera>` in an app (documented in the guide); `fluid` has one, and only matters if the Materials panel was opened there.
- **Tests:** `inspector_core_preview_follows_set_param` (layer, same asset, camera inactive until requested, the center pixel differs from the background and turns red after `SetParam`, read back with the GPU texel readout; an unregistered type says why), `prism_inspector/tests/material_preview_panel.rs` (the panel's `ViewportNode`: size 180, the image follows the node, pixels in the rendered UI change blue to red with `SetParam`, the camera goes inactive with another panel or a closed inspector); `material_lab` checks the same on its rock (screenshots `lab_11_preview`, `lab_12_preview_red`).

### Cost of the offscreen mode (prism-0cz.27)

Measured on 2026-11-30 (Apple M4 Pro, Metal, `--release`, `grass`, `PRISM_NO_VSYNC=1`, `PRISM_EXIT_AFTER=600`, mean excluding the first 25 %, 3 runs each; `PRISM_CAPTURE=window` is the baseline).

| `grass` | window | offscreen (default) | offscreen, presentation camera inactive (experiment) |
|---|---|---|---|
| no feature, frame time | 8.4-8.7 ms | 12.0-12.1 ms | 10.7-10.8 ms |
| no feature, main world CPU | 1.14-1.18 ms | 1.18-1.23 ms | 1.36-1.48 ms |
| `inspector` (2D + UI presentation), frame time | 8.55-8.6 ms | 11.5 ms | not measured |
| `inspector`, main world CPU | 1.7 ms | 1.8 ms | not measured |

- **CPU (the bead's hypothesis): not the cause.** `build_directional_light_cascades` computes cascades for every active camera in the main world. Run alone 20 000 times (`presentation_camera_cascade_cost_is_negligible`): 0.70 us with the scene camera, 0.86 us with the presentation camera too, 0.68 us with it inactive, so the extra view costs **~0.2 us per frame** (0.001 % of a frame). The harness' main-world CPU time changes by 0.03-0.05 ms (3-4 %) between window and offscreen, which is the presentation camera's own systems (extraction, view setup), not shadows. Together with the render-world finding of prism-aov.47 (0 shadow views for the presentation camera) the "~17 % from the presentation camera's cascades" of v0.3.2 is **refuted**.
- **Where the time goes: the GPU and the presentation, not Prism's CPU.** With the presentation camera inactive the same scene takes 10.7 ms (steady: p95 12 ms), so rendering into the 2560x1440 image already costs more than the window baseline, and the presentation pass plus the swapchain acquire/present add ~1.3 ms on top (and long frames, p95 22 ms against 18 ms in window mode). Changing the image size from 2560x1440 to 1280x720 (`PRISM_SCALE_FACTOR=1`) moves the offscreen mean only from 12.0 to 10.7 ms, so the overhead is mostly per-pass, not per-pixel.
- **The window baseline hides how fast the scene really is:** with `PRISM_NO_VSYNC=1` macOS still paces the window at the display's 120 Hz (p50 8.1 ms), so "window vs offscreen" understates the offscreen cost. That is why the v0.3.2 figure (162 -> 135 fps) and this one (118 -> 83 fps) differ.
- **Cut: none.** The presentation pass is a single full-screen quad (3D) or `ImageNode` (2D + UI) with no MSAA, tonemapping or deband, no shadow views and no Prism per-view jobs (`NoPrismViewJobs`); nothing left to remove. The scene renders into an image instead of a swapchain image in this mode by design (captures work with the screen locked).
- **Documented instead:** `bevy_prism::example` module docs say that `PRISM_EXIT_AFTER`'s offscreen mode is for checks, not for performance (use `PRISM_CAPTURE=window`, or `PRISM_GPU_TIMINGS=1` for Prism's own GPU time), with these numbers. New test `presentation_camera_cascade_cost_is_negligible` in `bevy_prism/tests/presentation_camera.rs` (fails if the extra view ever costs more than 50 us per frame).

## Deviations (v0.5.1 session 2)

Materials as data: prism-0cz.36, .38, .43 and .20, in this order.

### Dynamic `.mat.ron`: `reads_scene_color` and `model` (prism-0cz.36, prism-0cz.38)

- **Beyond the bead text:** `reads_scene_color: true` alone cannot reproduce `scene_color_water`: the water also needs `prepass = false` (otherwise `scene::depth*` reads its own surface), so the file also takes `prepass`, `shadows` and `oit` (the other boolean `#[material(..)]` attributes that have no GPU-layout effect). `blend`, `cull` and `model` were already there. The `fog`, `double_sided`, `depth_*`, `sort_bias`, `render_method` and `features(..)` attributes are still derive-only.
- **Same warning as the derive:** `register_def` logs it when a dynamic material has `reads_scene_color` and `prepass` on (it lives in `register_def`, because `add_surface_material` is not on this path).
- **Acceptance:** the dynamic `scene_water.mat.ron` renders the typed `scene_color_water` golden of `prism_material` at 0/255 (the test compares with that file when the adapter has it, and keeps its own golden); `model: Toon | Foliage | Cloth` equal the typed `shading_*` goldens at 0/255 (also with their own goldens and a `StandardMaterial` control); `model: Custom` with `standard` + `standard_ambient` = `StandardMaterial` (0 px > 2, control with the shadow ignored). The wrong-signature `light()` is the same `prism::light` diagnostic as the derive's (`materials/light_bad.wesl:10`).

### 2D `.mat.ron`, dynamic 2D material and inspector (prism-0cz.43)

- **Scope delivered:** typed `.mat.ron` for `SurfaceMaterial2d` and `SpriteSurface`; the dynamic 2D material for `Mesh2d`; the Materials panel (list, edit, Save, Save as, Reset, `AssignMaterial`) for the three. **Split into v0.5.2 beads:** the dynamic `SpriteSurface`, a 2D preview in the panel, the pre-warm record for 2D materials. 2D debug (prism-0cz.42) and quarantine (prism-0cz.46) were already separate.
- **Dynamic 2D = a second asset type, not a `dim` flag.** One asset type for both would make the two erased render-asset plugins prepare every asset into the same bind group allocator and `RenderMaterialBindings` entry (keyed by `TypeId::of::<T>()` and the asset id), so the last one to prepare would free the other's binding. `DynamicSurfaceMaterial2d` is a newtype over `DynamicSurfaceMaterial` (`Deref`), and `DynamicAsset` (`material()`, `material_mut()`, `KIND`) lets the registry of definitions, conflicts, hot reload (clone/restore/touch), save-back and the inspector be written once. The 3D `bind group` building moved to a shared `allocate_bindings`.
- **Erased 2D path (`prism_bevy_compat::dynamic_material2d`):** `Materials2dPlugin` (specialize/queue systems, draw commands) is Bevy's; the per-type parts of `Material2dPlugin<M>` are reimplemented: `ErasedRenderAssetPlugin<ErasedSurface2d<T>>` producing `PreparedMaterial2d` (per-asset `MaterialProperties`, shaders `Material2dVertexShader/FragmentShader`, `base_specialize`, `user_specialize` calling back into the asset type), the `RenderMaterial2dInstances` extraction and the dirty specializations. `DrawMaterial2d` is private in `bevy_sprite_render`, so the same command tuple is spelled out (draw functions are found by `TypeId`).
- **`.mat.ron` keys:** a 2D file has no `model`, `cull`, `reads_scene_color`, `prepass`, `shadows`, `oit` (errors with the position); it takes `depth_bias` (stored in `info.sort_bias`) and only `Opaque`, `Masked(c)`, `AlphaBlend`. The loader is picked by the requested type, so the same file format needs no marker.
- **Names:** `DynamicDefs2d` is separate from `DynamicDefs`; the generated module `prism_generated::<name>` is still one per name across kinds (a 2D and a 3D material with the same name and different layouts would overwrite each other's module; give one a `name:`).
- **`SpriteSurface` got `MatFields`** (`#[param]`, `#[texture]`, `#[variant]`) so it can load from a file and be edited; the trait now requires it.
- **Tests:** `prism_asset/tests/mat2d.rs` (typed and sprite files = code at 0/255, inheritance, registries, save-back; dynamic = typed twin 0/255, `set` without a new pipeline and a variant with one, `blend`/`depth_bias`/inheritance, `vertex2d()` hook, two layouts in one frame, errors of the 3D-only keys, "Save as" and reload); `prism_inspector_core/tests/inspector_2d.rs` (model, `SetParam` pixels, Reset, no preview, Save one line each, `AssignMaterial`); the `material2d` example script (banner from a file, glass from a file, panel and a real slider with `2d,inspector`).

### Per-asset `debug_id` (prism-0cz.20): not implemented, moved to v0.5.2

- **Why:** the material id of the records and of the `MaterialId` mode reaches the shader as a def (`PRISM_DEBUG_MATERIAL` = `name_id(name)`), so it is per type. A per-asset id has to travel as data, and no hook gives a typed material its `AssetId` on the GPU side: Bevy's non-bindless `AsBindGroup::as_bind_group(&self)` has no asset id (`prepare_asset` has it, but only to key the allocator), `MeshUniform.material_and_lightmap_bind_group_slot` is always 0 without bindless (`bevy_render/material_bind_groups.rs`: "non-bindless materials will always have a slot of 0"), and an id in the pipeline key would compile one pipeline per asset and another on every edit of a value.
- **Possible core, not taken:** the type-erased path (`DynamicSurfaceMaterial`) does have `asset_id` in `prepare_asset`, so a debug-only uniform at binding 126 read by the fragment template (plus a record word, so `DebugMaterialNames` keeps resolving the type) would give dynamic materials per-asset ids. It changes the debug record layout and templates for half of the acceptance (the bead's "two `Rock`" are typed), so the bead stays open in v0.5.2 with the options (debug-only mesh-instance side table, bindless, typed materials through the erased path) in its notes.

## Deviations (v0.5.1 session 3)

Debug in every path: prism-0cz.50, .30, .19, .42, .46 and .21, in this order. Follow-ups (v0.5.2): prism-0cz.61 (Compute panel UI for the thread scope), .62 (DoubleBuffer/texture bands), .63 (instanced checkerboard, real post error), .64 (G-buffer view modes).

### `Complexity` with `debug,area_lights` (prism-0cz.50)

- **Root cause:** not a bug. The mode colors by the size of the *composed* fragment WGSL, which includes Bevy's lighting code; `area_lights` compiles the rect-light code into every lit fragment, adding a fixed 5824 B (`DbgMat` 74481 → 80305 B, `DbgHeavy` 84626 → 90450 B), so the heat of every sphere legitimately shifts (max 51/255 in the golden).
- **Fix:** one golden per feature set (`debug_view_complexity` unchanged, `debug_view_complexity_area_lights` new, chosen by `cfg!(feature = "area_lights")`); `debug` + `area_lights` is in the gate.

### `Complexity` on the instanced path, dynamic material and hooked material (prism-0cz.30)

- The instanced path and the dynamic material were fine (`complexity_instanced`, `complexity_dynamic`: every sphere measured, cyan like the typed one). The bead's hypothesis was right for another case: a typed material whose `specialize` **hook adds a def**. The derive called `specialize_debug` before the hook, so the table key (the fragment defs at that moment) differed from the final descriptor the measurement sees and the material stayed gray forever. The call moved after the hook (`complexity_with_specialize_hook` reproduced it first).
- The existing test's "no gray" assertion was vacuous: it compared against `[20,20,20]`, but the unmeasured `vec3(0.08)` goes through the sRGB target as `[80,80,80]`.

### View modes on a deferred camera (prism-0cz.19)

- **Taken option:** force `Forward` while a mode other than `Lit` is on (`prism_debug::forces_forward`, read by `SurfaceMaterialInfo::opaque_render_method`; the touch that turns the variant on makes Bevy re-prepare the materials). The G-buffer option (write the channel in the emissive with `unlit`) was not taken: the G-buffer packs base color in 8 bits and the lighting pass tonemaps, so it would not equal the forward golden.
- `view_modes_deferred`: `BaseColor` and `NanInf` on a deferred camera = the forward images and the forward goldens (max 1/255, mean 0.16: the lit `StandardMaterial` floor, which deferred rounds differently). In `Lit` the pixel inspector and the NaN detector still read the G-buffer record. Cost: the modes do not show G-buffer behaviour (prism-0cz.64).

### 2D debug (prism-0cz.42)

- **Binding:** `@group(2) @binding(127)` (2D's material group; `prism_debug::MATERIAL_2D_DEBUG_GROUP`), fragment only, through a `BindingsDebug` twin in the `SurfaceMaterial2d` and `SpriteSurface` derives (the twin's `From` is built from the shadow struct's field names, parsed from the generated tokens) and an `ErasedBinding::FragmentStorage` in the dynamic 2D path. `DebugKey` is part of the key (`Copy`, so it fits the sprite's packed `CombinedBindGroupData`).
- **Record:** the same layout as 3D (offsets checked by `layout::tests` against `debug_surface2d.wesl`), `pass` = 2 (`RecordPass::Mesh2d`) or 3 (`Sprite`). Only what 2D has is filled: `Surface2d` → `base_color`/`alpha`/`emissive`/`custom`; a sprite's `sprite()` color → `base_color`/`alpha`; `lit` = color before tonemapping, `out` = final. `n`, `v`, `diffuse_occlusion`, roughness etc. are zero. `pick_visible` is unchanged (alpha ≥ 1).
- **Modes:** `Normal` is the flat +Z normal; `Roughness`/`Metallic`/`Occlusion` draw like `Lit` (no 2D channel); `Complexity` has its own scale (2 KB blue, 16 KB red) because a composed 2D fragment is 5-13 KB (the 3D scale painted everything blue, screenshot checked). `measure_complexity` accepts the `_2d` and `_sprite` labels.
- **Order:** `specialize_debug_2d` runs after the user's `specialize` hook (as in 3D, prism-0cz.30).
- **Tests:** `debug2d` (5: pixel on a quad and a sprite, modes, `Complexity`, NaN with a golden), `debug_binding2d` (with and without `debug`), `debug_dynamic2d`, and the `material2d` example with `2d,debug` (pixel inspector on water, tile, dynamic banner and sprite; NaN count 0). `prism_test::preview_begin_2d` (a 2D `PreviewSession`) was added. Screenshots: `docs/img/v0.5.1/material2d_debug_*.png`.

### Quarantine on the instanced path, 2D, sprites and post (prism-0cz.46)

- **Instanced:** the `InstancedMaterial` component is taken off (`InstancedQuarantined` keeps it); the instances stop drawing instead of showing the checkerboard (it needs a surface that places the instances without the material's own placements; prism-0cz.63). **2D:** `MeshMaterial2d<M>` → `ErrorMaterial2d` (checkerboard `ColorMaterial`). **Sprite:** `SpriteMaterial<M>` taken off and the sprite tinted magenta (the original tint is restored). **Post:** the effect component is taken off the camera (`PostQuarantined<T>`).
- **Attribution:** `prism_gpu::attribute_owner` did not know `prism_post_<name>` (the design said the labels were recognized; only the inspector's `owner_of_label` was); it does now.
- **Way back:** a new `MaterialFixed(name)` message, sent by the per-type systems when the asset or the user module is modified, plus `RestoreQuarantined`; the instanced systems (in `prism_instances`, which do not know `M`) listen to it. The "user module `Modified`" path is tested in the three new tests by writing an `AssetEvent<Shader>::Modified` for the loaded module.
- **Tests:** `quarantine_instanced` and `quarantine_2d` (real wgpu errors from a `specialize` hook adding a color target; fix, module `Modified` and Restore), `quarantine_post` (the error is **injected** into `GpuErrorLog`: the post fragment is generated, a user cannot make it fail at draw time; the label attribution is a `prism_gpu` unit test).

### Thread inspector around the dispatch (prism-0cz.21)

- **Band, not a mirror:** the selected dispatch records two `copy_buffer_to_buffer` of each readable binding's element, right before and right after it, into a small band buffer (`COPY_DST | COPY_SRC`); a `CpuMirror` reads the band. The pass is split around the dispatch (copies cannot happen in a compute pass), so the selected dispatch runs in its own pass. A stamp word (the debug buffer's `FRAME`, copied with the "after" copy) tells a dispatch that has not run (zeros) from data. The whole-buffer mirror per frame is gone. Not `Readback::buffer_range` as §4.4 said: that one copies at the end of the frame, after the other jobs.
- **Scope:** `DebugThreadScope { step, command, view }` (a resource beside `DebugSelection::Thread`; `DebugCommand::SelectThreadIn` sets both). `step` picks a dispatch of a `ComputeJob`/`ComputeSequence` (others do not run the debug variant any more, so `hits` is one); `command` picks a `GpuCommands` dispatch by label (job `Entity::PLACEHOLDER`; readable in the frames in which it was recorded); `view` restricts a `#[view]` job to one `PrismViewSlots` slot. Typed steps carry `bindings_fn: Some(K::bindings)` in `ExtractedStep` so sequence and command steps of typed kernels have bindings.
- **Left:** the Compute panel UI for the scope (prism-0cz.61); `DoubleBuffer` and texture bindings (prism-0cz.62; they were never read).
- **Tests:** `debug_thread_scope` (4): two jobs on one buffer (`after` = right after the chosen one: 38 vs the end-of-frame 380; `before` of the second = the first's result), sequence step 0/1 (watch, `hits` = 1, before/after), command by label, `#[view]` slots 0 and 1 (`hits` 2 without a slot, 1 with one). `thread_inspector_boids` still passes unchanged.

### Gate (v0.5.1 session 3)

- tests (`cargo test --workspace --lib --tests --no-fail-fast`, run after the last code change): no feature **90 suites, 424 tests**; `bevy_prism/debug` **96, 443**; `bevy_prism/inspector` **97, 444**; `bevy_prism/2d,prism_test/2d` **96, 450**; `inspector,2d` **106, 478**; `debug,area_lights` **96, 444**; `debug,2d` **104, 475**. `--doc`: 81 (84 with `2d`). No golden changed except the new `debug_view_complexity_area_lights`, `debug2d_nan_quadrant`. Three timing-based tests failed once each while the machine was loaded by another project's build (`prewarm_no_hitch` 1.57× vs 1.5×, `shadow_views` 56 vs 54 runs, `vfx_sub_emitter` 41 vs 40 frames) and passed alone and in the next full run; none touches code of this session.
- clippy `-D warnings` (`--workspace --lib --tests --benches` + each tracked example) in the same seven configs: clean. `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` with no feature, `inspector` and `2d`: clean. rustfmt on the changed files: clean.
- Examples (debug build, `PRISM_EXIT_AFTER=200`; 600 for `rock`, `grass`, `material_lab`; 640 for `grass` with `PRISM_INSPECTOR_CHECK=1`; 360 for `material2d` with it): all PASS with `inspector`, `debug` (`boids`), `2d`, `2d,debug` (the new 2D pixel inspector checks) and `2d,inspector`.
