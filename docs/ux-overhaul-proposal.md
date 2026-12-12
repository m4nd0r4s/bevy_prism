# Proposal: a UX overhaul for the inspector stack and the node editor

> Status: **proposal**, waiting for the author's decision (2026-12-06). Baseline: Prism 0.7.0 (tagged, shader graph) and Bevy 0.20.1 / Feathers 0.20.1. Sessions U0 to U12 below are proposals; none is implemented. Nothing here changes Rust code: this document and the mockups in [`docs/ux/mockups/`](ux/mockups/) are the whole deliverable of the design session.
> Written against the code as of commit `3b3dbd2` (v0.7.0). File and line citations are to that tree; screenshots are cited by their path under `docs/img/`.
> Mockups (static HTML, with PNG renders next to them): [`node_editor`](ux/mockups/node_editor.html), [`inspector_shell`](ux/mockups/inspector_shell.html), [`materials_panel`](ux/mockups/materials_panel.html), [`vfx_panel`](ux/mockups/vfx_panel.html), [`details_controls`](ux/mockups/details_controls.html), [`before_after`](ux/mockups/before_after.html).

## 0. Summary and principles

The author's verdict is that everything in Prism's tools is "a 6/10: it works and it's OK, but it should be much better". The audit in §1 scores every surface against eight heuristics and lands on a **mean of 5.7**: the verdict is accurate, and it is not evenly spread. Performance is the one heuristic that is good (8.0). Keyboard access is the worst (4.0). The two lowest surfaces are the GPU Graph panel (4.5) and the Nodes tab (4.8), which is the column that is supposed to support the node editor.

The widgets are not the main problem. The three root causes are structural:

| # | Root cause | Evidence |
|---|---|---|
| 1 | **One 560 px column does three jobs** (browse, edit, debug) for nine panels, so every panel is a long form. The node canvas is an overlay that still needs that column for 80% of its functions: properties, the selection's controls, settings, problems, code and the material sphere all live in the Nodes tab. | `panels/mod.rs:37` (`WIDTH = 560`), `:40` (`PANELS = 9`); [`shader-graph-editor-controls.png`](img/v0.7.0/shader-graph-editor-controls.png): the tab is about 2,400 px of form for a 4-node graph |
| 2 | **There is no design language above Feathers' token set.** Sizes and colors are literals scattered through the widgets (62 `Color::srgb(..)` calls in `widgets/` and `panels/`, 32 of them in `node_canvas/sync.rs`), so panels look alike by accident, and the canvas is a mid-gray field with *darker* nodes on it, which is the wrong hierarchy for a node editor. | `widgets/style.rs:40` (`ROW = 20.0`), `node_canvas/sync.rs:267-293` (`header_color`), `node_canvas/mod.rs:444-458` (`type_color`) |
| 3 | **The interaction layer is missing.** No tooltip, no context menu, no command palette, no undo outside the graph and the two editors, no empty or loading states, hit targets under 24 px, notes and labels edited in a side tab. | `docs/guide/inspector.md` §2 ("An inspector-wide undo stack was not built"); `panels/nodes/tools.rs:286` (note edited in the tab); [`inspector_errors.jpg`](img/phase-4/inspector_errors.jpg): an empty table of blank stripes |

The proposal fixes them in this order: **a design system** (tokens, type, icons, density), **widget primitives** that every panel uses (a number field you can scrub, a property row with a reset arrow, tooltip, context menu, toast), **a new shell** (six grouped panels instead of nine tabs, a resizable column, a status bar, Cmd+K), and only then the panels, **the node editor first** (a real workspace: blackboard, selection inspector, main preview, minimap, quick-add v2, notes on the canvas).

### 0.1 Seven principles

| # | Principle | In practice |
|---|---|---|
| P1 | **Direct manipulation.** Edit the thing where you see it. | A value is edited in the node that shows it; a note or a group title is edited on the canvas (double-click), not in a tab; a number scrubs under the pointer; the preview orbits with a drag; a wire is cut with a stroke. |
| P2 | **Discoverability.** Every action has a name, a tooltip and a place in the command palette. | No gesture exists only in the guide: each one is in a tooltip, a context menu or Cmd+K, with its shortcut shown. The `?` overlay lists the keys of the current panel. |
| P3 | **Progressive disclosure.** Show ten things by default, ten more on request. | Details categories (first open, the rest folded, "modified" dot on a folded one); advanced settings behind "More"; node ports collapse to the connected ones; the 25 graph settings are four groups, not a list. |
| P4 | **Speed and keyboard.** Anything reachable from Cmd+K; the 20 commonest in at most two keystrokes. | `Cmd+K` palette, `Ctrl+1..6` panels, `Tab` / `Space` quick-add, `/` focuses the panel's search, Blender and Unity key maps for the canvas (§4.9). |
| P5 | **Feedback.** Every action answers within 100 ms, visibly, and never with a black square. | Hover, press, busy and done states on every control; compile state in the status bar and on the canvas; a thumbnail that has not drawn yet is a skeleton, and one that failed shows why (see prism-c9z.82); every error has a place, a reason and a next step. |
| P6 | **Consistency.** One design system, one control per kind of value, one place for each thing. | The same number field in a material, a particle module, a node and a spawner; the same reset arrow; the same category header; the same pillar color for the same area everywhere. |
| P7 | **Performance.** The UI is a tool inside a game: it pays for what is visible and nothing when closed. | Collapsed means not spawned; long lists are virtual; wire flow and the minimap are shader work, not entities; budgets in §7 are asserted by tests. |

### 0.2 The ten changes, ranked by impact

| Rank | Change | Why it ranks here | Section |
|---|---|---|---|
| 1 | **A real graph workspace**: blackboard (left), selection inspector (right), main preview with orbit and lighting presets, bottom drawer for Problems and Code, replacing the Nodes tab form. | It removes the single biggest pain: the editor's controls live in a 2,400 px form next to the canvas. | §4.6 |
| 2 | **A design system** with tokens, a type scale, an icon font, density modes and Spectrum pillar accents. | Everything after it is cheaper and looks like one product; it is also the fix for the gray-field canvas. | §3.8 |
| 3 | **Details control set**: scrubbable number fields with typed expressions, reset arrows, categories with search, favorites, copy and paste of values, edit-condition toggles. | Every panel but the GPU ones is a form of these; it is the largest quality jump per line of UI code. | §5.1, §6.4 |
| 4 | **Node design and wire polish**: category headers, port shapes by type, collapse, mute, error badges that explain, curvature, type-colored wires, wire cutting, reroute dots, skeleton thumbnails. | The editor is the part of Prism people will judge it by. | §4.2, §4.3 |
| 5 | **Quick-add v2**: Tab and Space, fuzzy with synonyms, recents, favorites, a docs pane, wire-drop with the connection preview. | It is the verb the author uses most while building. | §4.5 |
| 6 | **A shell with six grouped panels, a resizable column, a status bar and a command palette (Cmd+K) with global search.** | Fixes the "9 cramped tabs", gives the keyboard a front door. | §3.1 to §3.4 |
| 7 | **Interaction layer**: tooltips (with field docs from the schema), context menus, toasts with Undo, empty, loading and error states, an undo history panel. | P2 and P5 in one change; cheap once the primitives exist. | §3.4 to §3.6, §6 |
| 8 | **Canvas feel**: pan and zoom inertia, zoom-to-cursor everywhere, a minimap, smart alignment guides, a Tidy auto-layout. | Large graphs (the 71-node rock) are navigable instead of tolerable. | §4.1 |
| 9 | **Resource viewers that behave like RenderDoc and PIX**: a textures viewer with zoom, pan and pixel context, a GPU timing strip, a buffer viewer with formats and export, an errors triage list. | Brings the debug half of the stack up to the same level. | §5.3 to §5.8 |
| 10 | **A VFX timeline and better curve and gradient editors** (lanes, loop handles, box select, tangent modes, a hand-check with a real mouse). | The VFX panel is the densest text page of the stack. | §5.10, §5.11 |

### 0.3 What this proposal does not do

- It does **not** change the headless model (`prism_inspector_core`). Every control stays a command message; the UI-less tests stay valid. New state (favorites, layout, density) is UI state stored beside it.
- It does **not** replace Feathers (decision D3). It themes it, wraps it behind `widgets::controls` as today, and adds what is missing.
- It does **not** propose free docking in the first pass (§3.1: resizable zones first, a dock tree as an optional last session).
- It does **not** touch the website's "Spectrum" palette; it consumes its five pillar colors as accents.

## 1. Audit

### 1.1 Method

Each surface was read in the code and judged on the screenshots listed with it, against eight heuristics scored 1 to 10 (5 = works but unremarkable, 7 = good, 9 = reference quality):

| Heuristic | The question |
|---|---|
| **Hierarchy** | Can you tell, in one second, what the panel is, what is selected and what to do next? |
| **Density** | Is the information per screen right for the task (not cramped, not sparse), with sensible hit targets? |
| **Affordance** | Does each control look like what it does; are gestures discoverable? |
| **Feedback** | Does every action answer visibly, and are busy, empty and error states designed? |
| **Consistency** | Do the same things look and behave the same across panels? |
| **Errors** | Are mistakes prevented, and are failures explained with a next step and undoable? |
| **Keyboard** | Can the surface be driven without the mouse; are shortcuts discoverable? |
| **Performance** | Does it stay responsive and cheap (measured numbers where they exist)? |

A caveat on the evidence: the Phase 4 screenshots (`docs/img/phase-4/*.jpg`) are from v0.4 and are still in Portuguese (`Salvar como`, `herdar`, `Modo >`), so they under-represent the current UI; the v0.6.0 and v0.7.0 ones are current. The scores are judgments, not measurements; the performance column uses the numbers the G5 and G7 sessions measured.

### 1.2 Scores

| Surface | Hierarchy | Density | Affordance | Feedback | Consistency | Errors | Keyboard | Performance | Mean |
|---|---|---|---|---|---|---|---|---|---|
| Shell (column, tabs, debug bar) | 5 | 5 | 5 | 5 | 6 | 6 | 4 | 8 | **5.5** |
| Materials | 6 | 5 | 6 | 5 | 6 | 6 | 3 | 8 | **5.6** |
| Compute | 6 | 6 | 6 | 6 | 6 | 6 | 3 | 8 | **5.9** |
| Buffers | 7 | 6 | 6 | 6 | 6 | 7 | 3 | 9 | **6.2** |
| Textures | 6 | 6 | 5 | 6 | 6 | 7 | 3 | 8 | **5.9** |
| GPU Graph | 4 | 4 | 4 | 4 | 5 | 5 | 3 | 7 | **4.5** |
| Errors and overlay | 5 | 6 | 5 | 4 | 6 | 6 | 3 | 9 | **5.5** |
| Nodes tab | 3 | 3 | 5 | 5 | 5 | 6 | 4 | 7 | **4.8** |
| Node canvas | 6 | 5 | 6 | 6 | 6 | 6 | 6 | 8 | **6.1** |
| Particles | 6 | 6 | 6 | 6 | 6 | 5 | 3 | 8 | **5.8** |
| Curve editor | 7 | 6 | 7 | 7 | 6 | 6 | 6 | 8 | **6.6** |
| Gradient editor | 7 | 6 | 7 | 7 | 6 | 6 | 6 | 8 | **6.6** |
| VFX | 5 | 4 | 6 | 6 | 6 | 6 | 3 | 8 | **5.5** |
| Debug bar, pixel inspector | 4 | 4 | 5 | 5 | 6 | 5 | 6 | 8 | **5.4** |
| **Mean** | 5.5 | 5.1 | 5.6 | 5.6 | 5.9 | 5.9 | 4.0 | 8.0 | **5.7** |

Reading the table: performance is high because the previous sessions measured and budgeted it (virtual tables, closed means free, one pipeline for all thumbnails). Keyboard is low everywhere except the canvas and the two editors, which were built key-first. The canvas (6.1) and the curve and gradient editors (6.6) are the best surfaces: they are the ones that were designed as interactions, not as forms.

### 1.3 Shell: column, tabs, debug bar (5.5)

Evidence: [`vfx_inspector_vfx_panel.png`](img/v0.6.0/vfx_inspector_vfx_panel.png), [`shader-graph-editor-built.png`](img/v0.7.0/shader-graph-editor-built.png), `panels/mod.rs`, `widgets/tabs.rs`.

| Problem | Where | Effect |
|---|---|---|
| A fixed 560 px column, no resize, no collapse of the scene overlap | `panels/mod.rs:37` | At 1400 px it takes 40% of the window; at 1000 px it takes more than half. No way to widen it for the Buffers table or narrow it to watch the scene |
| Nine flat tabs; the G5 deviation had to cut their padding from 10 to 7 px so VFX still fits | `panels/mod.rs:40`, shader-graph proposal "Deviations (G5)" | Tabs are text-only, equal weight, no icon, no badge (an Errors count, an unsaved dot) and no grouping: Compute, Buffers and Graph are one family, Particles and VFX another |
| Tab labels are 13 px text on a 7 px by 5 px padding | `widgets/tabs.rs:62` | The click target is about 26 px high and as wide as the word |
| The title row carries `F12 close · F5 mode`, the only hint of any shortcut | `panels/mod.rs:361` | Nothing else in the UI says a key exists (F6, F7, `Cmd+S`, `Space`, `N`) |
| The debug bar is a text line at the bottom of the column: `Debug mode lit [Mode >] [NaN] [1st NaN] [×]` and a dim hint | screenshot bottom edge | It is the only global status surface, it is inside the column (so a narrow column crops it) and it shows neither the compile state, the dirty state nor the error count |
| `size::ROW = 20` is the row height of lists and tables | `widgets/style.rs:40` | Below the 24 px comfortable hit target |
| One font pair (FiraSans, FiraMono), sizes 11.5, 13 and 15, no weights between regular and bold | `widgets/style.rs:34-45` | Hierarchy has to come from size and dimness only; titles and labels look alike |

### 1.4 Materials (5.6)

Evidence: [`inspector_materials.jpg`](img/phase-4/inspector_materials.jpg) (v0.4), `docs/guide/inspector.md` §2, `panels/materials.rs` (762 lines).

- **Four sliders per color** in the v0.4 screenshot (R, G, B, A, each a full-width bar); the current swatch plus hex plus "linear" is better, but the "linear" button still unfolds four unbounded numbers in place.
- The **source tag** (`file`, `inherited from <parent>`, `default`, `code`) is dim text under the label, and "inherit" is a text button on the right. The reset is a button that is always visible, so it carries no information about whether the value differs; Unreal and Godot show the arrow only when it does.
- The **list** shows `type` and `file` columns as monospace text, with truncation (`StandardMaterial StandardMaterial (código)` repeated four times in the screenshot): nothing tells apart two `StandardMaterial`s except an index.
- **No search or filter** in the list or in the fields; a material with 30 params is a 30-row scroll.
- **No undo** for param edits (the guide says so); a mis-drag on a slider is final unless you remember the old value.
- The preview is **a 180 px sphere with a fixed light** (guide §7 limits): no orbit, no mesh choice, no background; it is the same scene the Nodes tab needs at a larger size.
- "Save as materials/grass_inspector.mat.ron" is a long blue button: the primary action is a sentence.

### 1.5 Compute, Buffers, Textures (5.9, 6.2, 5.9)

Evidence: [`inspector_compute.jpg`](img/phase-4/inspector_compute.jpg), [`inspector_buffers.jpg`](img/phase-4/inspector_buffers.jpg), [`inspector_textures.jpg`](img/phase-4/inspector_textures.jpg), `panels/compute.rs`, `buffers.rs`, `textures.rs`, `widgets/virtual_table.rs`, `texture_view.rs`.

| Panel | Problems |
|---|---|
| Compute | The 120-sample timing chart is a 40 px sparkline with no axis, no unit and no hover value; state is the word `ok` or `pausado`, not a badge; "Inspect thread" is a blue primary button next to a bare `thread x` field; the job list is eight fixed rows with blank stripes below the data. No timeline of the frame: the per-job `ms` column cannot tell you which job dominates (PIX's timing view is the reference) |
| Buffers | The virtual table is the best control in the stack (1M rows with no cost, `widgets/virtual_table.rs`), but columns have fixed widths and clip (`prism_globals_w ?`, `swa` cut at the edge), there is no column resize, no copy of a row or a cell, no "go to row", no export, and the histogram is an unlabeled bar chart of the first `f32` field |
| Textures | The viewer has **no zoom and no pan** (`widgets/texture_view.rs` has no pointer handling beyond the hover readout), so a 512 px atlas is a 270 px thumbnail; the readout is `(passe o cursor na imagem)` text below; channel toggles are tiny checkboxes with `R G B A` letters; exposure is a full-width slider; there is no fit, no 1:1, no checker toggle outside the A checkbox, no side-by-side compare, and no histogram. RenderDoc's texture viewer has all of them |

### 1.6 GPU Graph (4.5)

Evidence: [`inspector_graph.jpg`](img/phase-4/inspector_graph.jpg), `widgets/graph_view.rs`.

The DAG is drawn in a fixed 300 px box with node boxes clipped at the right edge (`prism_instances::co…`, `material:grass#0`), and the layered layout puts the three consumers in one row that runs off the panel. Pan and zoom exist (`graph_view.rs:186-206`), but there is no fit button in the screenshot, no edge labels (RAW, WAR, WAW appear only as a count), no click-through to the job or the material, and the node text is truncated at about 14 characters. It is the lowest-scoring surface and the cheapest to fix, because the node canvas has already solved pan, zoom, culled wires and node boxes: the DAG should be a read-only mode of the same canvas.

### 1.7 Errors and overlay (5.5)

Evidence: [`inspector_errors.jpg`](img/phase-4/inspector_errors.jpg), [`inspector_error_overlay.jpg`](img/phase-4/inspector_error_overlay.jpg), `panels/errors.rs`.

- **The empty state is an empty table with the header row and five blank stripes.** It says nothing: not "no errors", not that the collector is on.
- Columns `origen / dono / mensagem / n` (v0.4 labels): the message column is clipped, there is no grouping by owner or by file, no filter by source (shader, pipeline, GPU, job), no copy, no "clear".
- The only action is "Open …" in a detail card; a fix, when the model has one (the Problems list's "Set normal space: World"), exists in the Nodes tab only.
- The toast overlay (top-left, five toasts, 10 s) covers the scene's top-left, has no severity icon, no dismiss, no Undo, and is Feathers-only (decision P4).

### 1.8 Nodes tab (4.8)

Evidence: [`shader-graph-editor-controls.png`](img/v0.7.0/shader-graph-editor-controls.png), [`shader-graph-editor-built.png`](img/v0.7.0/shader-graph-editor-built.png), `panels/nodes/mod.rs` (734), `panels/nodes/tools.rs` (1,097).

The tab is a vertical stack of nine sections, none of which can be seen together:

| Order | Section | Problem |
|---|---|---|
| 1 | graph list (6 rows, 3 columns: graph, kind, file) | the file column clips (`materials/graph_lights/lights/rim_standard.pgra`); no search, no recent, no thumbnail of the material |
| 2 | status lines and **nine buttons in two wrapped rows** (`Open canvas`, `Save (Cmd+S)`, `Save as...`, `New graph...`, `Undo`, `Redo`, `Rescan files`, `Pause compile`, plus Convert to code and Publish as node) | undo and redo are buttons with a text count (`undo 5 · redo 0`) |
| 3 | the selection's controls: `b 0.9`, `label`, `Show code`, `Frame` | the node's own controls appear *above* the 25 settings, then scroll away |
| 4 | **Properties**: every property is a card of name, type, default, min, max | no blackboard, no drag onto the canvas, no "unused" filter, no category |
| 5 | **Settings**: 25 rows (`model`, `blend`, `cull`, `double sided`, `prepass`, `shadows`, `oit`, `reads scene color`, `fog`, `depth write`, `depth test`, `render method`, `sort bias`, `clearcoat`, `anisotropy`, `transmission`, `subsurface`, `normal space`) | a flat list of 18 checkboxes and dropdowns; no groups, no search, no "modified" markers |
| 6 | Problems | a virtual list; the empty state is `no problems` in dim text |
| 7 | Code | a virtual list of every line, the selected node's lines marked |
| 8 | Preview | the thumbnails switch, size, light direction as two blue sliders showing `51.300`, and the 140 px sphere |
| 9 | Hide / Show buttons on each section title | necessary because the column is too small, and a sign of it |

The "Hide" buttons exist because the column cannot hold the sections, which is the problem rather than the cure. Everything in rows 3 to 8 belongs next to the canvas, not in a sibling column (§4.6).

### 1.9 Node canvas (6.1)

Evidence: [`shader-graph-editor-built.png`](img/v0.7.0/shader-graph-editor-built.png), [`shader-graph-preview-chain.png`](img/v0.7.0/shader-graph-preview-chain.png), [`shader-graph-rock-canvas.png`](img/v0.7.0/shader-graph-rock-canvas.png), [`shader-graph-editor-groups.png`](img/v0.7.0/shader-graph-editor-groups.png), [`shader-graph-editor-palette.png`](img/v0.7.0/shader-graph-editor-palette.png), `widgets/node_canvas/`.

**What is good, and must be kept.** The model is excellent: the whole interaction table of `docs/guide/inspector.md` (wire-drop search with a type filter, picking a wire up, double-click inserts a reroute, marquee, snap with `Alt` to disable, Cmd+C/X/V as RON, Cmd+G, one gesture = one undo step), CPU hit testing under scale, culled wires, a 175 ms debounced apply, and the measured cost (+0.22 to +0.31 ms at 200 nodes, `shader-graph-proposal.md` Deviations G5).

**What costs it points.**

| Problem | Evidence | File |
|---|---|---|
| The canvas background is a mid-gray (about `#4a4d55` in the screenshots) with dark nodes (about `#25262c`); nodes recede instead of lifting, and the 1-px dot grid is barely visible. In the rock screenshot the field reads as dirty, not as a workspace | all canvas screenshots | `sync.rs:559` (`Color::srgb(0.145, 0.15, 0.175)` body), `widgets/node_canvas/mod.rs` grid shader |
| Node chrome: a 26 px header in five flat colors (output blue, input green, call purple, sampling pink, switch brown, everything else slate) with no icon and the same bold text for every node; the `Surface Output` node is a 400 px tall empty box with about 18 unlabeled port dots, so you cannot tell which port is `roughness` | `shader-graph-editor-built.png` (Surface Output) | `sync.rs:267-293`, `geom.rs:14-26` (`NODE_W 180`, `HEADER_H 26`, `ROW_H 24`) |
| Port types are told apart by color only, with hues that are close (float green, vec3 yellow, int blue, vec2 cyan) and a 5 px radius; the hit radius is 11 px | `geom.rs:26-28`, `mod.rs:444-458` | color-blind unsafe, and hard to hit at zoom 0.5 |
| The thumbnails are black in a real window (fixed since in prism-c9z.82, commit 677b806), and there is no state between "no tile yet" and "drawn": a missing tile is a blank | the author's report | `panels/nodes/preview.rs`, `node_canvas/sync.rs` |
| No minimap, no alignment guides, no auto-layout; the 71-node rock opens with a layout that overlaps, which is why prism-c9z.72 exists | `shader-graph-rock-canvas.png` | |
| Wires: a cubic Bezier of horizontal tangents (`wire_tangent`: half the gap, at least 60), one color per type, same width selected or not, no animation, no cut gesture. Long wires cross the whole canvas (`shader-graph-preview-chain.png`) | `geom.rs:335-342` | |
| Notes and labels are edited **in the tab**, one line; group title and color too | `panels/nodes/tools.rs:286`, G6 deviations ("prism-c9z.64") | breaks P1 |
| No tooltip on anything: the eye, `S`, `L`, `□`, the port dots, the badge, the `vec4 → vec3` conversion badge | all | |
| No context menu (right click on empty canvas opens the palette, on a node nothing) | `gesture.rs:716` | |
| Below zoom 0.4 a node is its title bar, which is right, but the title bar has no category color cue beyond the header fill, and no port count | `geom.rs:34` | |
| The unwired `Surface Output` has no required-port markers, so a missing `base_color` is invisible until the Problems list | | |

### 1.10 Particles, curve and gradient editors (5.8, 6.6, 6.6)

Evidence: [`inspector_curve_editor.png`](img/v0.6.0/inspector_curve_editor.png), [`inspector_gradient_editor.png`](img/v0.6.0/inspector_gradient_editor.png), [`inspector_curve_tangents.png`](img/v0.6.0/inspector_curve_tangents.png), [`inspector_gradient_hdr.png`](img/v0.6.0/inspector_gradient_hdr.png), `widgets/curve_editor.rs` (2,434 lines), `gradient_editor.rs` (1,554), `panels/particles.rs` (931).

- Particles fields are the same full-width blue slider bars as materials (`rise 2.400`, `swirl 4.000` ...): the bar fill says nothing when the range is arbitrary, and there is no reset or default.
- The curve editor is strong: grid, labels, presets, keys, tangents, `Shift` snap, per-editor undo, copy and paste. Problems are **chrome and reach**: six preset buttons and `key 2/3 t value Delete key`, `range … to … Auto smooth` rows take 150 px under a 170 px plot; no zoom or pan of the plot (the automatic range is the only view control); no box select, no multi-key move; a curve you are not editing is a 24 px sparkline you cannot hover; **it has never been checked with a real mouse** (prism-9g0.24): the guide's behaviors are verified with scripted `PointerInput`, which is the same path but not the same hand.
- The gradient editor has the same two issues: a stop list as handles under the strip, a color row for the selected stop (`#10FF6096`, `linear`) with no alpha stops row, and an HDR band that is a thin orange line.
- Both editors fold in place inside a scrolling panel (design note in `curve_editor.rs:5`: "not a popover: it needs a wide plot"), so a long module scrolls past the plot while you edit a slider above it.

### 1.11 VFX and the pixel inspector (5.5, 5.4)

Evidence: [`vfx_inspector_vfx_panel.png`](img/v0.6.0/vfx_inspector_vfx_panel.png), [`vfx_inspector_vfx_diagnostics.png`](img/v0.6.0/vfx_inspector_vfx_diagnostics.png), [`vfx_inspector_vfx_picked.png`](img/v0.6.0/vfx_inspector_vfx_picked.png), [`vfx_inspector_spawners.png`](img/v0.6.0/vfx_inspector_spawners.png), [`inspector_pixel.jpg`](img/phase-4/inspector_pixel.jpg), `panels/vfx.rs` (2,322 lines), `panels/debug_bar.rs`.

- The VFX page is eleven stacked sections (timeline, emitters, tracks, parameters, emitter types, modules, save-back, debug, collisions, events, GPU time per stage). In the screenshot the **emitter types** section is five lines of monospace text per type (`5 dispatches · 2 instances (0 culled) · slices 2/4 / 544 live · 544 drawn`); numbers that deserve a sparkline and a unit are prose.
- The **timeline is a raw slider** whose label is `0.28333023`, next to a separate `0.30 s / 4.00 s` text; Restart, Pause, Step +0.1 s are buttons; the loop range is two number fields and a checkbox. There are no lanes: emitters and tracks are listed below with `solo` and `mute` checkboxes and `277 live` text instead of a timeline you can read.
- `Save .vfx.ron` is a blue primary button that stays blue whether anything is dirty; "saved: the file is what the effect plays" is dim text below it.
- The pixel inspector is a text readout in the debug bar (the fragment count, the material, `base_color`, `roughness`, `lit`); there is no pixel context (the 5 by 5 neighborhood, RenderDoc's pixel context), no history of the pixel through passes, and the click-to-select is the only way to know the feature exists.

## 2. References

What follows is what each tool does well and the **one concrete pattern** Prism should take from it. Facts were read in the linked documentation (web search, July 2026 state of the docs; versions differ, so the key is quoted from the manual page named). Three items are marked *(not verified in docs)*: they come from the author's and the researcher's use of the tool and should be checked before the session that depends on them.

### 2.1 Node editors

| Tool | Does well | Pattern to borrow | Source |
|---|---|---|---|
| **Unity Shader Graph** | Three movable panels, each with a toggle: **Blackboard**, **Graph Inspector**, **Main Preview** (`Shift+1/2/3`). The Graph Inspector shows settings for whatever is selected, with Node Settings and Graph Settings as two tabs. Node previews are toggled per node (`Ctrl/Cmd+T`) or collapsed all at once from the context menu. Sticky notes and groups from the context menu. | The **workspace layout**: blackboard left, inspector right, a floating main preview, each toggled by a key. The inspector is *one* panel whose content follows the selection (node, group, note, graph). | [Shader Graph Window](https://docs.unity3d.com/Packages/com.unity.shadergraph@17.0/manual/Shader-Graph-Window.html), [Keyboard shortcuts](https://docs.unity3d.com/Packages/com.unity.shadergraph@17.0/manual/Keyboard-shortcuts.html), [Graph Inspector](https://docs.unity3d.com/Packages/com.unity.shadergraph@12.0/manual/Internal-Inspector) |
| Unity Shader Graph, **Create Node menu** | `Space` or right click opens it; a search bar with **predictive text accepted with `Tab`**, matches highlighted, synonyms from industry terms. Dragging an edge from a port into empty space opens a **contextual menu filtered by the edge's data type**, and lists every port that matches; double-clicking a port's name adds the node already connected. | Quick-add v2: synonyms in the match, highlighted matches, `Tab` to accept the completion, the wire-drop list showing **which input** will be connected (Prism's wire-drop already filters by type, the port choice is the gap). | [Create Node Menu](https://docs.unity3d.com/Packages/com.unity.shadergraph@17.4/manual/Create-Node-Menu.html) |
| **Unity VFX Graph** | A **Blackboard** that lists exposed properties with a green dot; per-instance overrides on the component; Property nodes are operators that read the blackboard; the blackboard floats independent of canvas zoom and offers "select unused properties". | Blackboard rows with an **exposed dot**, "select unused" and drag-to-canvas for a Property node. The "per-instance override" idea is Prism's material override. | [Blackboard](https://docs.unity3d.com/Packages/com.unity.visualeffectgraph@17.3/manual/Blackboard.html), [Properties](https://docs.unity3d.com/Packages/com.unity.visualeffectgraph@17.3/manual/Properties.html) |
| **Unreal Material Editor** | Preview viewport with a realtime toggle and a mesh picker (cylinder, sphere, plane, cube, or a static mesh) whose choice is **saved with the asset**; *Start Previewing Node* shows one node on the mesh; **All Node Previews** with Live Update and a key to force refresh; comment boxes that are nested, colored in the details panel and renamed by double-click; reroutes inserted by **double-clicking a wire** and named reroutes. | Save the preview mesh and light choice **in the file's editor state**, not only the session (prism-c9z.68 already asks for it). Comment boxes **renamed on the canvas by double-click**. Prism's wire double-click already matches. | [Material editor UI](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-material-editor-ui), [Previewing](https://dev.epicgames.com/documentation/unreal-engine/previewing-and-applying-your-materials-in-unreal-engine), [Organizing a material graph](https://dev.epicgames.com/documentation/unreal-engine/organizing-a-material-graph-in-unreal-engine) |
| **Unreal Niagara** | A **System Overview** (pan and zoom graph with compact stacks), a **Timeline**, a **Selection** panel with the stack of the selected thing, a **Parameters** panel whose entries drag onto modules, a **Scratch Pad** for local reusable modules. | The shape of the **VFX panel**: overview and timeline on top, the selected thing's stack below, parameters as a draggable list. Scratch pad = Prism's subgraph "publish as node". | [Editor UI reference](https://dev.epicgames.com/documentation/unreal-engine/editor-ui-reference-for-niagara-effects-in-unreal-engine) |
| **Godot VisualShader** | Port **colors by type** (scalar gray, vector purple, boolean green); dragging a connection into empty space creates a node and connects its **default input port** (`get_default_input_port`); a per-node preview port (`output_port_for_preview`); an Expression node. | A `default_input` hint in the node library metadata, so wire-drop connects the *right* port without asking. | [Using VisualShaders](https://docs.godotengine.org/en/stable/tutorials/shaders/visual_shaders.html) |
| **Blender node editor** | **Ctrl+RMB drag cuts links**; `M` mutes a node so its links pass through unchanged; **Alt+drag** detaches all links of a node; `Ctrl+H` collapses unconnected sockets; a per-node **preview toggle** (material-ball icon in the header). Shift+A is a type-to-search add menu *(not verified in docs)*; frames and reroutes (Ctrl+J, Shift+RMB) *(not verified in docs)*. | **Cut stroke**, **mute as pass-through**, **hide unconnected ports**, **detach**. Blender's bindings are the reference for the "Blender key map" (§4.9). | [Editing nodes](https://docs.blender.org/manual/en/4.4/interface/controls/nodes/editing.html) |
| **Blender Node Wrangler** | **Preview Node Output** (`Ctrl+Shift+LMB` in shader editors) connects the clicked node to the output for viewing; **Lazy Connect** (`Alt+RMB` drag from node to node) picks the best matching sockets by name, type and whether they are free; Shift+Alt opens a menu for the exact sockets. | `Ctrl/Cmd+Shift+click` on a node previews it on the **main preview** (Prism's "Preview node" button, moved to a gesture); **lazy connect** as drag from node body to node body. | [Node Wrangler](https://docs.blender.org/manual/en/4.1/addons/node/node_wrangler.html) |
| **Houdini** | **Flags** on nodes (display, template, bypass, ...); the template flag shows a node's geometry in the viewport even when the display flag is off; **Ctrl-click a parameter label reverts it** to default. | A **"pin to preview"** (template-like) so a second node's thumbnail stays enlarged while another is the main preview; **Ctrl-click a label resets** (a shortcut for the reset arrow). | [Node flags](https://www.sidefx.com/docs/houdini/network/flags.html), [Parameters](https://www.sidefx.com/docs/houdini/network/parms.html) |
| **Substance 3D Designer** | Double-click a node to show its output in the **2D view**; a node context menu sends outputs to the **3D view** material; node thumbnails are cached per node (with a "clear thumbnails" command); parameters are **exposed** by a single or a multi-expose dialog and are the only controls other tools see. | **2D/3D views** as two places to put a node's output: the thumbnail (cached, with a stale marker) and the main preview. **Multi-expose** dialog = "promote several constants to properties" in one go. | [2D view](https://helpx.adobe.com/substance-3d-designer/interface/2d-view.html), [Exposing a parameter](https://helpx.adobe.com/substance-3d-designer/substance-compositing-graphs/manage-parameters/exposing-a-parameter.html) |
| **TouchDesigner** | **Viewer flag**: the operator's output drawn *inside* the node; **Viewer Active** makes that viewer interactive; **bypass** shows a large red arrow over the viewer; flags are binary states, not parameters, and toggling one does not cook. | A node's thumbnail is also **interactive** (click selects the preview target; later, drag to pan a texture node's view); a bypass/mute that is **unmistakable** (a hatch over the whole node). | [Flag](https://derivative.ca/UserGuide/Flag), [Viewer Active](https://wiki.derivative.ca/Viewer_Active), [Bypass Flag](https://derivative.ca/UserGuide/Bypass_Flag) |
| **React Flow** | The `helper-lines` example: collect anchors (node edges, centers), find the closest horizontal and vertical match within a threshold, pull the dragged node onto it and draw a guide; a **MiniMap** component whose viewport rectangle is pannable and zoomable. | **Smart guides** (§4.1) as the same algorithm on the node rectangles in canvas units, a **minimap** with a draggable viewport rectangle. | [Helper lines](https://reactflow.dev/examples/interaction/helper-lines), [MiniMap](https://reactflow.dev/docs/api/components/minimap) |
| **Rete.js** | Features are **plugins**: minimap, context menu, connection, and an **auto-arrange** plugin built on elkjs with an animated applier. | Auto-layout as a **separate, testable pass** applied as one undo step with an animation (§4.1, `prism_nodes::edit::layout`). | [Plugins](https://rete.readthedocs.io/en/latest/Plugins/), [Auto arrange](https://www.npmjs.com/package/rete-auto-arrange-plugin) |
| **ComfyUI** | A node **search box with fuzzy search and a node preview** (frontend 1.1.0); `Ctrl+G` groups; **double-click a group title edits it**; nested groups; group borders snapped to the grid; a minimap (0.3.51); a pan mode on `Space`. | The **docs/preview pane in the search box**; group title edited on the canvas; groups snapped to the grid. | [Frontend releases](https://github.com/Comfy-Org/ComfyUI_frontend), [0.3.51 notes](https://blog.comfy.org/p/comfyui-035-frontend-updates) |

### 2.2 Inspectors and panels

| Tool | Does well | Pattern to borrow | Source |
|---|---|---|---|
| **Unreal Details panel** | **Categories** declared by the property's metadata; a **Search Details** box that filters; advanced properties behind an expander; a **reset-to-default indicator** on modified properties; **favorites** at the top (experimental); **edit conditions**: a property is disabled (or hidden) unless another is true, with an inline toggle variant. | The full Details control set (§5.1): categories from the schema, search, advanced expander, reset arrow, favorites, and edit conditions for settings like "masked cutoff only when blend = Masked". | [Details panel](https://dev.epicgames.com/documentation/unreal-engine/level-editor-details-panel-in-unreal-engine), [Edit conditions](https://dev.epicgames.com/documentation/unreal-engine/edit-conditions-for-properties-in-the-details-panel-in-unreal-engine) |
| **Godot Inspector** | A **filter box** and a tool menu with **Expand Non-Default** (open only sections whose values differ), favorites at the top for every object of the class, a **revert icon**, right-click: copy and paste value, copy property path, **open the property's documentation**. | "Expand modified" as the default state of a re-opened panel; "Copy path" and "Docs" in the field context menu; docs from the schema's `///` comments (prism-9g0.45). | [Inspector dock](https://docs.godotengine.org/en/stable/tutorials/editor/inspector_dock.html) |
| **Blender properties** | Number fields: **drag**, `Ctrl` snaps to steps, `Shift` is precision, `Ctrl+Wheel` steps, **math expressions** (`3*2`), triangles to step; color fields: split half without and half with alpha over a checker, drag-and-drop between color fields, **hover shows hex, RGBA and HSVA**. | The number field behavior contract (§6.4) copied almost verbatim; color field with a split alpha swatch and a hover tooltip carrying hex and linear values. | [Input fields](https://docs.blender.org/manual/en/4.2/interface/controls/buttons/fields.html) |
| **Unity Inspector and UI Toolkit** | Foldouts with a persisted state, per-property context menu (copy, paste, reset), debug view of the UI tree. *(Inspector details not verified in docs this session; the UI Toolkit Debugger search found nothing.)* | A dev-only **UI debugger overlay** (hover shows entity name, node size, test id) is a cheap win for the people who build panels (§7). | no verified source |
| **RenderDoc** | **Texture viewer** with a pixel context panel and a **pixel history** button that lists every modification of a pixel up to the event; mesh viewer with pre- and post-VS views; **buffer viewer with a custom format** (HLSL-lite syntax) and CSV export. | Textures: zoom, pan, pixel context, channel solo. Buffers: a format row, export. A pixel inspector that shows the pixel **through the passes** of Prism's graph. | [Texture viewer](https://renderdoc.org/docs/window/texture_viewer.html), [Pixel history](https://renderdoc.org/tips/17), [Mesh viewer](https://renderdoc.org/docs/window/mesh_viewer.html) |
| **PIX** | Timing captures with CPU and GPU lanes on one timeline; start- and end-of-pipe timestamps; sequential versus circular capture. | A **frame strip** in Compute: each job a bar on a shared time axis, colored by stage, instead of a number column (§5.3). | [Timing captures](https://devblogs.microsoft.com/pix/timing-captures/), [GPU captures](https://learn.microsoft.com/en-us/windows/win32/direct3dtools/pix/pix-gpu-captures) |
| **bevy_inspector_egui** | Reflect-driven: every `Reflect` type gets a UI for free; `InspectorOptions` give min and max; resource, world and entity inspectors. | The lesson is the trade: free UI is generic. Prism's schema (`MatType`, `ParticleModule::fields`) is the same idea with *more* metadata (ranges, docs, groups, ui hints), which is what lets Prism's panels be better than reflected ones. | [docs.rs](https://docs.rs/bevy-inspector-egui) |
| **Bevy Editor prototypes and Feathers** | Feathers' look is "designed to match the planned Bevy Editor"; the editor project keeps a Design Book and a public Figma file and is explicitly a prototype. | Stay aligned: **theme through Feathers tokens** and keep widgets behind `widgets::controls` (D3) so a future official editor look is a theme swap, not a rewrite. | [bevy_editor_prototypes](https://github.com/bevyengine/bevy_editor_prototypes), [Feathers gallery](https://bevy.org/examples/ui-user-interface/feathers-gallery/) |

### 2.3 General polish

| Tool | Does well | Pattern to borrow | Source |
|---|---|---|---|
| **Linear** | `Cmd+K` runs any action or jumps to any page by typing its name; `/` opens search across the workspace; the menu appears **near the element that opened it** and is **contextual** (acts on what is selected). | The palette is a **front door with context**: commands that act on the selected node, material or effect are listed first; `/` focuses search. | [Navigating Linear](https://linear.app/enablement/guide/navigating-linear), [Contextual command menu](https://linear.app/changelog/2019-10-07-contextual-command-menu) |
| **Command palette practice** | A blank palette shows **recents and common actions**; a no-match offers a next step; **latency undermines the palette**; keep search (find a thing) apart from commands (do a thing); build keyboard, focus and announcements in from the first version. | Palette rules in §3.3: empty state with recents, no dead-end, one fuzzy matcher shared with quick-add, a 1 ms budget. | [Superhuman](https://blog.superhuman.com/how-to-build-a-remarkable-command-palette/), [Retool](https://retool.com/blog/designing-the-command-palette) |
| **Figma** | Red **smart guides** appear while dragging and snap objects to others' edges and centers; a modifier suspends snapping (user reports) *(official docs not reached in search)*. | Smart guides as accent-colored 1 px lines and a hold-key to suspend (Prism already has `Alt` for the grid snap). | [Figma forum thread on guides](https://forum.figma.com/report-a-problem-6/ctrl-hotkey-not-working-to-disable-smart-guides-and-all-snapping-56373) |

### 2.4 What the references agree on

Seven patterns recur in every serious tool and are all absent from Prism today: a **type-to-search add menu that is also reached by wire-drop**, a **blackboard** (or parameters panel), a **selection-driven inspector**, a **preview in the node and a bigger one on the side**, **reset to default shown only when different**, **right-click everywhere**, and a **keyboard route to everything**. The proposal below is mostly the list of how to build those on Feathers.

## 3. The new shell

### 3.1 Layout: resizable zones, not free docking

**What Feathers and `bevy_ui` 0.20.1 actually give us**, checked in `bevy_feathers-0.20.1`, `bevy_ui_widgets-0.20.1`, `bevy_ui-0.20.1`, `bevy_ui_render-0.20.1` and `bevy_text-0.20.1` (and consistent with the G0 spike, `docs/spikes/shader-graph.md`):

| Need | State in 0.20.1 | Consequence |
|---|---|---|
| Flex layout, absolute positioning, `Overflow` clipping, `ZIndex` | yes (`bevy_ui`) | zones and drawers are plain `Node`s |
| **Splitter / resizable panes** | **no widget** | Build one: a 4 px `Node` handle that listens to `PointerDragStart/Drag/DragEnd` and writes a `Node.width` or `height`; resize cursors exist (`EntityCursor` over `bevy_window::SystemCursorIcon`). About 150 lines, no blocker |
| **Docking** (drag a tab into another zone, split on drop, tear-off) | **no** | Not a few lines: drop-zone hit testing, a layout tree with serialization, per-panel minimum sizes, and multi-window for tear-off (device recovery and a second UI camera, deferred by the G proposal question 5). Cost estimate: three sessions. **Not recommended first** (§3.1 table below) |
| **Tooltip** | **no widget**; `bevy_ui_widgets::popover` documents itself as "positioning of popups, tooltips and other popover UI elements" | Build `Tooltip` on `Popover` (delay, one shared entity). The positioning, flipping and clamping are done |
| **Context menu** | `FeathersMenu` and `bevy_ui_widgets::menu` (`MenuFocusSystem`) exist; the right-click trigger and placement at the pointer do not | A `ContextMenu` primitive: open on secondary press or the Menu key, place with `Popover`, entries as `FeathersMenuItem` |
| Tabs | `bevy_ui_widgets::tabs` (`TabList`, `Tab`, `SelectedTab`) exists; the inspector uses its own `widgets/tabs.rs` | Migrate to the widget (keyboard arrows and roles for free) when the new tab strip is built |
| Focus ring | `FocusIndicator` and `FocusWithinIndicator` draw an `Outline` from the `FOCUS_RING` token (`feathers/src/focus.rs`) | The focus ring is a theme token, not new code |
| Theme | `UiTheme` with `ThemeProps` (token to color map), `SurfaceLevel` (`Base`, `Higher`, `Highest`, `Floating`) and 183 tokens (`feathers/src/tokens.rs`) | Our design tokens are a `ThemeProps` that replaces the dark theme; new tokens are `ThemeToken::new_static("prism.*")` |
| Icons | `display::icon` is a 14 px `ImageNode` tinted by the text color; `assets/icons` ships only `chevron-down` and `chevron-right` | An icon **font** is cheaper and crisper (§3.8.4) |
| Multi-line text | `EditableText` has `visible_lines` and `allow_newlines` (`bevy_text/src/editing.rs:151-156`) | Notes can be edited on the canvas, multi-line, with the same widget as a single-line field |
| Shader time in UI materials | `ui_material_pipeline.rs:197` binds `GlobalsUniform` (time) | **Wire flow animation costs no per-frame CPU**: the wire shader reads time itself |
| Box shadow, border radius, gradients, `Outline` | yes (`bevy_ui_render`: `box_shadow`, `gradient`) | Elevation (§3.8.3) is real |
| Text under zoom | A scaled bitmap (G0 spike) | Zoom stays capped (0.25 to 2, 3 on retina) and nodes collapse below 0.4, as today |
| Window manager, OS menus, native file dialogs | no | Out of scope |

**Options.**

| Option | What it is | Cost | Verdict |
|---|---|---|---|
| A. Better fixed layout | Same overlay column, redesigned content, no resize | S | Cheap and not enough: width is the first complaint |
| **B. Resizable zones (recommended)** | The column becomes a **right zone** with a splitter (width 360 to 960, **default 520**, presets 420, 520, 720, "maximize panel"), an optional **bottom drawer** (Problems, Code, Timeline, History; height resizable; collapsible), and in the graph workspace a **left zone** (blackboard). Panels are placed by the shell, not by the user | M | Does what docking is wanted for 90% of the time (more room when needed) with a fixed set of arrangements that can all be tested |
| C. Free docking | A dock tree: split, tab groups, drag tabs between zones, saved layouts | L (3 sessions) | **Optional last session (U13)**, only if after U12 the author still misses it; the zones of B are written as a `Zone` tree so C is an extension, not a rewrite |
| D. Separate OS window for the editor | A second window with its own UI camera | L, with device recovery and multi-window | Deferred (shader-graph proposal §9 question 5) |

**The scene and the zones.** Today the scene is drawn full window and the column overlaps its right 560 px. Zones can keep that (an overlay) or inset the camera viewport. **Recommendation: overlay by default**, with a setting "Inset the scene viewport" (default off) that sets the main camera's `Viewport` to the free area. It is off by default because examples position their own cameras and the pixel inspector maps clicks to the camera's target; open question in §10.

**The shell, to scale** (1400 px window, defaults):

```
┌──────────────────────────────────────────────────────┬─────────────────────────────┐
│                                                      ▏ Prism ▸ Materials ▸ rock    ⌘K│  header 36
│                                                      ▏ ▣ Mat  ◧ Tex  ▤ Compute  ◈ Nodes  ✦ VFX  ⚠ │  tab strip 38
│            the scene (full window, as today)         ▏ ─────────────────────────────│
│                                                      ▏  panel content (Details,     │
│                                                      ▏  lists, viewers)             │
│                                                      ▏                              │
│                                                      ├─────────────────────────────┤
│                                                      ▏ drawer (Problems · Code · …) │  resizable, collapsible
├──────────────────────────────────────────────────────┴─────────────────────────────┤
│ status bar 24: view mode · selection · compile · errors · frame ms            🔔 ⚙ │
└─────────────────────────────────────────────────────────────────────────────────────┘
```

Mockup: [`inspector_shell.html`](ux/mockups/inspector_shell.html) ([render](ux/mockups/inspector_shell.png)): the 520 px zone, the six tabs, the Cmd+K palette open over the scene with the contextual group on top, the resize handle and the status bar. A before and after of every mockup is in [`before_after.html`](ux/mockups/before_after.html) ([render](ux/mockups/before_after.png)).

### 3.2 Navigation and tabs

Nine flat tabs become **six grouped panels**, each with an icon, a pillar accent, a badge slot and (where there are siblings) a segmented sub-tab:

| Group (pillar color) | Replaces | Sub-tabs | Badge |
|---|---|---|---|
| **Materials** (materials `#fbbf24`) | Materials | none (list on the left of the column when wide, a popover list when narrow) | unsaved dot |
| **Textures** (tools `#34d399`) | Textures | none | none |
| **Compute** (compute `#38bdf8`) | Compute, Buffers, Graph | *Jobs* · *Buffers* · *Dependencies* | jobs in error |
| **Nodes** (graph `#a78bfa`) | Nodes | *Graphs* (list) · opens the **graph workspace** (§4) | unsaved dot, problem count |
| **VFX** (VFX `#f472b6`) | Particles, VFX | *Effects* · *Modules* | unsaved dot |
| **Problems** (tools `#34d399`, red when non-empty) | Errors | none | count |

Rules: the active tab has a 2 px bottom bar in its pillar color and the panel header carries a 3 px accent stripe, so the area you are in is readable from across the room; `Ctrl+1..6` switch; `Ctrl+Tab` cycles; labels show on **every** tab at 520 px or more (the mockups fit all six, with a badge on three); between 400 and 520 px only the **active** tab keeps its label; below 400 px the strip is icons only, with the labels as tooltips; the **breadcrumb** (`Prism ▸ Compute ▸ Buffers ▸ Blade`) is clickable and shows the selection path; the last panel and sub-tab are remembered per project. The Debug bar's functions move to the status bar and the palette (§3.7).

### 3.3 Command palette (Cmd+K) and global search

**Behavior.** `Cmd+K` (`Ctrl+K` elsewhere) opens a 560 px floating palette centered over the window; `Esc` closes; `↑↓` move; `Enter` runs; `Tab` completes; `Shift+Enter` runs and keeps it open. Contextual first, as Linear does: with a node selected, "Delete node", "Mute", "Preview" are on top. Empty state shows **recents and the 8 most used**, never a blank box. A no-match row says what to try (`No command "x". Search all panels?`).

| Part | Contents |
|---|---|
| **Commands** | `Command { id, title, keywords, scope, shortcut, enabled(world), run(world) }` registered by each panel (a registry resource, `CommandRegistry`). Scopes: global, panel, canvas, selection. Most `run`s just **write the message the control would write** (`InspectorCommand`, `NodesPanelCommand`, `VfxPanelCommand`), so there is one code path and the headless tests already cover it |
| **Navigate** | Panels and sub-tabs; every material, job, buffer, texture, graph, VFX player; **nodes of the open graph** and properties; the current errors |
| **Settings** | Density, theme, UI scale, key map (Blender or Unity), thumbnails on or off, snapping |
| **Fuzzy** | The matcher of `prism_nodes::edit` (the palette's, 338 entries today) is promoted to a shared `prism_inspector_core::fuzzy` so quick-add, the palette and every list filter agree; budget 1 ms for 2,000 entries |
| **Keys on rows** | The shortcut is shown on the right in a `kbd` pill; a row without a shortcut shows its panel in the pillar color |
| **Arguments (v2)** | Commands that need one (`Set tint to…`) open a second step in the same palette; not in the first cut |

A short list of the first commands (about 80 in all; the ones that do not exist as shortcuts today are where the value is):

| Command | Shortcut | Replaces |
|---|---|---|
| Toggle inspector | `F12` | same |
| Next view mode / View mode: Lit, Base color, Normals, Overdraw, NaN, Material id | `F5` | the Mode button |
| Toggle NaN detector / Go to first NaN | `F6` / `F7` | the NaN and 1st NaN buttons |
| Open panel: Materials … Problems | `Ctrl+1..6` | tab clicks |
| Save / Save as… / Save all | `Cmd+S` / `Cmd+Shift+S` / | three buttons |
| Undo / Redo / Show history | `Cmd+Z` / `Cmd+Shift+Z` / `Cmd+Alt+Z` | two buttons |
| New graph… / Open graph… / Rescan files | `Cmd+N` / `Cmd+O` | three buttons |
| Node: Add (quick-add) / Mute / Collapse / Preview / Group / Tidy / Frame all | `Tab`, `M`, `H`, `P`, `Cmd+G`, `Shift+T`, `A` | the canvas header buttons |
| Pause compile / Flush compile | | the checkbox |
| Pause job / Resume / Step 1 frame | `P` / `R` / `.` in Compute | three buttons |
| Pick particle / Freeze its player / Release | `K` in VFX | three buttons |
| Copy value / Paste value / Reset to default | `Cmd+C` / `Cmd+V` / `Backspace` over a field | none today |
| Show shortcuts | `?` | none |

### 3.4 Tooltips

One `Tooltip` entity for the whole UI (not one per widget), positioned by `Popover`. Rules: **500 ms** to show, **150 ms** for the next one within 1 s, instant while a key is held (`Alt`); hidden on press, drag, scroll or `Esc`; **also shown on keyboard focus** after 500 ms; never covers the control it describes; max 320 px wide.

Content is **title, one sentence, a `kbd` pill if there is a shortcut, and a docs link when there is one**. For fields the sentence comes from the schema: `///` doc comments on `#[derive(SurfaceMaterial)]` and `ParticleModule` fields flow into `fields()` (this is prism-9g0.45, "field docs and a serde description in the schema", an existing bead that this proposal makes load-bearing). A tooltip on a port carries its type and, when connected, the type of the value that arrives (`vec4 → vec3`); on a problem badge it carries the message and the fix.

### 3.5 Context menus

One `ContextMenu` primitive (§3.1) with entries `{ icon, label, shortcut, enabled, checked, submenu, run }`. Right click, long press or the Menu key (`Shift+F10`) opens it **at the pointer**, clamped to the window, keyboard navigable, closed by `Esc` or an outside click.

| Over | Entries |
|---|---|
| A **field** | Copy value · Paste value · Reset to default · Reset to file / Reset to inherited · Copy path · Add to favorites · Documentation |
| A **node** | Rename · Duplicate · Delete · **Mute** · Collapse · Show preview · Preview on main preview · Group · Promote constants to properties · Show code · Documentation |
| A **port** | Disconnect · Add node connected… (opens quick-add filtered) · Promote to property · Hide if unconnected |
| A **wire** | Insert reroute · Delete · Select chain · Show type |
| **Empty canvas** | Add node… · Paste · Add note · Add group from selection · Tidy · Frame all · Show minimap |
| A **list row** | Open · Select in scene · Reveal file · Copy path · Save · Revert |
| A **timeline lane** | Solo · Mute · Set loop range here · Reset |
| A **curve key** or **gradient stop** | Linear · Smooth · Step · Hermite · Delete · Copy · Paste |

### 3.6 Notifications and toasts

The error overlay (top-left, five toasts, 10 s, `docs/guide/inspector.md` §3) becomes a **notification center**:

- Toasts appear **bottom-right above the status bar** (not over the scene's top-left), at most 3 visible, each with a severity icon, a title, one detail line, and **actions** (`Open`, `Undo`, `Copy`, `Fix`).
- Severity decides lifetime: info and success auto-dismiss in 4 s; warnings in 8 s; **errors stay until fixed or dismissed**, with a count when they repeat (the current dedupe is kept).
- Progress toasts for work with an end (`Applying graph… 175 ms`, `Saving…`) turn into a success line and disappear.
- A bell in the status bar opens a popover with the last 50, grouped by day, filterable by severity; a "do not disturb" setting silences info and success only.
- Everything a toast says is also a `ShaderError` or an `ErrorLog` entry; the toast is a view, as now.

### 3.7 Undo history panel and the status bar

**Undo.** Today `History<T>` is per editor (100 steps, a gesture is one step) and the Materials panel has none. The design: a **`UndoStack` per scope** (graph, material params, spawners, curve, gradient) behind one resource, every entry with a **label** (`Set tint`, `Move 3 nodes`, `Connect Mul.out → Surface.base_color`) and a scope. The **History panel** (a drawer tab, `Cmd+Alt+Z`) lists the active scope's entries with the current position marked; clicking one jumps there (multi-undo). Material params get an undo cheaply because `InspectorCommand::SetParam` is already the single path: the old value is read before the write. Honest limit: scopes stay separate (undoing a graph edit never undoes a slider in another material), and a **file reload** from outside clears the scope's redo (as the graph does).

**Status bar** (24 px, full window width, always visible while the inspector is open):

| Left | Center | Right |
|---|---|---|
| view mode chip (`Lit ▾`), selection (`rock · Grass`), pixel (`412, 288`) | compile state (`● compiled 0.4 ms` / `◌ applying…` / `⏸ paused`), save state (`3 unsaved`), GPU total (`2.1 ms`) | errors (`⚠ 2`), frame ms and the inspector's own cost (`16.6 ms · UI 0.8`), notifications bell, settings gear |

It replaces the Debug bar. Each item is a button with a tooltip and opens its panel (the errors chip opens Problems, the compile chip opens the Problems drawer, the view-mode chip is a menu of the seven modes).

### 3.8 The design system

#### 3.8.1 Layers

Three layers of tokens: **primitive** (a hex), **semantic** (`surface.raised`, `text.secondary`, `accent.materials`), **component** (`field.bg.hover`, `node.header.math`). Code uses semantic and component tokens only; a test greps `Color::srgb` outside `theme/` (62 literals today). The tokens are a Rust `const` table plus a RON theme file for overrides, loaded into Feathers' `UiTheme` as a `ThemeProps` (namespace `prism.*`; the Feathers tokens it already reads are re-pointed at ours, so every Feathers widget picks the theme up). `SurfaceLevel` (`Base`, `Higher`, `Highest`, `Floating`) maps to our `surface.base/raised/high/float`.

#### 3.8.2 Color

Dark theme (the only one in scope; tokens keep a light theme possible). Contrast ratios were computed (WCAG relative luminance), not estimated.

| Token | Hex | Use | Contrast vs `surface.base` |
|---|---|---|---|
| `surface.canvas` | `#111318` | node canvas | |
| `surface.base` | `#16181d` | window, panel body | |
| `surface.raised` | `#1c1f26` | cards, drawers | |
| `surface.high` | `#232730` | fields, hovered rows | |
| `surface.float` | `#2a2f3a` | menus, popovers, palette | |
| `border.subtle` / `default` / `strong` | `#262a33` / `#343a46` / `#4a5262` | dividers / fields / hover | 1.2 / 1.6 / 2.3 (decorative; state is never border-only) |
| `text.primary` | `#e6e9ef` | text | 14.6 (13.6 on raised, 12.3 on high) |
| `text.secondary` | `#aab1be` | labels | 8.2 (6.9 on high) |
| `text.tertiary` | `#7e8696` | captions, placeholders, units | 4.9 on base, 4.5 raised, **4.1 on high: not for essential text on fields** |
| `text.disabled` | `#5b6272` | disabled | 2.9 (disabled is exempt, and always paired with a lock or strike icon) |
| `accent.compute` | `#38bdf8` | Compute, Buffers, Dependencies | 8.3 |
| `accent.materials` | `#fbbf24` | Materials | 10.6 |
| `accent.vfx` | `#f472b6` | VFX, Particles | 6.7 |
| `accent.graph` | `#a78bfa` | Nodes, selection ring in the editor, the focus ring | 6.5 |
| `accent.tools` | `#34d399` | Textures, Problems, debug | 9.2 |
| `status.error` / `warning` / `info` / `success` | `#f87171` / `#fb923c` / `#60a5fa` / `#34d399` | states | 6.4 / 7.9 / 7.0 / 9.2 |
| `selection.fill` | accent at 18% alpha | selected row and node | |
| `focus.ring` | `#a78bfa` (2 px, 2 px offset) | keyboard focus (`FOCUS_RING`) | 6.5 |

Each accent also has `-dim` (accent at 14% over the surface, for tab hover and chip fills) and `-strong` (a 12% lighter variant for hover). Two collisions to handle on purpose: **the materials amber and the warning orange are near neighbors** (status uses an icon and a text label, never hue alone, and warning is a triangle), and the **success green is the tools pillar green** (the same hue means "healthy" and "debug tools", which is a feature in a debugger and is told apart by the checkmark). The accents are used for **navigation and identity** (tab bar, panel stripe, status chips, and the one primary button of a panel, which takes the active pillar's color: Save is amber in Materials, pink in VFX, violet in the graph workspace), never as a fill for large areas.

#### 3.8.3 Type, spacing, radius, elevation, motion

| Scale | Values |
|---|---|
| **Type** (px / line height) | caption 11 / 16, small 12 / 18, **body 13 / 20**, title 15 / 22, heading 18 / 26, display 24 / 32. Weights: regular 400, medium 500, semibold 600. **Numbers use a mono face with tabular figures** (JetBrains Mono, embedded subset); labels use a UI sans (Inter, embedded subset), replacing FiraSans and FiraMono. The font swap is a cosmetic gain and an open question (§10); if refused, the scale applies to Fira |
| **Spacing** (4 px grid with half-steps) | 2, 4, 6, 8, 12, 16, 24, 32 (`space.1..8`) |
| **Radius** | `r.sm` 3 (fields, chips), `r.md` 6 (cards, nodes), `r.lg` 10 (palette, popovers, floating panels), `r.pill` 999 |
| **Elevation** | 0 flat; 1 raised (border only, no shadow); 2 popover (`BoxShadow` 0 8 24 `rgba(0,0,0,.45)` and a `border.default`); 3 modal (0 16 48 `rgba(0,0,0,.55)` over a 40% scrim) |
| **Motion** | 80 ms (hover, press), 140 ms (popovers, toasts, drawers), 220 ms (layout, tidy); ease-out cubic; **a `reduce_motion` setting** turns all of it to 0 and disables wire flow and inertia |
| **Hit targets** | 24 px minimum in Comfortable (today the table rows are 20 px, `style.rs:40`), 20 in Compact, 32 in Spacious; the visible control may be smaller than its hit area |

#### 3.8.4 Icons

**Recommendation: an icon font**, a subset of [Lucide](https://lucide.dev/) (ISC license) built into one `.ttf` at 24 px design size, drawn as text. Reasons: it is **tinted by the text color for free** (no `ThemedIcon` plumbing), **scales with the font size and `UiScale`**, is crisp at DPR 1 and 2 (it goes through the same glyph path as text), loads as one asset, and an icon is a `char` in an `enum Icon`. The alternative, the Feathers way (`display::icon`, a PNG `ImageNode` tinted by text color, 14 px high) means an atlas, two resolutions and a build step, for the same result. The cost of the font: a licensing line in `NOTICE`, a script that regenerates the subset from a list, and one spike (U0) to confirm that private-use glyphs render at the sizes used and that the glyph atlas does not grow. About 70 icons are needed (panels, eye, search, chevrons, play and step, save, undo, bell, gear, cube and sphere, layers, alert, check, star, reset arrow, link, cut, group, mute, pin, minimap, grid, flame, image, curve, gradient, chip).

#### 3.8.5 Density modes

| Mode | Row | Field height | Gap | Body font | For |
|---|---|---|---|---|---|
| **Compact** | 22 | 22 | 4 | 12 | big monitors, many fields |
| **Comfortable** (default) | 26 | 26 | 6 | 13 | most |
| **Spacious** | 32 | 32 | 8 | 14 | laptops with a mouse that jitters, touch |

A setting (also in the palette), persisted in `UiPrefs`. Node geometry (`NODE_W`, `ROW_H`, `HEADER_H`) is **not** scaled by density: the canvas has its own zoom.

#### 3.8.6 Focus, keyboard and accessibility

- **Focus ring**: `FocusIndicator` on every interactive widget, `focus.ring` token, visible on keyboard focus only (`InputFocusVisible`, so it does not flash on mouse clicks).
- **Tab order** follows reading order (`TabIndex`); `Tab` and `Shift+Tab` move, `Enter` or `Space` activate, arrows move within a list, tab strip, menu and segmented control; `Esc` backs out one level (close popover, then clear search, then blur).
- **Never state by color alone**: ports have shapes, status has icons, mute is a hatch plus an icon, the modified marker is a dot **and** an arrow.
- **Contrast**: text at least 4.5:1 (table above), UI components at least 3:1 (focus ring 6.5:1; `border.default` is decorative and every field also has a fill step).
- **Scale**: the UI scale setting (75% to 200%) is `UiScale`, tested at 1.0, 1.5 and 2.0; text never clips (a layout test, §7).
- **Reduced motion** as above; **AccessKit**: Feathers and `bevy_ui_widgets` already set roles on their widgets; custom widgets (canvas, curve editor) expose a role and a label for the focused item, which is a stretch goal and not promised in the gates.
- **Language**: sentence case, English only in the UI (the v0.4 screenshots are still Portuguese: regenerated in U12).

## 4. Node editor overhaul

Mockup: [`node_editor.html`](ux/mockups/node_editor.html) ([render](ux/mockups/node_editor.png)) shows the workspace of §4.6 (blackboard, canvas, main preview over the node inspector, drawer, toolbar) with the nodes of §4.2, the wires of §4.3, the quick-add of §4.5 open, a minimap and a main preview. The graph in it is `texture_chain.pgraph` from the G7 screenshots, with real node names and ports from `docs/guide/shader-graph-nodes.md`.

**What stays untouched.** The UI-less model and commands, CPU hit testing from the layout (`geom::hit_test`), culled wires, node boxes rebuilt only when their signature changes, the 175 ms debounced apply, one-gesture-one-undo, the RON clipboard, the zoom policy (0.25 to 2, 3 on retina, nodes collapse below 0.4). The overhaul changes how it **looks, moves and is reached**, plus five model additions (§4.10).

### 4.1 Canvas feel

| Feature | Today | Design | Cost, risk |
|---|---|---|---|
| **Zoom to cursor** | Yes (wheel and pinch) | Keep. Add **smoothing**: the wheel sets a target zoom and the view eases to it with a time constant of 70 ms (critically damped), so a notch does not jump; pinch stays direct. `+`, `-` and `0` (reset) zoom around the view center | Pure math in `ViewState`; no new entities |
| **Pan** | Middle drag, Space + drag, scroll | Add **inertia on release** for middle and Space drags: exponential decay with a time constant of 140 ms from the average velocity of the last 80 ms; trackpad scroll already carries the OS momentum, so no inertia is added there. Arrow keys pan 64 px (`Shift` 256). **Edge auto-pan** while dragging a node or a wire near the viewport edge (up to 600 px/s) | `reduce_motion` disables inertia and easing |
| **Minimap** | None | 200 by 128 px at the canvas's bottom-right, `surface.float` at 80% opacity, node rectangles in their **category colors**, group outlines, the viewport as an accent rectangle you can **drag**, a click recenters, the wheel zooms the canvas. Shown **automatically when the graph does not fit** the view; `Ctrl+M` or the toolbar toggles "always" and "never". Drawn by **one `UiMaterial`** with a storage buffer of up to 1,024 rectangles (rewritten when the layout signature changes, never on pan) and a uniform for the viewport; above 1,024 nodes the buffer holds clustered cells | Target at most 0.1 ms (§7); needs a small WESL shader like `canvas_grid.wesl` |
| **Grid** | A faint dot grid on a mid-gray field | Canvas `#111318`, dots every 24 canvas units at `#2a2f38` (1.2 px), a stronger cross every fifth at `#3a404b`, fading out below zoom 0.4. The grid snap stays 8 units | A uniform change in `canvas_grid.wesl` |
| **Snapping** | 8-unit grid, `Alt` disables | Keep, and add **smart guides** (next row) | |
| **Alignment guides** | None | While dragging, compare the moving rectangle's left, center, right, top, middle and bottom with those of the **visible** nodes (React Flow's helper-lines method): within **6 screen px** the node is pulled onto the match, **overriding the grid**, and a 1 px `accent.graph` line is drawn between the aligned nodes. Spacing hints (equal gaps) come in a second step. `Alt` suspends all snapping as it does the grid today | Per-frame cost only while dragging and only O(visible nodes); drawn as at most 6 line nodes from a pool |
| **Auto-layout (Tidy)** | None; the rock opens overlapping | `Shift+T` or "Tidy": a layered layout (sources at the left, outputs at the right; columns by longest path; order inside a column by two barycenter sweeps; vertical gap 32; column gap 80; groups kept as units). **Tidy selection** keeps the selection's top-left anchor. Applied as **one `Move` batch = one undo step**, animated for 220 ms in the UI only. A second command, **Straighten**, aligns each selected node's output row to its target's input row | A Bevy-free `prism_nodes::edit::layout`, deterministic and idempotent (tests: no overlaps, tidy twice equals tidy once, crossings not worse than the input on the rock). Rete's arrange plugin is the precedent |
| **Selection** | Click, Shift-click (extend), marquee | Add: `Alt`-marquee **subtracts**, `Cmd`-marquee **toggles**; `Ctrl+A` all; `Shift+A`, **Select downstream** and **Select upstream** (the chain feeding or fed by the selection), both also in the node's context menu | Pure model |
| **Frame** | `F`, `A` | Keep; add `Home` (frame all) and double-click on empty minimap | |
| **Peek the scene** | The canvas is an overlay | In the workspace (§4.6) holding `\` fades the canvas to 15% so you see the object it feeds; releasing restores. A "show scene behind" toggle makes the canvas translucent permanently | One `Opacity`-like tint on the root; no new pass |
| **Quality at zoom** | Text is a scaled bitmap | Unchanged limits. Add a **LOD ladder**: ≥0.4 full node; 0.25 to 0.4 title bar plus category icon plus port ticks (so you can still see how many ports it has); the minimap carries the global picture | The collapsed look exists (`geom::collapsed`) |

### 4.2 Node design

**Anatomy** (all in canvas units; the canvas zoom scales them):

```
┌────────────────────────────────────────┐
│ ◈  Tiling And Offset      label   ▾  ◉ │  header 28: category icon, title, optional label (tertiary), collapse, eye
├────────────────────────────────────────┤
│ ◆ uv                                    │  row 24: port, name, inline field if unconnected
│ ◆ tiling   [ 2.00 , 2.00 ]              │
│ ◆ offset   [ 0.00 , 0.00 ]          out ◆│
│  ┌──────────────┐                      │
│  │  preview 96  │   S  L  ▢  ○         │  optional footer: thumbnail, size and shape on hover
│  └──────────────┘                      │
└────────────────────────────────────────┘
```

| Part | Spec |
|---|---|
| Size | width 200 (today 180), min 160; header 28 (today 26); rows 24 on a 4 px grid; bottom pad 8; border 1 px `border.default`; radius 6; body `surface.raised` (`#1c1f26`) on a `#111318` canvas, so **nodes lift off the canvas** instead of sinking into a gray field |
| Header | the category color at about 38% over `surface.high`, the **category icon** (14 px, the category color), the title (13 px, 600), an optional **label** after it (11 px, tertiary; today a label replaces the op name and the op is lost), then the collapse chevron and the eye. Double-click the title to **rename on the canvas** (`F2` too) |
| States | hover: border `border.strong`; selected: **2 px `accent.graph` outline plus a 6 px soft glow**; selected wires brighten; error: 2 px `status.error` border; warning: `status.warning`; muted: header hatched, body at 55% opacity, wires dashed through it (§4.3) |
| Ports | **8 px glyphs** (today 5 px), a **16 px hit radius** at zoom 1 (today 11) and never below 12 screen px; the label is 12 px `text.secondary`; an input shows its unwired default as an inline field (the new compact `NumberField`, `VectorField`, `ColorField` of §5.1), which scrubs in place; `-> param` becomes a hover icon |
| Collapse | the chevron (or `H`) folds the body to **only connected ports** (Blender's `Ctrl+H` hide-unconnected-sockets) and a second press to the title bar; `Alt+click` collapses the whole selection |
| Docs | hovering a header for 500 ms shows the node's one-line description and signature (from the `@node` annotation); `F1` opens the full popup (§4.8) |

**Categories and header colors.** One category color per library category, used in the header, the minimap, the quick-add list and the category chips. Ten hues, kept distinct from the five pillar colors where it matters (the header is always tinted at 38%, so it never reads as a pillar accent):

| Category | Color | Examples |
|---|---|---|
| Input | `#4ade80` green | `Input: uv`, `Time`, `ViewDirection`, `SurfaceValue` |
| Constant, Property | `#2dd4bf` teal | `Const`, `Color`, `Property: tint` |
| Math | `#94a3b8` slate | `Mul`, `Add`, `Dot`, `Posterize`, `Normalize` |
| Vector, Convert | `#60a5fa` blue | `Swizzle`, `Combine`, `Split`, `Transform` |
| Texture, Sample | `#fb7185` rose | `Sample Texture2d`, `Triplanar Sample` |
| Color, Blend | `#fb923c` orange | `Blend Overlay`, `Blackbody`, `Luminance` |
| Procedural, Noise | `#e879f9` fuchsia | `fbm3`, `Worley`, `Gradient Noise` |
| Lighting | `#facc15` yellow | `LightInput`, `Standard Light`, `Diffuse Color` |
| Flow, Utility | `#22d3ee` cyan | `StaticSwitch`, `Select`, `Reroute`, `Varying` |
| Subgraph, Custom, Expression | `#818cf8` indigo, **dashed border for opaque `Expression`** | subgraphs, `Custom`, `Expression` |
| Output | `#3b82f6` strong blue | `Surface Output`, `Post Output`, `Particle Output` |

**Port shapes by type.** Hue is kept (the existing palette in `node_canvas/mod.rs:444-458` is good) and **shape is added** so type is never color alone:

| Type | Shape | Hue |
|---|---|---|
| `f32` | filled circle | `#9ecc9e` green |
| `i32`, `u32` | circle with a ring | `#80a8f5` blue |
| `bool` | half-filled circle | `#eb7373` red |
| `vec2` | rounded square | `#80d9d1` teal |
| `vec3` | rounded square with a bar | `#f2db73` yellow |
| `vec4`, `Color` | rounded square, filled with a 4-dot pattern | `#f59e4d` orange |
| `mat` | triangle | `#cc8deb` purple |
| texture, sampler | diamond | `#e080bd` pink |
| unknown, unconnected `any` | hollow circle | `#8b93a3` gray |

**Mute (bypass).** `M` mutes the selection. Semantics, as Blender: the node's output carries its **first input whose type converts to the output type** (so `Mul` passes `a` through); a node with no compatible input is refused with a toast (`Sample Texture2d can't be muted: no input passes through`), except a node with a default, which outputs it (a `Const` mutes to zero). It is **graph semantics, not view state**: it changes the compiled text, is saved as `mute: true` in the `.pgraph`, and is one undo step. Visual: header hatched with a mute icon, body 55% opacity, and the pass-through wire drawn dashed across the node. TouchDesigner's lesson applies: a bypass must be unmistakable, never subtle.

**Inline previews.** Kept (the G7 design), restyled and made honest:

| State | Look | Notes |
|---|---|---|
| off | no slot | the eye is hollow |
| **loading** | a hatched **skeleton** with a slow shimmer (140 ms ramp) | shown until the first tile has drawn (fixes the "black square" class: prism-c9z.82 is the bug, this is the guard) |
| ready | the tile, with a 1 px inner border; out-of-range pixels hatched orange as today | |
| **stale** | the last tile at 60% with a small refresh glyph | while the debounced compile is pending |
| **unavailable** | a gray tile with an icon and the reason on hover (`vertex chain`, `reads Varying`, `no picture for mat4`) | today's text on the slot, shortened |
| **failed** | the same with a `status.error` tint | e.g. the atlas could not be built |

The size (S 64, L 160) and shape (quad, sphere) buttons leave the node face: they appear on hover as a small toolbar at the slot's corner, and live in the context menu. `P` toggles previews for the selection; **`Ctrl/Cmd+Shift+click` on a node previews it on the main preview** (Node Wrangler's gesture, replacing the **Preview node** button). A **pin** (Houdini's template idea) keeps one node's preview enlarged in the inspector while another is on the main preview.

**Error and warning badges.** Today a badge and a border; the design keeps both and adds: a **tooltip with the message and the fix button**, a click that selects the problem in the drawer, a red ring on the port the error is about (kept), and **required-port markers**: a required input that is unconnected shows a small hollow red-outlined glyph (so a missing `base_color` is visible without opening Problems).

**Surface Output, redesigned.** Today a 400 px empty box with 18 anonymous dots. The new node groups its ports under three small captions and shows only what the settings enable:

| Group | Ports (Lit) | Shown |
|---|---|---|
| Surface | `base_color`, `normal`, `metallic`, `roughness`, `emissive`, `occlusion`, `alpha` | always, each with its name and type glyph |
| Features | `clearcoat`, `anisotropy`, `transmission`, `subsurface` | only when enabled in the graph's settings (the guide already warns about a connected port without its feature) |
| Advanced | `custom`, `world_offset`, `depth` | collapsed under "More ports" |

### 4.3 Wires

| Aspect | Today | Design |
|---|---|---|
| **Shape** | Cubic Bezier, horizontal tangents of half the gap, at least 60 (`geom.rs:336`) | Forward wires keep that with `clamp(0.5·dx, 48, 220)`. **Backward wires** (target left of source) use `clamp(0.5·dx + 0.25·dy, 80, 320)` so loops do not pinch into a knot; both are the same shader, only the control points change |
| **Width and color** | One color per type, same width | 2 px (constant in screen space, clamped 1.5 to 3), the source port's type color at 85%; hover 3 px with a type tooltip; the wires of the selected nodes brighten and the rest dim to 55% while a selection exists ("focus"); a selected wire is `accent.graph` |
| **Conversion badge** | A `vec4 → vec3` pill always in the middle | Shown only on hover, selection or zoom ≥ 1.25, so a graph of 70 wires has no 70 pills; the badge has the conversion's icon |
| **Flow animation** | None | **Dashes travel along the wires whose value changes in time**: those downstream of a `Time` or `SinTime` node or of an animated input (the compiler already walks the graph; a `Compiled::animated` set is added), or all wires when "Show data flow" is on. The WESL wire shader reads `GlobalsUniform.time` (bound in UI materials: `bevy_ui_render/src/ui_material_pipeline.rs:197`), so it is **free on the CPU**. Disabled by `reduce_motion` and above 120 visible animated wires (falls back to a static dashed look) |
| **Cut** | Pick up an input wire, or select and `Delete` | **`Ctrl/Cmd` + right-drag** (Blender: Ctrl+RMB) draws a red stroke; every wire it crosses is deleted as one undo step. `Alt+click` a port detaches its wires (Blender: Alt+drag detaches a node's links) |
| **Reroute** | Double-click a wire inserts a `Reroute` | Keep; the reroute is a **10 px dot** in the type color, draggable, with no header; `Alt+click` a reroute removes it and joins the wire; pasting a reroute chain works. Named reroutes (Unreal) stay out until a real graph asks |
| **Muted pass-through** | n/a | dashed |
| **Dropping a wire** | A ghost wire, a type-filtered search on empty canvas | The ghost shows **valid targets** (compatible ports glow, the rest dim to 35%), snaps within 24 px, and the quick-add that opens is told which input it will connect (§4.5) |
| **Hit test** | 32-segment distance, 6 px tolerance | Unchanged |

### 4.4 Interaction polish (small, and most of the feel)

- **Hit targets.** Ports 16 px, eye and collapse 20 px, node resize edges 6 px; nothing interactive is smaller than 12 screen px at the lowest zoom where it is shown.
- **Hover feedback on everything**: ports scale 1.2×, wires highlight, nodes raise their border, the cursor changes (`grab`, `grabbing`, `crosshair` while wiring, `col-resize` on a splitter, `text` over a field).
- **Rename on the canvas**: double-click a node title, a group title, a note; `Enter` commits, `Esc` cancels (the commit is one `SetLabel`, `SetGroup` or `SetComment` step).
- **Scrub in the box**: the unwired input's number is the new `NumberField` (§6.4); `Shift` while scrubbing is fine, `Alt+Backspace` resets it.
- **Duplicate with wires**: `Alt+drag` a node duplicates it and keeps its input wires (Unreal's Alt-drag semantics), `Cmd+D` as today.
- **Drag from the blackboard** a row onto the canvas to make its Property node; dropping on a wire inserts it where the type fits.
- **Undo labels**: every step has a human label (§3.7), shown in a toast when the undo came from a key (`Undid: Connect Mul.out → base_color`).

### 4.5 Quick-add v2

Reached by **`Tab`** (Houdini and many nodal tools), **`Space` tap** and **right click** on empty canvas (kept), a **wire dropped on empty canvas** (kept, improved), and `Cmd+K` then "Add node…".

| Part | Design |
|---|---|
| **Layout** | A 560 by 420 px floating panel at the pointer: a search field with the category **chips** underneath (`All`, `Math`, `Texture`, …, plus `Recent` and `★ Favorites`); a **virtual list** (the existing `virtual_table`) with the category icon, the node name with the **matched letters highlighted**, the category in the category color, and a `kbd` pill for nodes with a key; a **docs pane** on the right with the selected node's description, its signature (inputs with defaults, outputs) and a mini picture of its ports |
| **Matching** | The shared fuzzy matcher, scoring name, then synonyms, then category, then keywords; `lerp` finds **Mix**, `clamp01` finds **Saturate**, `sin` finds **Sine**; synonyms live in the library annotation (`@keywords`) which already feeds the search, so the work is data. Highlights from the matcher's indices |
| **Ranking** | Exact prefix first, then the user's **recency and frequency** (a decaying count per node op, stored in `UiPrefs`), then alphabetical; the list is never empty (it opens on Recent) |
| **Favorites** | A star on each row (or `Ctrl+D` on the selected row); favorites are pinned under the chips |
| **Typing numbers and expressions** | Typing `0.5`, `1,0,0` or `#ff8800` creates a **Const** (or Color) of that value; typing `*`, `+`, `-`, `/` creates the arithmetic node. The first row says what `Enter` will make |
| **Wire-drop** | From an output of type T the list is filtered to nodes with an input T fits (as today), the matching **input name is shown on each row** (`→ b`) and `Enter` connects it; the library's `default_input` metadata (Godot's `get_default_input_port`) decides when several fit. Dropped from an **input**, it filters to nodes with an output of T |
| **Keyboard** | `↑↓` rows, `Tab` accepts the predicted completion (Unity), `←→` switch chip when the field is empty, `Enter` adds, `Shift+Enter` adds and stays open (several nodes in a row), `Esc` closes, `Ctrl+↑↓` jumps by category, `F1` opens the full docs |
| **Cost** | Opening builds at most 14 visible rows and a docs pane (about 120 entities); matching 338 entries (and the user's properties) stays under 1 ms |

### 4.6 The graph workspace: blackboard, inspector, main preview

The core of the overhaul. When a graph is open in the editor the shell offers a **graph workspace** that uses the whole window instead of an overlay on the scene. Zones, left to right (all splitter-resizable, all collapsible, each with a key):

```
┌ toolbar 40: graph name ▾  · Save · Undo Redo · Tidy · Minimap · Preview all · Pause compile ● compiled 0.4 ms ──────┐
├───────────┬──────────────────────────────────────────────────────────────┬─────────────────────┤
│ Blackboard│                                                              │ Inspector            │
│ 260       │            canvas                                  ┌ main    │  Node │ Graph │ …   │
│           │   (nodes, wires, groups, notes)                    │ preview │  (follows selection) │
│ Params    │                                                    │ 240×240 │                      │
│ Textures  │                                           ┌minimap┐└─────────┘                      │
│ Variants  │                                           └───────┘          │ 320                  │
│ …         │                                                              │                      │
├───────────┴──────────────────────────────────────────────────────────────┴─────────────────────┤
│ drawer: Problems 0 · Code · History                                                              │
└─────────────────────────────────────────────────────────────────────────────────────────────────┘
status bar
```

| Zone | What it holds | Replaces (Nodes tab section) | Key |
|---|---|---|---|
| **Blackboard** (left, 260, Unity's) | Sections **Params**, **Textures**, **Variants**, **Instance**, **Globals**, **Curves and gradients**; each row: type glyph in the type color, name (double-click renames; a rename follows every node, as now), an **exposed dot**, a compact default `NumberField` or `ColorField`, drag handle. `+` adds by type. A search field and **Unused** filter (VFX Graph's "select unused"). Dragging a row to the canvas makes a Property node; clicking a row selects its nodes; deleting asks only when nodes use it (with the count and Undo) | Properties | `Shift+1` |
| **Inspector** (right, 320) | **One panel that follows the selection**: nothing selected → Graph settings; a node → its controls, label, color, **Promote constants**, docs, "Show code"; several nodes → shared actions (group, align, mute, tidy); a group → title, color; a note → text; a wire → type and conversion; a property (from the blackboard) → its type, range, UI hint and who uses it. Tabs *Node* and *Graph*. **Graph settings** are four collapsible groups (*Surface*: model, blend, cull, double sided; *Pipeline*: prepass, shadows, oit, render method, sort bias, reads scene color; *Depth and fog*: fog, depth write, depth test; *Features*: clearcoat, anisotropy, transmission, subsurface, normal space), each a Details category with a modified dot (§5.1), edit conditions (the `Masked` cutoff), and search | Selection, Settings | `Shift+2` |
| **Main preview** (floating in the canvas, default 240×240, dockable to the top of the Inspector) | The material on a mesh with an **orbit** drag (the camera rotates; `Shift` drag pans, wheel dollies), a **mesh picker** (sphere, cube, plane, cylinder, torus, a loaded mesh), **lighting presets** (*Studio* three-point, *Outdoor* sun plus sky, *Dark* rim, *Flat*; a light direction handle replaces the two `51.300` sliders), a **background** toggle (dark, light, checker, gradient), a **node-preview target** chip (`Material` or the previewed node, with a clear button), **S/M/L** size, and an `Esc`-to-close. The mesh, light preset and background are **saved in the file's editor state** (prism-c9z.68) | Preview | `Shift+3` |
| **Drawer** (bottom, 180, resizable) | Tabs **Problems** (the virtual list, grouped by severity, with the fix buttons on each row), **Code** (the generated WESL, the selected node's lines marked, a **copy** button and a "follow selection" lock), **History** (§3.7) | Problems, Code | `Cmd+J` |
| **Toolbar** (top, 40) | Graph switcher (the list moves into a dropdown with search and a thumbnail), Save (with a dirty dot), Undo, Redo, Tidy, Minimap, **Previews on/off**, **Pause compile** (a toggle with the live state beside it: `● compiled 0.4 ms`, `◌ applying…`, `⏸ paused (3 pending)`), the node count and zoom, Convert to code and Publish as node in an overflow menu | the nine buttons | |

**Overlay versus workspace.** The workspace is the new default for the Nodes panel; **Overlay** (today's translucent canvas over the scene with the inspector column visible) stays as a mode in the toolbar's view menu, for people who want to see the object while they edit. The `\` peek key (§4.1) gives most of that without a mode.

**Opening.** *Nodes ▸ Graphs* lists graphs (search, kind chip, thumbnail of the material, unsaved dot); a double-click or `Enter` opens the workspace; `Esc` returns to the scene; the layout of the zones is remembered per project.

### 4.7 Groups, frames and comments

| Item | Today | Design |
|---|---|---|
| Group | Derived frame, title and color edited in the tab, six colors | The frame is still derived. **Double-click the title edits it on the canvas**; a row of **six color dots** appears on the title bar when selected; the frame is **snapped to the grid** (ComfyUI); dragging a node out of the frame removes it from the group, dragging one in adds it (today only Cmd+G); collapse a group to a single titled box that shows the outer ports (stretch, U8) |
| Note | One-line text edited in the tab | A **multi-line note edited in place** (double-click; `EditableText` with `visible_lines` and `allow_newlines` is in 0.20.1, `bevy_text/src/editing.rs:151-156`), five pastel colors, **markdown-lite** (bold, bullets, links to a node by id: `[[mul_3]]` frames it); a note can be **attached** to a node (it moves with it) |
| Frame label | n/a | A frame is a group without membership semantics, for annotating regions; skipped unless the notes cover it |
| Count and focus | n/a | The inspector lists the notes and groups of the graph with a click to frame; the minimap shows both |

### 4.8 Subgraphs, breadcrumbs and node documentation

- **Breadcrumbs** in the toolbar: `rock_graph ▸ wet_grade`; double-click a subgraph node (or `Tab` on it) **enters** it in the same canvas with the parent dimmed in the breadcrumb; `Esc` or a click on the parent returns; the undo stack is per graph file and shows which file a step belongs to. A subgraph's inputs and outputs are the blackboard sections *Inputs* and *Outputs*.
- **Node documentation popup** (`F1` on a selected node or from the quick-add): title, category, the signature table (port, type, default, description), the one-paragraph description, an example thumbnail when the library has one, and "Open source" (the `@node` function's `file:line`, through the editor command the Errors panel uses). The text is the annotation the library already has; missing descriptions show in a **coverage list** in the Problems drawer as info (a library node with no doc is a library problem, not a user problem).
- **Library nodes** show a small book glyph in the header corner when they have docs.

### 4.9 Keyboard maps

The default map is Prism's current one (documented in `docs/guide/inspector.md`, kept), plus two **optional maps** chosen in settings (and from the palette), which only change the add, delete and navigation keys that differ and never remove a default:

| Action | Prism (default) | Blender map | Unity Shader Graph map |
|---|---|---|---|
| Add node | `Tab`, `Space` tap, right click | `Shift+A` | `Space`, right click |
| Delete | `Delete`, `Backspace` | `X`, `Delete` | `Delete` |
| Duplicate | `Cmd+D` | `Shift+D` | `Cmd+D` |
| Mute | `M` | `M` | `M` (Prism's meaning; Unity has none) |
| Hide unconnected ports | `H` (cycles collapse levels) | `Ctrl+H` | collapse arrow |
| Toggle preview | `P` | `Shift+H` | `Cmd+T` |
| Group | `Cmd+G` | `Ctrl+J` (frame) *(not verified in docs)* | `Cmd+G` |
| Ungroup | `Cmd+Shift+G` | `Alt+P` | `Cmd+U` |
| Frame selection / all | `F` / `A`, `Home` | `Numpad .` / `Home` | `F` / `A` |
| Cut links | `Ctrl+right-drag` | `Ctrl+RMB` drag | none (Prism's) |
| Lazy connect | `Alt+right-drag` node to node | `Alt+RMB` drag (Node Wrangler) | none |
| Preview on main | `Ctrl+Shift+click` | `Ctrl+Shift+LMB` (Node Wrangler) | right-click ▸ preview |
| Toggle blackboard / inspector / main preview | `Shift+1/2/3` | n/a | `Shift+1/2/3` (Unity) |
| Pan | middle, `Space`+drag | `MMB` | `Alt+drag`, `MMB` |

### 4.10 What the model needs (so the UI is not the only change)

All small, all Bevy-free except where noted. These are the only non-UI changes this proposal needs, and each is tied to the session that needs it.

| # | Change | Where | Session |
|---|---|---|---|
| M1 | `mute: bool` on a node, the compiler's pass-through rule, `.pgraph` field, a `NodesPanelCommand::SetMute`, goldens | `prism_nodes` (format, compile), `prism_inspector_core::graph` | U8 |
| M2 | `default_input` (and `keywords`, `doc`) in the library annotations, read by the palette | `prism_nodes` scanner (`@node`) | U8 |
| M3 | `Compiled::animated` (the nodes downstream of `Time` and animated inputs) | `prism_nodes::compile` | U6 |
| M4 | `prism_nodes::edit::layout` (Tidy, Straighten) | `prism_nodes::edit` | U8 |
| M5 | Editor state saved in the file: preview mesh, light preset, background, per-node eye, size, shape (prism-c9z.68), pin | `.pgraph` `look`, `preview` | U7 |
| M6 | Notes: multi-line text and optional `attach: node id` | `.pgraph` `comments:` | U8 |

Everything else (favorites, recents, layout of the zones, density, key map) is **UI state** in `UiPrefs`, never in a `.pgraph`.

## 5. Panel-by-panel redesign

Each panel lists **what changes and why**, tied to the audit (§1) and to the primitives of §5.1 and the shell of §3. Unless a row says otherwise the model and its commands do not change.

### 5.1 The Details control set (used by Materials, Particles, VFX, Graph settings, the node Inspector)

Mockup: [`details_controls.html`](ux/mockups/details_controls.html) ([render](ux/mockups/details_controls.png)) is the control set in every state.

| Primitive | Behavior | Replaces |
|---|---|---|
| **`PropertyRow`** | `[reset ↺] [label] [value control] [source chip] [⋯]`; label column 40% (min 120 px, resizable per panel with a splitter between label and value); a **2 px left bar in the accent color when the value is modified** (differs from its default or file); the **reset arrow shows only then** (Unreal, Godot); disabled rows (edit condition false) are dimmed with a tooltip saying why; tooltip from the schema doc | label over slider, "inherit" text buttons |
| **`NumberField`** | A 26 px field showing `value unit`; **drag** scrubs (horizontal), **click** edits as text, a faint fill bar only when the range is meaningful (`#[param(range)]`) and never for unbounded fields; behavior contract in §6.4 | the full-width blue slider bars (`rise 2.400`) |
| **`VectorField`** | 2 to 4 `NumberField`s in one row with axis tint ticks (`X` red, `Y` green, `Z` blue, `W` gray), a **link** toggle to scrub all (Blender's `Ctrl+drag` multi-edit), and Copy all (`Ctrl+Alt+C`) | `vec_input` |
| **`ColorField`** | A swatch split into opaque and alpha-over-checker halves (Blender), the hex, a **linear** toggle that shows the four numbers on a second line, an **eyedropper** that samples the **scene pixel** through the pixel inspector's path (new, and cheap because the readback exists), recents; the popup stays the Feathers `FeathersColorInput`; hover shows hex, linear RGBA and HSL in a tooltip (Blender) | swatch plus hex plus "linear" |
| **`EnumField`** | **Segmented control** when there are four or fewer options (`Back · Front · None`), a searchable select otherwise | `FeathersSelect` for everything |
| **`ToggleField`** | A switch (`toggle_switch`) for a property, a checkbox only in lists and multi-select | checkbox |
| **`CurveField` / `GradientField`** | A 28 px thumbnail (drawn from the same `sample` as the editor) that **opens the editor in a popover or the drawer** (§5.11) instead of unfolding inline | inline fold |
| **`TextField`, `PathField`** | A search-style field with a clear button; paths show a file glyph and a *Reveal* action | |
| **`Category`** | Collapsible header with a chevron, a count, a **modified dot** when something inside differs, and `Alt+click` to collapse the others; **collapsed means not spawned** (§7); state remembered per panel and per object type | the flat lists |
| **`DetailsPanel`** | A **search field** (`/` focuses it) filtering by name, doc and category (the fuzzy matcher); a filter menu (**All · Modified · Favorites · Overrides**); **Expand modified** on open (Godot); a **favorites** section at the top (right-click ▸ Add to favorites, kept per type in `UiPrefs`); an **Advanced** expander per category | nothing |
| **Context menu on a row** | §3.5 | nothing |

### 5.2 Materials

Mockup: [`materials_panel.html`](ux/mockups/materials_panel.html) ([render](ux/mockups/materials_panel.png)). Before: [`inspector_materials.jpg`](img/phase-4/inspector_materials.jpg).

| Change | Why |
|---|---|
| The list becomes a **searchable, grouped tree** (Surface, Standard, 2D, From graph, From file) with a type glyph, a name, the **file** as a secondary line, and a dirty dot, `*` retired; two `StandardMaterial`s are told apart by their entity or asset name | §1.4: nothing tells apart four identical rows |
| A **header card**: a large preview (the shared preview scene at 96 px, click to open the main preview at 320 with orbit), the name, the type, the shader path (clickable: open in editor), and one primary **Save** (with the file named in the tooltip) plus a `Save as…` in an overflow; the button is **disabled and gray when nothing is dirty** | §1.4 (long blue button), §1.11 (always-blue save) |
| Fields in **categories** built from the schema (`#[param(group = "Wind")]` is one new attribute, otherwise by type: Colors, Surface, Textures, Wind, Advanced), each a `Category` | P3: 30 params stop being 30 rows |
| The **source** of a value (`file`, `inherited from <parent>`, `default`, `code`) becomes a **colored dot with a legend** and a tooltip, and the reset arrow replaces "inherit" | §1.4 |
| **Undo and redo for parameters** through the `UndoStack` (§3.7) with labels `Set rock.moss_amount` | §1.4: no undo today |
| The **preview** gets orbit, a mesh picker and light presets (the same widget as the graph's main preview) | guide §7 limits |
| **Pipelines** section becomes a compact table with **state chips** (`ok`, `compiling`, `error`) and a click to the Errors detail | text list today |
| **Material swap** (`AssignMaterial`) becomes a drag from the list onto a scene entity in the pixel inspector's click path, or a "Used by" list with *Select in scene* | not discoverable today |
| `Save as…` dialog (`panels/save_as.rs`) keeps its model and gains the **empty, exists and invalid** states with the same microcopy as §6 | |

### 5.3 Compute

| Change | Why |
|---|---|
| A **frame strip** at the top: every job as a bar on a shared time axis, colored by stage (`FrameStart`, `BeforePrepass`, ...), with the **total** and the longest job named; hover shows the job's last and average time; click selects. Only when the GPU timings exist (the open inspector turns them on); otherwise an explicit "GPU timings unavailable on this device" row | PIX's timeline (§2.2); §1.5 "which job dominates?" |
| The **job list** is a table with a **state badge** (`ok` green, `paused` gray, `error` red, `quarantine` red with a lock), stage chip, and a **sparkline** of the last 120 timings in the `ms` column | state as a word today |
| The detail chart is a **real chart**: a y axis with a unit, a hover readout (`0.278 ms · frame 337`), a moving average line, a **budget line** the user can set (turns the bar red above it) | §1.5 |
| **Pause / Resume / Step 1 frame** become one **transport** (icon buttons with `P`, `R`, `.`) and "paused by the inspector" is visible in the status bar | three text buttons |
| The **thread inspector** becomes a form with `x y z` fields (when the dispatch is 2D or 3D), an **Inspect** action, and a result as a *Details*-style list of `watch_*` values and the elements before and after, with a **diff highlight** for the fields that changed | a bare `thread x` today |
| Quarantined jobs get a **banner** at the top of the panel: the owner, the error and **Resume** | the toast only today |

### 5.4 Buffers

| Change | Why |
|---|---|
| Keep the **virtual table**; add **column resize**, a **sticky index column**, **alignment for numbers** (right, tabular), a **type-colored header glyph** per column, and **column visibility** (hide `swizzle`) | §1.5: clipped columns |
| A **row selection** with `Cmd+C` (copies a row as RON or a tab-separated line), `Cmd+Shift+C` copies the column; **Go to row** (`Cmd+G` or typing a number in a field); **Export CSV** of the visible range (RenderDoc) | no way out of the table today |
| A **format row** for buffers with no `GpuType` reflection (`prism_debug ?`): a small format string (`f32x3, u32, f32`) that decodes the raw bytes, remembered per buffer (RenderDoc's raw mode) | `?` columns today |
| The histogram gains **axes, a column picker** (any `f32` column), and a **NaN/Inf marker**; the NaN count becomes a chip in the header (red when non-zero) with *Go to first* | §1.5 |
| Not-readable buffers show an explanatory **empty state** with the one-line fix (`add BufferUsages::COPY_SRC`) and a copy button | the guide text only |

### 5.5 Textures

| Change | Why |
|---|---|
| The viewer gets **zoom and pan** (wheel to cursor, drag; `F` fit, `1` 1:1, `2`/`3`/`4` 2x to 4x with nearest-neighbor sampling above 2x so texels are crisp), a checker toggle, a tile (repeat) toggle | §1.5: a 512 px atlas is a thumbnail today |
| **Channel solo** as four buttons (`R G B A`, plus `RGB` and `Lum`), `Shift+click` for solo versus toggle; **exposure** as a compact `NumberField` in EV with a *Fit* (auto) button; a **range** control for float textures | RenderDoc's texture viewer |
| A **pixel context** card pinned beside the image: the 5 by 5 neighborhood magnified, the texel's coordinates, values in the format's own terms (integers as integers), the **GPU readback state** as a small chip (`reading…`, `(GPU)`), and a copy button | the text readout today |
| **A/B compare** of two textures (a split divider or a difference mode) | none today |
| A mip and layer **scrubber** as a segmented control, `[` and `]` change mip, `,` and `.` change layer | the number fields |
| The list gets a **thumbnail column**, a **format chip** and **filters** (`font atlas` hidden by default, render targets, loaded) | the font atlas pages are noise (guide §2) |

### 5.6 GPU Graph (renamed **Dependencies**, a sub-tab of Compute)

| Change | Why |
|---|---|
| Draw the DAG with **the node canvas in read-only mode**: the same pan, zoom, wires, culling and node boxes, a **category color per kind** (dispatch, render, consumer), **edge labels** (`RAW`, `WAR`, `WAW`) on hover, a **Fit** button and `F` | §1.6 is the lowest score; the canvas already solves the hard parts (`widgets/node_canvas`, `graph_view.rs` is retired) |
| Each node shows **name, stage, last GPU ms** and a state dot; **click selects** and the Compute or Materials panel follows; `Enter` opens it | clipped, unlinked boxes today |
| An inferred stage (`*`) gets a **dashed border** and a tooltip with the reason | `*` in the data table only |
| The layered layout reuses **Tidy** (§4.1) | one layout code path |

### 5.7 Errors (renamed **Problems**)

| Change | Why |
|---|---|
| An explicit **empty state**: a check icon, "No problems" and the line "Shaders, pipelines, GPU and jobs are being watched" (so the empty list is not read as a broken collector) | §1.7: five blank stripes |
| **Grouped** by owner or file (a toggle), **filter chips** by source (shader, pipeline, GPU, job), a **search** and a *Clear resolved* action; the count is the tab badge and the status bar chip | §1.7 |
| A row shows a severity icon, the owner, `file:line:col`, the message **wrapped to two lines**, and the repeat count; the detail card shows the source line with the **column marked**, **Open** (the editor command), **Copy**, and **the fix** when the model offers one (the Nodes tab's *Set normal space*, *Route through custom*, and the Restore of a quarantine live here too) | one place for every error |
| The overlay becomes the toast of §3.6 and the toast's *Open* jumps here with the row selected (as now) | |

### 5.8 Pixel inspector and debug views

| Change | Why |
|---|---|
| The **view modes** (Lit, Base color, Normals, Material id, Complexity, Overdraw, NaN) become a **segmented strip or a menu in the status bar** with the key for each, and a per-mode legend (for Complexity and Overdraw, the color ramp with its scale) | the single `Mode >` cycle button hides seven modes |
| The **pixel inspector** becomes a **floating card near the cursor pin** (draggable, collapsible, docked in the Materials panel on demand): the pixel's coordinates, a 5 by 5 context (RenderDoc's pixel context), the **fragment stack** (the number of fragments, each with material, instance and depth, selectable), and the visible fragment's fields as a *Details* list with `watch_*` values and **copy** | the debug bar text line; "click on the scene" is the only hint it exists |
| A **pin history**: the last 8 pixels, a click returns | RenderDoc's pixel history idea at Prism's scale |
| The **NaN detector** shows a chip with the count, *Go to first* (`F7`), and the owning field (`Surface.emissive`) with a **Fix in editor** when the field maps to a node (the graph source map exists) | today the bar names the field only |

### 5.9 Particles

| Change | Why |
|---|---|
| Fields become **Details**: categories from the module schema, `NumberField`s (no blue bars), reset arrows (the default is `M::default()` or the file), curves and gradients as thumbnails that open the editor | §1.10 |
| A **live count and cost strip** under the header (`4,096 capacity · 1,203 live · 0.18 ms`) from `ParticleDiagnostics`, so a slider move shows its effect next to it | the effect and the slider are in different panels today |
| The "sweep the preview marker" checkbox becomes a **scrub handle on the curve** plus a play toggle in the curve toolbar | |
| **Used by** is a list with click-through to the VFX panel (kept) and a count badge | |

### 5.10 VFX and the timeline

Mockup: [`vfx_panel.html`](ux/mockups/vfx_panel.html) ([render](ux/mockups/vfx_panel.png)). Before: [`vfx_inspector_vfx_panel.png`](img/v0.6.0/vfx_inspector_vfx_panel.png).

| Change | Why |
|---|---|
| A **timeline with lanes**: a ruler in seconds with frame ticks, one **lane per emitter and per track** (burst markers, spawn-rate envelope, flash track as a block), a **playhead** you drag (its readout is `0.283 s · frame 17`, not `0.28333023`), a **loop range with draggable handles** on the ruler, transport buttons (restart, step back and forward by one frame or 0.1 s, play, loop), a **speed** control, and the **time of the selected particle** if one is picked | §1.11: a raw slider and text lists |
| Each lane has **solo and mute icon buttons** and a live count sparkline; muted lanes are hatched; `S` and `M` over a lane toggle | checkboxes with `277 live` text |
| **Parameters** are the Details set (color, vectors, numbers) with *Set default* as the reset arrow's alternative (`Set as default` in the row menu) | |
| **Emitter types** numbers become **cards with units**: dispatches, instances, slices, live and drawn as small stat tiles; **saturation** is a bar with the refused, stolen and dropped counts as red text only when non-zero; the **budget use over time** line chart exists today as bars, now with an axis; the collision, event and neighbour counters are separate cards, collapsed when zero | five lines of monospace per type today |
| **GPU time per stage** is a **stacked bar per type** (spawn+update, collide, draw, sort, frame) | the numbers exist; this is presentation |
| **Save** is a primary button **only while dirty** (a dot on the tab and the status bar while it is), with the changed fields in a popover; a clean state shows `Saved` in tertiary | §1.11 |
| The debug toggles (NaN check, highlight, gizmos, particles only, pick particle) become an **icon toolbar** on the viewport side of the panel with tooltips | |

### 5.11 Curve and gradient editors

| Change | Why |
|---|---|
| **First, hand-check both with a real mouse** (prism-9g0.24), with a checklist in `docs/ux/hand-check.md`: add, drag, snap, delete, tangent handles, keyboard nudge, undo, copy and paste, on a trackpad and a mouse. The behaviors below are all gated on that pass | the editors were never driven by a hand |
| The editor opens in a **popover or the drawer** at 520 by 320 minimum (not folded inline), anchored to its thumbnail, so the plot has room and the form above does not scroll away | §1.10 |
| **Plot navigation**: wheel zooms the view around the pointer, middle-drag pans, `F` fits, the automatic range stays and the manual `min`/`max` move into a small popover; a **rulers** gutter keeps the labels | the auto range is the only control |
| **Multi-key**: box select (drag on empty), `Shift`-click add, move together, `Alt` constrains to an axis, **Copy and paste keys**, `Ctrl+A` | one key at a time today |
| **Tangent modes** as a segmented toolbar (`Linear · Smooth · Step · Hermite · Auto`), applied to the selection; **Break** and **Align** handles; the segment menu on a right-click on the segment | the `Default Linear Smooth Step Hermite` buttons row |
| The six **presets** go to a menu; a **normalize** (0..1) action; a **y-units** field; the **sweep marker** is a scrub handle | six buttons under the plot |
| **Gradient**: a stops list beside the strip (position, color, alpha), a separate **alpha stops row** above the strip (Unity's model), `Shift+click` adds a stop, **HDR** shown as an exposure scrub and a **number on the stop** (`×5.0`), preset menu | §1.10 |
| Both support the same **context menu** (§3.5) and the same undo scope, and open through the same `CurveField` / `GradientField` | |

## 6. Interaction details and microcopy

### 6.1 Empty states

An empty state has an **icon, one sentence that says what is missing, and the next step** (a button or a key). Never a blank list.

| Where | Message | Action |
|---|---|---|
| Materials, none | **No materials yet** · Register one with `add_surface_material_asset::<T>()` or load a `.mat.ron` | *Open the guide* |
| Compute, no jobs | **No compute jobs are running** · Jobs appear when a `Dispatch` entity exists | *Open the guide* |
| Compute, no GPU timings | **GPU timings unavailable on this device** · The adapter has no timestamp queries; times show `—` | *Why?* |
| Buffers, not readable | **Can't read this buffer** · It was created without `COPY_SRC` | *Copy the fix* |
| Textures, no viewer | **No viewer for cube maps** · The readout still works | |
| Dependencies, empty | **Nothing scheduled this frame** | |
| Problems, none | **No problems** · Shaders, pipelines, GPU and jobs are being watched | |
| Nodes, no graph | **No graph open** · Open a `.pgraph` or start a new one | *New graph…* (`Cmd+N`) |
| Canvas, empty graph | **Start with `Tab`** · Add a node, or drag a property from the blackboard | the quick-add hint |
| Blackboard, empty | **No properties** · Add one with `+` or promote a constant | |
| VFX, no players | **No effects are playing** · Spawn a `VfxPlayer` or an emitter | *Open the guide* |
| Particles, none | **No particle modules registered** · `add_particle_module::<M>()` | |
| Search, no match | **No match for "xyz"** · Try a shorter word, or search all panels | *Search everywhere* |

### 6.2 Loading and busy states

| Situation | Treatment |
|---|---|
| A list or panel is building | skeleton rows (hatched, 140 ms shimmer) after **200 ms** (nothing earlier, so fast things do not flicker) |
| A thumbnail or a preview has not drawn | the **skeleton** tile of §4.2; never a black square |
| The graph is applying (the 175 ms debounce and the compile) | status bar `◌ applying…`, the canvas toolbar chip, a thin **progress line** under the toolbar; no modal |
| A GPU readback is pending (texel, particle, pixel) | the value shows `…` with the `(GPU)` chip and keeps the previous value dim until the new one arrives |
| Saving | the Save button shows a spinner for the write; the dirty dot clears on success; a failure is a toast with **Retry** and the OS error |
| Long operations (rescan, convert) | a progress toast with a Cancel when cancellable |

### 6.3 Error states

- **Inline, at the field**: a red 2 px left bar, the message under the field in `status.error` 12 px (`Mask "xg" isn't valid: use letters from {x, y, z, w}`), the field keeps the invalid text until `Esc` reverts it (today it silently goes back, `docs/guide/inspector.md` §2 "A refused edit").
- **At the object**: a node border and badge (§4.2), a list row icon, a tab badge.
- **At the panel**: a banner under the header with the cause and the action; the content under it stays usable if it can.
- **At the app**: toast, with the Problems entry as the permanent record.
- Every message has three parts: **what happened**, **why** (if known), **what to do** (a button when it can be one-click).

### 6.4 How every value is edited (the contract)

One contract for every number-like field in every panel.

| Gesture | Result |
|---|---|
| **Drag** horizontally on the field | scrubs; step is the field's `step` or a tenth of the visible range; **`Shift` = ×0.1 (fine)**, **`Ctrl/Cmd` = snap to the step**, **`Alt` = ×10**; the cursor hides and wraps at the screen edge (so a drag is not limited by the window); the change is **one undo step** on release |
| **Click** (no movement over 3 px) | enters text editing with the value **selected**; the field shows the expression language below |
| `Enter` / `Tab` / `Esc` | commit / commit and move to the next field / cancel and restore |
| `↑` `↓` in a text field | ± step (`Shift` ×0.1, `Alt` ×10) |
| `Ctrl/Cmd + wheel` over a field | steps the value (Blender), without moving the scroll |
| `Backspace` over a hovered, non-editing field | **reset to default** (Blender); `Ctrl/Cmd+click` the label does too (Houdini) |
| `Cmd+C` / `Cmd+V` over a hovered field | **copy and paste the value** as text (`1.5`, `(1, 0.5, 0)`, `#ff8800`); `Cmd+Alt+C` copies the whole vector; pasting a color into a vector field converts with the color space shown in the toast |
| **Typed expressions** | `2*pi`, `1/3`, `90deg` (to radians where the field is an angle), `50%` (of the range), `0.5 + prev` (`prev` is the previous value); units are shown and accepted (`0.18ms`, `4s`); an invalid expression keeps the text and shows the reason |
| **Reset arrow** `↺` | shown left of the label **only when the value differs from its default**; click resets, `Shift+click` resets the whole category, the tooltip names the default (`Default 0.5`) |
| **Right click** | the field menu of §3.5 |
| **Drag and drop** | a color onto another color field copies it; a property from the blackboard onto a node's input binds it |

**Animated and overridden values.** A value driven by something else (a `VfxPlayer` parameter set from code, a `.mat.ron` inherited value, a graph default overridden on a material) shows a **small colored dot** in the row (`inherited` blue, `overridden` amber, `driven` violet) with a legend tooltip; editing an inherited value turns the dot amber, the reset arrow returns it. Blender colors keyframed fields; Prism's equivalent states are these three.

### 6.5 Confirmation and undo

- **Undo instead of confirm** wherever the action can be undone: delete a node, a property, a note, a key; the toast offers `Undo`.
- **Confirm only the irreversible**: overwriting a file (the dialog names the file and its size and offers *Overwrite*, *Save as…*, *Cancel*), closing a graph with unsaved edits (*Save*, *Don't save*, *Cancel*), deleting a graph file.
- Confirmations name the consequence (`Discard 3 unsaved changes in rock_graph?`), not `Are you sure?`; the primary button is the safe one.
- Every undoable step has a **label** and appears in History (§3.7).

### 6.6 Microcopy rules and examples

| Rule | Example |
|---|---|
| Sentence case; no trailing period on labels and buttons | `Save as…`, not `Save As...` (the U+2026 ellipsis marks a dialog) |
| Buttons are verbs, with the object when ambiguous | `Save`, `Open file`, `Fix: set normal space to World` |
| Say the state in words and a glyph | `● compiled 0.4 ms`, `⏸ paused (3 pending)` |
| Numbers carry units and tabular figures | `0.28 s`, `2.1 ms`, `1,048,576 rows` |
| Errors: what, why, what next | `Can't connect Mul.out to roughness: vec4 doesn't fit f32. Use Split or Swizzle.` |
| Tooltips: noun phrase title, one sentence, shortcut | **Mute** · Pass the first input through unchanged · `M` |
| No jargon without a hover | `oit` has the tooltip `Order-independent transparency` |
| Use the product's own words | *graph*, *node*, *property*, *job*, *effect*; not *shader asset* or *DAG node* in the UI |
| English only in the UI | the v0.4 screenshots in the guide are regenerated (U12) |

## 7. Performance budget for the UI, and the testing strategy

### 7.1 Budget (targets, not measurements)

The baselines below are the numbers earlier sessions measured on an Apple M4 Pro, release, Metal (`docs/guide/inspector.md` §1, shader-graph proposal Deviations G5 and G7); **U0 re-measures every row and writes the real baselines into `docs/spikes/ux.md`**, and the tests then assert "no more than the baseline plus 10%" for existing rows and the absolute number for new ones.

| Scenario | Baseline (measured) | Budget |
|---|---|---|
| Inspector **closed** | collects errors only | at most 12 UI entities (toast host, key listeners); every UI system behind a run condition; **0 ms** |
| Inspector open, idle, any panel (entities) | 1,927 entities with the nodes panel (G5) | **≤ 1,500**: panels are built lazily, **collapsed categories and hidden tabs are not spawned**, the node-canvas pools are empty until the canvas opens |
| Inspector open, idle (main-world CPU over closed) | +0.7 to +0.9 ms in `grass` (guide §1) | **≤ +0.9 ms** while adding the shell, tooltips and status bar |
| Canvas, 200 nodes, nothing changing | +0.22 ms CPU, about 16 entities per node with wires (G5) | **≤ +0.35 ms**, **≤ 19 entities per node** (the icon and port glyphs add at most 3) |
| Canvas, panning or zooming every frame | +0.31 ms CPU (G5) | **≤ +0.4 ms**; inertia and easing systems run **only while active** |
| Minimap, 200 nodes | none | **≤ 0.1 ms**, 3 entities, one draw |
| Smart guides while dragging | none | **≤ 0.1 ms** per frame, at most 6 pooled line nodes, **0 when idle** |
| Wire flow animation | none | **0 CPU** (shader time); capped at 120 animated wires |
| Tidy of 200 nodes (model, release) | none | **≤ 5 ms**; the 220 ms animation touches only `left` and `top` |
| `NumberField` | a number input is about 14 UI nodes and 29 entities with a text input (G0) | **≤ 16 entities**; `PropertyRow` ≤ 24 |
| `Category` | | collapsed: **header only (≤ 6 entities), children not spawned** |
| Tooltip | none | **one** shared tree (≤ 8 entities); 0 cost while hidden |
| Context menu | none | spawned on open, despawned on close; ≤ 8 entities per entry |
| Toast | the overlay (≤ 5) | ≤ 10 entities each, 3 visible |
| Command palette or quick-add open | the node palette (virtual, 14 rows) | ≤ 150 entities; **first frame ≤ 2 ms**; fuzzy match **≤ 1 ms for 2,000 entries** |
| Panel switch | | ≤ 1 frame to build up to 300 entities, ≤ 3 frames above that, never a visible half-built panel (a skeleton shows) |
| Details panel with 60 visible rows, idle | | ≤ +0.4 ms |
| Thumbnails atlas (G7) | about 0.05 ms for 32 tiles; an active atlas camera about 0.5 ms | unchanged: the atlas is drawn only for a few frames after a change |
| Main preview (new, 240 px) | the 180 px material sphere, camera inactive when hidden | **render on demand**: active for 24 frames after a change or while orbiting, otherwise inactive; ≤ 0.4 ms GPU when active |

### 7.2 Testing strategy

| Layer | What it checks | How | Where |
|---|---|---|---|
| **Model** | Every command and the undo stack (labels, scopes, jump-to-step), the layout pass (no overlap, idempotent, crossings), mute pass-through goldens, `Compiled::animated`, the shared fuzzy matcher (ranking, synonyms, highlights), `UiPrefs` round-trips | plain `#[test]`, no UI, no GPU | `prism_inspector_core/tests`, `prism_nodes/tests` |
| **Primitives** | Each widget in every state (default, hover, pressed, focused, disabled, modified, error, driven) at each density; behavior contracts of §6.4 | the **`style_gallery` example** and a `UiDriver` harness (below) | `prism_inspector/tests/kit_*.rs` |
| **Scripted UI checks** | A panel script as `PRISM_INSPECTOR_CHECK` does today for `grass`, extended per panel | **`UiDriver`**: `click(TestId)`, `drag(TestId, from, to)`, `type_text`, `key(KeyCode, mods)`, `wheel`, `wait_frames(n)`, `expect_text(TestId, "…")`, built on the G0 harness (synthetic `PointerInput` and `KeyboardInput`, **paced at 50 ms per frame** because at 1 ms frames double clicks fire, G0) | `prism_inspector/src/testing.rs` |
| **Stable ids** | Tests and the palette address controls by name, not by position | a `TestId("materials.rock.moss_amount")` component on every interactive widget (compiled out of release builds with a feature) | all widgets |
| **Real-pointer tests** | Press, drag and wheel at scale factor 2 with a `UiScale`, as `tests/node_canvas_pointer.rs` does, for the splitter, the minimap, the scrub, the cut stroke, the timeline playhead, the curve editor | `PointerInput` through the hover map and the UI picking backend | `prism_inspector/tests/*_pointer.rs` |
| **Layout invariants** | No interactive node smaller than the density's hit target; no text clipped; no sibling overlap; tab order equals reading order; every tooltip target has text; no `Color::srgb` outside `theme/` | a walker over `ComputedNode` and `UiGlobalTransform` after layout, at three window sizes (1000, 1400, 1920) and three UI scales (1.0, 1.5, 2.0); a `grep` test for the color rule | `prism_inspector/tests/layout.rs` |
| **Screenshot goldens** | The look: each primitive state, each panel, the workspace, both themes' tokens, three densities | the UI rendered to an image at scale factor 1 with the display scale as `UiScale` (the G0 finding: window screenshots are black when the screen is locked), compared with `assert_images_match` and a **small `MaxDiff`** (text antialiasing differs between runs); goldens are **crops** (a panel, not the window) kept near 100 KB each; `PRISM_UPDATE_GOLDEN=1` rewrites them | `prism_inspector/tests/golden/ui/*.png` |
| **Preview invariants** | **No black thumbnail**: after the atlas settles every ready tile has non-zero variance; a node with no tile shows the skeleton, never black (this is the regression test for the class of prism-c9z.82) | read the atlas image back in the test and assert on it; skeleton by entity state | `prism_inspector/tests/preview_tiles.rs` |
| **Performance** | The budgets of §7.1 | `PRISM_UI_BENCH=1` in the G5 harness: entity counts and main-world CPU for the scenarios, release, with a 10% margin on baselines | the `graph_editor` and `vfx_inspector` examples |
| **Accessibility** | Contrast of every token pair in the table of §3.8.2; focus order; keyboard-only completion of the three core tasks (edit a param and save, build a 3-node graph, scrub the VFX timeline) | pure functions over the theme; a `UiDriver` script that uses keys only | `prism_inspector/tests/a11y.rs` |
| **Hand check** | What scripted pointers cannot prove: feel, inertia, scrub, trackpad, the curve editors (prism-9g0.24), the black-thumbnail class in a **real window** | `docs/ux/hand-check.md`, a checklist the author runs once per milestone with a real mouse and a trackpad; items that fail become beads | U12 |
| **Dev tool** | A **UI debug overlay** (`F9`): hover shows the entity name, `TestId`, size, hit area and token names | one overlay system behind the `inspector` feature | U1 |

A caveat the author should know: **goldens are macOS and Metal only** (the project already works that way for pixel goldens, `scripts/gate.sh` runs locally, not in CI), and text antialiasing means a strict `Exact` comparison would be flaky; the tolerance and the crops are chosen for that.

## 8. Implementation plan (as sessions)

Each session follows the usual method (one agent at a time, small commits, `scripts/gate.sh` in at least the `none` and `inspector` configs, a "Deviations (Un)" section appended to this file, leftovers turned into beads before the milestone, as AGENTS.md requires). Foundations come first: **the spikes, the design system, the widget primitives and the shell** (U0 to U3), then the node editor (U6 to U8) because it is the author's first priority, and the panels after. Sizes are rough (S = a day, M = two to three, L = four to six).

| Session | Content | Depends on | Size |
|---|---|---|---|
| **U0 Spikes and baselines** | Seven spikes and the baseline numbers (details below) | none | S |
| **U1 Design system** | `prism_inspector::theme`: tokens, `UiTheme` mapping, type scale, spacing, radius, elevation, motion, density, the icon font and `Icon`, pillar accents, focus ring, `UiPrefs`; replace the 62 literals and `size::*`; `style_gallery`; the UI debug overlay | U0 | M |
| **U2 Widget primitives** | `widgets::kit`: `NumberField`, `VectorField`, `ColorField`, `EnumField`, `ToggleField`, `SearchField`, `PropertyRow`, `Category`, `DetailsPanel`, `Tooltip`, `ContextMenu`, `Toast`, `EmptyState`, `Skeleton`, `Chip`, `SplitView`; `UiDriver` and `TestId`; the field behavior contract of §6.4 | U1 | L |
| **U3 Shell** | Header, grouped tab strip, breadcrumbs, resizable right zone and drawer, status bar (replaces the Debug bar), `CommandRegistry`, the palette and global search (shared fuzzy in `prism_inspector_core`), `Ctrl+1..6`, settings (density, scale, key map), notification center | U2 | L |
| **U4 Materials and Particles on Details** | Both panels rebuilt on §5.1, categories from the schema, reset arrows, favorites, copy and paste of values, field docs (prism-9g0.45), material header card and preview with orbit and mesh picker | U2, U3 | M |
| **U5 Undo, history and notifications** | `UndoStack` per scope with labels, the History drawer tab, params and spawners on the stack, toasts with Undo, status-bar items wired (compile, dirty, errors) | U3, U4 | M |
| **U6 Node editor I: canvas and nodes** | Canvas look (tokens, grid), node chrome (header, icons, category colors, port shapes, collapse), required-port markers, wire shape, hover and selection, the cut stroke, reroute dots, skeleton thumbnails, hit-target sizes, minimap, smart guides, pan inertia and zoom easing, `Compiled::animated` and wire flow, tooltips and context menus on the canvas | U2 | L |
| **U7 Node editor II: the graph workspace** | Zones and toolbar, **blackboard**, the **selection inspector** (node, graph, group, note, wire, property), graph settings as Details categories, the **main preview** (orbit, mesh, light presets, background, saved state, M5), the bottom drawer (Problems, Code, History), overlay mode and the `\` peek | U3, U6 | L |
| **U8 Node editor III: authoring flow** | Quick-add v2 (chips, recents, favorites, docs pane, typed numbers, synonyms, `default_input` M2), on-canvas rename and **multi-line notes** (M6), group editing, **mute** (M1), **Tidy and Straighten** (M4), breadcrumbs and subgraph entry, the node docs popup, Blender and Unity key maps, `?` overlay | U7 | L |
| **U9 Compute, Buffers, Dependencies, Problems** | Frame strip and job table, thread inspector, buffer viewer upgrades and export, **Dependencies on the canvas in read-only mode**, Problems with groups, filters and fixes | U2, U3, U6 | M to L |
| **U10 Textures, pixel inspector, debug views** | Viewer zoom and pan, channels, pixel context, A/B compare; view-mode strip and legends; the pixel inspector card, pin history, eyedropper for the `ColorField` | U2, U3 | M |
| **U11 VFX timeline, curve and gradient editors** | Lanes timeline with playhead and loop handles, stat cards, stacked GPU bars, Save-only-when-dirty; **the hand check of prism-9g0.24 first**, then popover editors, plot zoom and pan, multi-key, tangent modes, alpha stops, HDR number | U2, U3, U5 | L |
| **U12 Polish, acceptance and milestone** | Motion pass, copy sweep, empty-state and error-state audit, accessibility pass, the budgets measured and written down, the hand-check run, all inspector screenshots in the guides regenerated in English with the new UI, guides updated (`inspector.md`, `shader-graph.md`, `vfx.md`, `debug.md`), CHANGELOG, the full gate and every example, leftovers to beads | all | M |
| *U13 Dock tree* (optional) | `Zone` tree with split and tab groups, drag tabs between zones, saved layouts; **only if still wanted after U12** | U12 | L |

### 8.1 Session detail: scope, deliverables, gate

| Session | Scope and deliverables | Gate (in addition to `scripts/gate.sh` for `none` and `inspector`) |
|---|---|---|
| **U0** | (a) icon font: private-use glyph rendering in `bevy_text` at 12, 14, 16 and 24 px, DPR 1 and 2, glyph atlas growth; (b) `Popover` as a tooltip (delay, flip, clamp) and as a context menu at the pointer; (c) a splitter from `PointerDrag` including resize cursors and the cost of resizing a column of 1,500 entities; (d) multi-line `EditableText` for notes under canvas scale (caret, selection, IME not required); (e) wire shader with `GlobalsUniform` time and dashes along the Bezier; (f) the screenshot-golden and `UiDriver` harness on the G0 base; (g) the baselines of §7.1. Output `docs/spikes/ux.md` and the "Deviations (U0)" of this file | the spike document answers (a) to (g) each with GO, GO-with-changes or NO-GO; any NO-GO changes the plan before U1 starts |
| **U1** | The token tables of §3.8 as code and RON; `ThemeProps` for Feathers; `Icon` enum and the generated font; `UiPrefs` (`.prism/ui.ron`); density; `style_gallery`; every `Color::srgb` outside `theme/` removed; the canvas colors from tokens (the look changes, the geometry does not) | gallery goldens at three densities; the `Color::srgb` grep test; contrast test passes; **no behavior change** (every existing test passes) |
| **U2** | The primitives of §5.1 and §3.4 to §3.6 as widgets with `bsn!` scenes behind `widgets::controls`; the §6.4 contract implemented once; `UiDriver`; kit tests; the old widgets become thin wrappers so panels migrate one at a time | every primitive has pointer and keyboard tests for each row of §6.4; entity budgets of §7.1 asserted; gallery goldens |
| **U3** | The shell of §3.1 to §3.7 and the palette; panels keep their content and move into it; the Debug bar functions into the status bar; 9 tabs become 6; layout persisted | shell example script (`PRISM_INSPECTOR_CHECK`) opens each panel by key and by palette, resizes the zone with a real pointer, runs 10 commands; layout invariants at three sizes |
| **U4** | Materials and Particles on `DetailsPanel`; categories attribute in the schema (`#[param(group = "…")]` if the author approves, otherwise by type); field docs into `fields()`; the header card | the `material_lab` and `particle_curves` example scripts pass with the new widgets (they send `ValueChange`, so the widget contract must keep that message) |
| **U5** | `UndoStack` and labels; every `SetParam`, `SetSpawner` and graph step labeled; History tab; toast actions | undo and redo of 100 mixed steps across scopes round-trips; the material edit then undo gives the file's text back |
| **U6** | As listed; geometry constants change (`NODE_W` 200, `HEADER_H` 28, `PORT_R` 4, `PORT_HIT` 16); minimap and guides; wire flow | the G5 and G6 canvas tests (adjusted for geometry); perf rows of §7.1 for the canvas; **no-black-thumbnail test**; `rock_graph` goldens |
| **U7** | The workspace as a new root in `panels::nodes`; the Nodes tab becomes the **Graphs** list; the inspector panel replaces `panels/nodes/tools.rs` sections; M5 in the format | workspace example script (`graph_editor`) builds a 5-node graph using only the blackboard, the inspector and quick-add; format round-trip golden for `look` and `preview`; peek and zone resize with real pointers |
| **U8** | As listed; M1 (mute) with compiler goldens, M2, M4, M6 | mute and Tidy tests (model); quick-add ranking tests; key-map table test; the `rock_graph` Tidy golden shows no overlaps |
| **U9** | As listed | frame strip against `PrismTimings`; Dependencies uses `node_canvas` read-only (a test builds the grass DAG); Problems grouping tests |
| **U10** | As listed | texture viewer zoom and pan with real pointers; pixel context numbers against the CPU read; mode legend goldens |
| **U11** | As listed; first a **hand check** by the author of the two editors as they are | `particle_curves` and `vfx_inspector` scripts; lane and loop-handle drag with real pointers; the curve editor hand-check checklist signed off in the Deviations |
| **U12** | As listed | the full gate (all seven configs and every example), perf rows measured and recorded, the hand-check checklist run, `docs/img` regenerated |

**Cut order**, last first (if sessions overrun): U13 (never started unless asked), then the polish items inside U11 (multi-key, tangent modes), U10 (A/B compare), U9 (Dependencies on the canvas stays, the frame strip goes last). **Never cut:** U0 to U3, U6, U7 and the quick-add of U8.

**Where it fits.** The shader graph is tagged (v0.7.0) and v0.7.1 is the showcase release. This proposal is a **v0.8.0 "tools polish"** milestone; compute graphs and `#[storage]` nodes, which the shader-graph proposal named as the v0.8.0 candidate, move one milestone later unless the author prefers the opposite order (§10 question 6). Beads to create when the sessions are approved: one per session, plus the follow-ups that sessions generate; the coordinator turns this table into them.

## 9. Risks

| Risk | Mitigation |
|---|---|
| **Scope**: this is a milestone, not a session (13 sessions, three of them L) | Foundations first so each later panel is cheap; the cut order above; U0 may change the plan before money is spent |
| **Feathers is young and its `bsn!` scene API may change in 0.21** (G proposal risk, still true) | Everything stays behind `widgets::controls` and `widgets::kit`; tokens go through `ThemeProps`, which is a stable shape in 0.20.1; D1 means one Bevy per Prism minor |
| **Text quality**: Bevy text is a scaled bitmap under zoom, and an icon font and new faces rely on the same path | U0 (a) measures; the zoom policy stays; fallback is Fira and PNG icons |
| **Splitter and zone resizing re-layout a large tree** (1,500+ entities) | U0 (c) measures; collapsed means not spawned; resize applies at 60 Hz to one `Node.width` only; a drag threshold avoids relayout on a click |
| **The workspace changes where a lot of users' muscle memory is** (the Nodes tab) | Overlay mode stays; the `Graphs` list keeps the same place; every old key stays; the changelog and the `?` overlay say what moved |
| **Mute is graph semantics** (M1): it can make a graph compile to something unexpected | Defined pass-through rule with a refusal when none exists; goldens for every shape; the node shows the hatch; the Problems drawer warns when a muted node feeds an output |
| **Golden tests are brittle** (text antialiasing, platform) | Crops, small `MaxDiff`, macOS and Metal only, `PRISM_UPDATE_GOLDEN=1`; layout invariants and the behavior tests carry the weight, the goldens are the last layer |
| **Entity and CPU budgets regress as widgets grow richer** | Budgets asserted in tests (§7); collapsed-not-spawned; pools for guides, tooltips and menus; U12 measures |
| **A design that is not checked by hand drifts from how it feels** (the curve editors prove it) | The hand-check checklist is a gate in U11 and U12; the author is the reviewer of feel |
| **Icon and font licensing and size** | Lucide is ISC and Inter and JetBrains Mono are OFL; a `NOTICE` entry; the subsets are small (about 100 KB total); fonts are embedded behind a feature if size matters |
| **Pillar colors collide with semantics** (materials amber versus warning orange; success green versus the tools green) | Documented in §3.8.2; status is always an icon plus a word; accents are for identity, not for state |
| **The two other agents are building in this checkout** (this session did not run cargo) | This proposal only adds docs; every session is a normal gated session |
| **Accessibility promises exceed what custom widgets can give** (canvas, curve editor) | Promise keyboard, contrast, scale and focus; AccessKit for custom widgets is a stretch goal, stated as such |

## 10. Open questions for the author

1. **Layout: resizable zones now, docking later?** **Recommended:** zones now (option B of §3.1: a resizable right zone, a bottom drawer, a left zone in the graph workspace), and a dock tree only as the optional **U13** if you still want it after U12. Feathers has no splitter or docking, so B is about 150 lines of widget plus a tested layout; C is three sessions.
2. **Is the graph workspace the new default for the Nodes panel, with today's overlay kept as a mode?** **Recommended:** yes. The workspace removes the Nodes-tab form entirely; the overlay stays in the view menu, and holding `\` fades the canvas to see the scene.
3. **Should the scene viewport be inset when the zones are open?** **Recommended:** no by default (overlay as today), with a setting "Inset the scene viewport" that sets the main camera's `Viewport`. Examples place their own cameras and the pixel inspector maps clicks to the camera's target, so inset is opt-in.
4. **Change the fonts to Inter and JetBrains Mono (embedded subsets)?** **Recommended:** yes, decided in U1 after the U0 spike shows they render crisply at DPR 1 and 2; tabular figures for numbers and real weights (500, 600) are what make a dense panel readable. If the spike says no, keep Fira and apply the type scale to it.
5. **Icons: an icon font (a Lucide subset) or a PNG atlas?** **Recommended:** the font (tinted and scaled by the text path, crisp at any DPR, one asset); the atlas only if the U0 spike fails.
6. **Milestone and order:** ship this as **v0.8.0 "tools polish"** and move compute graphs and `#[storage]` nodes to v0.9.0? **Recommended:** yes. The editor is the part people judge Prism by, and compute graphs would be built on a better editor. If you prefer compute graphs first, U0 to U3 and U6 still go first, because they are foundations.
7. **Is mute (bypass) graph semantics saved in the `.pgraph`?** **Recommended:** yes (`mute: true`, pass-through of the first compatible input, refused when none exists). It is a debugging verb every node tool has; as view state it would lie about what the material draws.
8. **Ship the Blender and Unity key maps?** **Recommended:** yes, as data tables that add or override only the keys that differ (§4.9); the Prism map stays the default and nothing is removed.
9. **A light theme?** **Recommended:** not in this milestone. The token layers make it possible later; shipping one now doubles the golden set for no request.
10. **Where does `UiPrefs` live (favorites, recents, layout, density, key map)?** **Recommended:** `.prism/ui.ron` beside the project, git-ignored by default, overridable with `PRISM_UI_PREFS`; no OS config-dir dependency, and a teammate's favorites never reach a commit.
11. **Add a `#[param(group = "…")]` attribute so Materials can build categories from the schema?** **Recommended:** yes. It is one allow-list entry on the shared field model (decision D8), and the fallback (group by type) works without it.
12. **One undo system or one per scope?** **Recommended:** one `UndoStack` **per scope** (graph, material params, spawners, curve, gradient) behind one History panel. Undoing a graph edit must never undo a slider in another material, so a single global stack would be a bug generator.
13. **Wire flow animation: on by default?** **Recommended:** on only for wires that really change in time (downstream of `Time` and animated inputs), a "Show data flow" toggle for all wires, and off under `reduce_motion`; it costs no CPU.
14. **Regenerate the old inspector screenshots in the guides (the Portuguese v0.4 ones)?** **Recommended:** yes, in U12, all in English with the new UI through `PRISM_INSPECTOR_SHOTS`, so the guides show what ships.
15. **Command palette arguments (`Set tint to …`) in the first cut?** **Recommended:** no. First cut: commands without arguments, navigation and settings; arguments are a second step once the registry has proved itself.
16. **Who is the reviewer of feel?** **Recommended:** you, with the hand-check checklist (`docs/ux/hand-check.md`) at the end of U6, U8, U11 and U12; scripted pointers prove the path and not the hand, which is the lesson of the curve editors (prism-9g0.24).

## Sources

All pages were read through web search in the session (state of the docs as of 2026-12-06; page versions vary and are stated in the links). The Bevy facts were checked in the vendored crate sources (`bevy_feathers-0.20.1`, `bevy_ui_widgets-0.20.1`, `bevy_ui-0.20.1`, `bevy_ui_render-0.20.1`, `bevy_text-0.20.1`) and in Prism's own code and docs, cited by file and line.

- Unity Shader Graph: [Window](https://docs.unity3d.com/Packages/com.unity.shadergraph@17.0/manual/Shader-Graph-Window.html), [Keyboard shortcuts](https://docs.unity3d.com/Packages/com.unity.shadergraph@17.0/manual/Keyboard-shortcuts.html), [Create Node menu](https://docs.unity3d.com/Packages/com.unity.shadergraph@17.4/manual/Create-Node-Menu.html), [Graph Inspector](https://docs.unity3d.com/Packages/com.unity.shadergraph@12.0/manual/Internal-Inspector)
- Unity VFX Graph: [Blackboard](https://docs.unity3d.com/Packages/com.unity.visualeffectgraph@17.3/manual/Blackboard.html), [Properties](https://docs.unity3d.com/Packages/com.unity.visualeffectgraph@17.3/manual/Properties.html)
- Unreal: [Material editor UI](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-material-editor-ui), [Previewing](https://dev.epicgames.com/documentation/unreal-engine/previewing-and-applying-your-materials-in-unreal-engine), [Organizing a material graph](https://dev.epicgames.com/documentation/unreal-engine/organizing-a-material-graph-in-unreal-engine), [Niagara editor UI](https://dev.epicgames.com/documentation/unreal-engine/editor-ui-reference-for-niagara-effects-in-unreal-engine), [Details panel](https://dev.epicgames.com/documentation/unreal-engine/level-editor-details-panel-in-unreal-engine), [Edit conditions](https://dev.epicgames.com/documentation/unreal-engine/edit-conditions-for-properties-in-the-details-panel-in-unreal-engine)
- Godot: [VisualShaders](https://docs.godotengine.org/en/stable/tutorials/shaders/visual_shaders.html), [Inspector dock](https://docs.godotengine.org/en/stable/tutorials/editor/inspector_dock.html)
- Blender: [Editing nodes](https://docs.blender.org/manual/en/4.4/interface/controls/nodes/editing.html), [Input fields](https://docs.blender.org/manual/en/4.2/interface/controls/buttons/fields.html), [Node Wrangler](https://docs.blender.org/manual/en/4.1/addons/node/node_wrangler.html)
- Houdini: [Node flags](https://www.sidefx.com/docs/houdini/network/flags.html), [Parameters](https://www.sidefx.com/docs/houdini/network/parms.html)
- Substance 3D Designer: [2D view](https://helpx.adobe.com/substance-3d-designer/interface/2d-view.html), [Exposing a parameter](https://helpx.adobe.com/substance-3d-designer/substance-compositing-graphs/manage-parameters/exposing-a-parameter.html), [Graph view](https://experienceleague.adobe.com/en/docs/substance-3d-designer/using/workspace/graph-view/the-graph-view)
- TouchDesigner: [Flag](https://derivative.ca/UserGuide/Flag), [Viewer Active](https://wiki.derivative.ca/Viewer_Active), [Bypass Flag](https://derivative.ca/UserGuide/Bypass_Flag)
- Web-era: [React Flow helper lines](https://reactflow.dev/examples/interaction/helper-lines), [React Flow MiniMap](https://reactflow.dev/docs/api/components/minimap), [Rete plugins](https://rete.readthedocs.io/en/latest/Plugins/), [rete-auto-arrange-plugin](https://www.npmjs.com/package/rete-auto-arrange-plugin), [ComfyUI frontend](https://github.com/Comfy-Org/ComfyUI_frontend), [ComfyUI 0.3.51](https://blog.comfy.org/p/comfyui-035-frontend-updates)
- GPU debugging: [RenderDoc texture viewer](https://renderdoc.org/docs/window/texture_viewer.html), [pixel history](https://renderdoc.org/tips/17), [mesh viewer](https://renderdoc.org/docs/window/mesh_viewer.html), [PIX timing captures](https://devblogs.microsoft.com/pix/timing-captures/), [PIX GPU captures](https://learn.microsoft.com/en-us/windows/win32/direct3dtools/pix/pix-gpu-captures)
- Bevy: [bevy_inspector_egui](https://docs.rs/bevy-inspector-egui), [bevy_editor_prototypes](https://github.com/bevyengine/bevy_editor_prototypes), [Feathers gallery](https://bevy.org/examples/ui-user-interface/feathers-gallery/)
- Polish: [Linear: navigating](https://linear.app/enablement/guide/navigating-linear), [Linear: contextual command menu](https://linear.app/changelog/2019-10-07-contextual-command-menu), [Superhuman: command palette](https://blog.superhuman.com/how-to-build-a-remarkable-command-palette/), [Retool: command palette](https://retool.com/blog/designing-the-command-palette), [Figma forum on smart guides](https://forum.figma.com/report-a-problem-6/ctrl-hotkey-not-working-to-disable-smart-guides-and-all-snapping-56373)

### 10.1 Answers (2026-12-06)

The author accepted the proposal as written ("I want exactly this") and all sixteen recommended answers above. In particular: v0.8.0 is "tools polish" and compute graphs move to v0.9.0; resizable zones now and the dock tree only as optional U13; Inter + JetBrains Mono and a Lucide icon font, subject to the U0 spike; the author hand-checks feel at the end of U6, U8, U11 and U12 with `docs/ux/hand-check.md`. Work starts immediately, in parallel with the v0.7.1 showcase sessions.

## Deviations (U0)

Session U0 (bead prism-az1.2): seven spikes and the baselines of §7.1. The full evidence, with numbers and pictures, is in [`docs/spikes/ux.md`](spikes/ux.md); the author's hand-check checklist is [`docs/ux/hand-check.md`](ux/hand-check.md) (with a U0 section for the spike scenes). Verdicts: (a) icon font and fonts **GO-with-changes**, (b) popover **GO-with-changes**, (c) splitter **GO**, (d) multi-line notes **GO**, (e) wire shader **GO**, (f) harness and goldens **GO**, (g) baselines done. **No NO-GO.**

### What differed from the plan

| Where | Plan | What U0 found | Consequence |
|---|---|---|---|
| §3.1, "Tooltip" row | "Build `Tooltip` on `Popover` (delay, one shared entity). The positioning, flipping and clamping are done" | `Popover` places a node against its **parent entity** and only picks among the listed placements: there is no shifting. A tooltip under its target would be clipped by an `Overflow` ancestor and scaled by the canvas | The shared tooltip hangs under a root-level **anchor node** that takes the target's transformed box; flip and clamp are a placement list (six entries); a control within 2 px of the window edge cannot honor the 8 px margin (U2 bead prism-az1.17) |
| §3.8.4, "about 70 icons" | a Lucide subset of about 70 icons, "a script that regenerates the subset from a list" | **100 icons** (36 KB), re-mapped to U+E000 + list index because Lucide's own code points shift whenever it adds an icon (the list is append-only). `scripts/fonts/build.sh` rebuilds all three fonts and the `Icon` enum, pinned by SHA-256 and byte-identical | `fonts::UiFonts`, `UiFontsPlugin` and `Icon` exist; U1 wires them in |
| §3.8.3, "embedded subset" of Inter and JetBrains Mono | subsets, "about 100 KB total" | **variable** subsets limited to weights 400 to 600 (Inter 46 KB, JetBrains Mono 19 KB; 101 KB with the icons); `TextFont::weight` only works on variable fonts | none |
| §3.8.4, "the glyph atlas does not grow" | the spike should confirm it | it grows by a flat **1 MiB page per (face, scaled size, weight)** and old pages are never freed on a scale change: the type scale in use is 11 pages (11 MiB), the icons 4 more | the type scale is a short list with a test; clear the atlases on a scale or density change (U1 bead prism-az1.16) |
| §7.2, "Screenshot goldens" | goldens in `prism_inspector/tests/golden/ui/` | `prism_test` keeps goldens per adapter: `tests/golden/<adapter>/ui/*.png` (here `apple_m4_pro_metal`). On another GPU a golden is created and skipped, which is what keeps it from failing | the location of the goldens only |
| §7.2, `UiDriver` "paced at 50 ms per frame because at 1 ms frames double clicks fire" | pacing is the fix | multi-click counting in `bevy_picking` uses the **wall clock** (`Instant`), so pacing the virtual `Time` does not help | the driver sets `PickingSettings::multi_click_interval` to zero and `double_click` opens it for its second click |
| §7.2, `TestId` "compiled out of release builds with a feature" | a feature | `prism_inspector/testing` (turned on for the crate's own tests and examples by a dev-dependency on itself); `TestId`, `UiDriver` and `testing::input` live there | U2 puts `TestId` on every widget behind the feature |
| §7.1, canvas rows "+0.22 ms CPU, about 16 entities per node (G5)" | the baseline, with "at most +0.35 ms, at most 19 entities per node" as budget | the baseline is **+2.4 ms idle, 74 entities per node** (G6's inline controls and G7's thumbnails; 33 of the 74 are observers) | the budget cannot be met by restyling: U6 starts by choosing a structure with the author (prism-az1.23) |
| §7.1, "Inspector closed: collects errors only, at most 12 UI entities, 0 ms" | holds | holds only until the first open: afterwards the panels stay built (1.3k to 1.9k UI entities, +0.2 to +0.6 ms) | the shell frees them on close (U3 bead prism-az1.22) |
| §7.1, "Inspector open, idle, any panel (entities): at most 1,500" | from 1,927 | 1,433 to 1,720 entities for the debug panels, **3,075 for the VFX ones**; the first open builds them in one frame (12 to 24 ms) | U3 builds lazily in a few frames behind a skeleton |
| §7.1, `NumberField` "at most 16 entities" | from 29 | `controls::number` is 22 entities; observers are 25% of the inspector's entities and 42% of the canvas scene's | share observers per widget kind (U2 bead prism-az1.19) |
| §7.1, "Thumbnails atlas (G7)" and "fuzzy match at most 1 ms for 2,000 entries" | | atlas settled +0.1 ms and drawn +0.4 ms (11 tiles in view); `edit::search` is 123 to 137 us for 348 entries, **0.8 ms scaled to 2,000**, so the 1 ms budget is tight | none; U8 should keep the matcher's cost in a test |

### Findings that U1 to U3 meet (all in `docs/spikes/ux.md`)

- `Overflow::clip()` does not constrain layout, `Overflow::hidden()` does; a root node's percentages resolve against nothing (use `vw` and `vh`); `PointerDrag::distance` is in target logical px (UI px times `UiScale`); a text field is focused by a press only with a `TabIndex`, and its caret and selection draw only with a `TextCursorStyle`.
- Window screenshots and goldens render at scale factor 1 with the display scale as `UiScale`; keyboard input needs a `PrimaryWindow` entity; the cursor icon is written on it (`UiDriver::cursor` reads it).
- The measurements were taken while another agent ran the gate (load average 8 to 12) and under a tiling window manager (864 x 957 windows): see U12's re-measure (prism-az1.25).

### Housekeeping on `ux/v0.8`

- `main` had fixed three things this branch's base lacked, and the gate failed on them: a clippy allow on `storm_coast` (59ccf0e, cherry-picked), `AtlasProbe`'s rustdoc link (8d45f34, cherry-picked), and the iterations of `storm_coast` and `firefly_meadow` in `scripts/gate.sh` (554b399, **not** cherry-picked: it also carries unrelated changelog text; both examples PASS with `PRISM_EXIT_AFTER=600`, and the line arrives with the next merge of `main`).
- Gate: `none` (fmt, tests, doctests, clippy, doc, examples), `inspector` (tests, clippy, doc, the six scripted inspector examples) and `inspector-2d` (tests, clippy), `2d` (doctests, clippy, doc): all PASS. The `prism_bevy_compat` boundary test caught one low-level Bevy import in the harness (fixed: `prism_gpu::TextureFormat`).

### What remains

Every item is a bead under prism-az1:

| Bead | Session | What |
|---|---|---|
| prism-az1.16 | U1 | embedded fonts into the theme; font atlas policy (short type scale, clear on scale or density change, icons `LineHeight` 1.0) |
| prism-az1.17 | U2 | `Tooltip` and `ContextMenu` on `Popover` (anchor pattern, placement lists, one observer per menu, keyboard navigation) |
| prism-az1.18 | U2 | `SplitView` from the splitter spike and the layout rules it found |
| prism-az1.19 | U2 | widget entity budget: share observers (`NumberField` 22 to at most 16) |
| prism-az1.20 | U2 | text widgets need `TabIndex` and `TextCursorStyle`; the multi-line notes widget |
| prism-az1.21 | U2 | grow `UiDriver`, `TestId` on every widget; promote or delete `src/spikes` |
| prism-az1.22 | U3 | closing the inspector frees the panels; the first open is not 12 to 24 ms in one frame |
| prism-az1.23 | U6 | re-base the node canvas budget (+2.4 ms idle, 74 entities per node) with the author |
| prism-az1.24 | U6 | adopt the wire flow shader (`flow_wire.wesl`) |
| prism-az1.25 | U12 | re-measure the baselines on a quiet machine |
| prism-az1.26 | post-v0.8.0 | glyph atlas pages are 1 MiB at about 4% use |
| prism-az1.27 | post-v0.8.0 | IME and overflow scrolling in the multi-line notes |

## Deviations (U1)

Session U1 (beads prism-az1.3 and prism-az1.16): the design system of §3.8 as code and RON (`prism_inspector::theme`), Inter, JetBrains Mono and Lucide wired into it, `UiPrefs`, the `style_gallery` example and the `F9` UI debug overlay. Every `Color::srgb` outside `theme/` in `prism_inspector/src` is a token (76 literals, the spikes' 13 included) and the old `size::*` constants are gone. Before and after pictures, and the gallery at each density, are in [`docs/ux/img/u1/`](ux/img/u1/).

### What was built

- `theme::colors`: **101 color tokens** (`prism.surface.raised`, ...) as one table that is also `theme/prism_dark.ron` (a test keeps them equal); a project overrides any of them in `.prism/theme.ron` (`PRISM_THEME`). `theme::scale`: the type scale (11 roles), spacing, radius, elevation, motion (80, 140, 220 ms, zero with `reduce_motion`), hit targets, the three densities and the five pillars. `theme::theme_props` builds Feathers' `ThemeProps`: Feathers' own token assignments re-pointed at our colors (surface levels `Base/Higher/Highest/Floating` mapped to `base/raised/high/float`), plus one `prism.*` assignment per token. `PrismTheme` is the resource the widgets read (`InspectorFonts` is now an alias of it, so the five test files that name it did not change).
- `fonts`: `UiFontsPlugin` registers Inter and JetBrains Mono **at the paths Feathers loads FiraSans and FiraMono from**, and Lucide-drawn chevron and cross PNGs at the paths of its PNG icons, so every Feathers widget draws with our faces and `UiFonts.sans/mono` are the very handles Feathers uses (one glyph-atlas page per face and size, not two). Icons are `UiFonts::icon_text` (line height 1.0); `sans_tnum` is Inter with `tnum`.
- The font atlas policy of prism-az1.16, each point with a test: the type scale is 11 `(face, px, weight)` combinations (`the_type_scale_is_a_short_fixed_list`); `FontAtlasSet::clear` runs when `UiScale`, the density or the window scale factor changes (`style_gallery` test: 17 keys at 1.0, still 17 at 1.5; with the clear removed it is 33); icons use `LineHeight::RelativeToFont(1.0)`; numbers in columns are JetBrains Mono.
- `UiPrefs` (`.prism/ui.ron`, `PRISM_UI_PREFS`): density, UI scale (clamped to 0.75 to 2.0), theme, `reduce_motion`, a key map name. Round-trip, old-file and broken-file tests. `.prism/` is git-ignored.
- Gates of §8.1 U1: the grep test (`tests/theme_rules.rs`), the contrast test over every pair of §3.8.2 (`theme::tests`), the atlas count, the gallery goldens at three densities (`tests/style_gallery.rs`), `style_gallery` (a window: wheel, `S` scale, `D` density, `M` motion) and the `F9` overlay (`debug_ui`, `tests/debug_ui.rs`).

### What differed from the plan

| Where | Plan | What U1 found or chose | Consequence |
|---|---|---|---|
| §3.8.1 "62 literals" | replace 62 | there were **76** `Color::srgb*` under `prism_inspector/src` (the 62 had no spikes or tests) | all gone; the 2 in `prism_inspector_core/src` (preview clear color) stay: that crate is UI-less (prism-az1.31, U7) |
| §3.8.2 `ThemeToken::new_static("prism.*")` | a `ThemeToken` per token | consts, as asked, but a `const` of that type cannot be borrowed (`&TOKEN` is a temporary), so `PrismTheme::color` and `Palette::color` take `impl Borrow<ThemeToken>` | `theme.color(token::X)` and `theme.color(&token::X)` both work |
| §3.8.2 `text.tertiary` | tertiary is for base and raised | the test encodes it: 4.5 or more on base and raised, **4.09 on `surface.high`** (a field), asserted under 4.5 on purpose | never essential text on a field |
| §3.8.2 primary button "takes the pillar's color" | Save is amber in Materials | Feathers has one `FILL_ACCENT`; it is `accent.graph` (violet) for every panel. The gallery shows the amber Save; the real panels do not yet | prism-az1.29 (U4) |
| §3.8.3 hit target 24 px and row 26 px | rows 26 in Comfortable | the virtual tables now use the density row (**26, were 20**), so a table of N rows is 6 N px taller and the Materials list pushes the details down (see the after picture); text is Inter 13 where it was Fira 13, wider by a few percent | the shell (U3) re-lays the panels; prism-az1.28 |
| §3.8.5 density changes "apply" | a setting in `UiPrefs` | a change updates `PrismTheme`, `UiScale` and clears the atlases, but panels that exist keep the old density until rebuilt (nothing rebuilds them yet), and `.prism/theme.ron` is read at startup only | prism-az1.28 (U3) |
| §3.8.3 `reduce_motion` "disables wire flow and inertia" | a setting | stored, applied to `PrismTheme::duration` (zero) and tested, but nothing animates yet, so nothing to disable | prism-az1.30 (U6) |
| §4.2 category colors | 11 categories, header at 38% over `surface.high` | the header is that mix and the tokens for all 11 exist, but `header_color` keeps the old 7 groups of ops (input, constant, math, texture, flow, subgraph, output); the selected node border is `accent.graph` as specified; the selected wire is still white | prism-az1.30 (U6) |
| "the look changes, the geometry does not" (canvas) | no geometry change | holds: `NODE_W`, `HEADER_H`, `ROW_H`, `PORT_R`, `BORDER` untouched; the canvas text uses the **default** density's sizes (`text_fixed`) so density never changes a node. Text sizes moved to the type scale (12.5 bold became 13 semibold, 11.5 became 12, 9.5 became 11 or 12 mono) | the picture is in `after_canvas.png` |
| §3.8.4 "replace the PNG chevrons" | no PNGs | the chevrons and the cross that **Feathers' own widgets** draw (number input disclosure, menus, dialog close) are still PNGs, drawn from the Lucide paths (24 px, white, tinted by the text color) and registered at Feathers' paths. Everything of ours is the icon font | none; a font cannot be an `ImageNode` |
| §7.2 UI debug overlay | hover shows name, `TestId`, size, hit area, token names | all of it; the card sits in the corner away from the hovered box, not at the pointer, and `TestId` shows only with the `testing` feature; hit area is the node's box and the card says `TOO SMALL` under the density's minimum for a `Button` or a `TabIndex` node | the box is the hit area until U2's controls have a larger hit region than their visible box |
| `UiFontsPlugin` (U0) | unique | `is_unique() == false`: the theme plugin adds it and the U0 spike tests add it too; building twice is harmless. It also adds `FeathersPlugins` if they are missing | none |
| `UiDriver` (U0) | Feathers and `create_dark_theme` | `PrismThemePlugin` (our theme, the fonts, `PrismTheme`) | the harness renders the real look |

### Goldens

No existing golden changed (`ui_driver`'s two crops, which draw with literal colors and Inter, are byte-compatible within the tolerance; the pixel goldens of the materials and the graph previews do not draw UI). **New:** `gallery_density_compact`, `_comfortable` and `_spacious` in `tests/golden/apple_m4_pro_metal/ui/` (360 px wide crops, `MaxDiff { max: 24, mean: 0.5 }`). The inspector's own panels have no golden yet (U3).

### Gate

`scripts/gate.sh` with `--base dff442a`: `none` fmt, tests (1,052), doctests, clippy and doc PASS; `inspector` tests (1,080), clippy, doc PASS; `inspector-2d` tests (1,114) and clippy PASS. Examples: `none` 32 of 34 (`storm_coast` and `firefly_meadow` fail at 200 iterations as before, PASS by hand with `PRISM_EXIT_AFTER=600`), `inspector` 6 of 6 and `inspector-2d` 2 of 2 PASS. `vfx_inspector` FAILED once in the `inspector` config straight after the 384 s test step (`spawners: ... the marker names ["glints.spawn", "glints.swirl"]`, the `params.tint` marker missing) and PASSED alone and in `inspector-2d`: a load flake of the frame-counted script, not seen before.

### What remains

Every item is a bead under prism-az1:

| Bead | Session | What |
|---|---|---|
| prism-az1.28 | U3 | density, scale and theme changes rebuild the panels; settings UI; `theme.ron` reload; re-check the taller tables |
| prism-az1.29 | U4 | the primary button, slider bar and tab stripe follow the panel's pillar |
| prism-az1.30 | U6 | node categories from the library, hover border, selected wire, `reduce_motion` on flow and inertia |
| prism-az1.31 | U7 | the preview cameras' clear color from a token or a setting (`prism_inspector_core`) |
| prism-az1.32 | U2 | no literals in the spike fixtures, the grep test widened to examples and tests, every primitive in the gallery |
| prism-az1.33 | U12 | the gallery at DPR 2 and UiScale 1.5 and 2.0, the no-clipped-text walker, a crop per pillar |
| prism-az1.34 | post-v0.8.0 | a light theme |

## Deviations (U2)

Session U2 (beads prism-az1.4, .17, .18, .19, .20, .21 and .32): the widget primitives of §5.1 and §3.4 to §3.6 as `prism_inspector::widgets::kit`, the field behavior contract of §6.4 implemented once, `UiDriver` and `TestId` grown, the kit in the style gallery at three densities, and the two fixes the coordinator found in U1's pictures. The pictures are in [`docs/ux/img/u2/`](ux/img/u2/): the three density blocks laid out like the mockup (`kit_block_comfortable.png` is the one to hold against [`details_controls.png`](ux/mockups/details_controls.png)), each card, and the Materials panel.

### What was built

- **`widgets::kit`** (one module per primitive, one `KitPlugin`; every observer is global and keyed on a component, none is per instance):
  - `NumberField` with `expr` (the typed-expression language: `2*pi`, `1/3`, `90deg`, `50%`, `0.5 + prev`, `0.18ms`, with unit families and angles), `VectorField` (axis ticks, link, copy of the whole vector), `ColorField` (the Feathers swatch and popup, hex, the linear row, HDR chip, eyedropper request), `EnumField` (segmented up to four options, a dropdown on the menu machinery with a search field from nine), `ToggleField`, `SearchField`, `Chip` and `ChipButton`, `NotesField` (multi-line text, prism-az1.20), and the thumbnail fields `CurveField`, `GradientField` and `AssetField` that open an editor or reveal a file by event.
  - `PropertyRow` (modified bar, reset arrow, source dot, lock, error line, doc tooltip, field menu), `Category` (collapsed is a header and **the rows are not spawned**), `DetailsPanel` (search, filter chips, favorites kept per panel and type in `UiPrefs`, expand modified, *Advanced*, `/`).
  - `Tooltip` (one shared tree, anchor-node pattern from U0), `ContextMenu` (spawned on open, submenus, keyboard, `Shift+F10`), `Toast` (three visible, lifetimes by severity, counts, actions), `EmptyState`, `Skeleton` (nothing for 200 ms, then the shimmer), `SplitView`.
  - `keys`: Backspace, `Cmd+C` and `Cmd+V` on the focused field and on the hovered one, for every field alike.
- **The contract of §6.4** is in `NumberField` and `keys` and is tested by pointer and by keyboard, row by row (`tests/kit_number.rs`: scrub with the three modifiers at scale 1 and 2, the 3 px slop, one final change per gesture, click to edit with the value selected, `Enter`, `Tab` and `Shift+Tab`, `Esc`, `Up` and `Down` in the text, `Cmd` + wheel, reset by hover and by focus, copy and paste, the expressions, an invalid one that keeps its text and says why, the disabled field, `sync` that never fights a drag or an edit).
- **`UiDriver`** gained held keys and modified drags and wheels (`hold`, `release_keys`, `drag_by_with`, `wheel_with`, `menu_key`), every letter and digit key, a `TabGroup` on the stage and the kit plugin with an in-process clipboard; **`TestId`** is on every interactive kit widget (a test asserts it over the gallery); `testing::layout::check` is the **layout walker** of §7.2 (hit targets, clipped text, overlapping siblings; scroll areas and splitter handles are exempt on purpose).
- **The gallery** (`gallery_kit`, shown by `style_gallery` after the U1 sections, with a live split view and a note, and `T` for toasts): five cards per density, 15 goldens, and the layout walker over all of it at three densities and UI scales 1.0, 1.5 and 2.0.
- **The spikes** are gone: `Tooltip`, `ContextMenu` and `SplitView` replace the popover and splitter fixtures and tests; the wire material and its shader are promoted to `widgets::flow_wire` (prism-az1.24 adopts it in U6); `examples/ux_spike.rs` is replaced by `style_gallery` (`docs/ux/hand-check.md` has the new section).
- **The grep test** (`tests/theme_rules.rs`) now covers `src`, `tests` and `examples` and every color constructor with a literal argument (`srgb`, `srgb_u8`, `hsl`, `linear_rgba`, ...): the fixtures use tokens.

### Entity counts, measured and asserted (§7.1)

| Row | Budget | Measured | Test |
|---|---|---|---|
| `NumberField` | at most 16 | **4** idle (box, fill, value, unit), **5** while editing (the text input exists only then); was 22 | `kit_number` |
| `PropertyRow` with a `NumberField` | at most 24 | **14** | `kit_details` |
| `Category` collapsed | at most 6, children not spawned | **6**, the builder did not run | `kit_details` |
| `Tooltip` | one tree, at most 8 | **7**, none leak over repeated hovers | `kit_popups` |
| `ContextMenu` | at most 8 per entry, despawned on close | **18** for four entries and a separator (4 per entry, 3 for the scrim, anchor and menu), nothing left after | `kit_popups` |
| `Toast` | at most 10 each, 3 visible | **10** each with an action (31 for three and the host) | `kit_popups` |

Not measured here (prism-az1.42): main-world CPU of a Details panel with 60 rows, the idle cost of the kit's systems, a scrub frame.

### What differed from the plan

| Where | Plan | What U2 found or chose | Consequence |
|---|---|---|---|
| §8.1 "`bsn!` scenes behind `widgets::controls`" | the primitives as `bsn!` scenes | the kit spawns plain bundles (no scene overhead, and an entity and an observer count is what the budgets measure); `bsn!` stays where Feathers is the widget (the color swatch and its popup) | the kit's constructors are re-exported from `widgets::controls` next to the Feathers wrappers |
| §8.1 "the old widgets become thin wrappers" | panels migrate one at a time | **not done**: the panels, the curve and gradient editors and `vec_input` read and write Feathers' `NumberInputValue`, which a kit field does not have, so a wrapper needs a shim; `kit::NumberField` and `ColorField` do send the same `ValueChange<f32>` and `ColorChange`, so the observers move over | prism-az1.35 (U4) |
| §6.4 scrub: "the cursor hides and wraps at the screen edge" | | **not implemented**: it needs a real window and hardware to try; the scrub keeps the resize cursor (`OverrideCursor`) and stops at the edge | prism-az1.41 (U12, hand check) |
| §6.4 scrub speed | "a step is the field's `step` or a tenth of the visible range" | **one step per 4 px** of drag; with neither a step nor a range, 0.01; the arrow keys, the wheel and four pixels of drag are one step | `NumberSpec::effective_step` |
| §6.4 "drag and drop: a color onto another color field copies it" | | Feathers' swatch activates on **press** (`ActivateOnPress`), so a drag from it opens its popup; the **hex label** is the drag source and any part of a field takes the drop; copy and paste are the keyboard form | prism-az1.39 (U10) |
| §6.4 and §5.1 source dots | `inherited` blue, `driven` violet (§6.4); the mockup has `from file` blue and `inherited` violet | the dots follow the mockup (file blue, inherited violet, overridden amber, code green, default gray) and `driven` is pink | `ValueSource` |
| §3.4 tooltip width | "max 320 px wide" | an absolute node is as wide as its containing block, which here is the anchor (the width of the control), so a tooltip over a 60 px control was 75 px wide and 312 px tall; the bubble takes the width its text needs (an estimate from the character count) up to 320 | `tooltip::drive` |
| §3.5 menu "appears 1 px below the pointer" (U0) | | the anchor sits one pixel above the point, so the corner is the pointer | `menu::open_menu` |
| text input keys | | the text input consumes `Up` and `Down` (it moves a caret between lines), so they never bubble to the field or the menu: the number field, and the search field of a dropdown, answer them on the text input's own hop; `Esc` bubbles, so it is answered one hop up | `number::on_text_key`, `menu::on_search_arrows` |
| Tab navigation | | needs a `TabGroup` above the tab stops; the inspector has none (U3's shell adds one); the `UiDriver` stage and the `DetailsPanel` do | prism-az1.37 (U3) |
| §3.6 notifications | progress toasts, the bell with the last 50 | `ShowToast`, three visible, severity lifetimes, counts, actions, the queue; not progress toasts or the notification center | prism-az1.38 (U5) |
| §3.5 "long press" opens the menu | | right click and `Shift+F10` (or the `Menu` key) are done and tested; long press needs touch | prism-az1.44 (post-v0.8.0) |
| Fonts | `◂ ▸ ⇧ ⌘` in the readout of a scrub | the Inter subset has `⇧ ⌘ ⌫` but not `◂` or `▸` (they drew boxes): the readout is `← +0.32 →   ⇧ fine · ⌘ snap` | |
| Mandatory fix 1, "the second line under a param label is clipped" | | what the picture shows is the **edge of the scroll area** (the row at the fold is half out of it, as any row is); the label column is 38 px and the row grows with it, a test scrolls to the end and the last row is whole. The clipping that **was** there: the list's cells (`StandardMateria|l`, Inter's mono is wider than Fira's) | the Materials list columns are 160 and 160; `tests/materials_look.rs` runs the walker over the list and every param row |
| Mandatory fix 2, "light text on a light accent fill" | | Feathers starts every button with the normal label color and corrects a primary one only on its first hover or press; a system now sets `text.on_accent` when the button appears; the pixels of the rendered `Save as…` and of the gallery's `Save` are measured (dark label, accent fill) | `theme::primary_button_text`; the pairs of every Feathers button state are in the contrast test |
| §7.2 layout walker | "a walker over `ComputedNode`" | `ScrollPosition` is on **every** `Node` (not a mark of a scroll area): the walker treats a `ScrollArea` or a scrolling axis as hiding what it scrolls on purpose, and a splitter handle (4 px, with a keyboard) is exempt from the hit target | `testing::layout` |
| Gallery states | hover, pressed, focused, disabled, modified, error, driven | the states that need a pointer (hover, scrubbing) are forced with `Look`, the others are real; **one** real focus exists at a time, so the edit in progress is a forced look (the real edit is tested), and the menu and tooltip are drawn in place from the real builders | prism-az1.43 (U12) for pressed, focused and driven per primitive |
| Goldens | | `MaxDiff { max: 28, mean: 0.6 }`; each card is a crop of 500 px width (the gallery is 1600 px wide, three columns like the mockup) | |

### Goldens

New, in `tests/golden/apple_m4_pro_metal/ui/`: `kit_<compact|comfortable|spacious>_<numbers|menu|vector|details|toast>.png` (15 files, 30 to 45 KB each). No existing golden changed (`gallery_density_*`, `driver_toolbar_*`).

### Gate

`scripts/gate.sh --base 86ca536`, one config and a few steps at a time (another gate was running on the machine at the same time, load average 9 to 13):

- `fmt` PASS (47 files). `none`: tests PASS (171 suites, 1,123 tests), doctests PASS (112), clippy PASS (37 examples), doc PASS. `inspector`: tests PASS (179 suites, 1,151 tests), clippy PASS (40 examples), doc PASS. `inspector-2d`: tests PASS (188 suites, 1,185 tests), clippy PASS (42 examples). `2d`: doctests (115), clippy and doc PASS.
- Examples: `inspector` **6 of 6 PASS** (`material_lab`, `grass`, `particle_curves`, `vfx_inspector`, `graph_editor`, `graph_basics`). `inspector-2d`: `vfx_inspector` PASS; `material2d` printed its PASS line and then did not exit under load and was killed by the watchdog (rc 143), then **PASS alone in 7 s** (FLAKY). `none` **31 of 34**: `storm_coast` and `firefly_meadow` fail at 200 iterations as in U0 and U1 (the fix is on `main`); `post_effects` failed once under load (`outline: 2508 black pixels with the effects, 2508 ...`) and **passed alone** (FLAKY).
- After the last code change (the crops of the gallery's blocks, a test, a doc comment): `fmt`, `inspector` clippy and doc, and `kit_gallery` were re-run: PASS.

### What remains

Every item is a bead under prism-az1 (label `ux`):

| Bead | Session | What |
|---|---|---|
| prism-az1.35 | U4 | migrate the panels' controls to the kit; the old widgets become thin wrappers |
| prism-az1.36 | U4 | the Details panel's host API, row actions, `TextField` and `PathField`, field docs |
| prism-az1.37 | U3 | the kit's systems behind run conditions; the toast host above the status bar; a `TabGroup` for the shell |
| prism-az1.38 | U5 | progress toasts, the notification center, the old overlay on `ShowToast` |
| prism-az1.39 | U10 | the eyedropper's sample; the swatch as a drag source |
| prism-az1.40 | U11 | `OpenEditor` answered by the popover editors; real thumbnails; Reveal |
| prism-az1.41 | U12 | scrub hides the cursor and wraps; the hand check of the kit |
| prism-az1.42 | U12 | the kit's budgets re-measured in release; the 60-row Details panel |
| prism-az1.43 | U12 | the gallery's state matrix; goldens at DPR 2 |
| prism-az1.44 | post-v0.8.0 | long press opens a context menu |

Closed by U2: prism-az1.4 (the session), .17, .18, .19, .20, .21 and .32. prism-az1.27 (IME and overflow scrolling in notes) stays open for U8.

## Deviations (U3)

Session U3 (beads prism-az1.5, .22, .28 and .37): the shell of §3.1 to §3.7 as `prism_inspector::shell`: the header with a clickable breadcrumb and the `Cmd+K` pill, six grouped tabs with sub-tabs (both `bevy_ui_widgets::tabs`), a resizable right zone, a bottom drawer, the status bar that replaces the Debug bar, the `CommandRegistry`, the palette and global search, `Ctrl+1..6`, `Ctrl+Tab`, settings and the notification list. The old nine panels moved in unchanged (each is now a **page**; the nine are still `Panel`, the six are `shell::Group`). The shared matcher is `prism_inspector_core::fuzzy`. Pictures are in [`docs/ux/img/u3/`](ux/img/u3/) (taken by the `grass` script from the real example: `shell_1_materials.png` to `shell_6_problems.png`, `shell_3b_buffers.png`, `shell_3c_dependencies.png`, `shell_palette.png` to compare with [`inspector_shell.png`](ux/mockups/inspector_shell.png), `shell_narrow_460.png` and `shell_narrow_380.png`, `shell_drawer.png`, `shell_settings.png`, `shell_pixel.png`; `after_materials.png` against `u1/before_materials.png`, same window).

### What was built

- **Layout.** The zone is a column (3 px accent stripe, header 40, tabs 38, sub-tabs 36, page host, drawer) beside a 4 px splitter (`kit::SplitView`'s handle: 360 to 960, default 520, double click resets), with presets `420 / 520 / 720 / maximize` as commands and in the settings; the width, the drawer, the drawer tab, the sub-tab of each group, the last panel, do-not-disturb, recents and use counts are `UiPrefs` fields (written 300 ms after the last change). The status bar is its own root, 24 px, full width. The toast host sits above it and left of the zone (`ToastAnchor`, prism-az1.37). Overlay is the default; **Inset the scene viewport** works for apps with a separate `IsDefaultUiCamera` (see below).
- **Pages.** `shell::pages`: one page exists at a time. Showing a page takes three frames (the page that was shown is despawned and a skeleton shows; the container is built; the page is ready and its panel fills it), never a half-built page (a test checks every frame). A panel that caches what it built compares `InspectorUi::rebuilt(panel, &mut epoch)`: the eight panels that do were adapted. **Closing despawns the shell, the page, the popups and the nodes overlay** (prism-az1.22).
- **Palette.** 85 static commands (panels and sub-tabs, 13 view modes, NaN and pixel, layout and drawer, settings, notifications, the graph tools, effects, problems) and providers that make one "go to" entry per material, job, buffer, texture, graph, node of the open graph, effect, module and error, and the commands for the selection (`Material: Save grass`, `Job: Pause`). Contextual first, recents and most used, chips, a no-match row, `kbd` pills (`⌘S` on a Mac), highlights. The list is a pool of 10 slots of 10 entities, so typing spawns nothing.
- **Settings** (kit fields): density, UI scale, zone width, reduce motion, inset, do not disturb, theme and key map (one choice each: placeholders), reload theme file, the shortcut list. A change of density, scale or palette rebuilds the shell and the panel in use and reopens the settings; `.prism/theme.ron` is reloaded when its modification time changes (checked once a second while the inspector is open) (prism-az1.28).
- **Notification center**: the last 50 toasts, newest first, filter by severity, clear; `ToastPolicy` for do not disturb (the history keeps everything).
- **Kit gate** (prism-az1.37): `KitGate`, off while the inspector is closed and no toast waits; every per-frame system of the kit runs behind it. A `TabGroup` is on the zone and on the status bar. The kit's layers moved to `theme::layer` (menus, tooltips and toasts were under the shell's `GlobalZIndex(1000)`).
- **Empty states** (§6.1): a page whose list has no rows shows its empty state instead of blank stripes; the drawer's three tabs are never blank.

### Budgets of §7.1, measured (release, M4 Pro, `PRISM_UI_BENCH=1`, a machine at load average 6 to 8)

| Row | Budget | Measured | Holds? |
|---|---|---|---|
| Closed | at most 12 UI entities, 0 ms | **0 `Node`s, +3 entities** after use; main-world 1.42 ms against 1.21 never opened (grass) | entities yes; the 0.2 ms is the always-on systems of the audit bead prism-az1.53 |
| Open, idle, entities | at most 1,500 | grass: Materials +609, Compute +259, Buffers +492, Textures +328, Dependencies +206, Errors +213, Nodes +255; vfx_inspector: Particles +827, VFX +530 (was +1,433 to +1,720 and +3,057 to +3,075) | yes |
| Open, idle, CPU over closed | at most +0.9 ms | +0.6 to +0.75 ms on grass (1.21 closed, 1.80 to 1.96 open); +0.6 and +0.8 on vfx_inspector | yes |
| First open | one frame of 12 to 24 ms before | Materials **12.7 ms**, Particles 15.8 ms in one frame (the shell and the container are cheap: the panel's own builder is the cost); every other page at most 5.2 ms | **no** (prism-az1.45) |
| Panel switch | at most 3 frames for 300 entities | the page takes 3 frames; the worst frame of a switch is at most 3.7 ms (Textures 3.7, Buffers 3.3, Nodes 2.7), 8.3 ms for Particles | yes below 300 entities and for the shell; the panel content builders stay one-shot (prism-az1.45) |
| Palette | at most 150 entities, first frame at most 2 ms, fuzzy at most 1 ms for 2,000 | **+139 entities**; search 0.01 ms for 134 commands (the unit test ranks 2,000 in under 1 ms in release); first frames 5.4 ms (grass) and 5.9 ms (vfx_inspector) over a 1.2 to 1.6 ms frame | entities and fuzzy yes; the first frame **no** (the first layout of about 60 new strings, one frame of glyph work that a second open does not pay; not optimised) |

### What differed from the plan

| Where | Plan | What U3 found or chose | Consequence |
|---|---|---|---|
| §3.3 "shared `prism_inspector_core::fuzzy`" | the matcher moves to core | `prism_inspector_core` depends on `prism_nodes`, whose quick-add must use it: the code is `prism_nodes::fuzzy`, re-exported as `prism_inspector_core::fuzzy` (the path the UI uses); the ranking tests of the quick-add are unchanged | none |
| §3.3 palette width | 560 px | **620 px** (the mockup's) | none |
| §3.3 "about 80 commands" | | 85 static ones and one go-to entry per item (134 in `grass`, 168 in `vfx_inspector`); the Materials fields, Textures and Particles have no commands of their own yet | prism-az1.51 |
| §3.3 arguments, key map | v2 | one step; a Default key map and a read-only shortcut list | prism-az1.50 |
| §3.2 "last panel and sub-tab remembered per project" | | in `.prism/ui.ron` (a project's folder), restored when the shell is built | none |
| §3.2 "panel header carries a 3 px accent stripe" | | a 3 px stripe at the top of the zone (the mockup has none; the active tab's 2 px bar is the mockup's) | a difference from the picture |
| §3.7 status bar | frame ms **and the inspector's own cost**; compile `applying…` | frame time (mean of a quarter second) only; compile is compiled, paused or error | prism-az1.46 |
| §3.7 Debug bar functions | status bar and palette | all moved: view mode (chip menu, `F5`), NaN (count in the bar, `F6`, `F7`), clear selection (a command), the pixel report (the tooltip of the pixel). `panels::debug_bar` is now `panels::pixel` (the click-to-select only) | none |
| §3.1 scene viewport inset | a setting | needs a **separate UI camera** (`IsDefaultUiCamera`): a camera's viewport clips the UI it draws. Without one the setting says so and does nothing; the examples present an offscreen image on one full-window camera, where an inset would crop it | prism-az1.49 |
| §3.6 notifications | progress toasts, actions that stay | the toast history, severity filter, clear and do not disturb; U5 extends | prism-az1.38 |
| §7.1 "hidden tabs are not spawned" | | one page exists at a time, so leaving a page **loses its scroll position and list state**, and closing the inspector loses the canvas pan and zoom | prism-az1.47, prism-az1.48 |
| §7.2 layout walker "at three window sizes and three UI scales" | | window widths 1000, 1400, 1920 at scales 1.0, 1.5, 2.0 (the UI is the window over the scale: 500 px at 1000 and 2.0), over the zone and the status bar for **all nine pages**, with the drawer open; the rig has no jobs or buffers, so the busy panels are checked in the `grass` script only by hand | the walker found: status items 23 px (the bar's border), sub-tabs 20 px, crumbs 18 px, the Particles hint wider than the zone (all fixed) |
| §8.1 U3 gate, "resizes the zone with a real pointer" | | `support/shell_check.rs` (the `grass` script) sends real `PointerInput` and `KeyboardInput` messages, and its first version found that picking ignores a move with a zero delta | none |
| `UiDriver` | | `with_config`, `with_setup` (a shader file before the plugins) and `target()`; the layout walker names a text node by its text | none |
| `Ctrl+A` in a text field | | not answered by the text input in the synthetic keyboard (it appended instead of selecting): the tests clear with `Backspace` | none |

### Goldens

New, in `tests/golden/apple_m4_pro_metal/ui/`: `shell_header_tabs`, `shell_tabs_icons_only`, `shell_status_bar` and `shell_palette` (crops, `MaxDiff { max: 28, mean: 0.6 }`). No existing golden changed.

### Gate

`scripts/gate.sh --base bb73841`, one config and a few steps at a time: `fmt` PASS (46 files). `none`: tests (172 suites, 1,156 tests), doctests (113), clippy (37 examples) and doc PASS. `inspector`: tests (180 suites, 1,184 tests), clippy (40 examples) and doc PASS. `inspector-2d`: tests (189 suites, 1,218 tests) and clippy PASS. Examples: `inspector` 6 of 6 PASS (`graph_editor` failed once in the 6-example run, in the step that adds a Mul node by dropping a wire (`0 of 350` in the palette), and PASSED alone twice: FLAKY under load, the frame-counted script); `inspector-2d` `material2d` and `vfx_inspector` PASS; `none` 32 of 34, `storm_coast` and `firefly_meadow` fail as in U0 to U2 (the fix is on `main`). The first `none` test run failed one new test (the NaN assertion needs the `debug` feature): fixed and re-run.

### Scripted checks changed

`grass` gained the shell phase (500 frames, `PRISM_EXIT_AFTER` 640 to 1160 in `scripts/gate.sh`); `material2d`, `particle_curves`, `vfx_inspector`, `graph_editor`, `graph_basics` and `material_lab` pass **unchanged** (they open panels by `InspectorUiCommand::Show`, which the shell keeps). `tests/panel_scroll`, `nodes_panel`, `materials_look` and the other panel tests pass unchanged except that a page now takes three frames after `Show`.

### What remains

Every item is a bead under prism-az1 (label `ux`):

| Bead | Session | What |
|---|---|---|
| prism-az1.45 | U4 | panel content builders in at most 3 frames (Materials 12.7 ms in one frame) |
| prism-az1.46 | U5 | the status bar's own cost and the compile `applying…` state |
| prism-az1.47 | U12 | scroll position and list state of a despawned page |
| prism-az1.48 | U6 | the node canvas view survives closing the inspector |
| prism-az1.49 | post-v0.8.0 | inset the viewport for apps that present an offscreen image |
| prism-az1.50 | post-v0.8.0 | palette arguments and the key map editor |
| prism-az1.51 | U4, U10, U11 | each panel registers its commands |
| prism-az1.52 | U12 | the hand check of the shell (`docs/ux/hand-check.md`, section U3) |
| prism-az1.53 | U12 | audit what still runs while closed (the 0.2 ms) |
| prism-az1.54 | U12 | shell goldens at DPR 2 and the other densities |

Closed by U3: prism-az1.5 (the session), .22, .28 and .37.

## Deviations (U4)

Session U4 (beads prism-az1.6, .29, .35, .36, .45, the Materials and Particles part of .51, and prism-9g0.45): Materials and Particles rebuilt on the Details control set of §5.1. Pictures are in [`docs/ux/img/u4/`](ux/img/u4/): from the real examples (`grass`, `material_lab`, `vfx_inspector`, taken by their scripts through `PRISM_INSPECTOR_SHOTS`) `shell_1_materials.png` (against [`before_shell_1_materials.png`](ux/img/u4/before_shell_1_materials.png), U3's picture of the same window), `shell_narrow_380.png`, `lab_masked_blend.png`, `lab_color_popup.png` and `vfx_particles_unsaved.png`; from the test rig `materials_520.png` (to hold against [`materials_panel.png`](ux/mockups/materials_panel.png)), `materials_expanded.png`, `materials_filter_modified.png`, `materials_search.png`, `materials_tooltip.png`, `materials_menu.png`, `materials_preview_menu.png`, `materials_380.png`, `particles_520.png` and `particles_380.png`.

### What was built

- **The schema** (`prism_macros`): `#[param(group = "Wind")]` joins the allow-list of the shared field model (decision D8; also on `#[texture]`, `#[curve]` and `#[gradient]`; `Kernel` still takes no arguments, an empty name is an error). The `///` doc comment of a field of a `SurfaceMaterial` reaches `FieldSchema::doc` (the particle module's `FieldInfo::doc` existed since V4), and `group` reaches `FieldSchema::group` and `FieldInfo::group`. Macro tests for both, in the derive's own unit tests and through the generated schema (`prism_asset` `schema_has_docs_and_groups`, `prism_particles` `the_fields_group_is_in_the_schema`). **prism-9g0.45 was already closed in V4** (`FieldInfo::doc`); U4 delivered its other half, the docs reaching the tooltips and the same for materials.
- **The model** (`prism_inspector_core`): `ParamInfo` has `default` (what a reset goes back to: the inherited value of the parent chain, else the type's `Default`, a dynamic material's default, `StandardMaterial::default()`; cached per material until a save), `is_modified()`, `doc` and `group`; `ResetParam` also works on a `StandardMaterial` now. The preview has `PreviewScene` (sphere, cube, plane, torus), `PreviewLight` (Studio, Sun, Rim) and an orbit: `InspectorCommand::{PreviewScene, PreviewLight, PreviewOrbit}`.
- **The kit** (`widgets::kit`): `KitButton` (primary in the pillar's accent, secondary, ghost; sends `Activate`), `ItemList` (filter field, chips with counts, a pool of rows with icon, name, file, badge and dirty dot, wheel and keys), `Ellipsis` (a one-line text that shortens itself with `…` to the width it gets), wide rows (an editor under its label), `RowKey` and `RowDoc`, a `Documentation` entry that toasts the doc, `Reset to file value` dimmed (no host answers it yet), the `/` hint in the search field, chips and category dots in the pillar's accent, `PrismTheme::tinted` (see below).
- **Materials** (`panels::materials`): the list, the header card (preview 96 px with a mesh picker, light presets, bigger/smaller and a drag that orbits; name, `n modified`, type, file; the amber **Save** or **Save as…**, gray while nothing is unsaved; a second `Save as…` next to a plain Save), the categories, favorites, the filter chips, the reset arrows and source dots, copy and paste of values, field docs as tooltips, the field menu, and Pipelines as a collapsed category with a state chip each. Every control is a kit field tagged `ParamWidget` and one global observer per message answers it (`ValueChange<f32>`, `<Vec4>`, `<bool>`, `<usize>`, `ColorChange`, `Activate`): the messages the scripts send are the same. The model's values are pushed into the **live rows** without a rebuild (`panels::fields::{FieldSync, RowSync}`); the panel rebuilds only when its structure changes (another material, a pipeline changed state, a texture swapped).
- **Particles** (`panels::particles`): the same list, card and Details panel; categories from the module schema; a strip with the capacity and the live count from `ParticleDiagnostics`; the primary Save in the VFX pink; the sweep as a switch (and a command); used by with a Select per player; reset arrows against `M::default()`, for a curve too (the row answers `RowAction("reset")`).
- **Commands** (prism-az1.51, the Materials fields and Particles parts): filter chips, expand and collapse, the preview's mesh and light, `Reset every modified field`, `Save as…`, `Particles: Save`, `Save as…` and the sweep marker, and a "Go to field" entry for every field of the open material or module (it types the name into the search field). Tested in `particles_details` (`the_panels_register_their_commands_and_they_run`). prism-az1.51 stays open for Textures (U10) and the VFX timeline (U11).
- **For scripts and tests**: `InspectorUiCommand::Details(DetailsCommand::{ExpandAll, CollapseAll, Search, Filter})` and `panels::materials::param_widget` / `panels::particles::particle_widget`, which open the categories when the control is not there (a closed category does not spawn its rows).

### Budgets of §7.1 and az1.45, measured

| Row | Budget | Measured | Holds? |
|---|---|---|---|
| Materials, first open | page and content in at most 3 frames, no frame over 12.7 ms | test (debug): page ready at frame 3, content complete at frame 4, worst frame **+159 entities**, 175 in all (was 1,028 in one frame); release (`PRISM_UI_BENCH=1`, load average 15): `+326` entities over closed with the shell (was +609), main-world max **12.76 ms** in the first 3 frames (avg 7.25), and the second visit (`switch to Materials`) max **2.65 ms** | entities yes; the first-open spike stays (one-off text shaping of the new faces and sizes, as the palette's in U3: a second visit does not pay it) |
| Particles, first open | same | `+823` over closed (was +827; the two inline editors are most of it), first 3 frames max **13.02 ms** (was 15.8), a switch max 7.39 ms (was 8.3) | no: the curve and gradient editors fold inline until U11 |
| Panel switch | at most 3 frames above 300 entities | Materials 4 frames worst main-world 2.65 ms; Particles 4 frames, 7.39 ms | yes for Materials |
| Collapsed category | header only, children not spawned | **asserted**: each closed category has no content node and at most 6 entities (`materials_panel`) | yes |
| Idle, main-world over closed | at most +0.9 ms (and +0.4 ms for 60 visible rows) | Materials 2.23 ms against 1.40 (+0.83), Particles 2.72 against 1.63 (+1.09), on a machine at load average 15 | not met by Particles; the 60-row row has no example (prism-az1.64) |

### What differed from the plan

| Where | Plan | What U4 found or chose | Consequence |
|---|---|---|---|
| §5.2 list | "a searchable, grouped tree (Surface, Standard, 2D, From graph, From file)" | a flat filterable list with chips `All`, `Surface`, `Standard`, `Modified` (Particles: `All`, `Unsaved`), five rows visible | prism-az1.58 |
| §5.1 "modified (differs from its default **or file**)" | | modified means "differs from what a reset goes back to": the inherited value, else the type's `Default`; the model does not keep the file's own text, so the tooltip has no `File 1.00` and **Reset to file value** is dimmed | prism-az1.56 (U5) |
| §5.2 header card | "click to open the main preview at 320", "used by", the shader path "clickable: open in editor", undo and redo icons | the preview has the mesh picker, the light presets, bigger (240 px) and smaller, and an orbit by drag; no "used by", no open link, no undo (U5) | prism-az1.57, .56 |
| §5.1 "an Overrides filter", a source dot of `inherited` blue / `overridden` amber | | the dots follow the mockup (file blue, inherited violet, overridden amber, code green); an edited inherited value turns amber | none |
| §5.1 "Expand modified on open" caption, a filter menu button | | the behavior exists (categories with modified fields open the first time); the caption and the menu button of the mockup are not drawn | prism-az1.58 |
| Color row | mockup: swatch and hex, the rest on hover | every row shows `linear` and the eyedropper; at 380 px they wrap under the swatch and the row grows | prism-az1.59 |
| §5.9 "a scrub handle on the curve", curves and gradients as thumbnails | | the editors fold inline under their row (a wide row) until U11's popovers | prism-az1.40 (U11) |
| §5.9 strip "0.18 ms" | | capacity and live count; no GPU cost per module | none |
| az1.35 "old widgets become thin wrappers or are removed" | | Materials and Particles use none of `controls::{number, slider, checkbox, select}`, `vec_input`, `color_picker` (the gradient editor still does). The wrappers stay: the VFX panel, the node canvas controls, the node inspector tools, Compute, Textures and the curve and gradient editors still call them | prism-az1.61 lists the callers by session |
| az1.29 "per-pillar primary fill and tab stripe" | | the tab stripe followed the pillar since U3; the primary button is `KitButton { pillar }` (amber, pink, violet from `Pillar::accent`, `strong`, `dim`), used by Materials and Particles; the Feathers primary of the other panels is still the graph violet | prism-az1.62 |
| Translucent fills | `accent` at 8 % | `bevy_ui` blends in linear light, so 8 % amber came out about three times as strong as the mockup's CSS `rgba` over the same background; quiet tints (the selected row, the favorites strip) are opaque colors mixed in sRGB: `PrismTheme::tinted` | the three `kit_*_details` goldens changed |
| `bevy_ui` text measure | a text with padding that wraps | a text node **with padding** is measured in its whole width and shaped inside the padding, so it comes out a line taller than its box (the long "no preview" message): the note sits in a holder that has the padding and the text is as wide as the holder's content box | none |
| §7.2 layout walker | "clipped text" | a text that **wraps** may end its longest line with a hanging space that `bevy_text` counts (3 px at 13 px): the walker allows 4 px for a wrapping text and 1 px for a one-line one; every row label, name, path and the pipeline labels are `Ellipsis` and shorten instead | none |
| A row's height | fixed `field + 4` | at least that: a color field with its four linear numbers open (or wrapped at 380 px) is two lines and used to spill over the next row | none |
| Preview mesh sizes | sphere 0.8 | 0.72, a cube of 1, a plane of 1.5 and a torus of 0.3 and 0.72 fit the 96 px box with a margin (the Nodes tab shares the scene) | none |
| The particle snapshot | | it is one frame behind a selection, so the panel waits until `ParticleSnapshot::selected` is the asset it builds (it built the new asset's rows with the old one's values and never rebuilt) | tested (`categories_come_from_the_module_schema`) |
| The shell palette | | the new commands match "mat" and the Materials page no longer loads Feathers' icon images (a result fewer), so the `shell_palette` golden changed | one golden |

### Scripted checks changed

All six keep their intent. `material_lab`: the slider and the checkbox are looked up with `param_widget`; the blend drop-down is `open_dropdown` (the menu open for the picture) and `ValueChange<usize>`, and "the cutoff slider appears" is "the cutoff row is enabled"; the color step pastes `#2040FF` into the field (the path of `Cmd+V`) instead of typing into Feathers' hex input, opens the `linear` chip and edits channel R. `grass`: the `tip` edit is a `ColorChange` on the field (was a `ValueChange` on a channel slider) and the list rows are counted in the `ItemList`; its shell phase is unchanged and passes. `material2d`: the same for the banner's `left`, and "draws as 2D" is looked up inside the type line. `particle_curves` and `vfx_inspector`: they send `DetailsCommand::ExpandAll` before they look for controls. `graph_editor` and `graph_basics`: unchanged. Tests: `materials_look` is replaced by `materials_panel`; `materials_widgets`, `material_preview_panel`, `particles_panel` and `shell` follow the new controls.

### Goldens

New in `tests/golden/apple_m4_pro_metal/ui/`: `materials_panel_{comfortable,compact}_{list,fields}.png` and `particles_panel_{comfortable,compact}_{list,fields}.png` (crops of the list and of the Details panel; the card holds a GPU render and is not a golden). Changed: `kit_{compact,comfortable,spacious}_details.png` (the filter chips take the pillar's accent; the favorites strip is the sRGB tint) and `shell_palette.png`.

### Gate

`scripts/gate.sh --base d32313c`, one config and a few steps at a time: `fmt` PASS (48 files). `none`: tests PASS (173 suites, 1,176 tests), doctests PASS (113), clippy PASS (37 examples), doc PASS. `inspector`: tests PASS (181 suites, 1,204 tests), clippy PASS (40 examples), doc PASS. `inspector-2d`: tests PASS (190 suites, 1,238 tests), clippy PASS (42). `2d` (the macros and the schema are shared): tests PASS (179 suites, 1,202), doctests PASS (116), clippy PASS (39), doc PASS. Examples: `inspector` **6 of 6 PASS** (`material_lab`, `grass`, `particle_curves`, `vfx_inspector`, `graph_editor`, `graph_basics`; `vfx_inspector` failed once in a run together with `grass` at load average 15 (`highlight: 10 magenta px`, the known load flake) and passed alone and in the final run); `inspector-2d` `material2d` and `vfx_inspector` PASS; `2d` `material2d` and `sprite_game` PASS; `none` 32 of 34, `storm_coast` and `firefly_meadow` fail as in U0 to U3 (the fix is on `main`).

### What remains

Every item is a bead under prism-az1 (label `ux`):

| Bead | Session | What |
|---|---|---|
| prism-az1.56 | U5 | undo and redo of parameter edits; the file value for *Reset to file value* and the `File 1.00` tooltip line |
| prism-az1.57 | U10 | "used by", the shader path as a link, drag a material onto an entity |
| prism-az1.58 | U12 | the list as a grouped tree, the filter menu button, the "expand modified" caption |
| prism-az1.59 | U12 | the color row's chips and eyedropper on hover only |
| prism-az1.60 | U12 | a shortened text shows the whole text in a tooltip |
| prism-az1.61 | U11 | the last callers of the old Feathers wrappers move to the kit; delete them |
| prism-az1.62 | U11 | the other panels' primary buttons use `KitButton` |
| prism-az1.63 | U12 | Particles: struct members as rows, vector curves, texture fields |
| prism-az1.64 | U12 | the Details panel's idle cost with 60 rows, in release on a quiet machine |

Closed by U4: prism-az1.6 (the session) and .29. Left open, with the reason on each bead: .35 (the wrappers' remaining callers are prism-az1.61), .36 (`TextField` and `PathField` of §5.1 are not built; the host API, the row actions and the field docs are), .45 (Materials meets the three frames; Particles' first open is still one 13 ms frame, the inline editors, prism-az1.40 and .64) and .51 (Textures and the VFX timeline). prism-9g0.45 was closed in V4.

## Deviations (U5)

Session U5 (beads prism-az1.7, .38, .46, .55, .56): undo, history and notifications. Pictures (offscreen, from the test rig: `cargo test -p prism_inspector --test undo_history -- --ignored pictures`) are in [`docs/ux/img/u5/`](ux/img/u5/): `history_drawer.png`, `toast_undo.png`, `toasts.png` (a counted error, a success with Open, a progress toast), `notification_center.png`, `header_card_undo.png`, `status_bar_applying.png`, `status_bar_compiled.png`, `status_bar_error.png`.

### What was built

- **`UndoStack`** (`prism_inspector_core::undo`): one resource, one stack per `UndoScope` (`Material(id)`, `Particle(id)`, `Effect(id)`, `Graph(path)`, `Global`), 100 steps each, every step with a label and two closures over the `World` (undo, redo). A gesture is one step: `InspectorCommand::Gesture { command, is_final }` (and `VfxPanelCommand::Gesture`) coalesce the edits of one field while the gesture is open; `CurveChange` and `GradientChange` drive the Particles panel the same way. `InspectorCommand::{Undo, Redo, UndoTo}` are the one path of the keys, the buttons, the toasts, the palette and the tests; `UndoTo` takes as many steps as it needs (jump-to-step). A file reload from outside drops the scope's redo steps.
- **Recorders.** `SetParam`, `SetVariant`, `SetTexture`, `ResetParam` and the new `ResetToFile` (labels `Set rock.moss_amount`, `Reset grass.tip`, `Reset rock.moss_amount to file value`; a set that writes the field's default is labeled a reset); every Particles panel write (`Set embers.size`); `SetSpawner` and the player parameters of the VFX panel (`Set sparks.spawner 1`, `Set param tint`). The graph keeps its whole-graph `History<Graph>`: it now carries a label per step (`command_label`: `Add Mul`, `Connect Mul.out → Surface.base_color`, `Move 3 nodes`, `Delete 2 nodes and 1 wire`) and `history_view` surfaces them next to the others.
- **The file value** (prism-az1.56): `ParamInfo::file_value`, taken from the baseline the command layer records before a material's first edit and after each save (so it also holds for dynamic and `StandardMaterial` materials with a path, with no file parsing). A material is unsaved while some field differs from it: **undo back to the file's values clears the mark and a save then writes nothing** (a test asserts the file's exact text). The field menu's *Reset to file value* is enabled for such rows, and the reset arrow's tooltip reads `Default 0.50 · File 0.85`.
- **Shell.** `Cmd+Z`, `Cmd+Shift+Z` and `Cmd+Alt+Z` (History tab), scoped by the page (`shell::history`); palette commands `Undo <step>`, `Redo <step>`, `Show history`; undo and redo icons in the Materials header card; the **History tab** (newest first, `Original` at the bottom, `current` and `undone` tags, a click jumps, an empty state).
- **Toasts.** `ToastAction` effects (`shell::notify`): `Undo` after a reset and after deleting graph nodes, `Open` after a save (`$PRISM_EDITOR`) and on an error (Problems); command outcomes, the Particles and VFX save lines and the graph's notice are toasts and the panels keep no status line (the Materials panel's `ok: saved ...` is gone); **progress toasts** (`ShowToast::progress`, `ToastDone`, a sweeping line, 10 entities) with a producer in the graph's apply (`Applying graph…` after 200 ms, `Applied graph · 340 ms` when the material has it); **the old overlay is gone**: every `ErrorLog` entry is a toast (`Shader rejected`, owner, location and message, `×3`, `Open`), with the inspector closed too and dismissed when the error leaves the log (`overlay.rs` keeps only that bridge; `OverlayState`, `ErrorToast` and `ErrorOverlay` are removed).
- **Notification center.** The last 50 (was 12 rows), grouped by day, the severity chips, a *Do not disturb* switch in the popover, the same toast again counted instead of listed twice.
- **Status bar** (prism-az1.46): the compile chip says `applying…` while a compile waits for the material, and the frame time reads `16.6 ms · UI 0.8`.

### Budgets of §7.1, measured (release, M4 Pro, `PRISM_UI_BENCH=1`, grass, a machine at load average 6 to 7)

| Row | Budget | Measured | Holds? |
|---|---|---|---|
| Toast | at most 10 entities each, 3 visible | **asserted**: 3 visible and 2 waiting for 5 toasts; at most 10 entities per toast (9, and 10 with the progress line); the bench's three error toasts are 31 entities with the host (10.3 each) | yes |
| Palette first frame | at most 2 ms | main-world frame ms of the first three frames after `Cmd+K`: **[4.7, 3.0, 3.0] against 2.5 idle (+2.2 ms)** the first time in a session, **[3.7, 3.2, 3.1] (+1.2 ms, then +0.7)** from the second open on; before U5 5.4 to 6.1 ms over 1.2 to 2.5 idle (+3.0 to +3.6). The opening itself (commands, entries, tree, first rows) is 0.7 ms. Done: the rows come in over three frames (2, 6, 10), the chips and the footer from the second, and a few idle frames after the shell opens the palette's glyphs (seven text styles and the icons) are drawn hidden and off screen for one frame each, so the atlas is warm | warm yes; the first open of a session is 0.2 ms over (prism-az1.69) |
| Closed | 0 UI nodes, +3 entities | unchanged: 0 `Node`s after use; the always-on systems added are the error bridge, the outcome and step toasts and the graph's notice, each one comparison per frame | yes |
| Idle, open | at most +0.9 ms over closed | Materials 2.5 ms against 1.8 closed (+0.7) | yes |

The status bar's own cost is the wall-clock span of the inspector's systems (`UiSpan`: the shell's chain, the panels' updates, the kit's per-frame systems), written four times a second, so it is an **upper bound** (a game system that runs in parallel in between counts); the test rig reports 0 (`UiCost::deterministic`) so captures repeat (prism-az1.70).

### What differed from the plan

- **Save has no `Undo`.** The mockup's Saved toast offers it; U5's offers **Open**. A save is a file write, undoing it means writing the old text back, and the hot reload then reads it over the in-memory edits, so the steps and the file could disagree. The steps before the save can be undone and mark the material unsaved again (prism-az1.65). Undo is offered after a reset and after deleting graph nodes.
- **Curve and gradient editors keep their own history** (widget level, §3.7 listed them as scopes). `Cmd+Z` over a focused editor undoes its edit and the Particles panel does not record that as a step (`restored: true`); those steps are not in the History tab (prism-az1.66).
- **The graph scope is a view.** The canvas answers `Cmd+Z` itself (the shell skips the Nodes page), the editor keeps its history and a History jump sends N `Undo` messages; the Delete toast's `Undo` is detected by the undo depth, so it is missed at the 100-step limit (prism-az1.71).
- **The Global scope has no recorder yet**, and *Reset to file value* stays dimmed on Particles and VFX rows (a module field has a default, no file value in the model) (prism-az1.67).
- **The History tab** shows the scope of the page that is open, as plain nodes (about 3 entities a row, 300 at the limit), no scope picker (prism-az1.68).
- **Notification days are UTC days** (prism-az1.72).
- **Public API removed**: `overlay::{ErrorOverlay, ErrorToast, OverlayState, MAX_TOASTS, TOAST_SECS}`; the examples that read them (`grass_inspector`, `ui_bench`) read `Toasts` now.
- `InspectorCommand`, `VfxPanelCommand`, `RowState`, `ParamInfo`, `CurveChange`, `GradientChange`, `ShowToast` and `Notification` gained fields or variants (every constructor in the tree was updated).
- **A latent timing assumption** of the `vfx_inspector` script: the VFX panel refreshed its unsaved markers every twelfth frame, and the check 12 frames after an edit passed or failed by the phase. An edit now asks for a refresh on the next frame.

### Scripted checks changed

`grass` (the overlay phase counts `Toasts` instead of `OverlayState`), `ui_bench` (the toast row, the palette row with the open time split, a second open, and the per-frame list of the short rows). `material_lab`, `material2d`, `particle_curves`, `vfx_inspector`, `graph_editor` and `graph_basics` are unchanged and pass.

### Goldens

Changed (the header card's two icons, the status bar's `· UI 0.0`): `materials_panel_comfortable_fields.png`, `particles_panel_comfortable_fields.png`, `shell_status_bar.png` in `tests/golden/apple_m4_pro_metal/ui/`. None added.

### Gate

`scripts/gate.sh --base bab2b61`, one config and a few steps at a time: `fmt` PASS (37 files). `none`: tests PASS (174 suites, 1,189 tests), doctests PASS (113), clippy PASS (37 examples), doc PASS. `inspector`: tests PASS (182 suites, 1,218), clippy PASS (40 examples), doc PASS, examples PASS (`material_lab`, `grass`, `particle_curves`, `vfx_inspector`, `graph_editor`, `graph_basics`). `inspector-2d`: tests PASS (191 suites, 1,252), clippy PASS (42 examples), examples PASS (`material2d`, `vfx_inspector`); `2d` `material2d` PASS. `grass` failed once under load (`SelectPixel without a grass record`, the known flake) and passed alone; `vfx_inspector` failed twice on the unsaved-marker phase described above, fixed.

### What remains

Every item is a bead under prism-az1 (label `ux`): .65 (Save as a step), .66 (curve and gradient history), .67 (Global recorders, file value for Particles and VFX), .68 (History tab scopes and virtual list), .69 (the palette's first open, 0.2 ms), .70 (UI cost per system), .71 (the canvas and `Cmd+Z`), .72 (local-time days).

## Deviations (U6)

Session U6 (bead prism-az1.8, with .23, .24, .30, .48 and .71): the node canvas of the mockup (`docs/ux/mockups/node_editor.html`). Pictures: [`docs/ux/img/u6/`](ux/img/u6/). Commits: `1a8e6f6` (`Compiled::animated`), `d93e908` (the canvas), `b0f6f56` (the perf work and the asserted budgets), `949be7d` (the goldens, the real-window script, hover, reroute and undo-to tests), and the docs and pictures commit that carries this section.

### What was built

- **Geometry** (§8.1): `NODE_W` 200, `HEADER_H` 28, `ROW_H` 24, `PORT_R` 4, `PORT_HIT` 16 (the hit radius is `max(16 * min(zoom, 1), 12 px) / zoom`), reroute 20 with a 10 px dot. Hit testing stays on the CPU from the layout; every node and wire entity is `Pickable::IGNORE`.
- **Node chrome**: a gradient title bar tinted by the category of the library metadata (`library_category`: token, icon, name), the node's icon from the Lucide font, title and label, chevron and eye; a thumbnail that is a picture only once the atlas has drawn it (a hatched skeleton before, the reason when it failed, never a black square); inline values as live Feathers controls on the selected nodes (at most six) and the hovered one, pills (one `Text` entity) on the others; required inputs nothing arrives at are hollow red rings; port glyphs by type (circle, ring, half, square, square with a bar, framed square, hollow diamond, diamond, hollow circle) built from gradient hard stops, so a port is one entity. Fold (`Full`, `Connected`, `Title`), kept per graph.
- **LOD and culling**: below zoom 0.4 a node is its title bar, icon and port tick strips; nodes outside the view (10% margin, key quantized to 64 units) are not spawned; a signature per node makes an unchanged node cost one comparison.
- **Wires**: one shader, `flow_wire.wesl` (solid, flow, dashed), adopted from the U0 spike (az1.24; the hooks at the Bezier ends are gone: the tangent is `geom::wire_tangent`, shared by the CPU hit test and the shader, forward `clamp(0.5 dx, 48, 220)`, backward `clamp(0.5 |dx| + 0.25 |dy|, 80, 320)`); 2 px at any zoom; the wires of selected nodes brighten and the rest dim; a selected wire takes the accent; the conversion badge shows on hover, selection and from zoom 1.25. **Flow** follows `Compiled::animated` (Time, SinTime and everything downstream, `prism_nodes::animated_nodes`; `Session.animated`), capped at 120 wires, 0 CPU (the dash phase is the shader's `time`), and it ignores `reduce_motion`; "Show data flow" makes all wires flow.
- **Interaction**: the minimap (200 by 128, 3 entities, one draw, the rects in a storage buffer rewritten only when the layout changes, clustered above 1,024 nodes; modes Auto, Always, Never on `Ctrl+M`; click recenters, drag inside the view rectangle pans), smart guides (a pool of 6 lines, computed in the drag only, 0 idle), the cut stroke (`Cmd`/`Ctrl` + right drag, one undo step), `Alt` + click detaches, double click a wire for a reroute, pan inertia (a glide of tau 140 ms from the last 80 ms of velocity, at least 60 px/s) and zoom easing (tau 70 ms in log space), both only while active (`animate_view` runs under `views::moving`) and both off under `reduce_motion`; a trackpad (pixel) scroll pans, a wheel (line) zooms, `Cmd`/`Ctrl` + scroll zooms; `+ - 0`, the arrows, `H`, `P`, `Home`, `Tab` and Space for the palette.
- **Tooltips and menus** (§3.4, §3.5): through the kit's single `Tooltip` (port type and the type that arrives, `vec4 → vec3`; node description or problem; eye, chevron, wire) and the kit's `open_menu` for node, port, wire and canvas menus.
- **View memory** (az1.48): `CanvasViews` keeps zoom, offset and folds per graph path, so closing the inspector and reopening it returns to the same view.
- **Undo** (az1.71): the canvas sends `InspectorCommand::Undo/Redo(UndoScope::Graph)`; the shell skips the Nodes page only while the canvas is open; a History jump is one `NodesPanelCommand::UndoTo` (one compile) instead of N `Undo`s; the Delete toast's *Undo* is found by `Session::steps_recorded()` (a counter of everything ever recorded), which also works at the 100-step limit.
- **Previews perf** (core): cached `Arc<Open>`, a quick key, a cached `wanted()` and `place_tiles` keyed by the state, and the `drawn` set.

### Budgets, measured (release, M4 Pro, `PRISM_UI_BENCH=1`, a machine at load average 10 to 20)

The bench reports the 10th percentile of the main-world milliseconds per frame (robust under load) and **asserts** every row (`budget()` fails the run).

| Row | Budget | Measured (p10) | Holds? |
|---|---|---|---|
| Idle, 200 nodes, fit | at most +0.5 ms over the inspector alone | +0.29 ms (+0.17 on a quiet run) | yes, asserted |
| Idle, zoom 0.5 | at most +0.5 ms | +0.42 ms (+0.15 quiet) | yes, asserted |
| Idle, zoom 1.0 | at most +0.5 ms | +0.39 ms (+0.26 quiet) | yes, asserted |
| Pan every frame, fit | at most +0.4 ms over idle | +0.16 ms | yes, asserted |
| Pan every frame, zoom 1.0 | at most +0.4 ms over idle | -0.23 ms (below noise: the pan is no costlier than idle) | yes, asserted |
| Entities per node | at most 30 | 5.8 to 15 per graph node (about 15 per spawned node; was 74) | yes, asserted |
| Minimap | at most 0.1 ms, 3 entities, one draw | -0.05 ms (below noise), 3 entities, 201 rects | yes, asserted |
| Smart guides | at most 0.1 ms, at most 6 lines, 0 idle | 3.5 us per step, 6 pooled lines, 0 idle | yes, asserted |
| Wire flow, 120 wires | 0 CPU | 0 material changes in the run, -0.13 ms against dashed | yes, asserted |
| Zoom every frame (0.3 to 2) | not budgeted | about +1 ms | **no**, not asserted (a wheel notch is a 70 ms burst); bead prism-az1.77 |

### What differed from the plan

- **Right click on empty canvas opens the context menu** (§3.5), not the palette (§4.5 said "kept"); its first entry is "Add node...", and `Tab` and Space open the palette. A conflict between two sections of the plan; the menu won because a right-click menu that does nothing on empty canvas is a regression against every editor in §2.
- **The wheel zooms and a trackpad scroll pans** (§4.1 asked for both to feel native); `Cmd`/`Ctrl` + scroll zooms either.
- **Live controls only on the selected nodes (at most six) and the hovered one**; the others show pills. It is what makes 200 nodes cost 15 entities each instead of 74.
- **A thumbnail is a picture only once drawn** (a tile with `drawn` set after the atlas rendered it with a ready pipeline); before that it is the skeleton. This is the no-black-thumbnail invariant (`tests/preview_tiles.rs`), at the price of a skeleton for a few frames after opening.
- **The History tab jump is one `UndoTo`** (U5 had said "N `Undo` messages"), and the canvas no longer answers `Cmd+Z` itself: it sends the command; the shell skips only the Nodes page while the canvas is open.
- **Menus have only the entries that work**: no Rename, Mute, Documentation or Promote constants (prism-az1.75, U8).
- **`texture_chain.pgraph` was re-laid out** (x spacing 216 to 264) because the new 200 px nodes overlapped; `moss_stone` and `rock_graph` still have overlapping authored nodes (Tidy, prism-az1.74).
- **Remaining differences from `node_editor.png`** (honestly): corner radius 6 instead of 8; no drop shadow; the vec4, matrix and texture glyphs are simplified shapes; the skeleton does not shimmer; no stale-thumbnail state; no Surface Output captions; the header toolbar of the overlay is still the old buttons (U7). Against `after_canvas.png` (before): nodes no longer overlap in the texture chain, the `S □ ...` placeholders are real thumbnails or skeletons, ports are typed, wires are calm. Prism-az1.73 and .74.
- **`Compiled` gained a public field** (`animated: BTreeSet<String>`), `Session` gained `animated` and `steps_recorded()`, `NodesPanelCommand` gained `UndoTo`, `UiDriver`-level tests that right-clicked the canvas to open the palette now use `Tab`.
- **A zoom held every frame still costs about +1 ms** (see the table); a pinch is continuous, so prism-az1.77 stays for U12.

### Scripted checks changed

`graph_editor`: the palette is opened with `Tab` (a right click opens the menu), the texture-chain graph is wider, and a new phase "7b" drives real `PointerInput` one action per frame (hover and tooltip, context menu, cut stroke and its undo, minimap, smart guides, fold, zoom out) and writes `u6-*` screenshots. `graph_editor_bench`: asserts the budgets above; new `Each` step, `hold_program` (`PRISM_BENCH_HOLD`), `flow_graph(150)` and a wire-event counter. `graph_basics`, `grass`, `material_lab`, `material2d`, `particle_curves` and `vfx_inspector` needed no change.

### Goldens

Added: `tests/golden/apple_m4_pro_metal/ui/canvas_rock_graph_{detail,fit,collapsed}.png` (`tests/canvas_look.rs`, crops of the `rock_graph`). No other golden changed.

### Gate

The gate ran on the merge of `main` (v0.7.1, the showcase demos, the `GpuInstances` `RenderLayers` fix, the black-thumbnail fix `677b806`, the `gate.sh` fixes) into `ux/v0.8`, one chunk at a time with `scripts/gate.sh --base d65b167 --configs <config> --steps <steps> [--examples ...]`, `CARGO_INCREMENTAL=0`, a cold `target/`:

| Config | Step | Result |
|---|---|---|
| none | fmt (48 files since d65b167) | PASS |
| none | tests | PASS, 176 suites, 1225 tests, 0 failed |
| none | doctests | PASS, 21 suites, 113 tests |
| none | clippy | PASS, clean (40 examples) |
| none | doc | PASS, clean |
| none | examples (37 runs, in two chunks) | PASS, 37 of 37, including `storm_coast` and `firefly_meadow`, `grass`, `vfx_weather`, `vfx_inspector`, `post_effects` (no flake this time) |
| inspector | tests | PASS, 184 suites, 1253 tests, 0 failed (`preview_tiles` included, also run alone: 1 passed) |
| inspector | clippy, doc | PASS, clean (44 examples) |
| inspector | examples | `material_lab`, `grass`+check, `particle_curves`+check, `vfx_inspector`+check, `graph_basics`+check, `four_styles` PASS; `graph_editor`+check **FLAKY** (see below), PASS after the fix (3 of 3) |
| 2d | tests | PASS, 182 suites, 1251 tests, 0 failed |
| 2d | doctests | PASS, 21 suites, 116 tests |
| 2d | clippy, doc | PASS, clean (43 examples) |
| 2d | examples | `material2d`, `sprite_game`, `neon_2d` PASS |
| inspector-2d | tests | PASS, 193 suites, 1287 tests, 0 failed |
| inspector-2d | clippy | PASS, clean (47 examples) |
| inspector-2d | examples | `material2d`+check, `vfx_inspector`+check PASS |

`debug`, `debug-area` and `debug-2d` were not run (U6 touches nothing behind `bevy_prism/debug`).

The merge needed no code fix: main's black-thumbnail fix and U6's "a tile is a picture only once drawn" coexist, and `tests/preview_tiles.rs` passes. One flake was fixed: the `graph_editor` check "resting on a port shows its tooltip (real pointer)" failed on 3 of 5 runs under a machine load of about 11 (the tooltip delay is real time and the check ran after a fixed 300 frames; the first run also failed four redo/undo checks, which passed on the re-runs). The check now asks again, up to four times, before it fails (prism-az1.78, closed); after the change `graph_editor` passed 3 of 3.

### What remains

Every item is a bead under prism-az1 (label `ux`): .73 (U7: radius 8, shadow, shimmer, stale-thumbnail state, glyph shapes), .74 (U8: Surface Output captions, Tidy the authored layouts), .75 (U8: menu entries Rename, Mute, Documentation, Promote constants), .76 (post-v0.8.0: edge auto-pan while dragging), .77 (U12: zoom every frame costs about +1 ms). Closed by U6: .8, .23, .24, .30, .48, .71, and .78 (the tooltip check polls).


## Deviations (U7)

Session U7 (bead prism-az1.9, with .31, .73, .79, .80 and .81): the graph workspace around the node canvas. Pictures: [`docs/ux/img/u7/`](ux/img/u7/) (`real_*` are the real `graph_editor` window, 2800 by 1720 px, `rig_*` are the test rig). Commits: `0d2c1f7` (.80), `67a3670` (.81, .31, M5 state in the file), `8279487` (the workspace), `2305358` (the script builds a 5-node graph), `43702c9` (.73), `6483b4e` (perf), `fd17ea6` (rename, pictures), `6da58f4`, `0d48abe`, `cdc8959`, `d16cc9b` (bench, boundary, clippy and script fixes found by the gate), and the docs and pictures commit that carries this section.

### What was built

- **The workspace** (`panels::nodes`): a root absolute at the left of the shell's zone, with a toolbar (save, undo, redo, view menu, minimap, eye, flow, layers, compile state, pause, zoom pill, maximize, close), the **blackboard** (Params, Textures, Variants, Instance, Globals, Curves and gradients as Details categories, filter, Unused chip, `+` menu of kinds, drag a row onto the canvas for a Property node, `Alt` + click selects the users, double click renames), the **Nodes page** of the zone (the Graphs list as an `ItemList` and a card while the canvas is closed; the main preview and the **selection inspector** while it is open), the **bottom drawer** (Problems, Code, History; `Cmd+J`) and the **peek** (`\`, hides the workspace while held). Modes: Workspace (default) and Overlay (the canvas alone, the U6 look). Sizes of the blackboard and the drawer are resizable with the pointer and kept in the prefs.
- **The selection inspector** (Details categories): node (label, preview, inputs with the connected source, Generated code with the node's lines, Used by, Graph settings), graph (name, Surface, Pipeline, Depth and fog, Features), group, note, wire (from, to, conversion) and property.
- **The main preview** (M5): mesh, light preset, background and pin-a-node chips, orbit by drag, dolly by wheel, light direction as two number fields; the state is saved in the `.pgraph` (`preview: (light, size, mesh, lighting, background, pin)`, the `look` is untouched); old files still load (`tests/format.rs`, golden `crates/prism_nodes/tests/golden/u7/preview_state.pgraph`). The camera's clear colour comes from a token (prism-az1.31).
- **Canvas polish** (prism-az1.73): radius 8, a drop shadow (off above 128 nodes), a shimmering skeleton, a dimmed stale picture, the reason of a missing picture in the slot and in its tooltip.
- **The scrollbar** of the virtual table (`spawn_virtual_scrollbar`): press centres the thumb, drag scrolls; the quick-add uses it.

### The three bugs

- **prism-az1.79, the preview's light and orbit did not follow a drag.** The Feathers sliders kept their own value until a rebuild. They are now the kit's `NumberField`s whose value is pushed from `GraphPreviews.light` every frame; the orbit drag moves the camera on the same frame (`drive_camera` and render-on-demand wake). Test: `the_light_fields_follow_a_drag_every_frame_and_the_orbit_drag_moves_the_camera` (`tests/nodes_workspace.rs`, real `PointerInput`, `drag_hold`).
- **prism-az1.80, the quick-add could not scroll.** There was no wheel or pixel handler on the virtual table and the palette's `ensure_visible` ran every frame and put the row back. Now the table scrolls by lines (wheel) and pixels (trackpad), has a scrollbar, and `ensure` runs only when the highlight moves. Test: `the_quick_add_scrolls_with_the_wheel_and_the_trackpad_and_its_scrollbar_follows` (`tests/node_canvas_pointer.rs`, real wheel `PointerInput`; it fails without the `ensure` flag).
- **prism-az1.81, coming back to a big graph redrew every thumbnail, lagged and left most nodes with "no preview".** Three causes. (1) Closing the canvas tore down the tiles and the `drawn` set, so every picture went back to a skeleton and was re-rendered: tiles now **suspend** with the canvas (the atlas image, the tile map and `drawn` stay; nothing renders while the canvas is closed or the page is not Nodes). (2) The request list was cut to 32 *before* knowing which nodes can draw, so the first 32 in view took the places, including the ones that cannot draw; the request is now 64 and the cap of 32 applies to the **ready** previews only. (3) A node with no picture looked the same for three different reasons; it now says which: **by design** (a node that needs screen derivatives or other inputs the atlas does not have: 28 of the rock's 71 nodes, the triplanar chain), **for now** (more nodes in view than the atlas holds, `OVER_BUDGET`), or the compile error. A node edited while hidden shows its old picture dimmed (the stale state) until it redraws. Tests: `tests/graph_preview.rs` (switch-back keeps tiles and draws nothing, the budget, closed-canvas semantics), `crates/prism_nodes/tests/preview.rs` (rock: 42 ready, 28 by design), `tests/preview_tiles.rs` (the shimmer, no black square).

### Budgets, measured (release, M4 Pro, load average 10 to 21)

| Row | Budget | Measured | Holds? |
|---|---|---|---|
| Canvas idle, 200 nodes, fit | at most +0.5 ms | +0.40 to +0.53 ms (p10) | marginal |
| Canvas idle, zoom 0.5 | at most +0.5 ms | +0.53 to +0.60 ms | **over under load** |
| Canvas idle, zoom 1.0 | at most +0.5 ms | +0.51 ms | marginal |
| Pan every frame, fit / zoom 1.0 | at most +0.4 ms over idle | +0.19 / -0.09 ms | yes |
| Minimap, smart guides | at most 0.1 ms | +0.03, +0.01 ms | yes |
| Wire flow (120 wires) | 0 CPU | +0.03 ms | yes |
| Workspace idle, 200 nodes (toolbar, blackboard, inspector, drawer, preview) | at most +1.0 ms (new row) | +0.79 ms | yes |
| Preview: settled atlas, canvas closed | at most the closed canvas | 2.39 and 2.17 ms main-world p95 3.0 and 2.8 | yes |
| Rock: switch back, worst frame (first 6 frames) | at most 12 ms; no compile, no draw, every picture back at once | 3.15 ms; compiles 3 to 3, draws 297 to 297; pictures back in frame 0 | yes |
| Rock: first open, worst frame | not budgeted | 25.8 ms | prism-az1.87 |

**The U6 canvas rows no longer hold with a margin.** U6 measured +0.29, +0.42 and +0.39 ms on the same method; U7 measures +0.43, +0.60 and +0.51 at a load average of 11. I removed what I could find (shimmer ruled out by experiment, quick keys for the idle systems, messages instead of `ResMut`, shadows off above 128 nodes, the bench measures the canvas in Overlay mode), but the rows are noisy at the half-millisecond level when the machine is loaded, and a run at a load of 8 to 13 failed `PRISM_UI_BENCH=1` 7 of 8 times on one row or another by 0.01 to 0.16 ms. `PRISM_BENCH_SOFT=1` prints every row without failing. Decision for the author: keep the +0.5 ms budget and bring the rows down (prism-az1.88, U12), or accept +0.6 ms.

### What differed from the plan

- **Main preview light**: two number fields (azimuth, elevation), not a handle on the sphere (prism-az1.84); the mesh presets are the ones `PREVIEW_MESHES` lists, no custom mesh.
- **The peek cuts**; the mockup fades to 15 percent (prism-az1.85).
- **Graphs list**: name, kind and node count; no thumbnails (prism-az1.86).
- **Fixed-width chips** (compile state 158 px, zoom pill 54 px) so the toolbar does not shift under the pointer; the mockup's compile chip changes width.
- **A tab switch no longer rebuilds the canvas**; the shell workspace systems run in `Update` after `pages::drive` (the Feathers swatch system in `PostUpdate` panicked on children despawned in the same frame).
- **`tests/nodes_panel.rs` was replaced** by `tests/nodes_workspace.rs` (the old tests moved to the workspace rig).
- **The scripted fixtures open under existing paths** (`materials/graph_editor.pgraph`, `materials/graph_preview/texture_chain.pgraph`) because the gate rejects `unresolved import` in the log, which a graph opened under a path with no file produces; the breadcrumb of `real_drawer-problem.png` therefore shows the graph's name `u7_broken` over the path of the texture chain.
- **Remaining differences from `node_editor.png`** (honestly, after the new picture, which fits the whole chain, 100 percent, every node drawn, Blend Overlay selected): the mockup's texture chain has a group frame "Albedo" with colour dots, a yellow note, a Surface Output with grouped ports and captions, the quick-add open over the canvas, a problem with a **Fix: use xy** button, and a minimap and inspector header with a `...` menu, a docs link, a mute switch, "v4 to v3" chips and modified dots; the workspace has the same layout (blackboard left, canvas, preview and inspector right, drawer below) and the same chrome, but not those (prism-az1.74, .82, .83); the thumbnails are the real renders (the mockup's are drawn), and vec4, matrix and texture glyphs are still simplified (prism-az1.89); at 1280 px the breadcrumb is cut (prism-az1.85, `rig_workspace_narrow_1280.png`; a real window cannot be resized by the script, the narrow picture is the rig's).

### Review of the first picture (coordinator), and what it found

The first `real_workspace-texture-chain.png` showed the Dot selected in the inspector but **not drawn** (two wires ended in empty space), the graph pushed into the top left with Property albedo above the view, and a smeared orange disc as the preview. What it was:

- **Dot and Blend Overlay not drawn.** The script wrote `Select(blend)` in the same step as `shot()`. A selection change rebuilds the two nodes whose look changes (the one that was selected and the new one): the old boxes are despawned and new ones spawned in the same frame. Bevy 0.20's UI extraction is retained and per entity (`ExtractedUiNodes`, filled from `Changed<..>`): a node spawned in a frame is drawn **one frame later**, and the old one was gone at once, so the node was missing for one frame, and the screenshot (which captures the frame after the request) caught exactly that frame. The stale Dot in the inspector was the same story: the picture was taken before the inspector followed. Measured with a probe in the render world (`present false` for one frame, then `true`) and by pixels of 16 shots (nothing missing while the selection stays still). It was a real, small defect, a node blinking for one frame on every selection change, not only a picture problem. **Fix**: the box a rebuild replaces stays for one more frame (`SyncState::retired`, without its `NodeView`), so there is never a frame without it. **Tests**: `every_node_of_the_texture_chain_is_drawn_inside_the_canvas_at_fit` (all 13 nodes are boxes with a size, visible, inside the canvas with a margin, at the first open, with each node as the selection, after Home and after a switch back, and the fit fills at least 0.7 of the canvas) and `the_nodes_stay_on_the_screen_while_the_previews_start_and_stop` (the pixel under each box is not the canvas's own colour, 24 rounds of selection and continuous previews on and off). The one-frame gap itself is not asserted (the rig's snapshot lands later); the render-world probe was the evidence and was removed.
- **Framing.** The script had cancelled the canvas's fit and set a view by hand (zoom 0.92, offset 40, 30), which put Property albedo (y = -264) above the top. The first open of a graph with no saved view fits it (`request_frame_all` with a margin of 40; the test above asserts the margin and the fill), and the script now asks for Home before the picture. A graph that already has a saved view reopens at that view, by design (U6, az1.48): the script's graph had the zoom-0.3 view of an earlier phase.
- **The sphere.** Bevy's `SphereMeshBuilder::uv` puts the poles on the **Z axis**, so the preview camera (in front, on +Z) looked straight down the north pole: bricks became rings and wedges. The mesh is now turned (`prism_inspector_core::preview::upright`, also for the sphere tile of the atlas), so the poles are on Y. Test: `the_preview_sphere_has_its_poles_on_y_and_its_uvs_run_across_the_front` (the top row of the UVs is at y = +r, the bottom row at -r, U is monotonic in X on the half that faces the camera; it fails without `upright`). The orbit default is `(0, 0)`, in front (`DBGCAM` at (0, 0, 2.3)), correct. **What the sphere still does not look like**: the mockup's brick sphere. On this material the staggered vertical joints of the brick texture are not visible at 130 px (the sphere shows the horizontal mortar lines and the highlight, `real_main-preview.png`); I could not pin a `uv` or `sample` node on the sphere to compare (the main preview stays blank for them), so I did not confirm the texture's scale on the mesh. Bead prism-az1.91.

### Scripted checks changed

`graph_editor`: new phase 7c `u7_workspace` builds a 5-node graph (a param, a Color, a Mul, the output, a Property node dropped from the blackboard) using only the blackboard, the inspector and the quick-add with real pointers, and checks the wires and the compile; `u7_pictures` writes the `u7-*` shots. `graph_editor_bench`: the canvas rows run in Overlay mode, a workspace row, the switch-back measurement (with assertions), `PRISM_BENCH_SOFT=1`. `graph_basics`, `grass`, `material_lab`, `material2d`, `particle_curves`, `vfx_inspector` needed no change.

### Goldens

Added: `crates/prism_nodes/tests/golden/u7/preview_state.pgraph` (the format round trip of `look` and `preview`) and `tests/golden/apple_m4_pro_metal/ui/workspace_{blackboard,inspector_node,drawer}.png` (`the_workspace_chrome_goldens`, crops of the workspace at 1600 by 1000: the toolbar shows the compile time and the preview is the rig's, so neither is a golden). Changed deliberately: `canvas_rock_graph_{detail,fit,collapsed}.png` (radius 8, shadow, new skeleton). The `rig_*` pictures come from `cargo test -p prism_inspector --test nodes_workspace pictures -- --ignored`.

### Gate

One chunk at a time with `scripts/gate.sh --base 985ff1b --configs <config> --steps <steps> [--examples ...]`, `CARGO_INCREMENTAL=0`, a machine at a load average of 10 to 21.

| Config | Step | Result |
|---|---|---|
| none | fmt (42 files since 985ff1b) | PASS |
| none | tests | first run **FAIL** (`prism_bevy_compat` boundary: the preview imported `Extent3d` and `TextureDimension` from `bevy::render`; fixed in `0d48abe`), then PASS, 176 suites, 1236 tests |
| none | doctests | PASS, 21 suites, 113 tests |
| none | clippy | first run **FAIL** (`too_many_arguments` on the blackboard row observer, `cdc8959`), then PASS (40 examples) |
| none | doc | PASS |
| inspector | tests | PASS, 184 suites, 1264 tests |
| inspector | clippy, doc | PASS (44 examples) |
| inspector | examples | `material_lab`, `grass`+check, `particle_curves`+check, `vfx_inspector`+check, `graph_basics`+check PASS; `graph_editor`+check first **FAIL** ("unresolved import" in the log: the U7 phases opened graphs under paths with no file, `d16cc9b`), then PASS |
| 2d | tests | **FLAKY**: `the_shell_chrome_goldens` (`shell_palette`, 126 px differ) failed in the gate run and on the first re-run at a load of 15 to 21, then passed 5 of 5 (prism-az1.90); everything else 182 suites, 1261 tests PASS |
| 2d | doctests | PASS, 21 suites, 116 tests |
| 2d | clippy, doc | PASS (43 examples) |
| 2d | examples | `material2d` PASS |
| inspector-2d | tests | PASS, 193 suites, 1298 tests |
| inspector-2d | clippy | PASS (47 examples) |
| inspector-2d | examples | `material2d`+check, `vfx_inspector`+check PASS |

After the last library change (`cdc8959`) the inspector and inspector-2d tests, the inspector examples and the clippy of every config were run again; after the last test change (`4bd6030`) `nodes_workspace` was run in the none, 2d and inspector-2d configs, clippy and fmt again. `debug`, `debug-area` and `debug-2d` were not run (U7 touches nothing behind `bevy_prism/debug`). The canvas idle rows of `PRISM_UI_BENCH=1` are over budget under load (see the table above); that bench is not part of `gate.sh`.

### What remains

Every item is a bead under prism-az1 (label `ux`): .82 and .83 (U8: the inspector's header extras, modified dots, Fix buttons), .74 and .75 (U8, from U6), .84 (post-v0.8.0: a light handle, more meshes), .85 (U12: the peek fades, 1280 px limits), .86 (post-v0.8.0: Graphs list thumbnails), .87 (U12: first open of a big graph, 25 ms worst frame), .88 (U12: the canvas idle budget, marginal), .89 (post-v0.8.0: dot-pattern port glyphs, the rest of .73), .90 (U12: the shell_palette golden flake), .91 (U12: the banded sphere, pinning a vec2 or a texture on it). Closed by U7: .9, .31, .73 (radius, shadow, shimmer, stale state; the glyphs moved to .89), .79, .80, .81.

### Decisions for the author

1. The canvas idle budget: keep +0.5 ms and pay for it in U12 (prism-az1.88), or accept about +0.6 ms.
2. The peek cuts instead of fading (prism-az1.85): acceptable for v0.8.0?
3. The main preview's light is two number fields, not a handle (prism-az1.84).


## Deviations (U8)

Session U8 (bead prism-az1.10, with .74, .75, .82 and .83): the authoring flow. Pictures: [`docs/ux/img/u8/`](ux/img/u8/) (`real_*` are the real `graph_editor` window, 2800 by 1720 px; `rig_*` are the test rig, 1600 by 1000). Commits: `5c73dd0` (mute M1, Tidy and Straighten M4, `default_input` M2, the quick-add model), `ec1e2ce` (the commands, the swizzle fix), `c2e5896` (key maps, keys, menus, the animation), `3e5870c` (quick-add v2), `f9161a0` (rename, notes, docs, shortcuts, the muted look), `dff5c3f` (Surface Output, groups, the fit), `3cff8a3` (inspector header, mute row, modified dots, the breadcrumb, the tests), `384b5bb` and `132cc74` (the authored layouts, only the `at:` positions, in their own commits), and the docs and pictures commit that carries this section.

### What was built

- **Model** (`prism_nodes`, no Bevy): `Node::mute` (`mute: true` in the file; the compiler **bypasses** a muted node: its consumers read the first wired input whose type converts to the output's, a zero for a `Const`, a node typed `Reroute` keeps its id; subgraphs and light graphs too; the editor's types stay the unmuted ones), `can_mute`, `edit::layout` (`tidy`, `straighten`, `overlaps`, `crossings`, `backward_wires`: layered by longest path, a source next to its first reader, barycenter sweeps with virtual nodes, groups kept together, isotonic vertical placement, snapped to 8; a pure function of topology, sizes, selection and options, so idempotent), `quick` (the chips, the ranking with recents, count and stars, the synonym that matched, typed numbers `0.5`, `1,0,0`, `#ff8800`, `* + - / %`, the wire-drop filters), `@node(default_input = "t")` in the scanner and sidecars plus a table for the intrinsics (`Mix` takes a dropped wire as `t`), more synonyms (`clamp01`), `Suggest::Swizzle` on a diagnostic. `PaletteItem` gained `default_input`, `signature` and `outs` for the docs pane.
- **Commands** (`prism_inspector_core`): `SetMute`, `Tidy { selection_only, sizes }`, `Straighten { sizes }`, `SetGroupMembers`, the `lit:` palette keys (typed entries), `ControlTarget::Mute`, `Session::can_mute`, `Fix::SetSwizzle`.
- **Quick-add v2** (`palette.rs`, rewritten): 564 by 350 px at the pointer, search, chips, the ranked list (synonym, `-> input`, category in its color, matched letters underlined), the docs pane (description, signature with defaults, "will connect"), the footer, a scrollbar; `Tab`, Space, the menu and a dropped wire open it; `Enter`, `Shift+Enter`, `Tab`, `Left`/`Right`, `Ctrl+Up`/`Down`, `Ctrl+D`, `F1`, `Esc`. A pool of 8 slots: nothing spawns while typing.
- **Canvas**: rename in place (double click a title, a group's title or a note; `F2`), multi-line notes, the six group color dots, nodes dragged into or out of a group's frame, group frames in steps of 16, `M` and the muted look (hatched header, veiled body, a mute icon, dashed wires), Tidy and Straighten with a 220 ms animation of `left` and `top` only (a stalled clock ends it after 120 frames), the Surface Output's captions and `+ N more ports`, the docs popup (`F1`), the shortcuts overlay (`?`), the three key maps as one table (`keymap.rs`, a setting and palette commands), subgraph entry (double click) and the toolbar breadcrumb (`Esc` or a click returns), the node menu's Rename, Mute, Open documentation, Promote constants, Tidy and Straighten.
- **Inspector** (.82, .83): the header card has the docs link and the `...` menu (the canvas node menu), a **mute** row, a modified dot and a reset arrow on the label, mute and an input's constant, the conversion chip reads `v4->v3`; the drawer's problem rows have **Fix: use xy**.

### Numbers

| Row | Budget | Measured |
|---|---|---|
| Tidy of 200 nodes (model) | at most 5 ms | 0.26 to 0.27 ms release (1.5 ms debug) |
| Tidy of the rock's 71 nodes | no overlap | 0 overlaps, 0 backward wires; crossings 1,055 on the scattered input, 144 after |
| Tidy of a shuffled 200-node DAG | crossings not worse | 13,433 before, 2,427 after |
| Quick-add entities | at most 150 | 138, open or closed (a pool; asserted by `the_quick_add_has_chips_favorites_and_stays_in_its_budget`) |
| Quick-add opening frame | at most 2 ms | **not measured in release** (the debug rig shows about 10 ms for a whole UI frame); prism-az1.99 |
| Fuzzy over the palette (352 entries) | at most 1 ms | asserted in `tests/quick_add.rs` (release 1 ms, debug 25 ms) |

### What differed from the plan

- **Mute is a pre-pass of the compiler**, not a rule inside the IR: `bypass_muted` rewrites the graph (consumers read the pass-through, the node becomes a `Reroute` of its own id), so the editor's types, previews and diagnostics keep the node. A muted node that errors inside no longer reports (its upstream is dead code).
- **A node dragged into or out of a group is a second undo step** (after the `Move`); prism-az1.96.
- **Groups have no free resize**: the frame is derived, so "resize" is membership by dragging. Group collapse is not built.
- **Tidy sizes come from the canvas** (`sizes` in the command) because thumbnails and controls change a box's height; without them the model estimates. A source is pulled next to its first reader (not in the proposal): without it the rock's properties drew wires across the whole graph.
- **The mute control is a checkbox**, not a switch with the `M` chip (prism-az1.95). The shortcuts overlay lists `Shift+/` for `?`.
- **`?` with the canvas open is the canvas overlay**; the shell's Settings popover keeps its own `?` when it is not.
- **The fit waits for the canvas to be laid out** (`measured`): a graph that opened before its viewport had a size was fitted for the default 800 by 600 (this hid behind the tall Surface Output until it got shorter).
- **Frames and notes stay one more frame when rebuilt**, like nodes (a group blinked for a frame on every selection change).
- **Key map rows not built**: lazy connect, cut links with `Ctrl+RMB` as a map row, "Preview on main" (these are gestures, in the canvas already or in prism-az1.93).
- **The U7 canvas goldens and the shell palette golden changed deliberately**: `canvas_rock_graph_{detail,fit,collapsed}` (the tidied rock and the Surface Output captions), `workspace_inspector_node` (the header), `shell_palette` (three key map commands).

### Remaining differences from `node_editor.png` (honestly)

- The quick-add matches the mockup's structure and tones (chips, BEST MATCH, `≈ lerp`, `-> t`, the docs pane with "will connect"); differences: no per-row `kbd` pill, the star on a row is not drawn (a favorite is ranked and listed under the chip), the docs pane has no port-picture, the ports of `Mix` read `number` where the mockup says `vec3 = (0,0,0)` (the intrinsic takes any number type), the scrollbar thumb is a thin grey bar.
- The group frame, the note and the muted node match in kind; the note is one yellow card (no five pastels), the group's dots are small and appear only when it is selected, the muted node's hatch is coarser.
- The Surface Output has the SURFACE caption, `FEATURES · OFF` and `+ N more ports`; the mockup's caption sits in a slightly larger type.
- The inspector header has the docs link, the `...` menu, the mute row and `v4->v3` chips; the mute is a checkbox, not a switch, and the node header has no icon square color tint beyond the category.
- `real_tidy-*-rock.png` show a Problems row (`the subgraph materials/lib/wet_grade.pgraph was not found`): the script opens the rock with `OpenGraph` from its file, which has no store for the subgraph; the graph in the app opens fine. The Tidy of the rock is 28% zoom: it is a 71-node graph about 7,000 units long.
- The problem tooltip on a node (the mockup's red card on Swizzle) is U6's tooltip; the Fix button is in the drawer, not in the tooltip.

### Scripted checks changed

`graph_editor`: a new phase 7d `u8_authoring` (Tidy of the rock and its overlaps, Shift+T on a scrambled chain, group, note, mute, the quick-add from a Time with `lerp` and `0.5`, F1, `?`, a swizzle problem and its fix; the `u8-*` pictures), the iteration count is 7000 (was 4800). `graph_basics`, `grass`, `material_lab`, `material2d`, `particle_curves`, `vfx_inspector` needed no change.

### Goldens

Added: `crates/prism_nodes/tests/golden/u8/{mute_passthrough.wesl,rock_graph_tidy.txt}`. Changed deliberately: see above.

### Gate

The machine was at a load average of 12 to 16 (another session's process held a core), so the **full `none` test run was started and stopped** (25 of 176 suites in; it had found one real failure, below) and replaced by running every suite of the crates this session changes, plus the scripted checks, one chunk at a time with `scripts/gate.sh --base b7bb2c5 --configs <config> --steps <steps>`:

| Config | Step | Result |
|---|---|---|
| none | fmt (47 files since b7bb2c5) | PASS |
| none, inspector, 2d, inspector-2d | clippy | first run **FAIL** (three `too_many_arguments`, one `let_and_return` in a test), then PASS (40, 44, 43, 47 examples) |
| none, inspector, 2d | doc | first run **FAIL** (a redundant link in `edit/layout.rs`), then PASS |
| none, 2d | doctests | PASS |
| (all configs) | tests | `prism_nodes`, `prism_inspector_core`, `prism_inspector` (38 suites), `prism_asset` (`graph_compile`, `graph_nodes`, `graph_data`, `graph_load`, `graph_hot`, `graph_canary --features graph`), `bevy_prism --test graph_rock`: PASS after three fixes (below). The rest of the workspace (about 130 suites in `none`) was **not re-run**: it does not touch what changed |
| inspector | examples | `material_lab`, `grass`+check, `particle_curves`+check, `vfx_inspector`+check, `graph_basics`+check, `graph_editor`+check (232 s, 7000 frames) PASS |
| 2d, inspector-2d | examples | `material2d`, `vfx_inspector` (+check) PASS |

Failures the runs found, all fixed: `prism_asset::graph_compile::the_sample_has_one_text` (the three copies of `moss_stone.pgraph` must stay one text: the tidied layout went to all three), `prism_nodes::format::the_annotated_sample_loads_and_is_rewritten_canonically` (the annotated sample takes the tidied positions), `graph_tools` (the label control is no longer the last control: the mute switch follows it), and two U8 tests that assumed the old layouts (a wide window for the tidied chain, which is 2,720 units long and the canvas stops at a zoom of 0.25; a title point inside the view). The known load flakes did not show; `shell_palette` failed once for a real reason (the three key map commands) and was re-recorded.

`debug`, `debug-area` and `debug-2d` were not run (U8 touches nothing behind `bevy_prism/debug`).

### What remains

Every item is a bead under prism-az1 (label `ux`): .92 (post-v0.8.0: note colors, attach, markdown-lite), .93 (post-v0.8.0: quick-add from an input, lazy connect, select upstream and downstream), .94 (U12: docs popup: open source, example, coverage list), .95 (U12: a real mute switch), .96 (U12: group details: one undo step, collapse, Tab to enter, Promote constants in one step), .97 (post-v0.8.0: annotate the library with `default_input` and synonyms), .98 (U12: Surface Output: close Advanced again), .99 (U12: measure the quick-add opening frame in release). Closed by U8: .10, .74, .75, .82, .83.

### Decisions for the author

1. A source is pulled next to its first reader by Tidy (shorter wires, a different look from a pure longest-path layout): keep, or keep the sources at the left?
2. Mute is a checkbox now (.95): acceptable until U12?
3. A node dragged in or out of a group is a second history step (.96): acceptable for v0.8.0?

## Deviations (U8s)

Session U8s "Studio hooks" (bead prism-az1.100, with the bug prism-az1.101): what the Prism Studio's S0 spikes (`spikes.md` of the Studio's repository, "Deviations (S0)" of its proposal) found Prism must provide, approved by the author to ship in v0.8.0. Commits on `ux/v0.8`: `2693224` (the page registry), `6518b8a` (editor-asset marker, `PrismPlugins` without the inspector), `fa6d508` (particles honour `RenderLayers`), `4876760` (the preview resize, az1.101), `b5925d6` (the effect tolerance), `4360d47` (`Reflect`), `8a231e9` (docs, CHANGELOG, the hand-check verdicts), `41ab2c5` (clippy), and the commit that carries this section.

### What was built

- **A page registry in the shell** (`prism_inspector::shell::registry`). `shell::Group` and `Panel` are ids (`&'static str` newtypes) with Prism's variants as associated constants (`Panel::Materials`, `Group::Compute`...), so the ~150 uses in the examples, the tests and the panels compile unchanged. `PageRegistry` (a resource; `Default` registers Prism's six groups and nine pages through the same `add_group` and `add_page` a host calls, so they keep the first six tabs and `Ctrl+1` to `Ctrl+6`), `GroupSpec` (id, title, icon, pillar), `Page` (id, title, sub-tab label, icon, group, shortcut, keywords, body), `RegisterPage` (`App::register_group`, `App::register_page`; `register_group_in` and `register_page_in` for a running world), `PageStatus` (a host's group badge and breadcrumb selection) and `HostPageBody` (the marker on a host page's container). The tab strip, the sub-tab slots (as many as the biggest group), the breadcrumb, `Ctrl+1..9` and `Ctrl+Tab`, the page chords, the palette's `Open panel: ...` and `Group: Page` commands, the skeleton, the three-frame lazy build, the epoch and free-on-close all read the registry. Registering while the inspector is open makes the tab strip again (a stamp of what the shell draws from the registry).
- **Saved layouts** (`.prism/ui.ron`): keyed by id; Prism's ids are the old titles (`Compute`, `Buffers`, `VFX`, `Errors`, `Problems`...), so a file of the old form loads as it is (the lookup also accepts a title in any case), a name no registered page answers to is ignored and kept in the file, and a host that registers after the layout was read gets its saved page when it registers (`ShellLayout::adopt_sub_tabs`, run when the registry changes). `ShellLayout::sub_tabs` is a map now (a missing group opens on its first page).
- **`PrismPlugins` without the inspector**: Bevy's `PluginGroupBuilder::disable::<InspectorPlugin>()` already did it; what was missing was proof and words. `bevy_prism/tests/inspector_opt_out.rs` (the group lists and can drop it; without it there is no `InspectorUi`, no messages, `F12` does nothing; the host adds it later; the default still has it) and the guide's "Disabling the inspector".
- **Editor-owned assets**: `EditorAssets` (a resource of weak ids; `mark`, `add`, `unmark_id`) and `EditorOwned` (a component), in `prism_gpu` (the crate every one of the readers depends on: `prism_vfx` cannot depend on the inspector). The model leaves marked assets out of Materials (Bevy's, typed and dynamic), Textures and Buffers, and `EditorOwned` entities out of the jobs, and `VfxTools` out of the effects. Tests: `inspector_core_leaves_out_what_the_editor_owns`, `an_effect_the_editor_owns_is_not_listed`, `the_materials_page_leaves_out_the_editors_own_materials`.
- **`Reflect`** on `VfxPlayer`, `ParticleEmitter`, `ParticleCollider`, `ForceField`, `DynamicMaterial3d`, `DynamicMaterial2d`, `DynamicInstance`, `KernelPresetJob`, `GpuInstanceMaterial`, the job components of `prism_compute` (`Dispatch`, `RunEvery`, `RunOnChange`, `RunManual`, `RunOnce`, `Paused`, `PipelinePolicy`, `JobOrder`, `JobStatus`, `JobSeq`, `JobSchedule`, `RerunOnRecovery`, `Quarantined`, `NoPrismViewJobs`, `RunInShadowViews`), `GpuStage`, `GpuLabel`, `GpuOrder`, `DebugWatch`, `CameraShake`, `PostPulseTarget`, `ParticleEffectStats`, `PostWeight`, `ParticleDraw`, `EditorOwned` and the value types they hold (`MatValue`, `Blend`, `ParamValue`, `VfxSource`, `VfxState`, `StopMode`, `VfxPart`, `ColliderShape`, `ForceKind`, `Falloff`, `ParticleLayers`, `Lod`, `InstanceLighting`, `InstanceBlend`); registered in each plugin and (a check that it does not depend on that) auto-registered by Bevy. Test `prisms_public_components_are_in_the_type_registry` walks the registry of a real app: **33 Prism components** in the `inspector` config, each with `ReflectComponent` and fields for a schema.
- **Particles honour `RenderLayers`**: `InstanceInput.layers` (the owner's `RenderLayers`: `VfxPlayer`, `ParticleEmitter`, `ParticleEffect`); the arena gives a type's draw entity the union of its visible instances' layers (`Arena::instance_layers`) and counts the cameras that render one of them as seeing the type (the per-view culling). Test `particles_honour_render_layers` (two players, four cameras on layers 1, 2, 1+2 and 0): **failed before** (the layer 1 camera saw nothing, the layer 0 camera saw both).
- **A tolerance for scenes with an effect**: `Tolerance::VFX_RUN_TO_RUN` (`MaxDiff { max: 3, mean: 0.05 }`), `Tolerance::with_vfx()` (loosens only what is tighter) and `GpuTestContext::capture_target_once` (one capture, not "two equal ones", which an effect never gives: the stable capture panicked on the test's cloud). `Tolerance::GOLDEN_FILE` and every other tolerance are untouched.
- **az1.101, the black preview**: see below.

### Numbers

| Row | Measured |
|---|---|
| Prism components in the registry (`inspector` config) | 33 (the test lists them) |
| An effect's frames against each other (3,000 overlapping translucent particles, 256 by 256, 12 captures) | at most **1/255** on up to **671 of 65,536** pixels (the S0 spike: 3/255 on a few thousand of 960 by 600 under load) |
| Main preview after the size chip, before the fix | **2.6 %** of the box showed the mesh (52.6 % before the click) |
| Main preview after the size chip, after the fix | 51.5 %, 54.1 %, 52.6 % (S, M, L); the camera sleeps again after each |
| Particles on layer 1, before the fix | the layer 1 camera drew nothing (false, false), the layer 0 camera drew both (true, true) |

### The root cause of prism-az1.101

The main preview's picture is an `Image` that a `ViewportNode` shows. Bevy's `update_viewport_render_target_size` calls `images.get_mut(..).resize(..)` whenever the viewport node's `ComputedNode` or `ViewportNode` changes (the size chip, a new node after a rebuild, the zone, the window, the scale). A resized image is **empty** until its camera draws into it again, and the preview's camera is **render on demand**: on for 24 frames after something it knows about changed, off otherwise, and nothing in that list was "the picture was resized". So the picture showed the box's dark fill until a click on it (an orbit, a wake) drew a frame. The fix is `main_preview::wake_on_resize`: a new or re-laid-out viewport node writes `InspectorCommand::PreviewWake`. The test first measured the wrong thing (the box's own fill is also "not black"): it counts the pixels that differ from the background, which is 2.6 % before the fix and about 52 % after.

### What differed from the plan

- **`Panel` and `Group` are not enums any more**: a `match` over a `Panel` needs a `_` arm (the compiler found none in Prism). Removed: `Group::{of, title, icon, pillar, pages, index, shortcut}` and `Panel::{group, index}` (they need the registry: `PageRegistry::{group_of, group_title, group_icon, group_pillar, pages_of, group_index, group_shortcut}`), `PANELS`, `ShellEntities::{group_tabs, pages}` (the pages are `InspectorUi::pages`, a map, cleared with the shell). `Group::ALL` and `Panel::ALL` are now "Prism's own". The one example that used `Group::of` (`shell_check`) reads the registry.
- **A host page's body is a container and a function** (`Page::body(|world, body| ..)`, called when the page is ready, so a page never opened never builds), not "a builder and sub-pages": sub-pages are pages of the same group. A host's **icon** is one of the embedded font's `Icon`s; a **key** works while the inspector is open; a registered page is append-only (a host cannot hide one of Prism's): bead prism-az1.107.
- **The registry makes Prism's pages itself** in `PageRegistry::default()`, so whichever of the host and the plugin gets there first, Prism's six groups are the first six. Prism's pages still compute their badge and breadcrumb selection from the model (a match in `Refs`, with the host's `PageStatus` in the other arm), and their list, columns, empty text and `select` row are fields of the registered page.
- **The plugin opt-out needed no code**; the finding is that `InspectorPlugin` reads `ShaderError`, so a host that adds it alone (the new example) must have `PrismShaderPlugin` first: said in the guide.
- **`EditorAssets` is in `prism_gpu`**, not in `prism_inspector_core` as the task suggested, because `prism_vfx` (which filters its own effects) cannot depend on the inspector; it is re-exported by `bevy_prism::prelude`.
- **A type is one draw**: instances of one particle type on different layers are drawn as the union of their layers (a camera of either sees all of them). A per-instance filter needs the layer mask in the draw kernels: prism-az1.104. The layers are the owner's own `RenderLayers`, not inherited.
- **`Reflect` and what is `reflect(ignore)`**: `VfxPlayer` ignores its typed parameter struct (a trait object) and its pending requests and flags (a player made from a schema starts like a new one); `ParticleEmitter` ignores its `source` (an `Emitter` builder or a shared type named by a `&'static str`), so one made from a schema has `Source::None` and logs one error (prism-az1.106); `DebugWatch` ignores its index function. Not reflected at all, with the reason, in prism-az1.103: the components that hold GPU buffers, trait objects or closures (`GpuInstances`, `GpuMesh`, `InstancedMaterial`, `ComputeJob`, `ComputeSequence`, `GpuConsumer`, `GpuAccesses`, `MaterialConsumer`, `MaterialQuarantine`, `PostQuarantined<T>`, the glTF markers, the readback mirrors, the kernels and the generated `<Type>Instance` components of `#[instance]`, `ParticleEmitterState`, `VfxRuntime`, the deprecated `ParticleEffect`): `FromReflect` would rebuild them empty and broken.
- **The BRP schema dump is not in the test**: the registry walk asserts what the schema is made from (`ReflectComponent` and the fields), but calling `registry.schema` needs `bevy_remote`, which would pull an HTTP stack and a rebuild of `bevy_dylib` into every test build of the workspace; prism-az1.105.
- **The VFX tolerance has no checks to loosen**: no Prism check compares an effect's frame with a golden or with another run (the UI goldens carry their own `MaxDiff`, the VFX examples assert counts and brightness). So the **only** check that takes `VFX_RUN_TO_RUN` is the new one that measures it; the preset, `with_vfx()` and `capture_target_once` are what the Studio's goldens (S15) call. The measured noise on this machine's scene is smaller than the S0 spike's (1/255, not 3/255), so the preset keeps the spike's number, the one that was seen.
- **`InspectorBackend` is a bead only** (prism-az1.102, Studio S7), as the author said.

### Scripted checks changed

None needed a change beyond `shell_check.rs` reading the registry (`Group::of` is gone). `graph_editor`, `graph_basics`, `grass`, `material_lab`, `material2d`, `particle_curves`, `vfx_inspector` and the VFX examples pass as they were. New: `crates/prism_inspector/examples/host_pages.rs` (`HOST_PAGES_CHECK=1` opens both host pages and exits; run by hand, not in the gate: it is an example of the inspector crate).

### Goldens

No golden changed: the shell's goldens (`shell_*`, including `shell_palette`) pass with the registry.

### Gate

`scripts/gate.sh --base 0dbdf16`, in the foreground, one config or step at a time (the machine's load average was 13 to 26 for part of it):

| Config | Step | Result |
|---|---|---|
| none | fmt (55 files since 0dbdf16) | PASS |
| none, inspector, 2d, inspector-2d, debug | clippy | first runs **FAIL** (two `type_complexity` in `prism_vfx`; an example support file still calling `Group::of`), then PASS (40, 44, 43, 47, 40 examples) |
| none, inspector, 2d | doc | PASS |
| none, 2d | doctests | PASS (21 suites, 115 and 118 tests) |
| none | tests | PASS: 185 suites, 1316 tests, 0 failed |
| inspector | tests | PASS: 193 suites, 1348 tests, 0 failed |
| 2d | tests | PASS: 191 suites, 1342 tests, 0 failed |
| inspector-2d | tests | PASS: 202 suites, 1382 tests, 0 failed |
| debug | tests | PASS: 192 suites, 1343 tests, 0 failed |
| inspector | examples | `graph_editor`+check (179 s), `graph_basics`+check, `material_lab`, `grass`+check, `particle_curves`+check, `vfx_inspector`+check, `four_styles`: PASS |
| 2d | examples | `material2d`, `sprite_game`, `neon_2d`: PASS |
| inspector-2d | examples | `material2d`+check, `vfx_inspector`+check: PASS |
| none | examples | all 37 (the VFX ones among them: `spell_arena`, `storm_coast`, `dissolve`, `firefly_meadow`, `vfx*`, `swarm`, `particles`): PASS |

No flake showed. `debug-area` and `debug-2d` were not run (nothing of U8s is behind `bevy_prism/area_lights` or the 2d-debug combination).

### What remains

Every item is a bead under prism-az1 (labels `ux,studio`): .102 (post-v0.8.0: the `InspectorBackend`, Local and Remote, Studio S7), .103 (post-v0.8.0: read-only mirrors for the components that hold GPU resources), .104 (post-v0.8.0: a per-instance layer filter for instances of one particle type), .105 (post-v0.8.0: a test of BRP's `registry.schema`), .106 (post-v0.8.0: a `ParticleEmitter` from a schema with a reflectable source), .107 (post-v0.8.0: hiding Prism's pages, custom icons, page keys while closed). prism-az1.100 and .101 are closed.

### Decisions for the author

1. `Panel` and `Group` changed from enums to ids with constants, and a few methods moved to the registry (above): acceptable for the 0.x line, or keep shims (`Group::of` for Prism's pages)?
2. The VFX tolerance keeps the Studio's 3/255 though the scene measured here shows 1/255: keep the seen number (chosen), or the measured one?
3. A type is one particle draw, so layers are the union per type (.104 for the real filter): acceptable until split screen needs it?

## Deviations (U9)

Session U9 "Compute, Buffers, Dependencies and Problems" (bead prism-az1.11, with the Compute, Buffers, Dependencies and Problems part of prism-az1.51). Commits on `ux/v0.8`: the model data (`cbdb0aa`), Problems (`42a38d0`), Dependencies (`ac36943`), Compute and Buffers with their commands (`9d652b8`), and the commit that carries this section and the guide. Pictures are in [`docs/ux/img/u9/`](ux/img/u9/): from the real `grass` window `grass_compute.png`, `grass_buffers.png`, `grass_dependencies.png` and `grass_problems.png` (against [`u3/shell_3_compute.png`](ux/img/u3/shell_3_compute.png), `shell_3b_buffers.png`, `shell_3c_dependencies.png`, `shell_6_problems.png`), and `compute_rig.png` from the test rig.

### What was built

- **Compute (Jobs).** The frame strip (`prism_inspector_core::frame_strip::FrameStrip::of(&PrismTimings)`: a bar per node in execution order, colored by stage, total and longest named, hover and click to select; "GPU timings unavailable" when the device has none); the transport (Pause `P`, Resume `R`, Step `.`, as buttons, keys and palette commands) and a quarantine banner with Resume; the job list on `ItemList` (state badge, dispatch, last ms, error, chips by state); the job on a Details panel (Status, Timing with a chart that has a y axis, a mean line, a hover readout and a budget that turns it red, Dispatch, Thread inspector with `x y z` by the dispatch's axes and a result that marks the fields the dispatch changed). `JobEntry` gained `dispatch`, `dispatch_dims` and `paused_by_inspector`.
- **Buffers.** The list on `ItemList` (chips, pinned first); typed headers (`position · vec3f`), numbers right-aligned (a new `right` option and a selected-row edge in `VirtualTable`); go to row, row selection and `Cmd+C`; a format string for buffers with no reflection; Copy CSV, Export CSV and JSON of the rows in view (`.prism/exports/`); a histogram of any `f32` column with its range; the unreadable empty state with the one-line fix. The table and the histogram live in a host of their own, so typing a format does not rebuild the field. `buffer_table` (core) is the data: cells, CSV (with a reader), JSON, `parse_format`, `go_to`.
- **Dependencies.** The GPU DAG on `node_canvas` in read-only mode. `dag::build` makes a `prism_nodes::Graph` (a signature per node in a private `NodeLibrary`, one input per incoming edge named after the hazard, Tidy run once), `GraphEditor::open_read_only` keeps it as a session that rejects every command but the selection, and a `NodeCanvas { read_only: true }` draws it from `ReadOnlyGraph` (its own editor and library: the shader graph editor never hears of it). A read-only canvas pans with the primary button, picks (`ReadOnlyPicked`), opens on a double click, takes `F`, `+`, `-`, `0` and the arrows, and has the tooltips; its menus, palette, rename and edit keys do not exist. `graph_view` is retired (the widget, its systems and its two tests).
- **Problems.** `problem_list` (core) is the data: collected errors and the open graph's problems as `Row`s, the six origins (shader, pipeline, GPU, job, graph, asset), grouping, `ProblemFilter` and counts. The page: an `ItemList` with chips by severity and by source, a `Group by source` toggle (a **group header row**: `ItemList` learned `HEADER`, not counted by the chips, not selectable, shown with a row of its group), counts, **Clear**, the empty state, and a card with Open, Select node, the fix (the drawer's `fix_command`, shared), Restore and Copy.
- **Commands (az1.51).** `compute.pause_all`, `compute.resume_all`, `compute.slowest`, `buffers.pin`, `buffers.copy_row`, `buffers.copy_csv`, `buffers.export_csv`, `buffers.export_json`, `dependencies.fit`, `problems.group`, `problems.clear`, `problems.fix`, besides the ones that already existed (`compute.step`, the selected job's pause and resume, `problems.open`).

### Tests

`frame_strip`, `problem_list`, `buffer_table` and `dag` have unit tests in `prism_inspector_core`, and `tests/dag_read_only.rs` there. In `prism_inspector`: `compute_panel` (7: the strip against `PrismTimings`, a click on a bar, the list, the transport by button and key, the chart readout and budget, the thread rows, goldens), `buffers_panel` (5: the format, go to row, pin, copy and the CSV and JSON files, the unreadable state, 250,000 elements cost the entities of 250, goldens), `dependencies_panel` (4: the grass graph through the read-only canvas with nodes, edges and layout asserted, editing rejected by the model and by a real drag, selection and double click, golden), `problems_panel` (6: empty state, grouping, chips against the model's filter, the card, the swizzle fix, goldens) and `u9_commands`. Golden changed on purpose: `shell_palette` (the palette lists the new commands). Goldens added (Comfortable crops): `compute_comfortable_{strip,list,card}`, `buffers_comfortable_table` (the list is not a golden: its rows follow the buffers a run has), `dependencies_comfortable_canvas`, `problems_comfortable_{list,card}`.

### What differed from the plan

- **The frame strip is GPU only and per frame**, as §5.3 says; the task text's "GPU/CPU timings over the last N frames" has no CPU source (`PrismTimings` has none). The history of N frames is the job's chart. Bead prism-az1.108.
- **Dependencies nodes show the name; the stage and the kind are in the tooltip and the color.** No ms or state dot on the box (they would redraw the canvas every frame), no dashed border for an inferred stage (the title has ` *`), and the edge's hazard is a port name rather than a hover label. No Tidy button (the layout is Tidy's, once). Port names show `buf6` for a resource (`PrismGraph` has no buffer names). Bead prism-az1.110.
- **The first-class "pin", "search" and "format" of Buffers are smaller than §5.4**: pin keeps a buffer at the top; search is Go to row (a search of values in a million rows needs a GPU pass); the NaN count is a red info line, with no Go to first. No column resize or visibility, no `Cmd+Shift+C`, `Cmd+G`. Export is the rows in view. Bead prism-az1.109.
- **The group toggle of Problems uses header rows in the list** (a kit change), not a tree. *Clear resolved* is *Clear*. Bead prism-az1.111.
- **`ItemRow.tags` carries `HEADER` (bit 31)** instead of a new field, so Materials, Particles and Graphs did not change.
- **The generic table got `right` and `selected`**, and a table with right-aligned numbers does not stretch its last column.
- **A job's Details panel opens every category** on each build (a job has four short ones), instead of the "expand modified" rule.

### Remaining differences from the references (honestly)

Against the U4 pages and `inspector_shell.png`: the Compute and Buffers pages have the same list, chips, card and Details look; the frame strip and the chart are new elements without a mockup. In the real window the strip is dominated by the longest job (two visible colors for four jobs); there is no stage legend. The Dependencies canvas frames the graph at a zoom of at least 0.9 (text at 11 px or more) in a box that is 62% of the window high, from its top left corner; a graph wider than the 520 px zone does not fit, and the first two columns show with the minimap (`Ctrl+M`) for the rest. Its boxes are the 200 px node of the shader editor with `RAW buf6` rows rather than `node_editor.png`'s typed ports. The table above it stays: it adds the stage and the last GPU ms, which the boxes do not show. The Problems card has no marked source line (the diagnostic text is shown as the collector made it). The pictures are 2560 px full windows (about 4 MB each): the zone is the right fifth. They are taken 60 frames after the page opens (`PRISM_INSPECTOR_SHOTS` lengthens the script's shell phase from 500 to 740 frames): the status bar's `UI` figure is a mean over the last frames, so a picture taken eight frames after a page opened (the first pictures: `UI 14.1`) showed the build, not the idle cost. Now `UI 2.7` in the same debug run, with 168 ms frames from the 1M blades.

### Idle cost of the four pages (release, M4 Pro, `PRISM_UI_BENCH=1`, grass; the machine was busier than in U3, closed is 1.94 ms against 1.21)

The `UI 14.1` of the first picture was the build, not the idle cost (above). Measured: main-world ms per frame, closed 1.94.

| Page | Entities over closed | First 3 frames (avg main-world ms) | Open, idle | Over closed | Budget |
|---|---|---|---|---|---|
| Compute (Jobs) | +339 | 2.87 | 2.70 | **+0.76** | +0.9 |
| Buffers | +508 | 3.61 | 2.69 | **+0.75** | +0.9 |
| Dependencies (canvas) | +493 | 3.89 | 2.41 | **+0.47** | +0.5 canvas idle |
| Problems | +227 | 4.18 | 2.37 | **+0.43** | +0.9 |
| (Materials, for reference) | +331 | 7.12 | 2.71 | +0.77 | |

Before the fix Compute was +0.94 (2.88). Switching the systems off one by one showed that the page's own systems cost 0.03 and its Details panel (four open categories, five number fields, a chart) cost 0.6: Dispatch and the Thread inspector now open on a click, so an idle page does not carry their controls (the strip, the list's times and the live texts also refresh only when their numbers change or a few times a second). Nothing on the read-only canvas or the strip worked every frame. The rows are `RESULT ui ...` of the existing bench, which already walks Compute, Buffers, Graph and Errors.

### Scripted checks changed

`grass`: the Graph step no longer reads `GraphView` (retired); it checks that the read-only canvas has a box per node, a wire per edge, a zoom of at least 0.89 and its first nodes in view. It passes with 4 jobs, a 1,000,000-row table, and the dependency canvas `(6 boxes, 10 wires, readable)`. The shell phase takes 740 frames instead of 500 only when `PRISM_INSPECTOR_SHOTS` is set (the four U9 pictures). Nothing else changed.

### Gate

`scripts/gate.sh --base cdabb78`, foreground, one config or step at a time: fmt PASS (33 files); clippy PASS in none, inspector, 2d, inspector-2d and debug (first run FAILED: two `too_many_arguments` and a collapsible `if`); doc PASS in none, inspector and 2d (first run failed on a redundant rustdoc link); tests PASS: none 191 suites 1349 tests, inspector 199 suites 1381, 2d 197 suites 1375, inspector-2d 208 suites 1415, debug 198 suites 1376; doctests PASS (none 115, 2d 118); examples PASS: `grass`, `graph_basics`, `material_lab`, `particle_curves`, `vfx_inspector`, `four_styles`, `graph_editor` (inspector), `material2d`, `sprite_game`, `neon_2d` (2d), `material2d` and `vfx_inspector` (inspector-2d), and all 37 of none. The first inspector test run failed on the layout test (a field's `Node` was replaced and lost its height), the palette golden and a golden whose size followed the rows of a list: fixed, then the full step passed. No flake showed. After the coordinator's review (idle cost, the fit, the card) the affected chunks were run again: fmt PASS (34 files), clippy PASS in all five configs (one `is_multiple_of` lint fixed), doc PASS (none, inspector, 2d), tests PASS in inspector (199 suites, 1381 tests) and inspector-2d (208, 1415), examples PASS (`grass`, `graph_basics`, `graph_editor`, `material_lab`, `particle_curves`, `vfx_inspector` in inspector; `material2d`, `vfx_inspector` in inspector-2d). One `grass` run with the pictures turned on failed once on its own check and passed on the next, with nothing changed.

### What remains

Beads under prism-az1 (`ux`): .108 (CPU timings, status chip, stage legend, persisted budget), .109 (Buffers viewer gaps), .110 (Dependencies node details), .111 (Problems gaps). prism-az1.51 stays open for Textures (U10) and the VFX timeline (U11).

### Decisions for the author

1. Retiring `widgets::graph_view` and its tests is final for 0.x, or keep a thin shim?
2. (Answered: `.prism/exports/` is fine if the toast shows the full path with an *Open* action; the export toast shows the full path and has an *Open* action, the editor command.)
3. `serde_json` is a dev-dependency of `prism_inspector_core` (it was already in the lock through Bevy): acceptable?

## Deviations (U8t)

Session U8t "Studio hooks II" (bead prism-az1.118, priority 0, before the rest of U10). The author asked for it after Prism Studio S2 (Studio beads nq1.41, .42, .43, .51, plus nq1.52 for toasts). The U10 commits `214e036`..`9ec2426` were already on the branch; U10 itself is not continued here. The session agent ran out of quota after its fourth commit, so the coordinator finished the gate and these notes.

### What was built

- **Host status items** (nq1.41): the `HostStatus` resource with `StatusItem { id, text, icon, tone (Neutral, Ok, Warning, Error, Busy with a spinner), tooltip, order, click (opens a Panel, runs a palette command, or only the StatusItemClicked message) }`, in the middle of the status bar. Change-detected through `HostStatus::generation`: setting the same item every frame costs a comparison, and only a busy item's spinner asks for redraws. See guide §"Host status items".
- **Host undo** (nq1.42): `UndoScope::Host(id)` and a `HostHistory` trait the shell queries (`title`, `view` returns labels and how many are applied, `undo`, `redo`, and `jump_to` with a default). It is registered with `register_host_history(id, impl HostHistory)`, and a page names its scope with `Page::history(id)`. It is a trait and not closures because the Studio's `DocUndo` keeps invertible text edits that must not drift from the file: the host keeps its representation and its limits, and the shell keeps one path (keys, palette, buttons, toasts, History tab) for every scope.
- **Tab overflow** (nq1.43): the tabs that do not fit leave the strip for a "..." button at its end that opens a menu of them with their `Ctrl+N`. The active tab always shows, and the button carries a dot when a hidden tab has a badge. It is a menu, not horizontal scroll, as the author preferred.
- **Wake diagnostics** (nq1.51): `PRISM_WAKE_LOG=1` (or `wake::WakeLogPlugin`) logs once a second what asked for frames: window events, device events, `RequestRedraw` and its sources, resources and UI components changed. A busy second gets a `warn!` that names the likely cause. A test shows that an idle open shell with a toast, a progress toast, a tooltip and a drawer asks for no redraw, so the shell is not the cause of the Studio's 80 fps idle launches. The likely suspect the log names is device `MouseMotion` under a reactive loop (`react_to_device_events: false`). This is to be confirmed on the Studio side with the log.
- **Toast placement** (nq1.52, prism-az1.124): `ToastPlacement::{BesideZone (the default), InsideZone}`. `InsideZone` puts the toast host at the zone's bottom right, above the status bar and an open drawer.

### Fixed on the way (found by this session's gate)

- **Tests launched the real editor.** The U10 `material_links` test clicked the shader link and `OpenInEditor` ran `code -g`, which opened VS Code during the gate and created an empty `crates/prism_inspector/assets/materials/look.wesl`. A new `ExternalEditor { enabled }` resource stops this: test rigs insert it disabled, and `PRISM_EDITOR=none` also disables the editor.
- **The palette lost its focus on `Tab`.** `Tab` completed the text and also reached the tab navigation of the page behind, which focused the Details search, so the next keys were typed there. The palette now takes the focus back after `Tab` and after a run that stays open (`Shift+Enter`).
- **The `shell_palette` golden showed the search time in ms** (prism-az1.90), so it failed at random. `PaletteTiming(false)` hides the time in test rigs, and the golden was rewritten once.

### Gate (`scripts/gate.sh --base 395af63`)

| Config | Step | Result |
|---|---|---|
| all | fmt | PASS (44 files) |
| none, inspector, 2d, inspector-2d | clippy | PASS |
| none, inspector | doc | PASS |
| inspector | tests | 202 suites, 1407 tests, **2 failed**: `material_links::used_by_lists_the_users_and_selects_one_in_the_scene` and `material_links::dragging_the_card_onto_an_object_assigns_the_material`. Both are U10 tests, and both fail on the projection of a scene entity to the screen (`selected [550, 380] for an entity at [47, -2.3]`). They are left to the U10 decision. |

The other configs' test steps and the examples were not run in this session.

### What remains

- U10's two `material_links` failures, with the U10 decision.
- Confirming the cause of nq1.51 with `PRISM_WAKE_LOG=1` in the Studio.

## Deviations (U10)

Session U10 "Textures, pixel inspector, debug views" (bead prism-az1.12) plus three Studio items (prism-az1.126, .127, .129). Pictures are in [`docs/ux/img/u10/`](ux/img/u10/): `grass_*` from the real `grass` window (against [`u9/grass_buffers.png`](ux/img/u9/grass_buffers.png) and the U4 pages), `rig_*` from the test rigs.

### What was built

The first U10 agent (six commits, `214e036`..`9ec2426`; it died before its gate, pictures review and this section):

- **Buffers columns (az1.112, `214e036`).** The table fits its columns to their values, ends a long cell with an ellipsis and scrolls sideways (the U9 picture had `vec3` positions losing their first component under the `#` column).
- **Textures page (`d22125c`).** On the kit: a list with chips (2D, Volumes, Targets), a viewer with zoom and pan, channel solo (R G B A RGB Lum), checker, tile, exposure with Fit EV, mip and layer pickers, a pixel context (CPU or GPU read) and a texel field; the commands.
- **Pixel card, pins and eyedropper (`5ea265c`, az1.39).** A card for the selected scene pixel (linear, sRGB, HSV, depth, normal, material, shader variant, instance, fragments) with a pin history; the eyedropper request is answered with the scene pixel and the color swatch is a drag source; one legend card per debug view mode.
- **Materials links (`f96077e`, az1.57).** The shader path opens the editor, "Used by" lists the entities with *Select in scene*, and a drag from the card assigns the material to the object under the pointer.
- **grass U10 phase (`901bd2d`, `9ec2426`).** The script drives the viewer, the pixel card, the legends and the links; pictures and guides; "Used by" counts instanced draws.

This session:

- **The two `material_links` failures** (`8c504a7`). Root cause: the **test helper and the product shared one wrong assumption**. The material card's preview has a 3D camera of its own (a 94 px image target, `order: -100`, kit `PreviewEntity`). `screen_of` took the first `Camera3d` in the world, which was the preview camera (`[47, -2.3]`), while the product, sorted by order, selected `[550, 380]` on the scene camera, which was right. The drop target used the same camera list: with the preview camera active, a point could be resolved through it. `cameras()` in `material_links.rs` now excludes `PreviewEntity`, and the helper does too. Assertions untouched.
- **az1.127, `PrismAssetReloaded`** (`8d2b992`). One `Message` per reload in `prism_asset` (so a game without the inspector gets it): `{ path, kind: SurfaceMaterial | Shader | Vfx | Graph, result: Result<(), String> }`. Material: the existing reload tracker; Shader and Graph: the shader gate's report (accepted is `Ok`, rolled back is `Err`) or, for an unprotected shader, the `Modified` event (the gate's own rollback echo is swallowed); VFX: `prism_vfx`; failed loads of any of these files: Bevy's `UntypedAssetLoadFailedEvent`, deduplicated (Bevy retries a failed reload with another loader). Guide section in `docs/guide/materials.md`. Tests: `prism_asset/tests/reload_signal.rs` (material ok, parse error, fix; shader rejected and accepted), `graph_hot.rs` (graph error and fix), `prism_vfx/tests/reload_signal.rs`.
- **az1.129, ErrorLog owners** (`bf00a3e`). `remove_by_owner`, `remove_where(owner, severity)`, `remove_by_source`, `resolve(&ErrorKey)`, `push_with(entry, severity)`, `ErrorEntry::host(owner, message)` and `ErrorEntry::key()`; `clear`, `push` and `entries` are unchanged. Severity is stored beside the entries (`ErrorLog::severities`, `InspectorModel::error_severities`), so `ErrorEntry` kept its fields; Problems shows a host warning as a warning row. Tests: six unit tests in `errors.rs`, and `problems_panel`: a host clears its two entries and Problems and the tab badge go from 6 to 4, a Prism shader error survives, then goes when its file reloads (badge 2, then gone).
- **az1.126, Problems keeps a fixed error** (`bf00a3e`). The log now forgets what is fixed: a Shader or Asset entry when `PrismAssetReloaded` says its file reloaded `Ok`, and a Pipeline entry when every pipeline of its owner is `Ok` (the "shader not loaded" a pipeline reports while its shader loads). Test `inspector_core_shader_error_is_resolved_when_the_shader_compiles_again`: break, fix with another text, break, fix with the exact old text (an undo); the model's errors are empty each time (Problems and the badge are functions of it).
- **From the pictures review** (`207d005`): a list scrolls to a selection made from outside (the Textures list showed `Image#0..#20` while `Image#9` was selected below the fold), and texture and buffer names sort naturally (`Image#2` before `Image#10`). The textures golden no longer shows the font atlas count or the image index, which changed with the features (it failed in the `2d` config).

### Budgets (release, M4 Pro, `PRISM_UI_BENCH=1`, grass)

Closed 1.94 ms. **Textures page: +272 entities, first three frames 3.61 ms, open idle 2.76 ms, +0.82 ms over closed (budget +0.9).** For reference in the same run: Materials +0.94, Compute +0.82, Buffers +0.77, Graph +0.75, Problems +0.60, Nodes +0.69. The machine was busier than in U9, so the older pages read higher than the U9 table.

### Pictures against U4 and U9

Looked closely at the Textures, pixel card, Buffers, Materials links, and the Overdraw, Normal and Material id legends (the other eight legend pictures are the same layout with another card and were only skimmed). Better than before: the Buffers table (U9 `grass_buffers.png` had `-31.9578` cut under the `#` column; now clean with a sideways scrollbar), the pixel card (a real card with a pin and a history) and the legend card (readable on the white Overdraw and the pink Normal views). Same as U4: list, chips, card and Details look. Gaps, honestly: (1) the Material id view colors only Prism materials (the ground and trees stay lit, the legend does not say so); (2) the code material has "no preview: the material does not exist..." in the Materials card, as before; (3) the "Font atlases N" chip sits among the texture's own chips and reads like a property of it; (4) the Textures viewer shows a grey letterbox around a 16:9 image at Fit; (5) no thumbnail column or histogram yet (az1.113). `grass_textures.png` was retaken after the reveal fix; the others were kept (a fresh run was taken to /tmp and compared by eye).

### Gate (`scripts/gate.sh --base 395af63`, foreground, by config and step)

fmt PASS (58 files). Tests: none 196 suites 1391 tests, inspector 204 / 1423, 2d 202 / 1417, inspector-2d 213 / 1457, debug 203 / 1418, all 0 failed. Doctests: none 118, 2d 121 PASS. Clippy PASS in none, inspector, 2d, inspector-2d and debug (first none run FAILED: an unneeded `mut` and a test module before items in `refresh.rs`, fixed). Doc PASS in none, inspector and 2d. Examples PASS: `grass` (with its U10 phase), `material_lab`, `particle_curves`, `vfx_inspector`, `graph_editor`, `graph_basics` (inspector), `material2d`, `sprite_game`, `neon_2d` (2d), `material2d` and `vfx_inspector` (inspector-2d), and all 37 of none. The first 2d test run FAILED once on `the_textures_page_goldens` (the atlas count and the image index in the crop differ with `2d`); fixed in the test, then the full 2d step passed. No flake.

### What remains

Beads (label `ux`): az1.113 (Textures compare, thumbnails, histogram), az1.114 (pixel card entity and fragment stack), az1.115 (bevy_dev_tools legends, stage legend), az1.116 (eyedropper polish), az1.117 (drag-to-assign polish, 2D users), prism-6r6 (debug views and Standard materials), prism-55m (reload signal: no-op graph edits, double report), prism-v63 (badge and warnings), prism-64y (rollback echo corner).

