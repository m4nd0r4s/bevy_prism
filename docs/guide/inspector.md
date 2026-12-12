# Inspector: panels, error overlay and the headless model

This guide shows how to open the Prism inspector in a game, what each panel does, how to edit and save a material live, and how to use the same model in tests, without UI. The design and the deviations are in [`docs/phase-4-design.md`](../phase-4-design.md) (§5 and "Deviations (Wave 4)").

> Baseline: Bevy **0.20.1** and Prism 0.4.0 (Phase 4). The UI uses Bevy's Feathers, which is still new; the model (`prism_inspector_core`) does not depend on it. Not sure which derive you need? See [choosing a contract](contracts.md).

This guide assumes the [materials guide](materials.md) and the [debug guide](debug.md).

![The inspector shell: header, six grouped tabs, the Materials panel, the status bar, and the command palette over the scene](../ux/img/u3/shell_palette.png)

> **Since v0.8.0 (U3) the inspector has a new shell**: a resizable zone on the right with six grouped tabs, a status bar, a command palette (`Cmd+K`) and settings. Section 2 below describes the panels as they were; where it says "tab" or "the Debug bar", read the grouped tab (section 1.1) and the status bar. The screenshots from Phase 4 are from the old shell.

## 1. Enabling: the `inspector` feature

```toml
[dependencies]
bevy_prism = { path = "…", features = ["inspector"] }
```

```sh
cargo run -p bevy_prism --example grass --features inspector
```

The feature pulls in `bevy/ui` and `bevy/bevy_feathers` and also enables `debug` and `assets`. With it, `PrismPlugins` already includes `InspectorPlugin`: there is nothing to register. A host that decides when the shell exists, or that adds pages of its own, can [take it out of the group](#disabling-the-inspector).

| Key | Effect |
|---|---|
| `F12` | shows/hides the inspector |
| `Cmd+K` (`Ctrl+K`) | the command palette (opens the inspector too) |
| `Ctrl+1` to `Ctrl+6` | Materials, Textures, Compute, Nodes, VFX, Problems (and `Ctrl+7` to `Ctrl+9` for the first groups a host adds) |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | next and previous group |
| `Ctrl+J` | the bottom drawer |
| `Cmd+,` | settings |
| `?` | the keyboard shortcuts (in the settings), when no text is being edited |
| `F5` | next view mode (Prism's, then those of the `bevy_dev_tools` overlay, and back to `Lit`) |
| `F6` | toggles the NaN/Inf detector |
| `F7` | moves the pixel inspector to the first NaN |
| click on the scene | pixel inspector on the clicked pixel (clicks on the UI don't count) |

`PRISM_INSPECTOR=1` opens the inspector at startup; `PRISM_INSPECTOR=Buffers` (or another panel) opens straight into it.

The panel is as tall as the window (it follows a resize). Each panel scrolls vertically with the mouse wheel or trackpad and has a scrollbar when its content does not fit. The example windows are resizable, and `F11` toggles borderless fullscreen.

**Cost.** When closed, the inspector only collects errors (for the overlay). When open, in `grass` in release, the main world CPU time goes from 1.5 ms to 2.2–2.4 ms per frame. Per-job GPU timings stay enabled while it is open, which costs one compute pass per dispatch.

### 1.1 The shell (v0.8.0)

```text
┌──────────────────────────────────────────────┬───────────────────────────────┐
│                                              ▏ Prism ▸ Compute ▸ Buffers ▸ blades ⌘K│  header
│   the scene (the zone overlays it)           ▏ ▣ Materials ▨ Textures ▤ Compute …    │  six tabs
│                                              ▏ Jobs · Buffers · Dependencies          │  sub-tabs
│                                              ▏ the page: a list, then the details     │
│                                              ├───────────────────────────────┤
│                                              ▏ drawer: Problems · Code · History      │
├──────────────────────────────────────────────┴───────────────────────────────┤
│ Lit ▾ · grass · Grass   1280, 1224        ● compiled 0.4 ms  1 unsaved  GPU 1.3 ms     ⚠ 0  16.6 ms  ▭ 🔔 ⚙ │
└──────────────────────────────────────────────────────────────────────────────┘
```

- **Six groups.** Materials, Textures, **Compute** (Jobs, Buffers, Dependencies), Nodes, **VFX** (Effects, Modules) and Problems. Each has an icon, a pillar color (the 2 px bar under the active tab and the 3 px stripe at the top of the zone), and a badge: an unsaved dot, or a count of jobs in error, graph problems and errors. A group opens on the sub-tab you left it on (and the last panel is remembered in `.prism/ui.ron`).
- **Labels by width.** Every tab shows its label from 520 px of zone; between 400 and 520 only the active tab does; below 400 the strip is icons only and the labels are tooltips. The palette pill in the header becomes an icon under 440 px. **When the tabs do not fit** (a host's groups make seven, eight, nine of them) the ones that do not are taken out of the strip and listed behind a **"..." button** at its end; the active tab always shows (it takes the place of the tabs that give way), the button carries a dot when a hidden tab has a badge, and a click on it opens a menu of the hidden tabs with their `Ctrl+N`. The label rules above decide how wide a tab is; the overflow only decides which ones fit (`strip::tabs_that_fit`).
- **The zone is resizable.** Drag its left edge (360 to 960 px, double click for 520), or use the commands `Zone width: 420 / 520 / 720` and `Maximize the panel`. It overlays the scene; the setting **Inset the scene viewport** cuts the scene cameras to the free area instead (it needs a separate camera with `IsDefaultUiCamera` for the UI: a camera's viewport would clip the inspector otherwise, and the setting says so). The width, the drawer and the sub-tabs are saved in `UiPrefs`.
- **The breadcrumb** (`Prism ▸ Compute ▸ Buffers ▸ blades`) is clickable and shows what is selected.
- **The bottom drawer** (`Ctrl+J`) has Problems (the error log), Code (a placeholder until U7) and **History** (the undo steps of the page that is open, §1.4). Its top edge resizes it.
- **The status bar replaces the Debug bar.** Left: the **view mode** (a chip; click for a menu of the modes, `F5` cycles), the selection, the pixel you last clicked on the scene (hover for the whole pixel report) and, with the detector on, the **NaN** count. Center: the graph's compile state (`compiled 0.4 ms`, `applying…` while a compile waits to reach the material, `paused`, `compile error`), the number of unsaved edits, the GPU total of the jobs. Right: the errors (opens Problems), the **frame time and the inspector's own cost** (`16.6 ms · UI 0.8`), the drawer toggle, the notification **bell** and the **settings** gear. The Debug bar's other buttons are commands: `Toggle NaN detector` (`F6`), `Go to first NaN` (`F7`), `Clear pixel selection`.
- **Closed means free.** Closing the inspector despawns the whole shell and the page; opening builds the shell at once and the page over the next frames behind a skeleton; leaving a page despawns it, so only one page exists at a time. A panel that remembers what it built must forget it when its page is built again (`InspectorUi::rebuilt`).

### Host pages: a host adds its own pages and groups

An application built on Prism (the Studio) puts **its own pages in the same shell**, with no change in Prism. Prism's six groups and nine pages are registered through the same calls ([`PageRegistry`](../../crates/prism_inspector/src/shell/registry.rs) makes them first, so they keep the first six tabs and `Ctrl+1` to `Ctrl+6`):

```rust
use bevy::prelude::*;
use prism_inspector::fonts::Icon;
use prism_inspector::shell::{Group, GroupSpec, Page, RegisterPage};

fn plugin(app: &mut App) {
    app.register_group(GroupSpec::new("studio", "Studio", Icon::Tree)) // a tab: Ctrl+7
        .register_page(
            Page::new("studio.hierarchy", "Hierarchy", Group::new("studio"))
                .icon(Icon::Tree)
                .shortcut("Ctrl+Shift+H") // while the inspector is open
                .body(|world, body| {
                    // Called when the page is shown, with the container the shell made for it.
                    world.spawn((Text::new("the scene tree"), ChildOf(body)));
                }),
        )
        // A page can also go into a group of Prism's: a fourth sub-tab of Compute.
        .register_page(Page::new("studio.console", "Console", Group::Compute).icon(Icon::Terminal));
}
```

`cargo run -p prism_inspector --example host_pages` is this, running (with `HOST_PAGES_CHECK=1` it checks itself and exits).

- **A group is a tab**: an id, a title, an icon and a pillar for its accent (`GroupSpec::pillar`). It gets `Ctrl+N` by position up to nine. A group with more than one page shows the sub-tab strip, and each group remembers the page it was left on.
- **A page** has an id (unique; use `studio.hierarchy`, not a bare word, to stay clear of Prism's), a title, an optional sub-tab label (`sub_title`), an icon, a group, an optional shortcut (`Ctrl+Shift+H`, `Cmd+1`, `Alt+F2`: see `Chord::parse`) and a body. Every page has a palette command: `Open panel: Studio` for a group, `Compute: Console` for a page in a group with siblings.
- **Lazy and free.** Nothing of a host page exists until it is shown. Showing it takes the same three frames as Prism's pages (a skeleton first, then the container, then your function is called, with the container entity); leaving it or closing the inspector despawns the container and everything you put under it. The container carries `HostPageBody(page)` so your own systems can find it. `InspectorUi::epoch(page)` says how many times it was built.
- **Badge and selection.** A host tells the shell what it cannot read through the `PageStatus` resource: `set_badge(group, Badge::Count(3, true))` for the tab (a dot or a count), `set_selection(page, "Cube")` for the end of the breadcrumb. Prism's own groups compute theirs from the model.
- **Saved layout.** `.prism/ui.ron` keeps `last_panel` and, per group, the page it was left on, by **id**. Prism's ids are its old titles (`Compute`, `Buffers`, `VFX`, `Errors`...), so files written before the registry load as they are (and a lower-case title answers too). A name that no registered page answers to (a host page the host no longer registers) is ignored and stays in the file, and a host that registers after the layout was read gets its saved page when it registers.
- **Registering later.** `register_page_in(world, page)` and `register_group_in` do the same in a running world; an open shell makes its tab strip again.
- **The order.** Groups appear in the order registered, after Prism's. Registering the same id again replaces it in place.

Prism's pages that read the model (Materials, Compute, ...) keep working as they were: the registry decides *which pages the shell has*, not what a page of Prism's shows.

### Host status items

The middle of the status bar is the host's as well as Prism's. A host adds an item, updates it and removes it at run time through the `HostStatus` resource, as it reports a group's badge through `PageStatus`:

```rust
use bevy::prelude::*;
use prism_inspector::Panel;
use prism_inspector::fonts::Icon;
use prism_inspector::shell::{HostStatus, StatusItem, StatusTone};

fn build_status(mut status: ResMut<HostStatus>, errors: u32, percent: Option<u32>) {
    match (percent, errors) {
        // "Building… 40%": a busy item shows a spinning icon.
        (Some(p), _) => status.set(
            StatusItem::new("studio.build", format!("Building… {p}%")).tone(StatusTone::Busy),
        ),
        (None, 0) => status.remove("studio.build"),
        // "Build: 1 error": a click opens the Build page.
        (None, n) => status.set(
            StatusItem::new("studio.build", format!("Build: {n} error{}", if n == 1 { "" } else { "s" }))
                .icon(Icon::Error)
                .tone(StatusTone::Error)
                .tooltip("Build", "The last build failed. Click for the log.")
                .opens(Panel::new("studio.build")),
        ),
    }
}
```

- **An item** is an id (setting the same id again replaces it), a text, an optional icon, a **tone** (`Neutral`, `Ok`, `Warning`, `Error`, `Busy`), an optional tooltip (`tooltip(title, body)`, or `tip(Tooltip)` for a shortcut and a link), an optional `order` (lower first; ties keep the order of the first `set`) and an optional **click**: `opens(Panel)`, `runs("command.id")` (a palette command) or `clickable()` (nothing but the message). Every click writes the `StatusItemClicked { id }` message too, for a host that handles it itself. An item with a click is a button: hover, focus ring, pointer cursor, `Enter` and `Space`.
- **Cheap.** The bar is not rebuilt: each item is one entity made once, and only what differs is written (text, icon, color, tooltip, button). `HostStatus::generation` moves with a real change only, and the shell's systems wait for it, so a host that calls `set` with the same item **every frame** costs a comparison. An empty set takes no room in the bar.
- **A busy item's spinner asks the loop for redraws** (`RequestRedraw`) while it is on screen and *Reduce motion* is off; this is the only place the shell asks for a frame by itself (a reactive loop sleeps otherwise). Remove or change the item when the work ends.
- **Tests and scripts** find an item by its test id `shell.status.host.<id>`.

`examples/host_pages.rs` shows a build item going from busy to an error.

### Host undo

A host that edits **documents of its own** (the Studio's text files, with their own stacks of invertible edits) plugs them into the shell's `Cmd+Z`, `Cmd+Shift+Z`, undo and redo buttons and History tab with a `HostHistory`, instead of recording closures in `UndoStack`:

```rust
use bevy::prelude::*;
use prism_inspector::shell::{Group, Page, RegisterPage};
use prism_inspector_core::{HistoryView, HostHistory, RegisterHostHistory};

#[derive(Resource, Default)]
struct Docs { labels: Vec<String>, applied: usize } // the host's own stack

struct DocHistory;
impl HostHistory for DocHistory {
    // What the History tab's header says (usually the focused document's name).
    fn title(&self, _: &World) -> String { "scene.ron".into() }
    // The labels, oldest first, and how many are applied.
    fn view(&self, w: &World) -> HistoryView {
        let d = w.resource::<Docs>();
        HistoryView { labels: d.labels.clone(), applied: d.applied }
    }
    fn undo(&self, w: &mut World) { /* take the step back: edit the text, mark dirty */ }
    fn redo(&self, w: &mut World) { /* ... */ }
    // `jump_to(world, applied)` has a default (undo or redo until `view` agrees); override it
    // when the host can do it in one edit.
}

fn plugin(app: &mut App) {
    app.init_resource::<Docs>()
        .register_host_history("studio.doc", DocHistory)
        .register_page(
            Page::new("studio.hierarchy", "Hierarchy", Group::new("studio"))
                // While this page is open, the scope is `UndoScope::Host("studio.doc")`.
                .history("studio.doc"),
        );
}
```

- **The page declares its scope**, with `Page::history(id)`. A host that has many documents makes `view` answer for the focused one: which stack it is, is the host's business, not the shell's. Pages that name no history keep Prism's scopes (a host page with none has the global one).
- **Why a trait and not closures.** `UndoStack` is a resource of `World` closures keyed by a closed enum of inspector objects; a Studio document keeps text edits that are inverted, which cannot drift from the file. A source the shell *queries* (labels, position, undo, redo, jump) lets the host keep its representation, its limits (the Studio keeps 100 steps like Prism) and its gestures. `UndoScope::Host(id)` is the same scope in `InspectorCommand::{Undo, Redo, UndoTo}` and in `HistoryState`, so the keys, the palette's `Undo ...` and `Redo ...`, the buttons, the toasts and scripts take one path whatever the scope.
- The keys follow the rules of §1.4 (not while a text is being edited). The host's stack is untouched by pages that do not name it, and Prism's stacks by pages that do. `HistoryState` tracks the host's stack with the world (`view`/`title` are called every frame while the page is open: keep them cheap).

### Toast placement

By default the shell stacks its toasts over the scene, just left of the zone, so the zone's content stays visible. A host whose document area is left of the zone (the Studio) moves them inside the zone, at its bottom right, still above the status bar and an open drawer:

```rust
use prism_inspector::shell::ToastPlacement;

app.insert_resource(ToastPlacement::InsideZone); // default: ToastPlacement::BesideZone
```

It can change at any time; the toast host moves on the next frame. With the zone maximized both placements are the same.

### Wake diagnostics: what keeps the loop drawing

A reactive host (`WinitSettings::desktop_app()`) draws a frame only when something asks: a window event, a device event, a user event (a thread's `WakeUp`), a `RequestRedraw` or the timeout. An idle application that draws 80 frames a second has *something* asking each frame. Run it with **`PRISM_WAKE_LOG=1`** (or add `prism_inspector::wake::WakeLogPlugin { frames: false }`; `PRISM_WAKE_LOG=frames` also prints one line per frame) and once a second the log says:

```text
wake: 21 frame(s) in 1.0 s; window events [CursorMoved x18, RedrawRequested x3], MouseMotion x0 (device),
RequestRedraw x15 (shell spinners x15); resources changed [InspectorUi x20, UiCost x20] and 96 unnamed ones a
frame on average; ui changed (nodes 1242, texts 245, fills 1200, transforms 1, visibility 0); shell open true,
toasts false, spinners 1, window focused true
```

A second with 20 frames or more and little input is a `warn!` that names the likely cause (a `RequestRedraw` nearly every frame; `MouseMotion` with no window events, which are **device** events: set `react_to_device_events: false` in the `UpdateMode::Reactive` of `focused_mode`, the window events already carry the pointer; or nothing in the world, which points at a thread or the OS: a watcher's `WakeUp`) and lists the shell and model resources that changed in nearly every frame. Bevy only names resources with its `debug` feature, so the others are counted. Nothing of the shell asks for a redraw by itself except a busy status item's spinner (a test checks it: an open shell with a toast, a progress toast, a tooltip and a drawer asks for none).

### Disabling the inspector

With the `inspector` feature, `PrismPlugins` includes `InspectorPlugin` (and with it `F12`). A host that owns when the shell exists takes it out of the group (Bevy's own `PluginGroupBuilder::disable`) and adds it itself, or never:

```rust
use bevy::prelude::*;
use bevy_prism::PrismPlugins;
use bevy_prism::inspector::InspectorPlugin;

App::new()
    .add_plugins(DefaultPlugins)
    // Everything of Prism but the shell: no `InspectorUi`, no `F12`, nothing of the inspector's
    // systems, resources or messages.
    .add_plugins(PrismPlugins.build().disable::<InspectorPlugin>())
    // The host's own moment, with its own pages registered before or after:
    // .add_plugins(InspectorPlugin)
    .run();
```

`InspectorPlugin` reads the shader errors of Prism's own plugins, so add it after `PrismPlugins` (it is in the group, which is why disabling works without any other change). Without the `inspector` feature there is nothing to disable. `tests/inspector_opt_out.rs` of `bevy_prism` checks the three cases (the default group, the group without it, the host adding it later).

### Editor-owned assets

An editor built on Prism draws into the world the game lives in: pick proxies with a `StandardMaterial` of their own, a viewport image, a gizmo mesh. The Materials, Textures and Buffers pages would list them. Mark what the editor owns (`prism_gpu`, re-exported by `bevy_prism::prelude`):

```rust
use bevy::prelude::*;
use bevy_prism::prelude::*;

fn spawn_proxy(
    mut commands: Commands,
    mut editor: ResMut<EditorAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    // Made and marked: the Materials page does not list it (nor the palette's "go to").
    let pick = editor.add(&mut materials, StandardMaterial::default());
    // An entity the editor owns: the VFX and Compute pages skip it if it is one of theirs.
    commands.spawn((EditorOwned, Mesh3d(meshes.add(Cuboid::default())), MeshMaterial3d(pick)));
}
```

`EditorAssets` (a resource, weak ids) hides assets from Materials (Bevy's, Prism's typed and dynamic), Textures and Buffers; `EditorOwned` (a component) hides a `VfxPlayer`, a `ParticleEmitter` or a compute job from the VFX and Compute pages. `EditorAssets::unmark_id` lists an asset again. Neither changes how the asset or entity works.

### Reflection: what BRP and the Studio see

Prism's public components with plain data derive `Reflect` and are in the `TypeRegistry` (so `registry.schema` of BRP lists them, and a scene or an editor can add and edit them): `VfxPlayer`, `ParticleEmitter`, `ParticleCollider`, `ForceField`, `DynamicMaterial3d` and `DynamicMaterial2d` with `DynamicInstance`, `GpuInstanceMaterial`, the job components (`Dispatch`, `RunEvery`, `RunOnce`, `RunManual`, `RunOnChange`, `Paused`, `PipelinePolicy`, `JobOrder`, `JobStatus`), `GpuStage`, `GpuLabel`, `GpuOrder`, `DebugWatch`, `CameraShake`, `PostPulseTarget`, `PostWeight`, `EditorOwned` and the value types they hold. Runtime plumbing is `reflect(ignore)`: a `VfxPlayer`'s typed parameter struct and pending requests, a `ParticleEmitter`'s source (an `Emitter` builder: an emitter made from a schema has none and logs one error), a `DebugWatch`'s index function. The components that hold GPU buffers or closures (`GpuInstances`, `GpuMesh`, `InstancedMaterial`, `ComputeJob`, the kernels, the generated `<Type>Instance` components...) are not reflected; they are tracked as read-only mirrors in bead prism-az1.103. `tests/reflect_registry.rs` of `bevy_prism` walks the registry of a real app.

### 1.2 The command palette

`Cmd+K` (`Ctrl+K` elsewhere) opens it over the window; `Esc` closes, `Up` and `Down` move, `Enter` runs, `Tab` completes the title, `Shift+Enter` runs and keeps it open. The commands about what is selected or open (`Material: Save grass`) are listed first under **For the selection**; an empty query shows your **recent** commands and the most used (a short list of suggestions on the first run); a query that matches nothing says so. The chips filter by All, Commands, Navigate and Settings. The matcher is the one of the node quick-add (`prism_inspector_core::fuzzy`: every word must match, the title counts most, the matched letters are drawn bold and underlined). About 80 commands ship with the shell (and one "go to" entry for every material, job, buffer, texture, graph, node, effect, module and error), and a plugin adds its own:

```rust
use prism_inspector::shell::commands::{Command, RegisterCommand};

app.register_command(
    Command::message("my.thing", "My thing: Do it", MyMessage)
        .shortcut("F8")
        .keywords("do,it"),
);
// and what depends on the world: one entry per item, made each time the palette opens
app.register_command_provider(|world| vec![ /* Command::new(...) */ ]);
```

### 1.3 Settings and notifications

The gear opens the settings: **density** (Compact, Comfortable, Spacious), **UI scale** (75 to 200%), the **zone width**, **reduce motion**, **inset the scene viewport**, **do not disturb** (silences info and success toasts; warnings and errors still show), the theme and the **key map** (Default, Blender, Unity Shader Graph), **Reload theme file**, and the list of the shortcuts. A change of density, scale or palette rebuilds the shell and the open panel at once; a `.prism/theme.ron` that changes on disk while the inspector is open is reloaded within a second. The bell opens the notification center (§1.4).

### 1.4 Undo, history and notifications (v0.8.0)

**Undo.** Every edit is a step with a **label** (`Set rock.moss_amount`, `Reset grass.tip`, `Move 3 nodes`, `Connect Mul.out → Surface.base_color`), and the steps live in **one stack per scope** (`prism_inspector_core::UndoStack`): the parameters of one material, the fields of one particle module asset, the spawners and parameters of one effect, one open graph, and a global scope for the rest. A scrub drag, a color picker drag or a curve drag is **one step** (`is_final` ends it). The scopes stay separate on purpose: undoing in one material never touches another material, a module or a graph. Each stack keeps 100 steps; a new edit drops the steps that could be redone, and a **file reload from outside** drops them too (the graph does the same).

| Key | Does |
|---|---|
| `Cmd+Z` | one step back in the scope of the page that is open: Materials undoes the selected material, Particles the selected module, VFX the selected effect, Nodes the open graph |
| `Cmd+Shift+Z` | one step forward |
| `Cmd+Alt+Z` | shows the **History** tab of the drawer |

The same three are palette commands (`Undo Set rock.moss_amount`, `Redo ...`, `Show history`, listed only while there is a step to take), the Materials header card has **undo and redo icons** (their tooltip names the step), and the keys are not read while a text is being edited or a curve or gradient editor has the focus (they undo their own edits; their undo is not recorded again as a step). On the node canvas `Cmd+Z` is the canvas's own, and goes through the same `InspectorCommand::Undo(UndoScope::Graph(path))` as every other scope (the shell answers it when the canvas is closed): the graph keeps its whole-graph `History` (100 steps, G5) and **surfaces its labels** in the same History tab; a jump in the History tab is **one** `NodesPanelCommand::UndoTo` (one compile), and the *Undo* of the Delete toast is found by the count of steps ever recorded, so it also works at the 100-step limit.

**History tab.** The drawer's third tab lists the scope's steps, **newest first**, with a row `Original` at the bottom (the state before the first step), the current position marked (`current`) and the steps that were undone dimmed (`undone`). A click on a row jumps there (several undo or redo steps at once). Without steps it says so. In scripts: `InspectorCommand::{Undo(scope), Redo(scope), UndoTo { scope, applied }}` (the one path the keys, the buttons, the toasts and the tests use), `InspectorUiCommand::{Undo, Redo, UndoTo}` for the scope of the page, and `HistoryState` for what is shown.

```rust
// A drag is a Gesture: one undo step. Without the wrapper every command is a step.
out.write(InspectorCommand::Gesture {
    command: Box::new(InspectorCommand::SetParam { material, name: "moss".into(), value: 0.4f32.into() }),
    is_final: false,
});
```

![The History tab: the steps of the selected material, the current one marked, the undone one dim](../ux/img/u5/history_drawer.png)

![A reset offers Undo](../ux/img/u5/toast_undo.png)

**Reset to file value.** `ParamInfo::file_value` is what the field holds in its file: the value the material had before the first edit and again after each save. The field menu's **Reset to file value** is enabled for a material with a file and writes it back as one step; the reset arrow's tooltip says `Default 0.50 · File 0.85`. A material is **unsaved** while some field differs from its file value, so undoing back to the file's values clears the `*` and a save then writes nothing: the file keeps its exact text.

**Toasts.** A toast is a card at the bottom right above the status bar, three at once, each with an icon by severity, a title, one line of detail and **an action** (`Open`, `Undo`): info and success go after 4 s, warnings after 8 s, errors stay until fixed or dismissed, with a count `×3` when the same one repeats (a toast with the same key, or the same title and detail, is counted). What a command did is a toast, not a line that stays in a panel: `Saved materials/rock.mat.ron` (`Open` opens the file in `$PRISM_EDITOR`), a refused edit, a reset or a delete (`Undo` takes the step back). A **progress toast** (`ShowToast::progress(key, ...)`) is for work with an end: a thin line sweeps its bottom edge until `ToastDone { key, done }` turns it into a success line. A toast is at most 10 entities (the budget of §7.1; a test asserts it).

![An error that repeats, a save with Open, a progress toast](../ux/img/u5/toasts.png)

**The error log is toasts.** The old overlay at the top left is gone: every `ErrorLog` entry is a toast (`Shader rejected`, `material grass · materials/grass.wesl:42:9: expected ;`, `Open`), with the inspector closed too, counted when it repeats and **dismissed when the error is fixed** (it leaves the log). The toast is a view: the entry stays in Problems and the status bar's count.

![The notification center](../ux/img/u5/notification_center.png)

**Notification center.** The bell opens the last 50 toasts, newest first, **grouped by day** (`Today`, `Yesterday`), with chips by severity (All, Errors, Warnings, Info) and a **do not disturb** switch (info and success stay out of the way; everything is still recorded). The same toast again is one entry with a count.

### The look: theme, fonts, settings and the style gallery

The inspector's look is one design system (`prism_inspector::theme`, `docs/ux-overhaul-proposal.md` section 3.8): color tokens (`prism.surface.raised`, `prism.text.secondary`, `prism.accent.materials`, ...), a type scale, spacing, radius, elevation, motion and three density modes. It is loaded into Feathers' `UiTheme`, so every Feathers widget (buttons, number inputs, menus) uses it too. Text is **Inter** (labels) and **JetBrains Mono** (numbers in columns); icons are **Lucide** drawn from an icon font (`prism_inspector::fonts::Icon`). They are embedded subsets (licenses in `NOTICE`) and replace Feathers' FiraSans, FiraMono and PNG chevrons.

- **Settings** are `UiPrefs`, saved in `.prism/ui.ron` next to the project (`PRISM_UI_PREFS` points elsewhere): `density` (`Compact`, `Comfortable`, `Spacious`), `ui_scale` (0.75 to 2.0), `theme`, `reduce_motion` and a `key_map` name (`default`, `blender` or `unity`: the node editor's keys, see the table below), plus what the quick-add remembers (`quick_recent`, `quick_favorites`, `quick_counts`). A missing file means the defaults; `.prism/` is git-ignored.
- **A theme file** overrides tokens: `.prism/theme.ron` (or `PRISM_THEME`) lists only what changes, for example `(name: "mine", colors: {"surface.base": "#101214"})`. The full default table is `crates/prism_inspector/src/theme/prism_dark.ron`; an unknown token or a bad hex is refused with a warning and the default theme stays.
- **In code**, use a token, never a color literal (a test greps `Color::srgb` outside `theme/`): `ThemeBackgroundColor(token::SURFACE_RAISED)` follows the theme, `PrismTheme::color(token::TEXT_PRIMARY)` reads a color, `PrismTheme::text(TextRole::Body)` a font.
- **The style gallery** shows all of it, with the three densities side by side: `cargo run -p prism_inspector --example style_gallery` (`S` cycles the UI scale, `D` the density, `M` reduced motion).
- **`F9`** toggles the **UI debug overlay**: hover a control to see its entity, name, size, hit area against the density's minimum and the theme tokens it reads.

## 2. The panels

### Materials

The panel is built on the **Details control set** (the same primitives as Particles, VFX and the graph's inspector, `widgets::kit`). From top to bottom: a filterable list, the header card, a search field with filter chips, and the fields in categories.

![Materials in the shell, a category open, modified fields](../ux/img/u4/materials_expanded.png)

**The list.** A filter field (`Filter materials`) and chips `All`, `Surface`, `Standard` and `Modified` (each with its count) narrow a list of rows: an icon, the name, the file as a second line, a type badge and a dot when the material has unsaved edits. Two materials with the same name (four `StandardMaterial`s) are told apart by a number. The wheel scrolls the list when it has more than five rows; `Up` and `Down` on a focused row select the neighbor.

**The header card.** The preview (96 px), the name, an `n modified` chip, the Rust type with the shading model, the file, and **one primary button in the pillar's amber** (the Materials accent; the VFX panel's is pink and the graph's violet, `kit::KitButton`): **Save** for a material with a file (gray while nothing is unsaved, `Cmd+S` named on it), **Save as…** for one made in code, and a second `Save as…` next to a plain Save. A `StandardMaterial` has no `.mat.ron` to save and says so. Over the preview there are three controls: a **mesh picker** (sphere, cube, plane, torus), **light presets** (Studio, Sun, Rim) and **bigger / smaller**; **dragging the preview orbits** the camera around the mesh. In the headless model these are `InspectorCommand::{PreviewScene, PreviewLight, PreviewOrbit}`.

**Fields in categories.** Each field is a row `[reset ↺] label [control] [source dot]`. The categories come from the schema: `#[param(group = "Wind")]` puts a field (or a `#[texture(group = "Maps")]`) in a category of its own, in declaration order; without it a field goes by type (**Colors**, **Surface** for numbers, switches and choices, **Textures**), and the **Pipelines** are a collapsed category with an `ok`, `compiling` or `error` chip each (an error shows its first line under the row). A category is a header with a chevron, a count and a dot when something inside is modified; **a collapsed category is not spawned** (only its header exists), the ones with modified fields open on their own the first time, and what you open or close is remembered per object type (`.prism/ui.ron`). `Alt`+click opens one and closes the others.

| Type | Control |
|---|---|
| `f32`, `u32`, `i32` | number field: drag scrubs, a click types (`2*pi`, `50%`, `90deg`), a faint fill when `#[param(range = a..=b)]` gives a range |
| color (and `vec4` with `ui = "color"`) | color field (below) |
| `vec2/3/4` | vector field (X, Y, Z, W with tinted ticks, a link toggle) |
| `bool` | switch |
| enum (`#[variant]` with a `GpuType` enum) | segmented control up to four options, else a drop-down |
| `blend` | drop-down with the seven kinds, and a `cutoff` row that is enabled only while `Masked` |
| texture | the path with a *Reveal* button (read-only) |

- **Doc comments are tooltips.** The `///` comment of a field of a `#[derive(SurfaceMaterial)]` (or `ParticleModule`) struct reaches the schema (`MatSchema` and `FieldInfo` have `doc` and `group`) and shows as the field's tooltip, with the default and the shortcuts; the search field matches names, docs and categories.
- **Modified fields.** A 2 px bar in the accent and a **reset arrow** show on a field that differs from what a reset goes back to (the inherited value, else the type's `Default`); the arrow's tooltip names the default, `Shift`+click resets the whole category, `Backspace` over a field resets it, and `Materials: Reset every modified field` is a command. The **dot** at the end of the row says where the value comes from: *from file* (blue), *inherited* (violet), *overridden* (amber: an inherited value you edited), *from code* (green), *default* (gray).
- **Filters and favorites.** The chips under the search field are `All`, `Modified n`, `Favorites` and `Overrides`; `/` focuses the search field. Right click a field (or `Shift+F10` on it) for the field menu: copy, paste, reset, **add to favorites** (shown at the top and kept per object type in `UiPrefs`), copy the path, documentation. `Cmd+C` and `Cmd+V` over a field copy and paste its value as text (`1.5`, `(1, 0.5, 0)`, `#ff8800`).
- **Undo** (`Cmd+Z`, the icons in the header card, the History tab): every edit is a step, `Set rock.moss_amount` or `Reset grass.tip`, and a drag is one step (§1.4). The field menu's **Reset to file value** writes back what the file holds, and the reset arrow's tooltip names both: `Default 1.00 · File 1.00`.

![A tooltip with the field's doc](../ux/img/u4/materials_tooltip.png)

![The field menu](../ux/img/u4/materials_menu.png)

**Color field.** A color param shows a swatch, the hex and a **linear** toggle (and an eyedropper whose sampler comes in U10).
- Clicking the swatch opens the Feathers color popup (`FeathersColorInput`): a wheel, an R/G plane or an H/S plane, RGB and HSL sliders with numbers, alpha, a hex field and the recent colors. `Esc` or a click outside closes it. Edits go through `SetParam` like any other control, so the preview, the scene, the reset arrow and Save work the same.
- Clicking the hex edits it (`#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA`); `Enter` or leaving the field applies it, a bad one says why under the row and `Esc` reverts. Pasting a hex over the field sets the color.
- **linear** unfolds four number fields (R, G, B, A) for precise values and **HDR values above 1** (an emissive of `5.0`; the hex then reads `5.00 · HDR` and a `>1` chip shows).
- **Color space.** Params are **linear**; the swatch, the popup and the hex are **sRGB** (gamma-encoded), converted with the exact sRGB transfer function. The linear row shows the param's own values.
- In code: `widgets::kit::{ColorField, spawn_color_field}`; the field sends `ColorChange` (so does the gradient editor's picker, `widgets::color_picker`, which stays until U11).

**Preview.** A camera of its own renders the mesh with one directional light on its own render layer (`PREVIEW_LAYER`, 30), into an image that a `ViewportNode` shows. The mesh holds the **same** material asset the panel edits, so any `SetParam` shows in the preview on the next frame. The scene is built the first time the Materials panel is open and its camera is inactive whenever that panel (or the inspector) is not visible, so it costs nothing otherwise. A material that cannot be previewed (a type not registered with `add_surface_material_asset`, or one that no longer exists; a 2D material) shows a still tile and says why **under the card**, wrapped inside the zone. In the headless model: `InspectorCommand::PreviewMaterial(Some(id))` / `None`, and the `MaterialPreview` resource (camera, mesh, target image, status, scene, light, orbit).

**In scripts and tests.** The controls are tagged with `ParamWidget { material, name, part }` and send the same messages as before: `ValueChange<f32>` (a number or the cutoff), `ValueChange<Vec4>`, `ColorChange`, `ValueChange<bool>` and `ValueChange<usize>` (an option of an enum or the blend), `Activate` on the `SaveButton`. Because a collapsed category does not spawn its rows, a script asks for a control with `panels::materials::param_widget(world, material, name, part)`, which opens every category when the control is not there yet (it answers on a later frame), or sends `InspectorUiCommand::Details(DetailsCommand::ExpandAll)`; `DetailsCommand::{Search, Filter, CollapseAll}` do the rest.

**2D materials** (`2d` feature, prism-0cz.43). `SurfaceMaterial2d`, `SpriteSurface` and the dynamic 2D material appear in the same list and are edited the same way (sliders, drop-downs, Save, Save as, Reset, `AssignMaterial`). Their header card says "draws as 2D" (or "sprite") after the type instead of the lighting model, and the pipelines are `prism_material_<name>_2d` / `_sprite`. The preview scene is 3D, so for these the preview slot says "no preview for 2D materials" (a 2D preview is a v0.5.2 bead). Use `add_surface_material_2d_asset`, `add_sprite_surface_asset` and `DynamicSurfaceMaterial2dPlugin` (see the [2D guide](2d.md) §4); the types registered only with `add_surface_material_2d` are listed and editable, but have no file. The `material2d` example shows it: `cargo run -p bevy_prism --features 2d,inspector --example material2d`.

Note: once opened, the preview adds a second `Camera3d` to the app (inactive when hidden). Systems that use `Single<&Camera>` should filter by their own marker, as the examples do.

**Save.**
- On a material that came from a `.mat.ron`, the button uses save-back: only the changed lines are rewritten, and the comments are kept ([materials guide](materials.md)).
- On a material created in code, the button is "Save as…" (decision P2). It opens a path dialog: the field starts at `materials/<name>_inspector.mat.ron`, you type the asset path (`.mat.ron` is added if missing), a line under it says whether the file is new or already exists (Save overwrites it), and Save / Cancel (or `Esc`) closes it. The new file has all the fields and the `type:`.
- `StandardMaterial` is editable, but cannot be saved.

The **Pipelines** category shows the `prism_material_<name>_*` passes and the state of each one.

**What the card links to** (U10, prism-az1.57). Under the card: the **shader path** is a link (a click opens the WESL file in the editor, `$PRISM_EDITOR`); **Used by n entities** lists the entities that draw with the material (a `MeshMaterial3d`, a `StandardMaterial`, a dynamic material, or an `InstancedMaterial`; the inspector's own preview sphere is left out), each with **Select in scene**, which projects the entity through the 3D camera and selects that pixel as a click would (the pixel card opens on it); and **Drag to assign** is a handle you drag from the card onto an object of the scene: the object under the pointer (a ray against the bounds of the meshes) takes the material through `AssignMaterial`.

![Materials: Used by](../img/u10/grass_materials.png)

### Compute (Jobs)

The page opens on the **frame strip**: every node of the last resolved frame as a bar on one time axis, in execution order, colored by stage, with the total and the longest named (`Total 1.164 ms · longest cull_grass 0.885 ms`). Hover a bar for its stage and time, click it to select its job. The numbers are `PrismTimings`' own; on a device without timestamp queries the strip says "GPU timings unavailable on this device". Under it, the **transport**: **Pause** (`P`), **Resume** (`R`) and **Step** (`.`) act on the selected job (the same as the palette's `Pause`, `Resume all jobs`, `Step jobs one frame`).

The list is a filterable list (chips All, OK, Paused, Errors): each row has a state badge (`ok`, `pending`, `paused`, `quarantine`, `error`), and the dispatch size, the last GPU time and the error on its second line. A job in quarantine also raises a banner at the top with **Resume**.

The selected job is a header card and a Details panel with four categories:
- **Status**: the last time and the mean, minimum and maximum over the history.
- **Timing**: a chart of the last 120 timings with a y axis in ms, a line at the mean, a **hover readout** (`0.278 ms · frame 337`) and a **Budget** field: the chart turns red while the job is over it (0 turns it off).
- **Dispatch**: kernel, dispatch size, stage, resources.
- **Thread inspector**: `x`, `y` and `z` fields (as many as the dispatch has axes), **Inspect**, and the result as rows: the `watch_*` values and, per field of each element the job touched, the value before and after the dispatch, with the fields the dispatch **changed** marked.

![Compute](../img/u9/grass_compute.png)

### Buffers

The list shows the storage buffers (chips Typed, Raw, In use; the element, row count and size on the second line; pinned buffers first). The selected buffer is a virtual table with columns named and typed after the `GpuType`'s WGSL declaration (`position · vec3f`), numbers aligned to the right and the index first. Only the visible rows exist and only they are read from the GPU, so the 1M blades of `grass` cost no more than a thousand rows.

- **Columns fit their values** (prism-az1.112): a column is as wide as its widest cell or title (it only grows while you scroll, so columns do not jump), a cell that would be wider than 360 px ends with `…`, and a table wider than its box **scrolls sideways** (a sideways wheel or trackpad gesture, or the bar under the rows). Nothing is clipped without a way to see it; the layout walker checks the cells at three widths.
- **Row** field: go to a row (the window scrolls there and selects it). **Copy row** (`Cmd+C` on the selected row) puts one line of tab-separated values on the clipboard.
- **Copy CSV**, **Export CSV** and **Export JSON** take the rows in view; the files go to `.prism/exports/<buffer>_<first>-<last>.csv` and a toast names the path.
- **Pin** keeps a buffer at the top of the list.
- A buffer with no reflection (made outside `GpuAssets`) has a **format** field: `f32x3, u32, f32` decodes its bytes (types `f32`, `u32`, `i32`, with `x2` to `x4`; packed, no padding), remembered per buffer.
- A histogram of any `f32` column of the rows read (**Next column** cycles), with its range on the y axis; the NaN/Inf count in the rows read turns red when it is not zero.

![Buffers](../img/u10/grass_buffers.png)

A buffer created without `BufferUsages::COPY_SRC` cannot be read back: the page says "not readable", names the fix (`Add BufferUsages::COPY_SRC where it is made`) with a copy button, and the info line keeps "not readable (no COPY_SRC)". `GpuBuffer`s, `MaterialGlobals` and the instance arrays have `COPY_SRC`; add it with `GpuBufferDesc::add_usage(BufferUsages::COPY_SRC)` if you override the usage.

### Dependencies

The `prism_graph` DAG (jobs, render systems and consumer materials) drawn with **the node canvas in read-only mode**: the same pan, zoom, wires and boxes the shader graphs use, a header color per kind (dispatch, render, consumer) and, on a box, **one input per incoming edge named after its hazard** (`RAW buf6`, `WAR buf7`, `WAW buf8`). The layout is Tidy's, run once when the graph is built. Nothing edits it (the session rejects every command but the selection): a click selects the node and its job (or material) becomes the selection of its page, a double click opens it, `F` or **Fit** frames the graph. A table above the canvas lists the nodes in execution order with their last GPU time. Under the hood `prism_inspector_core::dag::build` turns the snapshot into a `prism_nodes::Graph` and `GraphEditor::open_read_only` keeps it.

![Dependencies](../img/u9/grass_dependencies.png)

### Textures

The list (chips **All**, **2D**, **Volumes**, **Targets**; the font atlas pages are hidden until the **Font atlases** chip is on) shows the live `Image`s with their size and format; the selected one has a card (format, size, how a shader views it, CPU copy or GPU only, who uses it), a toolbar, the viewer and a **pixel context**.

![Textures](../img/u10/grass_textures.png)

**The viewer** zooms with the wheel **at the cursor** (the texel under it stays under it), pans with a drag, and from 2x up reads the nearest texel so texels are crisp. `+` and `-` zoom, `0` or `F` fit, `1` to `4` set 1x to 4x, `[` `]` change the mip, `,` `.` the layer (with the cursor over the viewer); the toolbar and the palette (`Texture: Fit in the view`, `Texture: Zoom to 1:1`, ...) do the same. The zoom is remembered per texture. The viewer draws:
- 2D textures with a sampler (`Rgba8`, `Rgba16Float`, `R8`, ..);
- 2D textures a sampler cannot filter (`R32Float`, `Rgba32Float`), with `textureLoad`; a single-channel format is drawn gray;
- 2D **array** textures and **3D** textures, one **layer** or **slice** at a time.

Integer and depth formats, cube maps and 1D textures have no viewer ("no viewer: ..." says why), but the readout still works.

**Channels** are chips: `R G B A` toggle (**Shift+click solos** one; solo of the only one on shows all again; `A` alone shows alpha in gray), `RGB` shows the colors with alpha ignored, `Lum` shows the luminance. **Checker** puts a checkerboard behind transparent texels (otherwise black) and **Tile** repeats the texture outside its edges. **Exposure** is a number field in EV; **Fit EV** brings the brightest texel of a float image with a CPU copy to 1. **Mip** is a segmented control (up to four levels) or a number field.

**The pixel context** sits beside the image: the 5 by 5 neighborhood of the texel under the cursor magnified (a second viewer of the same texture, nearest-neighbor), the coordinates, the value of each channel in the format's own terms (floats with four decimals, integers as integers, and after a dot the byte of an 8-bit Unorm format), where the value came from (`CPU`, `GPU`, `reading…`) and **Copy**. A click on the image pins the texel (a second click lets go). The manual row (x, y, layer or slice, mip, **Read**) reads any texel, which is how a format with no viewer is read.

**Texel readout.** With the cursor over the image, or with the manual row, the value comes from:
- an image with a CPU copy that tracks the GPU (loaded from a file, filled by code): the CPU, immediately;
- everything else, **from the GPU**: render targets and storage textures (their CPU copy is only the initial fill), any `mip > 0`, images without CPU data, formats `Image::get_color_at` does not know. A one-thread compute pass `textureLoad`s the texel into a 16-byte buffer, which is mapped without blocking, so the value arrives 2-3 frames later (`reading…` until then, `GPU` after). It needs `TEXTURE_BINDING` in the image's usage (a render target always has it) and not `COPY_SRC`; 2D, 2D array and 3D textures of float, integer and depth formats are supported. Only the channels the format has are shown.
- When it cannot read the texel, the readout says why (out of range, no `TEXTURE_BINDING`, cube map, multisampled, ..) instead of failing.

Every app with text has font atlas pages (Bevy's `FontAtlasSet`, 512×512 `Rgba8UnormSrgb`): white glyphs with coverage in alpha, the rest transparent, so in the viewer they are almost all checkerboard. That is why they are hidden by default and why the initially selected texture is the first 2D one that is not an atlas.

Not built yet: **A/B compare** (a split divider or a difference mode between two textures) and a thumbnail column in the list (bead prism-az1.113).

### Nodes

The shader graph editor (sessions G5 to G9 and U7, [`shader-graph.md`](shader-graph.md) section 10). It is called Nodes because "Graph" is the GPU DAG above. The tab is the **Graphs** list (a filter field, kind chips, one row per `.pgraph` under the asset folders with its file, its kind and a dot for unsaved edits) and the card of the open graph (**Open workspace**, **Save**, **Save as...**, **New graph...**, **Rescan files**). A click on a row opens the graph in the editor; a **double click or `Enter`** opens its **workspace**. While the workspace is open the tab holds the **main preview** over the **selection inspector** instead.

| Part of the workspace | What it is |
|---|---|
| the toolbar | the breadcrumb and the graph's kind, save, undo, redo, tidy (`Shift+T`), minimap, previews, data flow, the view menu, the compile chip, pause compile, the zoom, maximize, close |
| the blackboard | the properties by section; click selects, Alt + click selects where used, a double click renames, a drag onto the canvas adds a Property node, `+` adds one, the filter and **Unused** narrow it |
| the canvas | the nodes and wires (the sections below) |
| the drawer | **Problems** (each with **Select node** and a fix button), **Code** (the generated WESL, marked lines, **Copy**), **History** |
| the main preview | orbit, the wheel, mesh, light preset, background, size; renders on demand; its choices are saved in the file |
| the selection inspector | the graph's settings, or the selected node's, group's, note's, wire's or property's controls, as collapsible categories |

`Shift` + `1` shows or hides the blackboard, `Cmd` + `J` the drawer, holding `\` is the **peek**, and the view menu switches to **Overlay**. The old tab's sections (Properties, Settings, Problems, Code, Preview) are these zones.

![The workspace on texture_chain](../ux/img/u7/real_workspace-texture-chain.png)

#### Previews

Every node that has a value can show it (session G7). In the canvas a node has an **eye** in its title bar and, when the eye is open, a **thumbnail** under its ports: the node's own output, drawn on the UVs of the material, so a chain of texture effects shows what each step does.

![A texture-effect chain with a thumbnail on every node](../img/v0.7.0/shader-graph-preview-chain.png)

| What | How |
|---|---|
| the eye | click it to show or hide that node's thumbnail. Outputs, constants and reroutes have none (or a closed one), a node that reads a number property neither; a texture property, every other node, an open one |
| **S** / **L** on the thumbnail | small (64 px) or large (160 px, drawn from a 128 px tile) |
| the **□** / **○** button | the thumbnail is drawn on a quad (the default for UV, noise and textures) or a sphere (the default for what reads a normal, the view direction, or a light) |
| **Previews** in the toolbar | the global switch |
| **Pin preview** in the inspector | puts the selected node's value on the **main preview**, like Unreal's Start Previewing Node, until **Show material** on the picture (or the button again) |
| **Light direction** (under the main preview) | azimuth and elevation of the light a light node is shown under (a `LightOutput` chain gets one directional light and the sphere's normal) |

**The choices are in the file.** A node's eye, size and shape (when it has its own) and the light and the default size are written into the `.pgraph` on Save (`look: (eye: false, size: Large, shape: Sphere)` on a node, `preview: (light: (az, el), size: Large)` on the graph), read back the first time the graph is looked at, and never reach the compiler: they are editor state, like a node's position.

A thumbnail shows a scalar as gray, a `vec2` as `rg`, a `vec3` as `rgb`, a `vec4` over a checkerboard (so alpha is visible), a texture node as the texture at its UVs, an integer as a color per value and a bool as black or white. A value outside `[0, 1]` is clamped and **hatched in orange** where it was out. A node that cannot be drawn says why on its slot: it is in the vertex chain, reads a `Varying`, uses screen-space derivatives or reads the scene (`depth`, `normal`, `color`), or its type has no picture (a matrix). A `Post`, `Particle`, `Light` or `Subgraph` graph, and a graph with a typed host, has no thumbnails, and the tab says why.

![The material sphere showing the value of one node](../img/v0.7.0/shader-graph-preview-node.png)

What they cost: **one pipeline for the whole graph** (the thumbnails are one `switch` over the instance tag, so the number of nodes does not matter). A value edit (a param, a texture, the light) is a uniform write; a wire, a constant or a label recompiles it once, 200 ms after the last change; moving a node, selecting and panning recompile nothing unless a node enters the view that has no tile yet. Only the nodes in view get a tile (32 at most), and a closed canvas has no tiles and an inactive camera. The thumbnails read the values and textures of the material that follows the graph (a `.pgraph` loaded as a material, or a `.mat.ron` with `graph:`), or the graph's own defaults when none does.

`PRISM_INSPECTOR=Nodes` opens the inspector on this tab. The example `graph_editor` shows it working (`PRISM_CANVAS=1` also opens its graph and the canvas at startup); the example `graph_basics` builds a material from scratch with commands and saves it to a temporary folder.

**The canvas** is an overlay over the rest of the window; the inspector column stays visible at its right. **Maximize** switches between the inset overlay and the whole area left of the inspector, **Frame all** fits the graph, **Save** saves, **Note** adds a sticky note, and `Esc` (or **Close**) closes it. A closed canvas costs nothing: its systems skip it.

![The canvas with a graph built on it](../img/v0.7.0/shader-graph-editor-built.png)

A graph of real size is the acceptance demo's rock, 71 nodes with a thumbnail on each (`graph_editor` opens it from the list; the zoom is 0.4 so the bodies show), and a light graph is nodes too (`LightInput`, `Dot`, `Posterize`, `StandardLight`, `LightOutput`):

![The 71-node rock graph in the canvas, with thumbnails](../img/v0.7.0/shader-graph-rock-canvas.png)

![A light graph authored as nodes](../img/v0.7.0/shader-graph-light-graph.png)

#### Keys and gestures

| Gesture | Effect |
|---|---|
| middle drag, or Space + drag | pan; **released while moving it glides** for about 140 ms (not under reduced motion) |
| wheel | zoom around the pointer, **eased** (it settles in about 70 ms); 0.25 to 2, to 3 on a scale-factor-2 display |
| two-finger scroll (trackpad), pinch | scroll pans (the OS carries the momentum: no second glide), with Cmd or Ctrl it zooms; pinch zooms around the pointer |
| `+`, `-`, `0`, the arrow keys | zoom around the center, reset the zoom, pan 64 px (`Shift`: 256) |
| `Ctrl` + `M` | the **minimap**: by itself when the graph does not fit, always, never |
| drag from an output port | a ghost wire; drop on a port (or on a node: its first input the value fits) to connect |
| drop that wire on empty canvas | the search, filtered to the nodes that take that type; the one you pick is added and connected |
| drag from a connected input | picks the wire up: drop it on another input to move it, on empty canvas to delete it |
| double click on a wire | inserts a `Reroute` there |
| click, Shift or Cmd + click | select, extend the selection; a click on a wire selects the wire |
| drag a node | move the selection (snaps to 8 canvas units, and **smart guides** pull it onto the edges and centers of the visible nodes within 6 px; `Alt` turns both off) |
| the chevron in a title bar, `H` | fold the node to its connected ports, then to its title bar, then open again (`Alt`+click folds the whole selection). View state: it is not saved in the graph |
| `Cmd` or `Ctrl` + right drag | **the cut stroke**: every wire it crosses is marked and deleted when you let go, as one undo step |
| `Alt` + click on a port | detaches its wires (one undo step) |
| right click on a node, a port, a wire or empty canvas | the context menu of what is under the pointer ("Add node..." opens the palette) |
| rest the pointer on a port, a title bar, the eye, the chevron or a wire | a tooltip: the port's type and the type that arrives (`f32 → vec3`), the node's description or its problem |
| drag a group's title bar | moves its nodes (the frame is derived from them) |
| drag a note, drag its corner | move it, resize it |
| drag on empty canvas | marquee selection |
| Space (a tap), `Tab` (Blender map: `Shift+A`) | the **quick-add** (chips, recents, favorites, docs pane, synonyms, typed numbers; a right click on empty canvas opens the context menu, whose first entry is "Add node...") |
| `M` | mute the selection: its consumers read the first input that fits (graph semantics, saved as `mute: true`); the node shows a hatched header and dashed wires |
| `Shift` + `T`, `Shift` + `S` | **Tidy** (the whole graph, or the selection when it holds two nodes or more) and **Straighten** the selection |
| double click a title, a group's title or a note, `F2` | rename in place (a note is multi-line: Cmd + `Enter` commits; `Esc` cancels) |
| double click a subgraph node | enter it (the breadcrumb gains the parent; `Esc` or a click on it returns) |
| `F1`, `?` | the node's documentation, the shortcuts overlay for the key map in use |
| a click on a selected group's color dot | sets its color |
| a number, vector, color, checkbox or text field inside a node | edits that constant, the mask of a `Swizzle`, the condition of a `StaticSwitch`, the property a node names |
| `Delete` | delete the selection (a selected group is ungrouped, a selected note deleted) |
| `F`, `A` | frame the selection, frame everything |
| `N` | a sticky note at the pointer |
| Cmd + `Z`, Cmd + Shift + `Z`, Cmd + `A` | undo, redo, select all |
| Cmd + `C`, `X`, `V` | copy, cut, paste the selected nodes as a RON fragment through the system clipboard (pastes at the pointer) |
| Cmd + `D` | duplicate the selection |
| Cmd + `G`, Cmd + Shift + `G` | group the selection (a titled, colored frame), ungroup |
| Cmd + `S` | save (also in the tab while the canvas is closed) |
| `Esc` | close the canvas (the palette first) |

Keys act on the canvas when it is open and no text field has the focus.

**What a node shows** (session U6, `docs/ux-overhaul-proposal.md` §4.2): a title bar tinted by the node's **category** (from the library's `@node(category = ..)`, so `Noise` is fuchsia, `Color` orange, `Texture` rose) with its icon, the title and, in the tertiary color, the label you gave it; the chevron and the eye; a row for each port with its name; the inline value of an unwired input as a small field (live controls on the selected node and the one under the pointer, text on the others); a preview that is a **hatched skeleton until it has been drawn**, never a black square. Ports are colored by type **and shaped by it**: float a filled circle, integers a ring, `bool` half filled, `vec2` a square, `vec3` a square with a bar, `vec4` and color a square within a square, matrices a hollow diamond, textures a diamond, unknown a hollow circle. A required input that nothing arrives at is a **hollow red ring**. Wires are 2 px at any zoom; the wires of the selected nodes brighten and the rest dim, a selected wire is the graph's accent, and a wire that needs a conversion shows its badge (`f32 → vec3`) only when hovered, selected or from zoom 1.25. **Dashes travel along the wires of everything downstream of `Time` and `SinTime`** (`Compiled::animated`, free on the CPU, at most 120 at once, still under reduced motion); "Show data flow" in the empty-canvas menu makes all of them flow. A node under the pointer raises its border and a port under it grows 20%. Below a zoom of 0.4 a node is its title bar, its category icon and a tick for each port (you cannot wire; select, move and delete still work). A node with a problem has a **badge** on its title bar and a red (error) or amber (warning) border, and the port it is about has a red ring. The **minimap** (200 by 128 px, bottom right) draws every node in its category color and the area the canvas shows: drag that rectangle, click to recenter, wheel to zoom.

The canvas keeps a graph's zoom, offset and folded nodes when you close the inspector and open it again. What it costs at 200 nodes (`PRISM_UI_BENCH=1`, release): at most +0.5 ms idle, at most 30 entities per node (about 15), panning at most +0.4 ms over idle, the minimap at most 0.1 ms and 3 entities, the guides at most 0.1 ms, the wire flow nothing on the CPU; a node the view does not reach is not spawned at all.

**The controls** of a node are Feathers widgets: a number input (type, drag to scrub, arrows) for a float or integer constant, a vector row, a color swatch with its popup, a checkbox, a text field for the mask, the condition and the label (committed with Enter or when it loses the focus), a drop-down for the property a node reads. They are inside the node box for what fits (a constant's value, an unwired input's number or color, the mask, the condition, the property) and in the tab, for the selected node, for all of it (and the label). An unwired input shows the port's default dimmed; editing it sets an inline constant. **Promote to property** (a button on a `Const` node, and `-> param` next to an inline constant) turns the constant into a `Param` with the same value: the node stays, only the layout changes, once. A refused edit (a mask `xg`) changes nothing and the field goes back to what the graph has.

![A group, a sticky note and the Code view](../img/v0.7.0/shader-graph-editor-groups.png)

**Groups and notes.** Cmd + `G` groups the selected nodes; the frame is **derived** from the nodes (moving a node never edits a group; deleting the last member removes it), has a title and a color (a choice of six) edited in the tab. A note is a sticky note: its text is edited in the tab (one line), and it moves and resizes with the pointer. Both are editor state: they never recompile the graph.

**The Problems list** shows `GraphDiagnostics` of the open graph (immediately, before the debounce), the errors of the generated text that the source map turned back into a node, the problems of the subgraphs and the shared light graph (each under its own file: the button opens that file and selects the node), a dependency that does not parse, and the node library's scan errors and notes (a module that does not parse keeps its last good nodes; the user's scan notes are warnings; the built-in libraries' are not listed). The same errors are raised as `ShaderError`, so the Errors panel and the overlay see them. A `graph::contract` warning that a world-space normal (`Normal From Height`, `Input(world_normal)`, a world `Transform`) reaches `SurfaceOutput.normal` while the material reads it as tangent space offers **Set normal space: World**, one click (one undo step). A `graph::stage` error of a surface value that a light chain cannot have offers **Route through custom**, one click (when it cannot apply, the reason is shown: a consumer that the surface chain also reads, several outputs read, a used `custom`).

![The Problems list, an error badge on the node](../img/v0.7.0/shader-graph-editor-problems.png)

**The Code view** is the module of the last good compile. **Show code** on a node expands it and marks the lines the node wrote (through the source map; a node the compiler merged into another one, same op and same inputs, marks the representative's lines). While the graph has errors it shows the last version that compiled, and says so.

![The Code view with the selected node's line marked](../img/v0.7.0/shader-graph-editor-code.png)

**Convert to code** and **Publish as node** (section 4.3 of the [proposal](../shader-graph-proposal.md), [guide](shader-graph.md#12-export-convert-to-code-and-publish-as-node)) write files next to the graph (`<name>.wesl` and the Rust snippet `<name>.rs`) or under a node library root (`nodes/<function>.wesl`) through the same `MatSaveStore` as Save, and say what they wrote on the Save line; **Convert to code** works for every kind of graph, **Publish as node** only for a subgraph (and rescans the node roots so the palette lists it).

![The Nodes tab after Convert to code: the Save line names the two files](../img/v0.7.0/shader-graph-convert-to-code.png)

**Save** writes the canonical text of the graph (nodes sorted by id, one node per line) atomically through the `MatSaveStore`, remembers its hash in `SavedHashes` (so the file watcher's echo changes nothing: 0 pipelines) and applies what was waiting. The unsaved marker is the `*` in the list and the overlay's title. A hand-written file with `//` comments is rewritten canonically on its first save and the tab says once that the comments were dropped (use notes). **Save as...** writes a copy under a new path and shows it; **New graph...** makes an empty surface graph (with its `SurfaceOutput`) at a path; it has no file until it is saved. A material that came from a `.pgraph` has **Save as instance...** in the Materials panel: a `.mat.ron` with `graph:` and only what differs from the graph's defaults.

**When an edit reaches the material** (the live-compile policy): a **value edit** (a param's default, a range) reaches the materials at once, with no new pipeline; a **structural edit** (a wire, a constant, a label, a property added or retyped, a setting that is part of the pipeline) waits 175 ms after the last change, so dragging a slider or typing never compiles a shader; **Pause compile** holds structural edits back (the graph still compiles, so Problems and the badges follow; Save applies what waits). A graph with errors applies nothing: the last good version keeps drawing. A layout change builds a new material definition and swaps it atomically (the generated module and the material reach the renderer together), keeping what you set on the material (an override, a texture).

A wire is never made if it would close a loop, if the port does not exist, or if the input fails the type check (the canvas does nothing and the model says why). One gesture is one undo step (a drag, a move, a wire, a typed number), up to 100.

**The model has no UI**: `prism_inspector_core::graph::{GraphEditor, NodesPanelCommand}` (`AddNode`, `AddOp`, `Connect`, `Disconnect`, `Reconnect`, `SetConst`, `SetLabel`, `SetOp`, `Promote`, `AddProperty`, `RemoveProperty`, `RenameProperty`, `SetProperty`, `SetSettings`, `SetName`, `Move`, `Delete`, `Copy`, `Cut`, `Paste`, `Duplicate`, `Group`, `SetGroup`, `Ungroup`, `AddComment`, `SetComment`, `DeleteComment`, `InsertReroute`, `RouteThroughCustom`, `SetNormalSpace`, `FillFromHost`, `New`, `Save`, `SaveAs`, `ConvertToCode`, `PublishAsNode`, `FlushCompile`, `SetPaused`, `Undo`, `Redo`, `Open`, the selections). Each command edits the graph and recompiles it; `ApplyGraph` applies the result under the policy above. What the tab draws is data too: `node_controls`, `panel_control`, `problems` and `code_view`. Scripts and tests send the same messages the canvas does (`tests/graph_tools.rs`, `tests/graph_apply.rs`, `tests/node_canvas.rs`, `tests/node_canvas_pointer.rs` with real `PointerInput`, `tests/nodes_panel.rs`, the `graph_editor` and `graph_basics` examples).

### Problems (formerly Errors)

Everything that is wrong, in one filterable list with chips by severity and by source (the counts are on the chips) and a filter field. A toolbar above it groups the rows **by source** (a header per group; the toggle is `Group by source`), says how many errors and warnings there are, and **Clear**s the collected errors. With nothing wrong the page says "No problems. Shaders, pipelines, GPU and jobs are being watched."

| Source | Where it comes from |
|---|---|
| shader | the gate and validation (file:line:column) |
| pipeline | pipelines in `Err` in the `PipelineCache` |
| GPU | wgpu errors delivered to Prism's handler |
| job | `JobStatus::Error` |
| graph | the open shader graph's Problems (the same list as the Nodes drawer, with its fixes) |
| asset | an asset that did not load, a node-library module that does not parse |

The selected problem's card shows the owner, the location, the whole diagnostic and its actions: **Open file:line** (the editor: `$PRISM_EDITOR`, with `{file}`, `{line}` and `{col}`; the default is `code -g {file}:{line}:{col}`), **Select node** (a graph problem: selects and frames it in the Nodes tab), **the fix** when the model offers one (`Fix: use xy` for a bad swizzle, `Set normal space: World`, `Route through custom`: one `NodesPanelCommand`, the same the drawer sends), **Restore** for a material in quarantine, and **Copy**.

![Problems](../img/u9/grass_problems.png)

### Particles

The panel lists the registered `ParticleModule` types (`add_particle_module::<M>()` or `add_vfx_module::<M>()`) with their assets, and edits the selected asset **live**: every control writes the field by name into `Assets<M>`, so the next frame's simulation step bakes it into the module's params uniform (a uniform write, never a pipeline rebuild). It is the same **Details control set** as [Materials](#materials): a filterable list (`All`, `Unsaved`), a header card, a search field with filter chips, and the fields in categories.

![The Particles panel](../ux/img/u4/particles_520.png)

- **Categories** come from the module schema: `#[param(group = "Motion")]` (also on `#[curve]`, `#[gradient]` and `#[texture]`), else *Parameters* (numbers and vectors), *Colors*, *Over life* (curves and gradients) and *Textures*. Collapsed means not spawned.
- **Controls** by type: a number field (a range draws the fill), the [color field](#materials), a vector field, a switch for a `bool`, and the two editors below for a curve and a gradient (inline, folded under their row until U11 makes them popovers). A struct or a vector curve is shown read-only (`Edited in the .vfx.ron`).
- **Doc comments** on the module's fields are the tooltips (`FieldInfo::doc`), and `group` is `FieldInfo::group`.
- **Reset arrows** go back to `M::default()` (a module registered with `add_particle_module_default`), for a curve too; the dot says *edited* (amber: unsaved edits or a value that differs from the default), *from file*, *default* or *from code*.
- **The header card** has the module's name, an `n unsaved` chip, the type and shader, the file, a strip with the capacity and the live particles (`4,096 capacity · 1,203 live`, from `ParticleDiagnostics`), the primary **Save** or **Save as…** in the VFX pink (gray while nothing is unsaved) and a **Sweep marker** switch that moves a preview marker along `t` in every curve and gradient editor, as a particle ages.
- **In scripts and tests** the controls carry `ParticleField { module, asset, name, part }` and send `ValueChange<f32>`, `ValueChange<Vec4>`, `ColorChange`, `ValueChange<bool>`, `CurveChange` and `GradientChange`; `panels::particles::particle_widget` opens the categories like `param_widget`.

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

**Save-back and "Save as".** A module of a `.vfx.ron` effect shows a dot in the list and an `n unsaved` chip in the header card when it differs from its file, with the fields named under the **Save** button; Save writes the effect's file (`prism_vfx::save::save_vfx`) and changes **only the lines that differ** from what the `inherits:` chain says: a value the file already has is rewritten in place, a missing one is added to the nearest struct, in the style of its neighbours, comments and order stay, the parent is never written, and a save with nothing to write does not touch the file. The same save writes the effect's **spawners** (the whole `spawn: [..]` list of an emitter that differs) and **parameter defaults** (`params: { "name": Float(..) }`), which the VFX panel edits (see there). A module built in code has no file: **Save as…** opens the path dialog and writes a new `.vfx.ron` with one emitter of that module and every field (`prism_vfx::save::save_module_as`; `inherits:` it from another effect, or add a spawner). The module must be registered with `add_vfx_module_data` (a `Default`). Writing the file makes the asset server reload the effect (with `hot_reload` on); the save records the hash of what it wrote, and a reload that brings back exactly that text is recognized as **our own echo**: an edit made while it was on its way is put back instead of being undone (`VfxSaves::{self_reloads, restored_fields}`). Any other reload is an external edit and wins, as before. The files go through `MatSaveStore`, the store of the materials' save-back, so a test points both at a temporary folder. Not saved: an effect's renderer settings and tracks (prism-9g0.55) and a code-built `Vfx` as a whole (prism-9g0.33.10, after v0.6.0).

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

### The pixel inspector and the view modes

The Debug bar is gone (U3): its view mode, NaN detector and "1st NaN" are in the status bar and the palette (section 1.1). A click on the scene selects a pixel (the report is a readback, 2-3 frames) and **the pixel card** opens near the click (U10):

![The pixel card](../img/u10/grass_pixel_card.png)

- the position, a **swatch** with the color the pixel was drawn with as **linear**, **sRGB** (hex) and **HSV**; the swatch is a **drag source**: drop it on a `ColorField` to copy the color;
- the visible fragment's **depth** (reversed Z), final **normal**, **material** (name and id), **shader** (variant and pass), **instance and tag**, and **how many fragments** landed on the pixel and which one is visible. The entity is not in the record (the GPU knows the instance, not the entity; bead prism-az1.114);
- a warning chip with the **fields that hold NaN or Inf** (`NaN or Inf in roughness`) and, with the detector on, how many fragments on screen do;
- the **history**: the last eight pixels, newest first; a click on one selects it again.

The card drags by its header, collapses (chevron) and closes (`x`); the next click on the scene opens it again. The summary of the pixel is also the tooltip of the pixel in the status bar.

**The eyedropper.** The pipette next to a color field arms the eyedropper (a toast says so; `Esc` cancels): the next click on the scene selects its pixel and, when the report arrives, the field takes the fragment's final color and sends the same `ColorChange` as any edit (so a material's color is a `SetParam` and an undo step).

**The legend.** While a view mode other than `Lit` is on (the status bar chip, `F5`, the palette), a card at the bottom left of the scene names the mode, says what a pixel shows and gives the **key**: a ramp with its scale (Roughness 0 mirror to 1 chalk; Overdraw 0 to 10 fragments; Complexity 32 KB blue to 256 KB red on a log2 scale) or swatches (Normals +X, +Y, +Z; NaN magenta; Material id). The text of each mode is `DebugView::legend()` in `prism_debug`.

![The legend of Complexity](../img/u10/grass_legend_complexity.png)

## 3. Errors as toasts

A new error appears as a toast of the kit (§1.4), with the inspector open or closed:
- the title says what failed (`Shader rejected`), the detail says which, where and why (`material grass · materials/grass.wesl:42:9: expected ;`), and a count `×3` grows while it repeats;
- at most three show, bottom right above the status bar; an error toast stays until the error is fixed (it leaves the log) or you dismiss it;
- `Open` shows the error in Problems.

Example: save an invalid `.wesl` while the game is running. The gate rejects the source, the material keeps the last good source, and the toast says where the error is.

**Quarantine.** With the `debug` feature, a GPU validation error that has an owner is handled like this:
- the handler returns `Ignore`, so the app does not close;
- the job gets `Paused` + `Quarantined` and `JobStatus::Error("quarantine: …")`;
- "Resume", in the Compute page, lifts the quarantine.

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
- **Owners and clearing.** Every entry has an `owner`: Prism's subsystems spell it as Problems shows it (`material rock`, `shader materials/rock.wesl`, `kernel cull`, `job grass_cull`, `post bloom`, `no owner`); a host uses a string id of its own (`ErrorEntry::host("studio", "build failed")`). A host clears only what it owns, and Problems and the tab badge follow on the next refresh:

  ```rust
  fn on_build_done(mut log: ResMut<ErrorLog>) {
      log.remove_by_owner("studio");                       // all of the host's entries
      log.remove_where("studio", ErrorSeverity::Warning);  // only its warnings
      let key = ErrorEntry::host("studio", "build failed").key();
      log.resolve(&key);                                   // one entry, by (source, owner, message)
      log.push_with(ErrorEntry::host("studio", "deprecated field"), ErrorSeverity::Warning);
  }
  ```

  `remove_by_source(ErrorSource)` removes a whole source; `clear()` still forgets everything. A Prism entry (a shader error of `material rock`) survives a host's `remove_by_owner("studio")`.
- **Fixed means gone.** Prism removes its own entries when the cause is fixed: a shader or asset error when `PrismAssetReloaded` says its file reloaded cleanly (see the reload signal in `docs/guide/materials.md`), and a pipeline error when every pipeline of its owner is ready again (for example the "shader not loaded" a pipeline reports while its shader is still loading).

## 5. Check script (`PRISM_INSPECTOR_CHECK`)

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=1160 PRISM_INSPECTOR_CHECK=1 \
  cargo run -p bevy_prism --features inspector --example grass
```

After the normal `grass` captures, the script:
1. opens the six panels and checks that they were populated, and then runs the **shell phase** (`support/shell_check.rs`): each group by key (`Ctrl+1` to `Ctrl+6`) and by the palette, a real pointer drag on the zone's splitter (the zone gets 100 px wider), ten commands through the palette with their effects checked, and the pictures of the shell (`shell_*.png`);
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

#### The key maps (§4.9)

The default map is Prism's; **Blender** and **Unity Shader Graph** (Settings, or Cmd + `K` then "Key map: ...") change only the keys that differ and never remove a default (`Tab` still opens the quick-add in the Blender map).

| Action | Prism (default) | Blender | Unity Shader Graph |
|---|---|---|---|
| Add node | `Tab`, a Space tap, right click | `Shift+A` | Space, right click |
| Delete | `Delete`, `Backspace` | `X`, `Delete` | `Delete` |
| Duplicate | Cmd + `D` | `Shift+D` | Cmd + `D` |
| Mute | `M` | `M` | `M` |
| Fold ports | `H` | `Ctrl+H` | the chevron |
| Toggle preview | `P` | `Shift+H` | Cmd + `T` |
| Group, ungroup | Cmd + `G`, Cmd + Shift + `G` | `Ctrl+J`, `Alt+P` | Cmd + `G`, Cmd + `U` |
| Frame selection, all | `F`, `A` and `Home` | `Num .`, `Home` | `F`, `A` |
| Tidy, Straighten | `Shift+T`, `Shift+S` | (Prism's) | (Prism's) |
| Rename, docs, shortcuts | `F2`, `F1`, `?` | (Prism's) | (Prism's) |
