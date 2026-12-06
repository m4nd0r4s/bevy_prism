# Spike U0: fonts, icon font, popover, splitter, notes, wire shader, UI test harness and the UI baselines

Bevy 0.20.1 · Apple M4 Pro / Metal (macOS 15) · 2026-12-06 · bead prism-az1.2 · plan: [`ux-overhaul-proposal.md`](../ux-overhaul-proposal.md) §8.1, session U0

## Questions

(a) Do an icon font (a Lucide subset), Inter and JetBrains Mono render in `bevy_text` at the sizes of the type scale, at display scale 1 and 2, and what does the glyph atlas cost? (b) Is `bevy_ui_widgets::popover` enough for the one shared tooltip and for a context menu at the pointer? (c) Can a splitter be built from `PointerDrag` events, with resize cursors, and what does it cost to resize a column of about 1,500 entities? (d) Does a multi-line `EditableText` work under the node canvas's scale? (e) Can a wire shader flow with `GlobalsUniform` time at no CPU cost? (f) Is there a screenshot-golden and `UiDriver` harness to build U2's tests on? (g) What are the real baselines of §7.1?

## Verdicts

| | Verdict | In one line |
|---|---|---|
| **(a) Icon font, Inter, JetBrains Mono** | **GO-with-changes** | All 100 icons render (none blank, none tofu) at 12, 14, 16 and 24 px at scale 1 and 2; the weights of the variable Inter and the `tnum` feature work; the whole set is 101 KB. The changes: the glyph atlas is a **flat 1 MiB page per (face, size, weight)**, so the type scale must be a short list and a scale or density change must clear the atlases; icons need `LineHeight` 1.0 to be square. |
| **(b) `Popover` as tooltip and context menu** | **GO-with-changes** | Delay 500 ms then 150 ms, flip, stay in the window, hide on press, scroll and `Esc`, one shared entity (3 entities), a menu at the pointer that flips at the edges. The changes: the popover is positioned against its **parent**, so the tooltip hangs under a root-level **anchor node** that takes the target's box; "clamp" is a list of placements (no shifting); one observer per menu, not per entry. |
| **(c) Splitter** | **GO** | 4 px handle, `ColResize` kept for the whole drag, limits, double click resets. Resizing a column of 1,683 entities costs **+1.3 ms of main-world CPU per drag frame** (idle 1.1 ms, drag 2.45 ms); 6,183 entities cost +4.6 ms. |
| **(d) Multi-line notes under scale** | **GO** | Click on a line, type, Enter, Shift+arrows, double click and a drag across lines are all correct at canvas zoom 0.75, 1, 1.5 and 2 and at display scale 2; caret and selection draw in the right place. Needs `TabIndex` (focus on press) and `TextCursorStyle` (caret and selection are invisible without it). |
| **(e) Wire shader on `GlobalsUniform` time** | **GO** | Dashes travel along the Bezier. Over 60 frames: 0 asset events, `Assets<FlowWireMaterial>` untouched; 120 animated wires cost the same main-world CPU as none (0.93 to 0.99 ms against 0.89 to 1.05) and +0.1 to +0.15 ms of GPU frame time. |
| **(f) `UiDriver` and goldens** | **GO** | `click`, `double_click`, `right_click`, `drag`, `wheel`, `key`, `type_text`, `expect_text`, `snapshot` and crop goldens by `TestId`, on `prism_test`'s headless GPU context, in `prism_inspector/src/testing.rs` behind the `testing` feature. A golden compares with `max=0/255` across runs on this machine. |
| **(g) Baselines of §7.1** | **done, and one does not hold** | Every row with an existing baseline was re-measured (table below). **The canvas rows of G5 are stale**: with the thumbnails and inline controls of G6 and G7 the canvas costs **+2.4 ms idle and 74 entities per node** at 200 nodes, not +0.22 ms and 16. The inspector is also not free after its first close. |

No NO-GO. Three things change the plan before U1 and are listed in "What changes in the plan".

## How the spikes are built

- `scripts/fonts/build.sh` regenerates the three font files and the `Icon` enum (`crates/prism_inspector/src/fonts/`), pinned by version and SHA-256, byte-identical when run twice (`--check`).
- `prism_inspector::testing` (feature `testing`, turned on for this crate's own tests and examples by a dev-dependency on itself): `TestId`, `UiDriver`, and `testing::input` (the same synthetic input on a bare `World`, for the script of a windowed example). `prism_inspector::spikes` was the **spike code**: the popover, splitter, wire and timing fixtures, throwaway; **U2 removed it** (the popover and splitter are the kit's `Tooltip`, `ContextMenu` and `SplitView`; the wire material and shader live on as `widgets::flow_wire`; the examples and tests it served went with it: the code is in the history at commit `86ca536`).
- Tests (U2 renamed or removed some, see the note below): `tests/ui_driver.rs`, `ux_spike_text.rs` (a, d; now `text_fonts_notes.rs`), `ux_spike_popover.rs` (b) and `ux_spike_splitter.rs` (c) (replaced by `kit_popups.rs` and `kit_split.rs`), `ux_spike_wire.rs` (e; now `flow_wire.rs`); pictures go to `target/prism/ui/` (the ones below are copies in `docs/spikes/img/`).
- `examples/ux_spike.rs` (removed in U2; `style_gallery` is the hand-check now) had the four scenes to feel by hand (`docs/ux/hand-check.md`) and `PRISM_UI_BENCH=1` for the release numbers. The baselines are `PRISM_UI_BENCH=1` in `grass`, `vfx_inspector` and the G5 harness of `graph_editor` (`support/ui_bench.rs`, `support/graph_editor_bench.rs`).
- The machine was **busy**: another agent ran the gate meanwhile (load average 8 to 12 on 14 cores). Main-world CPU rows are the median of 3 to 4 runs and carry about ±0.3 ms; the G5 row "inspector alone" came out at 1.99 to 2.23 ms against G5's 1.92, so the comparison with the old numbers is fair. A tiling window manager gave every window 864 x 957 logical px, whatever the example asked for (this matters for how many thumbnails are in view in the G7 row).

## (a) Icon font, Inter and JetBrains Mono: GO-with-changes

### What was built

| File | Source | Size | Contents |
|---|---|---|---|
| `lucide-subset.ttf` | Lucide 1.88.0, ISC (and MIT for the icons derived from Feather) | 36 KB | the 100 icons of `scripts/fonts/icons.txt`, **re-mapped to U+E000 + line index** |
| `Inter-subset.ttf` | Inter 4.1, OFL | 46 KB | variable: `wght` 400 to 600, `opsz` fixed at 14, Latin plus the arrows, math signs and key glyphs of the shortcut pills; features `kern`, `tnum`, `zero`, `case` |
| `JetBrainsMono-subset.ttf` | JetBrains Mono 2.304, OFL | 19 KB | variable: `wght` 400 to 600, same characters; features `kern`, `zero` (no code ligatures) |

101 KB in all (the proposal estimated about 100 KB). Lucide's own code points shift whenever it adds an icon (they are alphabetical), so the subset does not keep them: the list `icons.txt` is append-only and the Nth line is U+E000 + N. Licenses are in `NOTICE` and next to the fonts. Statics were not used: Bevy's `TextFont::weight` "only supports variable weight fonts", and the variable Inter is smaller than three static weights (46 KB against 77 KB).

### Glyphs at four sizes and two display scales

Test `every_icon_renders_at_four_sizes_and_two_display_scales` draws every icon at 12, 14, 16 and 24 px, at scale 1 and at scale 2 (the UI rendered to an image at scale factor 1 with `UiScale(2)`), crops each cell and checks that it is neither blank nor equal to the reference "missing glyph" cell.

| Size | Cell (logical px) | Fewest lit pixels in any icon, scale 1 | scale 2 | Blank | Tofu |
|---|---|---|---|---|---|
| 12 px | 12 x 15 | 16 | 32 | 0 | 0 |
| 14 px | 14 x 17 | 20 | 72 | 0 | 0 |
| 16 px | 16 x 20 | 22 | 85 | 0 | 0 |
| 24 px | 24 x 29 | 32 | 130 | 0 | 0 |

![the 100 icons at 12, 14, 16 and 24 px, scale 1](img/ux_icons_dpr1.png)

At scale 2 (a crop of the 12 and 14 px rows, 1:1):

![icons at 12 and 14 px at scale 2](img/ux_icons_dpr2_crop.png)

Reading: the icons are crisp at 14 px and up and legible at 12 px at scale 1 (strokes are about 1 px: it is Lucide's 24 px drawing at half size, so keep 12 px for secondary glyphs). The cell is 1.25 em tall because a `Text` line is 1.2 em; **set `LineHeight::RelativeToFont(1.0)` on icons** (the glyph box is a square of 1 em with ascent 1000 and descent 0 in the font) so that a 16 px icon takes 16 px.

### Inter and JetBrains Mono

Test `inter_and_jetbrains_mono_at_the_type_scale_with_tabular_figures` draws the type scale of §3.8.3 (caption 11/400 to display 24/600) and columns of numbers.

![the type scale and numbers in the mono face, scale 1](img/ux_type_dpr1.png)

| Check | Result |
|---|---|
| Weight axis applied | Inter 13 px, one line: wght 400 is 371.0 px wide, 600 is 376.0 (and the rendering is visibly bolder in the picture) |
| Tabular figures, JetBrains Mono | `1111.111` and `8888.888` at 13 px: 63.0 and 63.0 (scale 2: 62.5 and 62.5) |
| Tabular figures, Inter | without a feature `1111.11` 35.0 px against `8888.88` 52.0 (proportional); with `FontFeatures` `tnum`: 55.0 and 55.0. So **numbers can use Inter with `tnum`** where a mono face is not wanted |

At 11 and 12 px at scale 1 the text is slightly heavy (UI text has hinting enabled by default); at scale 2 it is sharp:

![the type scale at scale 2, a crop](img/ux_type_dpr2_crop.png)

### Glyph atlas growth

`FontAtlasSet` keeps one atlas page per **(font, scaled size, variation, hinting, smoothing)** and each page is a 512 x 512 RGBA texture: **1 MiB whatever it holds**.

| Content | Pages | Glyphs | Memory |
|---|---|---|---|
| nothing | 0 | 0 | 0 |
| 100 icons at 12, 14, 16, 24 px (+ the 11 px mono labels) | 5 | 411 | 5 MiB (4 MiB for the icons), the same at scale 2 |
| the type scale: Inter 11/400, 12/400, 13/400, 13/500, 13/600, 15/600, 18/600, 24/600 and JetBrains Mono 12/400, 13/400, 13/500 | 11 | 267 | 11 MiB |

No page overflowed into a second one (the test asserts one page per key). Weight 500 and 600 of the variable font are **separate pages** (the variation hash is in the key). So the font cost of the design system is about one MiB per combination in use: the type scale plus four icon sizes is about 15 MiB, which is acceptable for a tool but not free; and a change of `UiScale`, density (body font 12, 13, 14) or window scale factor adds new pages without freeing the old ones (`FontAtlasSet::clear` exists; U1 should call it on such a change, and the scale should be a short list).

### Changes for U1

1. Wire `UiFontsPlugin` into the theme and replace FiraSans and FiraMono; keep the type scale to the combinations actually used (a list in the theme, a test that counts them).
2. Icons: `LineHeight::RelativeToFont(1.0)`, sizes 12, 14, 16, 24 only.
3. Clear the font atlases when `UiScale` or the density changes.
4. Numbers: JetBrains Mono for columns and code, Inter with `tnum` for a number inside a sentence or a label.

## (b) Popover as a tooltip and as a context menu: GO-with-changes

### What `Popover` does (read in the source, then measured)

`bevy_ui_widgets::popover::position_popover` (PostUpdate, after layout) places a node **relative to its parent entity**, picks the first of `Popover::positions` whose rectangle has the least area outside the window (inflated by `window_margin`), writes a `UiTransform` translation and patches `UiGlobalTransform` in the same frame, so there is no one-frame flash. It does not shift a popover back into the window: "clamp" is the choice among the listed placements.

That has three consequences for the design of §3.4 and §3.5:

1. **One shared tooltip needs an anchor.** A tooltip that is a child of its target would be clipped by an `Overflow` ancestor and scaled by the canvas's `UiTransform`. The spike hangs the tooltip under a root-level **anchor node** (absolute, 1 px at rest, `GlobalZIndex(300)`, `Pickable::IGNORE`) whose box is set to the hovered target's box (its four corners through `UiGlobalTransform`, divided by `ComputedNode::inverse_scale_factor`). The tooltip is the anchor's only child and is never reparented. A target inside a clipped, 1.5x scaled container gets its tooltip below the **scaled** box.
2. **Flip and clamp are a placement list**: for the tooltip, bottom then top, each with the `Center`, `Start` and `End` alignments (six entries, gap 6 px, `window_margin` 8). A 320 px tooltip over a control near the left edge picks `Start`; near the right edge, `End`. A control within 2 px of the window edge cannot honor the 8 px margin (the tooltip then sits flush with the control): inside the window, not inside the margin.
3. **A context menu is the same with a 1 px anchor at the pointer** (placements below-right, below-left, above-right, above-left, gap 0, margin 6), spawned on the secondary press and despawned on close; the menu appears 1 px below the pointer (the anchor's height).

### Measured (50 ms paced frames; `Time` advances by `ManualDuration`)

| Behavior | Result |
|---|---|
| First tooltip delay | shows 550 ms after the pointer starts moving onto the control (500 ms plus the pointer-to-hover frame and the two frames of the driver's move) |
| Follow-up within 1 s | 250 ms from the move (150 ms plus the same latency); after 1.2 s away it is 550 ms again |
| `Alt` held | 100 ms (the move's own two frames): no delay |
| Hide | on press, on scroll, on `Esc`; stays hidden until the pointer leaves; hidden when the pointer leaves |
| Placement | below and centered when it fits, `Start`-aligned when centered would leave the window; above for a control at the bottom (tooltip `y` 317 to 358, control `y` 364 to 392); in the window in every case; never overlaps its control |
| Width | at most 320 px (the text wraps to two lines) |
| Entities | **3** for the shared tooltip (anchor, bubble, label), 0 added or leaked over a full session of hovers |
| Context menu | opens with its top-left 1 px under the pointer; near the bottom-right corner it flips so that its bottom-right is at the pointer; `Esc` or an outside press (a scrim under it) closes it and does not click through; choosing an entry logs it and despawns the menu, at scale 1 and 2 |
| Menu entities | 11 UI entities for 4 entries (scrim, anchor, menu, 4 x (row + text)) **plus 13 observers** (3 per entry and one on the scrim) = 24, that is 5 per entry |

![the shared tooltip under its control](img/ux_tooltip.png)

![a tooltip above a control at the bottom edge](img/ux_tooltip_flipped.png)

![the context menu at the pointer](img/ux_context_menu.png)

![the menu near the corner, flipped](img/ux_context_menu_flipped.png)

### Changes for U2

1. `Tooltip` and `ContextMenu` use the anchor pattern; the placement lists above are the starting point. If the 8 px margin must hold at the very edge, a small system after `position_popover` can shift the translation: not needed so far.
2. **Observers are entities** (see (g)): one observer on the menu root with the entry found from the event's target, not three per entry.
3. Keyboard navigation of the menu (up, down, `Enter`) is not in the spike; `FeathersMenu` and `bevy_ui_widgets::menu` (`MenuFocusSystem`) have it, so build on them.
4. Dismissal reads `PointerInput` messages and `ButtonInput<KeyCode>` for `Esc` and `Alt`; it must run before the inspector's other key handlers.

## (c) Splitter: GO

The handle is a 4 px `Node` with `EntityCursor::System(ColResize)`, observers for `PointerDragStart` (read the zone's width, set `OverrideCursor`), `PointerDrag` (width = start + grow * distance / `UiScale`, clamped, written only when it changes), `PointerDragEnd` (clear the override) and a double click (reset to the default). `grow` is -1 for the inspector's right zone (the handle is the zone's left edge: dragging left widens it).

| Behavior (test `ux_spike_splitter`) | Result, scale 1 and 2 |
|---|---|
| Cursor | default away from the handle; `ColResize` on it (read from the `CursorIcon` the picking backend writes on the window); **kept while the pointer is far from the handle** during the drag; default again after the release |
| A click that does not move | changes nothing |
| Drag 100 px left | the zone goes 520 to 620; the handle follows the pointer to within 0.6 px |
| Limits (360 to 640) | clamped both ways |
| Double click | back to 520 |
| Entities | none spawned or despawned by resizing |

![the handle highlighted while it is dragged](img/ux_splitter_dragging.png)

### What resizing a column of about 1,500 entities costs

`examples/ux_spike.rs splitter`, release, `AutoNoVsync`, 240 frames per row, the pointer moved every frame through the real picking path (the zone went between 520 and 620 px, checked). The column is rows of five entities (the row, an icon, a label, a value, a swatch) in a zone of 520 px.

| Column | Entities (UI nodes) | Idle, main-world CPU | Dragging, width changes every frame | Cost of the drag |
|---|---|---|---|---|
| 300 rows | 1,683 (1,510) | 1.05 to 1.17 ms | 2.44 to 2.47 ms (p95 3.1 to 3.4) | **+1.3 ms per frame** |
| 1,200 rows | 6,183 (6,010) | 1.77 to 1.85 ms | 6.46 ms (p95 7.5) | +4.6 ms per frame |

About 0.8 microseconds per entity per frame: the whole tree is laid out again on each change. At the budget of 1,500 entities per panel a drag frame is +1.3 ms, well inside 16 ms; a panel of 6,000 would not be. The proposal's mitigations (collapsed means not spawned; apply to one `Node.width`) are what keeps this cheap.

### Findings that the spike paid for (U2 will meet them)

- **`Overflow::clip()` does not constrain layout; `Overflow::hidden()` does** ("clipping and influencing layout"). A zone with `clip()` and a tall column grew to the column's height (7,800 px), its handle with it, and the pointer never reached the handle on screen.
- **A root node's percentages resolve against nothing** (`width: percent(100)` on a root is content-sized): size the root with `vw(100)` and `vh(100)`.
- `PointerDrag::distance` is in the target's logical px, that is UI px times `UiScale`.

## (d) Multi-line `EditableText` under the canvas scale: GO

A sticky note (a header strip and an `EditableText { visible_lines: Some(4.0), allow_newlines: true }` in a `TextInput`) inside a node scaled by `UiTransform` (the way `node_canvas` scales its content). Test `a_multi_line_note_is_edited_under_the_canvas_scale` at zoom 0.75, 1, 1.5 and 2 (scale 1) and 1.5 at scale 2:

| Action | Result at every zoom |
|---|---|
| Height | `visible_lines: 4` gives a box 71 canvas px tall (4 lines of 15.75 plus 8 px of padding); it is 53, 71, 106 and 142 px on screen |
| Click at the start of line 2, type `X` | `Xsecond line...` (the click lands on the line it points at) |
| `Enter` | splits the line at the caret |
| `Shift+Right` three times | selects the right three characters; typing replaces them |
| Double click on a word | selects the word (`count == 2`) |
| Drag from line 1 to line 3 | selects across lines (28 characters, 3 lines) |

![a note at zoom 1.5 with a selection over three lines and the caret](img/ux_note_zoom1.5.png)

At scale 2 (a crop):

![the note at zoom 1.5, scale 2](img/ux_note_zoom1.5_dpr2_crop.png)

Notes: a text field is focused by a press **only if it has a `TabIndex`** (`PointerFocusPlugin`); the caret and the selection are drawn **only if the entity has a `TextCursorStyle`** (Feathers' own text input adds both); the text is a scaled bitmap under the canvas zoom as in G0 (soft above 2x at scale 1). IME was not tested (not required); scrolling of a note taller than `visible_lines` was not tested.

## (e) Wire shader with `GlobalsUniform` time and dashes along the Bezier: GO

`spikes/flow_wire.wesl`: the cubic Bezier of `wire.wesl` with the arc length of the nearest point (the 32-segment loop it already has also accumulates the length), and `fract((along - globals.time * speed) / period)` as the dash. Binding: `@group(0) @binding(1) var<uniform> globals: Globals` (`bevy_render::globals`), the group `bevy_ui_render` binds for every UI material. The material's uniform is written once, when the wire is spawned.

| Check (test `ux_spike_wire`, release example for the cost) | Result |
|---|---|
| Dashes move | 3 frames (150 ms at 60 px/s) apart, 716 of the long wire's 1,513 lit pixels differ |
| A static wire (flow off) | 0 pixels differ |
| CPU: material asset events in 60 frames | 0 (`Modified`, `Removed`, `Unused`) |
| CPU: `Assets<FlowWireMaterial>` | not touched (same change tick over 60 frames), 4 assets before and after |
| 120 animated wires, main-world CPU (2 runs) | 0.99 and 0.93 ms; no wires 1.05 and 0.89; 120 static wires 0.87 and 0.86 |
| 120 animated wires, GPU frame time (p50) | 2.26 and 2.27 ms against 2.20 and 2.11 for none (+0.06 to +0.16 ms); the wires are 240 px long |

![dashes on three wires and a solid static one](img/ux_wire_dashes.png)

The flow is **0 per-frame CPU**. Turning `reduce_motion` on or off rewrites the uniform of the animated wires once (not per frame). Dash pattern used: 12 px every 22 px at 60 px/s with the gaps at 16% alpha, on a 2 px wire; the picture shows that the pattern reads at that width.

## (f) Screenshot goldens and `UiDriver`: GO

`prism_inspector::testing` (feature `testing`): `UiDriver::new(name, UiConfig { size, dpr, frame }, |app| plugins)` builds, on `prism_test`'s windowless GPU context, a camera that renders the UI into an `Image` at scale factor 1 with `UiScale(dpr)`, a stage `Node`, and a fake `PrimaryWindow`. Pointer and keyboard are synthetic `PointerInput` and `KeyboardInput` messages; controls are found by `TestId`. Actions: `hover`, `move_to`, `click`, `click_at`, `double_click`, `right_click`, `drag`, `drag_by`, `drag_hold`, `press`, `release`, `wheel`, `key`, `key_with`, `type_text`, `focus`, `wait_frames`, `wait_until`; reading: `rect`, `text`, `expect_text`, `cursor`, `hovered`, `entity_count`; pictures: `screenshot` (waits until the image stops changing), `snapshot` (now, for animated UIs), `crop`, `save` and `golden(name, Crop, Tolerance)`. `testing::input::*` does the same on a bare `World` for a windowed example's script.

Findings that shaped it (G0 found the first two):

| Finding | What the driver does |
|---|---|
| Window screenshots are black on a locked screen; any target scale factor but 1 gives a black image | the UI renders to an image at scale factor 1, the display scale is `UiScale` |
| At 1 ms frames two clicks are a double click | `Time` advances 50 ms per frame (`TimeUpdateStrategy::ManualDuration`) **and** `PickingSettings::multi_click_interval` is zero: multi-click counting uses the **wall clock** (`Instant`), so pacing alone did not help; `double_click` opens the interval for its second click only (and forgets the earlier click first) |
| Keyboard input is routed through `PrimaryWindow` (`dispatch_focused_input`), and the cursor icon is written on a window entity | a `Window` and `PrimaryWindow` entity, without a native window |
| A press focuses a widget only if it has a `TabIndex` | tests give their fields one; U2's widgets must |
| Pointer coordinates are the target's logical px: UI px times `UiScale` | the driver speaks UI px; `node_rect` divides by `ComputedNode::inverse_scale_factor`, which includes `UiScale` |
| A settled-image capture never settles for an animated UI | `snapshot` |

The golden is a crop (`Crop::Id("toolbar", 4.0)`) compared with `MaxDiff { max: 12, mean: 0.15 }`; it uses `prism_test`'s machinery, so `PRISM_UPDATE_GOLDEN=1` rewrites it, the first run writes it, and a failure writes the actual image and the diff to `target/prism/golden/`. The same crop twice gave `max=0/255` (rendering on this machine is deterministic; the tolerance is for text antialiasing across machines). The goldens live at `tests/golden/<adapter>/ui/*.png` (here `apple_m4_pro_metal`), not `tests/golden/ui/` as §7.2 wrote: that is the layout `prism_test` already has, and it is what keeps a golden from failing on another GPU (it is created and skipped there). Two goldens of 2.9 KB and 6.9 KB.

![the golden of the driver test at scale 2](../../crates/prism_inspector/tests/golden/apple_m4_pro_metal/ui/driver_toolbar_dpr2.png)

## (g) Baselines of §7.1

Release, this M4 Pro, Metal, `AutoNoVsync`, 240 to 300 frames per row, `PRISM_UI_BENCH=1` (the rows come from `grass`, `vfx_inspector` and `graph_editor`; main-world CPU is `First` to `Last`; medians of 3 to 4 runs, ±0.3 ms). "n/a (new)" means no baseline exists: the target of §7.1 is an absolute number.

| Scenario | G-session baseline (§7.1 as written) | **Measured now** | Budget of §7.1 | Holds? |
|---|---|---|---|---|
| Inspector **closed**, never opened | collects errors only | **0 UI entities**, 0 `Node`s; 326 entities in `grass` (278 in `vfx_inspector`: the scene, resource entities, observers); main-world CPU 1.78 ms in `grass` (1.55 to 1.84 in `vfx_inspector`) | at most 12 UI entities, 0 ms | yes until the first open |
| Inspector **closed after use** (opened once) | not measured | the panels stay built and hidden: **1,274 `Node`s and +1,720 entities** in `grass` (1,925 and +3,066 in `vfx_inspector`); main-world **+0.2 ms** in `grass` (2.0 against 1.78), **+0.6 ms** in `vfx_inspector` (2.4 against 1.76) | same budget as closed | **no**: "closed means free" holds only before the first open |
| Inspector open, idle, any panel, entities | 1,927 with the Nodes panel (G5) | `grass` (entities over never opened / UI nodes): Materials +1,433 / 1,015, Compute +1,432 / 1,014, Buffers +1,716 / 1,279, Textures, Graph, Errors +1,715 / 1,279, Nodes +1,720 / 1,283; `vfx_inspector`: **Particles +3,075 / 1,944, VFX +3,057 / 1,926**; `graph_editor` Nodes tab: 1,995 in all (872 UI nodes, **507 of them observers**). The panels are built lazily at their first visit | at most 1,500 | **no**: 1,433 to 1,720 for the debug panels, 3,075 for the VFX ones |
| Inspector open, idle, main-world CPU over closed | +0.7 to +0.9 ms in `grass` (guide §1) | `grass`: Materials +0.5, Compute +0.6, Buffers +0.6, Textures +0.4, Graph +0.6, Errors +0.6, Nodes +0.7 ms (1.78 closed); `vfx_inspector`: Particles +1.2, VFX +1.4 ms (1.76 closed) | at most +0.9 ms | yes for the debug panels, no for the VFX ones |
| Canvas, 200 nodes, nothing changing | **+0.22 ms**, about 16 entities per node with wires (G5) | **+2.4 ms** (4.65 against 2.22 with the graph open and the canvas closed; zoom 1.0: +2.6, zoom 0.5: +3.3); **74 entities per node**: the canvas adds 14,811 entities for 201 boxes and their wires: 8,201 UI nodes (41 per node), **6,607 observers (33 per node)**, 1,534 `Text`, 385 `EditableText`, 772 `ImageNode` | at most +0.35 ms, at most 19 entities per node | **no, and the baseline was already stale** |
| Canvas, panning or zooming every frame | +0.31 ms (G5) | panning +2.2 ms (4.45), zooming +2.7 ms (4.89) over the closed canvas | at most +0.4 ms | **no** (same cause) |
| Minimap, 200 nodes | none | n/a (new) | at most 0.1 ms, 3 entities | |
| Smart guides while dragging | none | n/a (new) | at most 0.1 ms, 0 idle | |
| Wire flow animation | none | n/a (new): the spike shows **0 CPU** for 120 animated wires, +0.1 ms GPU | 0 CPU, 120 wires | spike: yes |
| Tidy of 200 nodes (model) | none | n/a (new) | at most 5 ms | |
| `NumberField` | about 14 UI nodes, 29 entities with a text input (G0) | `controls::number` (the `FeathersNumberInput` the panels use): **22 entities, 7 UI nodes** each (over 100) | at most 16 entities; `PropertyRow` at most 24 | **no**: 22 today |
| `Category` | none | n/a (new) | collapsed: header only (at most 6 entities) | |
| Tooltip | none | n/a (new): the spike's shared tree is **3 entities**, hidden `Display::None` | one tree, at most 8 entities, 0 cost hidden | spike: yes |
| Context menu | none | n/a (new): the spike's menu is 11 entities plus 13 observers for 4 entries | at most 8 entities per entry | spike: yes (5 per entry: a row, a text and 3 observers) |
| Toast | the overlay (at most 5) | 5 toasts = **21 entities (4.2 each)**, 16 UI nodes | at most 10 each, 3 visible | yes |
| Command palette or quick-add open | the node palette (virtual, 14 rows) | 63 entities in its tree (built once with the canvas, hidden until opened; the list shows 10 rows); opening it adds no cost over the canvas's own idle (4.3 ms while open against 4.8); the opening frame is 3.3 to 5.7 ms in all in three runs, canvas included. **`edit::search` over its 348 entries: 123 to 137 us (0.71 to 0.79 ms scaled to 2,000 entries)** | 150 entities, first frame at most 2 ms, fuzzy at most 1 ms for 2,000 entries | fuzzy: yes (0.8 ms, tight); entities: yes |
| Panel switch | none | first open of the inspector (Materials, 1.4k entities): **12 ms in one frame** (main-world max 11.9 and 12.7); `vfx_inspector` Particles (3k entities): **23.6 ms in one frame**; the first visit of Compute 6.1 to 6.5 ms; every other first visit at most 3.7 ms; a revisit costs nothing | at most 1 frame to build 300 entities, 3 frames above | **no**: a half-built panel is not shown, but a single frame takes 12 to 24 ms |
| Details panel with 60 visible rows | none | n/a (new) | at most +0.4 ms | |
| Thumbnails atlas (G7) | about 0.05 ms for 32 tiles; an active atlas camera about 0.5 ms | 11 tiles in view (the window was 864 px wide): settled **+0.1 ms** over previews off (2.70 against 2.59, 3.81 in a noisy run), drawn every frame **+0.4 ms** (3.10 against 2.59; 2.97 against 2.70); 1 pipeline per structural edit (text changes 1, compiles 1; one edit makes it 2); frame time p50 +1.1 ms while drawing | unchanged | yes |
| Main preview (new, 240 px) | the 180 px material sphere, camera inactive when hidden | the **180 px sphere**: Materials panel open against Compute open: main-world 2.27 against 2.42 ms (no extra CPU), frame p50 8.13 against 7.88 (within noise, at most +0.25 ms); +1 entity over another panel | render on demand, at most 0.4 ms GPU when active | n/a (new) for the 240 px |

How to reproduce:

```sh
# closed, each panel, number input, toasts (grass: the six debug panels and Nodes)
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_UI_BENCH=1 \
  cargo run --release -p bevy_prism --example grass --features inspector
# Particles and VFX
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_UI_BENCH=1 \
  cargo run --release -p bevy_prism --example vfx_inspector --features inspector
# the canvas (G5 harness), the palette and the matcher
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_UI_BENCH=1 PRISM_INSPECTOR=Nodes \
  cargo run --release -p bevy_prism --example graph_editor --features inspector
# the thumbnails (G7), a large window
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_PREVIEW_BENCH=1 PRISM_INSPECTOR=Nodes \
  cargo run --release -p bevy_prism --example graph_editor --features inspector
# the spikes: the splitter and the wires (the `ux_spike` example was removed in U2: check out
# commit 86ca536 to reproduce these two rows)
PRISM_UI_BENCH=1 cargo run --release -p prism_inspector --example ux_spike -- splitter
PRISM_UI_BENCH=1 cargo run --release -p prism_inspector --example ux_spike -- wire
```

### Why the canvas row is not G5's

G5 measured a graph of 200 `Mix` nodes with the inspector alone at 1,927 entities and the canvas at 5,313 (16 per node, +0.22 ms). The same graph and harness now give 1,995 and 16,806: the inspector alone is the same (1.99 to 2.23 ms against 1.92), so the machine is comparable, and the canvas grew 4.4 times in entities and 11 times in idle CPU. What was added after G5 is visible in the breakdown: per-node thumbnails and their buttons (772 `ImageNode`s, 4 per node), inline controls for unwired inputs (385 `EditableText`: two number inputs per node at 22 entities each), and Feathers' observers on every widget (**7,114 observers, 42% of all entities and 45% of the canvas's**). Nothing in U6's restyling (§4.2) reduces that by itself: the proposal's nodes still show inline fields for unwired inputs and a thumbnail. The budget of +0.35 ms and 19 entities per node cannot be met without a different structure, so U6 starts by choosing one (see below).

## What changes in the plan

No NO-GO; three changes before U1 (each is a bead):

1. **Re-base the canvas budget (U6, with the author).** The baseline is +2.4 ms idle and 74 entities per node. Options for U6: (a) a `NumberField` at 16 entities and a thumbnail that is a draw, not four entities; (b) **one observer per widget kind, not per instance** (33 observers per node is the largest single block); (c) cull the content of nodes outside the viewport (G0 said this would matter only if big graphs did: it does, at 200 nodes); (d) accept a higher budget. The author decides the number; until then U6's gate asserts "no worse than the baseline" (+10%), not the old target.
2. **"Closed means free" (U3).** After the first open the panels stay built: 1.3k to 1.9k UI entities and +0.2 to +0.5 ms. The shell must despawn the panels on close (or the rows of `Display::None` subtrees must be skipped by every system), and build panels lazily in at most a few frames (the first open takes 12 to 24 ms in one frame today).
3. **Entities are observers (U2).** The widget kit's entity budget (`NumberField` at most 16, `PropertyRow` at most 24) is only reachable if widgets share observers; today a `FeathersNumberInput` is 22 entities and half of every panel is observers. `Tooltip` and `ContextMenu` follow the same rule.

## What is reusable

- `scripts/fonts/` (the three fonts and the `Icon` enum), `fonts::UiFonts` and `UiFontsPlugin`: U1 wires them.
- `testing.rs` (`UiDriver`, `TestId`, `input`): U2 grows it (`TestId` on every widget, keys, drag with modifiers); `tests/ui_driver.rs` is the template of a kit test.
- `spikes/` is throwaway except the lessons above: the anchor pattern and the placement lists (popover.rs), the splitter's drag arithmetic and cursor override (splitter.rs), the wire shader (`flow_wire.wesl`, a drop-in for `wire.wesl` with a flow uniform), `bench.rs` (rows in the G5 format).
- `PRISM_UI_BENCH=1` (`support/ui_bench.rs`, `graph_editor_bench.rs`) is the harness the §7.1 assertions of U1 to U12 run on.
- `examples/ux_spike.rs` was the hand-check of `docs/ux/hand-check.md`, U0 section; U2 replaced it with the `style_gallery` window (section "U2" of that file).
