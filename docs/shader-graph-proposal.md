# Proposal: the shader graph (Phase 6, v0.7.0)

> Status: **proposal**, waiting for the author's decision (2026-12-05). Baseline: Prism 0.6.0 (tagged; main at 0fd77eb), Bevy 0.20.1. Epic prism-c9z and its eleven children (c9z.1 to c9z.11) are the starting point; this text refines them and adds what reading the code showed they were missing (§5).
> What is not marked as built is a proposal. API names, RON keys and file names may change in the design note of the session that implements them (each session appends a "Deviations (Gn)" section to this file, as the VFX proposal does).
> Session G0 ("Spikes", prism-c9z.12) is done and changed a few paragraphs: see [Deviations (G0)](#deviations-g0) at the end and [`spikes/shader-graph.md`](spikes/shader-graph.md). Session G1 ("Format and compiler", prism-c9z.13) is done too: the format, the compiler for `surface()` and `vertex()`, the loaders and `graph:` are implemented ([Deviations (G1)](#deviations-g1), [guide](guide/shader-graph.md)); Session G2 ("Node library", prism-c9z.14) is done as well: the `@node` scanner, `.nodes.ron` sidecars, the `NodeLibrary` resource and the full basic set of §2.4.1 are implemented ([Deviations (G2)](#deviations-g2), [guide](guide/shader-graph.md), [node reference](guide/shader-graph-nodes.md)); Session G3 ("Subgraphs and lighting", prism-c9z.15) is done as well: subgraphs, light models authored as nodes, `Custom` forwarding and shared `Light` graphs are implemented ([Deviations (G3)](#deviations-g3), [guide](guide/shader-graph.md) sections 4 and 5, `graph_toon`, `graph_lights`); and so is Session G4 ("Materials-as-data gaps", prism-c9z.16): every row of §5's table is built except `#[storage]` ([Deviations (G4)](#deviations-g4), `graph_data`); Session G8 ("Targets: post and particles", prism-c9z.20) is done too: `kind: Post` and `kind: Particle` compile for a typed host, with the host check at registration ([Deviations (G8)](#deviations-g8), `graph_post`, `graph_particles`); and Session G9 ("Export, acceptance and milestone", prism-c9z.21) is done: **Convert to code** for every kind, **Publish as node**, the rock acceptance (three checks), `graph_rock`, `graph_water`, the full user guide ([Deviations (G9)](#deviations-g9), [Milestone summary](#milestone-summary)). v0.7.0 is complete; the text above is the design, the "Deviations" sections are what was built.
> Applies [decision D8](decisions.md#d8--when-a-new-derive-is-justified) (the graph has **no derive**), [D3](decisions.md#d3--inspector-ui) (Feathers) and [D6](decisions.md#d6--format-for-materials-as-data) (RON).

## 0. Summary

Prism has the first two steps of its own principle "code first, data second, graph third". Code: `#[derive(SurfaceMaterial)]` plus a WESL `surface()`. Data: `.mat.ron` files, inheritance, save-back and `DynamicSurfaceMaterial` (a material defined only by a file). Tools: the inspector, with a live material preview, and the curve and gradient editors. What it does not have is the third step: a way to build a material, a post effect or a particle module **without writing WESL**, that still ends up as the same WESL, the same pipelines and the same cost.

The proposal is a new asset, **`.pgraph`** (RON), and a **compiler** from a graph to standard, readable WESL for the contracts that already exist. There is no interpreter and no runtime: after compilation everything downstream (the shader gate, hot reload, validation against the generated bindings, the inspector, the pipelines) is what a hand-written `.wesl` already goes through. On top of it:

| Piece | Crate | What it is |
|---|---|---|
| **Model, format and compiler** | `prism_nodes` (exists as an empty stub; stays Bevy-free) | `Graph`, the types, the `.pgraph` reader and canonical writer, the type checker, the graph-to-WESL compiler, the source map and the diagnostics. A pure function: same graph, same text. |
| **Node library** | annotations in WESL (`/// @node`) and `.nodes.ron` sidecars | Every function of `bevy_prism::*` (108 in the seven `LIBRARY` modules) and of the particle block library (68) becomes a node, and so does any function of the user's own `.wesl`. |
| **Integration** | `prism_asset` (new `graph` module) | Loaders: `.pgraph` as a `Shader` (a typed material points its `shader =` at it) and as a `DynamicSurfaceMaterial` (the graph owns the layout). `graph:` in `.mat.ron`. The node library as a resource. |
| **Editor** | `prism_inspector` (new "Nodes" tab, `widgets::node_canvas`) and `prism_inspector_core` (UI-less edit model and commands) | A node canvas on Feathers and `bevy_ui`: pan, zoom, wires, selection, search, undo, per-node preview, save-back. |

Six principles, all of them already true for the rest of Prism:

1. **A front end for WESL, not a runtime.** A graph compiles to the text an expert would write. If you delete `prism_nodes` from the app, the generated `.wesl` still works.
2. **Code first, data second, graph third.** "Convert to code" (§4.3) exports WESL and the Rust struct, and from then on it is just code. The way is **one-directional**: there is no WESL-to-graph import, and nothing in the design needs one.
3. **Existing contracts only.** The graph writes the hooks of `surface@1`, `post()` and `spawn()`/`update()`; it owns no entry point, so it needs no derive (D8) and no new pipeline.
4. **Readable and deterministic output.** Labels become variable names, single-use arithmetic is inlined, `@if` blocks mirror the static switches. The same graph always gives the same bytes, and moving a node changes no shader.
5. **Pay only for what you use.** Static switches compile out. A closed editor costs nothing. Editing a parameter never rebuilds a pipeline, and node previews share **one** pipeline per graph, however many nodes are visible.
6. **Observable and testable.** Errors name a node and a port (and the line of the node in the `.pgraph`), generated code is checked by text goldens, and the acceptance demo compares the graph's rock with the hand-written one pixel for pixel (§4.5).

### 0.1 Derives and contracts: none new

| Piece | Derive or new contract? | Why |
|---|---|---|
| `.pgraph`, `Graph`, the compiler | No | An asset format and a function. Prism owns no new entry point or pipeline (D8). |
| A typed material driven by a graph | No: `#[material(shader = "materials/rock.pgraph")]` on the existing derive | The `shader` path is loaded as a `Shader`; only the extension is new (§2.9). |
| A material owned by a graph | No: it is a `DynamicSurfaceMaterial` | The layout comes from the graph's properties, through the same `DynamicSurfaceDef` that `.mat.ron` with `shader:` builds today. |
| Nodes from WESL | No | `///` doc comments, which WESL ignores, and a RON sidecar. |
| Post effects and particle modules as targets | No | `post()` and `spawn()`/`update()` are written by code generation instead of by hand (§3.4). |
| Light models | No new `light@N` | The graph selects a model, forwards to a hand-written `light()`, or **authors `light()` and `ambient()` itself** against the existing `light@1` contract (§3.5, revised answer 6). |
| The editor | No | An inspector tab. |

### 0.2 Scope by stage: what is in v0.7.0

| Stage | Targets | In v0.7.0? |
|---|---|---|
| **1. Core** | `surface()` and `vertex()` (with `Varyings`) of the 3D `SurfaceMaterial`; the light model chosen on the output node, **or authored as nodes (`light()` and `ambient()`)**; subgraphs and `Light` graphs shared by several materials; the node library, including the extended basic set of §2.4.1; the editor; per-node and material preview; Convert to code; the rock | **Yes** (sessions G0 to G7 and G9) |
| **2. Typed-host targets** | `post()` of `PostProcessMaterial`; `spawn()` and `update()` of `ParticleModule`. Typed host only: neither contract has a dynamic form, so the Rust type owns the layout and the graph only writes the hooks | **Yes**, session G8, and the **first cut** if the schedule tightens (like Phase 5's R9) |
| **3. Later in v0.7.x** | `surface2d()` and `sprite()` (same machinery, other input structs); light graphs for the `light@1.x` changes once prism-0cz.49 and prism-0cz.37 are decided | No |
| **Out** | `Kernel` (compute graphs: they need buffers, loops and atomics, which are a different design), mesh shaders, UI materials, sky | No. Compute graphs are a v0.8.0 candidate |

The graph is an **expression DAG**: straight-line code plus static (`@if`) switches and `select`. It has no loops and no dynamic branches; loops live inside WESL nodes (`fbm3`, `worley2`), and an `Expression` node (§2.4) is the escape hatch.

## 1. What exists, and what is missing

| Area | Today (0.6.0) | Missing |
|---|---|---|
| Authoring a material | A Rust struct and a WESL `surface()`; `.mat.ron` values; `DynamicSurfaceMaterial` for a material with no Rust type | Visual authoring; a way to make the **layout** (params, textures, variants) from something other than Rust or a hand-written `.mat.ron` |
| Dynamic layout | `DynamicSurfaceDef`: `f32`/`u32`/`i32`, vectors, color, `Mat4` params, `texture_2d`, `bool`/`U32`/`I32` variants. Root keys `shader model blend cull reads_scene_color prepass shadows oit depth_bias params textures variants ui` | `#[instance]`, `globals(..)`, cube/3D textures, enum variants, `features(..)`, `double_sided`, `fog` (§5) |
| WESL library | 108 functions in the seven `LIBRARY` modules (`math`, `random`, `color`, `noise`, `sdf`, `uv`, `scene::math`), the `bevy_prism::scene` and `light_std` functions, and 68 particle blocks | Metadata for tools: category, ports, ranges, stage |
| Shader errors | `ShaderDiagnostic` with the file and line of the original `.wesl`; the gate keeps the last good source | A mapping from generated text to a node and a port |
| Hot reload | The gate validates a changed `Shader` and rolls back; a layout change makes a new definition | `.pgraph` is not a shader source |
| Inspector | Materials panel with a preview sphere (`PREVIEW_LAYER` = 30, a `ViewportNode`), save-back, error overlay; curve and gradient editors with `widgets::editing::History` and `EditorClipboard`; `widgets::graph_view`, a read-only DAG with pan and zoom, written as "the basis of the Phase 6 editor" | An editable canvas, wires, node widgets, search, per-node preview |
| Tests | `Tolerance::Exact` goldens, including the dynamic rock against the typed one (`prism_asset/tests`), `PRISM_UPDATE_GOLDEN=1` | Text goldens for generated code |
| Particles and post | `spawn()`/`update()` with a schema (`ParticleModule::fields()`, `LayoutDesc::attributes()`); `post()` with `PostInput` and `bevy_prism::scene` | A graph for either |

## 2. The graph: model and `.pgraph`

### 2.1 Concepts

| Concept | Meaning |
|---|---|
| **Graph** | One `.pgraph` file: a `kind` (the contract it targets), settings, properties, nodes, comments and groups. |
| **Node** | An operation with named input and output ports. It has a stable `id` (a short string), an `op`, input wires or constants, an optional `label` and a canvas position. |
| **Port** | Named, typed (§2.2). Inputs and outputs are addressed by name (`From("pos")`, `From("tint", "rgb")`), never by index, so adding a port never reshuffles the file. |
| **Property** | A value the material exposes: a param, a texture, a variant, a per-instance value or a global (§2.3). A `Property` node reads one. |
| **Output node** | The entry point: `SurfaceOutput` has one input per `Surface` field, `VertexOutput` the `VertexOut` ones (§3.4). An unconnected output keeps the default (`default_surface()`, `default_vertex()`). |
| **Subgraph** | A graph of kind `Subgraph` used by other graphs as a node. It compiles to a WESL function (§3.3). |
| **Host** | Who owns the layout: the graph itself (`host: None`, a dynamic material) or a Rust type (`host: Some("rock")`). |

### 2.2 Types and conversions

The graph uses WGSL's types, so a wire is always a WGSL expression:

| Type | Notes |
|---|---|
| `Bool`, `I32`, `U32`, `F32` | `f16` is not supported in v0.7.0 |
| `Vec2`, `Vec3`, `Vec4` of `F32`; `Vec2`, `Vec3`, `Vec4` of `I32`, `U32`, `Bool` | `Color` is a `Vec4` property with `ui: Color`, in **linear** space (the editor shows an sRGB swatch, as the Materials panel does) |
| `Mat2`, `Mat3`, `Mat4` of `F32` | square only |
| `Texture2d`, `Texture3d`, `TextureCube`, `Texture2dArray` | One port that **bundles the texture and its sampler**. A WESL function that takes `(t: texture_2d<f32>, s: sampler, ..)`, like `triplanar_sample`, gets one port named after the texture. It lowers to `prop::albedo, prop::albedo_sampler` |
| Struct returns (`ShapeSample`, `WetGradeOut`) | A node that returns a struct has **one output port per member**. Struct inputs are not supported in v0.7.0 (the scanner skips such a function with a note) |

Implicit conversions, the same everywhere (the editor draws a small badge on a converted wire):

| From | To | Allowed | Emitted as |
|---|---|---|---|
| `F32` | `VecN<F32>` | yes (splat) | `vec3<f32>(x)`, or the operator form (`v * x`) |
| `VecN` | `VecM`, `M < N` | yes (truncate), with a badge | `.xy`, `.xyz` (`.rgb` on a color) |
| `VecM` | `VecN`, `M < N` | **no**: use `Combine` (the padding is a choice) | error with a `help:` |
| `I32`, `U32` | `F32` (and vectors) | yes | `f32(x)`, `vec3<f32>(v)` |
| `F32` | `I32`, `U32` | **no**: `ToInt`, `Floor` or `Round` say what you mean | error |
| `Bool` | numeric | **no**: `Select` | error |
| `I32` | `U32` and back | **no**: `Cast` | error |
| Textures | | exact match of the dimension | error |

**Polymorphic nodes** (`Add`, `Mul`, `Mix`, `Clamp`, `Smoothstep`, ..., declared over `T` in `F32, Vec2, Vec3, Vec4`) resolve `T` from their connected inputs: a scalar splats up to the widest vector, and two different vector widths are an error (truncate one on purpose). Truncation is never inserted between polymorphic inputs; only into a port with a fixed type (`n: vec3<f32>` fed by a `Vec4`).

### 2.3 Properties

A property is declared once, in the graph (or comes from the host, when there is one), and each kind is exactly one attribute of the shared field vocabulary (`prism_macros::fields`), so a graph material and a typed one have the same bindings:

| Property | Typed host equivalent | `.mat.ron` section | Access in the generated WESL | Dynamic today? |
|---|---|---|---|---|
| `Param(name, ty, default, ui)` | `#[param]` (`ui: Range(a, b)` is `range = a..=b`) | `params` | `<name>::params.<field>` | yes |
| `Texture(name, dim, optional)` | `#[texture]`, `Option<Handle<Image>>` when `optional` | `textures` | `<name>::<tex>` and `<name>::<tex>_sampler`; `HAS_<TEX>` | `D2` only |
| `Variant(name, ty, default)` | `#[variant]` (`bool`, `u32`, enum) | `variants` | `@if(NAME)` | `Bool`, `U32`, `I32` |
| `Instance(name, ty, default)` | `#[instance]` | (defaults only) | `<name>::instance_at(in.tag).<field>` | **no** (§5) |
| `Global(name)` | `globals(T)` | | `import bevy_prism::globals::<t>::<t>` | **no** (§5) |

The default layout is the declaration order, and **unused properties stay in the layout**, so a material file does not change meaning when a node is deleted. A `Color` property exposes the ports `rgb`, `a` and `rgba` (`From("tint", "rgb")` emits `params.tint.rgb`).

### 2.4 Nodes

| Group | `op` | Notes |
|---|---|---|
| Sources | `Input("world_position")`, `Property("scale")`, `Const(..)` | `Input` names a field of `SurfaceInput` (or `VertexInput` in a vertex chain); the editor offers only those of the contract. `Const` uses `.mat.ron`'s literal grammar (`prism_asset::value::Lit`: `2.0` is `f32`, `(0.0, 1.0, 0.0)` a `vec3`, `I32(4)`, `U32(8)`, `true`) |
| Math intrinsics | `Add Sub Mul Div Mod Neg Abs Sign Floor Ceil Round Fract Min Max Clamp Saturate Mix Step Smoothstep Pow Sqrt Exp Log Sin Cos Tan Atan2 Dot Cross Normalize Length Distance Reflect Refract` | Port names are WGSL's (`Smoothstep(e0, e1, x)`, `Mix(a, b, t)`); emitted as operators or builtins, not as calls |
| Shaping | `Swizzle("rgb")`, `Combine`, `Split`, `Cast`, `ToInt`, `Select`, `Compare(Lt)` | |
| Textures | `SampleTexture2d(tex, uv)`, `SampleTexture2dLevel`, `SampleTextureCube`, `SampleTexture3d` | `textureSample` is fragment-only; the `Level` forms work in any stage |
| Static | `StaticSwitch(cond)`, `Varying` | `cond` is a `@if` expression over the variants, `HAS_<TEX>` and the stable defs of the contract (`PRISM_FORWARD`, `PRISM_PREPASS`, `PRISM_DEFERRED`, `PRISM_OIT`, `PRISM_GPU_INSTANCES`), with `!`, `&&` and `\|\|`. An enum variant gives an `N`-way `StaticSwitchEnum` |
| Structure | `Reroute`, `Subgraph("materials/lib/wet_grade.pgraph")`, `SubInput`, `SubOutput` | `Reroute` emits no code |
| Library | `Call("bevy_prism::noise::fbm3")` | One node per annotated WESL function (§3.2) |
| Escape hatch | `Expression(code, ty)` | One WESL expression over inputs named `a`, `b`, `c`, `d`; it is pasted as written, and its errors map to the node. Marked "opaque" in the editor |
| Lighting | `LightInput("L")`, `AmbientInput("N")`, `SurfaceValue("base_color")`, `StandardLight`, `StandardAmbient`, and the `light_std` and BRDF functions as `Call`s | Only in the light and ambient chains (§3.5) |
| Outputs | `SurfaceOutput`, `VertexOutput`, `LightOutput`, `AmbientOutput`, `PostOutput`, `SpawnOutput`, `UpdateOutput` | Which exist depends on `kind` and `settings.model` (§3.4, §3.5) |

#### 2.4.1 The basic set: combining values and math

A graph editor lives or dies on its basic nodes, so v0.7.0 ships a **complete basic set**, not only the WGSL builtins. Each is either a compiler intrinsic (emitted as an operator or a builtin, no call) or a library function with `@node`; which one is an implementation detail the user does not see. The coverage test of §3.2 covers both.

| Group | Nodes | Source |
|---|---|---|
| Arithmetic | `Add`, `Sub`, `Mul` (scalars, vectors, **and matrix × vector, matrix × matrix**), `Div`, `Mod`, `Neg`, `OneMinus`, `Reciprocal`, `Fma`, `Abs`, `Sign`, `Min`, `Max`, `Clamp`, `Saturate` | intrinsics |
| Rounding | `Floor`, `Ceil`, `Round`, `Trunc`, `Fract`, `Step`, `Posterize(steps)` | intrinsics; `Posterize` in `bevy_prism::math` |
| Interpolation and ranges | `Mix` (lerp), `InverseLerp`, `Remap(in_min, in_max, out_min, out_max)`, `Remap01`, `Smoothstep`, `Smootherstep` | intrinsics and the existing `math::{remap, remap01, inverse_lerp, smootherstep}` |
| Powers and logs | `Pow`, `Sqrt`, `InverseSqrt`, `Exp`, `Exp2`, `Log`, `Log2` | intrinsics |
| Trigonometry | `Sin`, `Cos`, `Tan`, `Asin`, `Acos`, `Atan`, `Atan2`, `Sinh`, `Cosh`, `Tanh`, `Degrees`, `Radians` | intrinsics |
| Vectors | `Dot`, `Cross`, `Length`, `LengthSquared`, `Distance`, `Normalize`, `Reflect`, `Refract`, `FaceForward`, `Project` (a onto b) | intrinsics; `Project` and `LengthSquared` in `math` |
| Matrices | `Transpose`, `Determinant`, `Inverse3` (library), `MakeMatrix` (from columns), `SplitMatrix` (to columns) | intrinsics and `math` |
| Combining and splitting | `Combine` (any components into a `vec2`–`vec4`), `Split` (to components), `Append` (`vec2` + `f32` into `vec3`, ...), `Swizzle("zyx")` (any mask, repeats allowed), `Cast`, `ToInt`, `Bitcast` | intrinsics |
| Logic and choice | `Compare(Lt \| Le \| Eq \| Ne \| Ge \| Gt)`, `And`, `Or`, `Not`, `Any`, `All`, `Select` (`select(f, t, cond)`, per component for vectors) | intrinsics |
| Constants | `Const`, `Pi`, `Tau`, `E`, `Golden`, `Color` (an sRGB swatch, stored linear) | intrinsics |
| Rotation and space | `Rotate2D`, `RotateAxis`, `RotateX/Y/Z`, `Transform(from, to)` over object, world, view, clip and tangent space (positions, directions and normals) | `math::{rotate2, rotate_x, ...}`; `Transform` as an intrinsic over the contract's matrices |
| Derivatives (fragment only) | `Ddx`, `Ddy`, `Fwidth` (`dpdx`, `dpdy`, `fwidth`) | intrinsics |
| Time and view | `Time`, `SinTime`, `DeltaTime`, `ViewDirection`, `CameraPosition`, `ScreenPosition`, `Fresnel(power)` (Schlick, `pow(1 - dot(N, V), p)`) | intrinsics over the contract's globals; `Fresnel` is also `light_std::fresnel_schlick` |
| Color | `Luminance`, `RgbToHsv`, `HsvToRgb`, `SrgbToLinear`, `LinearToSrgb`, `OklabMix` (perceptual blend), `Blackbody`, `Blend(mode)` (multiply, screen, overlay, soft light, add, subtract, difference, darken, lighten) | `bevy_prism::color` plus a new `color::blend_*` family |
| Normals | `NormalBlend(Rnm \| Whiteout)`, `NormalStrength`, `NormalFromHeight` (derivatives), `UnpackNormal` | new `bevy_prism::uv` functions plus `triplanar_whiteout` |
| UV | `TilingOffset`, `RotateUv`, `Polar`, `Flipbook`, `ParallaxOffset`, `Triplanar` | existing `bevy_prism::uv` |

Everything else that already exists in the libraries (noise, SDF, random, the scene functions) is a node through `@node` (§3.2), so the palette starts with about 200 nodes.

### 2.5 A complete, annotated sample

`assets/materials/moss_stone.pgraph`: a stone that is triplanar-mapped or UV-mapped (a variant), with moss grown by noise and the up direction. It needs nothing that dynamic materials lack today.

```ron
// Canonical form: nodes sorted by id, one node per line (wrapped here for the page). The editor writes this; a hand edit is welcome.
Graph(
    version: 1,                                    // the format (§2.8)
    kind: Surface,                                 // Surface | Post | Particle | Subgraph(..)
    contract: "surface@1",                         // pins the compile target (§2.8)
    name: "moss_stone",                            // prism_generated::moss_stone (host: None)
    host: None,                                    // Some("rock") = a Rust type owns the layout
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [                                  // the layout, in declaration order
        Param(name: "tint",        ty: Color, default: Rgba(0.62, 0.58, 0.52, 1.0)),
        Param(name: "moss_tint",   ty: Color, default: Rgba(0.18, 0.32, 0.08, 1.0)),
        Param(name: "scale",       ty: F32,   default: 0.5, ui: Range(0.05, 4.0)),
        Param(name: "moss_amount", ty: F32,   default: 0.6, ui: Range(0.0, 1.0)),
        Texture(name: "albedo", dim: D2),
        Variant(name: "triplanar", ty: Bool, default: true),
    ],
    nodes: [
        (id: "albedo",  op: Property("albedo"), at: (0, 320)),
        (id: "amount",  op: Property("moss_amount"), at: (560, 640)),
        (id: "base",    op: Mul, in: (a: From("rgb"), b: From("tint", "rgb")), at: (900, 100)),    // vec3 * vec3
        (id: "breakup", op: Call("bevy_prism::noise::fbm3"), label: "breakup",
            in: (p: From("k"), octaves: Const(I32(4)), lacunarity: Const(2.0), gain: Const(0.5)), at: (400, 400)),
        (id: "col",     op: Mix, in: (a: From("base"), b: From("moss_tint", "rgb"), t: From("moss")), at: (1100, 300)),
        (id: "edge",    op: Smoothstep, in: (e0: Const(0.35), e1: Const(0.7), x: From("g4")), at: (400, 640)),
        (id: "flat",    op: SampleTexture2d, in: (tex: From("albedo"), uv: From("uvs")), at: (400, 200)),
        (id: "g1",      op: Mul, in: (a: From("up"), b: Const(0.85)), at: (560, 480)),
        (id: "g2",      op: Mul, in: (a: From("breakup"), b: Const(0.55)), at: (560, 400)),
        (id: "g3",      op: Add, in: (a: From("g1"), b: From("g2")), at: (700, 440)),
        (id: "g4",      op: Sub, in: (a: From("g3"), b: Const(0.2)), at: (840, 440)),
        (id: "k",       op: Mul, in: (a: From("pos"), b: Const(1.9)), at: (200, 400)),
        (id: "moss",    op: Mul, in: (a: From("edge"), b: From("amount")), label: "moss", at: (760, 640)),
        (id: "moss_tint", op: Property("moss_tint"), at: (900, 260)),
        (id: "nrm",     op: Input("world_normal"), at: (0, 80)),
        (id: "out",     op: SurfaceOutput, in: (base_color: From("col"), roughness: From("rough")), at: (1300, 200)),
        (id: "p",       op: Mul, in: (a: From("pos"), b: From("scale")), at: (200, 20)),
        (id: "pick",    op: StaticSwitch("TRIPLANAR"), label: "albedo", in: (on: From("tri"), off: From("flat")), at: (600, 100)),
        (id: "pos",     op: Input("world_position"), at: (0, 0)),
        (id: "rgb",     op: Swizzle("rgb"), in: (v: From("pick")), at: (760, 100)),
        (id: "rough",   op: Mix, in: (a: Const(0.82), b: Const(0.95), t: From("moss")), at: (1100, 420)),
        (id: "scale",   op: Property("scale"), at: (0, 240)),
        (id: "tint",    op: Property("tint"), at: (760, 180)),
        (id: "tri",     op: Call("bevy_prism::uv::triplanar_sample"),                    // texture + sampler = one port `t`
            in: (t: From("albedo"), p: From("p"), n: From("nrm"), sharpness: Const(4.0)), at: (400, 20)),
        (id: "up",      op: Dot, label: "up", in: (a: From("nrm"), b: Const((0.0, 1.0, 0.0))), at: (400, 520)),
        (id: "uv",      op: Input("uv"), at: (0, 160)),
        (id: "uvs",     op: Mul, in: (a: From("uv"), b: From("scale")), at: (200, 200)),
    ],
    groups:   [(title: "Albedo", nodes: ["albedo", "flat", "p", "pick", "rgb", "tri", "uvs"], color: Hex("#5b8def"))],
    comments: [(text: "Triplanar for rocks, mesh UV for ground", at: (180, -40), size: (520, 40))],
)
```

`label` gives the variable its name (and the node its title); `at` is canvas position and never reaches the compiler. A node with an unconnected input uses the port's declared default.

### 2.6 What it compiles to

Compiled as a dynamic material (the module is `prism_generated::moss_stone`). This is the exact text, checked by a golden (§4.5):

```wesl
// Generated from materials/moss_stone.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::uv::triplanar_sample;
import bevy_prism::noise::fbm3;
import prism_generated::moss_stone;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    var albedo: vec4<f32>;
@if(TRIPLANAR) {
    albedo = triplanar_sample(moss_stone::albedo, moss_stone::albedo_sampler, in.world_position * moss_stone::params.scale, in.world_normal, 4.0);
}
@if(!TRIPLANAR) {
    albedo = textureSample(moss_stone::albedo, moss_stone::albedo_sampler, in.uv * moss_stone::params.scale);
}
    let breakup = fbm3(in.world_position * 1.9, 4, 2.0, 0.5);
    let up = dot(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let moss = smoothstep(0.35, 0.7, up * 0.85 + breakup * 0.55 - 0.2) * moss_stone::params.moss_amount;
    s.base_color = mix(albedo.rgb * moss_stone::params.tint.rgb, moss_stone::params.moss_tint.rgb, moss);
    s.roughness = mix(0.82, 0.95, moss);
    return s;
}
```

This is `rock.wesl`'s style on purpose: the nodes of each branch (`p`, `tri`, `uvs`, `flat`) sit inside their own `@if`, `var` plus two `@if` blocks is what the hand-written rock does, labeled nodes are names, single-use arithmetic is inlined, and `s` only gets the fields that are connected.

### 2.7 Comments, groups and reroutes

A `comment` is a sticky note (text, position, size). A `group` is a titled, colored set of node ids; its frame is **derived** from its members, so moving a node never edits the group, and deleting a node removes it from the list. A `Reroute` is a node with one input and one output that emits nothing; double-clicking a wire inserts one. All three are editor state: they do not reach the compiler and a change to them replaces no shader.

### 2.8 Versioning

Three independent numbers, none of them hidden:

- `version`: the **format**. A reader accepts the current and the previous one and migrates in memory (`prism_nodes::migrate`); a newer one is an error that says to update Prism. A canonical write always writes the current one.
- `contract`: the **compile target**, `"surface@1"`. It follows the contract's own stability rules ([`surface-contract.md`](surface-contract.md) §5): a graph pinned to `@1` keeps compiling when `surface@2` exists, because each contract is a target descriptor inside the compiler.
- Library nodes are referenced by their WESL path (`bevy_prism::noise::fbm3`). When a function is renamed, loses a parameter or changes a type, the node reports `node `breakup`: `bevy_prism::noise::fbm3` has no input `gain` any more` instead of failing in naga. A sidecar entry `renamed_from: "old_name"` migrates a rename automatically.

An unknown field is an error with a "did you mean" and the line, as in `.mat.ron`.

### 2.9 How a graph becomes a material

`.pgraph` is a **shader source**. There are three ways to use one, and they share one compile:

| You write | What loads | Layout from |
|---|---|---|
| `#[material(shader = "materials/rock.pgraph")]` on a Rust type | the `.pgraph` as a `Shader` (a loader for `Shader` on the extension `pgraph`) | the Rust type (`host: Some("rock")`) |
| `asset_server.load::<DynamicSurfaceMaterial>("materials/rock.pgraph")` | the same file as a dynamic material | the graph's `properties` |
| `( graph: "materials/rock.pgraph", params: (moss_amount: 0.9) )` in a `.mat.ron` | an instance of the graph with overrides (inheritance as today) | the graph's `properties` |

Everything else is existing machinery. Bevy picks a loader by the requested asset type first and the extension second (finding B8 of the phase 4 design), so a `Shader` loader and a `DynamicSurfaceMaterial` loader share the extension just like `MatLoader<M>` and `MatFileLoader` share `mat.ron`. The `Shader` is `Shader::from_wesl(text, path)`, which builds its import path from the path without the extension; `prism_material::codegen::user_module_path` learns to strip `.pgraph` as it strips `.wesl` (a one-line change). The dynamic loader only needs the properties, so it **parses** the graph and loads the `Shader` as a dependency instead of compiling twice; a layout change makes a new `DynamicSurfaceDef` the way a changed `.mat.ron` does, and the gate's "retry when another shader of the closure is accepted" covers a node that uses a property the new layout has not registered yet.

In typed-host mode the compiler does not validate property names itself: it emits `rock::params.boost`, and the existing `validate_user_module` reports an undeclared binding as a `ShaderDiagnostic`, which the source map (§3.1) turns back into the node. The editor reads the host's schema from the registry (`SurfaceMaterialRegistry`, `MatFields::mat_schema()`) to fill its palette.

## 3. Compiler, library, targets and lighting

### 3.1 The compiler

A pure function in `prism_nodes`, with no Bevy dependency (so the text goldens of §4.5 run in milliseconds and without a GPU):

```rust
pub fn compile(graph: &Graph, library: &NodeLibrary, opts: &CompileOptions) -> Compiled;

pub struct CompileOptions { pub target: Target, pub mode: Mode /* Live | Export | Preview(nodes) */ }
pub struct Compiled {
    pub wesl: String,                  // the user module
    pub key: u64,                      // hash of `wesl`: an equal key replaces no shader
    pub source_map: SourceMap,         // generated line -> (node, port)
    pub layout: Option<GraphLayout>,   // properties -> DynamicSurfaceDef pieces (None with a host)
    pub requirements: Vec<Requirement>,// e.g. reads(depth), features(clearcoat)
    pub diagnostics: Vec<GraphDiagnostic>,
}
```

The passes, in order, and what each one is for:

1. **Resolve.** Library nodes by WESL path, subgraphs through a `GraphStore` (the asset reads of the loader, so a subgraph is a loader dependency and reloads its users), property names against the layout. A subgraph cycle is reported with its chain, like a `.mat.ron` `parent` cycle.
2. **Structure.** Missing nodes or ports, duplicate ids, wire cycles (reported as the list of nodes on the cycle).
3. **Types.** Infers the polymorphic `T`, inserts the conversions of §2.2 and rejects the rest.
4. **Stages.** Every node has a stage (§3.2). `SurfaceInput` fields and `textureSample` are fragment-only, `VertexInput` fields are vertex-only, and the only wire from the vertex chain to the fragment chain is a `Varying` (at most six, locations 10 to 15, integers `flat`; the `Varyings` struct and the pointer signatures of `surface@1` §1 are generated).
5. **Static conditions.** Each node gets the `@if` conditions it is under. A node is emitted inside a block only if **all** its consumers are inside that block; otherwise it is hoisted. A `StaticSwitch` becomes a `var` assigned in one `@if` block per branch, and **adjacent switches with the same condition share their blocks**.
6. **Schedule.** Post-order depth-first from the output ports, in the **declaration order of the ports** (the order of the `Surface` fields), visiting inputs in the node's declared order. It depends on neither the file order nor the canvas.
7. **Common subexpressions.** Nodes with the same `op` and the same inputs are one node (hash-consing), `Const`s included. Nodes are pure, so this never changes a value. **Dead-node elimination** is the same walk: what the outputs do not reach is not emitted (the editor dims it).
8. **Inlining.** A node used once and made of arithmetic, a swizzle or a property read is inlined into its consumer (with the minimum of parentheses for its precedence); a node used twice, a labeled node and every call node are bound with `let`, and a branch input that is used once is assigned directly.
9. **Emit and format.** Imports (grouped per module, sorted, a function imported once), subgraph functions, then the hooks. Floats are written with `prism_asset::value::write_f32` (the shortest form that reads back, always with a point) and integers explicitly.
10. **Source map.** Each emitted statement remembers the node and port it came from.

**Determinism and readability, as rules** (each is a test):

- No `HashMap` iteration: everything is ordered by declaration or by sorted ids.
- Variable names come from the **label** when there is one, else from the op (`mul`, `fbm3`) plus a counter in schedule order, so renaming an id changes nothing. A name that clashes (with another name, a WESL keyword, or `target`, which WESL reserves) gets a suffix.
- No algebraic simplification, no constant folding beyond writing literals, no reordering of the operands of a commutative op. The expression tree is exactly the graph's; this is what makes the acceptance demo possible (§4.5).
- The header comment names the graph path and the contract, never a date or a version of Prism.
- Position, comments, groups, reroutes and `at:` never enter the text: `key` is the same, no shader asset is replaced, no pipeline is rebuilt (the same idempotence as `GeneratedModules::register`).

**Errors** are `GraphDiagnostic { severity, code, message, node, port, file, line, help }`. They are shown in the editor as a badge on the node (and on the port), in a "Problems" list in the Nodes tab, and **also raised as `ShaderError`**, so the Errors panel, the error overlay and "Open ..." (`$PRISM_EDITOR`, which opens the `.pgraph` at the node's line) work unchanged. A WESL error found later by the gate or by `validate_user_module` has a generated `file:line`; the source map turns it into the node and the node into its line in the `.pgraph` (found with the `RawValue` offsets technique of the `.mat.ron` reader):

```
error[graph::type]: `Mul` input `b` takes `f32` or `vec3<f32>`, but is connected to a `Texture2d`
  --> materials/moss_stone.pgraph:11:5 (node `base`, port `b`)
   |
11 |         (id: "base", op: Mul, in: (a: From("rgb"), b: From("albedo")), at: (900, 100)),
   |                                                       ^^^^^^^^^^^^^^
   = help: sample the texture first (`SampleTexture2d`)
```

Codes: `graph::cycle`, `graph::type`, `graph::stage`, `graph::input` (missing or extra), `graph::node` (unknown or changed library node), `graph::property`, `graph::contract`, `graph::subgraph`.

**Hot reload** (the same table as materials):

| Change | What happens | New pipeline? |
|---|---|---|
| a `Param` default (or its value in a `.mat.ron`) | the material is re-prepared | no |
| position of a node, a comment, a group, a reroute | the file changes, the text does not, `key` is equal | no |
| a `Const` or a wire, the label of a node | new text; the gate validates it (invalid: the last good version keeps drawing and the error names the node) | yes, once per variant and pass (as editing a `.wesl` today) |
| a property added, removed or retyped | a new `DynamicSurfaceDef` (new layout), like a `.mat.ron` layout change | yes |
| a subgraph file | its users recompile (loader dependency) | yes |
| a library function of `bevy_prism::*` or a user node | the `@node` scan runs again, the graphs that call it recompile | yes |

To tune a value live without a recompile, "Promote to property" turns a `Const` into a `Param` (the editor action; the layout changes once). In the editor, edits go to the same assets directly and are written to disk by Save or after a debounce; the saved text is remembered (`SavedHashes`) so the watcher's echo is ignored, exactly as `save_material` does.

### 3.2 The node library

**From annotated WESL.** `///` lines are comments, so WESL ignores them. The scanner parses the module with `wgsl-parse` (already a dependency through `wesl`; its declarations carry byte spans, and its lexer drops comments) and pairs each run of `///` lines with the `fn` that follows:

```wesl
/// Fractal Brownian motion: layered noise, `octaves` layers of `lacunarity` and `gain`.
/// @node(category = "Noise", name = "FBM 3D", keywords = "clouds, fractal")
/// @param(octaves, range = 1..8, default = 4)
/// @param(lacunarity, default = 2.0)
/// @param(gain, default = 0.5)
/// @stage(any)
fn fbm3(p: vec3<f32>, octaves: i32, lacunarity: f32, gain: f32) -> f32 { ... }
```

| Annotation | Meaning |
|---|---|
| plain `///` text | the description (tooltip and search) |
| `@node(category, name, keywords, icon, deprecated)` | marks the function as a node. `name` defaults to the function name in title case |
| `@param(port, range = a..b, default = x, ui = "color" \| "hdr" \| "slider", hidden)` | the same vocabulary as `#[param(range, ui)]`; the default is what an unconnected port uses |
| `@out(a, b)` | names the output ports. Default: one port `out`; a struct return gets one per member; `@out(f1, f2)` splits a `vec2` |
| `@stage(any \| fragment \| vertex \| compute)` | where the node may be used. Default `any`; a function that calls `textureSample` or `bevy_prism::scene::*` says `fragment` (an error if it is wrong: naga rejects it, mapped to the node) |
| `@requires(reads = depth \| normal \| motion \| color, feature = clearcoat \| ..)` | what the contract must provide (§3.4); collected into `Compiled::requirements` |

The ports come from the **signature**, so an annotation never repeats a type. `(t: texture_2d<f32>, s: sampler)` becomes one `Texture2d` port, and a function with a struct input is skipped with a note.

**From a sidecar.** For functions Prism does not own (a third-party module), to hide helpers, or to override metadata in bulk, a `.nodes.ron` next to the module (the sidecar wins over the annotation, which wins over the signature):

```ron
// assets/shaders/nodes/terrain.nodes.ron
Nodes(
    module: "package::shaders::nodes::terrain",
    nodes: [
        (fn: "erode_height", category: "Terrain", name: "Erosion", params: (strength: (range: (0.0, 1.0), default: 0.3))),
        (fn: "old_ridge", renamed_from: "ridge"),
    ],
    hide: ["hash_cell", "smooth_min_internal"],
)
```

**Built-in library.** The intrinsics of §2.4 are known to the compiler. Everything else is `Call`:

| Group | Source | Functions today | Notes |
|---|---|---|---|
| Math, Random, Color, Noise, SDF, UV | `bevy_prism::{math, random, color, noise, sdf, uv}` | 102 | `triplanar_sample`, `fbm3`, `worley2` (outputs `f1`, `f2`), `hsv_to_rgb`, `sd_box`, ... |
| Scene | `bevy_prism::scene` and `scene::math` (6) | | `depth_linear` and the rest are `fragment` with `@requires(reads = ..)` |
| Particles | `bevy_prism::particles::{shape, forces, over_life, orient, random, math}` | about 50 | `compute` or `any`. `collide`, `grid` and `view` are `hide` |
| Shading | `bevy_prism::shading::*` | | new helpers `toon_params(bands, size, rim, soft) -> vec4` (and two siblings), which pack `Surface.custom` (§3.5) |

A **coverage test** enumerates every `fn` of the `LIBRARY` modules and the particle library and fails unless it has `@node` (or a sidecar entry) or is in a `hide` list. That is the acceptance of c9z.3 ("all the std functions are available as nodes") as a test, and it is what keeps the metadata from drifting when a function changes.

**User nodes.** `NodeLibrary` (a resource) scans, at startup and on every `AssetEvent<Shader>`, the modules of the library, the folders listed in `NodeLibrarySettings::roots` (default `["nodes", "shaders/nodes", "materials/nodes"]`), and any module a graph imports. A function with `/// @node` in a user's `.wesl` is a node in the palette on the next frame, and the import (`import package::shaders::nodes::terrain::erode_height;`) is added by the compiler (c9z.2's acceptance). Because nodes are plain functions, the same function is callable from hand-written code and from a graph, and a graph can never do anything WESL cannot.

### 3.3 Subgraphs

A subgraph is a `.pgraph` of kind `Subgraph(inputs, outputs)` with `SubInput` and `SubOutput` nodes; it appears in the palette like any node, with its inputs and outputs as ports. It compiles to a WESL **function in the module of the graph that uses it**, so there is no module-graph or cross-file reload to reason about:

```wesl
struct WetGradeOut { base: vec3<f32>, roughness: f32 }

fn wet_grade(base: vec3<f32>, roughness: f32, wet: f32, moss: f32) -> WetGradeOut {
    var o: WetGradeOut;
    o.base = base * mix(1.0, mix(0.4, 0.75, moss), wet);
    o.roughness = mix(roughness, mix(0.1, 0.45, moss), wet);
    return o;
}
```

- One function per distinct subgraph per module, however many times it is used; two outputs make a struct (`<Name>Out`), one output is a plain return.
- **Pure.** A subgraph has no `Property`, `Input` or `Varying` nodes: everything it needs comes in through its inputs (a texture is an input port that lowers to two parameters). That is what lets one subgraph serve two materials with different layouts (c9z.4's acceptance), and what makes it testable on its own. `StaticSwitch` inside one is fine (`@if` works in a function body).
- Its stage is the strictest of its nodes, and a call from the wrong chain is a `graph::stage` error naming the subgraph.
- Recursion is an error with the chain of files.
- **Publish as node** (§4.3) writes a subgraph as an annotated WESL function plus `@node`, which closes the loop with §3.2: a subgraph and a library function are the same thing at different moments of its life.

### 3.4 Targets

A `kind` selects a **target descriptor** inside the compiler: its entry points, the input structs, the output node and the host rules. All of them are the existing contracts.

| `kind` | Entry points written | Output node (ports) | Inputs available | Host | v0.7.0 |
|---|---|---|---|---|---|
| `Surface` | `surface(in: SurfaceInput) -> Surface`, optional `vertex(in: VertexInput) -> VertexOut` (with `Varyings`) | `SurfaceOutput`: one port per `Surface` field (`base_color`, `alpha`, `metallic`, `roughness`, `reflectance`, `normal`, `emissive`, `occlusion`, `custom`, and the feature ports `clearcoat`, `anisotropy`, `transmission`, `subsurface`); `normal_space` is a setting. `VertexOutput`: `world_position`, `world_normal`, `world_tangent`, `uv`, `uv_b`, `color` | `SurfaceInput` (13 fields), `VertexInput` | graph (dynamic) or a typed `SurfaceMaterial` | **yes** |
| `Post` | `post(in: PostInput) -> vec4<f32>` | `PostOutput(color)` | `uv`, `frag_coord`, `size`, `time`, `color`, `sample_source(uv)`, `bevy_prism::scene` | typed `PostProcessMaterial` only (decision P5: no dynamic form) | stage 2 |
| `Particle` | `spawn(in: SpawnInput) -> L` and `update(in: UpdateInput, p: L) -> L` for the host's layout `L` | `SpawnOutput` and `UpdateOutput`: one port per layout attribute (from `LayoutDesc::attributes()`); **unconnected = unchanged** (`in.particle`, `p`) | `SpawnInput`, `UpdateInput`, the module's `#[param]`s, `Curve(name)` and `Gradient(name)` nodes (`<field>(t)`) | typed `ParticleModule` only | stage 2 |
| `Subgraph` | a function | `SubOutput` | its inputs | none | stage 1 |
| `Light` | `light()` and optionally `ambient()`, reusable by several materials | `LightOutput(radiance)`, `AmbientOutput(radiance)` | `LightInput`, `AmbientInput`, `SurfaceValue` fields (§3.5) | none (it is referenced from a material's settings) | **yes** |

Requirements a node declares (`@requires`) and the contract enforces are collected into `Compiled::requirements`. For a dynamic material they set what exists as a flag (`scene::color` sets `reads_scene_color` and warns on `prepass`, as the dynamic loader does today); a connected `clearcoat` port without the feature is a warning that says so, as `s.transmission` without `features(transmission)` is silently ignored today. For a typed `Post` host, the graph's declared `reads` must be covered by the Rust `#[post(reads(..))]`, checked at registration.

### 3.5 Lighting in the graph

`surface()` is only half of a look: `light()` and `ambient()` decide how it is lit, and they live in the same user module ([`surface-contract.md`](surface-contract.md) §7, [`guide/lighting.md`](guide/lighting.md)). The author asked for light models to be **authored as nodes in v0.7.0** (revised answer 6), so all three ways are in:

| What | v0.7.0 |
|---|---|
| **Choose a model** | `settings.model` is `Lit`, `Unlit`, `Toon`, `Foliage` or `Cloth`, written into the definition (dynamic: `model:`; typed host: the derive's attribute decides). The per-fragment parameters travel in `Surface.custom`: the `shading::toon_params(bands, size, rim, soft)` node (and `foliage_params`, `cloth_params`) packs the `vec4` those models read, so a Toon material is a graph with one extra node |
| **Use a hand-written light model** | `settings.model: Custom` plus `light: Wesl("materials/toon_light.wesl")`. The compiler forwards to it with two wrapper functions that have exactly the `light@1` signatures, so `validate_light_functions` and the gate see an ordinary module |
| **Author the light model as nodes** | `settings.model: Graph` and the material's graph gets two more chains, ending in `LightOutput(radiance)` (required) and `AmbientOutput(radiance)` (optional; without it, `light_std::standard_ambient`). Or `settings.model: Graph("materials/lights/painterly.pgraph")` points at a `kind: Light` graph shared by several materials |

**How a light chain works.** It compiles to exactly the `light@1` functions, so the template, the light loop, shadows, clustering and the `area_lights` feature are untouched:

```wesl
fn light(l: LightInput, s: Surface) -> vec3<f32> { /* the LightOutput chain */ }
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> { /* the AmbientOutput chain */ }
```

- **Inputs, without struct ports.** `LightInput("L")`, `("radiance")`, `("shadow")`, `("N")`, `("V")`, `("world_position")`, `("kind")` read the fields of `l`; `AmbientInput("N" | "V" | "world_position" | "diffuse_occlusion" | "specular_occlusion" | "screen_uv")` those of `a`; `SurfaceValue("base_color" | "roughness" | "metallic" | ... | "custom")` reads the `Surface` that `surface()` returned. So §2.2 still needs no struct-typed ports.
- **The building blocks are nodes.** `StandardLight` and `StandardAmbient` (`light_std::standard(l, s)` and `standard_ambient(a, s)`, with `l`, `a` and `s` passed implicitly), and every helper as a `Call`: `light_std::{standard_diffuse, lambert, half_lambert, specular_ggx, fresnel_schlick, bevy_light}` and `shading::brdf::{diffuse_color, f0, d_ggx, v_smith_ggx_correlated, f_schlick, d_charlie, v_neubelt, toon_steps}`, all annotated with `@node(category = "Lighting")` and `@stage(light)`. A toon light is then `Dot(N, L)`, `Posterize`, `Mul(radiance)`, `Mul(shadow)` into `LightOutput`; "standard plus a rim" is `StandardLight` + `Fresnel` into `Add`.
- **Stages.** Two new stages, `light` and `ambient` (fragment-derived: texture samples and the basic set work; derivatives are not allowed because `light()` runs inside the light loop, which is non-uniform control flow). A wire from the surface chain into a light chain is a `graph::stage` error with the help "route it through `SurfaceOutput.custom` and read `SurfaceValue("custom")`", the same way a vertex value must go through a `Varying`. The editor offers this as a one-click fix.
- **Parameters.** Properties work in light chains as in `surface()` (`painterly::params.bands`), because `light()` lives in the same user module. A `kind: Light` graph declares its own properties; a material that uses it gets them merged into its layout (a name clash is an error naming both files).
- **Preview.** The material preview sphere already has a key light, so a light chain previews there for free. A per-node thumbnail inside a light chain uses one fixed directional light and the sphere's normal (the preview mode of §4.2 synthesises `l` and `s`), and the editor adds a "rotate the light" control to the preview.
- **What stays out.** Changing the light loop itself (the sum, the order, `resolve()` after the sum of the lights, prism-0cz.49) and the rect light's representative point (prism-0cz.37) are changes to `light@1.x`, not to the graph. When they land, a graph pinned to `light@1` keeps compiling (the `contract` pin of §2.8), and the new entry points are added to the `Light` target.

## 4. Tools and DX

### 4.1 The editor

**Where it lives.** A new **Nodes** tab in the inspector (the existing "Graph" tab is the GPU dependency DAG, so the name is taken). The tab holds what fits in the 560 px column: the list of graphs, the properties and defaults of the selected graph, the selected node's controls, the Problems list, a read-only **Code** view (the generated WESL, with the lines of the selected node highlighted through the source map), the material preview and Save. The **canvas** needs the room, so it opens as a maximizable overlay over the rest of the window (the inspector column stays visible at the right) and closes with `Esc`. A separate OS window is possible later (a second window with its own UI camera) but drags in multi-window and device-recovery questions that this phase does not need (question 5).

**What Feathers and `bevy_ui` 0.20.1 can do**, checked in `bevy_feathers-0.20.1`, `bevy_ui_widgets-0.20.1`, `bevy_ui-0.20.1`, `bevy_ui_render-0.20.1` and `bevy_text-0.20.1`:

| Need | What exists |
|---|---|
| Pan and zoom | `UiTransform` (translation, scale, rotation) on a large absolutely positioned canvas node, `Overflow::clip` on the viewport. Picking inverts `UiGlobalTransform`, so hit tests are right under scale and rotation. `widgets::graph_view` does exactly this today |
| Node boxes | `Node` with border radius, `BackgroundGradient`, `BorderGradient`, `Outline`, `ZIndex` (the selected node goes on top) |
| Controls inside a node | Feathers (`bsn!` scenes, wrapped by `widgets::controls`): slider, number input, checkbox, select, text input, color input with plane, wheel and swatches, button, radio, toggle switch, disclosure toggle, scrollbar, menu and menu items, dialog, and the pane, subpane and group containers |
| Gestures | `PointerPress`, `PointerDragStart`, `PointerDrag`, `PointerDragEnd`, `PointerClick`, `PointerScroll`; `Hovered`, `EntityCursor`; `InputFocus` and `TabIndex`. The curve editor uses all of them |
| Custom drawing | `UiMaterial` with an embedded WESL shader: `widgets::plot` and `curve_plot.wesl` already draw an anti-aliased polyline |
| An embedded render | `ViewportNode` over a render target (the material preview) |
| Popups | `bevy_ui_widgets::popover`, `FeathersMenu` |
| Text and clipboard | `EditableText` (search box, labels, comments); copy, cut and paste go through `bevy_clipboard::Clipboard`, in-process by default and the OS clipboard with `bevy/system_clipboard` (`arboard` is already in `Cargo.lock`) |
| Undo | not Feathers, but `widgets::editing::History<T>` (100 steps, a gesture is one step) and `EditorClipboard` already exist in the inspector |

What it **does not** have, and what the proposal does about it:

| Missing | Plan |
|---|---|
| A node-graph widget, a canvas, any path or curve primitive (only rectangles, text, images and gradients) | A custom widget, `widgets::node_canvas`, like the curve editor (2.4k lines). Wires are one `UiMaterial` node each that draws a cubic Bezier in its fragment shader (the `curve_plot` technique); they are not pickable, and the canvas hit-tests them on the CPU |
| Marquee selection, drop targets between widgets | CPU rectangle tests in canvas coordinates; a wire is dropped on the port found under the pointer |
| Tooltip, splitter, resizable or dockable panes, window manager | Fixed layout and a maximize toggle |
| A context menu | Right-click opens a `popover` holding a `FeathersMenu` |
| `listview` instantiates **every** row (finding B13) | The palette uses `widgets::virtual_table` (only visible rows exist), with a `FeathersTextInput` for the search |
| Sharp text under zoom: glyphs are laid out at the unscaled size and the UI renderer applies the node's affine transform to the glyph quads (`bevy_ui_render/src/text.rs`), so zooming **in** upscales a bitmap | Inferred from the source, to be **measured** in G0. Mitigations: cap zoom-in near 1.5, or re-lay out the font at the zoomed size and scale the node back |
| Unverified: `FeathersNumberInput` and `EditableText` focus, selection and IME inside a scaled canvas; the entity count (about 25 per node is an estimate, so around 5,000 at 200 nodes) | G0 spikes both. Fallback: below a zoom threshold nodes collapse to their title bar and hide port labels and controls |
| Feathers is young (its `bsn!` scene API may change in 0.21) | All of it stays in `prism_inspector` behind `widgets::controls`, as today |

The verdict: **feasible, as a custom widget, with no blocker found**; two items (text under zoom, controls under scale) need a measurement before the editor sessions are committed to, which is why G0 exists.

**Interaction**, in the style of the curve editor's table:

| Gesture | Effect |
|---|---|
| middle drag, or Space + drag | pan |
| wheel or pinch | zoom around the pointer (0.12 to 3, as `graph_view`) |
| drag from an output port | a ghost wire; release on a port of a compatible type to connect (a converted wire shows its badge), on empty canvas to open the search filtered by type and auto-connect |
| drag from a connected input | picks the wire up, to move or drop it (drop on empty canvas deletes) |
| click a node, Shift or Cmd + click | select, extend the selection |
| drag a node, or a drag on empty canvas | move the selection (snaps to 8 canvas units, `Alt` disables), or a marquee |
| Space or right-click on empty canvas | search and add: a text input over a virtual list, fuzzy over name, category and keywords, arrows and `Enter`; type filter when opened from a port |
| double-click a wire | inserts a `Reroute` |
| `Delete`, Cmd + `D`, Cmd + `G`, `F`, `A` | delete, duplicate, group the selection, frame the selection, frame all |
| Cmd + `Z`, Cmd + Shift + `Z` | undo, redo (`History<Graph>`: whole-graph snapshots, 100 steps; a drag or a typed number is one step; to be confirmed in G5 that cloning a 500-node graph stays well under a frame) |
| Cmd + `C` / `X` / `V` | copy, cut, paste: a RON fragment of the nodes, their inner wires and their constants through `bevy_clipboard::Clipboard`, so it also pastes into another graph, another Prism process, or a review comment (question 11) |
| select a node | its controls (constants, labels, `Swizzle` mask, `StaticSwitch` condition) in the Nodes tab; "Promote to property"; "Show code" |
| Cmd + `S` | Save |

**UI-less model.** As the VFX panel did, the editor is a model plus commands that the tests and the example scripts drive without a UI: `prism_inspector_core::graph::{GraphEditor, NodesPanelCommand}` (`AddNode`, `Connect`, `Disconnect`, `SetConst`, `Move`, `Delete`, `Group`, `Promote`, `Undo`, `Redo`, `Copy`, `Paste`, `Save`, `Open`). A command edits the `Graph`, the compiler runs, and the result goes into the material's assets through one `ApplyGraph` system.

**Save-back and diff-friendly files.** The `.pgraph` is **machine-owned**: a canonical writer writes it, with nodes sorted by id, one node per line, `at` snapped to a grid, floats through `write_f32`, so parse-then-write of a canonical file is byte-identical (a test) and one edit changes one line (moving a node changes only its line; connecting a wire changes only the line of the node that receives it, because wires live on the input side). A hand-written file with `//` comments loads, and the first editor save rewrites it in canonical form and says once that the comments were dropped (the sticky notes are the `comments:` list). This is the one place where graphs differ from `.mat.ron`, whose save-back edits spans in place: a graph is edited structurally (nodes appear and disappear), where a material is edited by value (question 4). The write is atomic (`<file>.tmp`, then rename) and its hash is remembered so the watcher's echo is ignored.

### 4.2 Preview

**Material preview.** The Materials panel already draws the selected material on a sphere with its own camera and light (`PREVIEW_LAYER`, a `ViewportNode`), and the sphere holds the **same asset** the panel edits. A graph material is a `DynamicSurfaceMaterial`, so the Nodes tab embeds that preview with **no new rendering code and no new cost**: it is built on first use and its camera is inactive whenever it is not shown. A graph with a typed host previews through the host's material, if it can be previewed.

**Per-node preview** (c9z.6). Each node can show a small thumbnail of its value. The design is shaped by one fact: on macOS the `PipelineCache` compiles synchronously, so a pipeline per visible node would be a hitch per node.

- **One pipeline per graph**, not per node. The compiler has a `Preview(nodes)` mode that emits a `surface()` of kind `Unlit` whose `emissive` is `preview_value(in.tag)`: a `switch` over the **tag** that evaluates one node's expression in each case, with the common subexpressions shared. The scene is one orthographic camera, an 8 by 8 atlas of 64-pixel tiles on its own render layer, and one small quad (or sphere) per visible node carrying `MeshTag(node index)`, so Bevy batches them as one draw. Each node's `ImageNode` shows its tile (`rect` into the shared atlas image).
- `Input("world_position")` is replaced in this mode by `in.world_position - tile_offset(in.tag)`, so a node's thumbnail does not depend on where its tile sits.
- A scalar is drawn as gray, a `vec2` as `rg`, a `vec3` as `rgb`, a `vec4` over a checkerboard; a value outside `[0, 1]` is clamped and marked with the same orange band the gradient strip uses.
- **Update rule.** A value edit (a `Param`, a property) is a uniform write: free. A structural edit recompiles the preview material, **debounced** (about 200 ms), so dragging a slider or typing never compiles. Only nodes **in view** get a tile (cap 32; the cap and a global on/off are settings), only the dirty ones are redrawn, and when the canvas is closed the camera is inactive.
- A node in the vertex chain, a `Varying` input, or a node of a `Post` or `Particle` graph has **no thumbnail** in v0.7.0 (a post graph could use a synthetic source image, a bead).

Cost, as targets to be measured in G7 (not measurements): one pipeline compile per structural edit, however many nodes are visible; at most about 0.3 ms of GPU for 32 visible nodes with an `fbm3` among them; nothing when closed.

### 4.3 Export: "Convert to code"

A button on the Nodes tab (and `prism_nodes::export`) writes, in `Mode::Export`:

- `<name>.wesl`: the same text as the live compile with a different header (`// Exported from materials/rock.pgraph. This file is yours now; it no longer follows the graph.`) and subgraph functions kept as functions.
- `<name>.rs` (a snippet, not compiled by Prism): the `#[derive(SurfaceMaterial, Asset, TypePath, Clone)]` struct, one field per property, with its attribute (`#[param(range = 0.0..=1.0, ui = "slider")]`, `#[texture]`, `#[variant]`, `#[instance]`), the `#[material(..)]` line from the settings, and the `add_surface_material::<T>()` call. It is a one-to-one reading of §2.3's table, which is why it is cheap, and it is what makes the exported WESL usable at all (the module name `prism_generated::<name>` and the field names match).

The export is **one-way** on purpose (principle 2). c9z.5's acceptance, "the exported code compiles and is visually identical", is a test: export the rock, replace `rock.wesl` by the exported file and compare (§4.5). "Publish as node" writes a subgraph as an annotated WESL function (§3.3).

### 4.4 Errors and day-to-day DX

- Every error and warning names a node and a port, shows on the node, and is also a `ShaderError` (§3.1): the Errors panel, the overlay toast and "Open ..." work on the `.pgraph` line.
- A WESL error from the gate or from the binding validation is mapped back to the node. When it cannot be (an `Expression` node's text is the user's), it names the node and quotes the line.
- The gate's rollback applies: an invalid edit never reaches the pipeline cache, the last good version keeps drawing, and the Nodes tab says which node is the problem.
- **Show code** answers "what did my node do": the selected node's generated lines, highlighted.
- Quarantine, the pixel inspector (with `debug`) and `debug::watch` need nothing new: they act on the generated module, and the pixel inspector's record already names the material.

### 4.5 Tests and the acceptance demo

| Layer | Test | Where |
|---|---|---|
| Format | parse then write is byte-identical on canonical files; unknown fields, versions and types give errors with line and a "did you mean" | `prism_nodes/tests/format.rs` |
| Compiler | **graph to WESL text goldens** (`tests/golden/*.pgraph` and `.wesl`, `PRISM_UPDATE_GOLDEN=1` rewrites, as the pixel goldens do); each golden also composes and validates with naga on the CPU, no GPU | `prism_nodes/tests/compile.rs` |
| Determinism | shuffling the nodes in the file, renaming ids and moving nodes give the identical text; two compiles give the identical text | same |
| Library | one node per library function (default inputs) compiles and validates; the coverage test of §3.2 | `prism_asset/tests/node_library.rs` |
| Pixels | `GpuTestContext::render_preview_with` and `assert_images_match(.., Tolerance::Exact)` of each graph against its hand-written twin | `prism_asset/tests/graph_*.rs` |
| Editor | `NodesPanelCommand` scripts: build a material from scratch, undo, copy and paste, save, reload; UI checks in the example scripts | `prism_inspector/tests/nodes_panel.rs` |
| Hot reload | moving a node creates no pipeline; a `Param` edit creates none; a wire edit creates one | `prism_asset/tests/graph_hot.rs` |

**The acceptance demo (c9z.8): the rock, pixel for pixel.** The hand-written `rock.wesl` (about 70 lines, two variants, three textures, an instance, `triplanar_sample`, `triplanar_normal`, `fbm3`) stays untouched and is the reference. The graph, `rock.pgraph`, is about 60 to 80 nodes (an estimate), and every construct of the WESL has a node:

| In `rock.wesl` | In the graph |
|---|---|
| `#[variant] triplanar`, `mossy` and the `@if` blocks | `Variant` properties and `StaticSwitch("TRIPLANAR")`, `StaticSwitch("MOSSY")` (base color, roughness and normal each get one, fused into shared blocks by the compiler) |
| `@if(HAS_NORMAL)` | `StaticSwitch("HAS_NORMAL")` |
| `triplanar_sample`, `triplanar_normal`, `fbm3` | `Call` nodes (library) |
| the ground's hand-written normal-map math | `Combine`, `Mul`, `Add`, `Normalize` |
| `in.color.r` (the cavity) | `Input("color")` and `Swizzle("r")` |
| `rock::instance_at(in.tag).wetness` | `Instance("wetness")` (needs the data gap of §5) |
| the wetness grading | the `wet_grade` subgraph of §3.3 |
| `s.normal_space = NORMAL_SPACE_WORLD` | a setting of `SurfaceOutput` |

It is checked three ways, each a different claim: **(A)** a typed `RockGraph` with the fields of `Rock` and `shader = "materials/rock.pgraph"` against `Rock` (the graph as WESL), **(B)** the dynamic graph material (the graph owning the layout, which needs the data gaps) against `Rock`, **(C)** the exported WESL in place of `rock.wesl`. All three use `Tolerance::Exact`. The example `graph_rock` runs both rocks side by side under one camera and prints `PASS` with the number of differing pixels.

**The honest risk** is that "Exact" needs bit-identical shader math from a differently shaped but equal program (the graph uses `let`, the hand-written rock uses `var` and `*=`). The compiler's contract (no reordering, no folding, no extra operations) gives the same expression tree, naga and Metal usually give the same result for it, and Metal's fast-math contraction is the unknown. So the earliest session (G1) already compares `moss_stone.pgraph` with a hand-written twin as a **canary**, and G9 states the result. If Exact is not reachable the fallback is written down (question 7), not discovered at the end.

### 4.6 Performance targets (M4 Pro, release; targets, not measurements)

| Scenario | Target |
|---|---|
| Compile the rock graph, graph to text (no GPU) | at most 2 ms of CPU |
| Compile a synthetic 500-node graph | at most 20 ms |
| Edit a `Param` (or a material value) | 0 pipeline rebuilds |
| Move a node, a comment or a group | 0 pipeline rebuilds, 0 shader assets replaced |
| Edit a `Const`, a wire or a label | 1 rebuild per variant and pass (the cost of a `.wesl` edit today) |
| Editor open, 200 nodes, nothing changing | at most 1 ms of CPU per frame more than the inspector alone |
| Previews, 32 nodes in view | 1 pipeline, at most 0.3 ms of GPU, drawn only when dirty |
| A graph material against the hand-written one at runtime | no measurable difference (the same WESL structure, the same pipelines) |

## 5. Materials as data: the gaps, and what else changes

The graph's properties become the layout of a `DynamicSurfaceDef`, so the graph is only as expressive as the dynamic material. Reading `prism_asset` and the beads (c9z.10, c9z.11) against what the rock and the library need gives this list:

| Gap | Why the graph needs it | Bead | v0.7.0 |
|---|---|---|---|
| `#[instance]` in a dynamic material | the rock's `wetness` (an `Instance` property). c9z.10's description names it, but its acceptance does not: **add it to the acceptance** | prism-c9z.10 | yes |
| Cube, 3D and 2D-array textures in a dynamic material; `GpuTexture` (storage texture read) | `SampleTextureCube`, `SampleTexture3d`, textures painted by a kernel | prism-c9z.10 | yes |
| Enum variants in a dynamic material | `StaticSwitchEnum` | prism-c9z.10 | yes |
| `globals(..)` in a dynamic material | the `Global` property (wind in a grass graph) | prism-c9z.10 | yes |
| A `GpuType` struct as a param of a typed `.mat.ron` | a typed host with a struct param | prism-c9z.10 | yes |
| `#[storage]` in a dynamic material | would be buffer nodes | prism-c9z.10 | **no**: with compute graphs (v0.8.0) |
| One generated module per definition (and a copy of the user module per definition) | two graphs with the same `name`, a preview material next to the live one: the second drew with the first's layout and a warning (`DynamicDefs::conflicts`), **done in G4** | prism-c9z.11 | yes |
| Dynamic root keys `features(..)`, `double_sided`, `fog`, `render_method`, `depth_write`, `depth_test`, `sort_bias` | `SurfaceOutput`'s feature ports (`clearcoat`, `anisotropy`, `transmission`, `subsurface`) and the graph's settings have nowhere to live: `SurfaceMaterialInfo` has these fields, but `ROOT_KEYS` in `prism_asset/src/doc.rs` stops at `depth_bias` | **new bead** (found while writing this) | yes |
| `.pgraph` loaders, `graph:` in `.mat.ron`, `user_module_path` knowing `.pgraph` | §2.9 | prism-c9z.1 | yes |

c9z.10 and c9z.11 are the same kind of change as the dynamic material's first version and keep its rule ("the equivalent in code, `Exact` golden"): each new capability lands with a typed twin and an `Exact` comparison. The sample of §2.5 and the first three sessions need **none** of them, which is why G4 is a separate session that only the rock and the editor depend on.

**What changes in existing code** (everything is additive; nothing is removed or deprecated, so there is no migration section for users):

- `prism_nodes`: from a stub to the crate of §0.
- `prism_asset`: a `graph` module (loaders, `NodeLibrary`, `graph:` as a root key) behind a `graph` feature of `bevy_prism` that `assets` turns on.
- `prism_material`: `codegen::user_module_path` learns `.pgraph`.
- The WESL libraries (`prism_shader/src/wesl/lib`, `prism_particles/src/wesl/lib`, `prism_bevy_compat`'s `scene.wesl`): `///` annotations, which are comments (the compiled text is unchanged, and the existing library tests prove it).
- `prism_inspector` and `prism_inspector_core`: the Nodes tab, `widgets::node_canvas`, the edit model.
- `prism_test`: a text-golden helper next to the image goldens, with the same `PRISM_UPDATE_GOLDEN` switch.

## 6. Examples to ship

All art is original and procedural, as in the other examples. Each has a script (`PRISM_EXIT_AFTER`) that prints PASS or FAIL, so `scripts/gate.sh` runs it.

| Example | Shows | Check |
|---|---|---|
| `graph_basics` | a material built from scratch **in the editor** (driven by `NodesPanelCommand` in the script): a stripe and gradient look with params, a texture and a variant; undo, copy and paste, save, hot reload | the saved file reloads to the same pixels; a `Param` edit creates 0 pipelines; moving a node creates 0 |
| `graph_rock` | **the acceptance demo**: the code rock and the graph rock side by side under one camera, a rain front wetting both, and the exported-code rock | 0 differing pixels (Exact); the second and third checks of §4.5 |
| `graph_water` | `VertexOutput`, a `Varying`, `bevy_prism::scene` depth fade with its `@requires`, `reads_scene_color` | the wave height at a probe point and the depth fade respond as `water.wesl`'s |
| `graph_toon` | the `Toon` model chosen on the output, `toon_params` packing `Surface.custom`, `Custom` forwarding to a hand-written `light()`, and **the same toon light authored as nodes** (a `kind: Light` graph shared by two materials) | the selected model equal to `shading_toon`'s golden (0/255); the node-authored light equal to the hand-written `light()` it mirrors (0/255); turning the sun changes the bands |
| `graph_lights` | a painterly light and a rim-plus-standard light authored as nodes, under a moving key light and a point light | each sphere responds to the light direction (pixels), and the standard-light graph equals `Lit` (0/255) |
| `graph_post` | a typed `PostProcessMaterial` whose `post()` is a graph: the vignette | equal to the existing user vignette (0/255) |
| `graph_particles` | a typed `ParticleModule` whose `spawn()` and `update()` are a graph: embers with a curve and a gradient | the same particle counts and attribute ranges as the hand-written module |

## 7. Implementation plan (as sessions)

Each session follows the usual method (one agent at a time, small commits, `scripts/gate.sh`, a "Deviations (Gn)" section appended to this file, leftovers turned into beads before the milestone as AGENTS.md requires). The **gate** is `scripts/gate.sh` in the configs that the session touches (at least `none` and `inspector`), plus what the row names; G9 runs all seven configs and every example. Sizes are rough.

| Session | Content | Closes | Depends on | Size |
|---|---|---|---|---|
| **G0 Spikes** | (a) `.pgraph` as a `Shader` loader and as a `DynamicSurfaceMaterial` loader: import path, the gate and a mapped error, the hot reload echo, `user_module_path`. (b) the Feathers canvas: text under zoom, number input and text input under a scaled canvas, wires as `UiMaterial`, entity count at 200 nodes. Output: `docs/spikes/shader-graph.md` and numbers in the Deviations | new spike beads | none | S |
| **G1 Format and compiler** | `prism_nodes`: model, types, canonical reader and writer, type check, the compiler (passes of §3.1) for `Surface`, `surface()` and `vertex()` with `Varyings`, static switches, source map, diagnostics; loaders and `graph:` in `prism_asset`; `moss_stone` | prism-c9z.1 | G0 | L |
| **G2 Nodes** | the `@node` scanner and `.nodes.ron`, `NodeLibrary` and its hot reload, annotations on every function of the libraries, **the full basic set of §2.4.1** (intrinsics plus the new `math`, `color::blend_*` and normal functions, each with a WESL test), the coverage test, user nodes | prism-c9z.2, prism-c9z.3 | G1 | L |
| **G3 Subgraphs and lighting** | subgraph kind and functions, reuse in two materials, `Reroute`, model selection, `toon_params` and siblings, `Custom` forwarding, **light and ambient chains, the `Light` kind shared by materials, the `light`/`ambient` stages, the lighting nodes, `graph_toon` and `graph_lights`** | prism-c9z.4 | G1, G2 | L |
| **G4 Data gaps** | dynamic `#[instance]`, cube, 3D and array textures, `GpuTexture`, enum variants, `globals(..)`, struct params in typed `.mat.ron`, the missing root keys, one module per definition | prism-c9z.10, prism-c9z.11, new bead (root keys) | G1 | M to L |
| **G5 Editor: canvas** | `widgets::node_canvas`: pan, zoom, nodes, ports, wires (Bezier `UiMaterial`), connect and disconnect, selection and marquee, search and add, `GraphEditor` and its commands, the Nodes tab (list, properties), `History<Graph>` | prism-c9z.7 (first half) | G1, G2, G0 | L |
| **G6 Editor: tools** | the node's controls, Problems and Code views, Save and save-back, copy and paste (clipboard), groups, comments and reroutes, "Promote to property", the overlay and its keys, `graph_basics` | prism-c9z.7 (second half) | G3, G5 | M to L |
| **G7 Preview** | material preview in the tab, per-node previews (compiler `Preview` mode, atlas, tiles, debounce, cap) | prism-c9z.6 | G5 | M |
| **G8 Targets: post and particles** | `Post` and `Particle` kinds, host schema in the palette, requirements check, `graph_post`, `graph_particles`. First cut if tight | new beads | G1 to G3, G5 | M |
| **G9 Export, acceptance and milestone** | Convert to code (WESL and the Rust snippet), Publish as node, `graph_rock` and `graph_water`, the three checks of §4.5, the guide (`docs/guide/shader-graph.md`), `contracts.md` and `inspector.md` updates, CHANGELOG, the full gate, leftovers to beads | prism-c9z.5, prism-c9z.8, prism-c9z.9 | all | M |

**Where it fits.** v0.6.0 is tagged and its polish passes are done, so v0.7.0 starts from main. Nothing in the graph waits on the v0.5.2 items (UI materials, decals, sky, mesh shaders); they stay a separate milestone. G0 comes first because it is the only place the plan can be wrong in a way that changes the sessions after it: an editor that cannot be made on Feathers, or a `.pgraph` that cannot be a `Shader`. New beads to create when the sessions are approved: the spikes, the dynamic root keys, `Post` and `Particle` targets, graph-authored light models (v0.7.x), `surface2d()` and `sprite()` targets (v0.7.x), compute graphs and `#[storage]` nodes (v0.8.0), a synthetic-source preview for post graphs, and a separate editor window.

## 8. Risks

| Risk | Mitigation |
|---|---|
| The editor is the biggest and least certain part (prism-c9z.7 is the epic's only P2, and nothing like it exists in Prism yet): text blur under zoom, controls inside a scaled canvas, entity count | G0 measures before anything else is committed; nodes collapse to title bars below a zoom threshold; the editor is two sessions (G5, G6), and its model is UI-less so the tests do not depend on the UI |
| `.pgraph` as a `Shader` may not behave like a `.wesl` (import path, loader dependencies, the gate) | G0 (a). Fallback, already proven by spike A: the loader registers the text through `GeneratedModules` under `embedded://prism_graph/<name>.wesl`, and the definition points at that handle |
| "Pixel-identical" needs bit-identical math from a differently shaped program; Metal fast-math is the unknown | the compiler never reorders or folds; a canary comparison in G1; the fallback is decided in advance (question 7) |
| Static switches in a dataflow graph (conditions per node, hoisting, fusing blocks) are the subtlest part of the compiler | a golden for every shape, the rock as the integration test, and a property test that a graph with switches equals its hand-expanded `@if` version |
| macOS compiles pipelines synchronously: every structural edit is a hitch (finding B1) | commit on release, a 150 to 200 ms debounce, a "pause compile" toggle, the gate's rollback, and one preview pipeline per graph, not per node |
| Library metadata drifts from the functions | ports come from the signature; the coverage test fails on an unannotated function; renames migrate through `renamed_from` |
| Scope: this is an XL phase | cut order, last first: graph-authored lights (already out), G8 (particles, then post), per-node thumbnails (the material preview stays), the polish of groups and comments. The format, the compiler and the rock are never cut |
| Bevy 0.21 changes Feathers or `bevy_ui` | D1: one Bevy per Prism minor; all Feathers use goes through `widgets::controls`; the model is UI-less |
| "Readable" is subjective | the rules of §3.1 are tests, the rock's output is reviewed by the author in G9, and "Show code" keeps it one click from the graph |
| Format churn once people have graphs | `version` and `migrate`, unknown fields are errors, the `contract` pin, a canonical writer |
| A live edit that adds a property changes the layout and rebuilds every pass of the material | expected and documented; "Promote to property" is a deliberate act; the material keeps drawing with the last good layout until the new one validates |
| A post or particle graph names an attribute the Rust type lacks | the editor reads the host schema (`ParticleModuleRegistry`, `LayoutDesc::attributes()`), and a mismatch that gets through is a naga error mapped to the node |

## 9. Open questions for the author

1. **Targets in v0.7.0**: surface and vertex only, or also post effects and particle modules? **Recommended:** surface and vertex are certain (stage 1). Post `post()` and particle `spawn()`/`update()` are stage 2, session G8, typed host only, and the **first cut**: if G1 to G7 overrun, tag v0.7.0 without them and ship them as v0.7.1. Compute graphs stay out (a v0.8.0 candidate).
2. **Who owns the layout**: support both a graph-owned (dynamic) material and a typed host (`#[material(shader = "x.pgraph")]`)? **Recommended:** both. The graph-owned one is "create a material in the editor"; the typed host is how the rock demo's check (A), the post and the particle targets work, and it costs nothing extra because the loader and the compiler are shared.
3. **Where the generated WESL lives**: **Recommended:** in memory only (the `Shader` asset the loader returns), mirrored to `target/prism/wesl` like every generated module for wgsl-analyzer, and written to the assets only by "Convert to code". It is never committed, and there are no two copies to drift apart.
4. **How `.pgraph` is saved**: a canonical rewrite (sorted, one node per line, comments dropped once with a notice) or span-preserving edits like `.mat.ron`? **Recommended:** the canonical writer. A graph is edited structurally, a rewrite is byte-stable and diff-friendly, and in-place span editing would need a writer per edit kind for no gain; sticky notes live in `comments:`.
5. **Where the editor lives**: an inspector tab, a separate window, or both? **Recommended:** a **Nodes** tab for the lists, properties, problems, code and preview, plus a maximizable canvas overlay opened from it. A separate OS window is a later bead (multi-window and recovery questions this phase does not need).
6. **Light models and lights (the earlier open question)**: may the graph author `light()` and `ambient()`? This depends on your still-open question on custom light models and lights; I found no written record of that question in `docs/` or the beads, and the nearest open items are prism-0cz.49 (`resolve()` after the sum of the lights) and prism-0cz.37 (a representative point for rect lights). **Recommended:** not in v0.7.0. Ship model **selection** (`Lit`, `Unlit`, `Toon`, `Foliage`, `Cloth`, with `Surface.custom` packing nodes) and **forwarding** to a hand-written `light()` (`model: Custom`, `light: Wesl(..)`), and reserve `LightOutput` and `AmbientOutput` in the format so adding them later is not a break. Decide authoring after your answer to the earlier question, as a v0.7.x stage 3 that follows whatever `light@1.x` becomes.
7. **Acceptance tolerance**: **Recommended:** `Tolerance::Exact` (0/255) for all three checks of the rock, with a canary in G1. If Metal's fast-math makes Exact unreachable for an equal expression tree, the fallback is `MaxDiff { max: 1, mean: 0.01 }` (the deferred-against-standard tolerance), recorded as a deviation with the measured numbers. It is never loosened silently.
8. **Subgraph storage**: inline into each consuming module, or a shared WESL module? **Recommended:** inline (one function per distinct subgraph per module), because it has no cross-file module graph to reload; "Publish as node" covers sharing with hand-written code.
9. **Control flow**: should the graph have `If` or loop nodes? **Recommended:** no. The graph is an expression DAG with static switches and `Select`; loops live in WESL nodes (`fbm3`, `worley2`), and the `Expression` node is the escape hatch. Dynamic control flow can be added to a v2 of the format if a real graph needs it.
10. **An `Expression` node** (one WESL expression pasted as written)? **Recommended:** yes, flagged "opaque" in the editor, with errors mapped to the node; the rock does not use it, and it keeps people from leaving the graph for one missing intrinsic.
11. **Copy and paste across graphs and processes**: enable `bevy/system_clipboard` (it brings `arboard`, already in `Cargo.lock`) under the `inspector` feature? **Recommended:** yes, with the in-process fallback `bevy_clipboard` already provides; the payload is a RON fragment that the same reader validates.
12. **Preview policy**: **Recommended:** one atlas pipeline per graph, previews for the nodes in view (cap 32), a 200 ms debounce on structural edits and live uniform writes for values, quads by default (a sphere option), none for vertex-chain nodes, and a global on/off.
13. **Scope of the data gaps (c9z.10)**: **Recommended:** all of it except `#[storage]` in dynamic materials (v0.8.0, with compute graphs), plus `#[instance]` added to its acceptance, plus a new bead for the missing dynamic root keys (`features`, `double_sided`, `fog`, `render_method`, depth state).
14. **Name collisions of generated modules**: **Recommended:** the graph's `name` defaults to the file stem, preview materials are suffixed `__preview`, and c9z.11 (a module per definition) is done in G4, so two graphs with the same name draw correctly instead of warning.
15. **Live compile policy**: **Recommended:** value edits apply live; structural edits (a wire, a `Const`, a label) apply on release or commit after a 150 to 200 ms debounce; a "pause compile" toggle for large graphs; the macOS hitch of a synchronous compile is accepted (the gate's rollback means an invalid edit never reaches a pipeline).

### 9.1 Answers (2026-12-05)

The author accepted the recommended answers as written above, with two changes made on 2026-12-05 after reading the proposal:

- **Question 6 (light models) is revised: light models are authored as nodes in v0.7.0.** Selection and `Custom` forwarding stay, and a graph can also write `light()` and `ambient()` itself, in the material or as a shared `kind: Light` graph (§3.5). Changes to the light loop (`light@1.x`, prism-0cz.49, prism-0cz.37) stay separate.
- **A complete basic node set** (combining values and math, §2.4.1) is part of G2, not only the WGSL builtins.

The other answers stand: In short: surface and vertex are certain for v0.7.0, post and particle targets are stage 2 (G8) and the first cut; both graph-owned and typed-host materials; generated WESL lives in memory (mirrored under `target/prism/wesl`); canonical `.pgraph` writer; a Nodes inspector tab with a maximizable canvas overlay; light-model selection and `Custom` forwarding only, with `LightOutput`/`AmbientOutput` reserved; `Tolerance::Exact` for the rock with the recorded `MaxDiff` fallback; subgraphs inlined; no control-flow nodes; an opaque `Expression` node; `bevy/system_clipboard` under `inspector`; the preview policy of question 12; c9z.10 minus `#[storage]`, plus `#[instance]` and the root-keys bead; graph names from the file stem with c9z.11 in G4; and the live-compile policy of question 15.

## Deviations (G0)

Session G0 (prism-c9z.12, the spikes of §7) as measured, against the text above. Full numbers, screenshots and the code are in [`spikes/shader-graph.md`](spikes/shader-graph.md) and `spikes/shader_graph/`. Verdicts: **(a) `.pgraph` as a `Shader` and as a `DynamicSurfaceMaterial`: GO-with-changes**; **(b) the editor canvas on Feathers and `bevy_ui`: GO-with-changes**. Nothing blocks; the sessions, crates and sizes of §7 are unchanged. Every item below has a bead under prism-c9z (c9z.23 to c9z.30), labels `fase-6,nodes`.

**§2.9 and §0.1: loaders**

- The import path needs nothing but the one-line change to `prism_material::codegen::user_module_path` (strips `.pgraph`), **already made** (commit 4032016, with a unit test). `Shader::from_wesl(text, "x.pgraph")` builds the import path `/x` (Bevy drops any extension) and the `#[material(shader = "x.pgraph")]` attribute takes the path as is. The fallback of the §8 risk row (register the text through `GeneratedModules`) is **not needed**.
- All three routes of the table draw `Tolerance::Exact` (0/255) against a hand-written twin: typed host, graph-owned layout (`load::<DynamicSurfaceMaterial>("x.pgraph")`), and a `.mat.ron` whose `shader:` is a graph (the layout comes from the RON; `graph:` is sugar for it).
- **One loader per asset type** (prism-c9z.23). Two loaders for `DynamicSurfaceMaterial` (the `.mat.ron` one and the graph one) are ambiguous: Bevy takes the last registered with a warning, so plugin order decides whether `.mat.ron` files load. `DynamicMatLoader` branches on the path extension instead, and handles `graph:`. A failed reload is retried untyped by extension, so the material loader must refuse a typed-host graph quietly.

**§3.1: errors and the source map** (prism-c9z.25)

- The source map works with **columns** (innermost node wins) for WESL syntax errors of `Expression` nodes and for `prism::binding` errors, through the real gate. **naga validation errors only name the function** (`fn surface`, column 1), so a type error cannot be mapped to a node: every `graph::type` error must come from the compiler's own type pass (§3.1 pass 3), which is therefore required, not an optimization. The "A WESL error found later by the gate ... the source map turns it into the node" sentence holds for syntax, binding and library-call errors only.
- Compiler errors found in the loader (a wire from a missing node) fail the load; Bevy keeps the `Shader` it has and the gate never sees it. The diagnostic names the node and the port.

**§3.1 hot reload table and §4.6 targets** (prism-c9z.26)

- One edit of the file is one loader run, one `Modified`, one gate check and one rebuild of the pipelines that have the shader in their closure (same cache id). A layout change converges with no rejection.
- **The row "position of a node, a comment, a group, a reroute: new pipeline? no" and the target "move a node: 0 pipeline rebuilds, 0 shader assets replaced" do not hold with a plain loader**: Bevy's `extract_shaders` re-queues the dependents on every `Modified`, even for identical text. The same is true of the echo of the editor's own save and of an edit of a param default (the file changes, the shader's text does not). They hold with a **no-op guard** (drop a `Modified` whose source is unchanged before the gate and the render world read it; written and tested in the spike, about 60 lines): moving a node then rebuilds 0 pipelines. G1 productizes it in `prism_shader`. A veto in the loader (`Err` on the echo) was rejected (error logs, `LoadState::Failed`, an untyped fallback that replaced the live material by its defaults). The dynamic material's echo reuses `LoadLog` and `SavedHashes`.

**§2.5, §2.8: the format reader** (prism-c9z.24)

- The §2.5 sample reads with serde and ron 0.12.3 only with `implicit_some`, `deserialize_any` for the keyed port map and `deserialize_identifier` for variant names, and serde loses the name of `I32(4)`. The reader is therefore built on `RawValue` and `prism_asset::value::Lit` (as `.mat.ron`), which also yields the line of each node.

**§4.1: Feathers and `bevy_ui`, measured** (prism-c9z.28, c9z.29, c9z.30)

- Controls under a scaled canvas **work**: 21 of 21 scripted checks with real `PointerInput` and `KeyboardInput` at zoom 0.5, 1 and 2 (focus by click, typing into a number input and a text input, caret placement by click, background drag, wheel). The "unverified" row of the table is closed. Gotchas: wire nodes must be `Pickable::IGNORE`; a number input commits what it had when Enter arrives; `ValueChange<f32>` fires twice per commit; the app owns the value.
- **Text under zoom is a scaled bitmap** (as inferred): sharp at 1x, soft but legible at 3x on a scale-factor-2 display, blurred at 2x to 3x on a scale-factor-1 display, unreadable at 0.2. Policy for G5: `UiTransform`, zoom 0.25 to 2 (3 at scale factor 2), nodes collapse to title bars below about 0.4. `UiScale` as the zoom gives crisp text but is global and costs 8.85 ms per zooming frame (against 3.17 ms with `UiTransform`), so it is not an option.
- **Entity count**: 14 UI nodes and about 30 entities per node (29 without wires), 6,517 entities for 200 nodes and 228 wires (the estimate was 25 per node, 5,000 in all).
- **Frame time (release, M4 Pro)**: the §4.6 target "editor open, 200 nodes, nothing changing: at most 1 ms of CPU per frame more than the inspector alone" **holds**: +0.25 to +0.35 ms of main-world CPU (+0.8 to +1.7 ms of whole-frame time, which grows with what is on screen); 3.12 ms idle with the whole graph in view, 3.81 ms while panning every frame, 3.17 ms while zooming every frame; 400 nodes idle 5.5 ms. The wires cost +0.14 ms for 228.

**§7: what the sessions take from G0**

- G1 gains: one loader per type, `file_dependencies` for imported user modules, the no-op guard, the mandatory type checker, the `RawValue` reader (prism-c9z.23 to c9z.27). G5 gains: the zoom policy and collapse threshold, the entity and cost budget, pickable wires and the CPU hit test (c9z.28 to c9z.30). G6: number-input semantics above. No session changes size or order.

## Deviations (G1)

Session G1 (prism-c9z.13, "Format and compiler") as built, against the text above. Code: `crates/prism_nodes` (Bevy-free), the `graph` module of `prism_asset` (feature `graph`, on with `bevy_prism`'s `assets`), `prism_shader::noop`. Guide stub: [`guide/shader-graph.md`](guide/shader-graph.md). Closes prism-c9z.1, c9z.13, c9z.23, c9z.24, c9z.25, c9z.26 and c9z.27; the leftovers are beads under prism-c9z (labels `fase-6,nodes`), each tied to the session that takes it, listed at the end.

**Results** (Apple M4 Pro, Metal, Bevy 0.20.1):

- **The canary is `Tolerance::Exact`: 0/255, 0 differing pixels, on every route.** `moss_stone.pgraph` against `moss_stone_ref.wesl` (written in the style of `rock.wesl`: `var`, `*=`, its own order of statements, under another module name): a `.mat.ron` with `graph:` with the variant on and off, a child `.mat.ron` that overrides values, the `.pgraph` loaded as the material (no texture), and the graph as the `shader` of a typed host. The control (another tint) differs by up to 48/255 on 5.3 % of the pixels. The fallback `MaxDiff { max: 1, mean: 0.01 }` of question 7 is **not needed** for this expression tree; G9 states the result again for the rock, which is bigger. The `graph_moss` example does the same swap in a window and counts 0 of 2,457,600 pixels.
- **Compile time** (release, best of 50 and 20, the test `perf`): `moss_stone` (27 nodes) 0.059 ms, a synthetic rock-sized graph (76 nodes, every node live) 0.35 ms (target 2 ms), a synthetic 500-node graph 4.4 ms (target 20 ms). Debug build: 0.18, 1.0 and 12 ms. The time is a little worse than linear on a long chain of inlined arithmetic (an expression is rebuilt as text at each level); a 500-deep chain is far from a real graph.
- **Hot reload** (pipelines rebuilt, of the 3 the material has; test `graph_hot`): moving a node 0 (typed host and dynamic, with a group and a comment added too), editing a param default 0 (the material gets the new default), editing a value of a `.mat.ron` that instantiates a graph 0, the echo of an own save 0 (the runtime value survives), editing a `Const` **1**, editing a wire **1**, and the same constant edit of the hand-written twin's `.wesl` 1. Without the guard a moved node rebuilt 1 (spike). A layout change converges with no rejection (gate: checked 2, accepted 2, rejected 0). Every claim of §3.1's table and §4.6 holds.
- Compile goldens: `moss_stone`, `wave` (vertex chain, `ToWorldPosition`, a `Varying`), `rock_switches` (fused and nested static switches, `HAS_NORMAL`), `misc` (precedence, conversions, shaping, CSE, a reroute, a dead node, name clashes). Each also composes and validates with naga on the CPU under **every** combination of its variants and `HAS_*` defs (`prism_asset/tests/graph_compile.rs`: 4, 1, 16 and 2 combinations), against the real `surface@1`, the real library and the generated module of the dynamic material the graph defines.

**§2.5, §2.6: the sample and its golden.** `moss_stone.pgraph` is the §2.5 sample in canonical form: nodes sorted by id, one node per line, one space instead of the hand alignment, no `//` comments (the comments are in the annotated copy `prism_nodes/tests/golden/sample/moss_stone_annotated.pgraph`, which also reads and rewrites to the canonical file). Its compiled text is §2.6 **line for line** except two lines of order (a test shows exactly which): the library imports are sorted (`noise` before `uv`, §3.1 pass 9, where §2.6 has first-use order), and the `let`s follow the schedule, which visits the inputs of `Add` in port order (`up`, then `breakup`, §3.1 pass 6; §2.6 shows `breakup` first). Both follow the text of §3.1, not the sample.

**§2.8, §4.1: the reader** (prism-c9z.24). The reader is **not** built on `ron`'s `RawValue` and `prism_asset::value::Lit`: `prism_nodes` is Bevy-free and `Lit` lives in `prism_asset`, and the format needs the position of every node, port and property (not only of the values `RawValue` hands over). It is a small RON-subset reader of its own (`prism_nodes::syntax`, about 500 lines, no dependency) in the grammar of `Lit` plus lists and anonymous structs: it keeps the name of `I32(4)`, reads the keyed port map, takes `Option` fields without `Some(..)` and `Some(..)` too, and gives each node, port and property its line, column and length. `Srgba`, `Srgb` and `Hex` colors are converted to linear `Rgba` when read (the writer writes `Rgba`). A bare integer is an error, as in a dynamic `.mat.ron`. Unknown fields, ops, types, literals and variants are errors at their line with a "did you mean" (the edit distance counts an adjacent swap as one edit: `modle` finds `model`). `version` follows §2.8 (`migrate_tree` with a table of steps that is empty today: format 1 is the first, the machinery is tested with a synthetic step from version 0). The canonical writer: nodes and group members sorted, ports and properties in file order, `settings` with the six keys and the others only when they are not the default, `groups` and `comments` omitted when empty.

**§2.4, §3.1: what the compiler knows.** All ten passes for `kind: Surface`: `surface()`, `vertex()` and `Varyings` (at most 6, integers flat). Intrinsics: the math of §2.4 (`Add` .. `Refract`), `Swizzle`, `Combine`, `Split`, `Cast`, `ToInt`, `Select`, `Compare`, `SampleTexture2d` and `SampleTexture2dLevel`, `StaticSwitch`, `Varying`, `Reroute`, `Expression(code, ty)` and `Call`. Not yet (G2, with the rest of §2.4.1): matrix operands, `OneMinus` and the other basic nodes, `Transform(from, to)`. Added as a stop-gap for the vertex chain: `ToWorldPosition`, `ToWorldNormal` and `ToWorldTangent` (the contract's `local_to_world*`, which a graph cannot call otherwise because they take `in`); G2's `Transform` supersedes them. `Call` takes its signature from `NodeLibrary`: the explicit table `NodeLibrary::builtin()` (50 functions of `noise`, `uv`, `color`, `math`, `sdf` and `random`) is the seam of the G2 scanner, and a test compares every entry with the real WESL (it found `oklab_to_linear`'s parameter is `lab`). Reserved for G3: the `LightOutput`, `AmbientOutput`, `SurfaceValue`, `LightInput` and `AmbientInput` ops, the `Light`, `Post`, `Particle` and `Subgraph` kinds, `settings.model: Custom | Graph(..)` and `settings.light` are in the model and the format and read and rewrite; compiling any of them is a `graph::contract` error that says which session adds it.

**§2.2, §3.1 pass 3: the type rules the table left open.** A vector never converts to a scalar implicitly (`roughness` fed with a `vec4` is the type error of prism-c9z.25, with the help "pick a component with `Swizzle` or `Split`"; §2.2's table lists only `VecN` to `VecM` of the same kind). Ports are of four kinds: operands of an operator (`Add`, `Sub`, `Mul`, `Div`, `Mod`: any width, integers convert, a scalar goes with a vector in the operator form), polymorphic (`T`: the widest connected width, a scalar splats with `vec3<f32>(x)`), `T` or a scalar (`Mix.t`, which is how `mix(vec3, vec3, f32)` stays what the hand-written code writes) and fixed (the implicit conversions, truncation marked in the text as `.xyz`). Every type error is a `graph::type` diagnostic from the compiler: naga's validation errors only name the function, so nothing relies on them; the golden of each class is in `prism_nodes/tests/golden/errors/` (27 of them).

**§3.1: pass order, switches, naming.**

- Common subexpressions run **before** the static conditions (both depend on the uses; §3.1 lists the schedule before them). A labeled node is never merged: the label is a name the author asked for.
- **Static switches.** A node lives in the deepest `@if` block that holds all its uses, as §3.1 says. Fusing "adjacent switches with the same condition" is more general here: a block moves back over declarations (`var x;` is a floating statement), over the block of the opposite condition and over any block it shares no data with, so the base color, roughness and normal switches of the rock fuse even with another switch between them. Two blocks with the same condition that end up apart would put a `let` out of scope in the second one, so the result is checked and the node read from outside its block moves up to the block both can see, and the statements are built again (a fixpoint with caps that only go down; the fallback, every variable at the top, is always valid). A text-level scope checker runs on 300 random graphs with switches, calls, labels and shared nodes, and fails when the fixpoint is turned off.
- **Inlining**: `Input`, `Property` and `Const` are never bound (even used twice, as in §2.6) unless labeled; a call, a texture sample or an `Expression` used once as the value of a statement (an output port, a switch branch, a varying) is assigned directly, otherwise bound.
- **Names**: the label, sanitized (`Wet Grade` is `wet_grade`), else the op (`mul`, `fbm3`), with `_2`, `_3` on a clash. The names a variable must not take are WGSL's keywords, reserved words, types and builtins, `target`, the names of the contract, the module's own name and **every imported function** (so an unlabeled `triplanar_sample` call binds `triplanar_sample_2`); a label `mix` becomes `mix_2`. Names never depend on ids.
- **Output**: all variables and blocks first, then the roots in the order of the `Surface` fields (§2.6's shape); `normal_space: World` adds `s.normal_space = NORMAL_SPACE_WORLD;`; the header of `Mode::Export` is the §4.3 one. `compile` returns `Compiled { wesl, key (FNV-1a), source_map, layout, requirements, diagnostics }`; the `layout` is the graph's properties when it owns them.

**§3.1: diagnostics and the source map.** New codes besides §3.1's: `graph::syntax` (the reader), `graph::version`, `graph::structure` (ids, the output nodes) and `graph::wesl`. Compile diagnostics are raised as `ShaderError`s that point at the **node's line in the `.pgraph`** (code, label with the node and port, help), once even though Bevy retries a failed reload as an untyped load. Errors of the generated WESL that a later stage finds (the gate, naga, the binding validation) keep their generated `file:line` in the `ShaderError` and are mapped to a node through the source map into the `GraphDiagnostics` resource (column-level, innermost node wins): rewriting the message in place is racy with the readers of `ShaderError`, so the editor reads `GraphDiagnostics`. A naga error that only names the function is kept as "in the generated code, line N" with a help. The source map names the representative of merged nodes (the first in the schedule).

**§2.3: host graphs declare what they read.** With `host: Some(..)` the compiler cannot read the Rust type's layout, but the type checker needs the type of every `Property`. So a graph with a host declares the properties it reads under `properties:` (they describe the host's fields and give no layout: `Compiled::layout` is `None`), and an undeclared name is a `graph::property` error with a "did you mean" at the node; §2.9's "the compiler does not validate property names itself" no longer holds. A declared name the Rust type lacks is still caught by `validate_user_module` and mapped to the node (test `the_gate_maps_a_binding_error_to_the_node`).

**§2.9: loaders** (prism-c9z.23, c9z.27).

- **One loader per asset type.** `Shader` has `PgraphShaderLoader`, the only loader that claims the extension `pgraph`; `DynamicSurfaceMaterial` keeps `DynamicMatLoader`, the only loader of its type, which branches on the path (`.mat.ron`, `.mat.ron` with `graph:`, `.pgraph`). It claims no extension, so an untyped load of a `.pgraph` (Bevy's retry of a failed reload) can only reach the `Shader` loader and never replaces a live material; a hosted graph asked for as a material is an error that says to use it as the type's shader (not "quiet": Bevy logs a loader error, and the message says why). Plugin order does not matter (a test runs both). `DynamicMatLoader` is now a struct with named fields (`log`, and `graph` with the feature).
- **`graph:` in `.mat.ron`** (a new root key, also read by `MatFileLoader` as the `shader` of the file): the layout, the defaults, the settings and the shader come from the graph; `params`, `textures`, `variants`, `ui`, `model`, `cull`, `blend` and the flags of the `.mat.ron` and of its `parent` chain override values and settings; a name the graph does not declare is an error with the file, the line and a "did you mean" and the list of what the graph declares; `shader:` and `name:` cannot be combined with `graph:` (the graph names the module). The graph file is read with `read_asset_bytes`, so editing it reloads its instances. A `.pgraph` loaded as a material is the same code: a virtual `.mat.ron` that holds only `graph: "<that file>"`. 3D only (a `.mat.ron` for `surface2d()` with `graph:` is an error). Typed `.mat.ron` files reject `graph:` like `shader:`.
- **What a dynamic material cannot hold yet** is an error at the property's line: `Instance`, `Global`, non-`D2` textures, parameters that are not `F32`, `U32`, `I32`, `Vec2`..`Vec4` or `Color` (a matrix parameter has no literal in the format yet); these are the data gaps of G4.
- **`file_dependencies`**: the scan of `bevy_shader`'s `ShaderLoader` (a `package::` import of a user `.wesl` is read and loaded), so editing a user module reloads the graph that calls it (`graph_load`).
- **Registration order**: `add_surface_material_asset` and `DynamicSurfaceMaterialPlugin` add `PgraphPlugin` when it is missing, so a typed host whose `shader` is a graph works whatever is added first; `add_surface_material` alone still needs `PgraphPlugin` before it. The registry is keyed by asset path (what a `ShaderError` carries) and keeps the text, the source map and the node lines of the last **successful** compile, which is the shader the pipelines have; the map is in a resource, not in the `Shader` asset.
- `save_material` on a `.pgraph` is an error that says to edit the graph. Saving values of a `graph:` instance writes every param (the dynamic save-back does not know the graph's defaults): a bead for G6.

**§3.1, §4.6: the no-op guard** (prism-c9z.26). `prism_shader::{GeneratedShaders, NoopGuardStats, drop_noop_shader_events}`: shaders are flagged by path extension (`PgraphPlugin` flags `pgraph`), and a `Modified` of a flagged shader whose text equals the last one seen becomes `LoadedWithDependencies` **in place** (`MessageMutator`), after the asset events are written and before the gate and the render world's extraction read them. The spike's version drained the queue and wrote the survivors back; a written message has a new id, so a reader that had read it (and every message of the previous frame's buffer, which the drain also took) would see it again. Changing the message needs no rewrite, so the double delivery cannot happen; the tests cover two readers, one before and one after the guard, several events in one frame and the frames after. The no-op guard is on in every `PrismShaderPlugin` app and costs one `clear()` when nothing is flagged.

**Tests added.** `prism_nodes`: `format` (10: canonical round trip, the annotated sample, one edit changes one line, every value kind, errors with line and help, versions and migration), `compile` (21: goldens, §2.6, export, determinism by shuffling, renaming and moving, 27 diagnostic goldens, source map, shape of the output, scopes on random graphs), `perf`, and unit tests. `prism_shader/tests/noop_guard.rs` (4). `prism_asset`: `graph_compile` (4, CPU), `graph_canary` (4), `graph_hot` (9), `graph_load` (7).

**What stays for the next sessions** (beads under prism-c9z, each a dependency of its session):

- G2: the scanner replaces the explicit signature table (and `the_library_table_is_the_wesl_library`); the basic set of §2.4.1 including matrix arithmetic and `Transform` (which retires `ToWorld*`).
- G3: light and ambient chains, `model: Custom | Graph`, `Light` and `Subgraph` kinds (all parse; compiling them is a `graph::contract` error today).
- G4: what a dynamic material cannot hold (`Instance`, `Global`, cube, 3D and array textures, matrix parameters), `double_sided` and the other settings without a `.mat.ron` key, one module per definition for two graphs with the same `name`.
- G6: the Problems list on `GraphDiagnostics`, save-back of `graph:` instances and "Save" of a graph material in the inspector.
- Upstream candidate: Bevy's `extract_shaders` could skip a `Modified` whose source is unchanged (what the guard does for generated shaders).

## Deviations (G2)

Session G2 (prism-c9z.14, "Node library") as built, against the text above. Code: `prism_nodes::{scan, catalog, library}` (Bevy-free; the scanner is the one new dependency, `wgsl-parse`, which `wesl` already uses), the `NodeLibrary` resource in `prism_asset`, the new WESL functions and the annotations of `prism_shader`, `prism_bevy_compat`, `prism_material` and `prism_particles`. Closes prism-c9z.2, c9z.3, c9z.14, c9z.31 and c9z.32; the leftovers are beads under prism-c9z (labels `fase-6,nodes`, c9z.38 to c9z.43), each tied to the session that takes it, listed at the end. Guide: [`guide/shader-graph.md`](guide/shader-graph.md) (how to write a node, the annotations, the library) and the generated [`guide/shader-graph-nodes.md`](guide/shader-graph-nodes.md).

**Results** (Apple M4 Pro, Metal):

- **The palette has 289 nodes** in 35 categories: **90 compiler intrinsics** and **199 library functions** (the proposal said "about 200"). The libraries have 273 functions in 23 modules: 199 are nodes, 57 are hidden helpers (the `hide` of 11 sidecars) and 17 are `@node` but skipped on purpose because a struct input has no port form. The 108 functions of the seven `LIBRARY` modules became 133 (25 new, below); the 68 particle blocks are still 68 (44 nodes) and the 13 vertex hooks of `particles::draw` are hidden. By category: Arithmetic 15, Color 20, Constants 4, Derivatives 3, Interpolation 7, Lighting 8, Logic 7, Matrix 7, Noise 17, Normal 9, Particle Forces 7, Particle Math 7, Particle Orient 4, Particle Over Life 4, Particle Random 10, Particle Shape 12, Powers 7, Quaternion 3, Random 11, Rotation 5, Rounding 7, SDF 20, Scene 18, Scene Light 7, Shaping 7, Sources 3, Space 10, Static 2, Structure 2, Texture 7, Time and View 5, Trigonometry 12, UV 7, Vector 10, View 5. (The categories are finer than §2.4.1's group names; the generated reference lists them.)
- **Annotations change nothing in the compiled shaders**: they are `///` comments, and `lib_math`, `lib_color`, `lib_noise`, `lib_random`, `lib_sdf_uv`, `lib_scene_math`, `scene_material`, `surface_library` and the shading tests pass unchanged. The G1 goldens (`moss_stone`, `wave`, `rock_switches`, `misc`) and the canary (`Tolerance::Exact`, 0/255 on every route) are unchanged too: the defaults of the scanned library are the G1 table's.
- **Scan time** (test `perf`): 22 modules, 3,200 lines, 6.8 ms in release and 12 ms in debug; the plugin scans the built-in modules once per process. Compile time is as in G1 (0.063 ms the sample, 0.34 ms rock-sized, 4.4 ms for 500 nodes).
- **New WESL functions**, each with a test of its values: `math::{posterize, length_squared, project, inverse3, rotate_axis, inverse_transform_point, inverse_transform_direction, tangent_basis}`, `color::{oklab_mix, blend_multiply, blend_screen, blend_overlay, blend_soft_light, blend_add, blend_subtract, blend_difference, blend_darken, blend_lighten}` and `uv::{tiling_offset, unpack_normal, normal_strength, normal_blend_rnm, normal_blend_whiteout, normal_from_gradient, normal_from_height}` on the GPU against a CPU reference (`prism_shader/tests/lib_basic_set.rs`, 79 outputs per input, 512 inputs, **max error 2.4e-6**, limit 1e-5); `scene::{world_to_view, view_to_world, world_to_view_dir, view_to_world_dir, world_to_clip, clip_to_world, delta_time}` as residuals that must be black on the GPU (`prism_material/tests/scene_spaces.rs`: round trips, the camera is the origin of view space and looks down -z, `w` is the distance along the view, a direction keeps its length; 0/255 over 11,444 sphere pixels, with a control that is not black); and `normal_from_height` (derivatives, fragment only) in a surface material against its analytic value (`prism_material/tests/uv_normals.rs`: at most 2/255, mean 0.19; its pure core `normal_from_gradient` is in the kernel test).
- **One node per library function compiles and validates with naga** (`prism_asset/tests/graph_compile.rs`): 155 nodes in the built-in library, 147 compile with their default inputs (a constant for each port that has none), 117 of them (every function of `prism_shader::LIBRARY` that is a node) compose with the real `surface@1` and the real library and validate, and the 8 that belong to the light and ambient stages are refused by the compiler with a `graph::stage` error. The generated `basic_set` golden (126 nodes: arithmetic, rounding, ranges, powers, trigonometry, vectors, matrices, combining, logic, constants, derivatives, space, time and view, color and normals, in the fragment and the vertex chain) is composed and validated under both texture variants.

**§3.2: the scanner.**

- It lives in `prism_nodes::scan`, so `prism_nodes` is no longer dependency-free (G1's claim); it is still Bevy-free. `wgsl-parse`'s span of a declaration starts at its first attribute, and its lexer drops comments, so the scanner reads the `///` run from the source text above (or, between attributes and the `fn`, below) the span. Attribute lines (`@if(..)`) may sit on either side of the docs.
- `@stage` also takes `light` and `ambient` (G3) next to `any`, `fragment`, `vertex` and `compute`; the surface chain refuses `compute`, `light` and `ambient` nodes with `graph::stage`. `@requires` is written `@requires(reads = depth, feature = clearcoat)` (the `|` in §3.2's table is the alternatives, not the syntax). `@param(port, range = a..b, default = x, ui = "color" | "hdr" | "slider", hidden)`: the default is read **by the port's type from the signature** (`4` for an `i32`, `4.0` for an `f32`, `(0.5, 0.5)` for a `vec2`, one number splats into a float vector). `@out(a, b)` splits a vector return or renames a struct's members.
- The scanner is told when an annotation is wrong, as **notes** (`ScanReport::notes`, `NodeLibrary::notes()`): an unknown annotation or key, a `@param` for a port that does not exist, a default of the wrong type, and a body that calls `textureSample` or a derivative without `@stage(fragment)` (the check §3.2 left to naga, which cannot name the node). The coverage tests fail on any note that is not a skip.
- Skips: a function with a struct, pointer or array parameter, a type from another module, a texture with no sampler after it, or no return value is not a node; it is reported as `FnStatus::Skipped(reason)` and in the notes. Struct returns work for a struct of the same module (`ShapeSample`); one from another module is skipped. Entry points (`@compute`, `@vertex`, `@fragment`) are ignored.
- **Sidecar**: `Nodes(module, nodes: [(fn, category, name, keywords, icon, deprecated, stage, description, renamed_from, params, out)], hide)`, read with `prism_nodes::syntax` (the `.pgraph` reader's RON subset, so a sidecar error has a line and column). An entry replaces the annotation's fields one by one and makes a node of a function with no `@node`; `hide` wins over `@node`. `renamed_from` migrates a graph **in memory at compile time**, with a warning on the node (the graph is not rewritten; the next save writes the new path), and `deprecated` is a warning on each call. A sidecar is a `NodeSidecars` resource entry (`register_wesl_sidecar(module, ron)`, a new `prism_shader` API next to `register_wesl_module`) for registered modules, and a `.nodes.ron` file (a new `NodesSidecar` asset) for user files.
- **Coverage test** (§3.2): `prism_nodes/tests/library.rs` (over the files, no Bevy) and `bevy_prism/tests/node_library.rs` (over the real `LIBRARY` constants, `LIBRARY_NODES` tables and `SHADING_MODULES`): every `fn` is a node, hidden or skipped on purpose; the skipped ones are pinned by name (the 16 light functions and `collide::contact`); the light and ambient functions are `Lighting` and `light`/`ambient`, the particle blocks are `Particle ..` and `compute`/`any`.

**§3.2: the `NodeLibrary` resource.** `prism_asset::NodeLibrary` (a shared handle: the loaders and the resource see one library; `snapshot()`, `get`, `errors`, `notes`, `generation`), `NodeLibrarySettings::roots` and `RescanNodeRoots`.

- The built-in modules are scanned **when `PgraphPlugin` is built** (from the crates' own constants, once per process), not when the app is complete: a typed material registered during `build` loads its graph at once, and a loader that ran before the library was filled would fail with `graph::node`. Everything registered with `register_wesl_module` (the particle blocks, a game's modules) is scanned in `Plugin::finish` and whenever `GeneratedModules` changes. `PgraphPlugin::with_library` is now "extra signatures that no WESL describes" and `NodeLibrary::builtin()` and the table test `the_library_table_is_the_wesl_library` are gone (c9z.31).
- The roots are listed by a startup task over the asset source's own reader (memory sources included, no error for a folder that does not exist) and their `.wesl` and `.nodes.ron` files are loaded as assets, so `AssetEvent<Shader>` carries every edit. **A `.wesl` created in a root after startup is not found by itself**: send `RescanNodeRoots` (changing the settings sends one). Polling was left out on purpose (the editor's palette refresh, c9z.39).
- A module is scanned from an event only if it is under a root or a graph imports it, so a `@node` in an unrelated material's `.wesl` is not a node. The graph's loader scans the user modules it calls **before it compiles** (reading them through `LoadContext::read_asset_bytes`, so they stay loader dependencies), which is also how a restart finds a function outside the roots.
- A scan that changes the ports, defaults, stage or requirements of a function (or adds or removes it) queues the graphs that call it for `AssetServer::reload`; a body or doc edit changes no signature and reloads nothing. A graph that called a function that did not exist yet compiles when it appears. A module that does not parse keeps its last good nodes, with the error in `NodeLibrary::errors()` and a `warn!`.

**§2.4.1: which node is which.** Every node of the table is an intrinsic or a library function (`prism_nodes/tests/library.rs` has the table, 125 entries). Where the table left a choice:

- Intrinsics added: `OneMinus Reciprocal Fma Trunc InverseSqrt Exp2 Log2 Asin Acos Atan Sinh Cosh Tanh Degrees Radians FaceForward Transpose Determinant MakeMatrix SplitMatrix Append Bitcast And Or Not Any All Pi Tau E Golden Ddx Ddy Fwidth Time SinTime ViewDirection ScreenPosition Fresnel Transform`; `Mul` over matrices (c9z.32). A matrix goes only to `Mul` (matrix times vector, vector times matrix, matrix times matrix and times `f32`, with no implicit conversion: the sizes must agree), `Transpose`, `Determinant`, `SplitMatrix` and library ports; `Input("world_from_local")` and `("normal_from_local")` work in the vertex chain. A matrix has no `Const` literal, so `MakeMatrix` builds one.
- **Library, not intrinsic**: `Posterize`, `InverseLerp`, `Remap`, `Remap01`, `Smootherstep`, `LengthSquared`, `Project`, `Inverse3`, `Rotate2D`, `RotateAxis`, `RotateX/Y/Z`, `Luminance` .. `Blackbody`, `OklabMix`, the nine `Blend` modes (nine nodes, not one node with a mode), `NormalBlend(Rnm | Whiteout)` (two nodes), the UV nodes, `DeltaTime` and `CameraPosition` (`scene::delta_time` and `scene::camera_position`). `LengthSquared` and `Project` take `vec3` only (WGSL has no overloads; `Dot(v, v)` for the others); a polymorphic library node needs a decision (c9z.42).
- `Color` is not an op: a color is a `Const(Rgba(r, g, b, a))`, the swatch is the editor's (c9z.39). `Time`, `SinTime`, `ViewDirection` and `ScreenPosition` read `in.time`, `in.view_dir` and `in.screen_uv` (`ScreenPosition` is the viewport uv, 0 to 1); `ViewDirection` and `ScreenPosition` are fragment only. `Fresnel(n, v, power)` has `n` and `v` required (a port default is a constant, not an input field) and `power = 5`.
- **`NormalFromHeight(h, p, n, strength)`** returns a **world-space** normal (Mikkelsen's bump mapping of an unparametrized surface from `dpdx`/`dpdy` of the position and the height), so the `normal_space` setting must be `World` when it feeds `SurfaceOutput.normal`; a compile warning for the mistake is c9z.43. `normal_from_gradient` is its pure core.
- Logic: `And` and `Or` write `&&` and `||` over scalars and `&` and `|` over bool vectors, and a logical node inside another is parenthesized (WGSL does not mix `&&` and `||` without parentheses).

**§2.4, §3.4: `Transform(from, to, kind)`.** Three arguments (`Transform(Object, World, Position)`; kinds `Position`, `Direction`, `Normal`), not two: a point, a direction and a normal transform differently. Every conversion goes through world space, so any pair is one or two steps, written with the contract and the library: object to world is `local_to_world`, `local_to_world_normal` or `(in.world_from_local * vec4(d, 0.0)).xyz`; world to object is `math::inverse_transform_point` / `inverse_transform_direction` (affine matrices, with `inverse3`) or the transpose for a normal; view and clip are `scene::world_to_view`, `view_to_world`, `*_dir`, `world_to_clip` and `clip_to_world` (new, over the view's matrices, both backends); tangent space is `transpose(math::tangent_basis(in.world_normal, in.world_tangent)) * v`, with the frame orthonormalized because an interpolated pair is not. What the contract cannot write is an error: object space is `vertex()` only (the fragment has no mesh matrix: `graph::stage`, help "carry the value with a `Varying`"), tangent space is fragment only, object and tangent never meet, clip space holds positions only, a position has no tangent space (`graph::contract`). `ToWorldPosition` and `ToWorldNormal` of G1 are **read as `Transform(Object, World, ..)`** (the writer writes the new op; the input port is `v` now); `ToWorldTangent` is a read error with a help (`Transform(Object, World, Direction)`, `Normalize`, `Combine`).

**A G1 bug, fixed.** A swizzle of arithmetic lost its parentheses: `Swizzle("xyz")` of `a * b` printed `a * b.xyz`. No G1 golden had one (the text of `moss_stone`, `wave`, `rock_switches` and `misc` is unchanged); matrix arithmetic exposed it (`(in.world_from_local * vec4<f32>(p, 1.0)).xyz`). Also, a `Call` of a function that is not a node now says how a function becomes one (or that a sidecar hides it), and `scene.wesl` imports `bevy_prism::compat` (outside post-processing) for `delta_time`, which is the one `scene` function that does not read `view`.

**What stays for the next sessions** (beads under prism-c9z, each a dependency of its session):

- G3: the 16 `light_std` and `shading::*` functions with `LightInput`, `AmbientInput` or `Surface` inputs are `@node` but skipped until the light chains supply those structs (c9z.38).
- G5: the palette (the `Color` swatch entry, a refresh that sends `RescanNodeRoots`, search) (c9z.39).
- G6: scan errors and notes in the Problems list (c9z.40).
- G8: the particle blocks with no port form (`collide::contact`, the curve and gradient tables, the pointer-seed random) (c9z.41).
- G9: polymorphic library nodes (c9z.42) and the world-space bump normal warning (c9z.43).

## Deviations (G3)

Session G3 (prism-c9z.15, "Subgraphs and lighting") as built, against the text above. Code: `prism_nodes::{store, compile::{unit, stage, fix}}` (Bevy-free), `prism_asset::graph::store`, the `shading::brdf::{toon,foliage,cloth}_params` WESL nodes. Closes prism-c9z.4, c9z.15, c9z.33 (except the `Post` and `Particle` kinds, which stay `graph::contract` errors and moved to prism-c9z.44, session G8) and c9z.38; the leftovers are beads under prism-c9z (labels `fase-6,nodes`, c9z.44 to c9z.48), each tied to the session that takes it, listed at the end. Guide: [`guide/shader-graph.md`](guide/shader-graph.md) sections 4 (subgraphs) and 5 (lighting with nodes, a toon light step by step); examples `graph_toon` and `graph_lights` ([`img/v0.7.0/graph_toon.png`](img/v0.7.0/graph_toon.png), [`img/v0.7.0/graph_lights.png`](img/v0.7.0/graph_lights.png)).

**Results** (Apple M4 Pro, Metal):

- **Every pixel comparison is `Tolerance::Exact`: 0/255, 0 differing pixels.** The `MaxDiff` fallback of question 7 was not needed. In `prism_asset/tests/graph_lighting.rs` and in the example scripts: the `Toon` model chosen on the output with `toon_params` against the hand-written `model: Toon` `.mat.ron` and against the typed `shading_toon` golden (SpheresRow, 65,536 pixels, and 3,072,000 in the example); the toon light authored as nodes against the hand-written `light()` it mirrors (three sun directions, a sphere each); the plain `StandardLight` + `StandardAmbient` graph against `model: Lit` (a sphere under two sun directions with the scene's point light and shadows, and SpheresRow). The controls differ: the toon model against `Lit` by up to 198/255 on 16 % of the SpheresRow pixels, the stripes material against the plain one by up to 121/255, a turned sun by up to 228/255 on 37 %.
- **The light follows the sun** (mean luma of the left and right third of a sphere, sun from the left then from the right): toon 0.63|0.37 then 0.37|0.64, painterly 0.52|0.28 then 0.48|0.56 in the example, rim 0.58|0.13 then 0.23|0.60, `Lit` 0.40|0.23 then 0.07|0.36.
- **CPU, no GPU**: the six g3 goldens (subgraph in two materials, toon chain, ambient chain, two materials sharing a light graph, `Custom` forwarding), five previews and a light graph on its own compose and validate with naga against the real `surface@1`, `light@1` and BRDF modules (1 to 2 combinations of defs each). Goldens that call `light_std` (`standard`, `standard_ambient`: the rim and standard examples) import `bevy_pbr` and are validated by the GPU tests, which draw them.
- **Hot reload**: editing a subgraph reloads each graph that uses it once, as a shader (`shader_loads` +1 for each of two materials with different layouts, 1 of 3 pipelines rebuilt each). A broken subgraph keeps the last good shaders and the error names the subgraph's file and line.
- 311 nodes in the palette: 93 intrinsics (`LightInput`, `AmbientInput` and `SurfaceValue` are in the palette now) and 218 library functions (the 16 struct-taking light functions of G2 are nodes, plus `toon_params`, `foliage_params` and `cloth_params`).

**§3.3: subgraphs.**

- The ops are `Subgraph("path")`, `SubInput("name")` and `SubOutput("name")` (one `v` input); the ports and types are declared in `kind: Subgraph(inputs, outputs)`, which G1 already read and wrote. A path is relative to the asset root. A subgraph input has no default (an unconnected one is `graph::input`); a texture input is two parameters, `name: texture_2d<f32>, name_sampler: sampler`, and a subgraph cannot return a texture.
- The compiler reads files through a `GraphStore` (`CompileOptions::store`, `prism_nodes::store`): the loader reads what `dependencies(graph)` names (subgraphs, the shared light graph, the light module) with `read_asset_bytes`, so each is a loader dependency, and asks again until `GraphStore::missing` is empty (a subgraph can call one). Both the `Shader` loader and the material loader do it, so editing a subgraph reloads both sides.
- **Stages are sets of chains.** Each node can sit in some of `surface()`, `vertex()`, `light()` and `ambient()`; a subgraph's stage is the intersection over its live nodes (the §3.3 "strictest stage"), and a call from a chain outside it is a `graph::stage` error that names the subgraph and the node that restricts it. A subgraph with nodes that never share a chain is an error too. Purity is checked by what a node reads from its function (`in`, the varyings, the material's module, `l`, `a`, `s`): `Property`, `Input`, `Varying`, `Time`, `SinTime`, `ViewDirection`, `ScreenPosition`, `Transform` over object or tangent space, the light and surface nodes and a call with an implicit struct are `graph::subgraph` errors inside a subgraph.
- Function names come from the subgraph's `name` (a clash gets `_2`), the struct is `<Name>Out`, an imported library function of the same name is imported under an alias. The lines of a subgraph's function map to the `Subgraph` node that first called it. A diagnostic found in a subgraph carries `GraphDiagnostic::file` (the subgraph's file) and the line of its own node; the registry, the shader errors and the loader's first error use it. Recursion is an error with the chain of files; `Reroute` works in subgraphs and light chains (it is removed before the schedule, as in G1).

**§3.5: lighting.**

- **`StandardLight` and `StandardAmbient` are not new ops**: they are the titles of `Call("bevy_prism::light_std::standard")` and `standard_ambient`, like every other library function. The struct-taking functions (`light_std::{standard, standard_diffuse, standard_ambient, lambert, half_lambert, specular_ggx}`, `shading::brdf::{diffuse_color, f0}`, the light and ambient of `toon`, `foliage` and `cloth`, `sheen_color`, `sheen_roughness`) have **implicit arguments**: the scanner makes a parameter of type `LightInput`, `AmbientInput` or `Surface` an `Implicit` (`CallSig::implicit`, with where it goes in the argument list), not a port, and a call passes the chain's own `l`, `a` or `s`. Which chain a function works in follows from them (a `LightInput` means `light()`, an `AmbientInput` `ambient()`); a light or ambient function with neither (the BRDF terms) works in both; the surface and vertex chains refuse all of them. `what_is_skipped_is_pinned` is now one function (`collide::contact`, G8).
- **`settings.model`**: `Lit`, `Unlit`, `Toon`, `Foliage` and `Cloth` write nothing (the model is a setting of the material; a `LightOutput` in such a graph compiles with a warning that it is ignored). `Custom` needs `light: Wesl(path)`; the wrappers `light()` and, **only when the module declares `ambient()`**, `ambient()` forward to it. The loader reads the module (`store::light_module` parses it with `wgsl-parse` and records which of the two it declares), so a module without `light()` is a `graph::contract` error before the shader gate sees it. `model: Graph` needs one `LightOutput`; with `Graph("path")` an own `LightOutput` or `AmbientOutput` is an error (keep one). A typed host still chooses its model in the derive: the graph writes `light()` and `ambient()`, and `#[material(model = Custom)]` makes the template call them.
- **`toon_params`, `foliage_params` and `cloth_params` live in `bevy_prism::shading::brdf`** (not in the model modules): `brdf` imports nothing from Bevy, while `toon` imports `light_std`, and a user module is part of the prepass shader. They write 1e-6 where the author typed 0, because 0 in `Surface.custom` means "the model's default" (the guide says so). `cloth_params(sheen, roughness)` has no default tied to the base color: leave `custom` unconnected for that.
- **A shared light graph** is compiled in its own unit with the **material's** properties (its own after the material's) and the material's module name, so `light()` reads `<material>::params.bands`. `layout_properties` is the merge (a name both declare is an error naming both files), used by the compiler (`Compiled::layout`) and by the material loader (the layout of a `.pgraph` loaded as a material and of `graph:` instances). The lines of a shared light graph in the source map are named `<light path>:<node id>`. A `kind: Light` or `kind: Subgraph` file compiled on its own gives its functions (for tests and diagnostics); loaded as a material it is an error that says how it is used.
- **Light chain stages**: derivatives (`Ddx`, `Ddy`, `Fwidth`), any `SurfaceInput` read, `Varying`, `Time`, and a `Transform` over object or tangent space are `graph::stage` errors with the "route it through `SurfaceOutput.custom`" help; `prism_nodes::route_through_custom(graph, library, store, node)` makes the edit (pads the value to a `vec4` with `Append`, connects `custom`, reads it back with `SurfaceValue("custom")` and a `Swizzle`, and rewires the light chain's readers) and `node_types` gives the editor the output types. The fix refuses what it cannot do safely (`FixError`: a reader the surface chain shares, several outputs read, `custom` already used). **`SampleTexture2d` is allowed in a light chain and written as `textureSampleLevel(.., 0.0)`**: the light loop is non-uniform control flow, where `textureSample`'s implicit derivatives are undefined. I did not test whether naga would reject the plain `textureSample` there; the level-0 sample is the safe reading of "light chains allow texture samples", and a subgraph with a `SampleTexture2d` is surface-only (use `SampleTexture2dLevel` in a subgraph that a light chain calls). **The `bevy_prism::scene` nodes (`@stage(fragment)`) are refused** in light chains for the same reason (prism-c9z.48 asks for a finer stage).
- **Preview** (`Mode::Preview(node_id)`): a module whose `surface()` is the graph's own (or `default_surface()` for a light graph) with `emissive` set to the node's value, after `l` is synthesised as one directional light (`normalize(0.5, 0.8, 0.4)`, radiance 1, shadow 1, `index` 0) with the sphere's normal, or `a` as the same normal with no occlusion; no `light()` or `ambient()` is written. A node outside the light chains, or a type with no color (ints, bools, matrices), is an error. The thumbnails and the rotate-the-light control are G7's.
- **New diagnostics**: `graph::subgraph` is used (recursion, not found, impure, a declared output with no `SubOutput`, a name that is not a valid parameter), `graph::structure` for the output nodes of each kind, `graph::contract` for a model that cannot be honoured. `kind: Post` and `kind: Particle` still say they arrive with G8.

**The examples are exact because they are written to be.** The toon light divides by pi (`Pi` and `Div` nodes in the graph, `/ 3.1415927` in the hand-written file) as every BRDF does: a light function receives the radiance of the light and multiplies it, and without it the spheres were a flat disc. The hand-written light reads the material's `bands` and `softness` params, like the node light, because a constant in one and a uniform in the other could be folded differently by Metal (not tried: the examples avoid the question). The painterly sphere is subtle next to the others (warm and cool bands on a wrapped diffuse); the rim sphere is the one that shows the node-authored light most.

**What stays for the next sessions** (beads under prism-c9z, each a dependency of its session):

- G5: the palette lists subgraphs with their ports and light graphs; `SubInput` defaults (c9z.46).
- G6: the "Route through custom" button, the Problems list for diagnostics of dependency files (c9z.45).
- G7: previews of light chain nodes in the atlas, value shapes beyond float vectors, the rotate-the-light control (c9z.47).
- G8: the `Post` and `Particle` kinds, still `graph::contract` (c9z.44).
- G9: scene reads in light chains, `renamed_from` in subgraph and light graph files, the host's `model = Custom` in the full guide (c9z.48).

## Deviations (G4)

Session G4 (prism-c9z.16, "Materials-as-data gaps", with prism-c9z.10, c9z.11, c9z.22 and c9z.34) as built, against the text above. Code: `prism_asset` (`dynamic.rs`, `dyn_instance.rs`, `dyn_user.rs`, `save.rs`, `graph/layout.rs`), `prism_nodes` (the new ops, properties and settings), `prism_material` (struct params), `prism_bevy_compat` (the storage bindings of the erased material). Guide: [`guide/materials.md`](guide/materials.md) ("Data in a dynamic material") and [`guide/shader-graph.md`](guide/shader-graph.md) (section 3, "Data"). Example: `graph_data`. The leftovers are beads under prism-c9z (labels `fase-6,nodes`, prism-c9z.49 to c9z.55), each tied to the session that takes it, listed at the end.

**Results** (Apple M4 Pro, Metal, Bevy 0.20.1). Every capability has a typed twin and a `Tolerance::Exact` comparison (0/255, 0 differing pixels) in `prism_asset/tests/dynamic_data.rs` (the dynamic material against the derive) or `graph_data.rs` (the graph against its hand-written twin):

| Capability | Twin | Result |
|---|---|---|
| `#[instance]` in a dynamic material (`DynamicInstance`) | `#[instance]` + `<Type>Instance` | 0/255; module text equal; 200 entities add one draw |
| cube, 3D and 2D-array textures | `#[texture(dim = ..)]` | 0/255 each; module text equal |
| a storage texture a kernel writes (`GpuTexture`) | `#[storage_texture(read, ..)]` | 0/255; the kernel runs before the draw in the same frame |
| enum variant (`Enum(..)`) | `#[variant]` over a `GpuType` enum | 0/255 for each of the three values |
| `globals(..)` | `#[material(globals(..))]` | 0/255, and the image follows the resource |
| matrix param | `#[param]` of a `Mat4` | 0/255; the uniform bytes equal |
| root keys (`features`, `double_sided`, `fog`, `render_method`, `depth_*`, `sort_bias`) | `#[material(..)]` | 0/255; `SurfaceMaterialInfo` equal field by field |
| two definitions with the same name | two typed materials | 0/255; each in its own module |
| a `GpuType` struct param in a typed `.mat.ron` | the same material in code | the uniform bytes equal; one member edits one member |
| a graph with `Instance`, `Global`, cube, 3D and array textures, an enum switch and a feature | its twin `.wesl` + `.mat.ron` | **0/255** (`graph_data`), and the compile golden validates with naga under the three values of the enum and every `HAS_*` |
| a preview material next to the live one | the same graph | 0/255, module `graph_data__preview` |

Hot reload is what it was (`graph_data.rs`, `hot_reload_of_a_graph_with_instances`): a default edit rebuilds 0 pipelines, a second `Instance` is a new definition in the same module that re-encodes every entity, an invalid edit keeps the last good version.

**§2.3 and §5: the `.mat.ron` forms.** The format had no way to say a texture is not a `texture_2d`, a variant is an enum, or a binding is a `GpuTexture`, so it grew forms in the existing grammar: `Cube("path")`, `D3(None)`, `D2Array(..)` around a texture's path; `Storage("rgba8unorm")` and `Storage3d(..)` for a texture a kernel writes (no path, the file only declares it); `Enum(Medium, (Low, Medium, High))` for an enum variant (the value first; the numbers are the indices, no explicit discriminants); `Mat4(c0, c1, c2, c3)` for a matrix (a bare tuple of four columns still reads for a typed `Mat4`); the section `instances: ( wetness: 0.0 )`; `globals: ("weather")` (the `NAME` of the `MaterialGlobals`) and `features: (clearcoat, ..)`, `double_sided`, `fog`, `depth_write`, `depth_test`, `render_method`, `sort_bias` as root keys (an error in a typed file and in a 2D one). A child may set values and images but not change a declared kind. The derive's checks apply (a custom light model takes no `features` and is always forward).

**§5 `#[instance]`: a component by name.** A dynamic material has no Rust type, so its per-entity component is `DynamicInstance(Vec<(String, MatValue)>)`; `update_dynamic_instances` encodes it with the layout of the entity's material (`struct_layout_dyn`, storage rules, the `@size` attributes `struct_decl` writes: the same bytes as the typed component's `auto_pad` twin) into one array per definition module and gives the entity its `MeshTag`. Differences from the typed path: the values are looked up by name and an unset field reads the material's default (the typed component has every field); the array's handle is `instances_handle("dynamic/<module>")`, not `instances_handle(<name>)`, because a typed material and a dynamic one with the same name wrote the same buffer (found by the twin test: the typed array zeroed it); the buffer is allocated in powers of two (at least 4 elements) and the materials of the module are touched when its size changes, because a material's bind group points at the old buffer (a minimum-binding-size validation error otherwise). `DynamicMaterial3d` requires `DynamicInstance`. The `GpuInstances` path is not used (prism-c9z.51).

**§5 textures and `GpuTexture`.** `TextureDecl { dim, storage, gpu }` replaces the bare name; a sampled texture takes two binding slots and a storage texture one, in declaration order (as the derive numbers fields). The erased backend gained `ErasedBinding::Storage` (read-only, vertex and fragment: the instance array at 100 and the globals at 110..) and `ErasedBinding::StorageTexture` (read-only; `storage_texture_format` maps the WGSL format to `TextureFormat`, 17 formats). A material with a texture a kernel writes is a consumer in the compute graph (`sync_dynamic_consumers`, stage `BeforePrepass` for every asset: prism-c9z.53), so the writer is inferred before the draw. A storage texture with no image yet does not prepare (the draw waits), as the typed one cannot exist without a handle.

**§5 globals.** `prism_gpu::globals` has `globals_handle_named`, `globals_slot_def_named` and `globals_shader_defs_named`; a definition's `globals` are bound at 110.. and the two `UInt` defs go in the pipeline key. A graph does not see the Rust struct, so `Global(name, fields: [(name, ty)])` lists the members it reads and `Property("<global>")` has one output per member; the module imports `bevy_prism::globals::<name>::<name>` once, and the global's name is reserved against variables.

**§5 enum variants and `StaticSwitchEnum`.** `Variant(name, values: [..], default: Medium)` (`ty` is `U32` and may be left out); the defs are `NAME` (the index) and `NAME_<VARIANT>` (`shader_def_name`), as `GpuType`'s `ShaderDefSource` writes them. `StaticSwitchEnum("quality")` is **desugared before anything reads the graph** into nested `StaticSwitch`es (the first variant's switch keeps the node's id, the last variant is the `else`), so the emitter, the hoisting and the goldens are the existing ones and the output is the `rock.wesl` style. Its ports are the variants, which only the graph knows: `ops::ports` gives none, which is enough for the compiler and not for the editor (prism-c9z.49). A missing input, a name that is not a variant and a property that is not an enum are errors that list the variants.

**§5 struct params, §2.3 matrices.** `MatType::Struct { name, members }` and `MatValue::Struct` (the members that are scalars, vectors or matrices; padding and arrays are not editable) are read and written by a probe over `GpuStruct` (autoref specialization, as the particle modules do), so no new derive (decision D8). A file may list a subset of the members; a struct in the file that lists fewer members than the value is rewritten whole by save-back. The graph's `Lit::Mat4` is read and written as `Mat4((x, y, z, w), ..)`.

**§5 and c9z.22: the root keys.** They are in `ROOT_KEYS`, read by the dynamic loader (child over parent, graph settings as the base), mapped into `SurfaceMaterialInfo` and written by "Save as". **`save_material` does not edit them**: they are part of the definition (a different one is another pipeline family), so there is no per-asset value to change, and the surgical text edit leaves them as they are (prism-c9z.52). The graph's `settings` gained `fog`, `depth_write`, `depth_test`, `render_method`, `sort_bias` and `features: [..]`. **§3.4: the warning G1 left** for a feature port did not exist in the code (§3.4 described it); it is now a compile warning (`graph::contract`) on a connected `clearcoat`, `anisotropy`, `transmission` or `subsurface` port (and their companions) whose feature is off, for a graph with no host.

**§2.9 and §9.1 answer 14: one module per definition.** `DynamicSurfaceDef` has a `module` next to its `name`: the name is what the user module writes in `import prism_generated::<name>;`, the module is where the layout is generated and what the templates, the pipeline labels, the instance array and the debug id are keyed by. `sync_defs` renames at registration (it has the live assets, which a loader does not): a definition whose module is held by another live asset with another layout becomes `<name>__<id>` (a pure function of the layout; the first keeps the plain module, a layout change of the only user of a module swaps it, as before) and the asset is updated in place. The renamed definition draws with **a copy of the user module** (`dyn_user.rs`): `import prism_generated::<name>;` becomes `import prism_generated::<module> as <name>;` in an in-memory shader `prism_gen/<module>_user.wesl` rebuilt when the original loads or changes (a `.wesl` and the text a `.pgraph` compiles to are the same case; a braced import cannot be rewritten and is an error), with its own templates and validation entry; the gate protects the copy like any shader a pipeline imports. A **preview** material is the same mechanism with the module forced to `<name>__preview` (`DynamicSurfaceDef::previewed`, `DynamicSurfaceMaterial::previewed`), so the editor (G7) draws it next to the live one. `DynamicDefs::conflicts`, `DefConflict` and the warning are gone; the 2D path got the rename too. `SurfaceValidation` entries are keyed by the user module's handle and `UserModuleLayout::material` is the alias the source writes. The graph's `name` defaults to the file stem (`default_name`; the writer leaves a nameless graph nameless).

**Tests and numbers.** `prism_asset/tests/dynamic_data.rs` (26 tests: the twins above, the declarations, the errors, the 2D refusals), `graph_data.rs` (6), `mat_save.rs` (`dynamic_data_save_round_trip`), `hot_reload.rs` (`dynamic_same_name_both_draw` replaces the conflict test), `prism_nodes/tests/data.rs` (11) and the goldens `g4/graph_data.wesl` and `g3/examples/graph_data_glaze.wesl`; the palette has 7 more nodes (311 to 318: the six sampling ops and `StaticSwitchEnum`; [`shader-graph-nodes.md`](guide/shader-graph-nodes.md) is regenerated). `graph_data` (example): five spheres, one material, per-entity wetness and shade, a cube texture built in code, `quality` an enum; its script checks that neighbours differ by their instance values, that swapping the cube moves every sphere and that `quality: High` changes the picture.

**Leftovers** (beads under prism-c9z): prism-c9z.49 (G5: the ports of `StaticSwitchEnum` from the graph's property), prism-c9z.50 (G9: a storage texture as a graph property, `textureLoad` and `textureDimensions` nodes), prism-c9z.51 (G9: the instance array on the `GpuInstances` path), prism-c9z.52 (G6: edit and save the definition-level keys and the instance defaults), prism-c9z.53 (G9: the consumer stage per asset), prism-c9z.54 (G9: `StaticSwitchEnum` in subgraphs and light graphs), prism-c9z.55 (G8: the 3D data in a dynamic 2D material).

## Deviations (G5)

Session G5 (prism-c9z.17, "Editor: canvas") as built, against §4.1, §4.6 and §7. Closes prism-c9z.17, c9z.28, c9z.29, c9z.30, c9z.39, c9z.46 and c9z.49; prism-c9z.7 stays open for G6. The sessions, crates and sizes of §7 are unchanged. Guide: [`docs/guide/inspector.md`](guide/inspector.md) ("Nodes") and [`docs/guide/shader-graph.md`](guide/shader-graph.md) (section 10); example `graph_editor`; screenshots `docs/img/v0.7.0/shader-graph-editor-*.png`.

**What exists.** `prism_nodes::edit` (Bevy-free: ports of every node, the palette and its fuzzy search, cycle check); `prism_inspector_core::graph` (`GraphEditor`, `NodesPanelCommand`, `ApplyGraph`, `PgraphIndex`, and `History<T>`, which moved here from `widgets::editing`, now a re-export); `prism_inspector::widgets::node_canvas` (about 2,000 lines: `geom`, `sync`, `gesture`, `palette`, `wire`; two embedded shaders, `wire.wesl` and `canvas_grid.wesl`); `panels::nodes` (the tab and the overlay). Tests: `prism_nodes/tests/edit.rs`, `prism_inspector_core/tests/graph_editor.rs` (9, one against the pixels), `prism_inspector/tests/node_canvas.rs` (10) and `nodes_panel.rs`, and the `graph_editor` example script (`PRISM_INSPECTOR_CHECK=1`).

**§4.1, the UI-less model**

- The commands built are `Open`, `OpenGraph`, `Show`, `Close`, `AddNode` (a palette key, optionally connected from an output), `AddOp`, `Connect`, `Disconnect`, **`Reconnect`** (moving or deleting a picked-up wire is one step), `SetConst`, `Move`, `Delete`, `Group`, `Undo`, `Redo`, `Select`, `SelectWires`, `SelectAll`, `ClearSelection`. `Promote`, `Copy`, `Paste` and `Save` are G6's (prism-c9z.56 to c9z.58); `Group` is in the model and has no visual yet.
- **Every command that changes the graph's meaning compiles it the way a save and a reload would**: the canonical text is written and read back (so each node knows its line), then compiled with the library and a `GraphStore` made of the open sessions' edits and the index of `.pgraph` files. `Session` keeps the types of every wire, the diagnostics, the text and the key of the last good compile; moving a node, selecting and grouping compile nothing (test: the move leaves `compiles` where it was).
- **`node_types` became `type_check`** (`node_types` is kept): it also returns the diagnostics of the type pass on *every* node, including the ones no output reads, which a compile skips. Without it a wire that does not type on a node nothing reads was accepted silently. A `Connect` is refused (and is not a history step) when the port does not exist, when the wire would close a loop (`would_cycle`), when the static check says the input does not take the type, or when the type pass then reports a new `graph::type` error on that very input (a `vec2` on `Mix.b` next to a `vec3` on `Mix.a`); the message is the diagnostic's. A converted wire is accepted and shows a badge (`f32 → vec3`).
- **`ApplyGraph`** replaces the graph's `Shader` asset (the handle the asset server has for the path, with the loader's `file_dependencies` kept) when the compile has no error and its key differs from the last applied one, and records the compile in the `GraphRegistry` (`record_edit`, new, does not count as a load) so the diagnostics, the `ShaderError`s and the source map follow the shader that was applied. A graph nothing loaded as a shader is compiled but has nothing to replace. The no-op guard of G1 makes the rest: the test moves a node and counts 0 replacements; the pixel test (a grey sphere turned red by a Color node, a Mul and a wire; undoing the three steps gives back the grey **exactly**) goes through the real gate and pipelines.
- **`History<Graph>`**: 100 steps, a gesture is one step (a drag sends `Move { is_final: false }` per frame and one final; only the first change of a gesture clones the graph). **Measured: cloning a 500-node graph takes 0.10 ms in a debug build** (about 1/160 of a frame); opening it (write, read back, type, compile) takes 5.2 ms in debug; a 201-node graph, 1.44 ms in release (below the §4.6 target of 20 ms for 500). The §4.1 question "does cloning stay well under a frame" is answered: yes, by two orders of magnitude.
- `prism_inspector_core` now depends on `prism_nodes` and on `prism_asset` with the `graph` feature (the inspector already implied it through `bevy_prism`'s `assets`).

**§4.1, the canvas** (all of the interaction table of §4.1 except what G6 owns: Cmd + `D`, Cmd + `C`/`X`/`V`, Cmd + `G`, the double-click on a wire, Cmd + `S`)

- **Hit testing is entirely on the CPU, from the layout, and every node and wire entity is `Pickable::IGNORE`** (prism-c9z.29, c9z.30). The viewport is the only thing the pointer hits, so a press always knows what it is over: `geom::hit_test` answers port, node, wire (a 32-segment distance to the same Bezier the shader draws, with a tolerance of 6 screen px), then empty. This also made G0's gotcha disappear by construction. The press gives its position as `hit.position` (normalized to the viewport) and a drag gives its distance from the press. G6's controls inside a node will be real widgets, which the viewport's observers skip (they act only when the event started on the viewport itself).
- **A zero-size node carries the `UiTransform`**: it scales about its own origin, so `screen = zoom * p + offset` exactly and graph_view's 4000 px "half" correction is gone.
- **Zoom policy** (prism-c9z.28) as measured in G0: `UiTransform`, 0.25 to 2 (3 on a scale-factor-2 display), a node is its title bar below 0.4 (`Display::None` on the body, no spawning), and the wires and ports are not hit while collapsed (select, move and delete still work).
- **Wires**: one `UiMaterial` node each (the G0 shader), only the ones whose box touches the view (expanded by 160 canvas units) exist; a wire that is off screen is not an entity. A horizontal wire has a zero-height box: the cull pads it. **Node boxes are not culled** (every node exists, as in G0): prism-c9z.62 (P4, G9) if graphs of 400+ nodes matter.
- A node box is rebuilt only when its signature (what it shows) changes; a move only changes its `left` and `top`. A **closed canvas despawns everything** (a hidden tree still cost +0.2 ms of systems at 200 nodes) and the next open builds it again, restoring the view of that graph.
- **The dot grid** is one `UiMaterial` whose uniform is the view.
- **Palette**: `edit::palette_items` lists the intrinsics, the library, the subgraphs under the asset roots (with their ports, prism-c9z.46), one entry per property of the graph (`Property: tint`, `Switch: quality` for a bool or an enum variant), the fields of the contract's inputs, the constants including **Color** (a `Const(Rgba)` with an sRGB swatch, prism-c9z.39) and the output nodes the graph's kind allows and does not have. 338 entries for an empty surface graph with the built-in libraries. **Refresh** sends `RescanNodeRoots` (and a rescan of the `.pgraph` files) and the list rebuilds when the library's generation or the index's changes. The type filter of a dropped wire keeps the entries that have an input the type fits. **Light graphs are not palette entries** (they are not nodes: a material names one with `settings.model: Graph("path")`); the picker for that setting is part of editing the settings, prism-c9z.57 (G6).
- **`StaticSwitchEnum`** (prism-c9z.49): the ports come from the graph's `Variant` property (`edit::input_ports`), and `type_check` types the node as the nested switches it compiles to.
- The Nodes tab makes **nine tabs**; their horizontal padding went from 10 to 7 px so that VFX still fits the 560 px column.

**Things G5 found**

- A popup inside an overlay needs a **global** z-index above the overlay's own (900); a local index, or a global one below 900, draws it *under* the overlay's background. The tab, the palette and the marquee had it wrong, and the screenshots showed it (the tests could not).
- Up and Down never reach an ancestor of a focused text input (it consumes them as caret movement; Enter and Esc do propagate), so the palette reads those two keys from `ButtonInput<KeyCode>`.
- `PointerClick` also fires after a drag (the release is on the same entity): the canvas remembers that a drag happened and ignores that click.
- A press landed on a node by **index** into the layout, and the selection it then caused re-sorted the layout (selected nodes are last, so they are hit first): the gesture then moved the wrong node. Gestures hold ids.
- `ComputedNode::inverse_scale_factor` does not include `UiScale`; with the examples' presentation (scale factor 1 and the display factor as `UiScale`) the viewport's size must be the physical size over the target's scale factor times `UiScale`. The canvas does that.
- A screenshot of the presentation image shows the state a few frames earlier: a script that closes the palette in the same step it screenshots it shoots the closed one.

**§4.6, performance** (release, M4 Pro, `AutoNoVsync`, 240 frames per row, the inspector open on the Nodes tab; `graph_editor` with `PRISM_GRAPH_BENCH=1`; a synthetic graph of 200 `Mix` nodes and 218 wires, each node three input rows and one output, about 8 UI nodes per node box, so lighter than G0's boxes with a number and a text input; maximized overlay, 1400 x 860 logical)

| Scenario | Main-world CPU (ms) | Over the inspector alone | Frame (ms) | G0, over an empty canvas |
|---|---|---|---|---|
| inspector alone (canvas closed) | 1.70 | | 2.13 | |
| graph open, canvas closed | 1.65 | -0.05 | 2.07 | |
| canvas idle, fit (zoom 0.25, collapsed) | 1.92 | **+0.22** | 2.40 | +0.34 (idle 3.12 ms) |
| canvas idle, zoom 0.5 (half the graph, expanded) | 1.98 | +0.28 | 3.32 | |
| canvas idle, zoom 1.0 | 1.92 | +0.22 | 2.83 | |
| **panning every frame** | 2.01 | **+0.31** | 2.87 | +0.38 (3.81 ms) |
| **zooming every frame** | 1.93 | +0.23 | 3.78 | +0.39 (3.17 ms) |
| canvas closed again | 1.66 | -0.04 | 2.07 | |

The target (at most 1 ms more CPU per frame than the inspector alone) **holds with a factor of three**. Whole-frame time grows with what is on screen (the UI extraction and the GPU), +0.3 to +1.7 ms over the inspector alone, like G0. **Entities**: the inspector alone is 1,927; with the canvas open and the whole graph framed 5,313 (201 node boxes and 225 wires: 3,386 for the canvas, **about 16 per node** with its wires, against G0's 30 with Feathers inputs; 6,517 in all in G0, which had no inspector). Compile of the 201-node graph, 1.44 ms.

**§7: what G5 leaves for the next sessions** (beads under prism-c9z, labels `fase-6,nodes`)

- G6 (prism-c9z.18): the node's controls inside the box (the input rows are `PortRow` slots; constants are text for now, `SetConst` is a command) and Promote (prism-c9z.56); editing properties and settings, with the layout change reaching the dynamic material's `GraphSeed` (prism-c9z.57); Save and save-back (`Session::dirty` and `mark_saved` are ready), the Problems and Code views (`Session::diagnostics`, `NodesSections`), the clipboard, groups, comments and reroutes on the canvas (prism-c9z.58); hand-written light modules in the editor's store and recompiling the users of an edited subgraph (prism-c9z.59); a UI check with real `PointerInput` (prism-c9z.60).
- G7 (prism-c9z.19): the previews go in the node body and `NodesSections::preview` (prism-c9z.61).
- G9 (prism-c9z.21): a visibility cull of node boxes (prism-c9z.62).

## Deviations (G6)

Session G6 (prism-c9z.18, "Editor: tools") as built, against §3.1, §3.4, §4.1, §4.4 and §7. Closes prism-c9z.18, c9z.7 (the editor), c9z.35, c9z.40, c9z.45, c9z.52, c9z.56, c9z.57, c9z.58, c9z.59 and c9z.60. The sessions, crates and sizes of §7 are unchanged. Guide: [`docs/guide/inspector.md`](guide/inspector.md) ("Nodes", with the keys table) and [`docs/guide/shader-graph.md`](guide/shader-graph.md) (section 10); examples `graph_basics` and `graph_editor`; screenshots `docs/img/v0.7.0/shader-graph-editor-{controls,problems,code,groups}.png` and `shader-graph-basics-look.png`.

**What exists.** `prism_nodes::{fragment, edit}` (copy, paste, promote, rename, reroutes, property constructors; Bevy-free); in `prism_inspector_core::graph` the commands of §4.1 that were missing, `controls`, `problems`, `code` and `properties` (the controls, the Problems list, the Code view and the property and settings edits as plain data), the save, the clipboard and `ApplyGraph` under the live-compile policy; in `prism_asset` `reseed_material`, `swap_materials`, `library_problems` and the save-back of `graph:` instances; in `prism_inspector` `widgets::node_canvas::controls`, the groups, notes and reroutes on the canvas, and `panels::nodes::tools`. Tests: `prism_nodes/tests/fragment.rs` (9), `prism_inspector_core/tests/graph_tools.rs` (17, no UI) and `graph_apply.rs` (4, against pixels and pipelines), `prism_asset/tests/graph_save.rs` (2), `prism_inspector/tests/node_canvas.rs` (+4), `node_canvas_pointer.rs` (4, real `PointerInput`) and `nodes_panel.rs` (+3), and the two example scripts.

**§9.1 answer 15, the live-compile policy: the debounce is on the *apply*, not on the compile.** A command still compiles at once (a compile is 0.4 ms for a small graph and 1.4 ms for 200 nodes in release), so the types, the diagnostics, the badges and the Problems list are immediate; what waits 175 ms after the last change is `ApplyGraph`, which replaces the `Shader` and the materials (that is where the macOS hitch is). A **value edit** (a param's default, a range, an instance default) is applied at once: the material is rebuilt from the new seed and, with the same definition id, it is a uniform write (0 pipelines, tested). `GraphEditor::{debounce_secs, paused, clock}` hold the policy; `NodesPanelCommand::{FlushCompile, SetPaused}` are the commands. **A graph with errors applies nothing** (neither shader nor layout): the last good version keeps drawing, and the errors are recorded once the debounce is over. Save applies what waits (so the file watcher's echo carries the text the shader already has).

**§3.4, a layout change reaches the dynamic material as a new definition, atomically.** `reseed_material(old, old_seed, seed)` builds the new material from the graph's `GraphSeed` (the same function the loader uses) and keeps what the user set on `old`: a value that differs from the old default (an override, a Materials-panel tweak), the textures, a changed blend. `swap_materials` then registers the new generated module **before** it replaces the material, so Bevy hears of both in the same `PostUpdate` (a file reload makes the material change a frame before the module, see below). The materials that follow a graph are every `DynamicSurfaceMaterial` whose definition's shader is the graph's path: a `.pgraph` loaded as a material and every `.mat.ron` with `graph:`. Only a graph that owns its layout (no host, `kind: Surface`) has a seed. **Found and fixed:** replacing the generated module in place makes Bevy re-queue the pipelines of the *old* definition under their old layout; with the old uniform size as `min_binding_size` that recompile fails wgpu validation and the app quits (any layout change that grows the uniform past a padding boundary did it, from a file reload as well). The erased material's uniform layout has no minimum binding size now (`prism_bevy_compat::dynamic_material::layout_for`); the size is checked at draw time against the buffer of the definition that draws.

**Not fixed (prism-c9z.63, G9).** A **file reload** (not the editor) of a graph or `.mat.ron` whose uniform *shrinks* still has the one-frame race (the new material with the old module: "buffer bound with size 8 where the shader expects 32", the app quits). The editor never has it. It is older than G6 (the proposal's own "hot reload of a layout change" row); the fix is to register the definition earlier than `sync_defs`.

**§3.1, subgraph and light-graph users recompile (c9z.59).** After a graph is applied, `dependents` finds every graph (open in the editor or a file of the index) that names it through `dependencies` (a fixed point, so a subgraph of a subgraph reaches the material) and recompiles it: an open one with its edits, a file with the index's copy and the open sessions' edits, applying its `Shader` and materials if something loaded them; a user that stops compiling keeps its last good version and gets the errors. The hand-written light module of `light: Wesl(..)` is read by the index (a `.wesl` that declares `light()` or `ambient()`) and put in the store, so a `Custom` graph compiles in the editor.

**§4.1, copy and paste: the fragment is a graph text.** It is a `.pgraph` that holds the selected nodes, the wires between them (a wire to a node that was not copied is dropped), the constants, the groups inside the selection and **the properties the nodes read**, so the same reader validates it (a text that is not a graph, has no node, more than 2000 nodes or an output node is refused with the reader's own error) and a paste into another graph adds the missing properties (one that exists is kept, whatever its type: the compile says on the node). Outputs are never copied; ids are remapped to free ones; the fragment's top left corner lands at the pointer (snapped). Cmd + `D` is a copy and paste 24 units down and right. `bevy/system_clipboard` is on under `inspector` (`bevy_prism`'s feature and `prism_inspector`'s dependency; `arboard` was in `Cargo.lock`); `GraphClipboard { system: false }` keeps tests and the example check away from the machine's clipboard.

**§4.1, save and the canonical writer.** `GraphEditor::save` takes the writing as a closure (the app's `save_graphs` system gives it the `MatSaveStore`, which is atomic as `<file>.tmp` then rename; `FileStore` now appends `.tmp` instead of replacing the extension), and a Save as a new path is a new session. A file read with `//` or `/* */` outside its strings is flagged on open; its first save drops them and says so once in the session's notice (`has_comments`). **Save-back of `graph:`** (c9z.35): `save_material` now compares against the graph's own defaults (and the parents of the chain), so a `.mat.ron` instance writes only what differs; `save_material_as` of a graph material writes `graph: "path"` and only the differences. The Materials panel's button for a `.pgraph` material is "Save as instance...". Editing and saving the root keys and the definition (c9z.52) is the settings editor: `SetSettings` replaces the graph's settings and the layout swap carries them to the material.

**§4.4 and §3.1, Problems.** The list reads the open session's diagnostics (not only `GraphDiagnostics`, which waits for the debounce), `GraphDiagnostics` for the errors of the generated text that `map_shader_errors` turned into a node (`graph::wesl`), the diagnostics of every file in the dependency closure (an open session's own first, else `GraphDiagnostics`, plus an index file that does not parse) and `library_problems`. An entry keeps the file of its diagnostic: clicking selects and frames the node of the open graph, or opens the other file and selects the node there once it is open. The library's scan errors and notes are also raised as `ShaderError` (`node::scan`, once each, at the module's file and line; the notes of the built-in libraries are not raised or listed: they are curated, and there are hundreds), and a failed scan now counts as a change of the library (`generation`). "Route through custom" is offered on a `graph::stage` error whose help names `SurfaceOutput.custom`; a refusal (`FixError`) is shown as the reason.

**§4.1, the Code view** marks lines through `SourceMap` and, for a node the compiler merged (same op, same inputs: `merge_classes`, an approximation of the compiler's hash-consing), the lines of the representative, so every node of the group lights the same lines. It shows the last good compile and says when the graph has errors now. It lists the first 500 lines (prism-c9z.66).

**Canvas.** `ROW_H` went from 20 to 24 so that a Feathers number input (24 px) fits a row; a box has the controls its shape allows (a number or a color on the row of an unwired input, a `Const`'s value on the first row, a vector, the mask, the condition and the property on a row under the ports) and the node is rebuilt only when the **shape** of its controls changes, never for a value, so a number being dragged is not rebuilt under the pointer (a widget ignores the model for 6 frames after an edit and while it has the focus). Group frames are derived (`geom::group_rect`), hit only on their title bar (the inside of a frame is still empty canvas, for the marquee), drawn behind the wires; notes are hit anywhere and have a resize corner; the selection gained `group` and `comment` (by index: any edit that could move the indices clears them). A press on a control selects its node. A node and a port with a problem get a badge and a red ring. **The tab edits what the box has no room for** (labels, vectors, the whole of the properties and settings) with the same widgets (`ControlTarget` covers a node's controls, a property's parts, the settings, the graph's name, a group's title and color, a note's text).

**What G6 found in G5.** (1) The canvas measured its viewport as the physical size over the target's scale factor **times `UiScale`**, but `ComputedNode::inverse_scale_factor` already includes `UiScale`: at a `UiScale` above 1 the canvas believed its viewport smaller than it is (the G5 note saying the opposite was wrong; the examples' presentation has a `UiScale`, so G5's graphs were framed into the top left quarter of the screenshots). `tests/node_canvas_pointer.rs` (prism-c9z.60) drives the canvas with real `PointerInput` messages at scale factor 2 with a `UiScale` of 1.5 and covers the viewport's size, the hover map, a click, a drag at two zooms (the distance in canvas units), a wire and the wheel. (2) The layout swap race above.

**Smaller deviations.** Notes are edited in the tab (one line) and nodes are labeled in the tab, not in place (prism-c9z.64); `N` and the overlay's **Note** button make a note. `Properties` lists a `Global`'s members read-only (prism-c9z.67). The example scripts cannot press Save on a committed graph: `graph_editor` never saves, `graph_basics` works in a temporary copy of the assets folder (`AssetPlugin::file_path` and a `MatSaveStore` pointing there, removed at exit). The `graph_basics` hot reload is `AssetServer::reload` after editing the saved copy (no file watcher feature needed). A `PgraphIndex` scan reads `.wesl` files too (those that mention `fn light` or `fn ambient`).

**§7: what G6 leaves for the next sessions** (beads under prism-c9z, labels `fase-6,nodes`)

- G7 (prism-c9z.19): the Code view and the Problems list as virtual lists with collapse toggles (prism-c9z.66), next to the previews (prism-c9z.61).
- G8 (prism-c9z.20): the members of a `Global` and a subgraph's ports in the tab (prism-c9z.67).
- G9 (prism-c9z.21): the uniform-shrink race of a file reload (prism-c9z.63), editing notes and labels on the canvas (prism-c9z.64), a live index of light modules and dependency files (prism-c9z.65).

## Deviations (G7)

Session G7 (prism-c9z.19, "Preview") as built, against §3.5, §4.2, §4.6, §9.1 (answer 12) and §7. Closes prism-c9z.6, c9z.19, c9z.47, c9z.61, c9z.63 and c9z.66; the leftovers are beads under prism-c9z (labels `fase-6,nodes`, c9z.68 to c9z.73), each tied to G8 or G9, listed at the end. Guide: [`guide/inspector.md`](guide/inspector.md) ("Nodes", "Previews") and [`guide/shader-graph.md`](guide/shader-graph.md) (section 10, "Previews: seeing each step"); example `graph_editor` ([`img/v0.7.0/shader-graph-preview-chain.png`](img/v0.7.0/shader-graph-preview-chain.png), [`-large`](img/v0.7.0/shader-graph-preview-large.png), [`-node`](img/v0.7.0/shader-graph-preview-node.png)).

**What exists.** `prism_nodes::compile::preview` (`Mode::Preview(nodes)`, the atlas module; `Mode::PreviewNode(id)`, one node into `emissive`; `Compiled::previews`, a reason for every node without a thumbnail); `prism_asset` (`DynamicSurfaceDef::as_preview`, `register_preview`); `prism_inspector_core::graph::preview` (`GraphPreviews`, `PreviewCommand`: the atlas scene, the debounce, the materials, the cap, the light, the sphere's target); in `prism_inspector` the eye, the thumbnail slot and the size and shape buttons on the canvas (`node_canvas::{geom, sync, gesture}`) and the tab's Preview section (`panels::nodes::preview`). Tests: `prism_nodes/tests/preview.rs` (11, text goldens in `tests/golden/g7`), the atlas through naga in `prism_asset/tests/graph_compile.rs` and `graph_lighting.rs`, and `prism_inspector_core/tests/graph_preview.rs` (6, on the GPU), plus the `graph_editor` script.

**The test the author asked for passes bit for bit.** A chain of the author's steps (the UV, `TilingOffset`, a texture sample, an overlay blend, the luminance, `Posterize`, a normal made from them; `tests/golden/g7/texture_chain.pgraph`) on a 64 px texture: **every tile differs from the previous one by 3,927 to 4,096 of its 4,096 pixels**, and **every tile equals a reference render of that sub-expression with `Tolerance::Exact`** (0 pixels differ in each of the 8; the reference is a graph that draws just that node, on a quad that covers a 64 px target exactly). The same chain is the screenshot with a thumbnail on every node.

**Measured** (Apple M4 Pro, Metal, release, `PRISM_PREVIEW_BENCH=1`, a synthetic graph of 32 nodes in view with an `fbm3`, 240 frames a row, main-world CPU from `First` to `Last`):

| §4.6 target | Result |
|---|---|
| 1 pipeline compile per structural edit | **1** compile and 1 new text for the first draw of 32 nodes, **exactly 1 more** (and 1 new text) for one `Const` edit; 0 for a value, a move, a size, a shape, the light (tests count the pipelines of the preview material: 1 per mesh kind, never per node; a burst of edits is one compile) |
| at most 0.3 ms of GPU for 32 visible nodes with an `fbm3` | **about 0.05 ms** for the 32 tiles (their draws and their pixels), measured by drawing the atlas from 60 cameras at once and taking the difference with the same cameras on an empty layer (`measure_the_gpu_cost_of_the_atlas`, an ignored release test): Metal gives no per-pass timestamps here (`TIMESTAMP_QUERY_INSIDE_ENCODERS` is unsupported), so Bevy's `elapsed_gpu` diagnostics do not exist. **An active atlas camera itself costs about 0.5 ms per frame** (the same 60 cameras with nothing to draw), which is why the atlas is drawn only for a few frames after a change |
| 0 when the canvas is closed | **0 tiles, the camera off, 0 compiles, 0 draws** (test: edits while closed compile nothing); main-world CPU 2.1 ms with the graph open and the canvas closed against 1.9 ms for the inspector alone |
| the editor's extra main-world CPU | canvas open, 32 nodes in view, previews off: 2.3 to 2.4 ms (inspector alone 1.9, so +0.5, G5's +0.2 to +0.3 plus the box's eye); previews on and settled: 2.7 to 2.8 ms (+0.3 to +0.4 for the slots); atlas drawn every frame: 2.6 to 2.9 ms |

**§4.2, the design as built.** One pipeline per graph, a `switch` over `in.tag` whose cases each evaluate one node (with that case's common subexpressions; nothing is shared across cases), an 8 by 8 atlas, one orthographic camera on its own layer (29), one quad or sphere per node with `MeshTag(tag)`, `ImageNode` and `rect` in the node box. What differs:

- **`Mode::Preview` takes a list and `Mode::PreviewNode` is the single node.** G3's `Mode::Preview(String)` is now `Mode::PreviewNode(String)` and works for every chain, not only the light ones (the sphere's "Preview this node"); its goldens only gained the line that zeroes `base_color`.
- **`Unlit` draws `base_color + emissive`**, so a preview writes `s.base_color = vec3(0.0)` after the graph's own surface chain (found by the first pixels: an all-white atlas).
- **Nodes no output reads have thumbnails.** `prepare` types the nodes a preview asks for one at a time, so one that does not type, or whose subgraph does not compile, costs only its own thumbnail (`Prepared::bad`) and not the others'.
- **No thumbnail, and why** (`NodePreview`, shown on the slot): an output node, a `Varying`, a vertex-chain node, an input of `vertex()`, `Ddx`/`Ddy`/`Fwidth`, a library function with `@stage(fragment)` (`triplanar_sample`), a function that `@requires` a scene read, a matrix, a cube/3D/array texture, a node with several outputs. A `Post`, `Particle`, `Light` or `Subgraph` graph and a graph with a typed host have none at all, and the tab says so (`ThumbStatus::Unsupported`). A switch on the tag is not uniform control flow, so **a texture sample takes a level** (the mip a 64 px tile reads of the texture, `pv_lod`) and the derivative users are left out (naga accepts them, Tint would not: c9z.70).
- **An integer is a color per value and a bool is black or white** (c9z.47); a `vec4` is over a checkerboard; a texture node is the texture at the tile's `uv`; **the orange "band" is a diagonal hatch** over the pixels outside `[0, 1]` (a fragment cannot see its neighbours to draw a band along the top of the tile).
- **The light is a uniform.** `CompileOptions::preview_light` makes a light node's `l.L` read `<module>::params.pv_light` (the preview material declares it), so rotating the light is a uniform write; the default text keeps the constant `normalize(0.5, 0.8, 0.4)` (G3's goldens).
- **The tile size is 64 px, or 128 px for the whole atlas while any large thumbnail is shown** (the camera's viewport is 512 or 1024 px of a 1024 px image); a large thumbnail is drawn at 160 logical px.
- **The atlas is drawn whole, until its tiles are drawn with a ready pipeline and a few frames more after a change, not tile by tile** (it was a fixed 24 frames, which left every thumbnail black when the pipeline took longer: prism-c9z.82; readiness is mirrored from the render world, with an 8 s cap that warns) ("only the dirty tiles are redrawn" is by atlas: the camera is off when nothing changed). Bevy's view targets do not keep their contents between frames, so a partial redraw would clear the other tiles; a `Screenshot` of the atlas image also reads zero while its camera is off, so the tests and screenshots turn on `PreviewCommand::SetContinuous`. The node boxes' `ImageNode` does show the last drawn tiles with the camera off (the screenshots were taken long after the atlas settled). A graph that reads `Time` shows the frame of its last change (c9z.71).
- **Instances read their default** in a thumbnail (a tile's tag is its place in the atlas, not an instance slot), and the preview materials (`prism_gen/<name>__preview_user.wesl`, `<name>__node`) are not listed in the Materials panel.
- **The eye defaults to open** for every node that has a value worth a picture (not outputs, constants, reroutes, or a property that is one number), so **boxes grow by 70 px and old layouts overlap** (c9z.72). The choices (eye, size, shape, light) are session state, not saved in the `.pgraph` (c9z.68).
- **Pan and zoom** report the nodes in view (a quarter of the view more on every side, the selection first, then the nearest to the center) at most 32; a node that enters the view with no tile compiles the preview once the view has been still for 200 ms (the module's cases are the nodes in view, and tags stay with their node while panning).

**The material sphere** is the Materials panel's scene, shared (`MaterialPreview`, camera inactive when hidden); the Nodes tab asks for the material that follows the open graph (or one made from the graph's seed when none does, which `ApplyGraph` then keeps in step like any other), and "Preview this node" swaps in `<name>__node` until it is cleared.

**prism-c9z.63, the crash, root cause and fix.** The loader puts a reloaded material into `Assets` in `PreUpdate`, its `Modified` event is written in `PostUpdate`, and `sync_defs` registered the new generated module **after** that flush, so the module's own `Shader` event reached the renderer a frame later: for that frame a material whose uniform had shrunk was drawn with the old module (`bound with size 12 where the shader expects 32`, and Bevy quits). It reproduced with a graph whose params go from 32 bytes to 4. `sync_defs` now finds the assets whose definition nobody registered (when `Assets<A>` changed) and runs **before** `AssetEventSystems`, so the module's and the material's events leave in the same flush, for a file reload as for the editor; the regression test is `a_layout_that_shrinks_on_a_file_reload_never_draws_with_the_old_module`.

**prism-c9z.66.** The Code view is a `virtual_table` of every line (no 500-line cap, a bar in the first column marks the selected node's lines, and it starts at the first one), the Problems list is a `virtual_table` of every problem (no 60-entry cap) with the selected problem's detail (message, help, Open, Route through custom) in a card under it, and Properties, Settings, Problems and Preview have Hide/Show buttons. The old "Select node ..." button of each card is the row click.

**What G7 leaves for the next sessions** (beads under prism-c9z, labels `fase-6,nodes`):

- G8 (prism-c9z.20): thumbnails of `Post` graphs on a synthetic source, and of particle graphs (prism-c9z.73).
- G9 (prism-c9z.21): saving the thumbnail choices in the file (prism-c9z.68); thumbnails for matrices, cube/3D/array textures, shared light graphs, light graphs and subgraphs on their own (prism-c9z.69); derivative users (prism-c9z.70); a per-tile redraw and animated `Time` nodes (prism-c9z.71); the texture LOD by tiling and the layout of boxes that grew (prism-c9z.72).

## Deviations (G8)

Session G8 (prism-c9z.20, "Targets: post and particles") as built, against §2.4, §2.9, §3.4, §4.2, §6 and §8. Code: `prism_nodes::{host, compile::target}` (Bevy-free), `prism_asset::graph::hosts`, `bevy_prism::graph_hosts`, the editor in `prism_inspector_core::graph`. Closes prism-c9z.20, c9z.41, c9z.44 and c9z.67; prism-c9z.55 and c9z.73 are **not delivered** and move to post-v0.7.0 (below). Guide: [`guide/shader-graph.md`](guide/shader-graph.md) §11, [`guide/post-processing.md`](guide/post-processing.md) §6; examples `graph_post` ([`img/v0.7.0/graph_post.png`](img/v0.7.0/graph_post.png)) and `graph_particles` ([`img/v0.7.0/graph_particles.png`](img/v0.7.0/graph_particles.png)).

**Results** (Apple M4 Pro, Metal):

- **`graph_post`: the graph's vignette equals the hand-written one, 0 of 3,072,000 pixels differ** (`Tolerance::Exact`, no fallback needed); the same in `tests/graph_targets.rs` on `SpheresRow`. The controls differ (another intensity: 3,050,289 pixels; no effect). Changing a graph `#[param]` creates no pipeline (`prism_post_*` 2 before and after, like a hand-written effect).
- **`graph_particles`: the same particles.** The graph and its WESL twin run from one seed: 733 born and 524 alive in both at frame 170, and every attribute range read back from the GPU buffers is equal (`pos.y` [0, 3.965], radius [0.033, 1.435], `vel.y` [0.176, 1.935], age [0, 2.717], life [1.922, 2.879] = 2.4 s x [0.8, 1.2), size [0, 0.12], color red [0.211, 1] and alpha [0.013, 1]). `ParticleSim` (`tests/graph_targets.rs`) is stricter: 600 particles after 1 s, **bit for bit** equal in a canonical order, in two apps.
- The generated `post()` and `update()` are in the guide and in the goldens `prism_nodes/tests/golden/g8/`.

**§3.4, the format.** New ops: `PostOutput` (one port, `color`), `SpawnOutput` and `UpdateOutput` (one port per attribute), `Attribute(name)`, `Curve(name)`, `Gradient(name)` (one input, `t`) and `PlayerParam(name)`. New properties `Curve(name, ty)` (`F32`, `Vec2`, `Vec3`) and `Gradient(name)`: the graph does not see the Rust type, so it declares the tables it reads, as `Global` declares its members. **`kind: Particle` carries the layout** (`Particle(layout: "prism_generated::ember::Ember", attributes: [(name, ty), ..])`; no `layout:` is `bevy_prism::vfx::Particle`), because the ports of the output nodes and the import of the struct have to be known to a pure compiler. `Kind::Particle` became a struct variant. `host:` is required for both kinds (`graph::contract`: there is no dynamic post effect or particle module, and a hosted graph asked for as a material says so). `Input("life01")` is `life01(in.particle)` in `spawn()` and `life01(p)` in `update()`, not a field.

**§3.4, how the hooks are written.** `spawn()` is `var p = in.particle; p.<attr> = ..; return p;` and `update()` is `var q = p; q.<attr> = ..; return q;`, so an unconnected port is unchanged and `Attribute("vel")` always reads the value the hook **started** with (`in.particle.vel`, `p.vel`): the order of the writes never changes what a node reads. `post()` returns `in.color` when `color` is unconnected. The chains are new stages (`post`, `spawn`, `update`): a `@stage(fragment)` node is fragment-like and works in `post()` (the scene reads, `Sample Source`), a `compute` node works in `spawn()` and `update()` and nowhere else (it was an error in every chain before), and the errors of a node in the wrong one name the hook and, for an input, the hook that has it (`emit_normal` is `spawn()`'s). A surface node in a post graph, a post node in a surface graph and so on are `graph::contract` errors on the node. `bevy_prism::post::{sample_source, load_source}` are nodes (`Post` category) like the scene functions. A `Subgraph` works in both targets.

**§3.4, "the host's declared reads are covered by `#[post(reads(..))]`, checked at registration"** is `prism_nodes::host::check`, a pure function over a `HostSchema` (kind, name, params, textures, variants, curves, gradients, the params a `Vfx` can bind, `reads`, the particle layout). `prism_asset` mirrors `PostEffectRegistry` into the `GraphHosts` resource (the derive now generates `MatFields` for a post effect, so its fields are known) and `bevy_prism` mirrors `ParticleModuleRegistry` (`ModuleEntry` gained its layout and bindable params); a system re-runs the check whenever a graph compiles or a host changes and puts the result in `GraphDiagnostics` and out as `ShaderError`s. It reports a node that needs a prepass texture the effect does not read (on the node, with the attribute to add), a property the Rust type lacks or types differently (with "did you mean"), a layout or an attribute the layout lacks (on the node that writes it, with the port), and a `PlayerParam` a `Vfx` cannot bind. A graph whose host nobody registered is not checked.

**§8 risk "a post or particle graph names an attribute the Rust type lacks"**: the editor reads the host (`GraphEditor::hosts`, mirrored from `GraphHosts`): opening a hosted graph **declares what the host offers** (`HostSchema::fill`: the properties, the layout and the attributes; the baseline of the session, so opening alone is not an edit), so the palette lists `Attribute: size`, `Curve: size_over_life`, `Gradient: ..`, `Player param: ..`, the inputs of the hooks and the output nodes. If a bad attribute still reaches the gate, naga says `invalid field accessor `heat`` at `fn spawn` and nothing else (G0's finding: it names the function); the mapping reads the member in the message and takes the generated line that uses it, so the error lands on the node and port that write it (`an_attribute_the_layout_lacks_is_mapped_to_the_node`).

**c9z.41, the particle blocks.** `collide::contact` takes a `GpuCollider` and colliders belong to the emitter's collision response and the world pass, which a graph does not write: it stays a skipped function **by design** (the test that pins the skips still names it). `over_life::{curve_sample, gradient_sample, lut_coord*}` take the raw tables: the `Curve` and `Gradient` nodes are the form (`<host>::<field>(t)`). The `bevy_prism::random` functions that take a pointer to a seed need state a graph does not have: a graph's seed is `Input("seed")` into the pure `hash_seed` and `random` nodes (the embers salt each use). Every particle block that is a node compiles inside a particle graph with its default inputs and its text parses (`every_particle_block_is_usable_in_a_particle_graph`).

**§4.2 and c9z.73, thumbnails: not delivered.** The atlas is a `surface()` of an `Unlit` material, one pipeline per graph; a post graph needs a post pipeline with a synthetic source and the view uniforms, and a particle graph needs a particle. That is not cheap (§4.2's condition), so both kinds still say why they have none and prism-c9z.73 moves to post-v0.7.0. **c9z.55 (3D data in a dynamic 2D material): not delivered.** It is the prerequisite of the 2D graph targets (`surface2d()`, `sprite()`), which §0.2 puts in v0.7.x; it needs the instance array, the globals and the non-2D bindings in the erased 2D backend, each with a typed twin and an `Exact` comparison, the size of G4 for 3D, and nothing in v0.7.0 reads it. It moves to post-v0.7.0 with the 2D targets.

**c9z.67, editing a `Global`'s members and a subgraph's ports**: done as text controls, the way a variant's values are (`name: Type, name: Type`; `PropertyPart::Members`, `ControlTarget::Ports`, `NodesPanelCommand::SetKind`), with the same control for the attributes of a particle graph. Text that does not read is not a command. A row editor is a bead (prism-c9z.77).

**What G8 found.**

- `prism_particles::kernels::user_module_path` had its own copy of the `.pgraph` rule `prism_material` learned in G0, so a particle module whose shader is a graph imported `package::vfx::graph_embers.pgraph`: a parse error in the simulation kernel. Fixed.
- A typed host loads its graph **when it is registered**, before `Plugin::finish`: `PgraphPlugin` now also scans what `GeneratedModules` already holds when it is built (the particle block library), so add it after `PrismPlugins` and before the host (`graph_post` and `graph_particles` do).
- The curl-noise gust of the embers is in the particle's own frame (`(pos - origin) * 0.5`): with world-space noise two players at different places draw different gusts and the comparison of the two columns could only be a tolerance.
- **Two emitter types that share one `StdParticleMaterial` handle draw only one of them** (both simulate): found by the first screenshot of `graph_particles`, worked around by one material per type, filed as prism-3xc.25.

**Tests.** `prism_nodes/tests/targets.rs` (9: goldens and canonical form of the two graphs, the requirements check, properties and layouts against a host, nodes of another kind, the hooks kept apart, every particle block, the text parses), `bevy_prism/tests/graph_targets.rs` (3, on the GPU), `prism_inspector_core/tests/graph_targets.rs` (3, no UI); the two example scripts. The G1 to G7 goldens are unchanged except the two lines that named the kinds (`contract_kind`, and the help of a subgraph that "can be called from `surface()` and `post()`").

**What stays** (beads under prism-c9z, labels `fase-6,nodes`): G9, Convert to code for the two kinds (prism-c9z.74), "Fill from host" for a host that registers after the graph is open (prism-c9z.76), a row editor for ports and attributes (prism-c9z.77); post-v0.7.0, thumbnails of post and particle graphs (prism-c9z.73), 3D data in a dynamic 2D material (prism-c9z.55), mesh samplers, textures, world hooks and events in particle graphs (prism-c9z.75); cross-cutting, the shared particle material (prism-3xc.25).

## Deviations (G9)

Session G9 (prism-c9z.21, "Export, acceptance and milestone") as built, against §3.3, §4.3, §4.5, §4.6, §6 and §7. Code: `prism_nodes::export` (Bevy-free), the editor commands in `prism_inspector_core::graph`, the examples `graph_rock` and `graph_water`, `crates/bevy_prism/tests/graph_rock.rs`. Closes prism-c9z.5, c9z.8, c9z.21, c9z.37, c9z.42, c9z.43, c9z.68, c9z.74 and c9z.76 and prism-3xc.25; the rest of G9's leftovers moved to post-v0.7.0 with a reason each (the list at the end). Guide: [`guide/shader-graph.md`](guide/shader-graph.md) (complete; sections 12 to 17 are new) and the updates of [`guide/contracts.md`](guide/contracts.md) and [`guide/inspector.md`](guide/inspector.md).

**§4.5, the acceptance demo: results** (Apple M4 Pro, Metal; `tests/graph_rock.rs`, `graph_rock`)

- **`Tolerance::Exact` is not reached. The recorded fallback of question 7, `MaxDiff { max: 1, mean: 0.01 }`, holds, and it is what the test asserts.** The scene is a ground tile and three rocks drawn by the same entities with each family in turn (the code `Rock`, **(A)** the typed `RockHost` over `rock_host.pgraph`, **(B)** the dynamic material of `rock_graph.pgraph`, **(C)** the typed `RockExported` over the exported `rock_exported.wesl`) under three rain fronts (640 by 480). The hand-written rock drawn twice is **bit for bit** the same (Exact, the harness is deterministic) and the three graph routes are **the same picture as each other** (identical counts); against `rock.wesl` each of them differs by **one level of 255 on 127 of 307,200 pixels (0.04 %), mean 0.00041**, under every front. In the window of `graph_rock` (4x MSAA, a tone mapper, 2560 by 1440 offscreen) the same comparison gives **16,169 differing pixels over 3 captures per family (the same for the three routes), one level at most, at most 0.146 % of a capture** (the gate's run; a run with the earlier, wider camera gave 6,619 and two levels), and the check asserts a little more than that: levels at most 2, under 0.5 % of a capture.
- **What was tried to reach Exact** (the earliest session's "honest risk", §4.5). The graph's expression tree is `rock.wesl`'s (the compiler never reorders, folds or simplifies), but the program is not the same shape, and Metal's fast math contracts it differently. A **hand copy of `rock.wesl` under another module name is exact** (0 pixels), so the harness, the module name and the instance buffer are not it. Inlining the subgraph, moving `up`/`breakup`/`cavity` into the `MOSSY` block, and writing `pos * scale * 2.3` out as the hand-written file does, each changed nothing (127 pixels, the same). What is left is the surrounding dataflow (`let` and fused-block shape against `var` and `*=`). Finding the construct is a bead (post-v0.7.0): the fallback is documented, not discovered, which is what question 7 asked for.
- **The earlier "Exact" claims of G1 and G3 stand**: they are other, smaller programs (`moss_stone`, the toon light, the vignette), which are bit for bit equal to their twins. The rock is the first graph big enough to differ.
- **A z-fight, found by the first run.** The first scene had the ground tile at `y = 0.03` and the preview scene's floor at `y = 0`: where the tile's relief crossed the floor one pixel was the floor in one family and the tile in another (131 levels off), in the hand copy as well. The tile stands above the floor now. A reminder that a pixel test's first suspect is its own scene.
- **A bug found and filed** (prism-3xc.26): an entity that changes the type of its material and of its **instance component in one flush** draws with stale instance data until the component is written again (the first draw after a swap showed 1,680 to 11,757 wrong pixels, deterministically; a second write fixed it). The test and the example write the values again (`set_changed()` on the `Wet` component) and say why.
- **File names.** The proposal calls the graph `rock.pgraph`. A `.pgraph` and a `.wesl` with the same stem collide (Bevy builds the import path of a shader without its extension: `materials/rock.wesl` and `materials/rock.pgraph` are both `package::materials::rock`, and the second to load replaces the first with a warning), and the demo has both in one app, so the graph is **`rock_graph.pgraph`**, the typed host's graph **`rock_host.pgraph`** (`host: "rock_host"`, the module of `RockHost`) and the exported one `rock_exported.wesl`. `rock_host.pgraph` is `rock_graph.pgraph` with another name and a host (a test compares them node by node). A diagnostic for the collision is a bead.
- **71 nodes, not 60 to 80 of "an estimate" in the table's spirit, and no `Combine`.** §4.5's table says the ground's normal-map math is `Combine`, `Mul`, `Add` and `Normalize`; it is `SampleTexture2d`, `Swizzle` (`x`, `y`, `z`, `xyz`), `Mul`, `Sub`, `Add` and `Normalize`, with `Const((1, 0, 0))` and `Const((0, 0, 1))` on the ports of the `Mul`s. `Instance("wetness")` is `Property("wetness")` of an `Instance` property (G4). The compile of the rock graph, graph to text with the subgraph, is **0.349 ms** (release, best of 100; target 2 ms, `tests/perf.rs`: prism-c9z.37 asked for the real graph, and the expression builder needs no change). Debug build: under 200 ms guarded.
- **What the compiler does with it** (the golden `prism_nodes/tests/golden/g9/rock_graph.wesl`): the three switches on `MOSSY` and the two on `TRIPLANAR` fuse into one block each (`@if(TRIPLANAR) {..}`, `@if(!TRIPLANAR) {..}`, `@if(MOSSY) {..}`, `@if(!MOSSY) {..}`), the labels are the names (`n_geo`, `cavity`, `tinted`, `breakup`, `grow`, `grown`, `wet`), `wet_grade` is a function with a two-member struct. **Two things the fusing does not do yet**: `up` and `breakup` stay outside the `MOSSY` block (a node used in several non-adjacent blocks is hoisted to the common block), and the moss texture is sampled under `TRIPLANAR` whatever `MOSSY` says; in the pipelines without moss that is dead code, which the Metal compiler drops (not measured). A bead.

**§3.1, §3.3: two compiler changes the demo needed.** (1) The block fusing of pass 6 now also moves a block back over a **statement** it shares no data with (`let wet = ..` between two `@if(MOSSY)` blocks used to keep them apart, which hoisted everything they shared out of both): no other golden changed. (2) A `kind: Subgraph` compiled on its own no longer reserves its own name as a module (it imports no module): its function keeps its name (`wet_grade`, not `wet_grade_2`), which "Publish as node" needs; the G3 golden `g3/lib/wet_grade.wesl` changed by exactly that.

**§4.3, export** (`prism_nodes::export`, `ExportOptions { path, name, store }`, `export`, `publish_node`)

- Every kind has both files (the table is in the guide). Where §4.3 spoke of `SurfaceMaterial` only: **`Post`** gets the `#[derive(PostProcessMaterial, Component, Clone, Debug)]` struct with `#[post(shader, stage = AfterTonemap, reads(..))]` (the `reads` come from the compile's requirements; the stage is the host's choice and the snippet says so), **`Particle`** the `#[derive(ParticleModule, Asset, TypePath, Clone)]` struct with `#[particles(shader, capacity = 8192, layout = ..)]`, `#[curve]` (`ParticleCurve<f32 | Vec2 | Vec3>`) and `#[gradient]` fields (prism-c9z.74), **`Light`** the two functions and a comment with the fields they read (a `Light` is not a material: its functions read the params of the material that uses it), **`Subgraph`** the function and the `import package::..::{..};` line to use it. `Global` properties become `globals(Name)` (Pascal case of the global's name, a comment says what the graph reads), an enum variant a `GpuType` enum, a texture's `dim`, an instance field `#[instance]`.
- **`name`** exports under another module name (`ConvertToCode { name: Some(..) }`): the demo's `rock_exported` lives in one app with the graph it came from, which would otherwise be two materials called `rock_graph` sharing an instance buffer. A name the derive cannot get back from the type (`snake_case(Pascal(name)) != name`) is written as `name = ".."`.
- The snippet starts from the graph's properties and defaults (`impl X { fn new() -> Self }` with the graph's values) and the settings that differ from the derive's defaults (`SurfaceMaterialInfo::new`); `normal_space` is not a derive argument (it is in the WESL). It says what the graph does not know: a texture's `normal_map` and `srgb`.
- The editor: `NodesPanelCommand::ConvertToCode { name }` and `PublishAsNode { root }`, the buttons **Convert to code** (Nodes tab and canvas header) and **Publish as node** (tab), `GraphEditor::{export, publish}`, `Exports` (what was written), written through the same `MatSaveStore` as Save (the `.rs` snippet therefore goes into the assets folder next to the `.wesl`: move it into the crate). A graph with an error exports nothing and the Save line says why. **Publish as node** writes `nodes/<function>.wesl` (the first library root) and sends `RescanNodeRoots`.
- **Publish as node**: a subgraph compiled on its own plus `/// @node(category = "Subgraphs", name = "<Title>")`, `@out(name)` for a single named output and `@stage(fragment)` when the text samples with derivatives or calls a fragment-only library function (found by the text and the library, not by the stage pass, which is internal). A test scans the published text with the real scanner and gets the subgraph's ports, a single port for a texture input, no notes.
- Tests: `prism_nodes/tests/export.rs` (7: the rock graphs canonical and the host the same graph, the rock's compile and export goldens and the exported asset, a graph with an error, the snippet of every kind as goldens in `tests/golden/g9`, every derive attribute from the settings, publish read back by the scanner, the water graph), `prism_inspector_core/tests/graph_tools.rs` (the editor commands) and the `graph_editor` script (Convert to code of the rock into a temporary folder).

**§4.6: `graph_rock`, `graph_water`, screenshots** (prism-c9z.8, c9z.21)

- **`graph_water`** (the proposal's "wave height at a probe point and the depth fade respond the way `water.wesl`'s do"): `materials/graph_water.pgraph` is 76 nodes and a `wave` subgraph that is `water.wesl`'s `wave()` line for line, with `VertexOutput`, a `Varying`, `bevy_prism::scene::{depth_linear, fragment_depth_linear, screen_uv, color}` (requirements `reads(depth)` and `reads(color)`, tested) and `settings.reads_scene_color`. It is `Unlit` and refracts the scene color instead of using transmission; it is not pixel-equal to `water.wesl` and does not claim to be. The check: with the variant `debug_height` the grey at twelve probe points has a **rank correlation of 1.000** with the height of a Rust copy of `waves()` at two moments (a rank correlation: the tone mapper bends the grey and keeps its order) and moves between them (0.013); the depth fade (green, shallow against deep) is 0.318 against 0.092 in the graph and 0.542 against 0.240 in `water.wesl`; `fade_distance: 20` lifts the deep water to 0.185; the submerged buoy is red (0.16, 0.06, 0.07 before the tone map). The probes that stood behind a stone or the pier were the first run's low correlation; they were replaced. The scene of the shore moved to `examples/support/water_scene.rs` and `water` uses it.
- **Recording and screenshots**: both examples have a `RecordPreset`; loops in `docs/media/graph_rock/` and `docs/media/graph_water/`; the editor screenshots of the website in `docs/img/v0.7.0/` (`shader-graph-rock-canvas.png`: the 71-node rock with a thumbnail on each node, `shader-graph-light-graph.png`: a light graph, `shader-graph-convert-to-code.png`: the Nodes tab after Convert to code). The `graph_editor` script produces them (`PRISM_INSPECTOR_SHOTS=<folder>`) and checks the thumbnails and the export on the way.
- The rock scene's geometry moved to `examples/support/rock_geometry.rs` (`rock` uses it, unchanged otherwise); `scripts/gate.sh` gives `graph_rock` and `graph_water` 600 frames.

**Leftovers delivered**

- **prism-c9z.43, the world-space normal warning.** A new annotation `/// @space(object | world | view | clip | tangent)` (`CallSig::out_space`; `normal_from_height` is `world`). `compile` warns (`graph::contract`, on `SurfaceOutput.normal`) when a world normal (a `@space(world)` call, `Input("world_normal")`, a `Transform` to world space of a direction or normal) reaches the port through `Reroute`, `StaticSwitch`, `Normalize`, `Mix` or `Select` while `settings.normal_space` is `Tangent`; an arithmetic result is not guessed at. The Problems list offers **Set normal space: World** (`NodesPanelCommand::SetNormalSpace`, one undo step).
- **prism-c9z.42, polymorphic library nodes: generated variants, not `@overload`.** `length_squared2`, `length_squared4`, `project2` and `project4` are nodes of their own (**Length Squared 2D**, **Project 4D**, ...), tested on the GPU against the CPU (`lib_basic_set`, 87 outputs, max error 2.4e-6). An `@overload` that picks the width by the connected type needs the type pass to resolve a `Call` before it knows its ports, and the editor's wire check to accept a `vec2` on a `vec3` port: a bead (post-v0.7.0). The blend and color functions stay `vec3`.
- **prism-c9z.68, the thumbnail choices in the file.** `Node::look` (`look: (eye: false, size: Large, shape: Sphere)`) and `Graph::preview` (`preview: (light: (az, el), size: Large)`) are in the format, the reader (a typo is an error with a "did you mean") and the canonical writer, written only when set, never read by the compiler (the compiled text and `key` are equal, tested). The editor reads them the first time a graph is looked at and writes them on Save; a graph that was never looked at keeps its own. The light and the default size are global in `GraphPreviews`: the last graph opened wins.
- **prism-c9z.76, Fill from host.** `NodesPanelCommand::FillFromHost` (`HostSchema::fill`, one undo step; it adds, it never removes or retypes) and a button in the Properties section of a graph with a `host:`.
- **prism-3xc.25, two pools given one material handle.** Found by `graph_particles` in G8, and a broken documented contract rather than a bug: a `ParticleMaterial` asset holds **one** pool's buffers ("one asset per pool"), so the second pool's `install` overwrote the first's. The second pool now draws with a **copy** of the asset and a warning says why (`prism_particles::render::own_material`; `prism_gpu::buffer_alive`), and the test `two_types_that_share_one_material_handle_both_draw` draws both. A change to the shared asset reaches only the first pool.
- **prism-c9z.37, the compile time on the real graph**: 0.349 ms (above). No change to the expression builder.

**Moved to post-v0.7.0** (label `post-v0.7.0`, no longer a dependency of prism-c9z.21 or prism-c9z.9; each a bead with its reason):

| Bead | What | Why it can wait |
|---|---|---|
| prism-c9z.36 | the upstream request to Bevy (skip a `Modified` whose source is unchanged) | not on the critical path; the no-op guard does it for generated shaders |
| prism-c9z.48 | scene reads in light chains, `renamed_from` in subgraph and light-graph files | needs the SSAO and transmission decision (a finer stage); the case is rare |
| prism-c9z.69 | thumbnails for matrices, cube, 3D and array textures, shared light graphs, light graphs and subgraphs on their own | each needs its own picture; the material preview covers the common case |
| prism-c9z.70 | thumbnails for derivative users | Tint (WebGPU) would not accept what naga does; a design |
| prism-c9z.71 | per-tile redraws and animated `Time` nodes | Bevy's view targets do not keep their contents |
| prism-c9z.72 | the LOD of a texture thumbnail by the UV's tiling; auto-arrange for boxes that grew | cosmetic |
| prism-c9z.77 | a row editor for a subgraph's ports and a particle graph's attributes | the text controls work |
| prism-c9z.73, c9z.55 | thumbnails of post and particle graphs; 3D data in a dynamic 2D material | moved in G8 |

Also labeled `post-v0.7.0` by the milestone rule (open leftovers that are not dependencies of the milestone): prism-c9z.50, c9z.51, c9z.53, c9z.54, c9z.62, c9z.64, c9z.65 and c9z.75, each with its reason in the bead.

**New beads** (post-v0.7.0 unless said): prism-3xc.26 (an entity that swaps the type of its material and instance component draws with stale instance data), the graph that reaches `Exact` on Metal (which construct of `rock.wesl` the graph's text changes), the nodes used only under a switch branch that are still hoisted, a diagnostic for a `.pgraph` and a `.wesl` with one stem, an `@overload` that picks the width by type.

## Milestone summary

**Phase 6, the shader graph, v0.7.0.** Ten sessions (G0 to G9), one agent at a time.

- **What it is.** `.pgraph` (RON, canonical writer, versioned, errors with a line and a "did you mean"), a pure compiler to the WESL of the existing contracts (no derive, no interpreter, no runtime; the same graph is always the same bytes), the five kinds (`Surface`, `Light`, `Subgraph`, `Post`, `Particle`), a library of 328 nodes (104 compiler intrinsics and 224 functions of the WESL libraries, and your own with `/// @node`), light models authored as nodes, the materials-as-data that the graph needed (per-entity data, cube, 3D and array textures, enum variants, globals, matrix and struct params, the root keys, one module per definition), a node editor in the inspector (canvas, controls, thumbnails with one pipeline per graph, Problems, Code, clipboard, save, undo), and the way out: Convert to code and Publish as node.
- **What it costs** (M4 Pro, release): compiling the 71-node rock 0.35 ms (target 2), 500 nodes 6 ms (target 20); an editor open with 200 nodes +0.2 to +0.3 ms of main-world CPU (target 1); 32 thumbnails with an `fbm3` about 0.05 ms of GPU (target 0.3); a `Param` edit and a moved node rebuild 0 pipelines, a constant or a wire 1.
- **What it proves.** Bit-for-bit equal to a hand-written twin on Metal: the canary `moss_stone`, the data graph, the toon light, the vignette, the particles (`ParticleSim`), every thumbnail against its reference render. The one place it is not bit-for-bit is the rock: one level of 255 on 0.04 % of the pixels, the fallback recorded in advance and asserted, not loosened.
- **What stays** is in beads labeled `post-v0.7.0` and in "What stays" of each session: compute graphs and storage nodes (v0.8.0), the 2D targets, the thumbnails of the kinds that have none, an `@overload`, reaching `Exact` on the rock.

