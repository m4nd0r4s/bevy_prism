# Custom lighting: `light()`, `ambient()` and the built-in shading models

This guide continues the [surface materials](materials.md) one. With `model = Custom`, your WESL module writes, in addition to `surface()`, the response to **each light** (`light()`) and to **indirect** light (`ambient()`). Prism generates the light loop (directional, point, spot and rect lights, shadows, clusters, env map) and calls your functions. The built-in shading models `Toon`, `Foliage` and `Cloth` are the same thing with `light()` already written. The examples are [`shading_models.rs`](../../crates/bevy_prism/examples/shading_models.rs) (all five models with the same `surface()`) and the [`toon_scene.rs`](../../crates/bevy_prism/examples/toon_scene.rs) demo.

| `shading_models`: Lit, Custom, Toon, Foliage, Cloth | `toon_scene`: Toon + `Outline` + vignette |
|---|---|
| ![shading_models](../img/phase-5/shading_models.png) | ![toon_scene](../img/phase-5/toon_scene.png) |

> Baseline: Bevy **0.20.1** and Prism 0.5.0 (Phase 5). The `bevy_prism::light@1` contract is in [`docs/surface-contract.md`](../surface-contract.md) §7; the deviations and the numbers are in [`docs/phase-5-design.md`](../phase-5-design.md) ("Deviations (Wave 2)"). Not sure which derive you need? See [choosing a contract](contracts.md).

## 1. A `Custom` model

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/toon_rock.wesl", model = Custom)]
struct ToonRock {
    #[param] tint: LinearRgba,
}
app.add_surface_material::<ToonRock>();
```

```wesl
// assets/materials/toon_rock.wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{lambert, standard_ambient};
import prism_generated::toon_rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_rock::params.tint.rgb;
    return s;
}

// Called once per light: the radiance this light reflects toward the camera.
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    var l2 = l;
    l2.shadow = step(0.5, l.shadow);                     // binarized shadow
    let bands = floor(saturate(dot(l.N, l.L)) * 3.0 + 0.5) / 3.0;
    return lambert(l2, s) * bands / max(dot(l.N, l.L), 1e-4);
}

// Optional: indirect light (without it, `standard_ambient`).
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s) * 0.5;
}
```

The final color is the same as `StandardMaterial`'s: `exposure × (Σ light + ambient) + emissive`, followed by fog, tonemapping and OIT. A wrong signature (or a missing `light()`) is a `prism::light` error with `file:line` when the module loads, reported in the log, in `SurfaceDiagnostics` and in the hot reload gate (the last good version keeps drawing).

## 2. What `light()` and `ambient()` receive

| `LightInput` | |
|---|---|
| `kind` | `LIGHT_KIND_DIRECTIONAL`, `LIGHT_KIND_POINT`, `LIGHT_KIND_SPOT`, `LIGHT_KIND_RECT` |
| `L`, `N`, `V`, `world_position` | direction to the light, shading normal (with the normal map applied), direction to the camera, position |
| `radiance` | color × intensity × attenuation (× cone for spots), before exposure. Following Bevy's convention, `light()` multiplies by the BRDF and by `N·L` |
| `shadow` | shadow map visibility in `[0, 1]`, **raw**: you decide (`step(0.5, shadow)` gives the hard toon shadow) |
| `index` | opaque, only for the `light_std` helpers |

`AmbientInput` carries `N`, `V`, `world_position`, `diffuse_occlusion` (material occlusion × SSAO), `specular_occlusion` and `screen_uv`.

The `bevy_prism::light_std` helpers do the heavy lifting when you want to start from PBR:

| Function | |
|---|---|
| `standard(l, s)`, `standard_ambient(a, s)` | the `StandardMaterial` light and indirect terms. `light = standard` + `ambient = standard_ambient` = `StandardMaterial` at 0/255 (test `light_custom_equals_standard`, with spot, rect and env map) |
| `standard_diffuse(l, s)`, `specular_ggx(l, s)` | diffuse only, specular lobe only |
| `lambert(l, s)`, `half_lambert(l, s)`, `fresnel_schlick(f0, VdotH)` | simple terms |

The pure terms of the built-in models (GGX, Charlie, Neubelt, the toon steps) live in `bevy_prism::shading::brdf`, with no Bevy dependency.

## 3. Built-in models: `Toon`, `Foliage`, `Cloth`

`#[material(model = Toon)]` (or `Foliage`, `Cloth`): the module only writes `surface()`, and the parameters go in `Surface.custom` (**0 = default**; to turn a term off, use a tiny value such as `1e-6`):

| Model | What it does | `Surface.custom` (default) |
|---|---|---|
| `Toon` | stepped diffuse, binarized shadow, hard highlight, rim on the directional light; 2-level ambient | `x` bands (3), `y` highlight size (0.04), `z` rim (0.5), `w` edge softness (0.08) |
| `Foliage` | wrap lighting + back translucency (divided by `Surface.thickness`) + specular | `x` wrap (0.5), `y` translucency (0.6), `z` specular (0.3) |
| `Cloth` | Lambert + Charlie sheen with Neubelt visibility | `rgb` sheen color (√base), `w` sheen roughness (0.5) |

```wesl
fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_paint::params.tint.rgb;
    s.custom = vec4<f32>(3.0, 0.03, 0.5, 0.08);   // Toon: 3 bands, small highlight
    return s;
}
```

Each BRDF is checked against the same computation on the CPU (error ≤ 6e-5) and has a golden.

**Bands and multiple lights.** `Toon` quantizes **per light** (`light()` sees one light at a time). Under a single light, the luminance histogram of a sphere has the expected steps (the `toon_scene` demo measures 4 peaks with 3 bands); with a directional and a point light, the bands of both add up and more steps appear (5–6 peaks on the same sphere). A `resolve()` that quantizes after summing the lights is planned for a `light@1.x` (prism-0cz.49). Until then, for a "clean" toon look, keep one dominant light and the others weak.

## 4. Restrictions

- `model = Custom | Toon | Foliage | Cloth` **forces forward**: `render_method = Deferred` is a derive error (in a deferred scene, these materials go through forward, like transmission in Bevy). `features(clearcoat | anisotropy | transmission | subsurface)` is also an error.
- Prepass, shadows and the instanced path (`GpuInstances` + `InstancedMaterial`) work as with `Lit`; the light loop comes along.
- **Rect lights** (`RectLight`) need the `area_lights` feature of `bevy_prism` (it enables Bevy's LTC LUTs; without it, not even `StandardMaterial` draws the rect light). In `light()`, the rect light arrives as a small source at the center of the rectangle (mean error 0.16/255 against LTC; `light_std::standard` uses the exact LTC). A better representative point is prism-0cz.37.
- A dynamic `.mat.ron` takes `model: Custom | Toon | Foliage | Cloth` too (`model: Toon` draws the same pixels as the derive's `shading_toon` golden, 0/255; a `light()` with the wrong signature is the same `prism::light` error with `file:line`). See [materials](materials.md) §12.
- The inspector shows the material's model in the Materials panel, and the pixel inspector records the lit color from the custom loop (`debug` feature).

## 5. Particles

`model = Toon | Custom | Foliage | Cloth` works on a **particle** material too: the instanced draw path is the ordinary material path, so a `SurfaceMaterial` that draws particles (a `vertex()` that calls a hook of `bevy_prism::particles::draw`) gets the full light loop. For most particles that is more than they need: `StdParticleMaterial` has a cheap lit mode (an ambient term and the first directional light, no loop). See [particles: lit particles](vfx.md#19-lit-particles).

## 6. In a shader graph

A [shader graph](shader-graph.md) can choose these models (`settings.model`), forward to your hand-written `light()` (`model: Custom, light: Wesl(..)`), or write `light()` and `ambient()` as nodes, alone or in a `kind: Light` graph shared by materials: see [lighting with nodes](shader-graph.md#5-lighting-with-nodes).

## 7. Running

```sh
cargo run -p bevy_prism --example shading_models
cargo run -p bevy_prism --example toon_scene      # Space toggles post-processing
cargo run -p bevy_prism --example shading_models --features area_lights
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example toon_scene   # PASS/FAIL
```

The `toon_scene` script captures the scene with only the directional light, with both lights without post-processing, and with post-processing: it checks the outline on the silhouette of each body and head (and no black pixels without post-processing) and the histogram peaks of each body (from 2 to `bands + 2` under one light; with both, it only reports).
