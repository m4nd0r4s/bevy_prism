# Spike G0: `.pgraph` as a shader source, and a node canvas on Feathers

Bevy 0.20.1 · wesl 0.6.0 · ron 0.12.3 · Apple M4 Pro / Metal (macOS 15) · 2026-12-05 · bead prism-c9z.12 · plan: [`shader-graph-proposal.md`](../shader-graph-proposal.md) §7, session G0

## Questions

**(a)** Can `.pgraph` be loaded as a `Shader`, and as a `DynamicSurfaceMaterial`? Does the import path resolve, does the shader gate catch a broken graph and does the error map back to a node, does the hot-reload echo behave (no double reload, no stale pipeline), and do the typed-host route and the dynamic route both draw?

**(b)** Can the editor canvas be built on Feathers and `bevy_ui` 0.20.1? Pan and zoom with `UiTransform`, about 200 nodes with a label, a number input and a text input each, Bezier wires in a `UiMaterial`. Is text legible zoomed in and out, do picking and typing work under a scaled canvas, and what do the entity count and the frame time look like in release?

## Verdicts

| | Verdict | In one line |
|---|---|---|
| **(a) `.pgraph` as a `Shader` and as a `DynamicSurfaceMaterial`** | **GO-with-changes** | Both loaders work and all three routes draw **pixel for pixel** like the hand-written twin (0/255). The changes are four things G1 must do: one loader per asset type, a no-op guard for Shader reloads (or "moving a node costs no rebuild" is false), a mandatory graph type checker, and a reader built like the `.mat.ron` one. |
| **(b) Editor canvas on Feathers and `bevy_ui`** | **GO-with-changes** | It works and it is cheap: 200 nodes with real Feathers inputs cost +0.3 ms of main-world CPU and +0.8 to +1.7 ms of frame time over an empty canvas, and picking and typing are correct under scale (21 of 21 scripted checks). The changes: text is a scaled bitmap (cap the zoom, collapse nodes to title bars when zoomed out), `UiScale` is not an alternative, wires must be `Pickable::IGNORE`. |

Nothing blocks. No change of the plan's shape (same sessions, same crates); the concrete consequences for G1, G5 and G6 are at the end, and the "Deviations (G0)" section of the proposal lists the paragraphs that change.

## What was done

Everything is in `spikes/shader_graph/`, a separate workspace with its own `target/` (it uses the Prism crates by path, so it must not share artifact names with the main workspace, `AGENTS.md`), outside the main workspace and outside `scripts/gate.sh`.

- `loader/`: a throwaway reader and compiler (`graph.rs`, about 900 lines: the model of proposal §2, the reader, a compiler for `Input`, `Property`, `Mul`, `Add`, `Sub`, `Mix`, `Swizzle`, `Expression` and `SurfaceOutput` with let-binding, inlining and a column-level source map), the two loaders and the registry (`lib.rs`), assets (`stone.pgraph` for a typed host, `stone_dyn.pgraph` for a graph that owns its layout, `stone_dyn_m.mat.ron`, the hand-written twin `stone_ref.wesl`, and the proposal's own sample `moss_stone.pgraph`), and 19 tests on the in-memory hot-reload harness of `prism_test` (`tests/routes.rs`, `tests/hot.rs`). The real `prism_asset`, `prism_material` and `prism_shader` are used unchanged, except for one line (below).
- `canvas/`: a windowed Bevy app (`spike_node_canvas`) with the canvas, a frame-time and entity-count harness, and a script that takes screenshots, measures, and drives the **real** picking and text-editing path with synthetic `PointerInput` and `KeyboardInput` messages.
- One crate change: `prism_material::codegen::user_module_path` strips `.pgraph` like `.wesl` (commit 4032016, with a unit test). Without it the first draw panics (see Q(a)1).

Commands, from `spikes/shader_graph/`:

```sh
CARGO_INCREMENTAL=0 cargo test -p spike_pgraph_loader --features bevy/dynamic_linking -- --nocapture --test-threads=1
CARGO_INCREMENTAL=0 cargo build --release -p spike_node_canvas
./target/release/spike_node_canvas --script bench              # frame times (a window opens)
./target/release/spike_node_canvas --script interact           # picking and typing under scale
./target/release/spike_node_canvas --script shots --offscreen 2 --shots ../../docs/img/v0.7.0
./target/release/spike_node_canvas --script manual             # drag to pan, wheel to zoom
```

## Results (a): `.pgraph` as a shader source

### 1. Import path and `user_module_path`: works, with a one-line change ✅

`Shader::from_wesl(text, "materials/stone.pgraph")` builds its import path as `/materials/stone`: Bevy drops **any** extension (`Path::with_extension("")`, `bevy_shader-0.20.1/src/shader.rs:176-213`), so a graph is importable like a `.wesl` and the module path `package::materials::stone` works.

The one place that did not know `.pgraph` is Prism's `user_module_path`, which strips `.wesl` and `.wgsl` only. Before the change, the first use panics in the template codegen (test `user_module_path_knows_pgraph`, measured before the commit):

```
user_module_path("materials/stone.pgraph") = package::materials::stone.pgraph
thread panicked at prism_material/src/plugin.rs:90: surface material codegen: invalid user module: `package::materials::stone.pgraph`
```

With the change (two `strip_suffix`, one for `embedded://`) all three routes work.

### 2. The three routes draw exactly what the hand-written twin draws ✅

The twin is `stone_ref.wesl`, written with the same statements the compiler emits (`let col = ..; s.base_color = col; s.roughness = 0.6;`). `Tolerance::Exact`, 256x256 sphere in the standard preview scene:

| Route | What loads | Result |
|---|---|---|
| **Typed host**: `#[material(shader = "materials/stone.pgraph")]` on `Stone` | the file as a `Shader` (loader on the extension, picked by asset type) | max 0/255, mean 0.0000, 0 differing pixels; control (another gain) differs by up to 102/255 |
| **Graph owns the layout**: `load::<DynamicSurfaceMaterial>("materials/stone_dyn.pgraph")` | the file as a `DynamicSurfaceMaterial` (it only parses: properties become the `DynamicSurfaceDef`), and `register_def` loads the same path as a `Shader` | 0/255; the defaults of the graph reach the material (`tint = LinearRgba(0.62, 0.58, 0.52, 1)`) |
| **`.mat.ron` whose `shader:` is a graph** (the layout comes from the RON, so `graph:` is sugar for this) | the existing `DynamicMatLoader` plus the `Shader` loader | 0/255 |

The derive accepts the `.pgraph` path with no change (the `shader` attribute is a string). Pictures: [`shader-graph-pgraph-typed.png`](../img/v0.7.0/shader-graph-pgraph-typed.png), [`shader-graph-pgraph-dynamic.png`](../img/v0.7.0/shader-graph-pgraph-dynamic.png).

The loader must be registered **before** `add_surface_material_asset::<Stone>()` (registration loads the shader at once).

### 3. Two loaders for `DynamicSurfaceMaterial` are ambiguous ⚠️

`DynamicMatLoader` has no extension and is picked by type; the graph's material loader is also a loader for `DynamicSurfaceMaterial`, with extension `pgraph`. For `x.mat.ron` nothing settles the choice by extension, and Bevy takes **the last registered loader** for the type, with a warning (`bevy_asset-0.20.1/src/server/loaders.rs:218-229`). Test `loader_registration_order_matters`: with the graph plugin last, a plain `.mat.ron` fails with `error[graph::syntax]: Unexpected missing field named version in Graph`. Fix for G1: one loader per asset type (the existing one branches on the path extension, and handles `graph:`).

A related effect: when a reload fails (for example a graph compile error), Bevy retries it as an **untyped** load, which picks the loader by extension, that is, the material loader, on a graph that is a typed host's shader. It must refuse `host: Some(..)` quietly.

### 4. The gate catches a broken graph, with the limits of naga ✅/⚠️

One `Shader` per graph, so the gate treats it like a `.wesl`: it recomposes the dependents on the CPU, rejects, and puts the last good source back **in the same frame** (test frames are captured one per frame from the bad edit: every one equals the last good image). What each kind of error looks like after the source map (generated line and column to the node, then to the line of the node in the `.pgraph`):

| Error | Reported by | Position | Maps to a node? |
|---|---|---|---|
| WESL syntax error inside an `Expression` node | the gate (wesl parser) | `stone.pgraph:10:26`, the exact token | **yes**: node `bad`, graph line 14 |
| a `Property("boost")` the Rust host does not have | `prism::binding` (`validate_user_module`) | `7:54`, the exact name | **yes**: node `gain`, graph line 12 |
| the same edit also gives naga's own error | the gate (naga) | `5:1`, the `fn surface` line | no (function level) |
| a type error: `roughness` fed with a `vec4` | the gate (naga validation) | `5:1`: *Function 'surface' is invalid: the type of [5] doesn't match the type stored in [12]* | **no**: nothing in the source map covers it |
| a wire from a node that does not exist | the graph compiler, in the loader | none needed | yes: node `out`, port `roughness`; the loader fails, Bevy keeps the shader it has, the gate never sees it |

So the source map (with columns, innermost span wins, tested) is what turns syntax and binding errors into nodes, but **naga's validation errors only name the function**: every `graph::type` error has to come from the graph compiler's own type pass (proposal §3.1 pass 3 is therefore required, not an optimization). A fixed graph is applied after a rejection (test `fix_after_rejection_is_applied`).

### 5. Hot reload: one reload per edit, but a no-op edit still rebuilds ⚠️

Counts for one edit of the file (`roughness: Const(0.6)` to `Const(0.15)`) of a typed-host graph:

| | Count |
|---|---|
| loader runs | 1 |
| `AssetEvent<Shader>::Modified` | 1 |
| gate checks | 1 (1 composition, pipeline `prism_material_stone_main`) |
| pipelines rebuilt / new | 1 of 3 (the one with the shader in its closure) / 0 (same cache id, new `RenderPipelineId`) |
| pixels | equal (0/255) to the twin with the same edit: no stale pipeline |

For a graph loaded as both asset types, one edit runs each loader once (Shader +1, material +1) and sends one `Modified` of each, and the gate checks once.

A layout change (a property added and used in the same edit) converges with no rejection: `checked 2, accepted 2, rejected 0, retried 0`; the new `prism_generated::stone_dyn` module and the user module arrive in an order the gate accepts (test `dynamic_layout_change_converges`).

**But an edit that changes no text still rebuilds.** Moving a node (only `at:`) gives an equal `key`, the gate skips it (`same_source`, checked +0), and still **1 of 3 pipelines is rebuilt**: Bevy's `extract_shaders` calls `PipelineCache::set_shader` on every `Modified` and re-queues the dependents even if the source is identical (`bevy_render-0.20.1/src/render_resource/pipeline_cache.rs:947-990`). The same goes for the echo of the editor's own save and for an edit of a param default (the file changes, the text of the shader does not). The proposal's table (§3.1: "position of a node, a comment, a group, a reroute: ... new pipeline? no") and its performance target ("move a node: 0 pipeline rebuilds, 0 shader assets replaced") do not hold with a plain loader.

Two mitigations were tried:

| Mitigation | Result |
|---|---|
| Veto the echo in the loader (`Err(Echo)` when the text is what the editor just saved) | **Rejected.** 0 rebuilds, but 2 `error!` lines per echo, the handle's `LoadState` becomes `Failed`, and Bevy's untyped fallback runs the other loader, which on the dynamic route **replaced the live material by the file's defaults** (runtime values lost). |
| **No-op guard**: a system after `AssetEventSystems` and before `ShaderGateSystems`, with its own `MessageCursor`, that remembers the hash of each `.pgraph` shader's source and removes an unchanged-text `Modified` from the message queue (drain, write back the rest) | **Works.** Move a node: dropped 1, extraction sees 0 `Modified`, **0 rebuilt**, gate checked 0, pixels unchanged; a real edit afterwards is gated and rebuilds 1 as before. The whole `hot` suite also passes with the guard on for every test (`PGRAPH_GUARD=1`). |

The material side of the echo needs nothing new: the loader records the text in `LoadLog` and the editor's save puts its hash in `SavedHashes`; `MatHotReloadPlugin` then gives the material its pre-reload value back (test `dynamic_echo_keeps_runtime_values`: own saves ignored 1, Shader events dropped 1, rebuilt 0, the runtime `gain` survived; an unannounced external edit does reset it). The guard's weak point is message surgery: it must run before every other reader of `AssetEvent<Shader>` that cares (the gate and the render world's extraction do), so G1 should productize it in `prism_shader` with a test, and file an upstream request ("skip a `Modified` whose source is unchanged").

### 6. The proposal's format, read with serde and ron 0.12.3 ✅ with four changes

The whole §2.5 sample (`moss_stone.pgraph`: 27 nodes, 6 properties, groups, comments, `//` comments) reads, including `From("tint", "rgb")` next to `From("rgb")`, `Const((0.0, 1.0, 0.0))` and the keyed port map `in: (a: .., b: ..)`. What it took:

1. `Option` fields written without `Some(..)` (`contract: "surface@1"`, `label: "x"`, `ui: Range(..)`) need `Options::with_default_extension(IMPLICIT_SOME)`.
2. A keyed port map is read with `deserialize_any` (`deserialize_map` insists on braces).
3. Hand-written enum visitors read the variant name with `deserialize_identifier`, not `String`.
4. serde's `deserialize_any` **loses the name of `I32(4)`**: it arrives as the tuple `(4)`. So the reader must not derive `Lit`: build it on `RawValue`s and `prism_asset::value::Lit` (`Call("I32", [4])`), as `.mat.ron` does. That also gives the line of every node for diagnostics (the `RawValue` offsets technique), which the spike approximates by searching `id: "x"`.

Errors from the derived reader already carry `line:column` and a list of the variants expected, which is the "did you mean" material.

## Results (b): the canvas

The window is 1400x900 logical px (2800x1800 physical, scale factor 2), `AutoNoVsync`, release build, Metal. Every node box has a title, a port dot on each side, a `FeathersNumberInput` and a `FeathersTextInput` in its container (the real Feathers scenes); every wire is a `UiMaterial` node covering its bounding box and drawing a 32-segment Bezier distance field in the fragment shader (`wire.wesl`), behind the boxes. Pan and zoom are one `UiTransform` on the canvas node (scale around its center, translation corrected so that `screen = zoom * p + offset`).

### 1. Entity count and cost

| | Entities | UI nodes | Per node box |
|---|---|---|---|
| empty canvas (Bevy + Feathers + camera) | 489 | 4 | |
| 200 nodes, labels only | 1,889 | 1,404 | 7 UI nodes |
| 200 nodes, Feathers inputs, no wires | 6,289 | 2,804 | **14 UI nodes, about 29 entities** |
| 200 nodes, inputs and 228 wires (the full spike) | **6,517** | 3,032 | about 30 entities per node in total |
| 400 nodes with 463 wires | 12,552 | 6,067 | |

The proposal estimated about 25 entities per node (5,000 at 200); measured 29 without wires and 30 with them (about half of them are not UI nodes: the observers Feathers puts on each widget). 800 `Text` and 800 `EditableText` for 400 nodes.

Frame time, `AutoNoVsync`, 240 frames per row, average in ms (main-world CPU is the time from `First` to `Last`, which excludes the render world):

| Scenario | frame, empty canvas | frame, 200 nodes | main-world CPU, empty / 200 nodes |
|---|---|---|---|
| idle, whole graph in view (zoom 0.28) | 1.41 | **3.12** (p99 3.84) | 0.89 / 1.23 |
| idle, zoom 1.0 (about 20 nodes in view) | 1.42 | **2.34** | 0.89 / 1.16 |
| idle, zoom 2.5 (about 3 nodes in view) | 1.43 | **2.24** | 0.89 / 1.13 |
| **panning every frame** (whole graph) | 1.40 | **3.81** | 0.87 / 1.25 |
| **zooming every frame** (0.3 to 2.5) | 1.46 | **3.17** | 0.88 / 1.27 |
| same, 200 nodes without wires (idle fit, pan) | | 2.98, 3.75 | |
| same, labels only (idle fit, pan) | | 2.35, 2.90 | |
| same, 400 nodes (idle fit, pan, max) | | 5.46, 7.37, 42.4 (one spike) | 1.87 |

Readings:

- **The proposal's target holds**: "editor open, 200 nodes, nothing changing: at most 1 ms of CPU per frame more than the inspector alone" is **+0.25 to +0.35 ms** of main-world CPU, and +0.8 to +1.7 ms of whole-frame time (render extraction and the GPU grow with what is on screen, not with the tree: zoomed in on 3 nodes the frame is 2.24 ms against 3.12 with everything visible).
- Zooming is as cheap as idling (3.17 vs 3.12): a `UiTransform` change does not re-shape text.
- Panning costs +0.7 ms over idle, almost all in the render world (the UI extraction of 3,000 nodes), 0.02 ms in the main world.
- Wires: +0.14 ms for 228 of them. The Feathers inputs are most of the cost (labels only: 2.35, with inputs: 2.98).
- 400 nodes still run at 5.5 ms idle; there is no culling of off-screen nodes in the tree, so cost is about linear in node count.
- **`UiScale` as the zoom is not an option**: same idle numbers, but zooming every frame is **8.85 ms** (7.45 ms of main-world CPU: layout and text shaping of the whole tree again) against 3.17 ms with `UiTransform`.

### 2. Text under zoom: a scaled bitmap, legible to about 3x

`bevy_ui_render` applies the node's affine transform to the glyph quads: text is rasterized at its layout size and the zoom scales the bitmap. Screenshots (the UI rendered to an image, see the notes) at the same view:

| View | Picture | Reading |
|---|---|---|
| zoom 0.2, scale factor 2 | [`zoom_0.2-dpr2`](../img/v0.7.0/shader-graph-canvas-zoom_0.2-dpr2.png) | node boxes and wires are clear; text is below legibility. The HUD (not on the canvas) stays sharp. |
| zoom 0.5, scale factor 2 | [`zoom_0.5-dpr2`](../img/v0.7.0/shader-graph-canvas-zoom_0.5-dpr2.png) | titles readable, field text marginal |
| zoom 1.0, scale factor 2 | [`zoom_1.0-dpr2`](../img/v0.7.0/shader-graph-canvas-zoom_1.0-dpr2.png) | sharp |
| zoom 3.0, scale factor 2 | [`zoom_3.0-dpr2`](../img/v0.7.0/shader-graph-canvas-zoom_3.0-dpr2.png) | **soft but fully legible** (the glyphs are 3x an already 2x bitmap) |
| zoom 2.0, scale factor 1 (a non-retina screen) | [`zoom_2.0-dpr1`](../img/v0.7.0/shader-graph-canvas-zoom_2.0-dpr1.png) | readable, visibly blurred |
| zoom 3.0, scale factor 1 | [`zoom_3.0-dpr1`](../img/v0.7.0/shader-graph-canvas-zoom_3.0-dpr1.png) | blurred; fine for reading a label, not for editing a number |
| zoom 3.0 with `UiScale` as the zoom (comparison) | [`zoom_3.0-uiscale-dpr2`](../img/v0.7.0/shader-graph-canvas-zoom_3.0-uiscale-dpr2.png) | **crisp** text, but the HUD scaled too (it overlaps the graph: `UiScale` is global), wires slightly polygonal, and the 8.85 ms zoom cost above |
| whole graph | [`fit-dpr2`](../img/v0.7.0/shader-graph-canvas-fit-dpr2.png) | the structure reads; no text |

The wires are drawn in the fragment shader and stay sharp at every zoom (their width scales with the node).

### 3. Picking and typing under a scaled canvas: correct ✅

The script sends **real** pointer and keyboard messages (`PointerInput` through the hover map and the UI picking backend; `KeyboardInput` through `InputFocus`), at zoom 0.5, 1.0 and 2.0, to node 100 (21 checks, all pass):

| Check | Result at 0.5, 1.0 and 2.0 |
|---|---|
| a click at the center of the number input (the screen position taken from `UiGlobalTransform`) focuses its `EditableText` | pass: the focused entity is the input |
| select all, type `42`, Enter in the next frame | pass: `ValueChange<f32>` reports 42 |
| click near the left end of a text input holding `hello world`, type `X` | pass: `heXllo world` (the caret lands where the click was; Bevy's text input inverts `UiGlobalTransform`) |
| click near the right end, type `Y` | pass: `hello worldY` |
| left drag of (40, 20) on the canvas background | pass: the view moved by exactly (40, 20) |
| wheel over the background, and over a node's number input | pass: zoom 0.5 to 0.65, 1.0 to 1.3, 2.0 to 2.6 (the scroll bubbles through the Feathers widget, no handler eats it) |

Things the script had to learn, which G5 and G6 will meet too:

- **Wires must be `Pickable::IGNORE`.** The first run failed the drag test (offset moved by (0, 0)): the bounding box of each wire is a UI node, it sits over the gaps between boxes and takes the pointer. This is the proposal's "wires are not pickable" made concrete; the CPU hit test stays in the canvas.
- A number input commits the text it has when Enter arrives; typed characters are queued edits applied in `PostUpdate`, so Enter in the same frame commits the old text (`ValueChange` reported 0). Enter a frame later reports 42.
- `ValueChange<f32>` fires **twice** for one commit; `NumberInputValue` is not updated by the widget (the app owns the value and writes it back).
- With `AutoNoVsync` a frame takes 1 ms, so scripted clicks count as double and triple clicks (the whole text got selected); the interaction script runs at 50 ms per frame.
- Window screenshots come back black when the screen is locked (the project already knows this, `bevy_prism::example`): the UI renders to an image with scale factor 1 (any other value gives a black image in 0.20.1), and the display scale is `UiScale` for the screenshots.

## Consequences

### G1 (format and compiler, loaders)

1. **One loader per asset type.** Extend `DynamicMatLoader` to branch on the path extension (`mat.ron`, `pgraph`), declare both, and add `graph:` there; make the graph loader refuse `host: Some(..)` quietly (it is retried untyped after a failed reload). Test: plugin order must not matter.
2. **`user_module_path` is done** (4032016). Add `file_dependencies` for the user `.wesl` modules a graph imports (the spike's loader sets none; `bevy_shader`'s `ShaderLoader` scans imports and loads the candidates).
3. **A no-op guard for Shader reloads** in `prism_shader` (the spike's `NoopShaderGuard`, about 60 lines), or the hot-reload table and the performance target of §3.1/§4.6 must say that a moved node, an own save and a default-only edit cost one rebuild of the affected pipelines. The `dynamic` material side reuses `LoadLog` and `SavedHashes`.
4. **The graph type checker is mandatory** and owns every `graph::type` diagnostic; the source map (columns, innermost node) covers syntax errors of `Expression` nodes and `prism::binding` errors, and a naga error at the function level is reported as "in the generated `surface()`" with the Show-code view.
5. **The reader** is built on `RawValue` and `prism_asset::value::Lit` with `implicit_some`, not on a derived `Lit`; the spike's `graph.rs` shows which visitors work for the rest (the keyed port map, `From` with an optional port).
6. `PgraphPlugin` goes before the typed materials are registered; the generated module for `host: Some(..)` is the host's name.

### G5 (canvas)

1. `UiTransform` for pan and zoom (as `graph_view` does), and the **zoom range is a policy**: 0.25 to 2 (3 on a scale-factor-2 display), and **below about 0.4 the node collapses to its title bar** (no port labels, no controls: they are unreadable and are most of the entities' render cost). Do not use `UiScale` as the zoom.
2. Entity budget: 14 UI nodes and about 30 entities per node with a number and a text input; the proposal's fallback (collapse below a threshold) is also the cull. 200 nodes are fine; 400 are 5.5 ms idle, so a visibility cull of off-screen nodes is worth a bead only if graphs that large matter.
3. Wires: one `UiMaterial` node each, `Pickable::IGNORE`, hit-tested on the CPU; reuse `wire.wesl` and `WireMaterial` (below).
4. The picking path needs no workaround under scale: node drag, port press and marquee can use ordinary pointer events and `UiGlobalTransform`.

### G6 (tools)

1. Number inputs: the app owns the value (write `NumberInputValue` back), `ValueChange` fires twice per commit (dedupe by value), Enter commits what was applied before the frame. Text inputs and the search box work under scale with no change.
2. UI scripts for `graph_basics` should reuse the spike's harness (synthetic `PointerInput`/`KeyboardInput`, paced in real time, screenshots through an image).
3. The Problems list: syntax and binding errors name a node; type errors come from the compiler.

## What is reusable

For G1 (do not promote yet; the code is written for a spike, one-off names included):

- `spikes/shader_graph/loader/src/graph.rs`: the `Wire` and `Ports` visitors, the `Ctx` compiler skeleton (schedule, let or inline by use count and label, `fresh_name` rules) and the **`SourceMap` with column spans and `lookup`**, tested through the real gate.
- `loader/src/lib.rs`: the registry shape (text, map and key per path), `map_shader_errors` (a `ShaderError` of a generated shader back to a node), `NoopShaderGuard` (the guard of Q(a)5).
- `loader/tests/common/mod.rs`: `generations`, `rebuilt` and `added` (detect a rebuilt pipeline by its `RenderPipelineId`: the "+0 pipelines" assertions cannot see a rebuild under the same cache id), the extraction probe, and the helper that counts `AssetEvent`s by path. `tests/hot.rs` is the template of the future `prism_asset/tests/graph_hot.rs`.

For G5:

- `canvas/src/main.rs`: the view math (`screen = zoom * p + offset` as a `UiTransform` on a centered canvas), the zoom-around-cursor handler, the synthetic input helpers (`pointer_move`, `pointer_button`, `key`, `screen_point` from `UiGlobalTransform`), the script runner with measurement (frame time percentiles, entity counts) and the offscreen screenshot path.
- `canvas/src/wire.wesl` and `WireMaterial`: a Bezier wire as one `UiMaterial` node (uniform of 12 floats, sharp at every zoom).

## Notes

- The spike's `Cargo.lock` is a copy of the main one, so it resolves the same versions; its `target/` was 3.7 GB and was deleted at the end of the session.
- Two things were measured but are not in this document's tables because they are noise at this scale: compile time of the spike's graph (microseconds) and the cost of the source map.
