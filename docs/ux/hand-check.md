# Hand check: the author's real-mouse and trackpad checklist

Scripted pointers (`PointerInput`, `UiDriver`) prove that the path works; they cannot prove that it **feels** right. This is the list the author runs by hand, with a real mouse **and** a trackpad, at four checkpoints of the UX overhaul (`docs/ux-overhaul-proposal.md` §7.2 "Hand check", §10 question 16): **end of U6, end of U8, end of U11, end of U12**. An item that fails becomes a bead (`bd create --parent=prism-az1 ... --labels=ux`), and the verdict line is where you write why.

How to use it:

1. Build in release (`--release`): feel is a release property. The first build of an example takes a few minutes.
2. Run the command of the item. Every command is run from the repository root (the worktree you are checking).
3. Do what the item says, compare with "Pass looks like", tick one box and write a note. "Fail" needs a note.
4. Items marked *(available from Un)* do not exist before that session; skip them at earlier checkpoints.
5. The screen must not be locked (windowed screenshots are black when it is; the checks here are all live).

Verdict key: **pass** (feels right), **meh** (works, feels off: write what), **fail** (broken or wrong).

Shortcuts used below: `F12` toggles the inspector; `Cmd` is the macOS command key (`Ctrl` elsewhere).

---

## U2 (available now): the widget kit

The `style_gallery` window shows every primitive of `widgets::kit` in every state, three times (Compact, Comfortable, Spacious), then a live split view with a note. (The U0 spike scenes, `examples/ux_spike.rs`, were removed in U2: the splitter, the tooltip, the context menu and the notes are the real widgets now; the wire flow comes back with U6, `flow_wire.wesl`.)

```sh
cargo run --release -p prism_inspector --example style_gallery
```

`D` cycles the density, `S` the UI scale, `M` reduced motion, `T` fires a toast of each severity, `F9` is the UI debug overlay. Do each item at Comfortable and again at Compact or Spacious once.

### 2.1 Scrubbing a number

Do: drag across the fields of the first card slowly and fast, then again holding `Shift`, `Alt` and `Cmd`; click a field without moving and type `2*pi`, `1/3`, `90deg`, `50%`, `0.5 + prev`, then `Enter`; press `Up` and `Down` in the text; press `Esc` after typing; hover a field and press `Backspace`, then `Cmd+C` over one and `Cmd+V` over another; hold `Cmd` and use the wheel over a field. Do it with the trackpad too (drag with a click held).

Pass looks like: the value follows the pointer 1:1 at four pixels per step, a tenth of that with `Shift`, ten times with `Alt`, snapped to the step with `Cmd`; the readout above the field says how far you have moved; a click without moving opens the text with the value selected; an invalid expression keeps the text and says why in red; `Esc` restores. **Known gap:** the pointer does not hide and wrap at the screen edge (prism-az1.41): note how limiting the edge is.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 2.2 Tooltips and context menus

Do: rest the pointer on a row label in the Details card (a doc tooltip), then on the next one quickly, then slowly; hold `Alt` while moving onto one; press and scroll while one shows. Right click any row: choose *Reset to default*, then right click again and click outside, again and press `Esc`; right click near the right and bottom edges. Tab to a field and press `Shift+F10`; use the arrows, `Enter`, `Right` and `Left` in the menu. Open a dropdown (`render path`) and type in its search.

Pass looks like: the first tooltip after about half a second, the next after a quarter of a second, instantly with `Alt`; it never covers its field, flips above at the bottom edge and stays in the window; a press, a scroll or `Esc` hides it. The menu opens at the pointer (corner under the arrow), flips at the edges, highlights the row under the pointer or the one the keys reach, closes on a choice, an outside click or `Esc`, and focus returns to the field.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 2.3 Split view and the note

Do: move the pointer over the 4 px edge in the last card and drag left and right, slowly and fast, with the pointer wandering above and below; double click the edge; focus it with `Tab` and use the arrows (`Shift` for 32 px), `Home`, `End`, `Enter`. Click into the note, type, press `Enter`, select with `Shift` + arrows, double click a word, drag across lines.

Pass looks like: the cursor is a column-resize arrow on the edge and **stays** one for the whole drag; the pane follows the pointer with no lag; it stops at 120 and 480 px; a double click puts it back at 260. The note shows the caret where you clicked and the selection matches the text.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 2.4 Toasts, categories and the Details panel

Do: press `T` repeatedly. Click a toast's action and its close button; wait for the info and success toasts to go. In the Details card: click the category headers, `Alt`+click one, press `/` over the panel, type in the search, click the filter chips, star a row from its menu, press `Shift`+click on a reset arrow.

Pass looks like: at most three toasts, the errors stay and count up (`×3`), the others leave after 4 and 8 s; categories open and close without a jump; `/` focuses the search; the favorites section appears at the top.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

---

## U3 (available now): the shell

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=1 \
  cargo run --release -p bevy_prism --example grass --features inspector
```

### 3.0.1 The zone, the tabs and the status bar

Do: drag the left edge of the zone slowly and fast (360 to 960 px, wandering the pointer above and below), double click it; press `Ctrl` + `1` to `6` and `Ctrl` + `Tab`; click the tabs and the Compute sub-tabs; narrow the zone below 520 and below 400 px and watch the labels; click the view-mode chip and choose a mode; hover the status items; open the bell and the gear.

Pass looks like: the cursor is a column-resize arrow on the edge and stays one for the whole drag, and the zone follows the pointer with no lag even on Buffers (a 1M-row table); the labels go to the active tab only and then to icons only with tooltips; a click on a tab shows the new page within three frames and never an empty body.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 3.0.2 The palette

Do: press `Cmd` + `K` with the inspector closed (it opens), type `mat`, `buf`, `zone`, a word that matches nothing; use `Up`, `Down`, `Tab`, `Enter`, `Shift` + `Enter`, `Esc`; click a row; click outside it; reopen it and look at the recent commands.

Pass looks like: the palette appears at once; typing never stutters; the highlighted row follows the arrows and the pointer; the matched letters are bold and underlined; the commands about the selection are on top.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 3.0.3 Settings and the drawer

Do: change the density (Compact, Spacious), the UI scale (75 to 200%) and reduce motion in the settings, and toggle do not disturb with `T` toasts from the style gallery; open the drawer with `Ctrl` + `J`, switch its tabs and drag its top edge; close and reopen the inspector several times.

Pass looks like: density and scale change every panel at once with no clipped text, and the settings stay open; the drawer is never blank; closing the inspector leaves the scene as smooth as before it was opened.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

---

## U4 (available now): Materials and Particles on the Details control set

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Materials \
  cargo run --release -p bevy_prism --example grass --features inspector
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Particles \
  cargo run --release -p bevy_prism --example vfx_inspector --features inspector
```

### 4.0.1 Fields, categories and reset

Do: in Materials, open and close categories (and `Alt`+click one); scrub, type into and `Backspace` a field; watch the bar and the arrow appear on a modified field and click the arrow, then `Shift`+click it; right click a field and choose each entry; hover a label for its doc; type `/` and a word, then use the chips `Modified`, `Favorites`, `Overrides`; add a favorite and close and reopen the inspector; `Cmd+C` over one number and `Cmd+V` over another. Do the same in Particles with a curve row.

Pass looks like: a closed category costs nothing (no stutter on opening Materials), a scrub never jumps back, the dot colors read at a glance (blue file, green code, amber edited), the tooltip appears after half a second and never covers its field, `/` focuses the search at once, and the filter keeps your place.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 4.0.2 The header card and the preview

Do: drag the preview to orbit it (slowly, fast, past the poles), pick each mesh and each light from the two small menus, click bigger and smaller; press Save while nothing is dirty and after an edit; narrow the zone to 360 px and look at the card, the list and a long error under the card.

Pass looks like: the orbit follows the pointer with no lag, the camera never flips over the poles, the amber Save is gray until there is something to save, nothing runs off the zone's edge and a long message wraps.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

---

## Checkpoint 1: end of U6 (node editor I: canvas and nodes)

*(available from U6)* The canvas feel items. Use the graph editor with a graph open:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Nodes PRISM_CANVAS=1 \
  cargo run --release -p bevy_prism --example graph_editor --features inspector
```

For the big graph, open `materials/rock_graph.pgraph` (the 71-node rock) from the Nodes tab list.

### 1.1 Pan and zoom, mouse

Do: pan with a middle-button drag and with `Space` + drag, **release while moving** (inertia); zoom with the wheel at the cursor (one notch, then many); `+`, `-`, `0`.

Pass looks like: releasing a pan glides to a stop in about half a second (not a hard stop, not a long coast); a wheel notch eases to its zoom without a jump, around the cursor; nothing drifts; `reduce_motion` (when it exists) turns both off.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 1.2 Pan and zoom, trackpad

Do: two-finger scroll to pan, pinch to zoom, then lift both fingers while moving. Do a pinch while the pointer is over a node and over a wire.

Pass looks like: the OS momentum is the only inertia on a scroll (no second glide on top), a pinch zooms around the pointer, and a node or wire under the pointer does not eat the gesture.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 1.3 Nodes, ports and wires

Do: drag nodes; hover and select nodes and wires; hit ports at zoom 0.5, 1 and 2; drag a wire from a port and drop it on a port, on a node, on empty canvas; pick a wire up by its end; double click a wire (reroute); cut wires with the cut stroke (`Cmd` + right drag); `Alt` + click a port.

Pass looks like: ports are easy to hit even at zoom 0.5 (nothing needs pixel hunting); dropping a wire near a compatible port snaps within a short distance; the cut stroke deletes exactly the wires it crosses as one undo step; selected wires and nodes are clearly distinguishable from the rest.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 1.4 Minimap, smart guides, tooltips, context menus

Do: drag the minimap's viewport rectangle; click it to recenter; wheel over it; drag a node near others (guides, hold `Alt` to suspend); rest the pointer on a port, a header, the eye and a badge; right click on a node, a port, a wire and empty canvas.

Pass looks like: the minimap follows the canvas with no lag; guides snap and show as thin lines, `Alt` turns them off; tooltips match §3.4 (delay, content); the menus match §3.5 and appear at the pointer.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 1.5 Thumbnails in a real window (the black-thumbnail class)

Do: with the texture-effect chain graph open (`materials/graph_preview/texture_chain.pgraph`), look at every node thumbnail right after opening, after an edit, after resizing the window, after switching to another app and back, and after toggling the eye on a node.

Pass looks like: **no thumbnail is ever a black square**. One that has not drawn yet shows a skeleton, and one that failed says why. (This is the class of prism-c9z.82: scripted checks read an offscreen image; only a real window shows the problem.)

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 1.6 Cost

Do: open the 200-node synthetic graph (the same one `PRISM_UI_BENCH=1` uses) or the rock; pan and zoom continuously for ten seconds.

Pass looks like: smooth at your display's refresh rate; no stutter on the first pan after opening. (Budgets: `docs/spikes/ux.md` (g), "Canvas" rows.)

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

---

## Checkpoint 2: end of U8 (node editor III: authoring flow)

*(available from U8)* Same command as checkpoint 1; start from an empty graph (`New graph...`) for 2.1 and 2.2.

### 2.1 Quick-add (Tab and Space) and wire-drop

Do: with the pointer over the canvas press `Tab`, then `Space`, type a few letters, `Tab` to complete, `Enter`; drop a wire on empty canvas and pick from the filtered list; pick from recents and favorites; open the docs pane; type a number in the box.

Pass looks like: the list appears in one frame, the match highlights are right, `Tab` completes the way the hint shows, a wire-drop creates the node already connected to the right input, a typed number makes a constant. Typing never lags (the matcher is under 1 ms for 2,000 entries).

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 2.2 Editing on the canvas: rename, notes, groups

Do: double click a title (and `F2`) to rename; add a note and write three lines in it; double click a group's title; resize a group; zoom to 0.5, 1 and 2 while editing.

Pass looks like: the caret is where you clicked at every zoom, Enter makes a new line in a note and commits a rename, `Esc` cancels, groups snap to the grid.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 2.3 Mute, Tidy, key maps

Do: mute a node (`M`) in the middle of a chain and look at the preview; collapse; Tidy the rock (`Shift` + `T`) and undo it; switch to the Blender key map and the Unity key map and try five keys of each.

Pass looks like: a muted node is unmistakable (hatch, wires dashed through it) and the material shows the pass-through; Tidy leaves no overlaps and undoes as one step with a short animation; the key maps do what their tables say.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

---

## Checkpoint 3: end of U11 (VFX timeline, curve and gradient editors)

The first run happens **before** U11 starts, with the editors as they are today (this closes prism-9g0.24: the curve and gradient editors have only ever been checked with scripted pointers). Run it again at the end of U11.

### 3.1 Curve editor (prism-9g0.24)

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Particles \
  cargo run --release -p bevy_prism --example particle_curves --features inspector
```

Do: click the sparkline of `size_over_life` to open the editor. Drag keys (slowly, fast, with the pointer leaving the plot), `Shift` while dragging (snap), double click the plot to add a key, select a key and press `Delete`, pick each preset, change tangent modes, copy and paste a curve, undo and redo; with the trackpad do the same and also scroll over the plot. *(From U11: zoom and pan the plot, box select, multi-key move.)*

Pass looks like: keys follow the pointer exactly, with no offset between where you grabbed and where the key sits; hit targets are comfortable (you never miss a key by a pixel); the curve updates the glints on the next frame; undo is one step per drag. Write down anything that feels worse than it looked in the screenshots.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 3.2 Gradient editor

Same command. Do: click the strip of `color_over_life`; drag stops, add and delete stops, recolor one (the picker, the hex field, the HDR number), drag a stop past its neighbors; *(from U11: alpha stops).*

Pass looks like: stops are easy to grab, the strip and the particles agree, an HDR value above 1 is possible and visible.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 3.3 VFX timeline

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=VFX \
  cargo run --release -p bevy_prism --example vfx_inspector --features inspector
```

Do: scrub the timeline; drag the playhead and the loop handles; solo and mute lanes; right click a lane; change `tint`; Save only when dirty; with the trackpad scrub with a two-finger drag.

Pass looks like: scrubbing is continuous (every player of the effect follows without hitching), the loop handles are easy to grab, the Save button is inactive until something changed.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

---

## Checkpoint 4: end of U12 (the whole product)

*(available from U12; the items below also work earlier on whatever exists)*

### 4.1 Number fields and the Details control set

```sh
cargo run --release -p bevy_prism --example material_lab --features inspector
```

Do: open the inspector (`F12`), Materials. On a number: scrub by dragging the value (slowly, fast), `Shift` for precision, `Ctrl` for steps, `Ctrl` + wheel; click it and type `3*2`; press `Esc` mid-edit; press the reset arrow; copy and paste a value; right click a field. On a color: drag the swatch, open the picker, hover for the tooltip. Use the trackpad too.

Pass looks like: scrubbing is smooth and proportional (no dead zone, no overshoot), the cursor is hidden or locked in a sensible way while scrubbing, typed expressions work, `Esc` restores the old value, reset appears only when the value differs, and a mis-drag is one undo step.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 4.2 The shell: resize, tabs, status bar, Cmd+K

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=1 \
  cargo run --release -p bevy_prism --example grass --features inspector
```

Do: drag the column's edge between 360 and 960 px; use the presets; switch every tab by click, by `Ctrl` + `1` to `6` and by `Cmd` + `K`; open the palette, type, run a command; rest on status-bar items; open the notification list; change density and the UI scale; toggle the inspector with `F12` several times.

Pass looks like: the resize follows the pointer with no stutter on the heaviest panel (Buffers, a 1M-row table); a tab switch is one frame with no half-built panel; `Cmd` + `K` is instant; density and scale change everything at once with no clipped text; closing the inspector leaves the scene as smooth as before it was ever opened.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 4.3 Thumbnails in a real window, again

Repeat 1.5 in the finished product, and also open the Materials panel preview (orbit it with a drag, and with two fingers on the trackpad).

Pass looks like: no black square anywhere; the preview orbits smoothly and stops rendering when you stop.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

### 4.4 Accessibility and motion

Do: complete these with the keyboard only: edit a parameter and save; build a three-node graph; scrub the VFX timeline. Turn `reduce_motion` on and repeat the canvas items of 1.1 and 1.2.

Pass looks like: every step is reachable, focus is always visible, `Esc` backs out one level; with `reduce_motion` there is no inertia, easing, wire flow or toast animation.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

---

Signed off by: ................ Date: ................ Checkpoint: [ ] U6 [ ] U8 [ ] U11 [ ] U12
