# Inspector: panels, error overlay and the headless model

This guide shows how to open the Prism inspector in a game, what each panel does, how to edit and save a material live, and how to use the same model in tests, without UI. The design and the deviations are in [`docs/phase-4-design.md`](../phase-4-design.md) (§5 and "Deviations (Wave 4)").

> Baseline: Bevy **0.20.1** and Prism 0.4.0 (Phase 4). The UI uses Bevy's Feathers, which is still new; the model (`prism_inspector_core`) does not depend on it. Not sure which derive you need? See [choosing a contract](contracts.md).

This guide assumes the [materials guide](materials.md) and the [debug guide](debug.md).

![The Materials panel in the grass example](../img/phase-4/inspector_materials.jpg)

## 1. Enabling: the `inspector` feature

```toml
[dependencies]
bevy_prism = { path = "…", features = ["inspector"] }
```

```sh
cargo run -p bevy_prism --example grass --features inspector
```

The feature pulls in `bevy/ui` and `bevy/bevy_feathers` and also enables `debug` and `assets`. With it, `PrismPlugins` already includes `InspectorPlugin`: there is nothing to register.

| Key | Effect |
|---|---|
| `F12` | shows/hides the inspector |
| `F5` | next view mode (Prism's, then those of the `bevy_dev_tools` overlay, and back to `Lit`) |
| `F6` | toggles the NaN/Inf detector |
| `F7` | moves the pixel inspector to the first NaN |
| click on the scene | pixel inspector on the clicked pixel (clicks on the UI don't count) |

`PRISM_INSPECTOR=1` opens the inspector at startup; `PRISM_INSPECTOR=Buffers` (or another panel) opens straight into it.

The panel is as tall as the window (it follows a resize). Each panel scrolls vertically with the mouse wheel or trackpad and has a scrollbar when its content does not fit. The example windows are resizable, and `F11` toggles borderless fullscreen.

**Cost.** When closed, the inspector only collects errors (for the overlay). When open, in `grass` in release, the main world CPU time goes from 1.5 ms to 2.2–2.4 ms per frame. Per-job GPU timings stay enabled while it is open, which costs one compute pass per dispatch.

## 2. The panels

### Materials

The panel lists typed materials, dynamic ones and Bevy's `StandardMaterial`s. Each row shows the type and the file; a `*` marks unsaved edits.

For the selected material, each field has a widget based on its type:

| Type | Widget |
|---|---|
| `f32` with a range (`#[param(range = a..=b)]`) | slider |
| `f32` without a range | numeric field |
| color (and `vec4` with `ui = "color"`) | color picker (below) |
| `vec2/3/4` | `vec_input` (x/y/z/w fields) |
| `bool` | checkbox |
| enum (`#[variant]` with a `GpuType` enum) | drop-down with the variant names |
| `blend` | drop-down with the seven kinds; `Masked` also shows a cutoff slider |
| texture | the path (read-only) |

The drop-downs are Feathers `FeathersSelect`s; their popup opens above the panels.

**Color picker.** A color param shows a small swatch, an editable hex field and a **linear** button.
- Clicking the swatch opens the Feathers color popup (`FeathersColorInput`): a wheel, an R/G plane or an H/S plane, RGB and HSL sliders with numbers, alpha, a hex field and the recent colors. `Esc` or a click outside closes it. Edits go through `SetParam` like any other control, so the preview, the scene, "inherit" and Save / Save as work the same.
- The hex field takes `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA` (the `#` is optional) and applies on `Enter` or when you leave the field; a hex without alpha keeps the current alpha, and a bad one goes back to the current color. `#RRGGBBAA` is shown only when alpha is not 1.
- **linear** unfolds four unbounded number inputs (R, G, B, A) for precise values and **HDR values above 1** (an emissive of `5.0`).
- **Color space.** Params are **linear**; the swatch, the popup and the hex field are **sRGB** (gamma-encoded), converted with the exact sRGB transfer function. The linear row shows the param's own values. The popup and the hex field cannot represent a value above 1 (the hex shows it clamped), so edit HDR values in the linear row; opening the popup or tabbing through the hex field never rewrites a value.
- Feathers 0.20.1 has HSL (wheel and H/S plane), not HSV; the popup's mode (wheel, RGB or HSL) is remembered across pickers.
- The panel does not rebuild itself while a color popup is open (the first edit would change the field's source tag and close it); it catches up when the popup closes.
- In code: `bevy_prism::inspector::widgets::color_picker` (`spawn_color_picker`, the `ColorChange` event, `to_hex` / `parse_hex`). The linear number inputs carry `ParamWidget { part: Part::Channel(i) }`.

**Preview.** Above the params, the selected material is drawn on a sphere (180 px). A camera of its own renders a UV sphere with one directional light on its own render layer (`PREVIEW_LAYER`, 30), into an image that a `ViewportNode` shows. The sphere holds the **same** material asset the panel edits, so a slider (or any `SetParam`) shows in the preview on the next frame. The scene is built the first time the Materials panel is open and its camera is inactive whenever that panel (or the inspector) is not visible, so it costs nothing otherwise. A material that cannot be previewed (a type not registered with `add_surface_material_asset`, or one that no longer exists) shows the reason instead. In the headless model: `InspectorCommand::PreviewMaterial(Some(id))` / `None`, and the `MaterialPreview` resource (camera, mesh, target image, status).

**2D materials** (`2d` feature, prism-0cz.43). `SurfaceMaterial2d`, `SpriteSurface` and the dynamic 2D material appear in the same list and are edited the same way (sliders, drop-downs, Save, Save as, Reset, `AssignMaterial`). Their detail pane has a "draws as 2D" (or "sprite") line instead of the lighting model, and the pipelines are `prism_material_<name>_2d` / `_sprite`. The preview scene is 3D, so for these the preview slot says "no preview for 2D materials" (a 2D preview is a v0.5.2 bead). Use `add_surface_material_2d_asset`, `add_sprite_surface_asset` and `DynamicSurfaceMaterial2dPlugin` (see the [2D guide](2d.md) §4); the types registered only with `add_surface_material_2d` are listed and editable, but have no file. The `material2d` example shows it: `cargo run -p bevy_prism --features 2d,inspector --example material2d`.

Note: once opened, the preview adds a second `Camera3d` to the app (inactive when hidden). Systems that use `Single<&Camera>` should filter by their own marker, as the examples do.

Next to each field is the source of the value: `file`, `inherited from <parent>`, `default` or `code`. The "inherit" button resets the field to the parent's value, or to the type's `Default`.

**Save.**
- On a material that came from a `.mat.ron`, the button uses save-back: only the changed lines are rewritten, and the comments are kept ([materials guide](materials.md)).
- On a material created in code, the button is "Save as…" (decision P2). It opens a path dialog: the field starts at `materials/<name>_inspector.mat.ron`, you type the asset path (`.mat.ron` is added if missing), a line under it says whether the file is new or already exists (Save overwrites it), and Save / Cancel (or `Esc`) closes it. The new file has all the fields and the `type:`.
- `StandardMaterial` is editable, but cannot be saved.

The "pipelines" section shows the `prism_material_<name>_*` passes and the state of each one.

### Compute

The panel lists the jobs with their state (`ok`, `pending`, `paused`, `quarantine`, `error`), stage and average GPU time. For the selected job, it shows:
- a chart of the last 120 timings;
- Pause, Resume and "1 frame" (runs the jobs paused by the inspector once);
- the thread inspector: pick the `gid.x` and click "Inspect thread". The report shows the `watch_*` values and the elements read before and after the dispatch, field by field when the element is a struct.

![Compute](../img/phase-4/inspector_compute.jpg)

### Buffers

The panel lists the storage buffers, with the element type, the element count and the jobs that use them. The selected buffer is shown in a per-field table, with columns from the `GpuType`'s WGSL declaration.

The table is virtual: only the visible rows exist, and only they are read from the GPU (a range read). It scrolls through the 1M blades of `grass` with no visible cost; use the mouse wheel. Below the table are the NaN/Inf count in the rows read and a bar chart of the first `f32` field.

![Buffers](../img/phase-4/inspector_buffers.jpg)

A buffer created without `BufferUsages::COPY_SRC` cannot be read back: the panel (and the thread inspector, for a job's bindings) shows "not readable (no COPY_SRC)" instead of values, and the app keeps running. `GpuBuffer`s, `MaterialGlobals` and the instance arrays have `COPY_SRC`; add it with `GpuBufferDesc::add_usage(BufferUsages::COPY_SRC)` if you override the usage.

### Textures

The panel lists the live `Image`s and shows the selected one with channels (R/G/B/A), mip and exposure. The viewer draws:
- 2D textures with a sampler (`Rgba8`, `Rgba16Float`, `R8`, ..);
- 2D textures a sampler cannot filter (`R32Float`, `Rgba32Float`), with `textureLoad`; a single-channel format is drawn gray;
- 2D **array** textures and **3D** textures, one **layer** or **slice** at a time (the number field next to `mip`).

Integer and depth formats, cube maps and 1D textures have no viewer ("no viewer: ..." says why), but the readout below still works.

**Texel readout.** With the cursor over the image, or with the manual row (x, y, layer or slice, mip, **Read**), the panel shows the texel value:
- an image with a CPU copy that tracks the GPU (loaded from a file, filled by code) is read from the CPU, immediately;
- everything else is read **from the GPU**: render targets and storage textures (their CPU copy is only the initial fill), any `mip > 0`, images without CPU data, formats `Image::get_color_at` does not know. A one-thread compute pass `textureLoad`s the texel into a 16-byte buffer, which is mapped without blocking, so the value arrives 2-3 frames later (`reading from the GPU...` until then, `(GPU)` after). It needs `TEXTURE_BINDING` in the image's usage (a render target always has it) and not `COPY_SRC`; 2D, 2D array and 3D textures of float, integer and depth formats are supported. Only the channels the format has are shown (`R32Float` shows one value, integer formats show exact integers).
- When it cannot read the texel, the readout says why (out of range, no `TEXTURE_BINDING`, cube map, multisampled, ..) instead of failing.

With A checked, alpha composites the color over a checkerboard: where alpha is 0 you only see the checkerboard. Uncheck A to ignore alpha and see opaque RGB.

Every app with text has font atlas pages (Bevy's `FontAtlasSet`, 512×512 `Rgba8UnormSrgb`). They appear in the list with "(font)". Such a page has white glyphs with coverage in alpha, and the rest is transparent. In the viewer it is almost all checkerboard, with tiny glyphs in a corner. That is why the initially selected texture is the first 2D one that is not an atlas.

![Textures: the scene's offscreen image in grass](../img/phase-4/inspector_textures.jpg)

### Graph

The panel shows the `prism_graph` DAG in final order: jobs, render systems and consumer materials, with the stage (`*` = inferred) and the edges (RAW/WAR/WAW). The graph is fitted to the panel by an automatic zoom (a layer with many nodes no longer runs past the width). Drag to pan the view and use the wheel to zoom; that stops the automatic fit until you press **Fit**.

![Graph](../img/phase-4/inspector_graph.jpg)

### Nodes

The shader graph editor (session G5 of the shader graph, [`shader-graph.md`](shader-graph.md)). It is called Nodes because "Graph" is the GPU DAG above. The tab lists the `.pgraph` files under the asset folders (kind and file; `*` marks a graph with unsaved edits), opens one when you click its row, and shows the open graph's properties and defaults, how many nodes and wires it has, the time its last compile took and the first error. **Undo**, **Redo** and **Rescan files** are buttons; **Open canvas** opens the canvas.

`PRISM_INSPECTOR=Nodes` opens the inspector on this tab. The example `graph_editor` shows it working: `PRISM_CANVAS=1` also opens its graph and the canvas at startup.

**The canvas** is an overlay over the rest of the window; the inspector column stays visible at its right. **Maximize** switches between the inset overlay and the whole area left of the inspector, **Frame all** fits the graph, and `Esc` (or **Close**) closes it. A closed canvas costs nothing: its systems skip it. Nothing is saved to disk yet (Save is the next session's): an edit is compiled at once and applied to the running app, so the material on screen follows it.

![The canvas with a graph built on it](../img/v0.7.0/shader-graph-editor-built.png)

| Gesture | Effect |
|---|---|
| middle drag, or Space + drag | pan |
| wheel or pinch | zoom around the pointer (0.25 to 2; to 3 on a scale-factor-2 display) |
| drag from an output port | a ghost wire; drop on a port (or on a node: its first input the value fits) to connect |
| drop that wire on empty canvas | the search, filtered to the nodes that take that type; the one you pick is added and connected |
| drag from a connected input | picks the wire up: drop it on another input to move it, on empty canvas to delete it |
| click, Shift or Cmd + click | select, extend the selection; a click on a wire selects the wire |
| drag a node | move the selection (snaps to 8 canvas units; `Alt` turns the snap off) |
| drag on empty canvas | marquee selection |
| Space (a tap) or right click on empty canvas | the search and add palette |
| `Delete`, `F`, `A` | delete the selection, frame the selection, frame everything |
| Cmd + `Z`, Cmd + Shift + `Z`, Cmd + `A` | undo, redo, select all |

Ports are colored by type (float green, `vec2` cyan, `vec3` yellow, `vec4` and color orange, integers blue, `bool` red, matrices purple, textures pink, unknown gray). A wire that needs a conversion (an `f32` into a `vec3`, a `vec4` into a `vec3`) shows a small badge in the middle. Below a zoom of 0.4 a node is only its title bar (the port labels and values are unreadable there, and most of the cost), and you cannot wire; select, move and delete still work. A node with an error has a red border (a warning, amber).

**The palette** (Space, right click, or a dropped wire) is a text field over a list: fuzzy matching over the name, the category and the keywords, arrows to move, `Enter` to add, `Esc` to close. It lists every node the graph can add: the compiler's intrinsics, the library's `@node` functions, the subgraphs under the asset folders (with their own ports), one entry per property of the graph (`Property: tint`, `Switch: quality`), the fields of the contract's inputs, the constants, **Color** (a swatch that makes a constant `Rgba`) and the output nodes the graph does not have yet. **Refresh** looks at the node folders and the `.pgraph` files again (a `.wesl` created after startup); the list follows the library's changes.

![The palette opened from a dropped wire](../img/v0.7.0/shader-graph-editor-palette-typed.png)

A wire is never made if it would close a loop, if the port does not exist, or if the input fails the type check (the canvas does nothing and the model says why). One gesture is one undo step (a drag, a move, a wire), up to 100.

**The model has no UI**: `prism_inspector_core::graph::{GraphEditor, NodesPanelCommand}` (`AddNode`, `Connect`, `Disconnect`, `Reconnect`, `SetConst`, `Move`, `Delete`, `Group`, `Undo`, `Redo`, `Open`, the selection). Each command edits the graph, recompiles it and queues the result for the `ApplyGraph` system, which replaces the graph's `Shader` and records the source map, so a moved node rebuilds nothing and a changed wire rebuilds the pipelines that use it. Scripts and tests send the same messages the canvas does (`tests/graph_editor.rs`, `tests/node_canvas.rs`, the `graph_editor` example).

### Errors

The panel lists the errors with source, owner and count:

| Source | Where it comes from |
|---|---|
| shader | the gate and validation (file:line:column) |
| pipeline | pipelines in `Err` in the `PipelineCache` |
| GPU | wgpu errors delivered to Prism's handler |
| job | `JobStatus::Error` |

"Open …" invokes the editor: `$PRISM_EDITOR`, with `{file}`, `{line}` and `{col}`. The default is `code -g {file}:{line}:{col}`.

### Particles

The panel lists the registered `ParticleModule` types (`add_particle_module::<M>()` or `add_vfx_module::<M>()`) with their assets, and edits the selected asset **live**: every control writes the field by name into `Assets<M>`, so the next frame's simulation step bakes it into the module's params uniform (a uniform write, never a pipeline rebuild). Each field of the schema gets a widget by type: a slider for an `f32` with a range, a number input, the [color picker](#materials) for a `LinearRgba` (or a `vec4` with `ui = "color"`), a `vec_input`, and the two editors below. A checkbox sweeps a preview marker along `t` in them, as a particle ages. 

![Curve editor](../img/v0.6.0/inspector_curve_editor.png)

**Curve editor** (`bevy_prism::inspector::widgets::curve_editor`, for any `ParticleCurve<f32>`). Inline, a sparkline and a summary; a click unfolds the editor in place (not a popover: it needs a wide plot inside a scrolling panel). The plot has a grid (every 0.25 in `t`, a nice step in value), labels, the zero line and the curve drawn from `ParticleCurve::sample`, the CPU reference of what the GPU bakes. Drag a key (`t` stays between its neighbours and in `[0, 1]`; **Shift** snaps to the grid), double-click the plot to add a key **on the curve**, `Delete` or right-click to remove one (never the last), or type `t` and the value. There are Linear/Smooth, six presets (constant 1, ramp up, ramp down, ease in-out, bell, pulse) and an automatic vertical range you can override with `min`/`max` (frozen while dragging).

**Segments and tangents.** The Linear/Smooth checkbox is the curve's default. Each **segment** (from a key to the next) can override it: select a key and press `Default`, `Linear`, `Smooth`, `Step` (holds the first key's value until the next key) or `Hermite` in the segment row. A `Hermite` segment is a cubic spline: the key at each end has an **in** and an **out** tangent (a slope, value per unit of `t`). A key with no tangents of its own uses the **auto** one (the slope between its neighbours, so a plain `Hermite` curve is a smooth curve through the keys; it can overshoot between them). While a `Hermite` segment touches the selected key, its tangent **handles** show on the plot (orange squares; dragging one sets both slopes while they are equal, and only the dragged one once they differ); the `in` and `out` fields set them apart and `Auto` goes back. A double-click that adds a key on a `Hermite` segment pins the neighbours' tangents too, so the shape does not move. The model is `ParticleCurve::{with_segment, set_segment, with_tangents, set_tangents, insert_on_curve, ..}` (the 64-sample table the GPU reads is baked from `sample`, so none of this changes a shader; a `Step` becomes a ramp over one sample). `.vfx.ron` writes a key as `(t, v)`, `(t, v, Segment)` or `(t, v, Segment, (in, out))` (`Segment` is `Default`, `Linear`, `Smooth`, `Step` or `Hermite`), and a curve can be introduced by `Keys`, `Smooth`, `Step` or `Hermite`, which names its default.

**Keyboard, undo and copy/paste (both editors).** `Tab` focuses the plot or the strip (the focus ring shows it); with it focused, the arrow keys nudge the selected key or stop (curve: left/right in `t`, up/down in value; gradient: left/right; **Shift** moves by the grid step, otherwise by a tenth of it), `[` and `]` select the previous and next one, and `Delete` removes it. Handles light up under the pointer and show a hand cursor. **Ctrl or Cmd + Z** undoes, **+ Shift + Z** (or `Y`) redoes, **+ C** copies and **+ V** pastes (the Undo, Redo, Copy and Paste buttons do the same). The history is **per editor** (100 steps; a drag, or a number typed and confirmed, is one step; a change that arrives from the model is not a step) and goes with the editor when the panel rebuilds; the clipboard (`EditorClipboard`, a resource) holds one curve and one gradient and is shared by every editor. An inspector-wide undo stack was not built: the Materials panel has none to share it with.

![Gradient editor](../img/v0.6.0/inspector_gradient_editor.png)

**Gradient editor** (`widgets::gradient_editor`, for a `ParticleGradient`). The strip is drawn over a checkerboard, so alpha shows, from the baked 64-sample table the simulation reads. A click unfolds it; unfolded, a click on the strip adds a stop colored as the gradient is there, handles drag (passing a neighbour reorders), `Delete` removes (never the last). The selected stop's color uses the color picker: values are linear, the swatch and hex are sRGB, HDR above 1 goes in the linear row. Presets: fire, smoke, white to clear, rainbow; and Reverse.

**HDR in the strip.** A stop above 1 (an emissive 5.0) is stored as it is and the picker's linear row edits it, but a strip can only show 0 to 1. The strip draws an **orange band along its top edge** over any part it clips, a clipped stop's handle gets an orange edge, and the summary names the peak (`HDR peak 5`). The **strip exposure** (EV, a multiplier of 2^EV on what the strip draws) brings an HDR ramp back into range, and `Fit` sets it so the brightest value is just white; it changes only the drawing, never the stops.

In code, `spawn_curve_editor` / `spawn_gradient_editor` build them, `CurveChange` / `GradientChange` announce edits, and `CurveEditor::sync` / `GradientEditor::sync` show a value that changed elsewhere. The `particle_curves` example has one emitter and the script that checks the edits by pixels:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Particles \
  cargo run -p bevy_prism --example particle_curves --features inspector
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=700 PRISM_INSPECTOR_CHECK=1 \
  cargo run -p bevy_prism --example particle_curves --features inspector
```

**By-name access** (for the VFX panel and `.vfx.ron`): `#[derive(ParticleModule)]` generates `ParticleModule::fields()` (the schema: name, type, `#[param(range)]`), `get_field` and `set_field`, which share `MatType`/`MatValue` with materials, and `add_particle_module` registers the type in the `ParticleModuleRegistry` resource, whose `ModuleEntry` lists the assets and reads and writes a field of one by name without knowing `M`. It is in `prism_particles::fields`. The same schema is what `.vfx.ron` `type:` is typed against (V4): `ModuleEntry::of_default::<M>()` / `add_particle_module_default::<M>()` add `construct`, which builds a module of `M::default()` with fields set by name into a loader's context, `ParticleModuleRegistry::find_type` resolves a `type:` (name, Rust type name or path), and `FieldType::ron_syntax()` is the template a field is written with (the panel's "add field" and error messages). See the [VFX guide](vfx.md), section 21.

**Save-back and "Save as".** A module of a `.vfx.ron` effect shows `*` in the list and the header when it differs from its file, with the fields named under the **Save** button; Save writes the effect's file (`prism_vfx::save::save_vfx`) and changes **only the lines that differ** from what the `inherits:` chain says: a value the file already has is rewritten in place, a missing one is added to the nearest struct, in the style of its neighbours, comments and order stay, the parent is never written, and a save with nothing to write does not touch the file. The same save writes the effect's **spawners** (the whole `spawn: [..]` list of an emitter that differs) and **parameter defaults** (`params: { "name": Float(..) }`), which the VFX panel edits (see there). A module built in code has no file: **Save as...** opens the path dialog and writes a new `.vfx.ron` with one emitter of that module and every field (`prism_vfx::save::save_module_as`; `inherits:` it from another effect, or add a spawner). The module must be registered with `add_vfx_module_data` (a `Default`). Writing the file makes the asset server reload the effect (with `hot_reload` on); the save records the hash of what it wrote, and a reload that brings back exactly that text is recognized as **our own echo**: an edit made while it was on its way is put back instead of being undone (`VfxSaves::{self_reloads, restored_fields}`). Any other reload is an external edit and wins, as before. The files go through `MatSaveStore`, the store of the materials' save-back, so a test points both at a temporary folder. Not saved: an effect's renderer settings and tracks (prism-9g0.55) and a code-built `Vfx` as a whole (prism-9g0.33.10, after v0.6.0).

**Used by.** Below the Save button, the effects, sets and entities that play the selected asset, with a button that selects the player in the VFX panel.

### VFX

![The VFX panel](../img/v0.6.0/vfx_inspector_vfx_panel.png)

The panel lists the `VfxPlayer`s and `ParticleEmitter` entities that are alive and, for the selected one:

- **Timeline.** Restart, Play/Pause, **Step frame** (exactly one frame, 1/60 s, forward: a forward seek this short is one simulation step; stepping back is a seek into the past, which replays in steps of up to 0.1 s and is not frame-exact, prism-9g0.31), a **Step +0.1 s** button, a **loop range** (two numbers and a checkbox: while the player plays and its clock reaches the end of the range it seeks back to the start, so a range that starts late costs a few hidden frames at each wrap) and a scrub slider over `VfxPlayer::seek`. A scrub pauses the player at that moment, so you can iterate on one instant of an explosion; with **all players of this effect** on (the default), every player of the same `Vfx` follows it, and solo, mute and parameters apply to all of them too. A seek into the past restarts and fast-forwards hidden, a seek forward fast-forwards from the current state, in steps of up to 0.1 s (a few frames, state "seeking"): it is deterministic under a fixed step, but **not frame-exact**, and "step" moves by 0.1 s for that reason (prism-9g0.31, see the deviations).
- **Solo and mute** per emitter and per track (`VfxPlayer::{mute, solo}`, parts named `VfxPart::Emitter("fire")` / `VfxPart::Track("flash")`, an unnamed track is `#<index>`). A muted emitter spawns nothing and is hidden (its particles live on); a muted track does not fire; while anything is soloed only the soloed emitters and tracks play.
- **Spawners** of each emitter (`Vfx` effects): a number per rate, per-meter rate, burst time and count, and children per parent death or hit. Editing one mutates the `Vfx` asset (`Vfx::set_spawners`): the live players keep their particles and take the new schedule on the next frame, and **Save** writes `spawn:` into the file.
- **Parameters** of the effect, edited per player (`set_named_param`): a number, a vector or a color picker; next to each, its default and **Set default**, which makes the player's current value the effect's default (`Vfx::set_param_default`, saved to `params:`).
- **Emitter types**: the numbers of every arena the selection uses: dispatches per frame, instances (and culled), slices used/total, live and drawn particles, **saturation** with its counts (refused, stolen, spawns without a slot, emits dropped) and a warning that says what to raise; for a module with colliders, the collisions, hits pending and dropped (with a warning when the hit buffer is too small); for typed events, written, delivered and **lost** (a warning when the ring overflows); and the neighbours grid. They come from `ParticleDiagnostics`, `TypeCounters` and `EventStats` through `prism_vfx::tools::VfxTools`.
- **Modules**: for each emitter, its module asset, a button to edit it in the Particles panel, and every user of that asset (which effect, which emitter, how many players).
- **Save-back**: the unsaved fields of the effect's file and a **Save .vfx.ron** button (the same as the Particles panel's).
- **GPU time per stage** in the emitter types section: each type's **spawn+update** (the simulation dispatches do both; they are named after the *module*, so types of one module split the node's time evenly), **collide**, **draw** and the shared **sort** and **frame** nodes (`prism_vfx::tools::classify_node` says which `PrismTimings` node is which stage), and a line of bars with the type's **budget use over time** (live particles over the arena budget, the last 120 frames). The open inspector turns the GPU timings on; a device with no timestamp queries says so.
- **Colliders and fields**: every `ParticleCollider` and `ForceField` with its shape, its layers, its tag and, when it moves, its measured speed (from its position in the previous frame; a jump over 10 m is a teleport, as in the collision pass).
- **Debug**: the **NaN check**, **highlight**, **gizmos** and **particles only** toggles, the **particle picker** and its readout.

![Emitter numbers](../img/v0.6.0/vfx_inspector_vfx_diagnostics.png)

**Particle picker.** Press **Pick particle** and click a particle in the scene (the click is not a pixel-inspector click). A GPU pass projects every live, visible particle with the camera's matrix, picks the one the pixel is most central on (relative to its size; the nearer wins a tie) and copies its hot and cold words into a small buffer, so one readback gives all its attributes **by name and type**, its slot, its instance and how many particles were under the pixel. It is then **followed** frame by frame (a dead particle keeps its last values and says so) until **Release**; **Freeze its player** pauses the player that owns it. What counts as "under the pixel" follows the renderer: a billboard's disc, a **stretched** particle's rectangle along its screen-space velocity (as `stretched()` places it), an **oriented** particle's quad (its `axis` and `rotation`, projected) and a **mesh** particle's bounding sphere times its size; a ribbon is picked by its width at a particle (the strip between two particles is not tested, prism-9g0.54). It needs the `debug` feature (the inspector turns it on); the request is `ParticleDebug::pick`, the answer `ParticlePick::picked` (`prism_particles::debug`), so a game's own tools can use it. A picked particle is marked with a gizmo sphere.

![The picker](../img/v0.6.0/vfx_inspector_vfx_picked.png)

**NaN and Inf in particles.** With **NaN check** on (or the material detector, `F6` / the `NanInf` mode: one switch looks at surfaces and particles), one kernel per type checks the position, age, velocity, lifetime and every `f32` attribute of each live slot and the panel names, for each emitter type, how many particles are bad and in **which attribute**; the log says it once per type and attribute. **highlight** also repairs what it finds (a bad component becomes 0, a bad lifetime 1) and paints the particle magenta, so it can be seen and picked and its module debugged.

![NaN report](../img/v0.6.0/vfx_inspector_vfx_nan_report.png) ![Highlight](../img/v0.6.0/vfx_inspector_vfx_nan_highlight.png)

**Overdraw.** The Debug bar's Mode cycle already has `Overdraw` (additive, 0.1 per fragment, no depth test) and the particle renderers are `SurfaceMaterial`s, so it counts particle fragments with no extra switch (particles only: a non-Prism scene, like the ground here, draws normally).

![Overdraw](../img/v0.6.0/vfx_inspector_vfx_overdraw.png)

**Particles only** hides every `Mesh3d` that is not a particle draw (the draws carry `ParticleDraw`; entities on a render layer of their own, like the material preview, stay) and puts them back as they were when switched off; with it, the overdraw view counts particles only.

**Gizmos** draw the `ParticleCollider`s (spheres, boxes, capsules, a plane's grid) and the `ForceField`s (their radius and direction), **colored by layer** (everything-layers is the neutral cyan for a collider and orange for a field; otherwise the lowest layer picks a hue, so objects that interact with the same emitters share one), with a small ring above a collider per unit of its **tag** (up to six), an arrow for a **container** (inverted) collider, an arrow and a short trail for one that **moves**, and a white flash of all the colliders for a few frames when the types count a new collision (the counters are per type, so the flash is not attributed to one collider).

![Gizmos by layer, with a moving collider](../img/v0.6.0/vfx_inspector_gizmos_layers.png)

Everything a control does is a `VfxPanelCommand` message (`Seek`, `StepFrame`, `Loop`, `Mute`, `SetParam`, `SetSpawner`, `SetParamDefault`, `PickAt`, `ParticlesOnly`, `Save`, ...), which the tests and the example script send too. The `vfx_inspector` example has an effect with two emitters and a parameter, the variant that inherits it, an entity emitter, colliders and a force field, and a script that drives all of the above and checks it by pixels and counters (`PRISM_EXIT_AFTER=1500 PRISM_INSPECTOR_CHECK=1`; the save-back writes to temporary copies in `assets/vfx/`, removed at the end):

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=VFX \
  cargo run -p bevy_prism --example vfx_inspector --features inspector
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=1500 PRISM_INSPECTOR_CHECK=1 \
  cargo run -p bevy_prism --example vfx_inspector --features inspector
```

### Debug bar

The bar shows the current mode and has the Mode, NaN, "1st NaN" and "×" buttons, the last of which clears the selection. It also summarizes the pixel inspector: the number of fragments and, for the visible fragment, the material, the instance, `base_color`, `roughness` and `lit`.

![Pixel](../img/phase-4/inspector_pixel.jpg)

## 3. Error overlay

With the inspector closed, a new error appears as a toast in the top-left corner:
- each toast shows the owner, `file:line`, the message and the count;
- the stack holds up to 5 toasts, and each one disappears 10 s after its last occurrence;
- clicking a toast opens the Errors panel on that error.

Example: save an invalid `.wesl` while the game is running. The gate rejects the source, the material keeps the last good source, and the toast says where the error is.

![Overlay](../img/phase-4/inspector_error_overlay.jpg)

**Quarantine.** With the `debug` feature, a GPU validation error that has an owner is handled like this:
- the handler returns `Ignore`, so the app does not close;
- the job gets `Paused` + `Quarantined` and `JobStatus::Error("quarantine: …")`;
- "Resume", in the Compute panel, lifts the quarantine.

**Material quarantine.** The same applies to a Prism *material* pipeline (`prism_material_<name>_<pass>`) and, since v0.5.1 (prism-0cz.46), to every way a material is drawn. The entities with the material stop drawing it and get `MaterialQuarantine { owner, material }`; the app keeps running:

| Drawn with | While quarantined |
|---|---|
| `MeshMaterial3d<M>` | the magenta/black checkerboard (`ErrorMaterial`) |
| `InstancedMaterial` | the `InstancedMaterial` component is taken off (the instances stop drawing; the original is in `InstancedQuarantined`) |
| `MeshMaterial2d<M>` | the checkerboard (`ErrorMaterial2d`, `2d` feature) |
| `SpriteMaterial<M>` | the material is taken off and the sprite is tinted magenta (`2d` feature) |
| a `PostProcessMaterial` on a camera | the effect component is taken off the camera (`PostQuarantined<T>` keeps it) |

The material comes back when its asset or its user module is modified (the fix; `MaterialFixed`) or with the **Restore** button of the Errors panel (`RestoreQuarantined`); if the error persists, the quarantine returns. `prism_post_<name>` labels are attributed like the others (`prism_gpu::attribute_owner`).

Without an owner, Phase 2's recover policy applies. The owner comes from the `prism_kernel_*` label in the wgpu message and, when there is no label (wgpu 30 does not put them in dispatch errors), from the dispatch workgroups that Prism recorded.

## 4. The headless model (tests, tools)

`prism_inspector_core` is the same model the UI reads, without Feathers and without a window:

```rust
use bevy::prelude::*;
use bevy_prism::inspector_core::*;

fn bump(inspector: Inspector, mut out: MessageWriter<InspectorCommand>) {
    for m in inspector.materials().filter(|m| m.name == "rock") {
        if let Some(p) = m.field("moss_amount") {
            println!("{} = {:?} ({:?})", p.name, p.value, p.source);
        }
        out.write(InspectorCommand::SetParam {
            material: m.id,
            name: "moss_amount".into(),
            value: 0.8f32.into(),
        });
        out.write(InspectorCommand::Save { material: m.id });
    }
}
```

- `InspectorEnabled(true)` updates the model every frame (in `Last`). In a test, `refresh_now(world)` updates it immediately.
- Commands are applied in `Update`. Swapping an entity's material (`AssignMaterial`) also happens there, before Bevy decides on specialization (prism-sjr.24). From another schedule, use `MaterialSwaps::queue`.
- `ReadBuffer { buffer, rows }` reads only a range of elements and keeps reading every frame (`StopReadBuffer` stops it). `layout::format_field` formats a field.
- Errors live in the `ErrorLog`, which is collected even with the inspector closed.

## 5. Check script (`PRISM_INSPECTOR_CHECK`)

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=640 PRISM_INSPECTOR_CHECK=1 \
  cargo run -p bevy_prism --features inspector --example grass
```

After the normal `grass` captures, the script:
1. opens the six panels and checks that they were populated;
2. sends a real `ValueChange` to the R slider of the `tip` color and checks that the pixels change;
3. scrolls the table of 1M blades;
4. selects a pixel on the grass;
5. with the inspector closed, injects an invalid `grass.wesl` and checks the overlay and that the grass is still visible.

The result feeds into the example's `PASS`/`FAIL`. `PRISM_INSPECTOR_SHOTS=<folder>` saves a PNG of each panel. That PNG comes from the presentation image, with the scene and the UI, and works with the screen locked.

## 6. The `material_lab` demo

The `material_lab` example brings Phase 4 together in one scene: a rock from a `.mat.ron`, `rocks.glb` with its materials remapped, and a dynamic lava with a planted NaN.

```sh
BEVY_ASSET_ROOT=crates/bevy_prism cargo run -p bevy_prism --example material_lab --features inspector
```

1. **Edit and save.** The inspector opens in Materials with the `rock` (`materials/lab/rock.mat.ron`). Move the `moss_amount` slider: the moss changes on the next frame. **Save** writes the file changing only that field's line; the comments are kept.
2. **glTF.** `models/rocks.glb` is loaded with the rules from `models/gltf_material_map.ron`: the `rock_a`/`rock_b` materials become `Rock` with the albedo taken from the glTF base texture; `grass` stays a `StandardMaterial`. The panel list shows the two derived `Rock`s as "(code)". The scene starts already remapped; in capture 4 the panel shows `rock_a`'s `Rock`, with the albedo `textures/moss.png` taken from the glTF.
3. **NaN.** `F6` enables the detector (the Debug bar shows the count), `F7` moves the pixel inspector to the first NaN and the bar shows `NaN/Inf in Surface: emissive`. Select `lava` in the list and uncheck `broken`: the detector goes back to 0.

| Slider | Save (1 line) | Remapped glTF |
|---|---|---|
| ![slider](../img/phase-4/material_lab_2_slider.jpg) | ![save](../img/phase-4/material_lab_3_saved.jpg) | ![glTF](../img/phase-4/material_lab_4_gltf.jpg) |

| F6 + NanInf mode | F7: the field with NaN | `broken` turned off |
|---|---|---|
| ![nan](../img/phase-4/material_lab_5_nan.jpg) | ![pixel](../img/phase-4/material_lab_6_pixel.jpg) | ![fixed](../img/phase-4/material_lab_7_fixed.jpg) |

![The Debug bar at the first NaN](../img/phase-4/material_lab_6_pixel_bar.jpg)

With `PRISM_EXIT_AFTER`, the example runs the same sequence in code, with real widget events (`ValueChange` on the slider and the checkbox, `Activate` on Save) and key events (`KeyboardInput` F6/F7), and prints `PASS`/`FAIL`/`SKIP`:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=600 PRISM_INSPECTOR_SHOTS=/tmp/lab \
  cargo run -p bevy_prism --example material_lab --features inspector
```

It checks that the saved file has one changed line and the same comments, that reloading the file gives the same frame as the edit (0 bytes of difference, with a control), the remapping and the albedo of each glTF rock, the `emissive` field at the first NaN, and the detector at 0 after the fix. To avoid touching the versioned file, the script works on a copy (`rock_check.mat.ron`, deleted at the end).

## 7. Limits (v0.4)

- The preview is a single sphere with a fixed light: no choice of mesh or environment, and no preview for materials that need instance data (`#[instance]`) or scene color.
- The `*` (unsaved) only clears with Save, not with a file reload (prism-0cz.28).
- No viewer for cube maps, 1D, integer, depth and compressed formats (the readout works for integer and depth). Multisampled textures are not read.
- The error overlay is Feathers-only (decision P4). With only the `debug` feature, errors go to the log.
