# Spike P0: host one panel without the shell

Studio request P0 (`prism-studio/docs/studio-ux.md` section 14): can a host mount one Prism panel
into a node it owns, with no shell (header, tab strip, zone, drawer, status bar), and keep the
panel's systems, commands, toasts and undo?

## Verdict: GO with changes

Materials runs in a plain host `Node` with `InspectorPlugin` added and never opened. The change
needed for that is small (about 120 lines). The panels are not yet "contract" panels, though:
they are singletons that read the shell's page registry, `InspectorUi`, and in places the shell's
metrics. Stage 2 (P2 to P5) is real work, but nothing found here blocks it.

## What was built

* `prism_inspector::mount::{mount_panel, unmount_panel}` (`crates/prism_inspector/src/mount.rs`).
  `mount_panel` builds the panel's page under a host entity, marks it ready, runs the page hooks
  (`run_ready_hooks`, factored out of the shell's `drive`), and flips the three gates the shell
  normally flips in `set_open`. It returns the page body entity.
* `InspectorUi.hosted` plus `panels::panels_active` (run condition `open && (shell || hosted)`)
  replace `ui.open && ui.ui.is_some()` for the Materials, Compute, Buffers, Textures, errors,
  VFX and Particles systems.
* Example `crates/prism_inspector/examples/host_one_panel.rs` (a window: host-drawn bar plus a host
  slot with Materials in it; `HOST_ONE_PANEL_CHECK=1` verifies and exits 0). Test
  `crates/prism_inspector/tests/host_one_panel.rs` (headless GPU test, skips without an adapter).

```rust
app.add_plugins((.., InspectorPlugin));          // registry, services, panel systems; never opened
let slot = world.spawn(Node { flex_grow: 1.0, flex_direction: FlexDirection::Column, ..default() }).id();
let body = mount_panel(world, Panel::Materials, slot).unwrap(); // the panel fills `slot`
// a tab switch, a closed dock:
unmount_panel(world, Panel::Materials);          // despawns the page, the model stays
```

## Evidence

* Example check: Materials' fields build inside the host slot, `InspectorUi::shell()` is `None`, a
  `ShowToast` is accepted by the kit (`Toasts` not idle). `host_one_panel: OK`.
* Test: mount, `SelectMaterial`, the `amount` field appears; a `ValueChange<f32>` on it reaches the
  material (`0.75`) through the panel's observers and the core's `SetParam`; `UndoStack` records
  it; `InspectorCommand::Undo(UndoScope::Material(id))` restores `0.0`; unmount despawns the page
  and clears `open`. No screenshot taken.
* `scripts/gate.sh --configs inspector --steps clippy`: clean. Not run: the full suite.

## What broke, and why

Found by running, in the order hit:

1. **The model was empty.** `InspectorCorePlugin` refreshes `InspectorModel` only while
   `InspectorEnabled` is true, and only the shell's `set_open` flips it. A hosted panel with the
   shell closed lists nothing. `mount_panel` now sets it (a host that mounts two panels needs a
   count, not a bool).
2. **The panel systems never ran.** Their run condition is `ui.open && ui.ui.is_some()`, and
   `ui.ui` is `Option<ShellEntities>`, `Some` only with the zone built. Fixed with `hosted`.
3. **Pages come from the shell's `drive`**, which returns when there is no host entity, three
   frames, a skeleton, `ShellState.pending`. `mount_panel` calls `build_page` directly (it is
   `pub(crate)`, so mounting lives inside the crate) and skips the skeleton.
4. **Held handles.** Not a hosting issue: the model lists only assets someone holds a handle to.

Found by reading, not fixed (they still assume the shell; each is a one-line `panels_active` or a
real change):

* `InspectorUi.panel` is "the current page", one at a time. Mounting a second panel changes it,
  and `preview_sync` and the Materials save/reset handlers check `ui.panel == Materials`. Two
  hosted panels at once break this. Panel state is also `Resource`s (`MaterialsPanel`,
  `ComputePanel`...). Two docks showing two panels need P7's per-instance state, or at least
  `panel` becoming "set of visible pages".
* Still gated on `ui.open && ui.ui.is_some()` (25 places outside `shell/`, some listed): the
  material links, the pixel card, the legend, the Nodes workspace (`canvas_open`) and
  `pixel_card` reads `ui.root()` (the zone) to place itself.
* `ShellMetrics`/`ShellLayout` (zone width) are read by `pixel_card` and the Nodes workspace
  ("a root left of the zone"). Hosted, those widths are 0, so overlays place against the window.
* **Undo keys.** `Cmd+Z` and the History tab are the shell's (`shell/keys.rs`, `HostHistory`).
  Hosted, nobody listens: the panel's steps are recorded in `UndoStack`, and only a message can
  undo them (the test does exactly that). The host routes `Cmd+Z` to
  `InspectorCommand::Undo(scope)`; the scope of "the focused panel" has to come from the panel.
* **Toasts.** The kit's `ShowToast` and card work without the shell; placement is
  `ToastAnchor { right, bottom }` (defaults for a shell-less window). `shell::notify`
  (the `Notify` seed) records them into the shell's `NotificationLog`, which no one reads hosted.
* **Tooltips, popups.** `raise_popups` and the kit's tooltip run on `KitGate`, which `mount_panel`
  opens. A popover (colour, asset picker) anchors to the window, not to the host node. Not
  verified visually.
* **Status and palette.** Panels push `PageStatus`/`HostStatus` items and register commands in the
  shell's `CommandRegistry`. Without the shell they go nowhere, harmlessly (no panic seen). The host
  needs them as events (`PanelEvent::Status`, `CommandSink`) per section 2.3.
* **Preview.** One `MaterialPreview` camera, sized by the Materials panel's own rect math. A
  rect-driven size (`PreviewService`) is not tested here.
* **Focus.** Keys the panel handles (`compute::keys`, `buffers::copy_keys`) read the global
  keyboard; the shell's focus and `Ctrl+N` are not involved, but there is no "this panel is
  focused" signal either.

## Notes for P1 to P6

* **P1 (kit extraction, M).** Nothing here blocks it. A grep of `widgets`, `theme` and `fonts` finds
  one `crate::shell` reference (`widgets/kit/mod.rs`: the kit's systems sit in `UiSpan::Systems`,
  a set the shell configures; the kit needs its own set). Toast placement is already the kit's
  `ToastAnchor`. Popover anchoring to a host rect is the new piece.
* **P2 (contract, L).** `mount_panel` is the seed of `PanelCtx.root` plus the `Show`/`Resized`
  messages. The contract needs: `InspectorEnabled` as a count, a real "visible pages" set instead
  of `InspectorUi.panel` and `hosted`, `PanelMsg::Show/Hide` mapping to `mount`/`unmount` (with the
  grace period), and a `Notify` that does not go through `NotificationLog`. Replace the 25
  `ui.ui.is_some()` checks by one `panel_visible(id)` condition (done for seven panels here).
* **P3 (port form panels, L).** Panels with `ListDetails` bodies (Materials, Compute, Textures,
  Particles, VFX, Errors) are built by the shell's page skeleton (scroll area, list, details). The
  host must either get that skeleton from the contract (as `build_page` does here) or each panel
  builds its own. Recommend the first: it keeps one list/details layout and was cheap to host.
  Per panel: its `on_ready` hook, `UndoScope` for `Cmd+Z`, selection state in resources (singletons).
* **P4 (Nodes workspace, M).** The riskiest: `workspace.rs` roots itself left of the zone, reads
  `ShellLayout`, and is gated on `ui.ui.is_some()`. Not attempted here. Expect it to be the longest
  part of stage 2, as the plan says.
* **P5 (Prism shell as a host, M).** The spike's `mount_panel` is what `shell::pages::drive` should
  call (it now shares `run_ready_hooks`). The existing suite is unaffected by this change
  (only the example and one new test were run; run the full suite when P5 lands).
* **P6 (small asks, S).** Add to the list: a count-based `InspectorEnabled` (or have the model
  refresh follow "any panel mounted"), and make `build_page`/`mount_panel` public API instead of
  crate-internal.

## Not done

Visual check of the hosted panel (preview camera, popovers, scroll), two panels mounted together,
the Nodes workspace, keyboard focus handoff. The full test suite was not run.
