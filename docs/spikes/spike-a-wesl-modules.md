# Spike A: WESL modules generated from Rust

Bevy 0.20.1 · Apple M4 Pro / Metal · 2026-11-24

## Questions

1. Can we generate WESL at runtime from Rust (a `Boid` struct + consts), register it, and import it with `import game::boids::Boid;` in a compute shader?
2. Can a generated module declare binding `var`s (`var<storage>`, `var<uniform>`) that the user imports and uses? Does `@group(constants::X)` work inside the generated module? If not, does prefix concatenation work as a fallback?
3. Does re-registering the generated module (with different content) recompile the pipelines that depend on it?
4. Can the same module be written to disk for wgsl-analyzer? What configuration would be needed?

## What was done

- `spikes/spike_a_wesl_modules/src/main.rs`: a Bevy app with 4 compute pipelines. Each one writes 64 `Boid`s into a `ShaderBuffer`, and the result is read back with `Readback::buffer` and checked element by element: `position == (i, MAGIC, scale)`, `velocity == (1,2,3)*i`, `flags == 1 | i<<8`.
- `spikes/spike_a_wesl_modules/assets/shaders/`
  - `a1_types.wesl`: imports only types and consts and declares the bindings locally.
  - `a2_import_vars.wesl`: `import game::bindings::{boids, params};`.
  - `a2b_module_qualified.wesl`: `import game::bindings;` using `bindings::boids[i]`.
  - `a2c_body.wesl`: body for the concatenation fallback.
- The generated modules are `game::boids` (struct + `FLAG_ALIVE` + `MAGIC`) and `game::bindings`, which contains `struct Params` and two `var`s with `@group(constants::PRISM_GROUP)`. `PRISM_GROUP = 1` comes from `ShaderDefVal::UInt` in `ComputePipelineDescriptor.shader_defs`, and the bind group really is set at group 1.
- To run, from `spikes/`: `cargo run -p spike_a_wesl_modules`. The app exits on its own, and the exit code is 1 if anything fails.

Output:

```
PASS A1: readback ok (MAGIC=7, scale=1.5) at frame 6
PASS A2: readback ok (MAGIC=7, scale=2.5) at frame 6
PASS A2b: readback ok (MAGIC=7, scale=3.5) at frame 6
PASS A2c: readback ok (MAGIC=7, scale=4.5) at frame 6
PASS A4: wrote .../target/prism/wesl/game/{boids,bindings}.wesl + wesl.toml
PASS A3: all dependent pipelines recompiled and observed MAGIC=9 after 3 frames
```

## Results

### Q1: generated module, registered and importable ✅ viable

- All it takes is `Assets<Shader>::add(Shader::from_wesl(src, "embedded://game/boids.wesl"))`. Neither `embedded_asset!` nor `EmbeddedAssetRegistry` is needed.
- `Shader::from_wesl` turns an `embedded://a/b.wesl` path into `ShaderImport::Custom("a::b")` (`bevy_shader-0.20.1/src/shader.rs:180-189`). Any other path becomes `ShaderImport::AssetPath("/a/b")`, which corresponds to `PathOrigin::Absolute` and is importable as `import package::a::b::item;`. Diagnostics show it as `package::shaders::h_broken_syntax`. The log confirms: `registered generated modules: Custom("game::boids") / Custom("game::bindings")`.
- In the render world, `PipelineCache::extract_shaders` (`bevy_render-0.20.1/src/render_resource/pipeline_cache.rs:947-990`) calls `ShaderCache::set_shader`, which indexes `module_path_to_asset_id` (`shader_cache.rs:408-428`). The `ShaderResolver` (`shader_cache.rs:479-507`) resolves imports through that map, without touching the disk.
- User shaders loaded from disk (`asset_server.load("shaders/a1_types.wesl")`) import the generated module with no extra configuration. If the import doesn't exist yet, the pipeline stays in `ShaderImportNotYetAvailable` and is rebuilt on its own (`pipeline_cache.rs:911-917`).
- The `Boid { vec3, vec3, u32 }` layout is 32 bytes in WGSL, and `flags` occupies the padding of the second `vec3`. The Rust side is `#[repr(C)] {[f32;3], u32 pad, [f32;3], u32}` and the readback matches byte for byte.

### Q2: binding `var`s imported from a generated module ✅ viable (the fallback works too)

- **A2 and A2b pass.** WESL in 0.20 allows importing `var<storage>` and `var<uniform>` from another module, per item (`import game::bindings::{boids, params}`) or per module (`import game::bindings;` + `bindings::params.count`). In the composed WGSL they show up as `game_bindings_boids` and `game_bindings_params`, with `@group/@binding` already resolved. The name changes through mangling, but the group and slot don't.
- **`@group(constants::PRISM_GROUP)` inside the generated module works.** Bevy builds the virtual `constants` module from **all** `ShaderDefVal::Int/UInt`s: the pipeline's, the root shader's, and those of imported modules (`closure_defs`, `shader_cache.rs:230-281`). The pipeline ones were tested (really group 1). Judging by the code, a generated module can also bring its own defs in `Shader.shader_defs`.
- **Fallback A2c (concatenation), also ✅.** It was done as an *AST merge*: the code parses both generated and user source with `wesl::syntax::TranslationUnit`, merges imports, then declarations, and produces a `Shader::from_wesl(.., "embedded://spike_a/a2c_combined.wesl")`. Two lessons:
  1. A simple textual prefix doesn't work, because **imports must come before any declaration**. That's why the merge is done on the AST.
  2. On the first attempt, the prefix had `import game::boids::Boid;` and the user also imported `Boid`. The result was the error `duplicate declaration of 'Boid'`. **The generated prefix must not have imports**: it uses inline qualified paths (`array<game::boids::Boid>`), which WESL accepts.
  - With `var` imports working, the fallback is only worth keeping as plan B. It also loses the 1:1 line mapping of the user's file.

### Q3: hot reload / re-registration ✅ viable

- `shaders.insert(handle.id(), Shader::from_wesl(new_src, same_path))` emits `AssetEvent::Modified`. From there `extract_shaders` calls `ShaderCache::set_shader`, and `clear()` walks the `dependents` transitively (`shader_cache.rs:356-372`). Each affected pipeline goes back to `Queued` (`pipeline_cache.rs:517-523`).
- **All 4 pipelines** recompiled and started writing `MAGIC=9` **3 frames** after the swap. That includes A2c, which is a 2nd-level dependent (the merge imports `game::boids`). No Prism code was needed for invalidation.
- Caveat: registering a **new** `AssetId` with the same path also works, but produces `warn!("Shader module path ... was registered to a different shader, replacing")` (`shader_cache.rs:411-419`). Prism should reuse the same handle, or a stable `Handle::Uuid` per module.

### Q4: on-disk module for wgsl-analyzer ⚠️ viable, but not verified with the LSP

- The spike writes `target/prism/wesl/game/{boids,bindings}.wesl` and a `wesl.toml` (`edition = "2026_pre"`, `root = "."`), in the format of `wesl-0.6.0/src/toml_cfg.rs:1-30`.
- This is how Bevy itself configures wgsl-analyzer: `[package.metadata.wgsl-analyzer]` in `Cargo.toml`, with `root` and `dependencies.<package>.path`. Examples: `bevy-0.20.1/Cargo.toml:2686-2703` (`root = "assets/shaders"`, `dependencies.bevy_pbr.path = "crates/bevy_pbr"`) and `bevy_pbr-0.20.1/Cargo.toml:38-49` (`dependencies.constants.path = "../../constants"`, a stub of the virtual `constants` module).
- Proposed configuration for the user's game (not tested with the LSP):
  ```toml
  [package.metadata.wgsl-analyzer]
  edition = "2026_pre"
  root = "assets"
  [package.metadata.wgsl-analyzer.dependencies.game]
  path = "target/prism/wesl/game"
  [package.metadata.wgsl-analyzer.dependencies.constants]
  path = "target/prism/wesl/constants"     # Prism generates a stub with the defs in use
  [package.metadata.wgsl-analyzer.dependencies.bevy_prism]
  path = "target/prism/wesl/bevy_prism"
  ```
- `wesl` 0.6 itself does **not** resolve `path` dependencies from `wesl.toml` (`Compiler::create_resolver` only accepts `StaticPackage`, `frontend.rs:357-369`). So resolution via the crate couldn't be validated, and this is left for a manual test with wgsl-analyzer.

## Implications for the proposal

- **§5.1:** confirmed. Use `Shader::from_wesl(src, "embedded://<pkg>/<mod>.wesl")` + `Assets<Shader>`, without the `embedded_asset!` macro. "Registration via `embedded://`" is only the path convention; it doesn't depend on the embedded asset registry. The text can say so explicitly.
- **§5.3:** remove the ⚠️. **Importing `var`s from a module works**, both `import prism_generated::grass::{params, blades}` and `import prism_generated::grass;` + `grass::params`. `@group(constants::MATERIAL_BIND_GROUP)` works inside the generated module. The concatenation fallback is still possible, but it has to be an AST merge with hoisted imports and a prefix without `import`s (inline qualified paths).
  - The §5.3 example (`import prism_generated::grass::material;` + `material::params`) assumes a `material` *submodule*. The tested equivalent is the whole module (`import prism_generated::grass_material;` → `grass_material::params`) or a `prism_generated/grass/material.wesl` file.
- **§10.4 (hot reload):** recompiling dependents is automatic in `ShaderCache`. Prism only needs `Assets<Shader>::insert` on the same id when the Rust layout changes.
- **§5.1, `target/prism/wesl/`:** also write a `wesl.toml` per package and a `constants` stub, and document the `[package.metadata.wgsl-analyzer]` block.

## API notes for the real implementation

- `bevy::shader::{Shader, ShaderImport, ShaderDefVal, ShaderCacheError}`. The useful fields of `Shader` are public (`import_path`, `imports`, `shader_defs`).
- Bevy uses `wesl::CompileOptions { imports: true, condcomp: true, visibility: false, ..Default::default() }`, which leaves `strip: true` and `sourcemap: true` (`shader_cache.rs:223-228`; defaults in `wesl-0.6.0/src/frontend.rs:130-149`). With `visibility: false`, everything is public, so generated modules don't need `public`.
- Mangling (`ManglerKind::Escape`): `game::boids::Boid` becomes `game_boids_Boid`, and `FLAG_ALIVE` becomes `game_boids__1FLAG_ALIVE`. This matters for reflection and for the names naga sees (see spike H).
- Struct readback with bytemuck: `bytemuck::pod_collect_to_vec::<u8, Boid>(&ev.data)` (`ReadbackComplete` `Deref`s to `Vec<u8>`). `to_shader_type()` still requires `encase::ShaderType`.
- `ComputePipelineDescriptor` (bevy_material) has `shader_defs`, `constants: Vec<(Cow<str>, f64)>` (overrides), `entry_point: Option<..>` and `immediate_size`.
- Empty groups: to use group 1 you need `BindGroupLayoutDescriptor::new("empty", &[])` at index 0 and `set_bind_group(0, empty_bg)`. Prism should generate this from reflection.
