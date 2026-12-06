# Proposal: Prism Studio, an opinionated Bevy workflow

> Status: **proposal**, waiting for the author's decision (2026-12-06). Baseline: Prism v0.7.1 (tagged), v0.8.0 (the inspector UX overhaul, [`ux-overhaul-proposal.md`](../ux-overhaul-proposal.md)) in progress, v0.9.0 (compute graphs and GPU geometry) planned. Bevy 0.20.1. Nothing here changes Rust code: this document, the [language proposal](language-proposal.md) and the mockups in [`mockups/`](mockups/) are the whole deliverable of the design session.
> Companion: [**Gobo, the scripting language of Prism Studio**](language-proposal.md). Every Studio concept that the language must serve has an answer there (see §2.9 and the cross-check table at the end of that document).
> Mockups (static HTML with a PNG render next to each): [`studio_main`](mockups/studio_main.html), [`asset_browser`](mockups/asset_browser.html), [`prefab_variant`](mockups/prefab_variant.html), [`script_editor`](mockups/script_editor.html), [`project_hub`](mockups/project_hub.html), [`play_mode`](mockups/play_mode.html).
> Sources are listed at the end and cited as [R1]…; the research notes say what was checked and what comes from prior knowledge.

## 0. Vision and principles

**Prism Studio is the editor of an opinionated Bevy workflow.** Prism already makes materials, compute, VFX and a shader graph first-class in Bevy, and v0.8 turns its inspector into a real tool. The Studio is the next step of the same line: the inspector stops being an overlay inside somebody's game and becomes a standalone application that opens a *project* (a normal Bevy crate), lets you author the data and the behaviour of a game, and presses Play.

It is **not** a Unity or Unreal clone, and it is **not** a fork of Bevy. It is an editor for people who want to stay in Rust and in Bevy's model (entities, components, systems, assets) and who want everything that is *not* Rust code (materials, effects, graphs, scenes, tuning data, small behaviours) to be live, visual, diffable and testable.

### 0.1 Eight principles

| # | Principle | In practice |
|---|---|---|
| S1 | **Never fight Bevy.** Where Bevy has a direction (BSN, Feathers, the asset processor, the Remote Protocol, ECS), use it, follow it and, if it has a gap, propose the fix upstream before building a private one. | Scenes are BSN-shaped; the editor wire protocol is BRP-compatible plus a `prism.*` namespace; import is Bevy's `AssetProcessor`; UI is Feathers plus the v0.8 kit. §5 says exactly where each line falls. |
| S2 | **Code, data and graph are three views of one thing.** A material is `.mat.ron` (data), `surface()` in WESL (code) or a `.pgraph` (graph), and the Studio moves between them (**Convert to code**, **Publish as node**: they exist already). The same idea holds for behaviours: Gobo code, a `data` asset with a validator, and the Details panel generated from the code. | "Code first, data second, graph third" ([`proposal.md`](../proposal.md)) stays: no view is a second-class citizen and none owns hidden state. |
| S3 | **The project on disk is the truth.** No hidden database, no binary scene blobs. The Studio reads and writes the files a teammate would read and write by hand. Delete `.prism/` and nothing is lost. | Every edit is a **format-preserving** text edit (comments, order and formatting survive; one edit changes one line), which `prism_asset::save_material` already does for `.mat.ron`. |
| S4 | **Everything is hot.** Save a material, a graph, a script, a scene or a data asset, and the running game changes within a frame or two without losing state. | One hot-reload path (Bevy's file watcher plus the protocol), extended with state-preserving script reload. |
| S5 | **Testable and diff-friendly by construction.** Every format is text, canonical and merge-friendly; every behaviour has a headless test; goldens are a UI. | Prism's scripted checks and the 0/255 goldens become a Studio feature (§2.7). |
| S6 | **Opinionated.** One way to lay out a project, one scene model, one override model, one scripting language, one process model. Escape hatches exist, but the default path is short. | §1 defines the nouns once; the Studio never offers three ways to do a thing. |
| S7 | **Progressive disclosure.** Ten things by default, ten more on request (the v0.8 rule). A newcomer sees a material, a scene and a Play button; a programmer reaches the protocol, the schema and the extension API. | Same as the inspector: collapsed means not spawned; advanced sections folded. |
| S8 | **The editor is a Bevy app, and it is usable when your game is broken.** It is built with the same crates it edits, and it never links your game code, so a compile error in `src/` cannot take the editor, the asset browser or the material editor down. | §4.5. |

### 0.2 Who it is for

| User | What they want from the Studio | What they never want to do |
|---|---|---|
| **The Rust and Bevy developer** (the author, most Prism users) | Prism's tools without writing a host app for them; scenes and prefabs; a debugger for scripts; to keep `src/` and `cargo` as they are | Learn a second build system or give up Rust for gameplay |
| **The technical artist** | Author materials, VFX, graphs and levels, tune values live, see exactly what ships; never open a terminal after setup | Wait for a compile to see a colour |
| **The designer** | Place things, set exposed parameters, write small behaviours in a friendly language, balance data assets with validation | Touch Rust or YAML-like noise |
| **The jam team and the solo indie** | A template, a 20-minute path from nothing to a playable room, source control that works | Binary merge conflicts |
| **The modder** (later) | A sandboxed language and a stable schema to extend a game | Be able to hurt the player's machine |

The first user is the one the MVP serves; the second is the one the Studio is built to delight.

### 0.3 What this proposal does not do

- It does **not** replace Bevy's scene system or compete with the official editor. It uses BSN's model, stays source-compatible with it, and is designed so its Prism panels can be hosted by another shell (§5.4).
- It does **not** run your game's Rust systems inside the editor by default (§2.2 explains why, and §4.2 how a project can opt in).
- It does **not** propose a new asset format where Prism or Bevy already has one. `.mat.ron`, `.vfx.ron`, `.pgraph` and `GpuInstances`/`#[instance]` are inputs, not subjects.
- It does **not** add a package registry, a store or an online service. Everything is local and git-shaped.
- It does **not** promise Windows and Linux at the MVP. macOS on Metal first (the author's machine), the others after the first release (§8 question 8).

## 1. Core concepts

This section is the heart of the proposal: the nouns, defined once and precisely. Everything else uses them.

### 1.1 The nouns in one table

| Noun | One-line definition | Lives in | Identity |
|---|---|---|---|
| **Project** | A directory that is a Bevy app crate plus a Studio manifest (`Prism.toml`); the unit you open, build and ship. | a git repo | its path |
| **Asset** | A file in the project's asset tree that has a **kind**, a **schema**, an optional **parent** and a set of **dependencies**; a *definition*, never a placement. | `assets/…` | its path, plus a repair GUID in `catalog.ron` |
| **Scene** | An asset that is a tree of entities with components; the single unit of composition (BSN's idea of a scene), used as a **level**, a **prefab** or a **variant** depending on its `role`. | `*.scene.ron` | its path; its entities have stable `id`s |
| **Instance** | A placed occurrence of an asset in a scene: a reference (`of`) plus a **patch** (overrides, additions, removals). | inside a scene file | the stable `id` of its entity in the parent scene |
| **Patch** | The one mechanism of derivation: a set of `set`, `add` and `remove` operations over addressable fields. Asset inheritance, prefab variants and instance overrides are all patches. | everywhere | n/a |
| **Entity, component, behaviour** | Bevy's ECS nouns, plus the **behaviour**: a Gobo object with exported fields and hooks, attached to an entity by a component. | in scenes (as data), in the game (as ECS) | entity `id`; component type path |
| **Data asset** | A typed, inheritable bag of configuration (a ScriptableObject that is text and has a parent). | `*.data.ron` | its path |

### 1.2 Project

**A Studio project *is* a Bevy app crate.** There is no second project type, no `.sln`, no hidden `Library/` folder. `cargo run` runs the game; the Studio opens the same directory.

```
halflight/                          # the project: a git repo and a Cargo package
├─ Cargo.toml                       # a normal Bevy app (depends on bevy and bevy_prism)
├─ Prism.toml                       # the Studio manifest (below)
├─ src/main.rs                      # fn main() { App::new().add_plugins((DefaultPlugins, PrismPlugins, StudioLink)) … }
├─ assets/                          # Bevy's asset root, unchanged
│  ├─ materials/   rock.mat.ron  rock.wesl  lava.mat.ron
│  ├─ graphs/      crystal.pgraph  nodes/dissolve.wesl
│  ├─ vfx/         beam_hit.vfx.ron
│  ├─ scenes/      levels/hall.scene.ron   prefabs/crystal_pedestal.scene.ron  prefabs/crystal_pedestal_red.scene.ron
│  ├─ data/        weapons/staff_base.data.ron  weapons/ember_staff.data.ron
│  ├─ scripts/     door.gobo  ai/shade.gobo  game/types.gobo      # the Gobo module root
│  ├─ textures/    moss.png  moss.png.meta                        # .meta is Bevy's (loader settings)
│  ├─ models/      pedestal.glb
│  ├─ audio/  input/  loc/
│  └─ catalog.ron                                                 # the asset catalog (§1.3.3)
├─ extensions/     align_to_ground.gobo                           # Studio extensions in Gobo (§4.4)
├─ tests/          checks/door_opens.gobo   goldens/hall_00.png
├─ .prism/         cache/  index/  history/  schema/  ui.ron      # git-ignored, always rebuildable
└─ target/
```

**`Prism.toml`** holds what Cargo does not and what the Studio needs; it is small, hand-editable and the Studio edits it with the same format-preserving writer as every other file.

```toml
# Prism.toml
[project]
name          = "halflight"
prism         = "0.9"                 # the Prism version this project targets (one Bevy per Prism minor, decision D1)
bevy          = "0.20"
startup_scene = "scenes/levels/hall.scene.ron"

[assets]
roots   = ["assets"]                  # more roots can be mounted (packages, shared libraries)
ignore  = ["**/*.psd", "**/.DS_Store"]

[scripts]
root          = "assets/scripts"      # module path = file path: scripts/ai/shade.gobo is `ai::shade`
fuel_per_frame = 2_000_000
deterministic = ["game::sim"]         # modules compiled in deterministic mode

[studio]
edit_world    = "stock"               # "stock" (schema-driven, default) or "project" (links your crate, §4.2)
play          = "process"             # always a separate process (§2.2)
extensions    = ["extensions"]

[targets.desktop]  profile = "release"  platforms = ["macos-aarch64"]
[targets.web]      profile = "release"  platforms = ["wasm32"]   # later

[checks]
goldens   = "tests/goldens"
tolerance = { max_pixels = 0.0005, max_level = 1 }   # "0/255 on 0.04 % of the pixels" is the Phase 6 bar
```

| Aspect | Decision | Why |
|---|---|---|
| **Cargo integration** | The Studio never wraps Cargo; it *runs* it (`cargo build --message-format=json`) and parses the output into the Build panel. `Cargo.toml` stays yours. The Studio edits it in exactly two places, with consent: adding `bevy_prism` and the `studio` feature (`StudioLink`). | A project must keep building without the Studio (CI, a teammate who prefers an IDE). |
| **Plugins** | Rust plugins are ordinary Cargo dependencies. The Studio reads `cargo metadata`, finds crates that expose a `prism-studio` metadata table (`[package.metadata.prism]`: schema types, asset kinds, extension entry) and offers them in the Package manager panel. | The ecosystem's packaging is Cargo; adding another is the opposite of S1. |
| **Settings** | Three layers, as in the UX proposal: **project** (`Prism.toml`, committed), **per-user project** (`.prism/ui.ron`: layout, favorites, recents, density; git-ignored), **per-user global** (`~/.config/prism-studio/`: key map, theme, hub recents). | A teammate's favorites never reach a commit (UX question 10). |
| **Targets** | A target is a Cargo profile, a platform triple and a cook configuration (§2.6). Desktop (macOS first) at the MVP; web (wasm32, WebGPU limits are already modelled in Prism's capability checks) after; mobile later. | Matches how Bevy ships. |
| **Versioning** | `prism` and `bevy` in the manifest pin the targets; the Studio refuses to open a project whose `prism` minor differs from its own, and offers the **Upgrade assistant** (run migrations, bump the pins, show the changelog entries). | One Bevy per Prism minor (D1); upgrades are a guided step, not a surprise. |

### 1.3 Asset

An asset is a file in a mounted root with a **kind**. A kind is a Rust type that implements `AssetKind` (Studio-side registration, see §4.4): how to parse and write the file losslessly, its schema, its dependencies, its migrations, its thumbnail, its editor.

#### 1.3.1 The kinds

| Kind | Extension | Today in Prism or Bevy | Has `parent`? | Notes |
|---|---|---|---|---|
| Material | `.mat.ron` (+ `.wesl`) | v0.4, `prism_asset` | **yes** (`parent:`) | typed (a derive) or dynamic; `instances:` declares per-instance fields |
| Shader graph | `.pgraph` | v0.7, `prism_nodes` | subgraphs (nodes), not inheritance | `kind: Surface \| Light \| Post \| Particle`; `version: 1` header exists |
| VFX | `.vfx.ron` | v0.6, `prism_vfx` | **yes** (`inherits:`) | `spell_arena` uses a base `bolt.vfx.ron` and three children |
| Scene | `.scene.ron` | **new** (§1.5) | **yes** (`base:` for variants) | `role: Level \| Prefab` |
| Data asset | `.data.ron` | **new** (§1.7) | **yes** (`parent:`) | schema is a Rust reflected type or a Gobo `data` type |
| Script | `.gobo` | **new** (the language) | no (imports) | exports become Details fields |
| Texture, cubemap, HDR | `.png`, `.ktx2`, `.hdr` + `.meta` | Bevy loaders and `AssetProcessor` | no | import settings are Bevy loader settings |
| Mesh and model | `.glb` + `.meta` | Bevy glTF, Prism's remapping | no | material remapping per slot is already in Prism |
| Audio | `.ogg`, `.wav` + `.meta` | Bevy audio | no | later |
| Input map | `.input.ron` | **new**, small | yes | actions to bindings |
| Localization | `.loc.ron` | **new**, later | no | keys to strings per locale |
| Curve, gradient | `.curve.ron`, `.gradient.ron` | Prism's `ParticleCurve` and `ParticleGradient` | no | first-class so they can be shared; today they live inside modules |
| Kernel preset | `.kernel.ron` | `prism_asset::kernel_preset` | no | exists |
| Pipelines file | `pipelines.ron` | `prism_asset::pipelines_file` | no | exists |
| UI, animation, terrain | later | | | §3 |

**The unifying observation.** Four of these kinds (material, VFX, scene variant, data asset) already have, or need, the same thing: *a parent plus sparse overrides, saved by editing the text in place*. The Studio makes that one mechanism instead of four (§1.4).

#### 1.3.2 Identity: paths, GUIDs, and what the Studio chooses

| System | How an asset is identified | What breaks | What it costs |
|---|---|---|---|
| **Unity** | a GUID in a `.meta` file beside every asset; references in YAML hold the GUID (and a file ID), e.g. a prefab instance's `m_SourcePrefab` names the source by `guid` [R10] | nothing on a move, if the `.meta` moves with the file | every reference is unreadable noise; a lost `.meta` orphans every reference |
| **Unreal** | the package path (`/Game/Chars/Hero.Hero`), plus **redirectors** left behind on a move (prior knowledge) | a stale redirector chain; binary packages | binary assets, "fix up redirectors" chores |
| **Godot** | path plus `uid://…`; scenes store both and heal the path from the UID [R11] | duplicated UIDs when copying files by hand (a real forum bug class [R11]) | short uids in diffs |
| **Bevy** | the `AssetPath` (and `.meta` beside the file for processed assets) [R5] | a rename breaks references silently | nothing |
| **Studio** | the **path** in every reference (Bevy-native, readable), plus a **repair GUID** per asset in one `assets/catalog.ron` | an external move leaves a dangling path, which the Studio **detects and repairs** from the catalog | one file, sorted, one line per asset |

**Decision.** References are *paths*, exactly as they are in Prism today (`parent: "materials/rock.mat.ron"`), so that the runtime, Bevy and a human all read them without any tool. Identity that must survive a move lives in the **catalog**.

**1.3.3 The catalog.** `assets/catalog.ron` is a sorted map with one line per asset, committed like `Cargo.lock`:

```ron
// assets/catalog.ron: written by the Studio, rebuildable from the tree (losing it costs only move tracking)
(
    version: 1,
    assets: {
        "c1d9-4f02": ( path: "materials/rock.mat.ron",                    kind: Material, hash: "9a1f3c" ),
        "e7b0-1a55": ( path: "scenes/prefabs/crystal_pedestal.scene.ron", kind: Scene,    hash: "04be77" ),
        "f2a8-9d31": ( path: "textures/moss.png",                         kind: Texture,  hash: "77c0aa" ),
    },
)
```

- **Moves and renames made in the Studio** rewrite every referrer in one undoable group (the Studio has the dependency index) and update the catalog: the diff is the renamed file, the changed references and one catalog line.
- **Moves made outside** (Finder, `git mv`): on the next scan a path has vanished and a file with the same `hash` and `kind` has appeared. The Studio shows *"3 references to `materials/rock.mat.ron` are dangling; `materials/stone/rock.mat.ron` has the same content. Repair?"* If the hash differs (moved and edited), it ranks candidates by name and kind and asks.
- **Merge friendliness.** One short line per asset, sorted by GUID: two branches adding assets merge cleanly; a conflict is a trivial line pick. A pre-merge hook can regenerate it.
- **Upstream alignment.** Bevy has an open issue for an *asset catalog* of shared, named `.bsn` assets, filed from the editor-building side [R6][R8]. The Studio's catalog is a deliberately small version of it and is proposed upstream (§5.3), not an alternative.

The GUID is deliberately *not* written in references. Open question 3 records the alternative and why the Studio does not take it.

#### 1.3.4 The import pipeline

| Class | Examples | Import step | Cache | In the game |
|---|---|---|---|---|
| **Source-only** (Prism's own text formats) | `.mat.ron`, `.vfx.ron`, `.pgraph`, `.scene.ron`, `.data.ron`, `.gobo`, `.input.ron` | none: loaded as they are, validated and "compiled" in memory (a graph to WESL, a script to bytecode, a material's shader to a pipeline) | `.prism/cache/` keyed by content hash plus compiler version; never committed | the same files (dev) or their cooked form (release) |
| **Imported** (media) | textures, glTF, audio | Bevy's `AssetProcessor` with `LoadTransformAndSave` (the high-level API the docs recommend [R5]); settings in `.meta` | Bevy's `imported_assets/` (not versioned, per Bevy's own guidance [R5]) | processed (KTX2, compressed) |

The Studio does **not** write an importer framework. It (1) turns each loader's *settings type* into a Details panel by reflection (the `ImageLoaderSettings` of a texture becomes sliders and dropdowns; saving writes a valid Bevy `.meta`), (2) shows import state and errors, (3) re-runs the processor on change. Where Bevy's processor lacks something (a thumbnail, a dependency report), the Studio computes it itself from the loaded asset.

```ron
// assets/textures/moss.png.meta: Bevy's own meta format, written by the Studio's Import panel
// (illustrative: the keys inside `settings` are the loader's settings type, whatever it declares)
(
    meta_format_version: "1.0",
    asset: Load(
        loader: "bevy_image::image_loader::ImageLoader",
        settings: ( is_srgb: true, sampler: Default, asset_usage: "MAIN_WORLD | RENDER_WORLD" ),
    ),
)
```

Bevy's meta shape (a format version and an asset action, `Load` or `Process`, carrying the loader's settings) is what [R5] documents; the Studio never adds Prism keys to it, because Bevy rejects a `.meta` it cannot deserialize for the loader. Prism's own identity data therefore lives in the catalog, not here.

**Dependencies.** Each `AssetKind` reports `dependencies(&Doc) -> Vec<AssetRef>` (a material: its parent, textures and shader; a scene: every `of`, `base`, mesh, material and script; a script: its `use` lines and `use asset` lines). The Studio keeps a graph in `.prism/index/` updated incrementally on file change. It powers *Referenced by*, *Used by*, safe delete and move, the dependency view in the asset browser ([`asset_browser.html`](mockups/asset_browser.html)), cooking (what ships) and the cost report.

**Versioning and migration.** Every text format carries `version: N` (`.pgraph` already has `version: 1`; `.mat.ron` and `.vfx.ron` get an optional header, absence meaning 1). An `AssetKind` registers `migrate(from, to)` steps. Opening a file that is older than the Studio's version shows a one-line banner ("Upgrade to format 2, 3 lines change") and writes the canonical result only on consent; newer-than-Studio files open **read-only** with a warning. Migrations are pure text-to-text functions, run in the Upgrade assistant over the whole project in one commit-sized diff.

**What "valid" means.** Each save runs the kind's validators (graph compile, script check, schema check against the type registry, dangling references) and publishes the result to the Problems panel. A file with errors is still saved (S3: the disk is the truth) and the game keeps the **last good version**, as Prism's shader gate already does.

### 1.4 The patch algebra (one derivation mechanism)

Prism already has inheritance in two formats (`parent:` in `.mat.ron`, `inherits:` in `.vfx.ron`) with sparse overrides and save-back that writes only what differs. Unity has prefab variants [R10], Godot has inherited scenes and editable children [R11], Unreal has Blueprint and material instances, Fyrox has property inheritance through an `InheritableVariable` wrapper [R12]. They are all the same idea, and the Studio's single most useful decision is to implement it **once**.

A **patch** is a map from an **address** to an **operation**:

| Operation | Meaning | Written as |
|---|---|---|
| `set` | replace the value at an address | `overrides: { "crystal:CrystalLook.tint": Rgba(1.0, 0.3, 0.4, 1.0) }` |
| `unset` | go back to the parent's value (this is "Revert") | the key is deleted |
| `add` | add an entity or a component that the parent does not have | `added: [ ( id: "label", parent: "root", components: { … } ) ]` |
| `remove` | tombstone an entity or a component that the parent has | `removed: [ "crystal.sparkles" ]` |

**Addresses.** `<entity-path>:<component>.<field-path>`, where the entity path is the dot-joined chain of stable entity `id`s inside the source scene (`crystal`, `door.hinge`), the component is a type path or its short name, and the field path walks structs and map keys. An exposed prefab parameter is addressed `$tint`. A script behaviour's exported field is `crystal:Pulse.period`. The same grammar addresses a field in a material (`:.params.roughness`, an empty entity path means "the asset itself"), a VFX emitter (`:.emitters.sparks.spawn`) and a data asset (`:.damage`).

**Resolution.** The effective value of an address is found by walking the **chain**, base-most first:

```
   (Bevy/Prism type defaults)
        ▼
   base asset  ........  prefabs/crystal_pedestal.scene.ron          (the prefab)
        ▼
   variant     ........  prefabs/crystal_pedestal_red.scene.ron       (base: the prefab)
        ▼
   instance    ........  levels/hall.scene.ron  entity "pedestal_a"   (of: the variant)
        ▼
   play-mode state (never saved: the running game's own changes)
```

Each link only stores what *it* changes. A value's **source tag** (the v0.8 vocabulary: `file`, `inherited from <parent>`, `default`, `overridden`, `code`) is derived from the chain, and the Details panel shows it per field with a revert arrow (the "differs, click to reset" arrow of the v0.8 control set): reverting is `unset` on the top link.

**Why this is the right abstraction.**

- *One implementation, four consumers.* The merge of a chain, the lossless text edit, the diff, the Details badges and the "Apply to prefab" operation are written once and used by materials, VFX, data assets, variants and instances.
- *Maps to BSN.* A BSN patch "sets only the named fields; unmentioned fields keep the values from an included scene, an earlier patch, or the type's defaults" [R3]. That is `set` over a chain. The Studio's model is BSN's, written in a form an editor can address and round-trip (§1.5).
- *It is cheap to diff and merge.* A patch is a map of lines, so two people editing different overrides of the same instance never conflict.

**What is overridable, and what is not.**

| Target | On an instance of a prefab | On a variant | On an asset's child (`parent:`) |
|---|---|---|---|
| A component field (reflected, not `sealed`) | yes | yes | n/a |
| A behaviour's exported field | yes | yes | yes (data asset) |
| The root transform | always (it is the placement) | no (a variant has no placement) | n/a |
| An exposed prefab parameter (`$name`) | yes, **shown first** | yes | n/a |
| An asset reference (swap the mesh, the material) | yes | yes | yes |
| Add a component or a child entity | yes (`added`) | yes | n/a |
| Remove a component or a child entity | yes (`removed`, a tombstone) | yes | n/a |
| Reparent, rename or reorder an entity *inside* the prefab | **no**: edit the prefab (opens it in context) | yes, via `added`/`removed` only | n/a |
| Change a `sealed` field | **no** (the prefab author locked it) | no | no |
| An entity's `id` | never | never | n/a |
| A field that is `#[instance]` in a Prism material | yes, **free** (§1.4.1) | yes | n/a |

`sealed` is a field-level lock a prefab or a Gobo `export` can declare (`@sealed`), the equivalent of Unreal's "instance not editable" flag: a prefab author's way of saying "this is an invariant of my door". It is the one thing Unity prefabs lack and designers ask for.

#### 1.4.1 Instance parameters and Prism's `#[instance]` / `GpuInstances`

The v0.8 line already has two per-entity mechanisms, and the Studio's override model has to *choose the right one automatically*, because they have very different costs.

| What the user edits on an instance | Mechanism | GPU cost | What the Studio does |
|---|---|---|---|
| a field declared **`#[instance]`** (typed) or in a dynamic material's **`instances:`** | the entity's own value in the material's per-entity array (`DynamicInstance::new().with("wetness", 0.8)`); entities that share a material and a mesh stay **one draw** | none | writes an override; shows a **bolt** badge (*"per-instance, batched"*) |
| a plain `#[param]` of the material | needs its own material value, so the instance would no longer batch with its siblings | one more draw and one more uniform | offers **Make unique** (below) instead of a silent override |
| a `#[variant]` (a static switch) | a different pipeline specialization | a pipeline per distinct value | offers *Make variant*, and warns with the pipeline count |
| a **VFX** parameter (`VfxPlayer::with_params`, `set_param`; the four `vec4`s of `in.instance.params`) | per-player instance params | none | writes an override; the VFX asset's named parameters are the declared schema |
| a **graph** `Param` of a graph material | same as `#[param]` or `#[instance]` depending on how it was published | as above | as above |

**Make unique.** Choosing to override a non-`#[instance]` field creates a **local variant asset**: a new `.mat.ron` whose `parent:` is the original and whose `params:` holds the override (exactly the "material instance" of Unreal and the child material of Prism). By default it is saved beside the scene (`levels/hall.mats/pedestal_a_crystal.mat.ron`) and *referenced* by the instance, so the scene stays text and the cost is explicit. The Details panel shows the chain `crystal.mat.ron ← pedestal_a_crystal.mat.ron` and a **Promote** action to move the child to the materials folder with a real name.

This is why the instance concept is useful to a Prism user specifically: *the Studio tells you which overrides are free and which are not*, which no other editor can, because Prism knows its draws.

### 1.5 Scene and level, and the relation to BSN

**State of BSN (Bevy 0.19 and 0.20).** BSN, Bevy's next-generation scene system, shipped in 0.19 as the `bsn!` macro; **there is no first-party `.bsn` asset loader yet**, and the release notes defer the asset workflow to a later release [R1][R2]. Bevy's own scene crate says `.bsn` assets will come "in the future" and Prism's decision D6 recorded the same. In 0.20 the syntax was cleaned up (scene references now take an `@` prefix; the `:` prefix now means *caching* a resolved scene; the term "inheritance" was removed from BSN's vocabulary) and the notes say the syntax should now be largely settled [R3]. Feathers was ported to BSN in 0.19 and gained widgets in 0.20 [R1][R2][R7]. Meanwhile the editor-building community writes its own formats: Jackdaw uses JSON of reflected components and plans to move to BSN when write-back and a shared asset catalog exist [R8][R9].

**Decision: one unit, a BSN-shaped interim format, adopt `.bsn` when it is ready.**

1. **The unit is the scene.** Following BSN ("a scene is a template of entities that other scenes include with `@`") and Godot ("scenes are the universal unit" [R11]), there is *one* composable thing. A **level** is a scene with `role: Level` (it has world settings and is loaded as the world); a **prefab** is a scene with `role: Prefab` (it is designed to be instanced and may expose parameters); a **variant** is a scene with a `base:` and a patch. The file format is the same, so *any* level can be instanced into another (sub-levels, streaming chunks) and *any* prefab can be opened and edited as a level.
2. **The model is the Scene Document Model (SDM)**, an in-memory, lossless, addressable tree: entities with stable `id`s, components as reflected values, instances as `(of, patch)`. The SDM is the Studio's truth; the file format is one of its serializations.
3. **Interim serialization: `*.scene.ron`**, RON like the rest of Prism, written to be *isomorphic to BSN*: entity names, children lists, component patches with only the set fields, scene references that mean "include this scene and patch it". It deliberately does **not** use the `.scn.ron` extension, which belongs to Bevy's older `DynamicScene` loader.
4. **At runtime**, a small `prism_scene` crate (ships in games, not Studio-only) resolves the chain and spawns the entities through reflection (`ReflectComponent`, the same machinery `DynamicScene` uses). It does not wait for BSN's loader.
5. **When Bevy ships the `.bsn` loader *and* a lossless writer**, the SDM gets a `.bsn` serializer, `prism migrate scenes --to bsn` rewrites the project, and `prism_scene`'s spawner is replaced by Bevy's. The SDM and everything above it do not change. This is the same move Prism made for materials (D6: RON now, re-evaluate BSN when the loader exists).

What the Studio asks of upstream, in order of value: a `.bsn` loader; a **lossless parse/print** of `.bsn` so editors can edit in place and keep comments (the thing `ron_doc` gives Prism today); an **asset catalog** (the existing issue); a stable way to **inspect a scene's patches** from outside the macro (§5.3).

**A scene file**, a level with instances, overrides, an addition and a removal:

```ron
// assets/scenes/levels/hall.scene.ron
(
    version: 1,
    role: Level,
    name: "Hall of Prisms",
    settings: (
        ambient: Rgba(0.02, 0.03, 0.05, 1.0),
        environment: "textures/env/dusk.hdr",
        gravity: (0.0, -9.81, 0.0),
    ),
    entities: [
        ( id: "sun",  name: "Sun",
          components: {
              "DirectionalLight": ( illuminance: 11000.0, shadows: true ),
              "Transform": ( rotation: Euler(-0.9, 0.4, 0.0) ),
          } ),

        // an instance of a variant: a reference plus a patch, one line per override
        ( id: "pedestal_a", name: "Pedestal A",
          of: "scenes/prefabs/crystal_pedestal_red.scene.ron",
          at: ( translation: (4.0, 0.0, -2.0) ),
          overrides: {
              "$pulse_period":             1.4,                      // an exposed parameter
              "crystal:Material.instance.wetness": 0.35,             // #[instance]: free, batched
              "crystal:Pulse.period":      1.4,                      // a Gobo behaviour's export
          },
          added:   [ ( id: "label", parent: "root", components: { "Name": "Pedestal A" } ) ],
          removed: [ "sparkles" ] ),

        ( id: "door_hall", name: "Hall door",
          of: "scenes/prefabs/door.scene.ron",
          at: ( translation: (0.0, 0.0, -8.0) ),
          overrides: { "leaf:Door.open_angle": 110.0, "leaf:Door.locked": true } ),
    ],
)
```

`at:` is sugar for `"root:Transform.…"` overrides. `id`s are human-readable slugs assigned from the name at creation and then **frozen** (renaming the display `name` never changes the `id`, so overrides survive a rename; the Studio shows the id only on request). A merge that produces a duplicate `id` is detected on load and fixed with a suffix.

### 1.6 Entity, component and behaviour: how scripts attach

| Term | Meaning in the Studio | In Bevy |
|---|---|---|
| **Entity** | a node of a scene with an `id`, a display `name`, a parent and components | `Entity` (one 64-bit handle, which fits Gobo's single `prim` slot) |
| **Component** | a reflected, serializable value on an entity; **Rust-defined** (a `#[derive(Component, Reflect)]` registered with the type registry) or **Gobo-defined** (`component Health { … }`) | `Component`; Gobo ones are *dynamic* components created from a `ComponentDescriptor` |
| **Behaviour** | a Gobo object with **exported fields** (serialized in the scene, edited in Details, overridable per instance), **runtime state** and **hooks** (`on update`, `on event`, a `coro run()`); several per entity | a component `Behaviour { script, ty, instance }` pointing into the script VM; hooks run in the script system set |
| **System** | a Gobo `system` over a typed query, run once per frame for many entities | a script-scheduled system in an exclusive stage (see the language proposal §6) |
| **Resource** | global singleton (`resource Score { … }`) | `Resource` |

**How a behaviour attaches** (the full flow, the heart of Studio ↔ language):

1. A designer adds `door.gobo` to an entity (drag from the asset browser, or *Add component → Behaviour*).
2. The Studio asks the **script analysis** (the same engine as the LSP, in-process) for the **type table** of `door.gobo`: `Door { open_angle: float @range(0,180) @unit("deg"), speed: float, locked: bool }`. Details is generated from it: sliders with ranges and units, groups, tooltips, an *Edit script* link on the header (mockup [`script_editor.html`](mockups/script_editor.html)).
3. The scene stores `components: { "Behaviour<Door>": ( script: "scripts/door.gobo", fields: ( open_angle: 110.0 ) ) }` (only fields that differ from the script's defaults: *sparse*).
4. In the game, spawning the entity creates a `Behaviour` component; the runtime allocates a `Door` instance in the script VM from the scene's values and wires its hooks.
5. **Edit the script and save**: the analysis re-extracts the type table; if a field was added, renamed (`@was("openAngle")`) or retyped, the open scenes are patched through the language's *declarative migration*, the Details panel updates, and the running game **hot-reloads the VM keeping state** (language §8). If the script has errors, the last good version keeps running and the editor shows the squiggle.
6. Despawning the entity drops the instance and **cancels its running coroutines** deterministically (the entity's removal hook feeds the VM's drop queue).

Everything the designer sees about a behaviour comes from the *type table*, never from running script code (determinism, safety, speed). The language proposal defines the table (§3.9).

### 1.7 Data assets

A **data asset** is a typed configuration file, the Studio's answer to Unity's `ScriptableObject` and Unreal's `UDataAsset`/`UPrimaryDataAsset` [R14], with two differences that come from Prism's formats: it is **text**, and it **inherits** with sparse overrides (Unreal's own guidance for data inheritance is to use Data-Only Blueprints instead of Data Assets [R14]; Prism's materials already show the better way).

```ron
// assets/data/weapons/ember_staff.data.ron
( type: "game::WeaponStats",                   // a reflected Rust type or a Gobo `data` type
  parent: "data/weapons/staff_base.data.ron",
  values: ( damage: 14.0, cooldown: 0.8, projectile: "vfx/spells/ember_bolt.vfx.ron" ) )
```

- **Schema** is a Rust `Reflect` type (editable via the schema dump) *or* a Gobo `data` struct with the same `@range`/`@unit`/`@group` attributes as a behaviour, plus a `validate` function (language §3.7) the Studio runs on save and in CI.
- **Use**: from Rust as `Handle<WeaponStats>` (a normal Bevy asset), from Gobo as `Asset<WeaponStats>` (an exported field becomes an asset picker filtered by type).
- **Why not just a RON file read by Rust?** Because the Studio gives it a typed Details panel, inheritance with revert arrows, validation with squiggles, references that survive moves, and a *where used* view.

### 1.8 Prefabs, templates and variants

| Concept | Definition | Example |
|---|---|---|
| **Prefab** | a scene with `role: Prefab` instanced into others; may declare **exposed parameters** | `crystal_pedestal.scene.ron`: a pedestal, a crystal mesh with a graph material, a light, a `Pulse` behaviour |
| **Exposed parameter** | a named, typed, documented *front panel* of a prefab bound to one or more fields inside | `tint: Color` bound to `crystal:CrystalLook.tint` **and** `glow:PointLight.color` |
| **Variant** | a scene with a `base:` and a patch; may add or remove entities; may itself be the base of another variant | `crystal_pedestal_red.scene.ron` |
| **Instance** | a placement of a prefab or variant: `of` plus a patch (§1.4) | `pedestal_a` in `hall.scene.ron` |
| **Template** | a *starter* (a scene, a data asset, a script skeleton) offered by *New →* that is **copied**, not linked | "Door", "Pickup", "Enemy", a whole project template |

```ron
// assets/scenes/prefabs/crystal_pedestal.scene.ron
(
    version: 1, role: Prefab, name: "Crystal Pedestal",
    expose: [
        ( name: "tint",         ty: Color, doc: "Crystal and glow colour", binds: ["crystal:CrystalLook.tint", "glow:PointLight.color"] ),
        ( name: "pulse_period", ty: Float, range: (0.2, 8.0), unit: "s",    binds: ["crystal:Pulse.period"] ),
    ],
    entities: [
        ( id: "base",    name: "Base",    components: { "Mesh3d": "models/pedestal.glb#Mesh0", "Material": "materials/stone.mat.ron" } ),
        ( id: "crystal", name: "Crystal", parent: "base",
          components: {
              "Mesh3d": "models/crystal.glb#Mesh0",
              "Material": "materials/crystal.mat.ron",          // a graph material (crystal.pgraph) with `instances:`
              "Behaviour<Pulse>": ( script: "scripts/pulse.gobo", fields: ( period: 2.0 ) ),
          } ),
        ( id: "glow",    name: "Glow",    parent: "crystal", components: { "PointLight": ( intensity: 4000.0, range: 6.0 ) } ),
        ( id: "sparkles",name: "Sparkles",parent: "crystal", components: { "VfxPlayer": ( source: "vfx/pedestal_sparkles.vfx.ron", looping: true ) } ),
    ],
)

// assets/scenes/prefabs/crystal_pedestal_red.scene.ron: a variant is only a base and a patch
(
    version: 1, role: Prefab, name: "Crystal Pedestal (red)",
    base: "scenes/prefabs/crystal_pedestal.scene.ron",
    overrides: { "$tint": Rgba(1.0, 0.25, 0.3, 1.0), "sparkles:VfxPlayer.looping": false },
)
```

**Apply and revert.** On an instance's Details panel, each overridden field has **Revert** (`unset` on the instance), and the header has **Apply to prefab…** (move this override *down one link*: from the instance into the variant or the prefab, with a menu choosing the target link, because *which* level to apply to is the real question in Unity's multi-level overrides) and **Revert all**. Applying is a patch move, so it is one undoable group across two files.

**Safety rails.**

- A prefab edit shows *"used by 14 instances in 3 scenes"* before it is saved, with the list.
- **Cycles** (a prefab that contains an instance of itself, directly or through variants) are rejected on save and by the dependency index.
- **Removing an entity a patch targets** keeps the override as an *orphan* with a warning and a one-click clean-up; it is never silently dropped.
- **Nested prefabs** are instances inside a prefab; an instance of the outer prefab can override fields of the inner instance by address (`crystal.lens:Lens.focus`), as Unity's nested prefabs do [R10].

### 1.9 Lifecycles

**An asset, from creation to ship:**

```
 New / Import ──► Parse (lossless doc) ──► Validate ──► Index (deps, schema, thumbnail)
      │                                        │               │
      │                                   Problems panel   Asset browser
      ▼                                                        │
  Edit (Details / graph / script / external editor)  ◄────────┘
      │  format-preserving write, one edit = one line
      ▼
  Save ──► file watcher ──► hot reload in Edit World and in the running game (last good kept on error)
      │
      ├──► Migrate (older version: Upgrade assistant, never silent)
      ├──► Rename / Move (referrers rewritten as one undoable group, catalog updated)
      └──► Cook (release): source-only assets compiled, media processed ──► ships
```

**An instance, from placement to play:**

```
 Place (drag a prefab into the viewport)  ──►  entities: [ ( id, of, at ) ]
      │
      ▼
 Resolve chain: base ─► variant ─► instance patch      (the SDM's merge; cached by content hash)
      │
      ▼
 Edit: Set / Revert / Add / Remove ─► patch line added or deleted (nothing else in the file changes)
      │
      ├──► Apply to prefab…  (move a patch line down one link; two files, one undo group)
      ├──► Make unique       (override a non-#[instance] field ─► local child material)
      ▼
 Play: process spawns ─► prism_scene resolves and spawns ─► behaviours are created from exported fields
      │
      ▼
 Live edit while playing ─► SLP patches the running world; "Keep changes" writes them back, "Discard" drops them
```

The second diagram's last arrow matters: a change made *during play* is a patch against the live world that is **not** saved unless the user chooses *Keep* (the Unity "play mode changes are lost" trap, turned into an explicit, reviewable action).

## 2. How it works end to end

### 2.1 The loop: edit, save, hot reload, play

```
   ┌──────────── Prism Studio (one process) ────────────┐        ┌──── your game (a second process) ────┐
   │  Details · graph · script editor · hierarchy       │        │  the real Bevy app, built with       │
   │        │ commands (every edit is one)              │        │  `studio` feature: StudioLink        │
   │        ▼                                           │        │                                      │
   │  Documents (lossless text, SDM) ──► format-        │ files  │  AssetServer file watcher            │
   │  preserving write  ─────────────────────────────────────►  │  ──► hot reload (materials, graphs,   │
   │        │                                           │        │       VFX, scenes, scripts, data)    │
   │        ▼                                           │  SLP   │                                      │
   │  Edit World (Prism runtime, no user systems)       │◄──────►│  BRP + prism.* (live patch, frames,  │
   │  renders the Scene view                            │        │  profiler, debugger, console)        │
   └────────────────────────────────────────────────────┘        └──────────────────────────────────────┘
```

**Three speeds of feedback**, because "live" means different things:

| Speed | What | Path | Target |
|---|---|---|---|
| **Instant** (during a drag) | a slider on a material param, a light, a gizmo | applied to the **Edit World** directly (same crates as the game) and, if a game is running, as a **live patch** over SLP (`prism.asset.patch`); *nothing is written to disk until the drag ends* | next frame, under 16 ms |
| **Save-fast** (on commit) | the same edit committed, or a script, graph or scene saved | one format-preserving write; the file watcher in the Edit World and in the game reloads it; state-preserving where it matters (scripts keep `state` and exports, language §8) | under 150 ms for a material, under 200 ms for a script, a graph recompile at Prism's own measured cost |
| **Rebuild** (Rust changed) | `src/`, a Rust plugin, a new reflected type | `cargo build` in the background; on success the Studio offers **Restart game** (or restarts it if *auto-restart* is on) and refreshes the **schema** (§4.2) | the compile time of your crate; the editor never blocks |

External editors are first-class: edit `door.gobo` or a `.mat.ron` in any editor and the Studio, being a file watcher, behaves as if the change were its own (it also adds the change to the document's undo stack if the document is open and unmodified).

### 2.2 Play-in-editor versus a separate game process

Three designs exist in the field. The Studio picks the second, with a twist.

| | **A. In-process** (Unity, Godot, Unreal PIE) | **B. Separate process** (the recommendation) | **C. Hybrid** (editor renders edit mode; a process plays) |
|---|---|---|---|
| Edit view | the same world as play, or a copy | none unless the process is running | **the Studio's own Edit World**, always available |
| Play | clone the scene into the editor's world or a second world | spawn the game as a child process | spawn the game as a child process |
| User Rust code in edit mode | needs the game linked into the editor (a dylib or a custom editor build) | not needed | not needed (schema only) |
| A panic or GPU device loss in the game | takes the editor down, or needs heroic isolation | **cannot** | **cannot** |
| A game compile error | blocks the editor from starting | the editor is untouched | the editor is untouched |
| Clean state on Stop | needs a careful reset of the whole world | kill the process | kill the process |
| Breakpoint in a script | freezes the editor's UI thread | freezes only the game | freezes only the game |
| Game window inside the editor | trivial | shared surface or a frame stream | shared surface or a frame stream (v1), a separate window (MVP) |
| Bevy fit | one `App` per process is the norm; two worlds with different plugin sets in one process is not | natural | natural |

**Recommendation: C.** *Edit* is the Studio's own **Edit World**: the Prism runtime crates (materials, VFX, graphs, scene spawner) plus Bevy's built-in components, rendering the scene document with gizmos and no user systems. *Play* is always a **separate process**: the game, built as the user builds it, with the `studio` feature adding `StudioLink`.

Why:

1. **It is the only design that satisfies principle S8** (the editor survives a broken game) without a dylib story. Bevy has no stable ABI and Rust has none either; Jackdaw's way of letting extensions share the editor's compiled types is a custom rustc wrapper [R8]. Not a foundation for a solo project.
2. **It makes the language's debugger honest.** A breakpoint inside a coroutine freezes the *game's* frame loop. The Studio stays responsive, shows the stack, the watch and the locals, and a `Continue` resumes. In-process, that same breakpoint freezes the editor UI.
3. **The 80% case never launches the game.** Materials, VFX, graphs, lighting, layout and prefab work all happen in the Edit World, which already renders exactly what the game renders (same crates, same pipelines). Play is for gameplay.
4. **It needs no new rendering architecture.** The Edit World is a Bevy world with a camera rendering to an image; the viewport panel is a UI node showing that image (§4.3).

The cost, stated plainly: *a second renderer of the same content* (Edit World and game), and *the game view is not embedded at the MVP*. The MVP shows the game in its own window beside the Studio, with a play toolbar, console, hierarchy mirror and profiler docked in the Studio (mockup [`play_mode.html`](mockups/play_mode.html)). The embedded game view arrives in v1: on macOS an `IOSurface` shared with the game process (the author's platform first), a frame stream over shared memory elsewhere; both are an optimisation of *how the picture arrives*, not of the architecture. A spike (S0, §6) decides the exact mechanism before M2.

**What the Edit World does not do, by design.** User Rust systems do not run in it, and neither do script behaviours, *unless a script is marked `@tool`* (language §10), in which case it runs in the Edit World's sandboxed VM with editor capabilities. A door that opens when the player approaches does not open while you place it. An opt-in **Project Studio** build (`edit_world = "project"`, §4.2) links the game crate for teams that want their own systems in edit mode.

### 2.3 The editor ↔ game protocol (SLP)

The Studio Link Protocol is **BRP plus a namespace**, so that it builds on what Bevy has, works with other tools (anything that speaks BRP can attach to a game running `StudioLink`), and adds only what an editor needs.

**What BRP is** [R15]: JSON-RPC 2.0 for remote clients to inspect and alter the ECS, with methods like `world.query`, `world.get_components`, `world.insert_components`, `world.spawn_entity`, `world.mutate_components`, `registry.schema`, and `+watch` variants that stream changes over server-sent events. Method names have moved between releases (`bevy/query` became `world.query`), so SLP states the Bevy version in its handshake and the Studio carries a small adapter per Bevy minor, as `prism_bevy_compat` does for the rest.

| Plane | Transport | Carries |
|---|---|---|
| **Control** | BRP-compatible JSON-RPC 2.0 over loopback HTTP, with SSE for watches (a Unix socket where available); a per-session token | entity and component inspection and mutation (BRP as is), `registry.schema`, plus the `prism.*` methods below |
| **Data** | a shared-memory ring (a named region) | frames for the embedded game view, profiler samples, large readbacks; never JSON |
| **Debug** | DAP over its own loopback port, proxied by the Studio | the script debugger (language §11) |

| `prism.*` method | Direction | Purpose |
|---|---|---|
| `prism.hello` | game → Studio | handshake: protocol version, Bevy version, Prism version, **schema hash**, capabilities, project path, build id |
| `prism.asset.reload` | Studio → game | force a reload of a path (the file watcher normally does it) |
| `prism.asset.patch` | Studio → game | apply a **patch** (§1.4) to an asset or to a live instance **without touching disk** (the instant path of §2.1); `commit` and `discard` follow |
| `prism.scene.apply` | Studio → game | replace or patch the running scene from the SDM (the live-edit-while-playing path) |
| `prism.script.reload` | Studio → game | recompile a script and run the state-preserving reload; replies with a **reload report** (tasks restarted, aborted, fields migrated) |
| `prism.script.eval` | Studio → game | the REPL: evaluate an expression or statement in a named VM under fuel; used by the console and the debugger's watch |
| `prism.play.control` | Studio → game | pause, resume, step one frame, time scale, restart scene |
| `prism.profile.subscribe` | Studio → game | per-frame CPU timings, `PrismTimings` (GPU per job), the GPU graph, entity counts, script fuel per behaviour |
| `prism.frame.subscribe` | Studio → game | start the frame stream into the shared region |
| `prism.pick` | Studio → game | the pixel and entity under a point (the pixel inspector exists in `prism_debug`) |
| `prism.log` | game → Studio | structured log events with source (`tracing` target, script file and line) |
| `prism.test.run` | Studio → game | run a named check headlessly and stream the verdict (§2.7) |

**Rules.** Everything is request/response or a subscription; the game never blocks on the Studio (a dead Studio is a closed socket, not a hung frame); versions are negotiated, and an incompatible pair says so in one line and offers to rebuild with the matching `bevy_prism`; the protocol is documented as a table like this one and versioned independently of Prism (`slp/1`).

**Why not invent a binary protocol.** JSON-RPC over loopback is more than fast enough for control, it is inspectable with `curl`, other tools can attach, and the heavy traffic (frames, samples) already has its own plane.

### 2.4 Undo and redo across asset types

The UX proposal decided *one undo stack per scope, one History panel* (its question 12: undoing a graph edit must never undo a slider in another material). The Studio keeps that and extends it to the new documents:

| Concept | Rule |
|---|---|
| **Document** | every open asset is a document with its own undo stack: a scene, a material, a graph, a script, a data asset, an extension. `Cmd+Z` acts on the **focused** document. |
| **Command** | every edit is a `Command { label, apply, invert }`, one gesture is one command (a drag is one, a typed value is one). Commands operate on the **lossless text document**, so *undo is restoring the previous text span*: it cannot drift out of sync with the file. |
| **Group** | an operation that spans files (rename an asset and rewrite its referrers, *Apply to prefab…*, *Make unique*, *Extract prefab*, an extension's `edit` block) is one **group** recorded on the **project stack**, with the per-file commands as children; undoing the group undoes all of them atomically. The History panel shows the project stack and each document's stack. |
| **Binary and painted data** | a texture's import settings are commands like any other; a terrain or foliage stroke (later) is one command with a stroke journal; an imported mesh is never edited by the Studio. |
| **Play-mode changes** | live patches during play are *not* on any stack: they are a pending **change set** with *Keep* and *Discard* (§1.9). *Keep* turns them into ordinary commands on the right documents. |
| **Safety net** | independent of undo, every Studio write drops the previous text into `.prism/history/` (rolling, local, git-ignored): **Recover** works after a crash, after a save you regret, and after an external tool overwrote a file. |

Because the Studio edits *text*, the hardest part of undo in other editors (re-serializing a live object graph exactly) does not exist. The cost is the discipline of S3: the lossless document is the only writer.

### 2.5 Source control

Source-control friendliness is not a feature of the Studio; it is the constraint every format was designed under.

| Property | How |
|---|---|
| **Text only** | all Prism formats are RON or TOML; the only binaries are imported media, and the Studio generates a `.gitattributes` that marks them for Git LFS and *offers* LFS rather than assuming it |
| **Canonical output** | the writer emits one canonical form (stable key order, sorted maps, fixed indentation); a file the Studio has not touched is *not* rewritten; an edited file differs only where the edit is |
| **One edit, one line** | overrides are map entries, one per line; lists put one item per line; a slider drag changes one number (the property `save_material` has proven) |
| **Stable identity** | entity `id`s are frozen slugs; `catalog.ron` is sorted, one line per asset; nothing depends on file order or a timestamp |
| **Semantic merge (opt-in)** | `prism merge` is a git merge driver (`.gitattributes: *.scene.ron merge=prism`) that 3-way merges by entity `id` and override key instead of by line; it is a convenience, since line merges already work for most cases |
| **Readable review** | `prism diff` prints *"Pedestal A: crystal:Pulse.period 2.0 → 1.4"*; the Studio's **Compare with HEAD** shows the same in a panel and, later, a visual scene diff |
| **Generated hygiene** | `.gitignore` for `.prism/`, `target/`, `imported_assets/`; a pre-commit hook (optional) that runs the project check |

What is *not* promised: merging two edits of the **same** override is a conflict, as it should be, and a `.glb` is a binary.

### 2.6 Build and export

The Studio's build is **Cargo plus a cook step**, and `prism build` runs the same pipeline headlessly for CI.

```
 1 Check      project check: dangling refs · graph compiles · script type-check · schema validation · data-asset validators
 2 Cook       source-only assets compiled (pgraph ─► WESL, scripts ─► verified bytecode, scenes ─► packed) ·
              media through Bevy's AssetProcessor (KTX2, compressed audio) · dead assets dropped by reachability from startup_scene
 3 Compile    cargo build --profile <target> --no-default-features (the `studio` feature OFF: no StudioLink in a shipped game)
 4 Package    dist/<target>/  binary + cooked assets   (a zip later; a .app bundle on macOS)
 5 Report     size by asset kind and by dependency, build time, warnings: "textures/env/dusk.hdr is 38 MB and used once"
```

| Target | MVP | Notes |
|---|---|---|
| macOS (aarch64) | yes | Metal, the author's machine |
| Windows, Linux | after the first release | the Edit World and the process model are portable; the shared game view and the signing and packaging are per-platform work |
| Web (wasm32, WebGPU) | later | Prism already models the WebGPU per-stage limits; the cook step checks them (*"this material needs 9 storage buffers; WebGPU allows 8"*) |
| Mobile, consoles | not planned | |

**Dev builds versus shipped builds.** In dev the game reads source assets and hot reloads; in a shipped build it reads cooked ones and `StudioLink` is not compiled in. The cook is incremental and its cache is the same `.prism/cache/` used for hot reload, so *Play* never waits on a full cook.

### 2.7 Testing: Prism's checks become a Studio feature

Prism already tests by running things: `PRISM_EXIT_AFTER=300` prints PASS or FAIL, `PRISM_SCREENSHOT` captures, the gate runs every example in several configurations, `prism_test` provides headless harnesses, goldens compare pixels to 0/255 on a fraction of the pixels, and each example's script *asserts* (for `spell_arena`: every projectile hits, no event is lost, the light rises and decays). The Studio makes that a first-class UI and a CI command.

| Kind | What | Where | Run by |
|---|---|---|---|
| **Unit test** | `@test fn` in a `.gobo` file, with a host mock | next to the code | `gobo test`, the Test panel |
| **Check** (scenario) | run a **scene** headlessly for N frames (or until a condition), with assertions written in Gobo against the world (`assert(entity("door_hall").open > 0.9)`) and budgets (`assert(gpu_ms < 3.0)`) | `tests/checks/*.gobo` | the game process (`prism.test.run`) or `prism test` in CI |
| **Golden** | a screenshot of a named camera at a named frame compared with a stored image under the project's tolerance | `tests/goldens/*.png` | the same check; the Studio shows **diff, onion, slider** and an **Approve** button that updates the golden in a commit-sized change |
| **Replay** | a recorded input stream replayed against a **deterministic** build; assertions on final state (needs the language's deterministic mode) | `tests/replays/*.ron` | later |
| **Validation** | every data asset's `validate`, every scene's dangling references, every script's type check | the project | Problems panel, `prism check` |

The Test panel lists checks with last result, duration and a thumbnail diff for goldens; **Run all**, **Run failed**, **Run on save** (checks tagged `fast`) and **Bisect** (run a check across the last N commits, using git) are the actions. `prism test --junit out.xml` is the CI form. The v0.7.1 gate becomes a *project template* (`prism new --template checks`) so every user gets what Prism's own gate has.

### 2.8 What can go wrong, and what the Studio does

| Situation | Behaviour |
|---|---|
| A script has a type error | the last good version keeps running; the editor shows a squiggle and a Problems entry; Play is **not** blocked |
| A shader or a graph fails to compile | Prism's shader gate: the last good pipeline keeps drawing, the error has file and line, the editor shows it on the node |
| The game crashes or hangs | the Studio shows the exit status, the last log lines and the **backtrace** if present, offers *Restart*; no editor state is lost |
| `cargo build` fails | Build panel with file:line from the JSON messages; the editor is unaffected; *Play last good build* is offered |
| The schema is stale (a Rust type changed) | a banner *"Schema is from build 41; your last build is 44. Refresh?"*; unknown components in scenes are **preserved untouched** and shown as opaque "unknown type" rows, never dropped |
| A teammate's file has a newer format | opens read-only with a clear message |
| A file changes on disk while it has unsaved edits | a 3-way prompt (keep mine, take theirs, compare), never a silent overwrite |
| The editor crashes | on restart: *"Recovered 2 unsaved documents"* from the history journal |

### 2.9 What the language must serve (the cross-check)

The Studio concepts that depend on the language, and where the language proposal answers each. The table is repeated in reverse at the end of the language proposal.

| Studio concept | What it needs from Gobo | Answered in |
|---|---|---|
| Behaviour attaches to an entity, Details generated from it | a **type table** (fields, types, defaults, ranges, units, groups, tooltips), extractable without running code | language §3.9 |
| Instances override exported fields; patches address `Behaviour.field` | exported fields are plain serializable values with a stable name; **sparse** storage | language §3.9, §8.3 |
| Scenes store exported state | the **exported value grammar** (a fixed mapping from every exportable type to RON) | language §3.10 |
| Script edit does not lose the scene's data | `@was` renames, declarative and `@migrate` schema evolution on a typed `Data` value | language §8.3 |
| Hot reload while playing | state-preserving reload with a **reload report** and an explicit policy for running coroutines | language §8 |
| Play mode, a separate process | the VM embeds in any Bevy app; the same VM is also embedded in the Studio (tools, REPL) | language §6, §12 |
| Debugger with breakpoints inside coroutines | DAP, coroutines as threads, locals and watch from debug info | language §11 |
| Editor extensions, validators, commands | an `extension` item kind, capabilities (`editor.*`), `studio::edit` transactions | language §3.6, §3.7, §9 |
| Data assets with validation | `data` types with attributes, a `validate` hook, results as `Problem`s | language §3.7 |
| Prism: `#[instance]`, `Vfx` params, GPU events, material drivers | the `prism` host module and *asset-derived types* | language §7 |
| Deterministic replay and tests | deterministic mode, `snapshot`/`restore`, `@test` | language §10, §11 |
| A safe mod story | capability sandbox, fuel and memory limits, trust tiers | language §9 |
| An editor that stays alive when scripts misbehave | exact fuel, traps that never panic the host, the last good version | language §9 |

## 3. The full editor feature brainstorm

Exhaustive first, then prioritized. **MVP** is Studio 0.1 (§6), what makes the Studio useful on day one without scripts; **v1** is what the first public release needs; **Later** is real but not promised. The *Source* column says whether the feature is a **reuse** of something Prism has or the v0.8 plan has, an **adaptation**, or **new**.

### 3.1 Project, hub and onboarding

| Feature | Notes | Source | Tier |
|---|---|---|---|
| Project hub | recent projects, *New*, *Open*, templates, samples, docs links; first-run state ([`project_hub.html`](mockups/project_hub.html)) | new | MVP |
| New project from template | writes a Cargo package, `Prism.toml`, folders, a startup scene, `.gitignore`, `.gitattributes`; runs `git init` if asked | new | MVP |
| Templates: *Empty*, *3D sandbox*, *2D*, *Materials lab*, *VFX lab*, *Checks* (the v0.7.1 gate as a template) | a template is a project directory plus a small manifest, **copied** | new | MVP (3) / v1 (all) |
| Samples: *Halflight* (the dogfood game), *Spell arena*, *Material zoo* | the existing showcase demos opened as projects, each with a "what to look at" tour | adaptation | v1 |
| First-run tour and checklist | four steps: place an object, change a material, press Play, edit a value while playing; dismissible, replayable | new | v1 |
| Project check (dangling refs, compile all graphs and scripts, validate data) | also `prism check` | new | MVP |
| Upgrade assistant | migrations, version pins, changelog entries ([§1.3.4](#134-the-import-pipeline)) | new | v1 |
| Project settings panel | `Prism.toml` as a form: startup scene, targets, checks, script limits | new | v1 |
| Package manager panel | Cargo dependencies that publish Studio metadata; add, update, remove | new | Later |
| Recent files, *Go to anything* (`Cmd+P`), *Go to symbol* (`Cmd+Shift+O`) | the palette's navigate group, extended to scene entities and script symbols | adaptation (v0.8 palette) | MVP |

### 3.2 Asset browser and importer

| Feature | Notes | Source | Tier |
|---|---|---|---|
| Virtual grid and list views with **per-kind thumbnails** (material sphere, VFX frame, graph node thumbnail, script glyph, scene snapshot, texture, mesh turntable, data-asset card) ([`asset_browser.html`](mockups/asset_browser.html)) | one thumbnail pipeline (as the node thumbnails use); skeleton state until drawn, failure state with a reason (the v0.8 rule) | reuse (v0.8) | MVP |
| Folders tree, breadcrumb, search (`/`), filters by kind, tag, *modified*, *has errors*, *unused* | the same fuzzy engine as the palette | adaptation | MVP |
| Create, rename, move, duplicate, delete with **referrer rewrite** and *used by* confirmation | one undoable group (§2.4) | new | MVP |
| Drag assets into the viewport (a mesh makes an entity, a prefab an instance, a material applies to the picked entity) and into Details fields | typed drop targets; the cursor says what will happen | new | MVP |
| Import settings panel from the loader's settings type | reflected; writes Bevy `.meta` | adaptation | MVP |
| Dependency view (*Uses*, *Used by*) as a graph on the node canvas in read-only mode | the same trick the v0.8 plan uses for the GPU Graph | reuse | v1 |
| Asset preview pane: material on a sphere with orbit and light presets, VFX looping, audio waveform, texture with channels and zoom | the v0.8 viewers | reuse (v0.8 U10) | v1 |
| Collections and favorites | saved filters per user in `.prism/ui.ron` | new | v1 |
| Bulk operations: re-import, batch rename with a pattern, change import settings for a selection | | new | v1 |
| Asset linting: oversized textures, unused assets, duplicated content (by hash), missing mipmaps, non-power-of-two where it matters | feeds the cook report | new | Later |
| External asset sources (a shared library, Git submodules, a local package mounted as an extra root) | `assets.roots` in the manifest | adaptation | v1 |

### 3.3 Scene, hierarchy and prefabs

| Feature | Notes | Source | Tier |
|---|---|---|---|
| Hierarchy tree: virtual, drag to reparent, rename inline, visibility and lock toggles, search, filters by component, *overrides only* | instance rows show a prefab glyph and an override dot | new | MVP |
| Create entity (empty, mesh primitive, light, camera, from a template), duplicate, delete, group (`Cmd+G`) | each is one command | new | MVP |
| Multi-select with a primary, shared Details for common components | | new | MVP |
| Scene tabs: several scenes open at once, a level and the prefabs it uses | each a document with its own undo | new | MVP |
| Open prefab in context (the rest of the level dimmed) and in isolation | Unity's prefab mode, with the instance chain on top | new | v1 |
| Instances: overrides, revert, apply, variants, exposed parameters, *make unique* ([`prefab_variant.html`](mockups/prefab_variant.html)) | §1.4 and §1.8 | new | v1 (Studio 0.2) |
| Sub-levels and streaming volumes | a level instanced into another | new | Later |
| Scene settings (ambient, environment, fog, gravity, post stack) | the `settings:` block | new | MVP |
| Selection sets and *isolate* | | new | Later |

### 3.4 Viewport

| Feature | Notes | Source | Tier |
|---|---|---|---|
| Fly and orbit camera (WASD with right mouse, Alt-orbit, scroll to zoom to cursor), focus on selection (`F`), perspective and orthographic, field of view | the canvas's pan and zoom conventions | new | MVP |
| Picking (click, marquee) and selection outline | an ID pass; reuse of Prism's pixel inspector for *what is this pixel* | adaptation | MVP |
| Translate, rotate, scale gizmos; local and world; **snapping** (grid, angle, surface, vertex); pivot modes | Bevy gizmos for drawing, our own interaction | new | MVP (translate) / v1 (all) |
| Grid, axes, view cube, light and camera gizmos, collider and bounds overlays, icons for entities without a mesh | a retained gizmo layer in its own render layer | new | MVP |
| **Camera bookmarks** (save a view with a name, `Ctrl+1..9` to recall, shown in the hierarchy as entities with a camera icon) | stored in `.prism/ui.ron`, optionally promoted to the scene as a real camera | new | v1 |
| View modes: *Lit, Unlit, Wireframe, Normals, Base colour, Roughness, Overdraw, Pipelines, NaN* | Prism's debug views exist (`F5`, `F6`, `F7`: NaN in magenta) | reuse | MVP |
| Shading and lighting presets for the editor camera (a neutral studio light), *scene lights on/off* | | new | v1 |
| Game view (embedded) with resolution and aspect presets | §2.2 | new | v1 (Studio 0.3) |
| Multi-viewport (quad view) | | new | Later |
| Measure tool, rulers, snapping to surfaces, drop-to-ground | | new | Later |

### 3.5 Details and inspector

| Feature | Notes | Source | Tier |
|---|---|---|---|
| The v0.8 Details control set: scrubbable number fields with typed expressions, vector, colour (HDR, linear), enum, toggle, curve, gradient, asset picker, reset arrows, categories, search, favorites, copy and paste of values, edit-condition toggles | reflected from the schema | reuse (v0.8 U2, U4) | MVP |
| **Source tags and revert** on every field (`file`, `inherited`, `overridden`, `default`, `code`) and the **inheritance chain** in the header | §1.4 | adaptation | MVP (assets) / v1 (instances) |
| Add component (searchable, by category), remove, reorder, copy and paste a component between entities | | new | MVP |
| Behaviour section: generated from the script's type table, *Edit script* link, runtime state in a read-only fold while playing | [`script_editor.html`](mockups/script_editor.html) | new | v1 |
| Live values while playing (read-only, then editable as a live patch) | SLP | new | MVP (read) / v1 (edit) |
| Multi-edit and mixed-value display | | new | v1 |
| Custom inspectors written in Gobo for a type (a gizmo, a graph preview) | extension API | new | Later |
| Tooltips with field docs from `///` comments (Rust) and `@tooltip` (Gobo) | prism-9g0.45's field docs | reuse | v1 |

### 3.6 Material editor

| Feature | Notes | Source | Tier |
|---|---|---|---|
| Material panel: params, textures, variants, instances, globals, settings (the v0.8 Details version) | file-first: the panel edits the `.mat.ron` | reuse (v0.8 U4) | MVP |
| Preview with orbit, mesh picker (sphere, cube, plane, torus, the selected entity), light and background presets | one preview scene shared with the graph | reuse (v0.8 U7) | MVP |
| Inheritance: *parent* picker, chain view, **Make child**, revert per field | the same patch UI | reuse | MVP |
| Save, *Save as*, save only when dirty; format-preserving | exists | reuse | MVP |
| Convert to graph, Convert to code | exists for graphs → code; *graph from an existing material* is new | reuse | v1 |
| Material usage view (*which entities in which scenes*) | the dependency index | new | v1 |
| Variants matrix (see every combination's pipeline count and compile time) | | new | Later |

### 3.7 VFX editor and timeline

| Feature | Notes | Source | Tier |
|---|---|---|---|
| VFX panel on the v0.8 timeline: lanes for emitters, tracks (light, shake, decal, post pulse, events), playhead, loop handles, scrub, stat cards | file-first `.vfx.ron` with `inherits:` | reuse (v0.8 U11) | MVP |
| Curve and gradient editors as popovers, shared `.curve.ron` and `.gradient.ron` assets | | reuse | v1 |
| Live preview in the viewport at a placed `VfxPlayer`, with parameters as sliders | the asset's named parameters | reuse | MVP |
| Event wiring: a typed GPU event to a sub-emitter, a light, a Gobo handler (`on vfx_event`) | `spell_arena` does this in code | adaptation | v1 |
| Budget view: instances, arena fill, GPU ms per type, *what happens at 10x* | Prism's budgets exist | reuse | v1 |
| Particle module editing in the graph editor (`kind: Particle`) | exists | reuse | MVP |

### 3.8 Shader graph (and compute graph when v0.9 lands)

| Feature | Notes | Source | Tier |
|---|---|---|---|
| The v0.8 graph workspace as is: canvas, blackboard, selection inspector, main preview, minimap, quick-add v2, Problems and Code drawer, Convert to code, Publish as node | hosted unchanged; saving writes the `.pgraph` | reuse (v0.8 U6 to U8) | MVP |
| Open from anywhere (double-click a graph asset, a material's *Edit graph*, a node's *Go to definition*) | | new | MVP |
| Subgraph and node library browser with docs | | reuse | v1 |
| Compute graph and `#[storage]` nodes | the v0.9 plan | later (v0.9) | when it lands |
| Graph diff (compare two versions side by side with changed nodes highlighted) | uses the stable node ids | new | Later |

### 3.9 Compute, GPU and debug views

| Feature | Notes | Source | Tier |
|---|---|---|---|
| Compute panel: jobs, frame strip (GPU ms per job), buffers table with a viewer and export, textures viewer, dependency canvas | against the Edit World locally and against the game through SLP | reuse (v0.8 U9, U10) | v1 |
| GPU debug views (`F5` cycle, `F6` NaN, `F7`), the pixel inspector with pin history, the thread inspector | Prism has them | reuse | MVP |
| *GPU events inspector*: typed events from particles with counts and a sample list | new on top of the event readback | new | Later |
| Readback of compute results into Gobo (`gpu::read`) with a watch | language §7 | new | v1 |

### 3.10 Script editor and tools

| Feature | Notes | Source | Tier |
|---|---|---|---|
| **Script editor** with syntax highlighting, completion (host API from `.fei`, project symbols, asset paths), inline type errors, hover with types and docs, go to definition, find usages, rename, format on save | the in-process analysis engine (language §11); text editing widget on Bevy's `EditableText` | new | v1 (Studio 0.3) |
| **Exported-fields preview** beside the code that regenerates the Details panel as you type | [`script_editor.html`](mockups/script_editor.html) | new | v1 |
| **Debugger**: breakpoints, conditional breakpoints, step in/over/out, **coroutine stepping**, call stack with suspended tasks, locals, watch, hover values, pause on trap | DAP client | new | v1 |
| Hot reload status and the reload report (tasks restarted, fields migrated) in the status bar and a toast | | new | v1 |
| REPL in the console bound to a VM (Edit World, or the running game) | `prism.script.eval` | new | v1 |
| Test runner for `@test` and checks | §2.7 | new | v1 |
| Snippets, templates (*New behaviour*, *New data type*, *New extension*), code actions (*add export*, *add @was*) | | new | v1 |
| Open in an external editor (VS Code, Zed) with the LSP binary and a DAP launch config generated | | new | v1 |
| Gobo documentation browser (`///` docs, host API reference) | | new | Later |

### 3.11 Console, logs, profiler

| Feature | Notes | Source | Tier |
|---|---|---|---|
| Console: structured logs from the Studio, the Edit World and the game, filter by source and level, click to jump to file and line (scripts, WGSL), clear, copy | `prism.log`; the v0.8 Problems vocabulary | adaptation | MVP |
| Problems panel (shaders, pipelines, graphs, scripts, assets, data validation) with fixes | v0.8 Problems | reuse | MVP |
| Profiler strip: frame ms, CPU/GPU split, entities, draw calls, script fuel | docked in play mode ([`play_mode.html`](mockups/play_mode.html)) | adaptation | MVP |
| Profiler panel: CPU spans, the **Prism GPU graph** per frame (jobs, passes, dependencies, `PrismTimings`), per-behaviour script cost (fuel and ms), flame view for scripts, frame capture and compare | | adaptation | v1 |
| Memory view: assets by size, GPU buffers, VM heaps | | new | Later |
| Frame debugger (draw call list with state) | RenderDoc is better; offer **Capture in RenderDoc** | later | Later |

### 3.12 Content creation areas (all Later unless noted)

| Area | Feature | Notes | Tier |
|---|---|---|---|
| **Animation** | glTF clip browser, an animation graph editor on the node canvas, timeline with keyframes for any reflected field, a sequencer for cutscenes that can call Gobo coroutines | the canvas and timeline exist | Later |
| **Terrain and foliage** | brush painting (height, splat, scatter) with stroke undo; GPU-driven by Prism compute (`erosion` is the seed) | `erosion`, `grass`, `GpuInstances` | Later |
| **UI authoring** | a Feathers/`bevy_ui` layout editor in BSN, with Gobo bindings (`on change`) | Feathers and BSN are the substrate | Later |
| **Audio** | bus mixer, clip browser with waveform, attenuation preview | | Later |
| **Input mapping** | `.input.ron` editor: actions, bindings, rebinding test | small and high value | v1 |
| **Localization** | `.loc.ron` table editor, missing-key report, pseudo-locale preview, `tr("key")` in Gobo | | Later |
| **Physics** | collider editing and debug draw (when the physics plugin choice is settled) | not decided by Prism | Later |
| **Navigation, AI debug** | nav-mesh overlay, behaviour state debug via Gobo's task view | | Later |

### 3.13 Build, export, tests

| Feature | Notes | Source | Tier |
|---|---|---|---|
| Build panel: Cargo output as structured messages, errors with file:line that open the editor at that line, warnings, timing | `cargo build --message-format=json` | new | MVP |
| Build settings and targets, **Build and Run**, **Package** | §2.6 | new | v1 |
| Cook report (size by kind and by dependency) | | new | v1 |
| Test panel, goldens with approve UI, `prism test` | §2.7 | new | v1 |
| *Play from here* (start the game at the selected camera or entity), *Play scene*, *Play project* | `prism.play.control` | new | MVP |

### 3.14 Extensions, collaboration, AI, polish

| Feature | Notes | Source | Tier |
|---|---|---|---|
| **Extension API** (extensions written in Gobo): commands, menu items, shortcuts, validators, type inspectors, importers for text formats, then panels | capability-gated and sandboxed (language §9) | new | v1 (commands, validators) / Later (panels) |
| Rust extensions through a **Project Studio** build | §4.2 | new | Later |
| **Command palette everywhere** (`Cmd+K`): every action has an id, a title, a shortcut and a scope; extensions register into it | the v0.8 `CommandRegistry` | reuse | MVP |
| Key maps (Prism, Blender, Unity) and a key-binding editor | v0.8 question 8 | reuse | v1 |
| Layouts: saved and named, per project; the dock tree stays optional (the v0.8 U13) | | reuse | v1 |
| Version control panel: status, diff of a scene as entity/override changes, commit, *compare with HEAD* | wraps git; never replaces it | new | v1 (status, compare) / Later (rest) |
| **Collaboration**: Git-based first (semantic merge, `prism merge`); live co-editing like Roblox Studio's Team Create is a different product, built on the patch algebra later | | new | Later |
| **AI-assist hooks** (optional, off by default): the command registry exposed as an MCP server, so an agent can run Studio commands, read the problems list and propose patches; nothing leaves the machine without an explicit opt-in | the registry is the natural surface | new | Later |
| Accessibility, UI scale 75% to 200%, reduced motion, density modes | v0.8 §3.8 | reuse | MVP |
| Crash reporting to a local file with a reproducible bundle (no network) | | new | v1 |
| In-app docs and `?` key overlay per panel | v0.8 | reuse | v1 |

### 3.15 What the MVP is

**Studio 0.1 "Workbench" is useful without a single script.** An artist or a Rust developer can:

1. open a Bevy project (or create one from a template) and see its assets as thumbnails;
2. author materials, VFX and shader graphs in the v0.8 editors, hosted in the Studio;
3. build a level: place meshes, lights and cameras in a viewport with gizmos and picking, organize them in a hierarchy, set components in Details, save a `.scene.ron`;
4. press **Play**: the game builds and starts in its own window, the console and a profiler strip show in the Studio, and edits to materials, VFX, graphs and scenes reach the running game on save;
5. undo and redo per document, with safe recovery, and commit the result to git with diffs a human can read.

It does **not** include prefabs and variants (Studio 0.2), scripting (0.3), the embedded game view (0.3), or build and export (0.4). §6 sizes each.

## 4. Architecture

### 4.1 Crates

The Studio is a Bevy app made of small crates, split the way the inspector already is: **a UI-less core that holds the state and the commands, and a Feathers UI on top**, so that headless tests cover the behaviour (the v0.8 rule that every control is a command message).

```
                             ┌────────────────────────── prism_studio (bin) ──────────────────────────┐
                             │ shell, panels, hub, viewport, hierarchy, asset browser, script editor,  │
                             │ debugger UI, test panel, build panel, extension host UI                  │
                             └──────┬───────────────────────┬───────────────────────────┬──────────────┘
                                    │                       │                           │
                    ┌───────────────▼─────────┐   ┌─────────▼──────────┐    ┌───────────▼────────────┐
 v0.8 (reused)      │ prism_inspector         │   │ prism_studio_core   │    │ prism_studio_script    │
                    │  widgets::kit, theme,   │   │  (UI-less) project, │    │  Gobo ⇄ Studio:        │
                    │  shell, palette,        │   │  documents, commands,│   │  type table → Details, │
                    │  panels (materials,     │   │  undo, SDM, patch,  │    │  extension host, REPL, │
                    │  VFX, graph, compute)   │   │  catalog, index,    │    │  DAP client, test run  │
                    └───────────┬─────────────┘   │  build runner, SLP  │    └───────────┬────────────┘
                                │                 │  client             │                │
                    ┌───────────▼─────────────┐   └─────────┬──────────┘    ┌───────────▼────────────┐
                    │ prism_inspector_core    │             │               │ gobo_analysis, gobo_dap │
                    │  (UI-less models,       │◄────────────┘               │ (language crates)       │
                    │  commands)              │                              └─────────────────────────┘
                    └───────────┬─────────────┘
 ┌──────────────────────────────▼───────────────────────────────────────────────────────────────────────────┐
 │ RUNTIME (stays in Prism, ships in games): prism_asset (formats, loaders, lossless save-back: ron_doc),    │
 │ prism_material, prism_nodes (.pgraph), prism_vfx, prism_particles, prism_compute, prism_instances,        │
 │ prism_debug, prism_scene (NEW: resolve patches, spawn through reflection), prism_studio_link (NEW, tiny,  │
 │ feature-gated: StudioLink plugin = BRP + prism.*), bevy_gobo + prism_gobo (the language runtime)          │
 └───────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

| Crate | Status | Ships in a game? | Notes |
|---|---|---|---|
| `prism_studio` | new, the binary | no | thin: wiring and the panels that exist only in the Studio |
| `prism_studio_core` | new, UI-less | no | `Project`, `Document`, `Command`, `UndoStack`, `Sdm`, `Patch`, `Catalog`, `Index`, `BuildRunner`, `SlpClient`, `AssetKind` registry; no `bevy_ui`, so it is testable headlessly and reusable by `prism` (the CLI) |
| `prism_studio_script` | new | no | the glue to the language: type table to Details schema, extension host, DAP client, REPL, test runner |
| `prism_scene` | new, **runtime** | **yes** | resolves a scene's chain and spawns it; the only Studio-born crate a game depends on, kept small |
| `prism_studio_link` | new, **runtime** | **dev only** | the `StudioLink` plugin; compiled out of shipped builds |
| `prism_inspector`, `prism_inspector_core` | **v0.8** | no | the Studio re-hosts them (§4.2); they gain a *backend* abstraction (local world or remote through SLP) |
| `prism_asset` (`ron_doc`, `save`) | existing | yes | the lossless document layer is promoted to a public `prism_doc` crate if the Studio needs it outside `prism_asset` |
| `prism` (CLI) | new | no | `new`, `check`, `build`, `test`, `merge`, `diff`, using `prism_studio_core` |

The language crates (`gobo_*`) are specified in [language-proposal.md §12](language-proposal.md#12-agnostic-layering-and-the-crate-layout).

### 4.2 Reusing the v0.8 inspector stack and Feathers, and the two editor modes

**The Studio is the v0.8 inspector in a different host.** The v0.8 overhaul builds the design system (tokens, type scale, icon font, density), the widget kit (`NumberField`, `PropertyRow`, `Category`, `DetailsPanel`, `Tooltip`, `ContextMenu`, `Toast`, `SplitView`), the shell (header, grouped tabs, resizable zones, status bar, the palette), and the panels (Materials, VFX, graph workspace, Compute, Problems) on **Feathers** (the widget crate `bevy_feathers`, now ported to BSN and out of experimental status in 0.19 [R1][R7]) and `bevy_ui`. In v0.8 that stack lives in an overlay on the *game's* window and operates on the *game's* world through command messages. For the Studio:

1. **A backend abstraction.** Every panel reads and writes through `InspectorBackend`: `Local(&mut World)` (today's overlay, and the Studio's Edit World) or `Remote(SlpClient)` (the game process). Because every control already emits a command message (`InspectorCommand`, `NodesPanelCommand`, `VfxPanelCommand`), a remote backend is *serialising those messages over SLP*; the panels do not change.
2. **A document layer in front of files.** In the Studio a panel does not edit an object in memory and hope; it edits a **document** (the lossless text), and the object is re-derived from it. This is what makes undo, external edits and format preservation hold (S3).
3. **A shell with a project, not a game.** The overlay's right column becomes the *right zone* of a real window, the bottom drawer holds Console, Problems, Build, Test and Timeline, a left zone holds the Hierarchy and Assets, the center holds the viewport and document tabs ([`studio_main.html`](mockups/studio_main.html)).
4. **The dock tree** (v0.8's optional U13) becomes more valuable in a standalone app; it stays optional and independent.

**Two editor modes**, answering "how does the editor know your Rust types?":

| | **Stock Studio** (default) | **Project Studio** (opt-in, later) |
|---|---|---|
| What it is | the prebuilt `prism_studio` binary | the project's own `[[bin]] editor`, which links the game crate and `prism_studio` as a library |
| Knows your types by | a **schema**: a JSON dump of the type registry (BRP's `registry.schema` machinery) produced by `cargo prism schema` (a tiny binary built from your crate that registers types and dumps) or fetched from a running game; cached in `.prism/schema/` | linking them |
| Starts in | about a second | after compiling your crate |
| User Rust systems in edit mode | no | yes (those marked `EditorSystem`) |
| Custom Rust inspectors, gizmos, asset kinds | no (Gobo extensions instead) | yes |
| Survives a broken `src/` | **yes** | no (it needs your crate to compile) |
| For | artists, designers, most of the time | a programmer who wants the editor to run their code |

The Stock mode is the MVP; Project Studio is what Jackdaw achieves with a rustc wrapper [R8], offered here as an ordinary Cargo binary because the Studio is a library.

### 4.3 The editor's own viewport

- The **Edit World** is a Bevy `World` inside the Studio's app (a second `SubApp`, so it has its own schedule and its own extracted render world, and the editor's UI never stalls on a heavy scene). It runs `PrismPlugins` and Bevy's default render and light plugins, and spawns the scene document through `prism_scene`.
- Its camera renders to an **image render target**; the viewport panel is a `bevy_ui` node showing that image, with pointer observers that translate UI events into camera and picking input. This is the same approach Prism's thumbnails and main preview already use (one pipeline for all of them).
- **Overlays** (grid, gizmos, outlines, icons) draw on a second camera in a dedicated render layer on top, so they never enter the scene's lighting or post stack and cost nothing in the game.
- **Picking** uses an ID buffer pass (entity index written to an `r32uint` target at the viewport's size), so a pick is one texel read, not a ray cast against everything; box select reads a rectangle. A mesh ray cast stays available for snapping.
- **Gizmos** are ours: Bevy's gizmo drawing for the visuals, our own interaction code (hover, drag, constraints, snapping) so the behaviour is testable by driving pointer events, the way v0.8 tests the canvas.
- **Cost control:** the viewport renders on demand (when the scene, the camera or an asset changes, or an animation is on), not every frame; a perf budget below.

### 4.4 The plugin model

Three layers, in order of how often they are used:

| Layer | Written in | Runs where | Can do | Cannot do |
|---|---|---|---|---|
| **Gobo extensions** | Gobo, in `extensions/*.gobo` (or a package) | the Studio's **extension VM**: sandboxed, fuel-limited, hot-reloadable | commands, menu items, shortcuts, validators, importers for text formats, inspectors for a type, later panels; read and edit the **document model** through `studio::edit` transactions | touch the filesystem outside the project, open sockets, load native code, block the UI (a hook has a fuel budget) |
| **Rust asset kinds and plugins** | Rust, as Cargo dependencies | in a **Project Studio** build | new asset kinds, custom panels, custom gizmos, render hooks | run in the Stock Studio |
| **Data** | RON/TOML | anywhere | key maps, themes, templates, layouts, snippets | n/a |

`AssetKind` (the registration for a file kind) is the central extension point and is deliberately small: `extensions()`, `parse(&str) -> Doc`, `write(&Doc) -> String`, `schema()`, `dependencies()`, `migrate()`, `thumbnail()`, `editor()`. Prism's own kinds are registered the same way, so the Studio has no privileged built-ins: an extension kind gets a browser entry, thumbnails, dependency tracking, undo and the Problems panel for free.

### 4.5 How the editor stays usable when the game code fails to compile

1. **The editor never links the game** (Stock mode). The game's types arrive as a **schema file**; the last good schema stays in `.prism/schema/` and is used until a build succeeds.
2. **Build errors are data.** `cargo build --message-format=json` is parsed into the Build panel; a failure changes the *Play* button to *Play last good build* and the status bar to *build failed (3 errors)*. Nothing else changes.
3. **Unknown types are preserved.** A scene that mentions `game::Enemy` when the schema has no such type shows an **opaque row** ("unknown type `game::Enemy`, 5 fields, preserved") and writes the value back byte-for-byte on save.
4. **Assets keep working.** Materials, VFX, graphs, data assets and Gobo scripts have no dependency on `src/`; the Edit World renders them whether or not the game builds.
5. **Resource limits.** Scripts and extensions run under fuel and memory limits and cannot hang the editor; a game process that hangs is killed after a timeout the user can change.

This is S8 made concrete, and it parallels what Prism already does for shaders (the shader gate keeps the last good version and shows the error).

### 4.6 Performance budgets (targets, not measurements)

Asserted in tests where possible, as in the v0.8 plan; measured in S18.

| Budget | Target |
|---|---|
| Studio start to the hub | under 2 s on an M-series Mac |
| Open a project of 5,000 assets (warm index) | under 3 s to a usable browser; cold index builds in the background with a progress row |
| Idle CPU (focused, nothing changing) | under 3% of one core; **0 frames drawn** when nothing changes (the UI redraws on demand) |
| Editor frame time with a 10,000-entity scene in the viewport | under 16.6 ms (60 fps) at 1080p, hierarchy and browser virtualized |
| Hierarchy and asset grid | virtual: cost proportional to rows visible, 100,000 entries without stutter |
| Edit to visible on screen | material slider under 16 ms; a saved material, graph or script under 200 ms |
| Save-to-play latency (a scene edit reaching the running game) | under 300 ms |
| Memory: the Studio itself plus a 5,000-asset project | under 1.5 GB |
| Entity budget of the UI | asserted per panel (collapsed means not spawned), as the v0.8 plan |
| SLP overhead in the game | under 0.2 ms per frame with a profiler subscription; zero when no Studio is attached |

## 5. Relation to Prism and to Bevy upstream

### 5.1 What stays in Prism (runtime crates, no Studio dependency)

Everything a *game* needs: the formats and their loaders (`prism_asset`, including the lossless save-back), the compilers and runtimes (`prism_nodes`, `prism_material`, `prism_vfx`, `prism_particles`, `prism_compute`, `prism_instances`), the debug views (`prism_debug`), the scene resolver and spawner (`prism_scene`), the language runtime (`bevy_gobo`, `prism_gobo`), and the tiny `StudioLink` plugin. **A shipped game never depends on the Studio.** `prism_inspector` and `prism_inspector_core` stay in the repository as the overlay for people who do not want the Studio.

### 5.2 What is Studio-only

The project and asset database (catalog, index, move and rename refactors), the document layer and undo, the hierarchy, viewport, gizmos and picking, the asset browser and importer UI, the script IDE and debugger UI, the build, cook and test UI, the hub, templates and samples, the extension host, the Project Studio machinery, and the `prism` CLI. These are the parts that *only matter when a human is editing*.

### 5.3 What to propose upstream to Bevy, in order of value

| # | Proposal | Why Bevy should want it | Prism's contribution |
|---|---|---|---|
| 1 | A **`.bsn` asset loader** with the editor-facing hooks (scene dependencies, a documented text grammar) | already planned [R1][R3]; editors are blocked on it | feedback from `prism_scene`; the SDM's patch model as a worked example |
| 2 | A **lossless parse and print** for `.bsn` (round-trip with comments, canonical output, edit in place) | every editor and every code-mod tool needs it; BSN write-back is on the list of infrastructure gaps filed from the Jackdaw side [R6][R8] | `ron_doc` is the same idea for RON and proves the UX (one edit, one line) |
| 3 | An **asset catalog**: a small, sorted, mergeable manifest of assets with stable ids | the open issue [R6]; solves renames without GUID noise in references | the `catalog.ron` design of §1.3.3 |
| 4 | **BRP additions**: schema versioning in `registry.schema`, a stable method-name policy across releases, a documented way to stream binary frames and large payloads | the Remote Protocol is the editor wire; method names changed between releases [R15] | the `prism.*` namespace as a worked extension |
| 5 | **Feathers widgets** the editors need and Feathers lacks: a splitter, tooltip, context menu, multi-line text with selection, a virtualized list and tree | the v0.8 plan found none in 0.20.1 and builds them behind `widgets::kit`; Feathers is meant for editors and inspectors [R7] | upstream the kit's primitives once stable (the same widgets the official editor will need) |
| 6 | An inspectable **scene patch API**: read a `Scene`'s patches as data from outside the macro | editors must show "this value comes from here" | the source-tag model of §1.4 |
| 7 | Runtime-registered **dynamic components with drop glue** documented as supported | the scripting crates need it [R16] | `bevy_gobo`'s script components are the use case |

Each is a small, separable upstream contribution, in the order a solo author can afford. None blocks the Studio: every one has an interim in the Studio and is replaced when the upstream version exists.

### 5.4 Building on the official editor direction, not against it

The official Bevy editor is still a **prototype repository** in heavy development, with Feathers as its widget layer and BSN as its scene format [R4][R7]. Nothing in this proposal competes with that; it **bets on the same two pillars** and hedges the rest:

- *Same scene model* (BSN-shaped, adopting `.bsn` when it exists), *same widgets* (Feathers), *same wire* (BRP).
- **Prism's panels are shell-agnostic.** Because they sit on `InspectorBackend` and the command messages, the Materials, VFX, Graph and Compute panels can be hosted by *any* shell, including a future official editor, as an extension crate. If that editor ships and is good, the right move is to offer the Prism pillars as its extensions and let the Studio's shell be one of several hosts. This is the hedge against risk 2 in §7.
- The Studio is **not a fork** and does not patch Bevy.

## 6. Roadmap

Sessions are named **S0…S18** and sized like the UX proposal (S = a day, M = two to three, L = four to six), each with the usual method (one agent at a time, small commits, `scripts/gate.sh` in the usual configurations, a "Deviations (Sn)" section appended to this file, leftovers turned into beads). Gobo's sessions are **L0…L6** in the language proposal; the dependencies between the two tracks are explicit.

### 6.1 Prerequisites from v0.8

The Studio is built on the v0.8 stack and **does not start before** U0 to U3 (design system, widget kit, shell) have landed; it needs U4 (Details), U5 (undo) and U7 (the graph workspace) before the milestone that hosts them. It does **not** wait for the polish sessions (U8 to U12), which run in parallel. The v0.9 compute-graph work is independent; the Studio shows `kind: Compute` graphs when they exist.

### 6.2 Milestones and sessions

| Session | Content | Depends on | Size |
|---|---|---|---|
| **S0 Spikes** | Seven spikes, each GO, GO-with-changes or NO-GO: (a) the v0.8 shell running as a **standalone app** with no game; (b) the **Edit World** as a sub-app rendering to an image with ID-buffer picking and a gizmo; (c) **BRP attach** to a game process and `registry.schema` for user types, offline; (d) **process launch plus `prism.hello`** and the embedded-view options on macOS (`IOSurface`) versus a frame stream; (e) a **lossless document** for `.scene.ron` reusing `ron_doc` (comments, order, one edit one line); (f) **BSN on 0.20.1**: is there a loader, a lossless writer, a way to read patches; (g) **fidelity**: a material and a VFX render the same in the Edit World as in a game (golden). Output `docs/studio/spikes.md` | v0.8 U3 | S |
| **S1 Project core** | `prism_studio_core`: `Project`, `Prism.toml`, project open and new, the Cargo runner and Build panel data, the file watcher, the catalog and the dependency index, `.prism/` layout; `prism new` and `prism check` | S0 | M |
| **S2 Shell and documents** | `prism_studio`: the standalone window on the v0.8 shell (zones, tabs, status bar, palette), the hub, the project bar, settings; the **document manager** (lossless documents, dirty state, per-document undo, external-change prompts) | S1, v0.8 U3 | M |
| **S3 Asset browser** | virtual grid and list, per-kind thumbnails, filters and search, create, rename, move with referrer rewrite, delete with *used by*, drag and drop, import settings from loader settings, the dependency view | S2 | L |
| **S4 Scene model** | the SDM, the `.scene.ron` kind, `prism_scene` (resolve and spawn), the hierarchy panel (virtual, reparent, rename, visibility, lock), schema-driven component Details, add and remove component | S2, S0(c) | L |
| **S5 Viewport** | the Edit World as a sub-app, camera, picking, selection outline, translate and then rotate and scale gizmos, snapping, grid, view modes, focus; scene tabs | S4 | L |
| **S6 Prism panels hosted** | Materials, VFX, graph workspace, Compute and Problems hosted in the Studio as file-first documents; one shared preview; the Details control set bound to documents | S2, v0.8 U4, U7 | M |
| **S7 Play and link** | `prism_studio_link` (`StudioLink`), process launch and kill, SLP control plane and `prism.hello`, console and logs, the hierarchy mirror and live values, the profiler strip, hot-reload confirmation, the game in its own window | S0(d), S4 | L |
| **Milestone Studio 0.1 "Workbench" (MVP)** | S0 to S7. Gate: open the Halflight sample, edit a material, a VFX and a graph, place objects, save, Play, edit while playing, undo, commit | | ≈ 30 days |
| **S8 Patch algebra and prefabs** | `Patch`, chain resolution, instance Details with source tags and revert, writes as one line, **Apply to prefab**, variants, exposed parameters, `sealed`, orphans, cycles; the `#[instance]` auto-detection and **Make unique** | S4, S5 | L |
| **S9 Data assets** | the kind, the schema from reflection, inheritance, Details with source tags, where-used, validation in Problems; Gobo-defined `data` types and `validate` once **L1** exists (Rust-reflected schemas work without it) | S8, (L1) | M |
| **S10 Undo, history, recovery** | the project stack and groups, the History panel, `.prism/history` safety net, the play-mode **change set** (Keep, Discard) | S2, S8 | M |
| **Milestone Studio 0.2 "Instances"** | S8 to S10. Gate: a pedestal prefab, a red variant, three instances with overrides, Apply to prefab, undo of the group, a clean diff | | ≈ 11 days |
| **S11 Script integration I** | the `.gobo` kind, the script editor (highlight, diagnostics from the analysis), the **type table → Details**, exports stored in scenes, `@was` scene migration, hot reload hook | S8, **L2, L4a** | M |
| **S12 Script integration II** | the reload report, the **debugger UI** (DAP client), the REPL console, the test runner panel, the `extension` host | S11, **L3, L4b** | L |
| **S13 Embedded game view** | the shared surface (macOS) or frame stream, input forwarding, play in a viewport tab, resolution presets | S7, S0(d) | L |
| **Milestone Studio 0.3 "Script"** | S11 to S13. Gate: the Halflight door and enemy behaviours edited, debugged at a breakpoint inside a coroutine and hot-reloaded while playing | | ≈ 13 days |
| **S14 Build and export** | `prism build`, the cook, the report, macOS packaging | S7 | M |
| **S15 Tests and goldens** | the Test panel, checks, the golden approve UI, `prism test`, JUnit | S7, S11 | M |
| **S16 Profiler and GPU views remote** | the v0.8 Compute and viewers over SLP, script fuel per behaviour, flame view | S7, v0.8 U9, U10 | M |
| **S17 Templates, samples, onboarding** | hub templates, the Halflight sample, the first-run tour, `?` overlays | S2 | M |
| **S18 Polish, acceptance, milestone** | motion pass, copy sweep, the budgets of §4.6 measured and recorded, the author's hand-check, guides, CHANGELOG, the full gate | all | M |
| **Milestone Studio 0.4 "Ship"** | S14 to S18, then **Studio 1.0** after the dogfood sign-off (§6.3) | | ≈ 15 days |
| *Later* | Project Studio, extension panels, animation, terrain and foliage, UI authoring, audio, input and localization editors, version-control panel, Windows and Linux, collaboration, AI hooks | | |

**Cut order**, last first (if sessions overrun): everything after S18; S16; S13 (the game stays in its own window); S12's `extension` host; S10's History panel (the safety net stays); S9. **Never cut:** S0 to S5 and S7, S8.

**The MVP is early on purpose.** Studio 0.1 needs *no scripting* and *no prefabs*: it is the inspector's panels in a real window with a scene, a viewport and Play. That is a tool the author can use to make the dogfood game's materials, effects and layout while the later milestones are built.

### 6.3 Dogfooding: a small original game drives the priorities

**Halflight** (working title) is a small, original, top-down 3D action-puzzle, built **in the Studio from Studio 0.1 on**, and used as the acceptance test of every milestone. You carry a prism that splits white light into colours; ruined halls are dark; beams of light open doors, wake crystals and burn the shades that creep in the dark. Five rooms, one boss, about ten minutes.

It is chosen because it needs *every* part of the Studio and of Prism at once, and each need has a Studio feature behind it:

| Halflight needs | Studio feature that makes it | Milestone |
|---|---|---|
| refracting glass, crystals, a dissolve, a hologram door | graph and material editors hosted; the `material_zoo` and `dissolve` graphs as seeds | 0.1 |
| beams, impacts, shade death embers, a GPU event on a beam hit | the VFX timeline, typed GPU events; `spell_arena` as the seed | 0.1 |
| five rooms with pedestals, doors, torches | hierarchy, viewport, scenes | 0.1 |
| six crystal colours, each pedestal slightly different | prefab, variant, exposed parameters, `#[instance]` tint (free) | 0.2 |
| weapon and shade stats | data assets with inheritance and validation | 0.2 |
| a door that opens, a shade with a coroutine AI, a beam puzzle | Gobo behaviours, debugged at a breakpoint inside a coroutine | 0.3 |
| the boss intro, a dialogue | a cutscene coroutine, `wait`, structured concurrency | 0.3 |
| a build someone else can run | build, cook, checks and goldens in CI | 0.4 |

Rule: **if building Halflight does not need a feature, the feature waits.** Halflight's repository is also the `Halflight` sample in the hub and the project template for *Checks*.

## 7. Risks

| # | Risk | Likelihood and impact | Mitigation |
|---|---|---|---|
| 1 | **Bevy's release churn** (about one release every three months; 0.19 in June 2026, 0.20 in October) [R1][R2] breaks the Studio, the protocol or the schema each time | high, medium | Decision D1 holds: one Bevy per Prism minor, latest only; everything Bevy-facing goes through `prism_bevy_compat`; SLP states the Bevy version and a small adapter handles method renames; the SDM and formats are Prism's, so a BSN or Feathers change touches a serializer or a widget wrapper, not the model; the *Track Bevy main* bead already exists |
| 2 | **The official Bevy editor** ships and makes the Studio redundant, or ships and conflicts | medium, high | §5.4: same pillars (BSN, Feathers, BRP), Prism panels shell-agnostic and offerable as extensions; the Studio's unique value is Prism's pillars, not the shell; reassess at each Bevy release |
| 3 | **Scope for a solo author.** An editor plus a language is the size of a company's first year | high, **highest** | The MVP needs no language. Milestones are gated by the dogfood game; the language starts at its smallest useful core (L1) and is a separate track that can pause without stopping the Studio; the cut order is explicit; every session reuses v0.8 foundations; features without a Halflight need wait |
| 4 | **Type-registry fidelity**: the schema dump misses types (non-reflected components, generics, `bevy_reflect` limits) | medium, medium | unknown types are preserved opaque; the Project Studio mode exists for full fidelity; the spike S0(c) measures coverage on Prism's own types first |
| 5 | **Lossless text editing** drifts from canonical output or corrupts a comment | medium, high | `ron_doc` is proven for `.mat.ron`; every `AssetKind` has round-trip goldens (open, edit nothing, save: byte-identical); a fuzz test on edits; `.prism/history` is the net |
| 6 | **The embedded game view** is platform-specific and fiddly | high, medium | it is not in the MVP; the separate window works everywhere; the spike S0(d) picks the mechanism before S13 is scheduled |
| 7 | **Two renderers of one scene** (Edit World and game) diverge | medium, medium | same crates and plugins; the S0(g) golden and a standing check that renders a scene both ways and compares |
| 8 | **UI cost grows** (a hierarchy, a browser, a viewport, a profiler in one process) | medium, medium | on-demand redraw, virtualization everywhere, entity budgets asserted in tests (the v0.8 rule), the Edit World in a sub-app |
| 9 | **Feathers is young**; its API moved in 0.19 and 0.20 [R1][R2] | medium, low | everything behind `widgets::kit`; upstream the primitives once stable |
| 10 | **BSN diverges** from the interim `.scene.ron` in a way the SDM cannot absorb | low, medium | the SDM models BSN's semantics (patches, includes, names) not its syntax; the S0(f) spike re-checks; a migration exists by design |
| 11 | **Platform support**: the author is on macOS; Windows and Linux regress unseen | high, medium | CI on all three from S2 (build and headless checks); manual verification postponed, stated honestly in the release notes |
| 12 | **Protocol drift** between a Studio and a game built with a different Prism | medium, low | `prism.hello` negotiates; an incompatible pair says so and offers a rebuild |
| 13 | **Jackdaw and others occupy the space** with a faster-moving, narrower editor | medium, low | differentiation is not "a Bevy editor" but *materials, compute, VFX, graph, scenes and a language as one workflow*; keep interop (BRP) so users are not locked in |
| 14 | **A design nobody hand-checked** feels wrong (the lesson of the curve editors, prism-9g0.24) | medium, medium | the author is the reviewer of feel at the end of S5, S7, S8 and S12, with a hand-check list as in v0.8 |

## 8. Open questions for the author

1. **Scene format: wait for BSN, or define an interim?** **Recommended:** an interim `*.scene.ron`, BSN-shaped and owned by the SDM, with `.bsn` adopted when Bevy ships a loader *and* a lossless writer. BSN has no asset loader in 0.19 or 0.20 [R1][R2]; waiting blocks the Studio, and the SDM makes the migration a serializer swap.
2. **One scene unit (level, prefab and variant are roles of one file), or separate formats?** **Recommended:** one. It is BSN's and Godot's model, halves the concepts and makes every level instanceable. The `role` header keeps the UX distinctions.
3. **Should references carry a GUID (Unity, Godot style) or only paths?** **Recommended:** paths only, with GUIDs in `catalog.ron` for repair. References stay readable and Bevy-native; moves made in the Studio are lossless; external moves are detected and repaired. Revisit only if repair proves unreliable in dogfooding.
4. **Play model: in-process or a separate game process?** **Recommended:** a separate process, with the Studio's own Edit World for editing (§2.2). It is the only design that survives a broken game, keeps the debugger honest and needs no dylib story; the cost is a second renderer and, at the MVP, a game window beside the Studio.
5. **Stock Studio (schema-driven) or Project Studio (links your crate) first?** **Recommended:** Stock first; Project Studio later as an opt-in `[[bin]] editor`. Stock starts instantly, survives a broken `src/` and covers artists and designers; Project Studio is for programmers who want their systems in edit mode.
6. **What language for extensions?** **Recommended:** Gobo first (sandboxed, hot-reloadable, no compile), Rust extensions through the Project Studio. A Rust-only extension model needs a stable ABI that does not exist.
7. **Where does the Studio live?** **Recommended:** the same repository and workspace (`crates/prism_studio*`, `lang/gobo/`), not published until the first release, then published as a binary crate and a set of `bevy_prism_*`-style libraries. It shares the inspector crates, and a second repository would double the release work for a solo author.
8. **Platform order?** **Recommended:** macOS on Metal first (the author's machine), CI builds for Windows and Linux from S2, manual support after the first release. Say so in the README.
9. **Embedded game view: when?** **Recommended:** after the MVP (S13, Studio 0.3), `IOSurface` on macOS first. The separate window is good enough to ship the Workbench.
10. **When does scripting enter?** **Recommended:** the Studio MVP ships *without* scripts; Gobo starts as the smallest core (L1) in parallel and enters the Studio at S11. If the language slips, the Studio still ships 0.1 and 0.2.
11. **Project manifest: `Prism.toml` or `[package.metadata.prism]` in `Cargo.toml`?** **Recommended:** `Prism.toml`. The Studio rewrites it often, and editing `Cargo.toml` under a user's feet breaks the "a project builds without the Studio" promise.
12. **How are overrides stored?** **Recommended:** as a map of address to value, one line each (`"crystal:Pulse.period": 1.4`), `added` and `removed` lists beside it. It diffs and merges by line and by key.
13. **Is `sealed` (a field that instances cannot override) in the first version?** **Recommended:** yes, as an attribute on exposed parameters, Gobo `export`s and prefab fields. It is cheap in the model and is what designers need to keep a prefab's invariants.
14. **Where should an override go by default on *Apply*: the variant or the prefab?** **Recommended:** a menu that defaults to the **nearest** link (the variant the instance was made from), with the prefab one click away, and the number of affected instances shown. Applying to the base silently changing other prefabs is the Unity trap.
15. **Undo model?** **Recommended:** a stack per document, a project stack for multi-file groups, and the `.prism/history` safety net. It extends the v0.8 decision (one stack per scope) and makes undo robust because documents are text.
16. **License of the Studio?** **Recommended:** MIT OR Apache-2.0, the same as Prism (decision D7), including the language. A different license for the editor would split the community.
17. **Should the Studio expose its commands to AI agents (an MCP server)?** **Recommended:** later, off by default, local only, with every action visible in the History. The command registry makes it nearly free; trust is the work. Never send project content to a service without an explicit opt-in.
18. **Collaboration: Git-based first, or live co-editing?** **Recommended:** Git-based first (semantic merge, readable diffs, Compare with HEAD). Live co-editing (Team Create style) is a second product; the patch algebra is the right basis for it later.
19. **Should the dogfood game be Halflight or something smaller?** **Recommended:** Halflight, scoped to five rooms and ten minutes, built in milestone order, with the cut rule that a feature it does not need waits.
20. **Fork Feathers' missing widgets (splitter, tooltip, context menu, tree) or wait for upstream?** **Recommended:** build them behind `widgets::kit` as v0.8 plans, and offer them upstream once stable (§5.3). Never patch a vendored Bevy.

## Research notes and sources

**How this was researched.** The sources below were read through web search on 2026-12-06; search summaries, not full-page reads, are the evidence for several (marked). `crates.io` availability was checked through its API the same day. Bevy facts about 0.19 and 0.20 come from the release posts and docs.rs pages named below; where a fact is *not* confirmed by a source I read (the exact Bevy 0.20 BSN loader status beyond the 0.19 notes, PlayCanvas, Unreal package redirectors, how Defold hot reloads), the text says "prior knowledge" or states the uncertainty. Prism's own facts (formats, `ron_doc`, `save_material`, the shader gate, `#[instance]`) come from the repository at the commit named in the header.

- **[R1]** Bevy 0.19 release notes: BSN lands as `bsn!`; no first-party `.bsn` loader yet; Feathers on BSN. <https://bevy.org/news/bevy-0-19/>
- **[R2]** Bevy 0.20 release notes (BSN syntax cleanup; Feathers additions; 227 contributors). <https://bevy.org/news/bevy-0-20/>
- **[R3]** BSN: the original PR with the design (patches), the `bevy_scene` docs, and a community guide for the 0.20 syntax (`@` prefix, `:` caching, "inheritance" removed in PR 24367). <https://github.com/bevyengine/bevy/pull/20158> · <https://docs.rs/crate/bevy_scene/0.19.1> · <https://taintedcoders.com/bevy/bsn> (a third-party page; low authority)
- **[R4]** The official editor prototypes repository: "a prototype for a shippable Bevy Editor, in heavy development". <https://github.com/bevyengine/bevy_editor_prototypes>
- **[R5]** Bevy asset processing: `AssetProcessor`, `.meta` files, `LoadTransformAndSave`, processed output not to be versioned; the design PR. <https://docs.rs/bevy/0.18.1/bevy/asset/processor/> · <https://github.com/bevyengine/bevy/pull/8503>
- **[R6]** Bevy issue 23637: an asset catalog for shared, named `.bsn` assets (and BSN editor-infrastructure gaps). <https://github.com/bevyengine/bevy/issues/23637>
- **[R7]** `bevy_feathers`: widgets for editors and inspectors. <https://docs.rs/crate/bevy_feathers/0.18.0>
- **[R8]** Jackdaw, a Bevy 3D editor: JSN scene format, extensions sharing the editor's compiled types through a rustc wrapper, planned move to BSN. <https://docs.rs/crate/jackdaw/latest>
- **[R9]** Jackdaw's JSN format and architecture documents. <https://jbuehler23.github.io/jackdaw/developer-guide/jsn-format.html>
- **[R10]** Unity prefab variants, nested prefabs and the YAML serialization of a prefab instance (`m_SourcePrefab` by `guid`). <https://docs.unity3d.com/Manual/NestedPrefabs.html> · <https://docs.unity.com/en-us/engine/current/manual/working-with-gameobjects/prefabs/prefab-variants> · <https://docs.unity.com/en-us/engine/6000.0/manual/working-with-scenes/text-scene-format/yaml-prefab-example.md>
- **[R11]** Godot: the `.tscn` format, inherited scenes and editable children (with their forum-reported pitfalls: duplicate UIDs, overrides lost on save), GDScript exports. <https://docs.godotengine.org/en/4.5/engine_details/file_formats/tscn.html> · <https://docs.godotengine.org/en/4.6/tutorials/scripting/gdscript/gdscript_exports.html>
- **[R12]** Fyrox: prefab property inheritance through `InheritableVariable`, automatic since 0.28. <https://fyrox.rs/blog/post/feature-highlights-0-28>
- **[R13]** Flax: C# script hot reload serializes scene objects, reloads only user assemblies, keeps the editor running. <https://flaxengine.com/blog/flax-facts-16-scripts-hot-reload/>
- **[R14]** Unreal data assets and primary data assets; inheritance guidance (Data-Only Blueprints). <https://dev.epicgames.com/documentation/unreal-engine/data-assets-in-unreal-engine>
- **[R15]** `bevy_remote`, the Bevy Remote Protocol: JSON-RPC 2.0, `world.*` methods, `registry.schema`, `+watch`. <https://docs.rs/bevy_remote>
- **[R16]** Scripting crates for Bevy: `bevy_mod_scripting` (Lua and Rhai, generated bindings pinned to the exact Bevy patch) and `bevy_scriptum`. <https://github.com/makspll/bevy_mod_scripting> · <https://docs.rs/crate/bevy_scriptum/0.11.0/source/README.md>
- Also consulted: Defold collections and collection factories (the prefab equivalent) <https://defold.com/manuals/glossary>; O3DE project and gem templates <https://docs.o3de.org/docs/user-guide/build/templates/>; Roblox Studio's script editor and Luau type checking <https://create.roblox.com/docs/luau/type-checking>. PlayCanvas templates and Unreal package redirectors are from prior knowledge and not re-verified.
