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

*Run by the author after U6: items 1.1 to 1.9 all **pass**; the notes are on 1.6 and 1.8 and became prism-az1.79, .80 and .81 (fixed in U7, see 'U7 re-check' below).*

*(available from U6)* The canvas feel items. Use the graph editor with a graph open:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Nodes PRISM_CANVAS=1 \
  cargo run --release -p bevy_prism --example graph_editor --features inspector
```

Open these from the Nodes tab list (the graph list on the left of the canvas):

- `materials/graph_preview/texture_chain.pgraph`: six nodes with real thumbnails; the look of the mockup (`docs/ux/mockups/node_editor.html`) and of `docs/ux/img/u6/real_texture-chain.png`.
- `materials/rock_graph.pgraph`: the 71-node rock (a big graph: culling, minimap, the cost).
- `materials/moss_stone.pgraph`: a graph with categories, grouped values and reroutes (its authored layout was tidied in U8).

For the 200-node cost run the bench, which opens the synthetic 200-node graph and prints `RESULT` and `BUDGET` lines (a budget miss exits non-zero):

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_UI_BENCH=1 PRISM_INSPECTOR=Nodes \
  cargo run --release -p bevy_prism --example graph_editor --features inspector
# and to leave the 200-node graph open at a chosen zoom, to pan it by hand:
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_UI_BENCH=1 PRISM_BENCH_HOLD=1.0 PRISM_INSPECTOR=Nodes \
  cargo run --release -p bevy_prism --example graph_editor --features inspector
```

Reduced motion is **Cmd+K, "Toggle reduce motion"** (or Settings): with it on, pan inertia and zoom easing are off, and the wire dashes still run. Try 1.1 and 1.2 with it off (the default) and then on.

### 1.1 Pan and zoom, mouse

Do: pan with a middle-button drag and with `Space` + drag, **release while moving** (inertia); zoom with the wheel at the cursor (one notch, then many); `+`, `-`, `0`; arrow keys (`Shift` for a big step); `Home` to fit.

Pass looks like: releasing a pan glides to a stop in about a third of a second (not a hard stop, not a long coast, and a pan you hold still before releasing does not glide at all); a wheel notch eases to its zoom in a blink without a jump, around the cursor, and the point under the cursor does not slide; nothing drifts afterwards; with reduced motion on, both are immediate.

Verdict: [x] pass [ ] meh [ ] fail. Notes: none (the author, U6 hand check).

### 1.2 Pan and zoom, trackpad

Do: two-finger scroll to pan, pinch to zoom, `Cmd` + two-finger scroll to zoom, then lift both fingers while moving. Do a scroll while the pointer is over a node, over a number field of a selected node and over a wire.

Pass looks like: the OS momentum is the only inertia on a scroll (no second glide on top), a pinch zooms around the pointer, and a node or wire under the pointer does not eat the gesture. (A mouse wheel zooms and a trackpad scroll pans: if your mouse wheel pans or your trackpad zooms, write it down, it is the line/pixel scroll unit and is a one-line change.)

Verdict: [x] pass [ ] meh [ ] fail. Notes: none (the author, U6 hand check).

### 1.3 The look: nodes, ports, wires

Do: compare the canvas with `docs/ux/mockups/node_editor.png` side by side. Look at the title bar (category color, icon, the label), the typed port glyphs and their colors, a required input nothing arrives at (a hollow red ring), the thumbnails, the inline values (live fields only on the selected node and the one under the pointer), a wire from a `vec4` to a `vec3` port (its badge shows when you hover it), the grid (a dot every 24 units, a stronger one every fifth), selected wires against the rest, and zoom out below 0.4 (title bar, icon and port ticks only).

Pass looks like: it reads as the mockup at a glance: the same proportions (200 px nodes, 28 px title bar), the same category colors, wires 2 px at any zoom and calm (a node under the pointer raises its border, a port under it grows). Known differences from the mockup, so you do not tick *meh* for them: corner radius 6 instead of 8, no drop shadow under a node, the vec4, matrix and texture glyphs are simplified, the skeleton is static (no shimmer), no "stale thumbnail" state, and no Surface Output captions.

Verdict: [x] pass [ ] meh [ ] fail. Notes: none (the author, U6 hand check).

### 1.4 Dragging nodes and wires

Do: drag nodes (guides appear within 6 px of another node's edge or center; hold `Alt` to turn them and the grid snap off); drag a wire from a port and drop it on a port, on a node, on empty canvas; pick a wire up by its end; double click a wire (reroute); cut wires with the cut stroke (`Cmd` + right drag across several); `Alt` + click a port (detaches); `Cmd+Z` after each.

Pass looks like: ports are easy to hit even at zoom 0.5 (nothing needs pixel hunting); dropping a wire near a compatible port snaps within a short distance; the cut stroke draws a thin line, marks every wire it crosses and deletes exactly those when you let go, as **one** undo step; the guides are thin lines that show only during the drag.

Verdict: [x] pass [ ] meh [ ] fail. Notes: none (the author, U6 hand check).

### 1.5 Fold, minimap, view memory

Do: click the chevron in a title bar (full, then connected ports only, then title bar only, then open); press `H` with several nodes selected; in the rock graph drag the minimap's blue rectangle, click elsewhere in the minimap to recenter, wheel over it; `Ctrl+M` through its three modes; then close the inspector (`F12`) and open it again.

Pass looks like: folding keeps the wires attached to their ports; the minimap follows the canvas with no lag, shows only when the graph does not fit (in the default mode); closing and reopening the inspector leaves the same zoom, offset and folded nodes.

Verdict: [x] pass [ ] meh [ ] fail. Notes: none (the author, U6 hand check).

### 1.6 Tooltips and context menus

Do: rest the pointer for about half a second on a port, a title bar, the eye, the chevron, a wire that needs a conversion; right click on a node, a port, a wire and on empty canvas; choose an entry; press `Esc` with a menu open.

Pass looks like: the tooltip names the port's type and the type that arrives (`vec4 → vec3`), appears after a short delay, follows nothing and disappears when you move; the menus open at the pointer, match §3.5 and every entry works (they are limited to the working ones: Rename, Mute, Docs and Promote arrive with U8); `Esc` closes the menu and **not** the overlay behind it.

Verdict: [x] pass [ ] meh [ ] fail. Notes: the quick-add could not be scrolled with the wheel or the trackpad, only searched (prism-az1.80, fixed in U7: re-check U7.2).

### 1.7 Wire flow

Do: open `materials/graph_water.pgraph` (it has a `Time` node), or add a `Time` node (`Tab`, type `time`) and wire it on; look at the wires downstream of `Time`; use "Show data flow" in the empty-canvas menu.

Pass looks like: dashes travel along the wires of the nodes whose value changes in time, and only those; other wires stay solid; the dashes run even with reduced motion on (it is state, not decoration).

Verdict: [x] pass [ ] meh [ ] fail. Notes: none (the author, U6 hand check).

### 1.8 Thumbnails in a real window (the black-thumbnail class)

Do: with the texture-effect chain graph open (`materials/graph_preview/texture_chain.pgraph`), look at every node thumbnail right after opening, after an edit, after resizing the window, after switching to another app and back, and after toggling the eye on a node.

Pass looks like: **no thumbnail is ever a black square**. One that has not drawn yet shows a hatched skeleton, and one that failed says why. (This is the class of prism-c9z.82: scripted checks read an offscreen image; only a real window shows the problem.)

Verdict: [x] pass [ ] meh [ ] fail. Notes: with a big graph (the rock), going back to the canvas from another tab lagged, every thumbnail went back to a skeleton and most nodes ended with 'no preview' (prism-az1.81, fixed in U7: re-check U7.3). Also noticed in the Graph tab: the preview's light controls did not follow a drag until a tab switch (prism-az1.79, fixed in U7: re-check U7.1).

### 1.9 Cost

Do: run the `PRISM_BENCH_HOLD=1.0` command above (or open the rock); pan and zoom continuously for ten seconds, at fit, at 0.5 and at 1.

Pass looks like: smooth at your display's refresh rate; no stutter on the first pan after opening. The bench's numbers are in "Deviations (U6)" of `docs/ux-overhaul-proposal.md`; zooming every single frame costs about +1 ms over idle, which is over the pan budget and is not asserted (a wheel notch is a short burst).

Verdict: [x] pass [ ] meh [ ] fail. Notes: none (the author, U6 hand check).

### U7 re-check (available from U7): the three hand-check bugs and the workspace

Release build, from the repository root:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Nodes \
  cargo run --release -p bevy_prism --example graph_editor --features inspector
```

#### U7.1 The preview's light and orbit follow the drag (prism-az1.79)

Do: double click `texture_chain` in the Nodes tab (the workspace opens). Under the main preview (the sphere in the zone) drag the two **Light direction** fields left and right, slowly and fast, and watch the number **while the button is down**; drag the sphere to orbit it, turn the wheel over it; then switch to another tab and back.

Pass looks like: the numbers change under the pointer on every frame, the lit side of the sphere (pick a light graph, `graph_lights`) and the orbit follow at once, and nothing jumps when you come back from another tab.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

#### U7.2 The quick-add scrolls (prism-az1.80)

Do: over the canvas press `Tab`; scroll the list with the mouse wheel, with a two-finger trackpad scroll, and by dragging its scrollbar; type a few letters, clear them, scroll again; use the arrow keys past the last visible row.

Pass looks like: the list moves by rows under the wheel and by pixels under the trackpad, the thumb on the right follows and can be dragged, a scroll is never undone on the next frame, and the arrows still keep the highlighted row in view.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

#### U7.3 Coming back to a big graph (prism-az1.81)

Do: double click `rock_graph` in the Nodes tab and zoom to about 50% over some nodes; wait for the thumbnails; press `Esc` (the scene), open the Materials tab, come back to Nodes and double click the graph again; repeat three times. Look at the nodes with no picture: hover one.

Pass looks like: the pictures are there **in the first frame back** (no skeletons, no lag, nothing redrawn), only a node you edited redraws, and a node with no picture says why in its slot and in its tooltip ("No picture, by design": the 28 nodes of the triplanar chain need screen derivatives; "No picture for now": more nodes in view than the atlas holds).

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

#### U7.4 The workspace

Do: compare with `docs/ux/mockups/node_editor.png` and `docs/ux/img/u7/`. Drag the blackboard's and the drawer's edges and double click them; `Shift` + `1` and `Cmd` + `J`; click a blackboard row, Alt + click it, double click it (rename), drag it onto the canvas; the `+`; select a node, a wire, several nodes, a group; the Graph tab; pin a node on the preview and clear it; change the mesh, light and background chips, save (`Cmd+S`), reopen the file and check the choices came back; hold `\` (the peek); the view menu's Overlay.

Pass looks like: every zone resizes with the pointer and stops at its limits, the peek hides the workspace while the key is down, the inspector follows the selection, the preview is still while nothing changes (the fan of your laptop is the check), and the choices are in the saved file. Known differences from the mockup are in "Deviations (U7)" of `docs/ux-overhaul-proposal.md`.

Verdict: [ ] pass [ ] meh [ ] fail. Notes: ........................................

---

## Checkpoint 2: end of U8 (node editor III: authoring flow)

*(available from U8)* Run from the repository root, release build. Every item below starts from the same window:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Nodes \
  cargo run --release -p bevy_prism --example graph_editor --features inspector
```

Double click `texture_chain` in the Nodes tab (or `rock_graph` where an item says so). For 2.1 and 2.2 you can also start from an empty graph: the Nodes tab's **New graph...** (`Cmd+K`, "New graph"). Pictures to compare with: `docs/ux/mockups/node_editor.png`, `docs/ux/img/u8/` (`real_*` are this window, `rig_*` the test rig).

### 2.1 Quick-add (Tab and Space) and wire-drop

Do: with the pointer over the canvas press `Tab`, then (after `Esc`) tap `Space`, then right click empty canvas and pick "Add node...". In the popup: type `lerp` (the row says `lerp` and `-> t` is not shown without a wire), `Tab` completes the name, `Enter` adds. Reopen: the list opens on your recents. Type `0.5`, then `Esc`, then `#ff8800`, `Enter`; type `*`, `Enter`. Press `Left` and `Right` with the field empty (the chips), `Ctrl+D` on a row (a star: the Favorites chip lists it), `F1` on a row (the full docs). Scroll the list with the wheel, a two-finger trackpad scroll and by dragging the scrollbar; use the arrows past the last visible row. Drag a wire from the output of a **Time** node (add one first) to empty canvas: the popup says `from Time · out f32`; type `mix`: the row says `-> t`; `Enter` connects the Time to `t`, not to `a`. `Shift+Enter` adds a node and keeps the popup open.

Pass looks like: the popup appears in one frame at the pointer and stays inside the canvas, the matched letters are underlined, the highlight follows the arrows and the pointer, `Tab` completes the way the footer says, `lerp` finds Mix, a typed number or hex makes a constant, a wire-drop creates the node already connected to the input the row named, the list scrolls by rows under the wheel and by pixels under the trackpad and never snaps back, and typing never lags.

Verdict: [x] pass [ ] meh [ ] fail. Notes: the author's hand check (2026-12-07): passed.

### 2.2 Editing on the canvas: rename, notes, groups

Do: double click a node's title (and press `F2` on a selected node): type a name, `Enter`; again, then `Esc`. Press `N` (a note at the pointer), double click it, type three lines (`Enter` between them), `Cmd+Enter`. Select two nodes, `Cmd+G`: a group; double click its title and rename it; select it and click each of the six color dots; drag its title bar (the nodes follow); drag one of its nodes out of the frame, then drag another node into it; `Cmd+Shift+G`. Zoom to 0.5, 1 and 2 and rename at each.

Pass looks like: the text field sits where the title is at every zoom, `Enter` commits one undo step (check the History tab), `Esc` cancels, `Enter` in a note is a new line and `Cmd+Enter` or a click away commits, a group's frame follows its members in steps of 16 units, and a node dragged out or in changes the group.

Verdict: [x] pass [ ] meh [ ] fail. Notes: the author's hand check (2026-12-07): passed.

### 2.3 Mute, Tidy, Surface Output, docs, key maps, breadcrumbs

Do: select a node in the middle of the chain (`Blend Overlay`) and press `M`: look at the node, the wires through it and the sphere; `M` again. Try `M` on `Sample Texture2d` (a message says why not). Open `rock_graph`, press `Shift+T` (Tidy) and watch the 220 ms move, `Cmd+Z` (one step back), `Shift+T` twice (the second changes nothing); select three nodes and `Shift+T` (only those, their corner stays); select one node, drag it down and press `Shift+S` (Straighten). Look at the Surface Output (captions SURFACE, FEATURES, `+ N more ports`: click it). Select a node and press `F1`, then `Esc`; press `?` (the shortcuts of the key map) and `Esc`. In Settings choose the **Blender** key map and try `Shift+A`, `X`, `Shift+D`, `Ctrl+J`; then **Unity Shader Graph** and try `Cmd+T`, `Cmd+U`; `Tab` works in both. In the inspector's header card click **docs** and the `...` menu (Rename, Mute, Open documentation, Promote constants); tick **mute** in the Node category; click a reset arrow. Make a problem (a Swizzle with mask `xg`) and click **Fix: use xy** in the drawer. Double click a subgraph node (`wet_grade` in `rock_graph`): the breadcrumb gains `rock_graph >`; `Esc` returns.

Pass looks like: a muted node is unmistakable (hatched header, veiled body, dashed wires) and the sphere shows the pass-through; Tidy leaves no overlap, reads left to right with a source next to its first reader, undoes as one step and moves in a short animation (instant with reduce motion); every key of a map does what `docs/guide/inspector.md` ("The key maps") says; the docs card and the overlay close with `Esc` without closing the workspace.

Verdict: [x] pass [ ] meh [ ] fail. Notes: the author's hand check (2026-12-07): passed.

### U7 re-check (prism-az1.79, .80, .81) with the new quick-add and the tidied rock

Do again U7.1, U7.2 (the quick-add scrolls: it is the new popup, scrolled as in 2.1) and U7.3 (coming back to the tidied `rock_graph`) from "U7 re-check" above.

Verdict: [x] pass [ ] meh [ ] fail. Notes: the author's hand check (2026-12-07): passed. One thing found while in the workspace: resizing the main preview in the right zone turned it black until a few clicks on it (prism-az1.101, fixed in U8s, re-check below).

### U8s re-check: the main preview after a resize (prism-az1.101)

*(available from U8s)* Same window as above. Double click `texture_chain`, open the workspace (double click in the Nodes tab, or the toolbar's expand).

Do: click the **size chip** on the main preview's corner (`S`, `M`, `L`) three times, waiting a second between clicks; drag the zone's left edge to a wider and a narrower zone (360 to 960 px); resize the window by its corner; `Cmd+K`, "Zone width: 720" and "Zone width: 420".

Pass looks like: the picture of the mesh is back within a blink after every one of those, with no click on it. It must never stay black or empty, and an idle preview must still cost nothing (the status bar's frame time does not climb; the camera sleeps again 24 frames after the last change).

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
