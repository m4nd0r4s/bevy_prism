# Spike H: reflection of the composed module + error mapping

Bevy 0.20.1 · wesl 0.6.0 · naga 30.0.2 · Apple M4 Pro / Metal · 2026-11-24

## Questions

1. Can we get naga reflection **after** WESL composition (imports resolved)? That includes bindings, entry points with `@workgroup_size`, `override`s, and struct layouts. Is Bevy's composed module accessible from user code?
2. For a type error in a `.wesl` that imports a generated module, what does Bevy report, and does it point to the original file and line? Does wesl 0.6 have source maps? How can Prism map the errors?
3. Can we detect a Rust↔shader mismatch, such as a 12-byte `Vec3` against the 16-byte stride of `array<vec3<f32>>`?

## What was done

- `spikes/spike_h_reflection/src/main.rs` has 4 parts:
  1. Composes `assets/shaders/h_user.wesl` with **Bevy's own resolver** (`bevy::shader::ShaderResolver`, public) and the **same** `wesl::CompileOptions` as `ShaderCache::get`. The generated modules `game::boids` and `game::bindings` (same as spike A's) are registered as `Shader::from_wesl(.., "embedded://game/*.wesl")`. It then goes through `naga::front::wgsl::parse_str`, `Validator::validate`, and `proc::Layouter`, and prints the reflection table.
  2. Compares naga strides with Rust's `size_of`.
  3. Composes 4 broken shaders and shows naga's error on the composed WGSL and Prism's remapping to the original `.wesl`.
  4. Runs the same broken shaders, plus one with a nonexistent module, through a real Bevy `PipelineCache` and prints the `CachedPipelineState::Err(ShaderCacheError)`.
- Shaders in `assets/shaders/`: `h_user.wesl`, `h_broken_type.wesl`, `h_broken_ident.wesl`, `h_broken_import.wesl`, `h_broken_syntax.wesl`, and `h_broken_module.wesl`.
- To run, from `spikes/`: `cargo run -p spike_h_reflection`. Direct dependencies: `wesl = 0.6.0 (naga-ext)` and `naga = 30.0.2 (wgsl-in)`. These are the same ones Bevy already compiles, so there was no rebuild.

## Results

### Q1: reflection of the composed module ✅ viable (composing it ourselves with Bevy's resolver)

**Bevy doesn't expose the composed module.** In `ShaderCache::get` (`bevy_shader-0.20.1/src/shader_cache.rs:289-330`), the result of `wesl::compile` becomes a `String` (`ShaderCacheSource::Wgsl`) and goes straight into `load_module`. That in turn calls `create_shader_module` (`bevy_render-0.20.1/src/render_resource/pipeline_cache.rs:133-181`) and keeps only the `WgpuShaderModule`. There is no accessible `naga::Module` or composed source; `ShaderCache` sits behind a private `Mutex` in `PipelineCache`.

**But everything needed to reproduce the composition is public:**
- `bevy::shader::ShaderResolver::new(&HashMap<ModulePath, AssetId<Shader>>, &HashMap<AssetId<Shader>, Shader>, constants_src)`;
- `Shader.import_path`;
- the options `{imports: true, condcomp: true, visibility: false, ..Default}`;
- the `constants` source, which is just `const NAME = value;\n` per `ShaderDefVal::Int/UInt` (`shader_cache.rs:249-281`).

The only private function is `wesl_module_path`, 15 lines long, and it was replicated. With the same `shader_defs`, the WGSL Prism composes is **byte for byte what Bevy sends to wgpu**. This is confirmed by comparing the error messages of Part 3 with those of Part 4: same lines and columns (`wgsl:9:5`, `wgsl:5:41`).

Output (summary):

```
naga validation: OK
group binding name                              space         type
0     0       positions                         storage,read  array<vec3<f32>>
0     1       locals                            storage,rw    array<Local>
0     2       tex                               handle        texture_storage_2d<rgba8unorm,write>
1     1       game_bindings_params              uniform       game_bindings_Params
1     0       game_bindings_boids               storage,rw    array<game_boids_Boid>
entry points:
  Compute simulate @workgroup_size[64, 1, 1]
  Compute clear @workgroup_size[8, 8, 1]
overrides:
  WG_SCALE : f32 (id None, has_default=true)
structs (naga Layouter):
  struct Local size=48 align=16       +0 a f32 | +16 b vec3<f32> | +32 c vec2<f32>
  struct game_bindings_Params size=16 align=4
  struct game_boids_Boid size=32 align=16   +0 position | +16 velocity | +28 flags
sourcemap (mangled -> origin):
  game_bindings_boids -> game::bindings::boids (Some("embedded://game/bindings.wesl"))
  game_boids_Boid -> game::boids::Boid (Some("embedded://game/boids.wesl"))
```

Important observations:
- **`strip: true` (Bevy's default) removes whatever isn't reachable from the entry points.** `override USE_FAST: bool` was declared in `h_user.wesl`, but it's unused and **doesn't appear** in the composed module. The same goes for unused bindings. Prism's reflection therefore shows what the pipeline actually uses, which is the right thing for generating the `BindGroupLayoutDescriptor`. But the "binding declared in Rust and not used in the shader" validation has to treat absence as a warning, not an error.
- Names coming from other modules arrive **mangled** (`game_bindings_boids`). wesl's sourcemap (`CompileResult.sourcemap`, `SourceMap::item(mangled)`) returns `(ModulePath, name)`, and with that the reflection shows `game::bindings::boids`.
- The reflection depends on the variant's `shader_defs`, because of `@if` and `constants::`. The cache has to be keyed by `(shader, defs)`, as `ShaderCache` itself does.

### Q2: error mapping ⚠️ viable with Prism's own mapping

What Bevy reports depends on the phase of the error:

| Error | Phase | `ShaderCacheError` | Points to the original `.wesl`? |
|---|---|---|---|
| syntax (`h_broken_syntax.wesl`) | WESL parser | `ProcessShaderError` | ✅ `--> shaders/h_broken_syntax.wesl:8:5` |
| nonexistent item (`import game::boids::{Bpid}`) | WESL resolution | `ProcessShaderError` | ⚠️ `module 'game::boids' has no declaration 'Bpid'`, `note: in unknown module`, no line |
| type (`b.flags = MAGIC;` f32→u32) | naga, inside wgpu | `CreateShaderModule` | ❌ `Shader '' parsing error ... ┌─ wgsl:9:5` with `game_boids_MAGIC` |
| nonexistent identifier | naga | `CreateShaderModule` | ❌ `┌─ wgsl:5:41` (Bevy's WESL doesn't validate names; `validate` requires the `eval` feature) |
| nonexistent module (`import game::nope::Thing`) | resolver | `ShaderImportNotYetAvailable` | ⚠️ only a `WARN ... unresolved import`, and the pipeline **stays pending forever** (state after 250 frames: `Err(ShaderImportNotYetAvailable)`) |

Bevy's real output for the type error (`error!` at `pipeline_cache.rs:930-932`):
```
failed to create shader module: Validation Error
  In Device::create_shader_module
Shader '' parsing error: automatic conversions cannot convert elements of `f32` to `u32`
  ┌─ wgsl:9:5
9 │     b.flags = game_boids_MAGIC;
```
Line 9 is from the **composed** WGSL. In the original file it's line 11. The module label is `None` (`pipeline_cache.rs:147-150`), which is why `Shader ''` shows up.

**wesl 0.6 source maps:** they exist, but only at the **declaration** level. `BasicSourceMap` stores `mangled name → SourceMapEntry { path, name, span: Option<Span> }` and each module's source. The `span` is always `None` (`wesl-0.6.0/src/sourcemap.rs:33-37, 186-198`). The output WGSL is **re-printed** from the AST (`CompileResult: Display`), so there is no offset correspondence. The sourcemap is used by wesl itself for its own errors (`Diagnostic::with_sourcemap`, `error.rs:304`), but naga's errors happen later, inside wgpu, and don't go through it.

**Prism's mapping (implemented in `prism_map`, working):**
1. Take naga's span in the composed WGSL (`ParseError::labels()` / `location()`; for validation errors, `WithSpan::spans()`).
2. Parse the composed WGSL with `wesl::syntax::TranslationUnit`. The `GlobalDeclarationNode` nodes are `Spanned`, so you can find the global declaration that contains the span.
3. Query `sourcemap.item(name)` to get `(module, original name)`. If there's no entry, the declaration is from the main module, which isn't mangled.
4. Parse the original source (`sourcemap.source(module)`), find the same declaration and, inside it, the line whose tokenized text, with names demangled via the sourcemap and comments removed, equals the composed line. The column is adjusted for indentation.

Result:
```
naga location in COMPOSED source: line 9 col 5
PRISM MAPPED -> shaders/h_broken_type.wesl:11:5 (decl `main` in `package::shaders::h_broken_type`; line: `b.flags = MAGIC; ...`)
naga location in COMPOSED source: line 5 col 41
PRISM MAPPED -> shaders/h_broken_ident.wesl:9:41 (decl `main` ...)
```
Both cases were mapped to the correct line and column of the original file. It's a heuristic: it fails if the original line is re-formatted by the printer, for example an expression split across several lines or an `@if` inside the function. In that case it falls back to the declaration level (`file:decl_line`), which is already much better than `wgsl:9`.

How Prism gets the error: `PipelineCache::get_compute_pipeline_state(id)` / `get_render_pipeline_state(id)` return `&CachedPipelineState::Err(ShaderCacheError)` (public). The raw error text comes from there. Then Prism recomposes with its own composer, validates with naga, and maps. Or else it validates **before** handing off to Bevy, which is better because it avoids Bevy's `error!` with wrong lines.

### Q3: Rust↔shader mismatch ✅ viable

```
MISMATCH: binding `positions`: shader `array<vec3<f32>>` stride=16 (elem size 12, align 16) vs Rust GpuBuffer<Vec3> size_of=12
MISMATCH: binding `locals`: shader `array<Local>` stride=48 (elem size 48, align 16) vs Rust GpuBuffer<RustLocal{f32,[f32;3],[f32;2]}> size_of=24
```
The stride comes from `TypeInner::Array { stride, .. }`, and the size and alignment from `naga::proc::Layouter` (`layouter.update(module.to_ctx())`, `layouter[ty].size/.alignment`). Member offsets come from `StructMember::offset`. This covers §5.5's example error (12 vs 16 bytes per element).

## Implications for the proposal

- **§5.2 (Reflection):** `ShaderReflection` has to come from Prism's **own composition**. Bevy doesn't expose the composed module. That composition uses `bevy::shader::ShaderResolver` over a mirror of `Assets<Shader>` (Prism watches `AssetEvent<Shader>`) and the same `CompileOptions`, and produces the same WGSL as Bevy. The cache is keyed by `(shader, shader_defs)`. Document that `strip` removes unused items: unreachable overrides and bindings don't appear. Names from other modules are demangled via the sourcemap.
- **§5.5 (Errors):** resolve the ⚠️. wesl 0.6 does **not** have a position source map, only a declaration one. Syntax and resolution errors already point to the original file via wesl. Type and name errors, which come from naga, point to the composed WGSL. Prism needs its **own mapping** (declaration via the sourcemap plus line alignment), and that is demonstrated here. Recommendation: Prism validates with naga *before* Bevy (in `prism_shader`), emits the mapped `ShaderError` and, if possible, doesn't hand the `PipelineCache` a variant known to be broken, so the previous pipeline stays active.
- New point for §5.5: **importing a nonexistent module doesn't fail**. The pipeline stays in `ShaderImportNotYetAvailable` forever, with a `WARN`. Prism should detect it (its own composer returns `ResolveError::ModuleNotFound`) and report it as an error when the module isn't one Prism is still going to generate.
- **§5.1/§5.5 (Rust↔shader validation):** viable with naga's reflection alone (stride, size, alignment, offsets). No custom parser is needed.

## API notes for the real implementation

- Composition: `wesl::compile(&ModulePath, &CompileOptions, &impl wesl::Resolver) -> Result<CompileResult, wesl::Error>`. `CompileResult` has `syntax`, `modules`, `sourcemap: Option<BasicSourceMap>`, and `used_items`. `to_string()` produces the WGSL.
- wesl errors: `e.diagnostic()` → `Diagnostic { detail: Detail { module_path, display_name, declaration, span } }`, and `render_plain()` gives the text Bevy logs.
- naga 30: `naga::front::wgsl::parse_str`, `ParseError::{labels(), location(src), emit_to_string_with_path}`, `naga::valid::Validator::new(ValidationFlags::all(), Capabilities::all())`, `naga::proc::Layouter`, `naga::common::wgsl::TypeContext` (for `module.types.type_to_string(h)`), `GlobalVariable { binding: Option<ResourceBinding>, space: AddressSpace::Storage { access } | Uniform | Handle }`, `EntryPoint { workgroup_size, workgroup_size_overrides }`, `module.overrides`.
- Use `Capabilities` matching the device's (`RenderDevice::features()`), not `all()`, so that Prism's validation rejects what the device rejects.
- Bevy only creates the module with `create_shader_module` (unchecked) when `ValidateShader::Disabled`. Even so, wgpu's naga parses and validates, which is why the errors show up.
- Name mapping: `ManglerKind::Escape`. The sourcemap resolves both directions; there's no need to reimplement the mangler.
