# Decisions (ADR) — Phase 0

Record of the Phase 0 decisions. Each one corresponds to a bead of type `decision` in the Phase 0 epic.
Date: 2026-11-24. They are revocable: to change one, edit this file and reopen the bead.

---

## D1 — Bevy version policy

**Decision:** support **only the latest stable version** of Bevy, which today is **0.20.x**.

- Each Prism minor version targets one Bevy version. The README will have a compatibility table (`prism 0.1 ↔ bevy 0.20`).
- All of Bevy's internal API goes through `prism_bevy_compat`, which is the only crate to migrate on each release.
- To anticipate breakage, the project tracks Bevy's `main` (bead "Track Bevy main / 0.21").

**Why:** Bevy ships about 2 releases a year with large rendering changes (render graph → systems, `ShaderBuffer`, WESL). Supporting two versions at once would duplicate the compat crate with no real benefit for a small project. It is also what the Bevy ecosystem does.

## D2 — Kernel: definition vs execution

**Decision:** a kernel's **definition** is a `#[derive(Kernel)]` (typed) or a `Handle<Kernel>` loaded from `shader.wesl#entry` (dynamic). **Execution** is always a component (`Dispatch` + `RunEvery`/`RunOnce`) or a command (`GpuCommands`).

**Why:** separating "what" from "when" lets the same definition be reused with several schedules, keeps jobs inspectable as entities, and follows the model of `Material` (definition) + `MeshMaterial3d` (usage).

## D3 — Inspector UI

**Decision:** use native **Feathers / bevy_ui**, with a UI-less core (`prism_inspector_core`). egui is out of the initial scope and may come later as an alternative frontend over the same core.

**Why:** `bevy_feathers` 0.20.1 already has the needed widgets (`listview`, `select`, `number_input`, `color_input`, `color_wheel`, `slider`, `text_input`, `dialog`, `menu`, `checkbox`, `toggle_switch`, `disclosure_toggle`, `scrollbar`). This avoids the egui dependency and aligns the inspector with Bevy's future official editor.

## D4 — Generated bindings (`prism_generated::*`)

**Decision:** bindings are **always generated** in a `prism_generated::<name>` module, which the user's shader imports (`import prism_generated::grass::{params, blades};` or `import prism_generated::grass;` + `grass::params`). There is an **opt-out**: the user declares the bindings by hand and Prism only validates them against reflection.

**Why:** spike A proved on 0.20.1 that:

- a module registered with `Shader::from_wesl(src, "embedded://...")` is importable;
- binding `var`s can be imported from that module;
- `@group(constants::MATERIAL_BIND_GROUP)` works inside the generated module;
- replacing the module recompiles all dependent pipelines.

The concatenation fallback is not needed (it would work, but would require an AST merge).

## D5 — Project and crate names

**Decision:** keep **Prism**.

- The umbrella crate is **`bevy_prism`** (the name was free on crates.io on 2026-11-24: the API returned 404).
- Sub-crates have internal names `prism_*`. When published, they ship as **`bevy_prism_*`** (e.g. `bevy_prism_shader`), to avoid collisions with generic `prism_*` names and to follow the ecosystem's `bevy_*` convention.
- Until publication, the internal names stay `prism_*`, and renaming the packages is part of the publication bead.

## D6 — Format for materials as data

**Decision:** use **`.mat.ron` now** and re-evaluate BSN when Bevy ships the `.bsn` file loader.

**Why:** in 0.20, BSN exists only as the `bsn!` macro. The `bevy_scene` 0.20.1 docs say `.bsn` assets will come "in the future", and there is no `.bsn` `AssetLoader`. RON is the ecosystem's default data format and supports `serde` and `Reflect`. Tracking happens in the bead "Track Bevy main / 0.21".

## D7 — License

**Decision:** dual license **MIT OR Apache-2.0**, the Bevy and ecosystem default. The `LICENSE-MIT` and `LICENSE-APACHE` files are already at the root, and `license = "MIT OR Apache-2.0"` is in `[workspace.package]`.
