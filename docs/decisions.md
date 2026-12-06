# Decisions (ADR) — Phase 0

Record of the Phase 0 decisions. Each one corresponds to a bead of type `decision` in the Phase 0 epic.
Date: 2026-11-24 (D8 added on 2026-12-01, v0.5.1). They are revocable: to change one, edit this file and reopen the bead.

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

## D8 — When a new derive is justified

**Decision:** add a new derive **only when Prism owns a new entry point or pipeline with a different hook signature**. Otherwise, extend an existing derive with an attribute (a struct-level option or a field attribute of the shared field model, `prism_macros::fields`).

**Why:** the name of a derive is the user's map of the API: it says who owns the entry point and the bindings ([choosing a contract](guide/contracts.md)). Every derive is a contract that Prism must keep stable, document and give the same error vocabulary. Each new one multiplies the guides, the tests and the choices a user has to make, while an attribute on the right derive costs one allow-list entry. The shared field model (prism-3xc.14) made that extension cheap: every derive reads the same attribute names and reports unsupported ones in the same words.

**How to apply it.** Ask, in order:

1. Does Prism own a **new entry point or pipeline** for this feature? If not, it is an attribute.
2. Is the **hook signature** different from every existing contract's (`surface()`, `surface2d()`, `sprite()`, `post()`, `spawn()`/`update()`, ...)? If not, it is an attribute on the contract that has that signature.
3. Only a yes to both justifies a new derive.

Data-only derives (`GpuType`, `MaterialGlobals`, `ParticleLayout`) have no hooks and are outside the question. They are justified when the generated layout and accessors cannot be expressed as attributes of an existing data derive.

**Consequences:**

| Case | Outcome | Reason |
|---|---|---|
| 3D, 2D and sprite materials | stay **separate derives** (`SurfaceMaterial`, `SurfaceMaterial2d`, `SpriteSurface`) | three Bevy traits (`Material`, `Material2d`, `MaterialExtension2d`), three pipelines and three hook signatures (`surface()`, `surface2d()`, `sprite()`) |
| Decals (prism-0cz.8) | a **`SurfaceMaterial` attribute**, not a `DecalMaterial` derive | same `surface()` hook and the same material pipeline; only how the mesh is placed and projected changes |
| UI materials (prism-0cz.33) | **own derive** (`UiSurfaceMaterial`) | `UiMaterial` is a different Bevy trait with its own pipeline and a `ui()` hook |
| Shader graph (Phase 6) | **no derive** | the graph generates WESL for the existing contracts (hooks written by code generation instead of by hand) |
| Particles | `ParticleModule` is `VfxModule` **renamed and extended** (`VfxModule` stays as a deprecated alias for one release); `ParticleLayout` is the **only new derive**; `.vfx.ron`, `VfxPlayer` and tracks have **no derive**; particle renderers **reuse `SurfaceMaterial`** with a particle vertex hook | the simulation entry point and its `spawn()`/`update()` hooks are the same ones `VfxModule` already owns; layout is data; the rest is assets and components ([proposal](vfx-particles-proposal.md)) |
| New field capabilities (`curve`, `gradient`, more `texture` kinds) | **attributes** of the shared vocabulary, enabled per derive by its allow-list | `curve` and `gradient` are reserved today and fail with "not supported yet on X" |
| Inspector categories and field docs (v0.8.0, `docs/ux-overhaul-proposal.md` §10.1 question 11) | **one argument**, `group = "..."`, on `#[param]` (and `#[texture]`, `#[curve]`, `#[gradient]`), accepted by every derive that has a schema and refused by `Kernel`; `///` doc comments need no attribute | it is an allow-list entry of the shared field model; the Details panel falls back to a group by type without it |
| Sky (`SkyMaterial`, `docs/proposal.md` §9.9) | unchanged: own derive | it has a different hook (`sky(dir)`) and its own pipeline, so it passes the criterion |

**Revisit when** a proposal needs a derive that this table does not cover: the bead that asks for it must cite this decision and say which entry point or pipeline Prism would own.

