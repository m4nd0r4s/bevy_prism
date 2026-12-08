# Shader debugging: `watch`, pixel and thread inspectors, view modes and NaN

This guide shows how to see, from inside a material or kernel, the values the shader computed. It covers `debug::watch_*`, the pixel inspector, the thread inspector, the view modes and the NaN/Inf detector. The design and the deviations are in [`docs/phase-4-design.md`](../phase-4-design.md) (§4 and "Deviations (Wave 3)").

> Baseline: Bevy **0.20.1** and Prism 0.4.0 (Phase 4). Here everything is read through the `DebugSelection`, `DebugSettings` and `DebugReports` resources, the log and keys. With the `inspector` feature (wave 4), the Debug bar and the panels show the same thing: see the [inspector guide](inspector.md). Not sure which derive you need? See [choosing a contract](contracts.md).

This guide assumes the [materials guide](materials.md) and [advanced compute](advanced-compute.md).

## 1. Enabling: the `debug` feature

Debugging is opt-in (decision P3): enable the `debug` feature of `bevy_prism`.

```toml
[dependencies]
bevy_prism = { path = "…", features = ["debug"] }
```

```sh
cargo run -p bevy_prism --example boids --features debug
```

| | Without the feature | With the feature, nothing selected | With the feature, something selected |
|---|---|---|---|
| Material layout | same as before | + `@group(3) @binding(127)` (storage, fragment only) | same |
| Material shader | same as before | same as before | debug variant (`PRISM_DEBUG*` defs) in the fragment of the main pass and the G-buffer |
| Kernels | same as before | same as before | only the selected job gets `@group(3)` |
| CPU per frame | nothing | one comparison | rewrites the debug buffer (11 KB) and reads it back |

`import bevy_prism::debug;` always compiles. Without the debug variant, the functions are no-ops and user code does not change between debug and release.

Turning the variant on or off (selecting a pixel, switching modes, enabling the detector) re-specializes the Prism materials once. On a Mac this is a one-frame hitch.

## 2. `debug::watch_*`

WGSL has no overloading, so there is one function per type: `watch_f32`, `watch_vec2`, `watch_vec3`, `watch_vec4`, `watch_u32` and `watch_i32`. The first argument is the slot (0–15).

```wesl
import bevy_prism::debug;

// material: the template has already flagged the fragment of the selected pixel
fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    // ...
    if debug::is_selected() {
        debug::watch_vec3(0u, in.world_normal);
        debug::watch_f32(1u, s.roughness);
    }
    return s;
}

// kernel: the thread flags itself with its own gid
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if debug::select_thread(gid) {
        debug::watch_vec2(0u, velocity);
    }
    debug::watch_f32(1u, dist);   // outside the if: only writes on the selected thread
}
```

Slot names and logging live in the `DebugWatch` component. Put it on the job entity (thread inspector) or the camera entity (pixel inspector):

```rust
use bevy_prism::debug::{DebugWatch, DebugSelection};

commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]).log());
// log: "prism_debug: thread [10, 0, 0]: velocity = (75.1, -20.6), dist = 3"
```

The log is only emitted when the values change.

## 3. Pixel inspector

```rust
commands.insert_resource(DebugSelection::Pixel { camera, pos: UVec2::new(640, 360) });

fn show(reports: Res<DebugReports>) {
    let Some(p) = &reports.pixel else { return };
    if let Some(r) = p.visible_record() {
        info!("{:?} base_color {} roughness {} lit {:?}", r.material_name,
              r.surface.base_color, r.surface.roughness, r.lit);
    }
}
```

- `pos` is the **physical** pixel in the camera's target. The shader also compares the view's viewport, so two split-screen cameras don't get mixed up.
- Each fragment that lands on the pixel becomes a `PixelRecord` (up to 16). The record has the `SurfaceInput` (position, normal, UVs, `instance_index`, `tag`, ...), the `Surface` returned by `surface()`, the `N`/`V`/occlusion the lighting used, the lit color (`lit`), the final color (`out`) and that fragment's `watch` values.
- `records` is sorted from nearest (largest z, reversed Z) to farthest. `visible` points to the first complete, opaque one. Hidden fragments also show up: this reveals overdraw.
- `complete = false` means the fragment was discarded (alpha mask) after `surface()`.
- **Deferred:** the record comes from the G-buffer, and `lit` and `out` are `None`. Lighting happens in Bevy's pass.
- **`GpuInstances`:** the same record; `input.instance_index` is the instance of the draw.
- **`DynamicSurfaceMaterial`:** also recorded (the record's name is the definition's name).
- **2D:** `SurfaceMaterial2d`, `SpriteSurface` and the dynamic 2D material are recorded too, with `pass` = `Mesh2d`/`Sprite` (section 8).
- Non-Prism materials (`StandardMaterial`) do not show up.

The report arrives 2–3 frames after the request (it is a readback).

In the inspector a click on the scene selects the pixel and opens the **pixel card** (depth, normal, material, variant, instance, linear/sRGB/HSV color, the NaN fields, a history of the last eight pixels, and a swatch to drag onto a color field); see [the inspector guide](inspector.md#the-pixel-inspector-and-the-view-modes). `card_data` turns a `PixelReport` into the card's text, so a tool of your own can show the same numbers.

## 4. Thread inspector

```rust
commands.insert_resource(DebugSelection::Thread { job, gid: UVec3::new(10, 0, 0) });
```

- Only the selected job runs the debug variant, with the buffer at `@group(3)`. The others do not change.
- `reports.thread` carries the thread's `watch` values and `hits` (how many invocations recognized themselves; 1 normally, 0 if the kernel does not call `select_thread`).
- **Bindings read without instrumenting the shader:** for each `var<storage>` in the dispatch's `@group(0)`, the element `linear(gid)` appears in `ThreadBinding` with `before` and `after`: **right before and right after the selected dispatch**, copied inside the same command stream into a small band buffer (prism-0cz.21), so another job that writes the same buffer earlier or later in the frame does not leak into `after`, and `before` and `after` come from the same frame (`ThreadBinding::frame`). A binding without `COPY_SRC` is listed with `error: "not readable (no COPY_SRC)"`. The default index is `gid.x + gid.y * width + gid.z * width * height`, with the dispatch width/height in threads; change it with `DebugWatch::index(|gid| ..)`.
- `ThreadBinding::read::<T>(b.after.as_ref())` returns the element as a `T` (`#[gpu_type]`).
- Works for typed kernels (`#[derive(Kernel)]`), `ComputeJob`, the steps of a `ComputeSequence`, `GpuCommands` dispatches and `#[view]` jobs. Which dispatch is chosen by **`DebugThreadScope`** (a resource next to `DebugSelection::Thread`; `DebugCommand::SelectThreadIn { job, gid, scope }` sets both):

```rust
// step n of a ComputeSequence (counting `.repeat(..)`): only that step runs the debug variant
commands.insert_resource(DebugThreadScope { step: Some(1), ..default() });
commands.insert_resource(DebugSelection::Thread { job: sequence, gid });
// a GpuCommands dispatch by its label (it has no entity)
commands.insert_resource(DebugThreadScope { command: Some("scale_cmd".into()), ..default() });
commands.insert_resource(DebugSelection::Thread { job: Entity::PLACEHOLDER, gid });
// a #[view] job: only the dispatch of view slot 1 (PrismViewSlots); without it every view's
// dispatch is "the selected thread" and `hits` counts them
commands.insert_resource(DebugThreadScope { view: Some(1), ..default() });
```

A command is only readable in the frames in which it is recorded. The inspector's Compute panel selects whole jobs (`DebugThreadScope::default()`).

The `boids` example with `--features debug` follows thread 10 of the `Simulate` step: neighbors and vector to the center in the log, and the PASS requires the report.

## 5. View modes

```rust
commands.insert_resource(DebugSettings { view: DebugView::Roughness, ..default() });
```

| Mode | Output (Prism materials only; everything else draws normally) |
|---|---|
| `Lit` | normal |
| `BaseColor`, `Normal` (world, `N*0.5+0.5`), `Roughness`, `Metallic`, `Occlusion`, `Emissive`, `Alpha` | the `Surface` channel, unlit |
| `MaterialId`, `VariantId` | color by hash of the material id (per type) / of the variant key |
| `Overdraw` | additive, 0.1 per fragment, no depth test |
| `NanInf` | magenta where there is NaN/Inf; everything else in gray |
| `Complexity` (12) | color by the size of the variant's composed fragment WGSL: blue ≤ 32 KB, red ≥ 256 KB (log2 scale); dark gray until the measurement arrives |

**Legends (U10).** Each mode but `Lit` has a legend: `DebugView::title()` is its name for people, `DebugView::legend()` returns a `Legend { title, summary, keys }` where a key is a `LegendKey::Ramp` (linear RGB stops with labeled ticks: the gray ramps of Roughness, Metallic, Occlusion, Alpha and Overdraw, and `heat()`, the jet ramp of Complexity, which is the WGSL ramp in Rust) or a `LegendKey::Swatch`. The inspector draws it as a card at the bottom left of the scene while the mode is on (the goldens `legend_<mode>` in `prism_inspector`); a tool of your own can draw the same key.

`Complexity` measures in the main world: in this mode, each new `prism_material_*_main` pipeline has its fragment composed on the CPU with the variant's defs, and the size goes to `prism_debug::complexity`. `specialize` reads the table; a new measurement re-specializes the materials once, so the first frame in the mode comes out gray and the next one already colored. A typical material sits around 75 KB (cyan); libraries and large variants push toward yellow and red.

The size includes Bevy's lighting code, so it depends on the Cargo features of the build: `area_lights` compiles the rect-light code into every lit fragment, which adds a fixed 5.8 KB (prism-0cz.50) and shifts every material a little toward warm. The numbers are comparable within one build, not across feature sets; the `Complexity` golden has one file per set (`debug_view_complexity` and `debug_view_complexity_area_lights`).

`Complexity` works on the instanced path (`InstancedMaterial`, label `prism_material_<name>_instanced_main`), on dynamic materials and on materials whose `specialize` hook adds defs: the derive and the dynamic path add the `PRISM_DEBUG*` defs **after** the hook (prism-0cz.30), because the table is keyed by the fragment's defs and the measurement sees the final descriptor. Before this, a hook that added a def left the material dark gray forever.

**Deferred cameras (prism-0cz.19).** A mode's color is written by the fragment of the main pass; in deferred the color comes out of Bevy's lighting pass, which only reads the G-buffer. So while a mode other than `Lit` is on, Prism materials draw as `Forward` even on a deferred camera (`prism_debug::forces_forward`, read by `SurfaceMaterialInfo::opaque_render_method`, and the touch that turns the variant on makes Bevy re-prepare the materials): `BaseColor` and `NanInf` on a deferred camera are the forward images (only the lit `StandardMaterial` floor of the test scene differs, by 1/255). The cost is that the modes do not show how a material behaves in the G-buffer; in `Lit` the pixel inspector and the NaN detector still read the G-buffer record as before. Depth, view normals and motion vectors will come from the `bevy_dev_tools` overlay in wave 4 (prism-sjr.31).

## 6. NaN/Inf detector

```rust
commands.insert_resource(DebugSettings { nan_detector: true, ..default() });

fn nan(reports: Res<DebugReports>) {
    if let Some(n) = &reports.nan && n.count > 0 {
        warn!("{} fragments with NaN/Inf, the first at {:?}", n.count, n.first);
    }
}
```

- The test uses the exponent bits (`(bitcast<u32>(x) & 0x7f800000u) == 0x7f800000u`), which the compiler does not fold the way it would fold `x != x`.
- It checks the `Surface` fields, the lit color and the output of every Prism material fragment. `count` counts fragments: with overlap, a pixel can count more than once.
- `first` is the first pixel (smallest y, then smallest x).
- The `NanInf` mode enables the detector on its own.
- A NaN in `Surface` does not always reach the color: Bevy's PBR clamps roughness, so a `roughness = NaN` can come out as a finite color. That is why the detector checks `Surface` too.

## 7. Keys and commands

| Key | Effect |
|---|---|
| `F5` | next view mode |
| `F6` | toggles the NaN detector |
| `F7` | selects the first NaN pixel in the pixel inspector (the record shows `surface.bad_fields()`) |

The keys send `DebugCommand` (`ViewMode`, `NanDetector`, `SelectFirstNan`, `SelectPixel`, `SelectThread`, `ClearSelection`). Tests and the inspector use the same message.

Workflow for finding a NaN: press `F6`; if `reports.nan.count > 0`, press `F7`; `reports.pixel` becomes the first NaN pixel, and `visible_record().surface.bad_fields()` tells you which `Surface` field blew up.

The `material_lab` example (`inspector` feature) runs this workflow on a `lava` material with a planted `sqrt` of a negative number: `F6` flags the fragments, `F7` jumps to the first one, and the Debug bar shows `emissive`. See the [inspector guide](inspector.md#6-the-material_lab-demo).

## 8. 2D materials and sprites (v0.5.1)

`SurfaceMaterial2d`, `SpriteSurface` and the dynamic 2D material (`2d` feature) are covered too (prism-0cz.42). The debug buffer is bound at **`@group(2) @binding(127)`**, fragment only (`prism_debug::MATERIAL_2D_DEBUG_GROUP`; the 3D materials use group 3), the debug variant is the same `PRISM_DEBUG*` defs (`prism_material::specialize::specialize_debug_2d`, called after the user's `specialize` hook), and `import bevy_prism::debug;` works in `surface2d()` and `sprite()`. Labels are `prism_material_<name>_2d` and `_sprite`.

- **Pixel inspector:** select a pixel of the `Camera2d`. The records have `pass` = `RecordPass::Mesh2d` / `RecordPass::Sprite` (`RecordPass::is_2d()`); the same offsets as 3D, so only what 2D has is filled: `surface.base_color`/`alpha`/`emissive`/`custom` (`Surface2d`; for a sprite, the color `sprite()` returned in `base_color` and `alpha`), `input` (world position with z = 0, uv, vertex color, screen uv, frag coord, `instance_index`, `tag` = `MeshTag`, time), `lit` (the color before tonemapping), `out` (final) and `watch`. `n`, `v`, `diffuse_occlusion` and the other `Surface` fields are zero. `visible` is the nearest fragment with alpha 1.
- **View modes:** `BaseColor` (`Surface2d.color`), `Normal` (flat +Z), `Emissive`, `Alpha`, `MaterialId`, `VariantId`, `Overdraw` (additive, no depth test), `NanInf`, `Complexity`. `Roughness`, `Metallic` and `Occlusion` do not exist in 2D and draw like `Lit`. `Complexity` uses its own scale (2 KB blue, 16 KB red; a composed 2D fragment is 5-13 KB, a sprite is heavier because of Bevy's sprite functions).
- **NaN/Inf:** the `Surface2d` (or the sprite color), the lit color and the output; the pixel inspector's `surface.bad_fields()` names the field (`base_color` for a NaN in `color`).
- The debug bar shows "(2D)" and the alpha instead of the roughness for these records.
- Tests: `prism_material --features debug,2d,prism_test/2d --test debug2d` (pixel, sprite, modes, `Complexity`, NaN), `--test debug_binding2d` (with and without `debug`), `prism_asset --features debug,2d,prism_test/2d --test debug_dynamic2d`; the `material2d` example with `2d,debug` checks the inspector on the water, a tile, the dynamic banner and a sprite.

## 9. Limits and cost

- **R5:** the debug buffer takes one fragment storage buffer in every Prism material. If the material is already at the per-stage limit, the pipeline is rejected with the list of bindings and the hint "disable the `debug` feature or reduce the `#[storage]` fields".
- The material id is per type (the name), not per asset (prism-0cz.20).
- The debug's internal mirrors are `CpuMirror<DebugWord>`, so they don't show up in a `Single<&CpuMirror<u32>>` query.

## 10. Tests

| Test | What |
|---|---|
| `prism_material --features debug --test debug_inspector` | `watch`, pixel fields, two quads, deferred |
| `prism_material --test debug_binding` (with and without the feature) | without the feature, nothing debug-related in the layout or the shader |
| `prism_material --features debug --test debug_views` | mode goldens (including `Complexity` and a `specialize` hook that adds a def), `BaseColor`/`NanInf` on a deferred camera = forward, NaN in a quadrant, F5/F6/F7 |
| `prism_compute --test debug_thread` (with and without the feature) | `ComputeJob` in debug; without the feature, no `@group(3)` |
| `prism_compute --features debug --test debug_thread_scope` | band around the chosen dispatch (two jobs on one buffer), sequence step, `GpuCommands` label, `#[view]` slot |
| `bevy_prism --features debug --test thread_inspector_boids` | thread inspector on boids |
| `prism_instances --features debug --test debug_instanced` | pixel and `Complexity` on the instanced path |
| `prism_asset --features debug --test debug_dynamic` | pixel and `Complexity` on a dynamic material |
| `prism_material --features debug,2d,prism_test/2d --test debug2d` | pixel (mesh and sprite), view modes, `Complexity`, NaN in 2D |
| `prism_material --features 2d,prism_test/2d --test debug_binding2d` (with and without `debug`) | binding 127 in `@group(2)` only with the feature |
| `prism_asset --features debug,2d,prism_test/2d --test debug_dynamic2d` | pixel, mode and `Complexity` on a dynamic 2D material |
