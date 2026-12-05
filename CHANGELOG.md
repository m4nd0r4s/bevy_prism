# Changelog

All notable changes to Prism. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [semantic versioning](https://semver.org/spec/v2.0.0.html). Before 1.0, breaking changes may happen in minor versions.

## [Unreleased]

### Added

- **Shader graph, session G4, "Materials-as-data gaps"** (prism-c9z.16, with prism-c9z.10, c9z.11, c9z.22 and c9z.34; v0.7.0 in progress). Design in [`docs/shader-graph-proposal.md`](docs/shader-graph-proposal.md) and its "Deviations (G4)"; guide in [`docs/guide/materials.md`](docs/guide/materials.md) ("Data in a dynamic material") and [`docs/guide/shader-graph.md`](docs/guide/shader-graph.md) (section 3, "Data"); example `graph_data`. Every capability has a typed twin and an exact (0/255) comparison.
  - **Per-entity values in a dynamic material and in a graph**: `instances: ( wetness: 0.0 )` in a `.mat.ron`, an `Instance` property in a graph (`<name>::instance_at(in.tag).wetness`), and the `DynamicInstance` component (`DynamicInstance::new().with("wetness", 0.8)`) for each entity; the values of a definition live in one array buffer, so the entities that share a material and a mesh stay one draw.
  - **Textures of every kind**: `Cube("..")`, `D3(..)` and `D2Array(..)` in a dynamic `.mat.ron`, `Texture(dim: Cube | D3 | D2Array)` in a graph, and the nodes `SampleTextureCube`, `SampleTexture3d`, `SampleTexture2dArray` with their `Level` forms. `Storage("rgba8unorm")` declares a **`GpuTexture`** a kernel writes (read with `textureLoad`); the material becomes a consumer of the image in the compute graph.
  - **Enum variants and globals**: `Enum(Medium, (Low, Medium, High))` in a dynamic material and `Variant(.., values: [..])` in a graph (the defs `QUALITY` and `QUALITY_<VARIANT>`), read in a graph with **`StaticSwitchEnum`** (nested static switches); `globals: ("weather")` and the graph's `Global(name, fields)` read a `MaterialGlobals` (the graph lists the members it reads).
  - **Params**: a `#[derive(GpuType)]` struct is a `#[param]` of a typed `.mat.ron`, member by member (`MatType::Struct`, read and written by name like the particle modules' struct params); a `Mat4(c0, c1, c2, c3)` param in a dynamic material and a `Mat4` graph property.
  - **The dynamic root keys** (prism-c9z.22): `features: (clearcoat, ..)`, `double_sided`, `fog`, `render_method`, `depth_write`, `depth_test` and `sort_bias`, in `ROOT_KEYS`, the loader, `SurfaceMaterialInfo` and "Save as"; the graph's `settings` has the same keys and `features: [..]`, and a connected feature port with its feature off is a warning.
  - **One module per definition** (prism-c9z.11): two dynamic materials or two graphs with the same `name` and different layouts both draw (the second in `prism_generated::<name>__<id>`, with a copy of its user module), a graph's preview material is the module `<name>__preview`, and a graph's `name` defaults to the file's stem. `DynamicDefs::conflicts` and `DefConflict` are removed.
  - **Example `graph_data`**: five spheres sharing one graph material with a different wetness and shade each, a cube texture built in code and an enum that makes them metallic (original art, `PRISM_EXIT_AFTER` script).
  - The erased material gained read-only storage and storage-texture bindings; the node palette has 318 nodes (7 more).
- **Shader graph, session G3, "Subgraphs and lighting"** (prism-c9z.15, with prism-c9z.4, c9z.33 and c9z.38; v0.7.0 in progress). Design in [`docs/shader-graph-proposal.md`](docs/shader-graph-proposal.md) and its "Deviations (G3)"; guide sections 4 and 5 of [`docs/guide/shader-graph.md`](docs/guide/shader-graph.md); examples `graph_toon` and `graph_lights`.
  - **Subgraphs**: a graph of `kind: Subgraph(inputs, outputs)` with `SubInput`/`SubOutput` is a function; a `Subgraph("path")` node calls it. One function per distinct subgraph per module (two outputs or more return a `<Name>Out` struct, a texture input is the texture and its sampler), pure (no `Property`, `Input`, `Varying`), its stage the strictest of its nodes, recursion an error with the chain. The loaders read subgraphs as loader dependencies, so editing one recompiles every graph that uses it; an error inside names the subgraph's file.
  - **Light models authored as nodes**: `settings.model: Graph` adds a `LightOutput` chain (required) and an `AmbientOutput` chain (optional) that compile to `light@1`'s `light()` and `ambient()`; `model: Graph("path")` takes them from a `kind: Light` graph shared by materials (its properties join each layout, a name clash names both files); `model: Custom` with `light: Wesl(path)` writes forwarding wrappers. `LightInput`, `AmbientInput` and `SurfaceValue` nodes read the fields; the 16 `light_std` and shading functions that take `LightInput`, `AmbientInput` or `Surface` are nodes that pass the chain's own values. Derivatives and anything that reads the surface chain are `graph::stage` errors with the route-through-`custom` help, and `route_through_custom` makes the edit. A preview mode synthesises `l` and `s` for thumbnails (G7).
  - **Model selection**: `Lit`, `Unlit`, `Toon`, `Foliage` and `Cloth` on the output, with the new `toon_params`, `foliage_params` and `cloth_params` nodes packing `Surface.custom`.
  - **Examples** `graph_toon` and `graph_lights` (original art, `PRISM_EXIT_AFTER` scripts): the `Toon` model chosen on the output equals the hand-written model, a toon light as nodes equals the hand-written light, the `StandardLight` graph equals `Lit` (all 0/255), and each light follows the sun.
- **Shader graph, session G2, "Node library"** (prism-c9z.14, with prism-c9z.2, c9z.3, c9z.31 and c9z.32; v0.7.0 in progress). Design in [`docs/shader-graph-proposal.md`](docs/shader-graph-proposal.md) and its "Deviations (G2)"; how to write a node in [`docs/guide/shader-graph.md`](docs/guide/shader-graph.md); every node in the generated [`docs/guide/shader-graph-nodes.md`](docs/guide/shader-graph-nodes.md).
  - **The `@node` scanner and `.nodes.ron` sidecars** (`prism_nodes::scan`, on `wgsl-parse`): `/// @node(category, name, keywords, icon, deprecated)`, `@param(port, range, default, ui, hidden)`, `@out(..)`, `@stage(any | fragment | vertex | compute | light | ambient)` and `@requires(..)` above a WESL function make it a node; the ports come from the signature (a texture and its sampler are one port, a struct return is one port per member, a struct input is skipped with a note). A sidecar (`Nodes(module, nodes, hide)`) wins over the annotation, which wins over the signature; `renamed_from` migrates a graph in memory and `deprecated` warns.
  - **The `NodeLibrary` resource** (`prism_asset`, added by `PgraphPlugin`): the built-in libraries, every `register_wesl_module` (with the new `register_wesl_sidecar`), the folders of `NodeLibrarySettings::roots` (default `nodes`, `shaders/nodes`, `materials/nodes`) and the modules a graph imports; **hot reloaded** on `AssetEvent<Shader>`, and the graphs that call a function whose ports changed recompile. A function with `/// @node` in your own `.wesl` is a node on the next frame, and the compiler adds its import. `NodeLibrary::builtin()` and the explicit signature table are gone.
  - **The full basic set of proposal 2.4.1**: 90 intrinsics (`OneMinus`, `Fma`, `Trunc`, the inverse and hyperbolic trigonometry, `FaceForward`, `Transpose`, `Determinant`, `MakeMatrix`, `SplitMatrix`, `Append`, `Bitcast`, `And`/`Or`/`Not`/`Any`/`All`, `Pi`/`Tau`/`E`/`Golden`, `Ddx`/`Ddy`/`Fwidth`, `Time`, `SinTime`, `ViewDirection`, `ScreenPosition`, `Fresnel`, ..), `Mul` over matrices, and **`Transform(from, to, kind)`** over object, world, view, clip and tangent space (it replaces the G1 stop-gaps `ToWorld*`: `ToWorldPosition` and `ToWorldNormal` still read, as `Transform`). 289 nodes in all, with 199 library functions.
  - **New WESL functions**, each tested on the GPU against a CPU reference (max error 2.4e-6): `math::{posterize, length_squared, project, inverse3, rotate_axis, inverse_transform_point, inverse_transform_direction, tangent_basis}`, `color::{oklab_mix, blend_* (nine modes)}`, `uv::{tiling_offset, unpack_normal, normal_strength, normal_blend_rnm, normal_blend_whiteout, normal_from_gradient, normal_from_height}`, and for the view `scene::{world_to_view, view_to_world, world_to_view_dir, view_to_world_dir, world_to_clip, clip_to_world, delta_time}`.
  - **Every function of the libraries is annotated** (`bevy_prism::{math, random, color, noise, sdf, uv, scene, light_std, shading::*}` and the 68 particle blocks): light functions are `Lighting` and `light`/`ambient` (G3), particle blocks `compute` or `any` (G8), internal helpers are in the modules' `.nodes.ron` `hide`. The annotations are comments: the compiled shaders and every library test are unchanged. **The coverage test** fails when a function is none of node, hidden or skipped on purpose; one node per library function compiles and validates with naga.
  - Fixed: a `Swizzle` of arithmetic lost its parentheses (`(a * b).xyz` was written `a * b.xyz`).
- **Shader graph, session G1, "Format and compiler"** (prism-c9z.13, with prism-c9z.1 and c9z.23 to c9z.27; v0.7.0 in progress). Design in [`docs/shader-graph-proposal.md`](docs/shader-graph-proposal.md) and its "Deviations (G1)", guide stub in [`docs/guide/shader-graph.md`](docs/guide/shader-graph.md).
  - **`prism_nodes`** (Bevy-free, no dependencies): the `.pgraph` model, types and conversions, a reader that keeps the line of every node and port (errors with a "did you mean"), the **canonical writer** (parse-then-write is byte-identical) and `migrate`, and `compile(graph, library, options)`: the ten passes for `kind: Surface` (`surface()` and `vertex()` with `Varyings`, a mandatory type checker, stages, static switches with hoisting and fused blocks, common subexpressions, dead nodes, inlining, deterministic emit) with a source map and diagnostics (code, node, port, `file:line`, help). The same graph gives the same text whatever the order, ids or positions of its nodes. The light and ambient node kinds and the other graph kinds are reserved in the format.
  - **Loaders** in `prism_asset` (feature `graph`, on with `bevy_prism`'s `assets`): `.pgraph` as a `Shader` (a typed material's `shader =`, with `file_dependencies` for the user modules it calls), as a `DynamicSurfaceMaterial` (the graph owns the layout), and `graph: "x.pgraph"` in `.mat.ron` (values by name; an unknown name is an error). One loader per asset type: the plugin order never decides. Compile errors are raised as `ShaderError` at the node's line and kept in `GraphDiagnostics`; errors of the generated WESL map back to the node.
  - **No-op guard** (`prism_shader::GeneratedShaders`): a generated shader whose text did not change rebuilds no pipeline, so moving a node, editing a param default or the echo of an own save costs 0 pipeline rebuilds; editing a constant or a wire costs 1, like a `.wesl` edit.
  - **`moss_stone.pgraph`** compiles to the proposal's text and draws **exactly** (0/255, `Tolerance::Exact`) what its hand-written twin draws, on every route; the `graph_moss` example checks it in a window.
  - Compile time (release): 0.06 ms for the sample, 0.35 ms for a 76-node graph, 4.4 ms for 500 nodes.

### Removed

- The v1 particle names that 0.6.0 kept as deprecated for one release (prism-3xc.20): `#[derive(VfxModule)]` and the `#[vfx(..)]` spelling (use `ParticleModule` and `#[particles(..)]`), the `VfxModule` trait and `VfxInfo`, and `VfxMaterial` (use `ParticleMaterial`).
- The `Curve` and `Gradient` deprecated aliases of `ParticleCurve` and `ParticleGradient` (V3 kept them for one release).
- WESL: the v1 helper wrappers in `bevy_prism::vfx` (`random`, `random3`, `random_direction`, `random_in_sphere`, `hash_seed`: import them from `bevy_prism::particles::random`) and the `bevy_prism::vfx::draw` alias (use `bevy_prism::particles::draw`). The default layout's module (`bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01, ..}`) is unchanged. Migration table in [`docs/guide/vfx.md`](docs/guide/vfx.md#9-migrating-from-vfxmodule).
- Not removed: `ParticleEffect` (a deprecated wrapper, still used by tests and two examples) and the plain `Vfx*` aliases of the engine types that it speaks; prism-3xc.23 tracks them.

### Changed

- **Gate:** `scripts/gate.sh` runs the whole gate (the seven feature configs of tests, doctests, clippy, rustdoc, rustfmt on the changed files and every example under its script) with a disk guard, flaky-test retry and a summary table; see `AGENTS.md` (prism-3xc.22). It links Bevy dynamically and the dev profile has no debug info, so a config's `target/` is ~6 GB instead of ~28 GB and the full gate takes about 36 minutes.
- **Timing-sensitive tests** no longer compare wall-clock time (`prewarm_no_hitch`, `shadow_views`, `vfx_sub_emitter`, `fixed_hz_and_fixed`, the `material2d` water check), and the VFX panel's commands skip a player despawned in the same frame (prism-3xc.18).
- Worktrees: one target dir per worktree is the standard setup, enforced by the gate (prism-3xc.21).

## [0.6.0] — VFX & particles

VFX & particles: sessions V1, "Core DX" (prism-9g0.2), V2, "Instances" (prism-9g0.3 and prism-9g0.14), V3, "Renderers" (prism-9g0.4), V4, "Systems" (prism-9g0.5, prism-9g0.30 and prism-9g0.15) V5, "World" (prism-9g0.6 with prism-9g0.12, 9g0.16, 9g0.25, 9g0.26 and 9g0.48) and V6, "Tools" (prism-9g0.7 with 9g0.7.1, 9g0.7.2, 9g0.7.3, 9g0.27 and 9g0.49), then the polish session prism-9g0.33 in three passes ("GPU, render and world", "modules, assets and systems", "inspector, editors and the final gate"). Design in [`docs/vfx-particles-proposal.md`](docs/vfx-particles-proposal.md), deviations in its "Deviations (V1)" to "Deviations (V6)" sections, guide in [`docs/guide/vfx.md`](docs/guide/vfx.md).

### Added

**Polish pass 3, "inspector, editors and the final gate"** (prism-9g0.33), see "Deviations (polish)" in the proposal and the [inspector guide](docs/guide/inspector.md):

- **Curves with per-segment interpolation and per-key tangents** (prism-9g0.20): `Interpolation::{Linear, Smooth, Step, Hermite}`, `ParticleCurve::{with_segment, set_segment, with_tangents, set_tangents, tangents_at, insert_on_curve, insert_key, remove_key, set_key}`; the 64-sample bake and the shaders are unchanged. `.vfx.ron` keys can be `(t, v, Segment)` or `(t, v, Segment, (in, out))`, and a curve can be introduced by `Step` or `Hermite` as well as `Keys` and `Smooth`; save-back writes them. The curve editor has the segment buttons, tangent handles and `in` / `out` fields. `CurveValue` gained `combine`.
- **Both editors**: undo and redo (per editor, a gesture is one step) and copy and paste through a shared `EditorClipboard` (prism-9g0.21), Tab focus with a focus ring, arrow keys that nudge the selected key or stop, `[` and `]` to select, hover highlight and cursor on handles (prism-9g0.23); the gradient strip marks what it clips above 1 with an orange band and an orange handle edge and has an exposure control with `Fit` (prism-9g0.22). `widgets::editing` has the history and the shortcuts.
- **Particles panel**: a `vec2`/`vec3`/`vec4` param changed by code shows in its controls (prism-9g0.19, `VecInput::sync`).
- **VFX panel**: **Step frame** (exactly one frame forward) and a **loop range** (prism-9g0.33.11); **spawners** and **parameter defaults** edited live and saved back to `spawn:` and `params:` (prism-9g0.33.9, `Vfx::{set_spawners, set_param_default}`, `VfxPanelCommand::{SetSpawner, SetParamDefault}`); **GPU time per stage** per type and **budget use over time** (prism-9g0.33.15, `prism_vfx::tools::{Stage, StageTimes, classify_node}`); a **colliders and fields** list with layers, tags and measured speed, and gizmos colored by layer with tag rings, an arrow and a trail for a moving collider and a flash on a counted collision (prism-9g0.33.14); a **particles only** view and the `ParticleDraw` marker (prism-9g0.33.12).
- **Picker footprints** (prism-9g0.33.12): the pick kernel tests the rectangle of a stretched particle, the projected quad of an oriented one and the bounding sphere of a mesh one, not only the billboard's disc.
- Examples: `particle_curves` and `vfx_inspector` scripts cover all of the above (`PRISM_EXIT_AFTER=720` and `1500`). Screenshots in `docs/img/v0.6.0/inspector_{curve_tangents,gradient_hdr}.png` and `vfx_inspector_{gizmos_layers,particles_only,spawners}.png`.
- Moved to post-v0.6.0: prism-9g0.33.10 (Save as for a whole code-built `Vfx`: it needs writers for every renderer and track and a format for materials built in code), and the new prism-9g0.54 (the ribbon strip in the picker) and prism-9g0.55 (renderer settings in the panel and save-back).
- Final gate of the milestone: the seven feature configs of the workspace tests, doctests, clippy, rustdoc and `rustfmt` on the files changed since the start of the milestone work; every example under its script (see the notes in "Deviations (polish)").

**Polish pass 2, "modules, assets and systems"** (prism-9g0.33), see "Deviations (polish)" in the proposal:

- **Module schema**: `#[curve(samples = N)]` / `#[gradient(samples = N)]` and curves of `Vec2` / `Vec3` (prism-9g0.10); `bool` and custom `#[derive(GpuType)]` struct `#[param]`s in `fields()` and `.vfx.ron`, with save-back (prism-9g0.44); `FieldInfo::doc`, `serde_description`, `ron_line`, `ModuleEntry::ron_template` (prism-9g0.45); **`#[texture]` fields** on a particle module, readable from `spawn()`, `update()` and hooks (prism-9g0.8). `prism_gpu::GpuStruct`.
- A wrong `import prism_generated::<module>` in a module's WESL is an error that names the module to import, as soon as the file loads (prism-9g0.33.16).
- **Per-player module parameters**: a `bind` also gives the module a generated `<field>_for(in.instance)` in WESL, the player's own value where bound and `params.<field>` elsewhere (prism-9g0.46); `ParticleModule::bindable_params`, `ParticleTypes::set_param_binds`.
- **`vfx_explosion` plays on its own** in interactive mode (an explosion every 2.5 s until the first key press or click) and shows its controls in the window title (prism-9g0.33.17); the scripted check is unchanged.
- **`prism_test::VfxSim`**: play a whole `Vfx` or `EmitterSet` headless at a fixed step (sub-emitters, tracks, events), and `read_canonical()` for a slot-order-independent read (prism-9g0.33.13).
- **Snow in `vfx_weather`** (`S` toggles it): flakes that stick where they land, with a pixel check of the roof and a readback of the flakes at rest (prism-9g0.33.6); `vfx_explosion`'s colour check is seed-independent (prism-9g0.33.8).
- **`VfxQuality::budget_scale` reaches idle types**: a quality change removes the arenas of effects nobody plays and the next play sizes them at the new scale (prism-9g0.47).
- **Module `parent:` files** in `.vfx.ron` (`module: (parent: "vfx/smoke_base.vfx-module.ron", params: (..))`), merged field by field under the module, through the loader's context and save-back (prism-9g0.50).
- **`MeshFlash` with a `SurfaceMaterial`** whose parameters follow curves and the Vfx's parameters (`material:` / `material_params:`, `MeshFlashTrack::{surface, surface_param, surface_color}`), through the `SurfaceMaterialRegistry` (prism-9g0.41); the `vfx_explosion` shockwave is one (`ShockShell`).
- **`PostPulse` by effect name** (`effect: "blast_flash"`): one post effect's `#[weight]` among several, through `PostEffectRegistry`, `PostEffect::set_weight` and `PostPulseTarget::with_effect_rest` (prism-9g0.42).
- **Screen-size LOD**: `Lod::with_screen_size(radius, cull_below, reduce_below)` (`.vfx.ron`: `radius`, `cull_below`, `reduce_below`), from the field of view; `LodCamera`, `Lod::evaluate` (prism-9g0.43).
- **`VfxParams`**: a typed struct of parameters for a player, `with_params_of(..)` and `params_mut::<T>()` (prism-9g0.40).
- Moved to post-v0.6.0: prism-9g0.31 (frame-exact seek), prism-9g0.33.2 (several typed event types, `emit_event` from `update()`) and prism-9g0.33.4 (typed payload through sub-emitter events), each with its reason in the bead and in "Deviations (polish)".
- Changed: `LutKind` carries the sample count and value type; `ParticleCurve<T>` is generic over `CurveValue`.

**Polish pass 1, "GPU, render and world"** (prism-9g0.33):

- **Work follows the live particles** (prism-9g0.34): the slices the dispatches cover shrink when the top slices are free (`TypeDiagnostics::slices_covered`), and the radix sort, the finish kernel and the ribbon rekey are sized from the GPU's live count (`RadixSort::count`, a `prism_std` addition) instead of the arena's budget. The 1M `particles` example: 3.83 to 3.70 ms (p50).
- **One staging copy for every type's counters and event ring** (prism-9g0.32): `prism_gpu::BatchMirror` reads several buffers' word ranges through one staging buffer and one `map_async`.
- **`Bounds::gpu(margin)`** (prism-9g0.28; `.vfx.ron`: `bounds: Gpu`): the GPU measures each instance's world box and top speed (two small dispatches), the CPU culls by it. **Per-view culling of unsorted types** (prism-9g0.35): with bounds and more than one camera the type is built once per camera.
- **`ParticleRender::meshes([..], material)`** (prism-9g0.36; `.vfx.ron`: `Mesh(meshes: [..])`): several meshes in one draw, picked per particle by `mesh_index`; `draw::mesh_group` in WESL.
- **Ribbons** (prism-9g0.37): mitered joins (no pinching at a sharp turn), `ParticleRender::ribbon_flat` / `Ribbon(flat: true)` for strips in a fixed plane, `draw::ribbon_flat`.
- **Lit particles** sum the view's first four directional lights (prism-9g0.39); `scene::{directional_light_count, directional_light_direction, directional_light_color}`.
- **Several `#[mesh_sampler]`s per module**, and a late-arriving mesh tested (prism-9g0.38).
- **Colliders** (prism-9g0.33.1): moving colliders answer with their own velocity (linear and angular) and cannot be tunneled; `ParticleCollider::inverted()` containers. **`on_collide` for the scene-depth collision** (prism-9g0.33.3), a frame late. **Neighbours grid** (prism-9g0.33.5): usable from hooks, `Emitter::ordered_neighbors()` for a deterministic walk, `neighbors(.., plane = xy | xz | yz)` for 2D. **`ParticleEmitter`** follows `Visibility`, `ParticleEmitterQuality` (tied to `VfxQuality`) and `with_lod(Lod)` (prism-9g0.33.7; `Lod` now lives in `prism_particles`).
- `PRISM_PARTICLES_GPU_BOUNDS=1` on the `particles` example measures the GPU bounds' cost (+0.24 ms at 1M slots in one slice).
- Tests: `prism_std/tests/std_algorithms.rs` (`RadixSort::count`), `prism_test/tests/batch_readback.rs`, `prism_particles/tests/{arena,bounds,mesh_surface,neighbors,world}.rs`, `prism_vfx/tests/{player,renderers,vfx}.rs`.
- Changed on the way: a type with no running instance records no dispatch now (the `vfx_inspector` check accepts it); `ParticleModule::mesh_sampler` became `mesh_sampler_handles`; `on_collide` is accepted with `collide = Depth`.
- Moved to post-v0.6.0: prism-9g0.9 (`#[particle(hot)]`, with the reason), and new beads prism-9g0.51 (arc-length ribbon UVs, depth order), prism-9g0.52 (`Full` lit particles, point lights, shadows), prism-9g0.53 (skinned mesh surfaces).

**Session V6, "Tools":**

- **The VFX panel** (inspector): the live `VfxPlayer`s and `ParticleEmitter`s, a **timeline** (play, pause, step, restart, a scrub slider over `VfxPlayer::seek`; every player of the effect follows), **solo and mute** per emitter and track (`VfxPlayer::{mute, solo}`, `VfxPart`), live parameters, **per-type numbers** (dispatches, slices, live, saturation with warnings, collisions, hits, typed events written, delivered and lost, the grid: prism-9g0.27, prism-9g0.7.3), the **module usage** view (which effects, sets and entities play each module asset: prism-9g0.7.1), colliders and force fields as gizmos, and the debug section. `prism_vfx::tools::VfxTools` is the UI-less model.
- **Save-back** (prism-9g0.7.2, prism-9g0.49): `prism_vfx::save::{save_vfx, unsaved_modules, save_module_as}` write the edited module fields of an effect to its `.vfx.ron` with minimal diffs (`inherits:` kept, comments kept, the parent untouched), **Save as** writes a code-built module to a new `.vfx.ron`, the Particles panel shows the unsaved `*` and the buttons, and a reload that is the echo of our own save does not undo a later edit (`VfxSaves`). `prism_vfx::ron::edit` is the span-based text editor.
- **Particle picker** and **NaN/Inf check** (`debug` feature, `prism_particles::debug`): a click picks the particle under the pixel through a GPU pass and one small readback (attributes by name, slot, instance, followed until released); the check counts bad values in every attribute of every type, names the attribute and the type, and can repair and paint the particles magenta. `LayoutDesc::attributes()`, `ModuleEntry::default_field`. The overdraw view already worked on particles (they are `SurfaceMaterial`s).
- **`prism_test::ParticleSim`**: step a module or emitter N fixed steps, headless, and read the particles back as the layout (documented in the VFX guide, section 23).
- **Example** `vfx_inspector` (two `.vfx.ron` files, an entity emitter, colliders, a NaN row) with a `PRISM_INSPECTOR_CHECK=1` script. Tests: `prism_test/tests/particle_sim.rs`, `prism_vfx/tests/{save,tools,module_sim}.rs`, `prism_vfx/src/ron/edit.rs`, `prism_particles/tests/{debug,attributes}.rs`, `prism_inspector/tests/vfx_panel.rs`.
- The inspector is 560 px wide (eight tabs).

**Session V5, "World":**

- **Analytic colliders**: `ParticleCollider::{sphere, cuboid, capsule, plane}` components (with `Transform`, a `tag` and layers) that modules with `collide = Colliders` (or `[Depth, Colliders]`) collide with in a new **world pass**, a continuous test of the segment each particle travelled; the response is the emitter's `ParticleCollision`, which gained `kill`, `stick`, `event_speed` and `radius`. `Emitter::{collide, collide_layers}`.
- **Force fields**: `ForceField::{wind, attractor, repeller, vortex}` (shape, `Falloff`, layers, gusts); a module with `fields` gets a generated `wind(pos, vel, time)` (prism-9g0.12) and `Emitter::field_layers` picks the layers. WESL blocks `forces::{field_weight, field_acceleration}` and `collide::contact`.
- **Hooks and collision events**: `on_collide` and `on_death` (flags in `#[particles(..)]`, functions in the module's WESL) and **`Spawn::on_collision_of`** (prism-9g0.25) for analytic colliders (same frame) and the scene depth (next frame); `EventKind`, `ParticleTypes::link_parent_kind`.
- **Typed GPU to CPU events**: `events(T, capacity = N)` and `emit_event(..)` in a hook arrive as `ParticleEvent<T>` messages (about two frames later, through a ring that never stalls, with a counted overflow: `ParticleTypes::event_stats`).
- **Neighbours grid**: `neighbors(radius = ..)` on a module gives `neighbors()` / `next_neighbor()` over a per-frame counting sort (a wrapping, bounds-free grid, a snapshot of the frame's start).
- **`ParticleEmitter`** (prism-9g0.26): an emitter as an entity component with no `Vfx` and no `VfxPlayer`; `immortal` modules do not age. **`#[particle(forward)]`** (prism-9g0.16) forwards custom attributes of a parent's layout to its sub-emitter children.
- **`.vfx.ron`** (prism-9g0.48): `collide`, `response`, `collide_layers`, `field_layers`, `events`, `event_capacity`, `hit_capacity`, `neighbors` and the `OnCollisionOf` spawner, with errors that name the file and field, and hot reload.
- **Examples** `vfx_weather` (rain on colliders, splashes, wind, typed events) and `swarm` (4096 agents with the neighbours grid, force fields and a sphere collider).
- Tests: `prism_particles/tests/{world,neighbors}.rs`, `prism_vfx/tests/world.rs`.

**Session V4, "Systems":**

- **The `Vfx` asset** (`prism_vfx`, no derive): emitters and tracks on a timeline (duration, loop), named parameters, a distance LOD and per-quality switches, from a fluent builder (`Vfx::new().duration(..).param(..).emitter(name, VfxEmitter::new(emitter).bind(..).min_quality(..)).track(..).lod(..)`) or a `.vfx.ron`. `VfxPlayer::new(handle)` and `commands.play_vfx(handle, transform)` play a `Handle<Vfx>` (`VfxSource::Vfx`); V2's `EmitterSet` and direct `Emitter` use keep working. A root player's own `Transform` is used at once, so a first burst goes out where it was asked to (it used the previous frame's `GlobalTransform`, the origin on the frame of the spawn).
- **`.vfx.ron`** (`VfxLoader`, extension `vfx.ron`): module `type:` names are typed against the `ParticleModule` schema (`#[param]`, `#[curve]`, `#[gradient]`; prism-9g0.15), materials are `.mat.ron` paths, inline bodies or registered names; **`inherits:`** overrides a parent field by field; errors name the file, line, column and field path with a suggestion; **hot reload** keeps live players (spawners, tracks, parameters, LOD and the modules' own parameters, curves and gradients apply in place) and restarts a player only when a type's structure changed. `add_vfx_module_data::<M>()` (a `Default` module nameable from a file) and `add_vfx_material::<M>()`.
- **Tracks**: `LightTrack` (pooled point or spot light, intensity curve in seconds), `MeshFlashTrack` (a growing, fading shell), `DecalTrack` (Bevy's `ForwardDecal`), `PostPulseTrack` (drives `PostWeight` on cameras with `PostPulseTarget`), `CameraShakeTrack` (trauma on cameras with `CameraShake`: `trauma²` noise applied before the propagation, the camera's own `Transform` restored after) and `EventTrack` (a `VfxEvent` message: audio goes through it).
- **Parameters** (prism-9g0.30): named, typed (`f32`, `Vec2..Vec4`, color), `VfxPlayer::with_param`, packed into the four per-instance `vec4`s of V2 (`Vfx::param_slots`), readable by tracks (`Param("..")`) and bound to module `#[param]` fields set-level (`bind`, `VfxSetParams`). A player's value for a name or type the Vfx does not have is reported once.
- **`VfxQuality`** (`Low | Medium | High | Epic`, `spawn_scale`, `budget_scale`, `shake_scale`) scales every spawner live (`InstanceInput::spawn_scale`) and switches emitters and tracks by `min_quality`; **`Lod`** scales and culls per player by distance to the nearest camera.
- **`prism_particles` pieces**: `InstanceInput::spawn_scale`, `ParticleTypes::{redefine_live, types_of_module}`, `Emitter::{structure_key, scaled_budget}`, `ModuleEntry::{of_default, construct, matches}`, `ParticleModuleRegistry::{register_default, find_type}`, `add_particle_module_default`, `FieldType::ron_syntax`, `ParticleRender::{from_value, with_key}`.
- **Example `vfx_explosion`**: fireball, smoke, sparks, debris, a light flash, camera shake, a shockwave shell, a scorch decal and a post pulse, all in `assets/vfx/explosion.vfx.ron` (and a variant by inheritance); its script checks the flash raises and then lets go of the ground's brightness, the shake moves the camera and settles, a color parameter changes the fireball's hue, a quality change changes the spawn counts, and a rewritten copy of the file hot-reloads under a live player.
- Tests: `prism_vfx/tests/systems.rs` (a Vfx in code and in `.vfx.ron`, inheritance, tracks, parameters on slots, tracks and modules, quality, LOD, hot reload by code and by file, error messages), unit tests of the packing, LOD, shake noise, track timing and the RON reader and merge.

**Session V3, "Renderers":**

- **Renderers** (`ParticleRender::{billboard, stretched, oriented, mesh, ribbon}`), as particle vertex hooks of ordinary `SurfaceMaterial`s (no new derive): `bevy_prism::particles::draw::{billboard, billboard_rotated, stretched, oriented, mesh, ribbon, particle_extras, particle_attrs}`. Stretched quads follow the velocity as seen from the camera (`Stretch { velocity_scale, min_length, max_length }`), oriented quads face the `axis` role, mesh particles are one instanced mesh each, ribbons join the points of a `ribbon_id` in `ribbon_order` (two stable radix sorts, a width curve through `size`, UVs along the length). `ParticleMaterial` gained `ATTRS` and `set_render`; any `SurfaceMaterial` can be a particle material (guide section 18).
- **Layout roles** `axis`, `mesh_index`, `frame`, `ribbon_id`, `ribbon_order` (prism-9g0.13); a renderer whose role is missing is a `DefineError::MissingRole` naming the field to add. A `frame` role drives `StdParticleMaterial`'s flipbook per particle.
- **Lit particles**: `StdParticleMaterial::with_lighting(ParticleLighting::Lit { ambient, light, wrap, normal })`, the cheap lighting (a per-emitter ambient plus the first directional light, no light loop) with a quad or spherical normal; `light@1` stays opt-in through `model = ..` on a particle `SurfaceMaterial`. `bevy_prism::scene::{has_main_light, main_light_direction, main_light_color, ambient_light_color}`.
- **Several cameras** (prism-0cz.47): sort, collision and the culling of sorted types are per camera; `GpuCommands` dispatches and algorithms can be `per_camera()` (they run in every camera's execution of a per-view stage). Each instance row carries a bounding sphere that the keys and collision kernels test per view.
- **Fewer dispatches** (prism-9g0.29): an unsorted type is 4 dispatches a frame (it was 10 or 11): the compaction and the instance gather are one `build` kernel, a sorted type keys and compacts in one per-camera kernel, and the draw is indirect from the count they write. The 300-instance hit-spark benchmark goes from 11 dispatches to 4; `particles` (1M) runs at 3.86 to 3.89 ms against 3.99 to 4.01 ms for the V2 build.
- **`#[mesh_sampler]`** (prism-9g0.11): a `Handle<Mesh>` field whose surface the module samples uniformly by area with the generated `surface(seed)` / `mesh_surface(seed)` (`shape::{triangle_point, triangle_normal}` are the pure parts).
- **Example `vfx_trails`**: ribbon trails behind two comets, a blast of stretched sparks and mesh debris, lit smoke under an orbiting light and a render-to-texture monitor; its script checks the ribbons' continuity, the sparks' elongation, the light's effect, both cameras and the dispatch counts. `vfx`'s grinder sparks are streaks now.
- Tests: `prism_vfx/tests/renderers.rs` (by pixels), `prism_particles/tests/{mesh_surface,view_cull}.rs`, `prism_compute/tests/per_camera_commands.rs`.

**Session V2, "Instances":**

- **One arena per emitter type** (`prism_particles::arena`, `ParticleTypes`): one hot buffer, one cold buffer and one free list sized to the type's `budget`, cut into slices of `capacity`. An instance is a slice and a row of the type's **instance table** (transform, previous transform, four per-instance `vec4` parameters, clock, flags, sub-emitter links), so starting a one-shot is a CPU slice allocation and creates **no GPU buffer**. Begin, update, spawn, events, compact, sort and gather are **one dispatch per type**, whatever the number of instances. Slices are aligned to the workgroup (`slice_stride`), so each slice's free list costs one atomic per workgroup. Per-stage storage-buffer accounting (simulation and gather sit at the WebGPU default of 8) is a unit test.
- **`Emitter` and `Spawn`** (prism-9g0.14): `Emitter::new(module).capacity(..).budget(..).spawn(Spawn::rate(..)).render(..).sort(..).collision(..).max_lifetime(..).bounds(..)`; spawners add up: `Spawn::rate`, `Spawn::bursts` / `burst` / `burst_at`, `Spawn::per_meter` (uses the instance's previous transform; `in.spawn_t` lays the particles along the motion), `Spawn::on_death_of(name, n)`, and `.window(start, end)`. `EmitterType::new("name")` is a `const` handle (a `static` works). `Spawn::on_collision_of` needs collision events (V5, prism-9g0.6).
- **`.on_budget_full(Skip | Steal)` and saturation reporting**: a full type refuses the new instance or steals the oldest's slice; spawns that find no free slot are dropped by the GPU and counted. `ParticleDiagnostics` (per type: dispatches per frame, instances, slices, live and drawn particles, refused, stolen, dropped, `saturated`) and one `warn!` per episode with the type's name. Nothing fails silently (the 1M `particles` fountain fills its budget on purpose and says so).
- **`VfxCommands::emit(&TYPE, position, normal, count)`** and `emit_user(.., user)`: records into a per-type buffer, no entity per emit; all the emits of a frame are one upload and one spawn dispatch per type. `SpawnInput` gained `emit_position`, `emit_normal`, `emit_user`, `spawn_t` and `instance` (the instance's row: `params`, `time`, `user`, both transforms); `UpdateInput` gained `instance`.
- **`VfxPlayer`** (`prism_vfx`): plays an `EmitterSet` (one or more emitters built in code). `commands.play_vfx(handle, transform)` plays once and despawns itself when `Finished`; `VfxPlayer::new(h).looping()`; `stop(StopMode::Graceful | Immediate)`; `state()` (`Prewarming | Playing | Stopping | Finished`), `time()`, `pause()` / `resume()`, `restart()`, `seek(t)`, `set_time_scale()`, `with_prewarm()`, `with_params()`. `Finished` is known without a GPU round trip when the emitters declare `max_lifetime` (stop time + longest life, through `on_death_of` chains), and by readback otherwise. `VfxSource` is `#[non_exhaustive]`: the V4 `Vfx` asset slots in without changing the player (documented in the guide).
- **Bounds and culling**: `Emitter::bounds(Bounds::radius(r) | Bounds::speed(v))` (speed times `max_lifetime`), a sphere around the instance's recent path tested against the active cameras' frustums; culled instances are simulated but not drawn, or, with `.simulate_when_culled(false)`, not simulated at all.
- **Example `vfx_impacts`**: hundreds of impacts per second through `emit`, `play_vfx` blasts, an attached torch that is stopped gracefully, a saturated type and culled effects; its script checks that the dispatches per frame do not change with the load, that saturation is reported, that a graceful stop reaches `Finished` and the entity despawns, and that culled instances are not drawn. `PRISM_IMPACTS_BENCH=arena|v1` is the before/after benchmark. `PRISM_GPU_TIMINGS_NODES=1` (with `PRISM_GPU_TIMINGS=1`) prints the GPU time of each node.
- Tests: `prism_particles/tests/arena.rs` (the arena without `prism_vfx`, 24 instances in one set of dispatches, emits, full types, per-meter), `prism_vfx/tests/player.rs` (lifecycle, prewarm, seek, budget, sub-emitter in a set, culling), unit tests of the spawn schedules.

**Session V1, "Core DX":**

- **`prism_particles` crate**, the simulation primitive split out of `prism_vfx`: the particle buffers, the generated simulation kernel (spawn, update, events), depth collision, compact, sort, the instance gather, and a pool API (`create_pool`, `queue_step`) that something else drives (`crates/prism_particles/tests/pool.rs` runs it without `prism_vfx`). `prism_vfx` keeps the `ParticleEffect` emitter layer and re-exports the primitive; `bevy_prism::particles` and `bevy_prism::vfx` expose both.
- **`#[derive(ParticleLayout)]`**, the only new derive (a data derive, decision D8): roles `position`, `velocity`, `age`, `lifetime`, `size`, `color`, `rotation` plus custom attributes of any `GpuType`, an automatic hot/cold split (32-byte core + generated cold struct), the generated WESL struct, hook inputs, `life01` and load/store helpers (`prism_generated::<layout>`). `StdParticle` is the default layout (v1's `Particle`, now with `rotation`). Role errors are compile errors on the field; `collide = Depth` on a layout with no velocity is one too.
- **`#[derive(ParticleModule)]`** (v1's `VfxModule`, renamed and extended): `#[particles(layout, shader, capacity, collide, name, integrate)]`, `#[param]`, and the new **`#[curve]` (`Curve<f32>`) and `#[gradient]` (`Gradient`)** fields, enabled through the shared field model's allow-list for this derive only. They bake to a fixed 64-sample table in the params uniform and generate one WESL function per field (`prism_generated::<module>::<field>(t)`); changing a curve is a uniform write, never a pipeline rebuild. Representation documented in `prism_particles::curve`.
- **WESL block library** `bevy_prism::particles::{random, math, shape, forces, over_life, orient, draw}`: shapes (`point`, `sphere`, `hemisphere`, `cone`, `box_volume`, `box_surface`, `circle`, `disc`, `torus`, `line`), forces (`gravity`, `drag`, `linear_drag`, `vortex`, `attractor`, `turbulence`, `curl_noise`), over-life helpers and the table samplers, orientation, randomness and math. Every block is checked on the GPU against a CPU reference (`crates/prism_particles/tests/blocks.rs`: hashes bit-identical, the rest <= 1.4e-5, plus the property each block promises).
- **`bevy_prism::noise::{perlin4, simplex4}`** (+ `cell_hash4`, `cell_grad4`) and **`bevy_prism::random::pcg4d`** (prism-0cz.16): 4D gradient noise (the 4th axis is time; `curl_noise` uses it). Tested against a CPU reference: max error 6e-7 (`perlin4`) and 3e-6 (`simplex4`), `pcg4d` bit-identical.
- **`StdParticleMaterial`**, a `SurfaceMaterial` for billboards that Prism ships (no new derive): texture, flipbook (`columns x rows`, `fps` or once over the life, optional frame blending), blend modes (`AlphaBlend`, `Additive`, `Premultiplied`, `Multiply`), a soft depth fade and an emissive scale; unlit (lit particles arrive with the renderers session). `ParticleMaterial` gained `EXTRAS`: the pool writes the per-particle `(rotation, life01, age, id)` only for materials that ask.
- **Inspector: curve and gradient editors, and a Particles panel** (prism-9g0.18, pulled forward from V6). `widgets::curve_editor` (sparkline, plot with grid and labels, drag/Shift-snap/double-click/Delete, numeric `t` and value, Linear/Smooth, presets, auto or manual range, preview marker; the line is `Curve::sample`) and `widgets::gradient_editor` (strip over a checkerboard, stop handles, the color picker for the selected stop, presets, Reverse). The new Particles panel lists the registered `ParticleModule` assets and edits their `#[param]`, `#[curve]` and `#[gradient]` fields live through a new by-name hook (`ParticleModule::fields/get_field/set_field`, generated by the derive, and `prism_particles::fields::ParticleModuleRegistry`). Example `particle_curves` (with an inspector script that checks the edits by pixels and that no pipeline is rebuilt). Guide: [inspector](docs/guide/inspector.md).
- Example `vfx` gained a smoke plume (curl noise, `StdParticleMaterial` with a flipbook generated in code, soft fade) and uses gradients, curves and the blocks; `particles` uses the blocks, a speed gradient and a fade curve. Screenshots in `docs/img/v0.6.0/`.
- `prism_material::codegen::user_module_path` maps `embedded://` shaders to their module path (a surface material can ship its user module inside a crate).

### Changed

- **Session V2.** The V1 pool API (`create_pool`, `queue_step`, `PoolSpec`, `StepSpec`) is replaced by the arena (`ParticleTypes`, `Emitter`); `ParticleEffect` is now a thin wrapper over a one-instance emitter type. Per frame an arena runs **update before spawn** (spawns use the slots freed this very frame). `in.time` is the instance's clock. The kernels were restructured: the gather kernel counts the draw-order inversions itself (`with_stats` costs a one-thread kernel, not a pass over all the keys: `particles` 3.75 to 3.81 ms against 3.88 to 3.90 before). `Spawn` is not in the prelude (`bevy::prelude` has its own): `use bevy_prism::particles::Spawn`. The counters of a type are read back only when someone needs them (named types, `with_stats`, an owner that finds `Finished` by readback): a `ParticleEffect` pays no readback, as in v1.
- `prism_vfx`'s engine types are renamed `Particle*` (`ParticleSort`, `ParticleCollision`, `ParticleRender`, `ParticleBuffers`, `ParticleCollide`, `ParticleSystems`, `ParticleMaterial`); the old `Vfx*` names remain as aliases. WESL `bevy_prism::vfx` is now generated from the standard layout and keeps the v1 contract; `bevy_prism::vfx::types` moved to `bevy_prism::particles::types`.
- **`Curve` is `ParticleCurve` and `Gradient` is `ParticleGradient`** (prism-9g0.17), and both are in the prelude now that they do not clash with `bevy::prelude`'s `Curve`; the `#[curve]` and `#[gradient]` attributes keep their names. (V1 had them out of the prelude.)
- **Session V3.** `ParticleInstance` is 256 bytes (a bounding sphere) and `SpawnRequest` 64; the simulation kernel's `flags` binding is replaced by the mesh table; `ParticleBuffers::count()` is `[work, final]`; `ParticleSort`, `Emitter::bounds` and `ParticleRender::billboard` keep their meaning. The draw order of an unsorted type is unspecified (it was slot order).
- `#[curve]` and `#[gradient]` keep failing with "not supported yet" on every derive except `ParticleModule`.
- Performance of `particles` (1M, sorted, collision; release, M4 Pro): 3.88 to 3.90 ms on both v0.5.1 and V1 measured today, i.e. no regression (the 3.68 ms of the v0.5.0 notes does not reproduce on today's machine state).

### Deprecated

- `Curve` and `Gradient` (type aliases of `ParticleCurve` and `ParticleGradient`) for one release.
- **`ParticleEffect`** is a deprecated wrapper (one private emitter type and one instance per entity, so it does not batch): use `Emitter` and `VfxPlayer`. Removal with prism-3xc.20.
- `#[derive(VfxModule)]` and `#[vfx(..)]` (use `ParticleModule` and `#[particles(..)]`), the `VfxModule` trait and `VfxInfo`, and `VfxMaterial` (use `ParticleMaterial`) keep compiling with a deprecation warning for one release; the v1 WESL (`bevy_prism::vfx::*`) is unchanged. Migration table in [`docs/guide/vfx.md`](docs/guide/vfx.md#9-migrating-from-vfxmodule).

## [0.5.1] — Inspector, materials as data, debug in every path and API consolidation

### Added

- **`#[param]` on `Kernel` fields** (prism-3xc.15): the same attribute every other contract uses for a small CPU value, with the same meaning as `#[uniform]` (a `var<uniform>` binding of a `GpuType`). `#[uniform]` stays an alias, with no deprecation warning, and generates the same binding layout (test `param_and_uniform_generate_the_same_binding_layout`). The guides, the `Kernel` docs, the README and the tracked examples now use `#[param]`.
- **"Choosing a contract" guide** (prism-3xc.16, [`docs/guide/contracts.md`](docs/guide/contracts.md)): which derive you need, what you write and what Prism owns for each one, the shared attribute vocabulary per derive, the path down to `Kernel`, and the same sparks effect written as a `VfxModule` and as a raw `Kernel` (the Rust blocks are doctests of `bevy_prism`; the raw shader is `assets/shaders/sparks_raw.wesl`, checked by `contracts_guide`). Linked from the README and every guide.
- **Decision D8** (prism-3xc.17, [`docs/decisions.md`](docs/decisions.md)): a new derive only when Prism owns a new entry point or pipeline with a different hook signature; otherwise an attribute on an existing derive. [`docs/vfx-particles-proposal.md`](docs/vfx-particles-proposal.md) is aligned: `ParticleModule` is `VfxModule` renamed and extended, `ParticleLayout` is the only new derive, and renderers reuse `SurfaceMaterial`.
- **Reserved field attributes `#[curve]` and `#[gradient]`** on every contract derive: they fail with "`#[curve]` is not supported yet on <Derive>" until a release implements them.
- **2D debugging** (prism-0cz.42, `debug` + `2d` features): `SurfaceMaterial2d`, `SpriteSurface` and the dynamic 2D material have the debug binding at `@group(2) @binding(127)` (fragment only), the pixel inspector (`RecordPass::Mesh2d`/`Sprite`, `RecordPass::is_2d`), the view modes (`Normal` is the flat +Z normal; `Roughness`/`Metallic`/`Occlusion` draw like `Lit`; `Complexity` has its own 2 KB..16 KB scale) and the NaN/Inf detector. New `bevy_prism::debug_surface2d` WESL module, `prism_debug::{MATERIAL_2D_DEBUG_GROUP, material_defs_in, DEBUG_SURFACE2D_*}`, `prism_material::specialize::specialize_debug_2d`, `prism_test` `preview_begin_2d`; the debug bar says "(2D)". Tests `debug2d`, `debug_binding2d`, `debug_dynamic2d`; the `material2d` example checks the inspector on four kinds of 2D drawable with `--features 2d,debug` (`PRISM_DEBUG_VIEW=<mode>` starts it in a mode).
- **Inspector, Materials panel: color picker.** Color params (and `vec4` with `ui = "color"`) show a swatch that opens Feathers' color popup (wheel / planes, sliders, alpha, hex, recent colors; `Esc` or a click outside closes it), an editable hex field and a **linear** row of unbounded R/G/B/A numbers for HDR values above 1, instead of four 0..1 sliders. Params are linear, swatch and hex are sRGB (`bevy_prism::inspector::widgets::color_picker`). `material_lab`'s script drives it (open, hex, preview pixel, `Esc`, HDR).
- **Dynamic `.mat.ron`: `reads_scene_color`, `prepass`, `shadows` and `oit`** (prism-0cz.36): the same booleans as `#[material(..)]` in the root of a `shader:` file (`SurfaceMaterialInfo::reads_scene_color`, so the material goes to `Transmissive3d` and `bevy_prism::scene::color` reads the scene). Child files override the parent's; they are part of the definition; "Save as" writes the non-default ones (`DynamicSurfaceDef::info_flags_ron`); a typed file rejects them; `reads_scene_color` with `prepass` on warns like the derive. `prism_asset/tests/dynamic_model.rs::dynamic_scene_color_water` renders the typed `scene_color_water` golden from a file (0/255).
- **2D materials as data** (prism-0cz.43, `2d` feature): `.mat.ron` for `SurfaceMaterial2d` and `SpriteSurface` (`add_surface_material_2d_asset`, `add_sprite_surface_asset`; `#[derive(SpriteSurface)]` now generates `MatFields`), and the **dynamic 2D material**: `DynamicSurfaceMaterial2d` (`shader:` file, `blend`, `depth_bias`, params/textures/variants, `vertex2d()`), `DynamicMaterial2d`, `DynamicSurfaceMaterial2dPlugin`, through a type-erased 2D path in the compat (`prism_bevy_compat::dynamic_material2d`) that draws the same pixels as the typed twin (0/255). Save-back, "Save as", inheritance and hot reload work as in 3D (`DynamicAsset` trait shares the code). `prism_asset`, `prism_inspector_core` and `bevy_prism` gained a `2d` feature.
- **Inspector, 2D**: the Materials panel lists and edits the 2D types (typed, sprite and dynamic): `MaterialEntry::kind` (`MaterialKind`), "draws as 2D" in the detail pane, `SurfaceMaterialType::kind`, `RegistryEntry::kind`, `prism_asset::is_2d_material`; the 3D preview says "no preview for 2D materials". The `material2d` example loads its glass from a `.mat.ron`, draws a dynamic banner from a file and, with `2d,inspector` and `PRISM_INSPECTOR_CHECK=1`, checks the panel and a real slider (screenshot `docs/img/v0.5.1/material2d_inspector.jpg`).
- **Dynamic `.mat.ron`: `model = Custom | Toon | Foliage | Cloth` is tested** (prism-0cz.38): `model: Toon | Foliage | Cloth` from a file draws the derive's `shading_*` goldens at 0/255; `model: Custom` with `light_std::standard` is `StandardMaterial`; a `light()` with the wrong signature gives the `prism::light` error with `file:line` (`dynamic_model.rs`).
- **Inspector, Materials panel** (prism-0cz.25): enum variants and the `blend` are `FeathersSelect` drop-downs (a `Masked` blend also gets a cutoff slider); "Save as…" opens a path dialog with an editable path (default `materials/<name>_inspector.mat.ron`, `.mat.ron` added if missing, says whether the file exists) instead of writing to a fixed path (`bevy_prism::inspector::panels::save_as`).
- **Inspector, Materials panel** (prism-0cz.22): material preview, a sphere in a `ViewportNode` fed by its own camera on its own `RenderLayers` (`prism_inspector_core::preview`: `InspectorCommand::PreviewMaterial`, `MaterialPreview`, `PreviewScene::Sphere`, `PREVIEW_LAYER`). It uses the same material asset the panel edits, so `SetParam` changes it on the next frame; the camera is inactive while the panel is hidden. `prism_asset::strong_handle` (and `RegistryEntry::strong_handle`) gives a strong handle to a live material asset by id.
- **Inspector, Textures panel** (prism-0cz.24): the texel readout of a render or storage target, of any `mip > 0` and of an image without a CPU copy comes from a one-texel GPU readback (`InspectorCommand::ReadTexel` → `TexelValue { source: Cpu | Gpu | Pending | Unavailable, channels, integer }`, `TexelValue::describe`). A one-thread compute pass `textureLoad`s the texel, so only `TEXTURE_BINDING` is needed (no `COPY_SRC`); 2D, array and 3D textures, float, integer and depth formats. Manual readout row (x, y, layer/slice, mip, Read) for the formats with no viewer.
- **Inspector, Textures panel** (prism-0cz.24): the viewer draws 2D arrays and 3D textures (one layer or slice at a time) and non-filterable formats such as `R32Float` (gray when single-channel), with `textureLoad` materials (`TextureViewLoadMaterial`, `TextureViewArrayMaterial`, `TextureViewVolumeMaterial`, `ViewKind`). `TextureEntry` gained `view`, `sample` and `channels`.
- **Inspector, Graph panel** (prism-0cz.25): the graph is fitted to the panel by an automatic zoom until the user pans or zooms; a **Fit** button goes back to it.

### Changed

- **Uniform errors for unsupported field attributes** (prism-3xc.14): `Kernel`, `SurfaceMaterial`, `SurfaceMaterial2d`, `SpriteSurface`, `PostProcessMaterial` and `VfxModule` now read field attributes through one shared model (`prism_macros::fields`) with a per-derive allow-list, so an unsupported attribute always reads "`#[instance]` is not supported on PostProcessMaterial (supported: #[param], #[texture], #[variant], #[weight], #[order])", with the span on the attribute, and every contract derive registers the whole attribute vocabulary (instead of rustc's "cannot find attribute"). Argument errors name the actual derive (`SurfaceMaterial2d: ...`, not always `SurfaceMaterial`). Internal refactor otherwise: the generated code is byte-identical for every derive. Attributes with no arguments (`#[variant]`, `#[instance]`, `#[blend]`, `#[weight]`, `#[order]`, `#[param]`/`#[uniform]` on a `Kernel`) now reject arguments instead of ignoring them, and `VfxModule` rejects unknown arguments of `#[param(..)]`.

### Fixed

- **Thread inspector reads around the dispatch and chooses the dispatch** (prism-0cz.21): `ThreadBinding::before`/`after` are now the element **right before and right after the selected dispatch** (copied into a band buffer inside the command stream, with a stamp so an unrun dispatch is not reported as zeros) instead of a whole-buffer mirror at the end of each frame, so another job writing the same buffer no longer leaks into `after`, both come from one frame, and the whole-buffer readback per frame is gone. New `DebugThreadScope { step, command, view }` and `DebugCommand::SelectThreadIn` choose a step of a `ComputeSequence`, a `GpuCommands` dispatch by label, or a view slot of a `#[view]` job (`hits` counts one). Tests `debug_thread_scope` (4); `thread_inspector_boids` unchanged and passing.
- **Material quarantine on the instanced path, 2D, sprites and post-processing** (prism-0cz.46): a GPU error attributed to the material's pipeline label now takes the entities off the broken material in every path, not only `MeshMaterial3d<M>`: `InstancedMaterial` (component taken off, `InstancedQuarantined`), `MeshMaterial2d<M>` (new `ErrorMaterial2d` checkerboard), `SpriteMaterial<M>` (taken off, sprite tinted magenta) and a post-processing effect (component taken off the camera, `PostQuarantined<T>`). `prism_gpu::attribute_owner` now recognizes `prism_post_<name>` labels. The way back is `MaterialFixed` (new message, sent when the asset or user module is modified) or `RestoreQuarantined`. Tests: `quarantine_instanced`, `quarantine_2d` (real wgpu errors), `quarantine_post`; the "user module Modified returns the material" path is tested in all three.
- **View modes on a deferred camera** (prism-0cz.19): modes 1-12 only drew in forward; with a deferred camera the color still came out lit. While a mode other than `Lit` is on, Prism materials now draw as `Forward` (`prism_debug::forces_forward`, consulted by `SurfaceMaterialInfo::opaque_render_method`), so the image equals the forward one. Test `view_modes_deferred`: `BaseColor` and `NanInf` on a deferred camera against the forward images and the forward goldens.
- **`Complexity` mode on a material whose `specialize` hook adds a def** (prism-0cz.30): the derive added the `PRISM_DEBUG*` defs before the hook, so the table key (the fragment's defs) differed from the final descriptor the measurement sees and the material stayed dark gray. They are now added after the hook. `Complexity` is tested on the instanced path (`complexity_instanced`), on a dynamic material (`complexity_dynamic`) and on a hooked material (`complexity_with_specialize_hook`); the existing test compared against the wrong "unmeasured" color (`[20,20,20]` instead of the sRGB `[80,80,80]`), which made its "no gray" assertion vacuous.
- **`debug_views::view_complexity` with `debug,area_lights`** (prism-0cz.50): not a bug in the mode. `Complexity` colors by the size of the composed fragment WGSL, and `area_lights` compiles the rect-light code into every lit fragment (+5824 B per material, 74481 -> 80305 B for the test's `DbgMat`), so the heat legitimately shifts. The test now has one golden per feature set (`debug_view_complexity` unchanged, `debug_view_complexity_area_lights` new); `debug` + `area_lights` is part of the gate.
- **Offscreen mode cost under `PRISM_EXIT_AFTER`** (prism-0cz.27): the hypothesis (the presentation camera's cascades in the main world, `build_directional_light_cascades`) is refuted: ~0.2 us per frame. The cost is GPU and presentation (frame time 8.4 ms in window mode, 12.0 ms offscreen in `grass`, release), not Prism's CPU; nothing left to cut, documented in `bevy_prism::example` and `docs/phase-5-design.md`. Test `presentation_camera_cascade_cost_is_negligible`.
- **Inspector, Graph panel** (prism-0cz.25): a layer with many nodes ran past the width of the panel (needed a pan to see it); zoom now also scales around the canvas origin, not its center.

## [0.5.0] — Phase 5: Expansion (lighting, post-processing, 2D and VFX)

Milestone prism-0cz.13: custom lighting (`light()`/`ambient()`) with built-in shading models, complete `bevy_prism::scene`, `PostProcessMaterial`, 2D materials and sprites, GPU particles (`prism_vfx`) and material quarantine, with three demos (`toon_scene`, `sprite_game`, `vfx`). Design, per-wave deviations and numbers in [`docs/phase-5-design.md`](docs/phase-5-design.md); new guides in [`docs/guide/lighting.md`](docs/guide/lighting.md), [`docs/guide/post-processing.md`](docs/guide/post-processing.md), [`docs/guide/2d.md`](docs/guide/2d.md) and [`docs/guide/vfx.md`](docs/guide/vfx.md); `bevy_prism::scene` in [`docs/guide/materials.md`](docs/guide/materials.md) §10.

### Added

- **Custom lighting** (`#[material(model = Custom)]`, `bevy_prism::light@1` contract, [`docs/surface-contract.md`](docs/surface-contract.md) §7): the generated fragment replaces Bevy's `apply_pbr_lighting` with its own loop that calls the module's `fn light(l: LightInput, s: Surface)` per light (directional, point, spot, rect) and the optional `fn ambient(a: AmbientInput, s: Surface)`. `bevy_prism::light_std` helpers (`standard`, `standard_diffuse`, `standard_ambient`, `lambert`, `half_lambert`, `specular_ggx`, `fresnel_schlick`): `standard` + `standard_ambient` = `StandardMaterial` at 0/255 with spot, rect and env map (`light_custom_equals_standard`). Wrong signature: `prism::light` error with file:line (log, `SurfaceDiagnostics`, hot reload gate). Works on the instanced path; the inspector shows the model.
- **Built-in shading models** `model = Toon | Foliage | Cloth` (`bevy_prism::shading::{toon, foliage, cloth, brdf}`), with parameters in `Surface.custom` (0 = default); BRDFs checked against the CPU (≤ 5.8e-5) and one golden per model.
- **`area_lights`** feature of `bevy_prism` (enables `bevy/area_light_luts` through the compat): `RectLight` in `StandardMaterial` and in the custom loop.
- **Complete `bevy_prism::scene`** (material and post-processing, same API): `has_depth`/`depth_raw`/`depth_linear`/`fragment_depth_linear`, `has_normal`/`normal`, `has_motion`/`motion`, `has_color`/`color`, `world_position`, `screen_uv`, `camera_position`/`camera_right`/`camera_up`/`camera_forward`; `#[material(reads_scene_color)]`; `bevy_prism::scene::math` (pure functions for kernels: `ndc_from_uv`, `uv_from_ndc`, `perspective_near`, `linear_depth`, `world_position`, `project`). Against the CPU: depth 2.5e-5 m, position 2.6e-5 m.
- **`PostProcessMaterial`** (`#[derive(PostProcessMaterial, Component)]`, `app.add_post_process_material::<T>()`): `fn post(in: PostInput) -> vec4<f32>` in WESL, its own executor in the compat with the `Early`/`BeforeTonemap`/`AfterTonemap` stages, 3D and 2D cameras (`core = "3d" | "2d" | "both"`), `reads(depth, normal, motion)` from the prepass (without the prepass or with MSAA: a warning and the effect skipped), `#[param]`/`#[texture]`/`#[variant]`, per-effect `#[weight]`/`#[order]` and per-camera `PostWeight`; `PostPipelineCount`. The user-written vignette = Bevy's `Vignette` at 0/255.
- **2D** (**`2d`** feature of `bevy_prism`): `SurfaceMaterial2d` (direct `impl Material2d`, `bevy_prism::surface2d@1` contract, `fn surface2d()`, optional `vertex2d()`, `blend = Opaque | Masked(c) | AlphaBlend`, `#[instance]` via `MeshTag` with one draw, `#[storage(read)]`), equal to `ColorMaterial` at 0/255; `SpriteSurface` on top of Bevy's `SpriteMaterial<M>` (`fn sprite()`, `bevy_prism::sprite::{sprite_texture, sprite_texture_at, sprite_final}`: the `Sprite`'s atlas, flip and tint apply, 0/255 against Bevy).
- **`prism_vfx` v1** (`vfx` feature, default; only Prism's public API): `#[derive(VfxModule)]` with `spawn()`/`update()` in WESL, `ParticleEffect` (`spawn_rate`, `burst`, `on_death_of(parent, n)` in the same frame, `sort(VfxSort::BackToFront)`, `collision(VfxCollision)` against the prepass depth, `with_stats()` → `ParticleEffectStats`), drawing via `VfxRender::billboard` with a user `SurfaceMaterial` (`VfxMaterial`, `bevy_prism::vfx::draw::billboard`). `particles` rewritten on top of it: 166 lines, GPU 3.68 ms vs 3.62–3.66 ms in v0.4.0.
- **Material quarantine** (`debug` feature): a GPU error attributed to `prism_material_<name>_<pass>` swaps the entities to `ErrorMaterial` (magenta checkerboard) until the material or the module changes, or the **Restore** button in the Errors panel (`InspectorCommand::RestoreMaterials`).
- **Acceptance demos** with a `PRISM_EXIT_AFTER` script: `toon_scene` (Toon with directional and point shadows, `Outline` + vignette), `sprite_game` (`--features 2d`: flash and dissolve via `SpriteSurface`, `SurfaceMaterial2d` sky, 2D post-processing) and `vfx` (rockets with a sub-emitter and sparks with collision, with the count, order, collision and sub-emitter checks). Also the `shading_models`, `post_effects` and `material2d` examples. Screenshots in `docs/img/phase-5/`.
- **`prism_test`**: 2D preview (`render_preview_2d`, `PreviewScene2d`, `2d` feature), post-processing on the preview camera (`PreviewSettings::post`), `PrepassSet::DEPTH_NORMAL_MOTION` and capture of log warnings (`GpuTestContext::logs`).
- `prism_asset::MaterialReloaded` and `unsaved_fields` (the inspector's `*` goes away when the reloaded file matches the in-memory value).

### Changed

- The examples' offscreen image (under `PRISM_EXIT_AFTER`) has the size **requested** by the example, not the window's: the scripts do not depend on the window manager (prism-0cz.45).
- `InstancedMaterial`: labels `prism_material_<name>_instanced_<main|prepass|deferred>` (the Materials panel, the pipeline counter and error attribution find the owner).
- The generated templates only enter `Assets<Shader>` after the user module (and the Bevy modules it imports) has loaded (`PendingTemplates`).
- The inspector's Buffers panel only reads from the GPU while its tab is visible.
- `particles` uses `prism_vfx`; the `assets/shaders/particles/*` shaders were deleted.

### Fixed

- "unresolved import" at startup (typed and dynamic) when a pipeline compiled before the user's `.wesl` loaded (prism-0cz.31).
- The inspector's `*` (unsaved) stayed after the `.mat.ron` was reloaded from disk (prism-0cz.28).
- The Buffers panel read from the GPU while another panel was open (prism-0cz.29).
- **Inspector, Textures panel** (prism-sjr.32): the `inspector_textures.jpg` screenshot showed only the checkerboard and tiny glyphs in a corner. The viewer was correct. The texture picked initially (`Image#10` in `grass`) is a page of Bevy's font atlas (`FontAtlasSet`, 512×512): white glyphs with coverage in alpha, with 0.9% of the pixels at alpha > 0, and the rest transparent. Now:
  - `TextureEntry::font_atlas` marks these pages. The list shows "(font)", the detail view explains the content, and the default pick (`default_texture`) skips the atlases.
  - A render or storage target no longer claims to have a CPU copy (`cpu_data` false), because that copy is only the initial fill. Its `ReadTexel` returns "GPU only" instead of zeros.
  - The `grass` script checks the default pick and picks the scene's offscreen image for the screenshot, retaken with visible content.
  - Unchecking A already shows opaque RGB (ignoring alpha). The guide now says so.
- **Inspector, Materials panel**: with the result of the last save next to it, the "Save as <path>" button shrank and its text spilled over the neighboring rows. The action row now wraps.
- **`material_lab`**: screenshot 4 (glTF) was identical to 2, because the scene already starts remapped. Now the glTF step picks the `Rock` derived from `rock_a` in the panel, which shows the `textures/moss.png` albedo. Screenshots 3 to 7 retaken.
- **Inspector, Buffers panel crash on globals buffers** (prism-0cz.54): clicking a `MaterialGlobals` buffer (`prism_globals_*`) in the Buffers panel quit the app with a validation error (the buffer had no `COPY_SRC`). Two layers:
  - globals buffers now have `STORAGE | COPY_DST | COPY_SRC` (the other buffers Prism creates already had `COPY_SRC`: `GpuBuffer`, the debug buffer, the instance arrays);
  - Prism's readback checks the source buffer's usage before encoding the copy. Without `COPY_SRC` it encodes nothing, logs one warning and inserts `prism_gpu::ReadbackError::NoCopySrc` on the readback entity. The Buffers panel shows "not readable (no COPY_SRC)" and the thread inspector lists the binding with that message (`ThreadBinding::error`), and the app keeps running. (`ReadbackBackend::Bevy`, which is opt-in, does not have this guard.)
- **Inspector panels could not scroll** (prism-0cz.53): the Materials parameter list was cut off and the wheel/trackpad did nothing. Each panel body (list + details) is now a `ScrollArea` next to a Feathers scrollbar, and the panel is bounded to the window height (also after a resize): the flex chain had no `min-height: 0` and the body centered its scroll area, so the panel grew with its content.
- **Example windows are resizable** (prism-0cz.52): `water`, `rock`, `grass` and `material_lab` no longer set `resizable: false` (the offscreen capture image has the requested size since prism-0cz.45, so the scripts do not depend on the window), and `PrismExamplePlugin` toggles borderless fullscreen with `F11`.
- **`particles`, `vfx` and `sprite_game` scripts depended on the frame rate** (prism-0cz.51): they failed at ~120 fps with `PRISM_EXIT_AFTER=200` (the fountain, the rockets' lifetimes and the sky's `in.time` are time-based, the checks count frames). Under the script they now call `bevy_prism::example::fixed_step_under_check` (`Time` advances 1/60 s per frame), so the result is the same at any fps; the checks and thresholds did not change. The harness's frame time now uses the wall clock, not `Time`.

### Tests

- Closing session (prism-0cz.51–.54): `buffers_readback` (`prism_inspector_core`), `buffers_readable` and `panel_scroll` (`prism_inspector`), `debug_thread_binding_without_copy_src` (`prism_compute`), `offscreen_size_ignores_the_window_size` and `f11_toggles_borderless_fullscreen` (`bevy_prism::example`).
- New suites: `light_custom`, `shading_brdf`, `shading_models`, `surface_instances_custom`, `inspector_custom`, `scene_material`, `lib_scene_math`, `post_process`, `material2d`, `sprite_surface`, `golden_2d`, `startup_imports`, `buffers_hidden`, `material_quarantine`, `instanced_labels` (compat unit test), `prism_vfx` (`vfx`, `boundary`). No existing golden changed.
- `widget_texture_view_color_alpha_and_checker`: 2×2 texture with known colors and alpha 255/0/128. Every pixel of both viewers, with and without A, matches the shader math (max deviation 0.5/255). The checkerboard appears only where alpha is below 1.
- `inspector_core_textures_atlas_and_render_target` (marked atlas, "GPU only" render target, CPU texel) and `default_texture_skips_3d_and_font_atlases`.

### Known limitations

- `Toon` quantizes per light: with two lights, more steps than bands (`toon_scene` measures 5–6 luminance peaks with 3 bands; 4 under one light). `resolve()` after the sum: prism-0cz.49.
- Rect lights in `light()` via a single point at the center (mean error 0.16/255; prism-0cz.37); `.mat.ron` with `model: Custom` untested (prism-0cz.38) and without `reads_scene_color` (prism-0cz.36).
- Post-processing: order relative to Bevy's effects not guaranteed (prism-0cz.40), no MSAA with `reads` (prism-0cz.41), no `#[storage]` (prism-0cz.39), no inspector/`.mat.ron`.
- 2D: no debug (prism-0cz.42), no inspector/`.mat.ron` (prism-0cz.43), no `Varyings`/`#[instance]` in sprites (prism-0cz.44).
- Quarantine only for `MeshMaterial3d<M>`; instanced, 2D, sprite and post-processing don't swap yet (prism-0cz.46).
- `prism_vfx`: one camera for order and collision; no built-in billboard material (prism-0cz.47); fixed `Particle`.

## [0.4.0] — Phase 4: Assets and tools

Milestone prism-sjr.17: materials and kernels as data, hot reload with a validation gate, pre-warm, glTF remapping, shader debugging (pixel and thread inspectors, visualization modes, NaN/Inf detector) and the Feathers inspector. Design, per-wave deviations and numbers in [`docs/phase-4-design.md`](docs/phase-4-design.md); guides in [`docs/guide/materials.md`](docs/guide/materials.md) §12, [`docs/guide/debug.md`](docs/guide/debug.md) and [`docs/guide/inspector.md`](docs/guide/inspector.md).

### Added

- **Typed `.mat.ron`** (`prism_asset`, `assets` feature of `bevy_prism`, default): `type:` by short name or Rust path, `params`/`textures`/`variants`/`blend`, errors with file:line:column and "did you mean". `MatFields` generated by `#[derive(SurfaceMaterial)]` (fields by name with a schema). `add_surface_material_asset::<M>()`.
- **Inheritance** (`parent:`), with cycles detected (`AssetLoadFailedEvent` with the chain) and the same pipeline when the variants are equal.
- **`DynamicSurfaceMaterial`**: a material without a Rust type (`.mat.ron` with `shader:` or `DynamicSurfaceDef` in code), via the type-erased path of `prism_bevy_compat` (forward, prepass, shadows, deferred), equal to the typed one at 0/255. `set` by name without a new pipeline. `DynamicMaterial3d`, `DynamicSurfaceMaterialPlugin`.
- **Formatting-preserving save-back** (`save_material`, `save_material_as`, `MatDocEdit`): only what differs from the parent, one edit changes one line, comments and order are kept; atomic write via `MatStore`.
- **Full hot reload** (`hot_reload` feature = Bevy's watcher): params, textures (with the materials touched when the size changes), variants, body, layout, imports and `parent`; the reload caused by the save itself is ignored. In-memory harness in `prism_test` (`GpuTestConfig::hot_reload`, `HotAssets`) and pipeline counter (`prism_bevy_compat::pipelines::snapshot`).
- **Shader gate with rollback** (`prism_shader::ShaderGate`): a modified `.wesl` is recomposed with the defs of every variant seen and validated before it reaches the `PipelineCache`; if invalid, the last good version comes back in the same frame (no frame without a draw) and the error is reported with file:line; the rejected source is retried when another shader in the closure is accepted. `GatePreview` validates against the regenerated derived shaders (removing `vertex()`/`Varyings` works).
- **Pre-warm** (`PipelineRecord::file("prism_pipelines.ron")`, `commands.prewarm(..)`): specializations recorded and replayed before spawn, for typed and dynamic materials (spawning 18 pipelines: ~240 ms → ~5–6 ms, `+0`).
- **glTF remapping** (`GltfRemap`: by name with `*`, by extras, by a reloading `gltf_material_map.ron` file), with textures taken from the `GltfMaterial`.
- **`.kernel.ron`**: `ComputeJob` presets (`KernelPresetPlugin`, `GpuResourceNames`), bit-for-bit equal to the job built in code.
- **Shader debugging** (`debug` feature, opt-in): `bevy_prism::debug` in WESL (`watch_*`, `is_selected`, `select_thread`, `report_nan`), `DebugWatch`, binding 127 only in the fragment and `@group(3)` only on the chosen job; without the feature, nothing changes in the layout or the shader.
- **Pixel inspector** (`SurfaceInput`, `Surface`, N/V, lit and final color of each fragment at the pixel, also instanced, dynamic and deferred) and **thread inspector** (`watch` and the elements read, per struct field).
- **Visualization modes** (F5): `BaseColor`, `Normal`, `Roughness`, `Metallic`, `Occlusion`, `Emissive`, `Alpha`, `MaterialId`, `VariantId`, `Overdraw`, `NanInf` and `Complexity` (color by the size of the variant's composed WGSL); depth, motion vectors and deferred via the `bevy_dev_tools` overlay. **NaN/Inf detector** (F6) and "first NaN" (F7).
- **Inspector** (`inspector` feature, F12): `prism_inspector_core` (model and `InspectorCommand`, no UI) and `prism_inspector` (Feathers): Materials (live editing, Save/"save as", inheritance), Compute (timings, pause, step), Buffers (virtualized table of 1M elements), Textures, Graph and Errors panels, Debug bar with click-to-select pixel; custom widgets (`virtual_table`, `plot`, `texture_view`, `graph_view`, `tabs`, `vec_input`, `tree`).
- **Attributed GPU errors** (by label or, without a label in wgpu 30, by the latest dispatches) and quarantine of the culprit job; in-game **error overlay**.
- `RunInShadowViews` for `ComputeJob` (per-view resources recognized by type in `@group(1)`); motion vectors from entity movement on the instanced path.
- **`material_lab` example** (acceptance demo, `--features inspector`): edit `moss_amount` with the slider and save (1 line), `rocks.glb` remapped with `gltf_material_map.ron`, dynamic lava with a planted NaN found with F6/F7. With `PRISM_EXIT_AFTER`, the script runs by itself with real widget and key events. Screenshots in `docs/img/phase-4/material_lab_*.jpg`.
- `PRISM_INSPECTOR=<panel>` opens the inspector in the examples; main world CPU time in the examples' output.

### Changed

- Swapping an entity's material (glTF, `AssignMaterial`) happens in `Update` (`swap_mesh_material`, `MaterialSwaps`), before Bevy's `check_entities_needing_specialization`.
- `ComputeJob`: one shader copy per layout (layout hot reload without bringing the app down); copies and pipeline cores without a job for `ComputeJobCache::keep_frames` (120) are released; the pipeline key no longer includes the WGSL hash (a body edit recompiles under the same id).
- With the `inspector` feature, the examples' offscreen presentation camera is `Camera2d` + `ImageNode` (also the UI camera).
- Labels `prism_material_<name>_<main|prepass|deferred>` and `prism_kernel_*`/`prism_job_*` on the pipelines.
- `SurfaceMaterial: MatFields` (supertrait; the derive already generated it).

### Fixed

- A kernel with a new binding in a hot reload brought the app down ("Error matching shader requirements against the pipeline").
- Swapping `MeshMaterial3d<StandardMaterial>` for a Prism material after `check_entities_needing_specialization` brought the app down (prism-sjr.24).
- Two live `DynamicSurfaceMaterial`s with the same name and different definitions alternated the registered module on every `Modified`; now the first definition wins and there is a warning with both files (`DynamicDefs::conflicts`).
- Inspector: the Buffers panel reported "buffer does not exist" for UUID buffers (the debug one).

### Known limitations

- Only macOS validated: there pipeline compilation is synchronous (a hitch, never an empty frame); the Linux/Windows "old until the new one is ready" behavior is left for before v1 (prism-0cz.18, prism-blr.6).
- Visualization modes apply in forward; in deferred the color comes out lit (prism-0cz.19). `Complexity` was not checked on the instanced path (prism-0cz.30).
- Two dynamic materials with the same name and different definitions: the second draws with the first one's layout (warning; prism-c9z.11).
- The pipelines of a `ComputeJob`'s released copies stay queued in the `PipelineCache` (Bevy 0.20.1 does not remove pipelines; the wgpu pipeline is released) (prism-3xc.13).
- Inspector: no material preview (prism-0cz.22), no material quarantine (prism-0cz.23), enum/`blend` only as text and "save as" with a fixed path (prism-0cz.25), `*` that doesn't clear on a reload (prism-0cz.28).
- Materials' `debug_id` is per type, not per asset (prism-0cz.20).

## [0.3.2] — Grass with shadows and multiple cameras

Patch for milestone prism-aov.34: the instanced path enters the prepass and the shadows, per-view culling works for multiple cameras and for shadows, and the per-stage limit counts storage textures and uniforms. Deviations and numbers in [`docs/phase-3-design.md`](docs/phase-3-design.md) ("Deviations (v0.3.2)").

### Added

- **`GpuInstances` + `InstancedMaterial` in the prepass, the G-buffer and the shadows** (prism-aov.22): `NonMesh` items in the binned `Shadow` phases (directional cascades and point/spot light faces), `Opaque3dPrepass`/`AlphaMask3dPrepass` and `Opaque3dDeferred`/`AlphaMask3dDeferred`, with the pipeline from Bevy's `PrepassPipelineSpecializer` and the instanced shaders. `NotShadowCaster` on the entity and `#[material(prepass, shadows)]` work as on a regular mesh. N instances = N regular entities, **0/255**, with shadows (directional + point), with depth + normal prepass + SSAO and in deferred. New generated shader `prism_gen/<name>_instanced_prepass.wesl` (`TemplatePass::InstancedPrepass`, `SurfaceShaders::instanced_prepass`).
- **Per-frame view slots** (`prism_compute::views`, `PrismViewSlots`): cameras (by `Camera::order`), then each camera's cascades, then the point/spot shadow faces. `#[view(info)]` gives the kernel a `PrismViewInfo { slot, kind, camera_slot, view_count, camera_position }` uniform.
- **`#[view]` jobs in shadow views, opt-in** (prism-aov.41): `RunInShadowViews` on the job makes it also run in each of the camera's cascades (during that camera's `BeforePrepass` execution) and in each point/spot shadow face, before the shadow passes. `PrismRenderSystem::in_shadow_views()` does the same for a Prism render system.
- **`GpuInstances::per_view(&buffer, &counts, capacity)`** (prism-aov.26): one list and one count per view slot (`first_instance = slot × capacity` in the indirect draw; `VertexInput.instance_index` is the index into the buffer). `ShadowSlots::{Own, Camera}` picks the list for the shadow views (`with_shadow_slots`). `InstanceCount::PerView`, `GpuInstances::consumer_at`, `count_buffer`, `instance_size`.
- **Per-stage limits for storage textures and uniform buffers** (prism-aov.38): `prism_gpu::capabilities::{StageResource, stage_limit, set_stage_limit_override, stage_limit_message, WEBGPU_MAX_STORAGE_TEXTURES_PER_STAGE, WEBGPU_MAX_UNIFORM_BUFFERS_PER_STAGE}`; `GpuCapabilities::{max_storage_textures_per_stage, max_uniform_buffers_per_stage}`; `prism_compute::{check_stage_limit, check_stage_limits}`; `prism_material::specialize::check_stage_limits` (the generated `specialize` now calls it). Tests with 5 storage textures, with the uniform limit forced and with OIT (the camera with OIT has 7 Bevy storage buffers in the fragment, vs 4 without).
- **Struct field validation in the user module** (prism-aov.39): `material::params.field` and `material::buf[i].field` with a field the generated struct doesn't have become `prism::binding` with file:line:column, "did you mean" and the list of fields.
- **`grass` example**: the grass casts shadows (on itself and on the terrain) and receives shadows from seven trees; per-view culling with `GpuInstances::per_view` and `RunInShadowViews` (side planes in the cascades, shadow LOD by distance to the camera, up to 40 m); `PRISM_GRASS_CAMERAS=2` (split screen, one list per camera) and `PRISM_GRASS_SHADOWS=cascades|camera|off`. The check audits every camera and every cascade (0 blades outside the frustum), list overflow and, in a fourth capture with `NotShadowCaster`, that the grass shadow darkens the scene. New screenshot in `docs/img/phase-3/grass.jpg`.

### Fixed

- **`grass` example, "wind echo" check:** it compared the kernel's echo against the last 8 CPU winds every frame and failed correct readings more than 7 frames old (common in the first frames without the locked screen's 60 Hz cap) and `CpuMirror` repeats. Now each new reading is checked once, bit for bit, against the wind of the frame that `CpuMirror::frame()` tags. `MaterialGlobals` already arrived on the right frame; new test `globals_changed_every_frame_arrive_on_their_frame` (`prism_material`) changes the global every frame and requires it.

### Changed

- The indirect count copy of a `GpuInstances` whose material enters the prepass or the shadows runs in `BeforePrepass` (`prism_instances::count_depth`, also in the point/spot shadow views); the entity's consumer moves to `BeforePrepass`. The others stay in `AfterPrepass` (`prism_instances::count`).
- The instanced main pass keeps `LOAD_PREPASS_NORMALS` when the material has a prepass (the instances are in the normal prepass).
- `RenderSystemDesc::shadow_views` (new field, default `false`).

### Known limitations

- Grass shadows cost ≈ 4–7 ms of GPU per frame (≈ 1M blade instances in the 4 cascades), much more than per-cascade culling (≈ +0.9 ms). `grass` with `PRISM_CAPTURE=window`, 120 Hz, `PRISM_NO_VSYNC=1`: 108–112 fps at 1× and 85–89 at 2× (without grass shadows, 158–162 and 120–122, as in v0.3.1). On macOS the composited window quantizes the frame time to the display interval even without vsync, so fps is not proportional to cost. See [`docs/perf/grass.md`](docs/perf/grass.md).
- `previous_world_from_local` on the instanced path is the current transform (entity movement does not enter the motion vectors; `vertex()` movement does).
- `RunInShadowViews` applies to typed kernels; a `ComputeJob` (reflection) still runs only in cameras.
- View slots are per frame: `GpuInstances::per_view` needs `slots × capacity` instances in the buffer (slots that don't fit don't draw, with a warning).

## [0.3.1] — Phase 3: wrap-up

Patch that closes Phase 3's small leftovers (milestone prism-aov.33). Deviations and numbers in [`docs/phase-3-design.md`](docs/phase-3-design.md) ("Deviations (v0.3.1)").

### Added

- **`#[storage_texture(read, format = "..")]` in surface materials** (`GpuTexture` or `Handle<Image>`, `dim = "2d" | "3d"`): `texture_storage_*<format, read>` in the generated module, read with `textureLoad`; a `GpuTexture` written by a kernel is read in the same frame (the material is a consumer in the graph). `MaterialBindingKind::StorageTexture` is a new variant.
- **Validation of the user module against the generated layout:** hand-written bindings with a different group, number, resource type, WGSL type, access or name, `import bevy_prism::globals::x` without `globals(X)` and nonexistent items of `prism_generated::<name>` become a `ShaderDiagnostic` (`prism::binding`) with file:line, in the log, in `SurfaceDiagnostics` and as a `ShaderError` (`prism_material::codegen::validate`). New `SurfaceMaterial::globals()`.
- **Per-stage storage buffer limit (R5):** kernels (typed and `ComputeJob`) and surface materials above `max_storage_buffers_per_shader_stage` fail with the list of bindings (Bevy's and the material's, by name), without reaching wgpu. `prism_gpu::capabilities::{storage_buffer_limit, set_storage_buffer_limit_override, WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE}` (to validate the web limit on desktop); `prism_compute::check_storage_buffer_limit`; `prism_material::specialize::{check_storage_buffer_limit, storage_limit_reports}`.
- **WGSL/WESL reserved words** as field names (`GpuType`, `gpu_type`, `Kernel`, `MaterialGlobals`, `SurfaceMaterial`) or as kernel/material/globals names are a compile error, with a suggestion to rename.
- **`prism_test`:** `PreviewSettings::transmission` (`ScreenSpaceTransmission` on the camera).
- **Examples:** `PRISM_SCALE_FACTOR` in `PrismExamplePlugin` (and the real window size in the output); `nocompute` mode and `PRISM_BENCH_ROUNDS` in `bench_raw_vs_prism`.
- **Offscreen captures in the examples** (prism-aov.35): under `PRISM_EXIT_AFTER`, the camera marked with `bevy_prism::example::ExampleCaptureCamera` renders into an image (and a presentation camera shows it in the window); `ExampleCaptures` and `PRISM_SCREENSHOT` read the image, so `rock`, `grass` and `water` verify with the screen locked. `PRISM_CAPTURE=window` goes back to window capture. An all-black or never-received capture becomes `SKIP (capture unavailable: <reason>)` with exit code 77 (`SKIP_EXIT_CODE`), never `PASS`; `ExampleCheck::skip`.
- **Missing assets folder** (prism-aov.36): `PrismExamplePlugin` and `bench_raw_vs_prism` report the path searched and how to fix it (`BEVY_ASSET_ROOT`/`CARGO_MANIFEST_DIR`); the check fails with that message. `bevy_prism::example::asset_root_error`.
- **`prism_compute::NoPrismViewJobs`**: a camera on which Prism's per-view stages run nothing.
- **Tests:** transmission with `ScreenSpaceTransmission` and clearcoat in deferred against `StandardMaterial` (0/255), `#[storage_texture]` in the same frame, user module validation and R5 (material and kernel).

### Changed

- **`prism_compute`'s base systems only run when there is work** (live jobs, `GpuCommands` commands, enabled Prism render systems), plus 8 grace frames (`prism_compute::activity`). The cost of compute without jobs dropped from ≈ 0.06 to ≈ 0.01 ms per frame ([`docs/perf/overhead.md`](docs/perf/overhead.md)); with jobs, nothing changes.
- `#[instance]`: the material's fields no longer produce the `field never read` warning in a binary that doesn't call `default_instance()`. The `rock` example builds the component with a literal.
- `prism_std`'s `track_subgroups` only runs when `GpuCapabilities` changes.

### Fixed

- **Jobs without `#[view]` in per-camera stages run once per frame** (prism-aov.37), no longer once per root view: before, they also ran in each of the 6 shadow views of every point light (before the camera) and once per camera (3 point lights + 2 cameras = 20× per frame). In `BeforePrepass` they run on the frame's first view (the point shadow, if any, which is still fed in the same frame); in the others, on the first camera. **Behavior change:** with multiple cameras, a global job in a per-camera stage runs 1×, not 1× per camera; use `#[view]` for per-camera work.
- **`#[view]` jobs and Prism render systems no longer run in the auxiliary views** of point/spot shadows (they did, with the shadow face's uniform, despite the documentation).
- The examples return `AppExit` from `main`: `FAIL` exits with code 1 (it used to exit 0).
- `water`: under `PRISM_EXIT_AFTER` time advances 1/120 s per frame (the wave phase in the captures no longer depends on the display's frame rate; at 60 Hz the buoy sample landed on the foam).
- Reserved names that would only break at runtime: the `target` field in a `prism_compute` CPU test and in the `Kernel` docs, and the `Pass` kernel in the `GpuAlgorithm` docs.

### Documentation

- wgsl-analyzer **verified** (server 0.11.538) with the generated modules: go to definition, member autocomplete and diagnostics; setup and limitations in [`docs/guide/editor-wgsl-analyzer.md`](docs/guide/editor-wgsl-analyzer.md).
- `grass` measured at 1× and 2× ([`docs/perf/grass.md`](docs/perf/grass.md)): ≈ 160–166 fps at 1280×720 px and ≈ 122 fps at 2560×1440 px (M4 Pro).
- Materials guide: `#[storage_texture]`, storage buffer limit, validation.

### Known limitations

- The residual cost of compute without jobs (≈ 0.01–0.015 ms) sits at the edge of the criterion (≤ 0.01 ms): the systems remain in the schedule.
- R5 does not count storage textures or uniform buffers per stage.
- wgsl-analyzer does not complete items after `module::` and shows no hover; only the server was verified (not the VS Code extension).
- A camera with `RenderTarget::Image` and `scale_factor ≠ 1` comes out all black in Bevy 0.20.1 (verified with a minimal camera): the examples' offscreen image uses scale 1.
- The offscreen presentation camera is a second 3D camera: `Single<&Camera>` queries in an example need to filter by `ExampleCaptureCamera`. It was not seen in the window (screen locked during the work).

## [0.3.0] — Phase 3: Surface materials

Surface materials against **Bevy 0.20.1**: you write `fn surface(in) -> Surface` (and, optionally, `fn vertex`) in WESL, and Prism generates forward, deferred, prepass, shadows and OIT on top of the stable `bevy_prism::surface@1` contract. Design, API and per-wave deviations in [`docs/phase-3-design.md`](docs/phase-3-design.md). New guide in [`docs/guide/materials.md`](docs/guide/materials.md). Acceptance examples: `rock`, `water` and `grass` (1M blades).

### Added

- **`bevy_prism::surface@1` contract** (`SurfaceInput`, `Surface`, `VertexInput`, `VertexOut`, `default_surface`, `default_vertex`), documented in [`docs/surface-contract.md`](docs/surface-contract.md). Per-pass templates in `prism_bevy_compat` (forward, prepass/shadow, deferred, OIT), all bit-for-bit equal to the equivalent `StandardMaterial` in the differential tests.
- **`#[derive(SurfaceMaterial)]`** (`prism_material`):
  - fields `#[param]`, `#[texture]` (`Option` → `HAS_<FIELD>`), `#[storage(read)]`, `#[variant]` (`bool`/`u32`/enum → def + its own pipeline), `#[instance]` (`<Type>Instance` component, without breaking batching) and `#[blend]`;
  - attributes `model` (`Lit`/`Unlit`), `blend`, `cull`, `double_sided`, `depth_*`, `prepass`, `shadows`, `oit`, `render_method`, `features(clearcoat, anisotropy, transmission, subsurface)` and `globals(..)`;
  - registration with `app.add_surface_material::<M>()`.
- **`vertex()` hook and `Varyings`** (up to 6 fields), in all passes, including shadows and motion vectors.
- **`MaterialGlobals`**: a Bevy resource visible in materials and kernels (`bevy_prism::globals::<name>`).
- **WESL library** `bevy_prism::{math, random, color, noise, sdf, uv}`, tested against the CPU.
- **Materials in the GPU graph:** a material with `#[storage(read)]`/`#[texture]` over a `GpuTexture` is a consumer. The kernels that write those resources run first, and a late writer produces a warning (`MaterialGraphReport`).
- **`prism_instances`:**
  - `InstancedMaterial`: `GpuInstances` drawn with a surface material (main pass, full PBR);
  - `GpuMesh`: geometry written by kernels, drawn as a regular `Mesh3d`, with prepass and shadows.
- **`bevy_prism::scene` (minimal part):** `scene_depth_linear`, `fragment_depth_linear` and `has_scene_depth` (scene depth from the prepass depth).
- **`prism_test`:** golden test harness (`render_preview*`, `assert_golden`, `assert_images_match/differ`, `Tolerance`, per-adapter goldens) and the §6.4 matrix of differential tests against `StandardMaterial`.
- **`bevy_prism::example`:** `ExampleCaptures`, `mean_color` and `world_to_capture`, for per-pixel checks in the examples.
- **Examples:**
  - `surface_basic`;
  - `rock`: triplanar, moss as a `#[variant]`, wetness via `#[instance]`, textures painted by a kernel;
  - `water`: waves in `vertex()`, transmission, depth fade and foam;
  - `grass`: 1M blades, per-camera culling in a kernel, indirect `GpuInstances` + `InstancedMaterial`, wind via `MaterialGlobals` in the kernel and in the material.
- **Documentation:** [materials](docs/guide/materials.md) guide and screenshots in `docs/img/phase-3/`.

### Fixed

- Prism's executor submitted each per-camera stage's commands to the GPU **before** that camera's Bevy passes (Bevy's passes only get queued at the end of the schedule). Now each stage goes back to its topological position, and `BeforePrepass` is ordered before the shadow passes (waves 2–3).
- `prism_graph`: a reader whose previous writer cannot come before it was left without an edge (waves 2–3).
- Bevy 0.20.1's `GpuComponentArrayBufferPlugin` panics with multiple entities in the same frame; Prism uses its own port (`PrismComponentArrayPlugin`).
- `Surface` → PBR mapping: anisotropy, thickness with the transform's scale, `clearcoat_N` with prepass normals and the transmission def (wave 3).

### Performance

- `grass` (M4 Pro, Metal, 1280×720 logical window = 2560×1440 px, release, `PRISM_NO_VSYNC=1`, 900 frames, no grass shadows): **≈ 110–120 fps** mean over two runs (8.96 ms and 8.29 ms; p50 8.2 ms and 5.9 ms; p95 ≈ 17 ms), with ≈ 320–350 thousand of the 1M blades visible per frame. Prism's compute (reset + culling + audit) costs **0.56 ms** of GPU per frame (`PRISM_GPU_TIMINGS=1`). The rest of the frame is drawing the blades and the terrain.

### Known limitations

- `GpuInstances` + surface material: main pass only. The instances cast no shadows and do not enter the prepass, deferred, SSAO or TAA (prism-aov.22).
- `ScreenSpaceTransmission` is not enabled automatically. Without it, a material with `features(transmission)` only refracts the environment map. The matrix's transmission test covers that path, and the path with the refracted scene is only exercised by the `water` example.
- Anisotropy without effect verification (the workspace's Bevy lacks `pbr_anisotropy_texture`), clearcoat in deferred untested, `#[storage_texture]` in materials, reflection-based validation of the user module's bindings and the per-stage storage buffer limit (R5) are left for later.
- `bevy_prism::scene` only has depth (the full module is prism-0cz.3).

## [0.2.0] — Phase 2: Full compute

Full compute against **Bevy 0.20.1**. Design, API and per-wave deviations in [`docs/phase-2-design.md`](docs/phase-2-design.md). New guide in [`docs/guide/advanced-compute.md`](docs/guide/advanced-compute.md). Acceptance demo (proposal §19): `fluid` (2D fluid) and `particles` (1M particles with sort and depth collision).

### Added

- **`prism_graph`** (new crate, pure logic): `PrismGraph` with per-resource edges (RAW/WAR/WAW), `GpuStage` inference, `GpuLabel`/`GpuOrder`, consumers (`GpuConsumer`), compute pass batches, rustc-style diagnostics (`prism::gpu_cycle`, `gpu_ambiguity`, `gpu_unknown_label`, `gpu_stage`) and `to_dot()`.
- **`prism_compute`**:
  - per-stage executor that follows the graph;
  - `add_prism_render_system` (user render systems in the graph, with `PrismResources`);
  - `#[view]`, `#[view(depth)]` and `#[view(normal)]` (per-camera kernels);
  - `Dispatch::indirect` and 1D folding above 65,535 workgroups (`bevy_prism::dispatch::linear_index`);
  - `PrismTimings` (per-node timestamps);
  - `ComputeJob` (dynamic level, by name, `KernelAssets::load("x.wesl#entry")`);
  - `GpuCommands` + `GpuAlgorithm` (imperative commands, atomic algorithms, deferred until the shader loads) and `GpuCommands::pending()`;
  - `DoubleBuffer`/`DoubleTexture` with `#[storage(ping_pong)]`/`#[storage_texture(ping_pong)]`;
  - `ComputeSequence`;
  - `RunEvery::{FixedHz, Fixed}`, `RunOnChange`, `RunManual` (+ `GpuCommands::trigger`);
  - `RerunOnRecovery`.
- **`prism_gpu`**: own readback, recovery-tolerant and cheaper than Bevy's (`CpuMirror`/`GpuRead` with measured `frame` and `frame_age`); recovery (`recover_on_device_lost`, `always_recover`, `GpuStateLost`, `GpuDeviceGeneration`); `GpuCapabilities` and `ComputeFallback`.
- **`prism_instances`** (new crate): `GpuInstances::{count, indirect, indirect_at}`, `InstanceTransform`, `GpuInstanceMaterial` (Lambert/unlit, own shader) and `InstanceBlend::{Opaque, Alpha, Additive}`.
- **`prism_std`** (new crate): `ExclusiveSum`/`InclusiveSum`, `Sum`/`Min`/`Max`/`MinMax`, `RadixSort` (key-value, stable), `Compact`, `ArgsFromCount`, `Histogram`, `GaussianBlur`, `GenerateMips` and `JumpFlood`, with and without subgroups.
- **`prism_test`** (new crate): `GpuTestContext`, `#[prism_test]` (SKIP without an adapter) and `#[prism_test(shuffle_seeds = N)]`.
- **`bevy_prism`**: `PrismHeadlessPlugin`; `bevy_prism::std_algos`; `PRISM_GPU_TIMINGS=1` in `PrismExamplePlugin` (mean GPU time per frame in the output).
- **Examples**: `instances` (100k cubes), `headless_sum` (100M numbers), `std_bench`, `fluid` (512², `ComputeSequence` with ≈ 50 dispatches, multigrid with 40 Jacobi iterations, divergence and dye mass check via `Sum<f32>`), `particles` (1M particles, collision against the prepass depth/normal, `Compact` → `RadixSort` → `ArgsFromCount` → indirect draw with alpha blending, order and collision check) and `bench_raw_vs_prism` (CPU overhead vs the same compute written by hand).
- **Documentation**: [advanced compute](docs/guide/advanced-compute.md) guide, [`docs/perf/prism_std.md`](docs/perf/prism_std.md) and [`docs/perf/overhead.md`](docs/perf/overhead.md).

### Changed

- `GpuStage` without a component is now **inferred** by the graph (before: always `FrameStart`). `JobOrder` became a preference; the hard constraints are those of `GpuOrder`.
- `GpuStage` and `Access` live in `prism_graph` (re-exported under the same path in `prism_compute`).
- `RunEvery` lost `Eq` (it has `FixedHz(f32)`).
- `GpuInstanceMaterial` gained the `blend` field (use `..default()` or the constructors).

### Fixed

- A `GpuAlgorithm` recorded before the shader (or a new variant) loaded ran only partially; now it is deferred as a whole (wave 3).
- The readback latency path was estimated; now it is measured per frame (wave 1).
- A `ComputeSequence`/command with an unregistered kernel (missing `add_kernel`) only showed up in `JobStatus`; now it is also logged (once).

### Performance

- Lower fixed CPU cost: `extract_jobs::<K>` does nothing for a kernel without jobs (`prism_std` registers about 20), and `PrismGraph` is reused when the input doesn't change (−12% on the `bench_raw_vs_prism` frame). Prism still costs **+0.19 ms** of CPU per frame vs hand-written code. It is mostly the fixed cost of per-kernel systems. Details and next steps in [`docs/perf/overhead.md`](docs/perf/overhead.md).

### Known limitations

- Screen-space collision: only works for what the camera sees. `particles` kills particles below the ground where the depth knows nothing.
- `fluid`'s semi-Lagrangian advection does not conserve mass (≈ −17% of dye over 450 frames without forces).
- `GpuMesh` (GPU-generated geometry), `Opaque3d`/prepass for `GpuInstances` and mips of a single `Image` are left for Phase 3.

## [0.1.0] — Phase 1: Compute MVP

First usable version, against **Bevy 0.20.1**. Design and deviations in [`docs/phase-1-design.md`](docs/phase-1-design.md). Guide in [`docs/guide/first-kernel.md`](docs/guide/first-kernel.md).

### Added

- **`bevy_prism`** (umbrella): `PrismPlugins` (shader + gpu + compute), `prelude` with the user-facing API and the examples helper `bevy_prism::example::PrismExamplePlugin`/`ExampleCheck` (`PRISM_EXIT_AFTER`, `PRISM_SCREENSHOT`, `PRISM_NO_VSYNC`).
- **`prism_macros`**: `#[derive(GpuType)]` and `#[gpu_type(module, auto_pad, uniform)]` (Rust layout identical to WGSL, with a compile error that points at the field); `GpuType` on `#[repr(u32)]` enums; `#[derive(Kernel)]` with `#[storage]`, `#[uniform]`, `#[storage_texture]`, `#[texture(sampler)]`, `#[variant]` and `#[kernel(shader, entry, constants(..), name)]`.
- **`prism_shader`**: WESL modules generated in memory (`GeneratedModules`, `register_wesl_module`) with an on-disk mirror for the editor (`target/prism/wesl`); naga reflection over the same composition as Bevy (`reflect`); rustc-style `ShaderDiagnostic`, with the original file, line and column and "did you mean" suggestions; `ShaderWatch` (a missing import becomes an error after a grace period); Rust↔shader validation (`validate_binding`).
- **`prism_gpu`**: typed `GpuBuffer<T>` over `ShaderBuffer`, `GpuTexture`, the `GpuAssets` `SystemParam` (`buffer`, `buffer_uninit`, `buffer_desc`, `counter`, `read`, `write_range`, `resize`, `storage_texture_2d/3d`), typed readback (`commands.readback(&buf).once()/.every_frame()` → `GpuRead<T>`, `CpuMirror<T>` component) and re-export of `TextureFormat`.
- **`prism_compute`**: the `Kernel` trait, `add_kernel`, `Dispatch` (`per_element`, `per_pixel`, `threads`, `workgroups`), `RunEvery`/`RunOnce`/`Paused`, `GpuStage` (six stages, four of them per camera), `JobOrder`, `PipelinePolicy` and `JobStatus`. Per-variant pipelines are cached and bind groups are reused. An incompatible shader becomes `ShaderError` + `JobStatus::Error` and never reaches wgpu.
- **Examples** (`crates/bevy_prism/examples/`): `game_of_life` (1024², two ping-ponged `GpuTexture`s, 47 lines), `boids` (100k boids, count read via `CpuMirror`, 78 lines) and `readback_bench` (bead RBPERF).
- **Documentation**: [first kernel](docs/guide/first-kernel.md) guide, [wgsl-analyzer setup](docs/guide/editor-wgsl-analyzer.md), [readback measurement](docs/perf/readback.md) and rustdoc on every public item of the Phase 1 crates (`#![warn(missing_docs)]`), with compilable examples at the entry points.

### Fixed while building the examples

- Shader errors inside an `@if` alternative (several declarations with the same name) pointed at the first alternative; now they point at the right line.
- WESL errors without a span (`cannot find declaration of X`) now have a file and line, from the first occurrence of the identifier outside comments.
- The same shader error in several variants of a kernel was emitted once per variant; now it is emitted once.
- `#[variant]` with an enum defines a `FIELD_VARIANT` flag for **all** variants (only the current one is `true`), so `@if(!FIELD_X)` doesn't depend on how the compositor treats undefined flags.
- `GpuAssets::storage_texture_2d/3d` accept `impl Into<UVec2/UVec3>` (for example, `(1024, 1024)`), and `TextureFormat` is in the prelude.

### Known limitations

- No `RunEvery::FixedHz/OnChange/Manual`, `ComputeSequence`, per-view bindings or indirect dispatch (Phase 2).
- No 1D→2D folding above 65,535 workgroups per axis.
- The (Bevy) readback does not survive a device recover.
- wgsl-analyzer with the generated modules not verified (bead WGSLA).
