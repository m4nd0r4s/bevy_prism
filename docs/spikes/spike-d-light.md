# Spike D: per-light `light()` with Bevy 0.20's light loop

Bevy 0.20.1 · Apple M4 Pro / Metal · 2026-11-24

## Questions

1. Can we have a user `light()` function, called once per direct light, without changing Bevy? Options considered:
   - (a) the generated template re-implements `apply_pbr_lighting`'s direct-light loop using public `bevy_pbr` functions;
   - (b) an official hook in `apply_pbr_lighting` (upstream PR);
   - (c) Prism's own shadow maps/clustering.
2. If (a): is the re-implemented loop **faithful** (clustering, attenuation, shadows, ambient, exposure)?
3. What data does `light()` need to receive, and how do we let the user reuse the default BRDF?
4. Does a toon material with shadows from a directional light and a point light work?

## What was done

- `spikes/spike_d_light/src/main.rs`: same scene as spike C (floor, box, directional light + point light, both with shadows), 640x400 offscreen, MSAA off, no prepass. The 3 objects (2 spheres and a torus) use a custom `Material` whose fragment is the generated template. Vertex, prepass, and shadow are Bevy's defaults (opaque materials).
- Reuses from spike C, via `include_str!`, `bevy_prism::surface`, `bevy_prism::compat`, and the `prism_generated::ref_mat` params.
- New shaders:
  - `src/gen/light.wesl` → `bevy_prism::light`: the `light@1` contract (`LightInput`, `LIGHT_KIND_*`). Does not depend on `bevy_pbr`.
  - `src/gen/light_std.wesl` → `bevy_prism::light_std::standard(l, s)`: `StandardMaterial`'s BRDF for one light (the "compat" side).
  - `src/gen/toon_fragment.wesl`: the generated template. Builds the `PbrInput` with `compat`, runs **its own** direct-light loop calling `toon::light(l, s)` per light, then adds ambient, emissive, and exposure and calls `main_pass_post_lighting_processing` (fog, tonemapping) like Bevy does.
  - `assets/materials/toon.wesl`: the user module (`surface()` + `light()`). `params.mode` selects the `light()`: 0 = `standard(l, s)`, 1 = `standard` ignoring the shadow (control), 2 = toon.
- To run, from `spikes/`: `CARGO_INCREMENTAL=0 cargo run -p spike_d_light -- check` (compares against `StandardMaterial`) or `-- toon` (writes `docs/spikes/img/spike_d_toon.png`).

`check` output:

```
custom  vs std: max_diff=  1/255 mean=0.0000 px>2=0    (0.000%) px>8=0   (0.000%) -> PASS
control vs std: max_diff= 29/255 mean=0.0667 px>2=1779 (0.695%) px>8=685 (0.268%) -> differs, as expected
```

![toon](img/spike_d_toon.png)

`std` for comparison:

![std](img/spike_d_std.png)

## Results

### Q1: `light()` without changing Bevy ✅ viable via option (a)

- Bevy has no hook to swap the per-light function: `apply_pbr_lighting` calls `lighting::point_light`/`spot_light`/`directional_light` directly (`pbr_functions.wesl:~478-640`).
- But the loop only uses public things, and the template calls them without trouble:
  - `clustered_forward::{view_fragment_cluster_index, unpack_clusterable_object_index_ranges, get_clusterable_object_id}`;
  - `shadows::{fetch_point_shadow, fetch_spot_shadow, fetch_directional_shadow}`;
  - `pbr_lighting::getDistanceAttenuation`;
  - the data `mesh_view_bindings::{clustered_lights, lights, view}` and the flags from `mesh_view_types` / `mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT`.
- The template compiled on the first try. The re-implemented loop is ~90 lines of WESL (point, spot, and directional) and lives in the **per-material generated** template: since WESL has no function pointers, the loop has to import the user module, so it can't live in a fixed `bevy_prism::*` library.
- (b) is still desirable in the long run (less copied code), but it isn't blocking. (c) is unnecessary.

### Q2: fidelity of the re-implemented loop ✅ matches `StandardMaterial`

- With `light() = standard(l, s)`, the result matches `StandardMaterial` within 1/255 at most, with 0 pixels above 2/255. That covers clustering (the point light comes through the clusters), both shadows, `directional_shadow_factor`, attenuation, ambient (`pbr_ambient::ambient_light`), emissive, and exposure.
- `control` (same `light()`, but with `shadow = 1`) differs by up to 29/255 in the objects' self-shadowed areas. So the PASS includes the `shadow` the loop passes to `light()`. (The shadows cast on the floor come from the shadow pass and don't change in the control; that's why the difference is smaller than in spike C.)
- **Test limitation:** `standard()` recomputes color and attenuation from the light index and doesn't use `l.radiance`. The `radiance` the loop computes (`color_inverse_square_range.rgb * getDistanceAttenuation`, spot cone copied from `spot_light`, the directional's `color.rgb`) was only validated visually in the toon render. The spot loop compiles but wasn't exercised (the scene has no spot light).
- What the loop does **not** cover yet: contact shadows (`CONTACT_SHADOWS && DEPTH_PREPASS`), `LIGHTMAP` (per-light `enable_diffuse`), rect lights (`AREA_LIGHT_LUTS`), light textures/decals, diffuse transmission, env map / irradiance volume / lightmap in the indirect term, clearcoat/anisotropy. Each one is a block to copy from `apply_pbr_lighting` when a material needs it.

### Q3: what `light()` receives ✅ design validated

```wesl
struct LightInput {
    kind: u32,            // LIGHT_KIND_DIRECTIONAL | POINT | SPOT
    index: u32,           // opaque index into Bevy's buffers (for helpers)
    L: vec3<f32>,         // direction towards the light
    radiance: vec3<f32>,  // color * intensity * attenuation, before exposure
    shadow: f32,          // shadow map visibility [0,1]
    N: vec3<f32>, V: vec3<f32>, world_position: vec3<f32>,
}
fn light(l: LightInput, s: Surface) -> vec3<f32>;   // reflected radiance, before exposure
```

- `light()` receives the `Surface` that `surface()` itself returned, so it can use `base_color`, `roughness`, `custom`, etc.
- **The shadow goes to the user**, it isn't multiplied in by the loop: the toon shader needs it to choose the band.
- `bevy_prism::light_std::standard(l, s)` returns the default PBR contribution. That's what enables a `light()` that does "PBR + rim" or only stylizes one light. It needs the `index` and rebuilds Bevy's `LightingInput`; it's the only point in this contract that knows `bevy_pbr` internals.
- Exposure stays outside `light()` (the template applies it, like Bevy does), so the units are the same as `StandardMaterial`'s.
- The proposal (§9.3) also mentions `fn ambient(s, ctx) -> vec3`. It wasn't implemented: the template uses Bevy's ambient. It fits in the same template without difficulty.

### Q4: toon demo with shadows ✅

- Toon `light()`: 2 diffuse bands per light with a short anti-aliased edge, a hard highlight, rim only for the directional light (`assets/materials/toon.wesl`). Shadows from both lights show up on the objects and on the floor.
- **Lesson:** PCF returns `shadow` with intermediate values. Multiplying `NdotL * shadow` before quantizing produces facets. The toon shader binarizes the shadow (`step(0.5, l.shadow)`). Worth documenting in the `light()` guide.
- Each light is quantized separately and the contributions add up, so two lights give up to 4 tones. A "real" toon shader that quantizes the sum would need a step after the loop (e.g. an optional `fn resolve(acc, s)`). Left as an idea for the contract, not a blocker.

## Implications for the proposal

- §9.3 (the `Custom` model) is viable **without upstream**: the risk "depends on being able to call 0.20's light loop with a callback" moves from main risk to maintenance cost. The copied loop (~90 lines) goes into `compat` / the template and has to be reviewed with each Bevy version, covered by a golden test like this spike's `check` (`light = standard` vs `StandardMaterial`).
- In the risk table ("Custom lighting needs a hook in the light loop"), the mitigation becomes: re-implement the loop in the template + golden test; an upstream hook PR is optional.
- The loop lives in the per-material generated template (not in `bevy_prism::*`), because it needs to import the user's `light()`.
- Contract: add an explicit `LightInput.shadow`, `light_std::standard()` as a helper, and decide whether post-sum quantization (`resolve`) goes into `light@1`.

## API notes for the real implementation

- `view_z` for the cluster and directional shadows: `dot(vec4(view.view_from_world[0].z, [1].z, [2].z, [3].z), world_position)`.
- Cluster ranges: point lights in `[first_point_light_index_offset, first_spot_light_index_offset)`, spots up to `first_rect_light_index_offset`; directional lights in `lights.directional_lights[0..n_directional_lights]` (outside the clusters).
- Shadows only if `PbrInput.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT` and the light's `*_SHADOWS_ENABLED_BIT` flag; the directional one is multiplied by `PbrInput.directional_shadow_factor`.
- `fetch_spot_shadow` needs `clustered_lights.data[id].shadow_map_near_z`.
- Ambient without an env map: `pbr_ambient::ambient_light(world_position, N, V, NdotV, diffuse_color, F0, perceptual_roughness, diffuse_occlusion)`; emissive `* mix(1, view.exposure, emissive.a)`; total `view.exposure * (direct + indirect) + emissive`.
- `LightingInput` changes shape with `STANDARD_MATERIAL_CLEARCOAT` / `_ANISOTROPY` (fields under `@if`). `light_std::standard` only fills the base layer; if Prism enables those defs, it has to fill the rest.
