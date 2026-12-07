# The shader graph

> **Status: complete for v0.7.0** (Phase 6). This guide goes from a first graph to the exported code, for every kind of graph (surface, light, subgraph, post effect, particle module). Design and what each session changed: [`shader-graph-proposal.md`](../shader-graph-proposal.md) (its "Deviations (G0)" to "(G9)" and the milestone summary). Every node: [`shader-graph-nodes.md`](shader-graph-nodes.md). The editor, its keys and its tabs: [`inspector.md`](inspector.md#nodes).

| If you want to | Read |
|---|---|
| draw something with a graph | [1. A first graph](#1-a-first-graph), [2. The format](#2-the-format), [3. What a graph can do](#3-what-a-graph-can-do) |
| reuse a piece, or light a material with nodes | [4. Subgraphs](#4-subgraphs), [5. Lighting with nodes](#5-lighting-with-nodes) |
| add your own nodes | [6. The node library](#6-the-node-library), [7. Writing a node](#7-writing-a-node) |
| know what comes out, and what an edit costs | [8. What it compiles to](#8-what-it-compiles-to), [9. Errors and hot reload](#9-errors-and-hot-reload) |
| use the editor | [10. Editing a graph on the canvas](#10-editing-a-graph-on-the-canvas), [15. Keys](#15-keys-at-a-glance) |
| a post effect or particles | [11. Post effects and particle modules](#11-post-effects-and-particle-modules) |
| leave the graph for code | [12. Export](#12-export-convert-to-code-and-publish-as-node) |
| see it all at work | [13. The acceptance demo: the rock](#13-the-acceptance-demo-the-rock), [14. Water](#14-water-a-vertex-chain-a-varying-and-the-scene) |
| fix a problem | [16. Troubleshooting](#16-troubleshooting) |

A **shader graph** builds a material, a post effect or a particle module **without writing WESL**, and it still ends up as the same WESL, the same pipelines and the same cost. A `.pgraph` file is a graph; the compiler writes the user module of the `surface@1` contract from it. There is no runtime and no interpreter: after compilation everything is what a hand-written `.wesl` goes through (the shader gate, hot reload, the binding validation, the pipelines). If you delete `prism_nodes` from the app, the generated text still works.

### The kinds of graph

`kind` says which contract the graph writes the hooks of; each is the existing contract, so there is no new derive and no new pipeline ([contracts](contracts.md#7-the-shader-graph-writes-the-hooks-it-is-not-a-contract)).

| `kind` | Writes | Layout | Example |
|---|---|---|---|
| `Surface` | `surface()`, optionally `vertex()` with `Varyings`, and `light()`/`ambient()` with `model: Graph` | the graph (a dynamic material) or a typed `SurfaceMaterial` | `graph_moss`, `graph_rock`, `graph_water` |
| `Light` | `light()` and `ambient()`, shared by several materials | the materials that use it | `graph_toon`, `graph_lights` |
| `Subgraph` | one pure function, a node in other graphs | none | `wet_grade` in `graph_rock`, `wave` in `graph_water` |
| `Post` | `post()` | a typed `PostProcessMaterial` | `graph_post` |
| `Particle` | `spawn()` and `update()` | a typed `ParticleModule` | `graph_particles` |

## 1. A first graph

`assets/materials/moss_stone.pgraph` is a stone that is triplanar-mapped or UV-mapped (a variant), with moss grown by noise and the up direction ([the file](../../crates/prism_asset/assets/materials/moss_stone.pgraph)). A `.mat.ron` makes an instance of it:

```ron
// assets/materials/moss_stone_mat.mat.ron
(
    graph: "materials/moss_stone.pgraph",   // the layout, the defaults and the shader come from the graph
    textures: ( albedo: "textures/moss.png" ),
    params: ( moss_amount: 0.9 ),            // optional: values by name (an unknown name is an error)
)
```

```rust,ignore
// A dynamic material like any other: `DynamicSurfaceMaterial` and `DynamicMaterial3d`.
let looks: Handle<DynamicSurfaceMaterial> = server.load("materials/moss_stone_mat.mat.ron");
commands.spawn((Mesh3d(mesh), DynamicMaterial3d(looks), Transform::default()));
```

The example `graph_moss` (`cargo run -p bevy_prism --example graph_moss`) draws it and checks that it is **pixel for pixel** what its hand-written twin `moss_stone_ref.wesl` draws.

There are three ways to use a graph (they share one compile):

| You write | What loads | Layout from |
|---|---|---|
| `#[material(shader = "materials/rock.pgraph")]` on a Rust type | the file as a `Shader` | the Rust type (`host: "rock"` in the graph) |
| `server.load::<DynamicSurfaceMaterial>("materials/rock.pgraph")` | the file as a material | the graph's `properties` |
| `( graph: "materials/rock.pgraph", params: (..) )` in a `.mat.ron` | an instance of the graph | the graph's `properties` |

`bevy_prism`'s `assets` feature turns the loaders on (`prism_asset`'s `graph` feature). `DynamicSurfaceMaterialPlugin` and `add_surface_material_asset` add `PgraphPlugin`; add it yourself first only to register a typed host with `add_surface_material`.

## 2. The format

A `.pgraph` is RON. It is **machine-owned**: the editor writes it in one canonical form (nodes sorted by id, one node per line, floats in the shortest form that reads back), so parse-then-write of a canonical file is byte-identical and one edit changes one line. A hand-written file with `//` comments loads; the first save rewrites it and the comments are gone (sticky notes are `comments:`).

```ron
Graph(
    version: 1,                  // the format; a newer one is an error that says to update Prism
    kind: Surface,               // the contract it targets
    contract: "surface@1",       // the compile target pin
    name: "moss_stone",          // prism_generated::moss_stone (optional: the file's stem, `moss_stone`)
    host: None,                  // "rock": a Rust type owns the layout; the properties only describe what is read
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [                // the layout, in declaration order
        Param(name: "tint", ty: Color, default: Rgba(0.62, 0.58, 0.52, 1.0)),
        Param(name: "scale", ty: F32, default: 0.5, ui: Range(0.05, 4.0)),
        Texture(name: "albedo", dim: D2),
        Variant(name: "triplanar", ty: Bool, default: true),
    ],
    nodes: [
        (id: "scale", op: Property("scale"), at: (0, 240)),
        (id: "up", op: Dot, label: "up", in: (a: From("nrm"), b: Const((0.0, 1.0, 0.0))), at: (400, 520)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("col"), roughness: From("rough")), at: (1300, 200)),
        // ...
    ],
)
```

- **Wires live on the input side**: `in: (a: From("node"), b: From("node", "port"), t: Const(0.5))`. A port is addressed by name, never by index. A node with an unconnected input uses the port's default; one with neither is an error.
- **Constants** use the `.mat.ron` grammar: `2.0` is an `f32`, `(0.0, 1.0, 0.0)` a `vec3`, `I32(4)` and `U32(8)` integers (a bare `4` is an error), `Rgba(r, g, b, a)` a linear color (`Srgba`, `Srgb` and `Hex("#rrggbb")` are converted when read).
- **`label`** names the variable (and the node's title); `at` is the canvas position and never reaches the compiler. Groups, comments and reroutes are editor state.
- **Errors** name the line and suggest: `unknown op `Mull` (did you mean `Mul`?)`, `unknown field `contarct` in the graph`, a bare integer, a default that does not fit its type.
- **Properties** become the layout of the material, and every kind works in a graph-owned (dynamic) material: `Param` (`F32`, `U32`, `I32`, `Vec2`..`Vec4`, `Color` and `Mat4`, a matrix default is `Mat4((x, y, z, w), (..), (..), (..))`), `Texture` (`D2`, `D3`, `Cube` and `D2Array`), `Variant` (a `Bool`, `U32` or `I32`, or an enum: `Variant(name: "quality", values: ["Low", "Medium", "High"], default: Medium)`), `Instance` (a value per entity) and `Global` (a `MaterialGlobals` buffer). See "Data" in section 3.
- **Settings** besides the ones above: `fog`, `depth_write`, `depth_test`, `render_method: Auto | Forward | Deferred`, `sort_bias`, `reads_scene_color`, `oit`, and `features: [clearcoat, anisotropy, transmission, subsurface]`, which turn on the `SurfaceOutput` ports of the same names (a connected `clearcoat` port without `features: [clearcoat]` is a warning: the value would be ignored). They reach the material's definition exactly as the `.mat.ron` root keys do.

## 3. What a graph can do

**Nodes.** The compiler knows 100 **intrinsics**, written as operators and builtins (no call), and every annotated function of the WESL libraries is a **library node** (`Call("bevy_prism::noise::fbm3")`): 328 nodes in all, listed by category with their ports in [`shader-graph-nodes.md`](shader-graph-nodes.md). The basic set of proposal §2.4.1 is complete:

| Group | Nodes |
|---|---|
| Arithmetic | `Add Sub Mul Div Mod Neg OneMinus Reciprocal Fma Abs Sign Min Max Clamp Saturate`; `Mul` also multiplies a matrix by a vector, a vector by a matrix, two matrices and a matrix by a scalar |
| Rounding, ranges | `Floor Ceil Round Trunc Fract Step`, `Posterize`, `Mix`, `Smoothstep`, `Smootherstep`, `Remap`, `Remap01`, `InverseLerp` |
| Powers, trigonometry | `Pow Sqrt InverseSqrt Exp Exp2 Log Log2`, `Sin Cos Tan Asin Acos Atan Atan2 Sinh Cosh Tanh Degrees Radians` |
| Vectors, matrices | `Dot Cross Length LengthSquared Distance Normalize Reflect Refract FaceForward Project`, `Transpose Determinant Inverse3 MakeMatrix SplitMatrix` |
| Shaping, logic | `Combine Split Append Swizzle Cast ToInt Bitcast`, `Compare And Or Not Any All Select`, `Const Pi Tau E Golden` (a `Const(Rgba(..))` is a color) |
| Space | `Transform(from, to, kind)` over object, world, view, clip and tangent space, for positions, directions and normals; `RotateAxis`, `Rotate2D`, `RotateX/Y/Z` |
| Derivatives, time, view | `Ddx Ddy Fwidth`, `Time SinTime DeltaTime`, `ViewDirection CameraPosition ScreenPosition Fresnel` |
| Color, normals, UV | `Luminance RgbToHsv HsvToRgb SrgbToLinear LinearToSrgb OklabMix Blackbody`, nine `Blend` modes, `NormalBlend` (RNM, whiteout), `NormalStrength`, `NormalFromHeight`, `UnpackNormal`, `TilingOffset`, `RotateUv`, `Polar`, `Flipbook`, `ParallaxOffset`, `Triplanar` |
| Everything else | noise, SDF, random, the scene reads (`bevy_prism::scene`), the lighting helpers (section 5) and the particle blocks (for G8) |

**Types** are WGSL's. Implicit conversions: a scalar splats into a vector, a vector truncates into a narrower vector port (`.xyz`), `i32`/`u32` convert to `f32`; everything else is an error with a `help:` (a narrower vector to a wider one needs `Combine` or `Append`, a vector to a scalar needs `Swizzle` or `Split`, `f32` to an integer needs `ToInt`). Matrices go only where they make sense: `Mul`, `Transpose`, `Determinant`, `SplitMatrix` and the ports of library functions that take a matrix; their sizes must agree (a `mat3x3` multiplies a `vec3`).

**`Transform`** goes through world space, in as many steps as needed, and writes only what the contract can: object space is the mesh matrix, which only `vertex()` has (`Transform(Object, World, Position)` is `local_to_world`); view and clip space come from the camera in either chain (`bevy_prism::scene::world_to_view`, `world_to_clip`, ..); tangent space is built from the fragment's normal and tangent, so it is fragment only. Clip space holds positions (a `vec4`), tangent space directions and normals. A conversion the contract cannot write (object to tangent, a direction in clip space) is a `graph::contract` error that says why, and a node in the wrong chain a `graph::stage` error. `ToWorldPosition` and `ToWorldNormal` of G1 are read as `Transform(Object, World, ..)`; `ToWorldTangent` is gone.

**The vertex chain**: a `VertexOutput` node has one input per `VertexOut` field and the graph gets a `vertex()`. A value computed there reaches the fragment chain through a `Varying` (at most 6, locations 10 to 15; integers are flat); a fragment value used in the vertex chain, or the other way, is a `graph::stage` error. `Input("world_from_local")` and `Input("normal_from_local")` are matrices now, so `Mul(Input("world_from_local"), Append(p, 1.0))` works too.

**Static switches**: `StaticSwitch("TRIPLANAR && !MOSSY")` has an `on` and an `off` input and becomes a `var` assigned in two `@if` blocks, in the `rock.wesl` style. Nodes used by one branch live in its block; switches with the same condition share their blocks.

**Escape hatch**: `Expression("a * 2.0", F32)` is one WESL expression over the inputs `a` to `d`, pasted as written.

**Data** (session G4). A graph-owned material holds everything a typed one does, and `graph_data.pgraph` (`prism_asset/tests/graph_data.rs`) draws exactly what its hand-written twin draws:

- **`Instance(name, ty, default)`** is a value per entity: `Property("wetness")` compiles to `<module>::instance_at(in.tag).wetness`, and each entity sets its own with `DynamicInstance::new().with("wetness", 0.8)` (the default is what an entity that does not set it reads). The entities that share the material and the mesh stay one draw.
- **Textures of every dimension**: `SampleTexture2d(tex, uv)`, `SampleTextureCube(tex, dir)`, `SampleTexture3d(tex, uvw)` and `SampleTexture2dArray(tex, uv, layer)` (`layer` is an `I32`, `Const(I32(2))`), each with a `Level` form (`SampleTextureCubeLevel`, ..) that takes a `level` and works in any stage; the others are fragment-only like `textureSample`. A texture of one dimension does not feed a sample of another (`graph::type`).
- **`Global(name, fields)`** reads a `MaterialGlobals` (`#[globals(name = "dd_wind")]` on the Rust type, `add_material_globals::<T>()` on the app). The graph does not see the Rust struct, so it lists the members it reads: `Global(name: "dd_wind", fields: [(name: "strength", ty: F32)])`. `Property("dd_wind")` then has one output per member (`From("wind", "strength")`) and the module imports `bevy_prism::globals::dd_wind::dd_wind` once.
- **Enum variants**: `StaticSwitchEnum("quality")` has one input per variant, named like the variant (`in: (Low: .., Medium: .., High: ..)`) and compiles to nested `StaticSwitch`es over `QUALITY_LOW`, `QUALITY_MEDIUM`, ..: the last variant is the `else`, because exactly one flag is true. A missing input, a name that is not a variant and a property that is not an enum are errors that list the variants.
- **A matrix param** is a `Mat4` property: `Mul(From("m"), From("tint"))` multiplies it by a vector.

**Names.** A graph's `name` is optional and defaults to the file's stem; two graphs with the same `name` and different layouts both draw (each in a module of its own, see "Errors and hot reload"); a **preview** material is the graph in the module `<name>__preview` (`DynamicSurfaceMaterial::previewed`), so the editor can draw it next to the live one.

## 4. Subgraphs

A graph of `kind: Subgraph(inputs: [..], outputs: [..])` is a **function** other graphs use as a node. It has `SubInput("name")` nodes (the parameters) and one `SubOutput("name")` node per output (its input `v`), and appears in the other graph as `Subgraph("materials/lib/wet_grade.pgraph")` with the inputs and outputs as ports. Paths are relative to the asset root.

```ron
kind: Subgraph(inputs: [(name: "base", ty: Vec3), (name: "roughness", ty: F32), (name: "wet", ty: F32), (name: "moss", ty: F32), (name: "mask", ty: Texture2d), (name: "uv", ty: Vec2)],
               outputs: [(name: "base", ty: Vec3), (name: "roughness", ty: F32)]),
```

It compiles to **one function per distinct subgraph in the module of the graph that uses it**, however many times it is called; two outputs or more return a `<Name>Out` struct, one output is a plain return, and a texture input is two parameters (the texture and its sampler). [`wet_stone.wesl`](../../crates/prism_nodes/tests/golden/g3/wet_stone.wesl) calls it twice:

```wesl
fn wet_grade(base: vec3<f32>, roughness: f32, wet: f32, moss: f32, mask: texture_2d<f32>, mask_sampler: sampler, uv: vec2<f32>) -> WetGradeOut { .. }
    let wet_grade_2 = wet_grade(wet_stone::params.tint.rgb, 0.8, wet_stone::params.wetness, wet_stone::params.moss, wet_stone::mask, wet_stone::mask_sampler, in.uv);
```

- **Pure.** A subgraph has no `Property`, `Input`, `Varying`, `Time`, `ViewDirection`, light or surface nodes: everything comes in through `SubInput`. That is why one subgraph serves materials with different layouts (the test `graph_lighting` reuses `wet_grade` in `wet_stone` and `wet_plain`, which have different params). `StaticSwitch` and `Reroute` work inside one.
- **Its stage is the strictest of its nodes.** A subgraph with a `SampleTexture2d` runs in `surface()` only; calling it from `light()` is a `graph::stage` error that names the subgraph and what restricts it.
- **Recursion** is an error that shows the chain (`a.pgraph -> b.pgraph -> a.pgraph`).
- **Editing a subgraph recompiles every graph that uses it**: the loaders read it as a loader dependency, as a `Shader` and as a material. An error inside it is reported with the subgraph's file and line, on the graphs that use it; the last good shader keeps drawing.

## 5. Lighting with nodes

`surface()` is half of a look: `light()` (the response to each light) and `ambient()` (the indirect light) are the other half ([custom lighting](lighting.md)). A graph picks one of three ways, in `settings.model`:

| `settings` | What you get |
|---|---|
| `model: Lit`, `Unlit`, `Toon`, `Foliage`, `Cloth` | the built-in model. The parameters of `Toon`, `Foliage` and `Cloth` travel in `Surface.custom`: the `Toon Parameters`, `Foliage Parameters` and `Cloth Parameters` nodes (`shading::brdf::toon_params` and siblings) pack the `vec4` into `SurfaceOutput.custom`. A value of 0 turns a term off (the node writes 1e-6, because a 0 component of `custom` means "the model's default") |
| `model: Custom, light: Wesl("materials/toon_light.wesl")` | the graph writes two wrappers with exactly the `light@1` signatures, `light()` and (when the module has one) `ambient()`, that forward to your hand-written module |
| `model: Graph` | the graph has a `LightOutput(radiance)` chain (required) and an `AmbientOutput(radiance)` chain (optional: without it, `standard_ambient`). They compile to `fn light(l: LightInput, s: Surface) -> vec3<f32>` and `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` in the same user module |
| `model: Graph("materials/lights/toon.pgraph")` | the same chains in a `kind: Light` graph that **any number of materials share**. Its properties join each material's layout; a name both declare is an error that names both files |

A typed host chooses its model in the derive (`#[material(model = Custom)]`); the graph writes `light()` and `ambient()` and the derive's validation checks the signatures as for any module.

**The inputs of a light chain** are nodes, not struct ports: `LightInput("L")` (also `radiance`, `shadow`, `N`, `V`, `world_position`, `kind`), `AmbientInput("N")` (also `V`, `world_position`, `diffuse_occlusion`, `specular_occlusion`, `screen_uv`) and `SurfaceValue("base_color")` (any field of the `Surface` that `surface()` returned). **The building blocks are nodes too**: `Standard Light` and `Standard Ambient` (`light_std::standard` and `standard_ambient`), `Lambert Diffuse`, `Half Lambert`, `GGX Specular`, `Toon Light`, `Cloth Light`, `Diffuse Color`, `F0`, and the pure BRDF terms (`GGX Distribution`, `Schlick Fresnel`, `Toon Steps`, ..). The ones that take a `LightInput`, an `AmbientInput` or a `Surface` have **no port for it**: the chain passes its own `l`, `a` and `s`. They work in a light chain and are a `graph::stage` error anywhere else.

**What a light chain can use.** The basic set and the properties, as in `surface()`; texture samples (`SampleTexture2d` in a light chain is written as a sample of mip 0, because the light loop is non-uniform control flow, where `textureSample`'s derivatives are undefined); not `Ddx`, `Ddy`, `Fwidth`, nor anything that reads `SurfaceInput`, a `Varying` or the vertex chain. A value of the surface chain reaches a light chain **through `SurfaceOutput.custom`**: connect it there and read `SurfaceValue("custom")`. When a light chain has a wire from the surface chain, the error says so (`graph::stage`, with that help), and `prism_nodes::route_through_custom` makes the edit for you (the editor will offer it as a button).

### Building a toon light, step by step

The goal: three flat bands, a hard shadow, no specular. Create `materials/lights/toon.pgraph` as `kind: Light` with two properties, `bands` (`Param`, 3.0) and `softness` (0.08).

1. **How much light faces the surface.** `LightInput("N")` and `LightInput("L")` into `Dot`: `ndl`.
2. **Quantize it.** `Toon Steps` (`shading::brdf::toon_steps`): `x01 = ndl`, `bands` and `soft` from the two properties. It returns the stepped N·L in `[0, 1]`.
3. **A hard shadow.** `Step(edge: 0.5, x: LightInput("shadow"))`: Bevy's shadow visibility is soft, `step` makes it binary. Multiply it into the steps (`Mul`): `lit`.
4. **Color.** `Mul(SurfaceValue("base_color"), lit)`, then by `LightInput("radiance")` (the light's color and intensity; a light function multiplies by the BRDF) and divide by `Pi` (Lambert's `1/pi`, as every BRDF does).
5. **Output.** Connect it to `LightOutput.radiance`. Without an `AmbientOutput` the material keeps Bevy's indirect light.

The file is [`lights/toon.pgraph`](../../crates/bevy_prism/assets/materials/graph_toon/lights/toon.pgraph), and this is what it compiles to (the `light()` of any material that uses it, with `<name>` that material's module):

```wesl
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let toon_steps_2 = toon_steps(dot(l.N, l.L), <name>::params.bands, <name>::params.softness);
    return s.base_color * (toon_steps_2 * step(0.5, l.shadow)) * l.radiance / 3.1415927;
}
```

Now a material: `settings: (model: Graph("materials/graph_toon/lights/toon.pgraph"), ..)`, one `tint` property, `SurfaceOutput.base_color = tint.rgb` ([`toon_nodes.pgraph`](../../crates/bevy_prism/assets/materials/graph_toon/toon_nodes.pgraph)). Its layout is `tint, bands, softness`; a second material, `toon_stripes`, shares the light with `stripes, tint, bands, softness`. The hand-written `toon_light.wesl` is the same expression, and the example `graph_toon` checks that the two draw **the same pixels, 0/255** (and that the `Toon` model chosen on the output, with `toon_params`, draws the `shading_toon` golden, 0/255).

![graph_toon](../img/v0.7.0/graph_toon.png)

`graph_lights` goes further (original, procedural art, a moving key light and a point light): a **painterly** light (a wrapped diffuse quantized and blended back, warm in the light and cool in the shade, a soft shadow edge, a hemisphere ambient), a **rim** light (`Standard Light` plus a Fresnel rim on the lit side) and the plain `Standard Light` + `Standard Ambient` graph, which draws what `model: Lit` draws, 0/255.

![graph_lights](../img/v0.7.0/graph_lights.png)

**Previews.** `Mode::Preview("node")` (G7 builds the thumbnails) compiles a module whose `surface()` stores one node of a light chain in `emissive`, with `l` synthesised as one fixed directional light and the sphere's normal, `a` the same normal with no occlusion, and `s` the graph's own surface.

## 6. The node library

A library node is a plain WESL function. The compiler writes `import bevy_prism::noise::fbm3;` and the call; it needs nothing else, and the function stays callable from hand-written code. The library lives in the **`NodeLibrary` resource** (`prism_asset`, added by `PgraphPlugin`):

| Where | What | When |
|---|---|---|
| the built-in modules | `bevy_prism::{math, random, color, noise, sdf, uv, scene, light_std, shading::*}` | scanned when the plugin is built, so no graph can load before them |
| every `register_wesl_module` | the particle blocks (`bevy_prism::particles::*`), your generated or embedded modules, with `register_wesl_sidecar` for their `.nodes.ron` | when the app is complete, and again whenever the registry changes |
| the **roots** | the `.wesl` files (and their `.nodes.ron`) of `NodeLibrarySettings::roots`, default `nodes`, `shaders/nodes` and `materials/nodes` | at startup; a file saved later is scanned on the next frame |
| the modules a graph imports | `Call("package::materials::shade_lib::shade")` | when the graph loads (it is a loader dependency, so editing the module reloads the graph) |

`NodeLibrary::snapshot()` is what the compiler reads; `get(path)`, `errors()` (a module that did not parse keeps its last good nodes), `notes()` and `generation()` are for tools. A `.wesl` created in a root after startup needs a `RescanNodeRoots` message (the settings changing sends one); an edit of a file that is already loaded needs nothing.

**Hot reload.** An edit of a module scans it again on the next frame. The graphs that call a function whose ports, defaults or stage changed (or that was added or removed) compile again; an edit of a body or of a doc line changes no signature, so no graph recompiles (the module's own shader changes and Bevy rebuilds its pipelines). A graph that called a function that did not exist yet compiles when the function appears.

## 7. Writing a node

Write a function, and put `///` lines above it. `///` is a comment, so WESL ignores it and the compiled shader does not change.

```wesl
// assets/shaders/nodes/terrain.wesl

/// Wears a height down where the terrain is steep: the more `strength`, the flatter it gets.
/// @node(category = "Terrain", name = "Erosion", keywords = "rain, wear")
/// @param(h, range = 0..1)
/// @param(strength, range = 0..1, default = 0.3)
/// @stage(any)
fn erode_height(h: f32, strength: f32) -> f32 {
    return h - h * h * strength;
}

// No `@node`: a helper, not a node.
fn smooth_edge(x: f32) -> f32 { return x * x * (3.0 - 2.0 * x); }
```

The node appears in the palette as **Terrain / Erosion** on the next frame, with the ports `h` and `strength` (default 0.3), and a graph that uses it says `Call("package::shaders::nodes::terrain::erode_height")`; the compiler adds `import package::shaders::nodes::terrain::erode_height;`.

| Annotation | Meaning |
|---|---|
| plain text | the description: the tooltip and the search |
| `@node(category, name, keywords, icon, deprecated)` | marks the function as a node. `name` defaults to the function name in title case and `category` to the module's name; `deprecated = "use X"` is a warning on every graph that still calls it |
| `@param(port, range = a..b, default = x, ui = "color" \| "hdr" \| "slider", hidden)` | metadata of one input port: the range of its control, the value an unconnected port uses (`default = 4` for an `i32`, `4.0` for an `f32`, `(0.5, 0.5)` for a `vec2`), the control, and `hidden` (the port is not shown; it keeps its default) |
| `@out(a, b)` | names the output ports: a `vec2` return is split into two (`@out(f1, f2)` on `worley2`), a struct return renames its members in order |
| `@stage(any \| fragment \| vertex \| compute \| light \| ambient)` | where the node may be used; default `any`. A body that calls `textureSample` or a derivative without `@stage(fragment)` is flagged by the scanner |
| `@requires(reads = depth, feature = clearcoat)` | what the contract must provide; collected into `Compiled::requirements` |

**The ports come from the signature**, so an annotation never repeats a type: `(t: texture_2d<f32>, s: sampler, ..)` is **one** texture port named after the texture, a struct return (`ShapeSample`) is one output port per member, `f32 i32 u32 bool`, `vecN` and square `matN` of them are the port types. A function with a struct input, a pointer, an array or no return value cannot be a node: it is **skipped with a note** (`NodeLibrary::notes()`), which the coverage test pins for the library's own functions (the light functions, which G3 reaches through `LightInput` nodes).

### Sidecars: `.nodes.ron`

For functions you do not own, to hide helpers, or to override metadata in bulk, a `.nodes.ron` next to the module. **The sidecar wins over the annotation, which wins over the signature**; each field of a sidecar entry replaces that field only.

```ron
// assets/shaders/nodes/terrain.nodes.ron
Nodes(
    module: "package::shaders::nodes::terrain",
    nodes: [
        (fn: "erode_height", category: "Terrain", name: "Erosion", params: (strength: (range: (0.0, 1.0), default: 0.3))),
        (fn: "old_ridge", renamed_from: "ridge"),     // a graph that calls `ridge` is migrated in memory, with a warning
    ],
    hide: ["smooth_edge"],                              // not a node, and not reported as uncovered
)
```

An entry makes a node of a function that has no `@node`. `hide` lists the helpers of a module (and what a graph cannot represent). The built-in libraries use `hide` for their internals (`cell_hash2`, `fade3`, ..).

### One function, one type, and the space of a vector

WGSL has no overloads, so a library function has one type: `math::length_squared` and `math::project` are for `vec3`, and the other widths are their own functions and nodes (`length_squared2`, `length_squared4`, `project2`, `project4`: **Length Squared 2D**, **Project 4D**, ...). The intrinsics (`Add`, `Mix`, `Dot`, `Normalize`, ..) are polymorphic and take whatever width you wire. A node that picks the function by the connected type (an `@overload` annotation) needs the type pass and the editor's wire check to know about it; it is a bead for after v0.7.0.

`/// @space(world)` says that a function always returns a vector in one space (`object`, `world`, `view`, `clip` or `tangent`): `uv::normal_from_height` returns a world-space normal. The compiler uses it for one diagnostic: a world-space normal (that node, `Input("world_normal")`, a world `Transform`) that reaches `SurfaceOutput.normal` through `Reroute`, `StaticSwitch`, `Normalize`, `Mix` or `Select` while `settings.normal_space` is `Tangent` (the default) is a `graph::contract` warning, `set normal_space: World in settings`, with a one-click button in the Problems list.

### The coverage test

Every function of the libraries (the seven `LIBRARY` modules, `scene`, `light_std`, `shading::*` and the particle blocks) must be a node, hidden, or skipped on purpose; a new function that is none of them fails `cargo test -p bevy_prism --test node_library` and `-p prism_nodes --test library`. The same test pins what is skipped, checks that no annotation names a port that does not exist, and regenerates [`shader-graph-nodes.md`](shader-graph-nodes.md) (`PRISM_UPDATE_GOLDEN=1`). `cargo test -p prism_asset --features graph --test graph_compile` compiles **one node per library function with its default inputs** and validates the result with naga.

## 8. What it compiles to

The text a person would write: labels are variable names, single-use arithmetic is inlined with the least parentheses its tree needs (the compiler never re-associates, folds or reorders), a node used twice, a labeled node and a library call are bound with `let`. This is the compiled `moss_stone` ([`moss_stone.wesl`](../../crates/prism_nodes/tests/golden/moss_stone.wesl)):

```wesl
// Generated from materials/moss_stone.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::fbm3;
import bevy_prism::uv::triplanar_sample;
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
    let up = dot(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let breakup = fbm3(in.world_position * 1.9, 4, 2.0, 0.5);
    let moss = smoothstep(0.35, 0.7, up * 0.85 + breakup * 0.55 - 0.2) * moss_stone::params.moss_amount;
    s.base_color = mix(albedo.rgb * moss_stone::params.tint.rgb, moss_stone::params.moss_tint.rgb, moss);
    s.roughness = mix(0.82, 0.95, moss);
    return s;
}
```

It is a **pure function** (`prism_nodes::compile`, no Bevy, about 0.06 ms for this graph in release): the same graph always gives the same bytes, whatever the order of the nodes in the file, their ids or their positions; what the outputs do not reach is not emitted. The generated text is mirrored for wgsl-analyzer like any generated module.

## 9. Errors and hot reload

Every problem is a `GraphDiagnostic` with a **code** (`graph::type`, `graph::stage`, `graph::input`, `graph::node`, `graph::property`, `graph::cycle`, `graph::structure`, `graph::contract`, `graph::syntax`, `graph::subgraph`); a call to a function that is not a node says how a function becomes one, the node and port, `file:line` of the node in the `.pgraph` and a `help:`:

```
error[graph::type]: `Mul` input `b` takes `f32` or a float vector, but is connected to a `Texture2d`
  --> errors/type_texture.pgraph:14:59 (node `base`, port `b`)
   |
14 |         (id: "base", op: Mul, in: (a: From("rgb", "rgb"), b: From("albedo")), at: (200, 0)),
   |                                                           ^^^^^^^^^^^^^^^^^
   = help: sample the texture first (`SampleTexture2d`)
```

They are raised as `ShaderError` (so the Errors panel, the overlay and "Open ..." work) and kept in the `GraphDiagnostics` resource. A bad edit never reaches the pipeline cache: the loader fails, the last good shader keeps drawing. Errors of the generated text that naga or the binding validation find later are mapped to the node through the source map.

**One module per definition** (prism-c9z.11). The generated module is `prism_generated::<name>`. Two live materials with the same name and different layouts used to conflict (the second drew with the first's layout and a warning); now the second is generated into `prism_generated::<name>__<id>` and draws with a copy of the compiled text whose `import prism_generated::<name>;` says `import prism_generated::<name>__<id> as <name>;` (the copy follows the original when it changes, and the gate protects it like any shader). Nothing changes for a name used once, and `DynamicDefs::conflicts` is gone.

What an edit costs (pipelines rebuilt): **moving a node, a comment or a group: 0**; editing a param default, or a value in a `.mat.ron`: 0; the echo of the editor's own save: 0; editing a constant or a wire: 1, the same as editing a `.wesl` today.

## 10. Editing a graph in the workspace

Open the inspector's **Nodes** tab (`PRISM_INSPECTOR=Nodes`): it is the **Graphs** list (a filter field, kind chips, one row per `.pgraph` with its file and a dot for unsaved edits), with the card of the open graph under it. A click opens a graph in the editor; a **double click or `Enter`** opens its **workspace**, which covers the scene left of the zone; `Esc` returns to the scene ([the controls and every key](inspector.md#nodes)). The example `graph_editor` is a sphere drawn by `materials/graph_editor.pgraph`:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Nodes PRISM_CANVAS=1 \
  cargo run -p bevy_prism --example graph_editor --features inspector
```

![The workspace on texture_chain: toolbar, blackboard, canvas, drawer, and in the zone the main preview over the selection inspector](../ux/img/u7/real_workspace-texture-chain.png)

| Zone | What it is |
|---|---|
| **Toolbar** (40 px) | `Nodes > graph` with the kind and the node count, save, undo, redo, **tidy** (`Shift+T`: the whole graph, or the selection when it holds two nodes or more), minimap, previews on and off, data flow, a **view menu**, the compile chip (`compiled 0.6 ms`, `applying...`, `paused`), pause compile, the zoom, maximize and close |
| **Blackboard** (left, 260 px, resizable, `Shift+1`) | the graph's properties in sections: **Params**, **Textures**, **Variants**, **Instance**, **Globals**, **Curves and gradients**. A row has the type's glyph in the type's color, the name, a dot (green when a node reads it), and the default's own control. A click selects the property (the inspector shows it), **Alt + click** selects the nodes that use it, a **double click** puts the cursor in its name, **dragging a row onto the canvas** adds a **Property** node there, `+` adds a property of a kind, the filter and the **Unused** chip narrow the list |
| **Canvas** | the nodes, the wires, the groups and the notes of [section 10.1](#the-canvas) below |
| **Drawer** (bottom, 180 px, resizable, `Cmd+J`) | **Problems** (a row for each, with **Select node** and a fix button when the editor has one), **Code** (the generated WESL with the selected node's lines marked, and **Copy**), **History** (the graph's undo steps; a click jumps there, in one compile) |
| **Main preview** (in the zone's Nodes page) | the material on a sphere, cube, plane or torus: drag to orbit, the wheel dollies, chips for the mesh, the light (Studio, Sun, Rim, Flat) and the background (dark, light, checker, gradient), a size chip (S, M, L), "Previewing Material" or the node you pinned, and the light direction of the light nodes' previews as two fields that follow your drag. It draws **on demand**: 24 frames after anything changed, and not at all while nothing does |
| **Selection inspector** (in the zone, under the preview) | nothing selected: the graph's settings (**Graph**, **Surface**, **Pipeline**, **Depth and fog**, **Features**, each a collapsible category); a node: its header card, **Pin preview**, **Show code**, **Promote**, then the categories **Node** (label, value, the thumbnail's eye, size and shape), **Inputs** (each port's constant as a control, or where it comes from and the conversion), **Generated code**, **Used by**, **Graph settings**; several nodes: group, duplicate, copy, cut; a group or a note: title, color, text; a wire: its type, its ends and the conversion; a property: its kind, name, type, default and range, who uses it, delete |

The **view menu** switches between the workspace and **Overlay**, today's inset canvas over the scene, and shows or hides the blackboard and the drawer; the sizes of the zones and the mode are remembered in `.prism/ui.ron`. Holding **`\`** (the **peek**) hides the whole workspace so you see the object the graph feeds, and releasing it brings it back.

Build a graph with nothing but these: the blackboard's `+` adds a param and the inspector's number sets its default, `Tab` over the canvas adds `color`, `mul` and `saturate`, a row dragged from the blackboard makes the Property node, and four wires finish it. The `graph_editor` check does exactly that (phase 7c of its script) in a real window, with real pointers where the pointer matters.

![A row of the blackboard in the air on its way to the canvas](../ux/img/u7/real_blackboard-drag.png)

<a id="the-canvas"></a>Tap `Tab` (or Space) over empty canvas, type `color`, `Enter`: a Color node. Drag from its output to empty canvas, type `mul`, `Enter`: a Mul connected to it. Drag from the Mul's output to `base_color` of the output node: the sphere turns the color you made, because the edit was compiled and the generated shader replaced. Cmd + `Z` takes it back, exactly. The quick-add list scrolls with the wheel and the trackpad and has a scrollbar.

![The texture chain on the canvas of the node editor: category colors and icons, typed port shapes, real thumbnails](../ux/img/u6/real_texture-chain.png)

The canvas follows the node editor mockup (`docs/ux/mockups/node_editor.html`): nodes are 200 px wide with a 28 px title bar tinted by the **category** of the node (from the library's `@node(category = ..)`), a radius of 8 px and a drop shadow (graphs of more than 128 nodes draw none), a typed glyph for every port (shape and color), required inputs marked, wires that flow where the value changes in time, a minimap, smart guides, a cut stroke, folding, tooltips and context menus. The gestures are in [the inspector guide](inspector.md#keys-and-gestures); [more pictures](../ux/img/u6/).

![The inspector on a node: its header card, the Node and Inputs categories](../ux/img/u7/real_inspector-node.png)

![The drawer with a problem: Select node](../ux/img/u7/real_drawer-problem.png)

### The authoring flow

![The quick-add: chips, the ranked list with the synonym that matched, the docs pane with the input a dropped wire will connect to](../ux/img/u8/real_quick-add.png)

**Quick-add** (`Tab`, a Space tap, "Add node..." in the context menu, or a wire dropped on empty canvas) is a 564 by 350 px popup: the search field, the chips **All**, **Recent**, **Favorites**, **Math**, **Color** and **Texture** (`Left` and `Right` switch them while the field is empty), the list, and a docs pane with the highlighted node's description and **signature** (each input with its type and default). The list is ranked by how well the name matches, then by what you added last and most often (a star adds a bonus): a name's exact prefix always wins, and with an empty field it opens on your recents, so it is never empty. **Synonyms** find a node under another name: `lerp` finds **Mix** (the row says `lerp`), `clamp01` finds **Saturate**; they live in the library's `@node(keywords = "..")`. Typing a number makes a node, and the first row says which: `0.5` is a `Const`, `1,0,0` a `vec3`, `#ff8800` a `Color`, `*`, `+`, `-`, `/` the arithmetic node. Dropped from an output of type `f32`, the list keeps the nodes that take an `f32` and each row shows **the input it will connect** (`-> t`): a function names it with `@node(default_input = "t")`, the intrinsics have a table (a `Mix` takes the wire as `t`, a `Smoothstep` as `x`). `Enter` adds, `Shift+Enter` adds and stays open (the next node goes to the right), `Tab` completes the name, `Ctrl+Up` and `Ctrl+Down` jump by category, `Ctrl+D` stars, `F1` opens the full documentation, `Esc` closes. The wheel, a trackpad and the scrollbar scroll the list.

**Rename, notes, groups.** A double click on a node's title (or `F2` on the selection) puts a text field there: `Enter` commits one `SetLabel`, `Esc` cancels. A **note** is multi-line and edited in place the same way (`N` adds one at the pointer; `Enter` is a new line, Cmd + `Enter` or a click elsewhere commits). **Cmd + `G`** groups the selection; a double click on a group's title renames it, selecting it shows **six color dots** on its bar (a click sets the color), its title bar moves every node in it, a node dragged out of the frame leaves the group and one dropped inside another group's frame joins it (a group left with no member is removed), and the frame grows in steps of 16 units.

![A muted node: hatched header, veiled body, dashed wires through it](../ux/img/u8/real_mute.png)

**Mute** (`M`) bypasses nodes without deleting them. A muted node's consumers read **the first input whose type converts to its output's** (a `Mul` passes `a`, or `b` when `a` is not wired), a muted `Const` becomes a zero, and a node nothing can pass through (a texture sample: a `vec2` is not a `vec4`) refuses with a message (`Sample Texture2d can't be muted: no input passes through`). It is **graph semantics**, not view state: it changes the generated text, is saved in the file (`mute: true`) and is one undo step; the node shows a hatched header with a mute icon, a veiled body and dashed wires. Output nodes cannot be muted.

![The texture chain before and after Tidy](../ux/img/u8/real_tidy-texture-chain.png)

**Tidy** (`Shift+T`, the toolbar, the canvas menu) lays the graph out in columns by the longest path from the sources (sources at the left, output nodes in the last column), orders each column to reduce crossings, keeps the members of a group together, leaves 80 units between columns and 32 between nodes, and snaps to the grid. It never overlaps two nodes, applying it twice changes nothing more, it is one undo step and it moves the boxes in 220 ms (at once under reduced motion). With two or more nodes selected it tidies those and keeps their top left corner. **Straighten** (`Shift+S`) moves each selected node vertically so its output row is level with the input row of the node it feeds.

**Surface Output** groups its ports under captions: **SURFACE** (`base_color`, `normal`, `metallic`, `roughness`, `emissive`, `occlusion`, `alpha`), **FEATURES** (the ports of the features the graph settings turn on; `OFF` otherwise) and **+ N more ports** for the rest; a click on that row opens them, and a port with a wire is always shown.

**Documentation and keys.** `F1` on a node (or the **docs** link and the `...` menu of the inspector's header card) shows its description, the signature with defaults and the WESL path of a library function; `?` shows the shortcuts of the key map in use. Double click a **subgraph** node to enter it: the toolbar's breadcrumb gains the parent (`rock_graph >`), a click on it or `Esc` returns. The inspector marks a value that is not the default with a dot and a reset arrow (a label, a muted node, a constant on a port), shows the conversion of a wire as `v4->v3`, and the drawer's problem rows have a fix button when the editor can offer one (`Fix: use xy` for a swizzle mask that mixes letters of the two sets).

### Build a material

The example `graph_basics` builds a stripe-and-gradient look **from scratch with commands**, the same ones the canvas sends: a `New` graph, its properties (`stripes`, two colors, a texture, a variant), the nodes and wires, then undo, copy and paste, **Save to a temporary copy of the assets folder** and hot reload:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=1800 \
  cargo run -p bevy_prism --example graph_basics --features inspector
```

Without `PRISM_EXIT_AFTER` the graph is built and left open; open the workspace from the Nodes tab and edit it by hand (Save writes the temporary folder, which is removed at exit). By hand the same look is: add the properties on the blackboard (`+`), then in the canvas add `Input uv`, a `Swizzle x`, a `Mul` by the `stripes` property, `Fract`, `Step`, a `Mix` of the two colors by the step, a second `Mix` for the gradient, a `Mul`, a texture sample behind a `StaticSwitch`, and wire the result to `base_color`.

### Previews: seeing each step

Open the second example graph to see what each node does, step by step. `materials/graph_preview/texture_chain.pgraph` is a chain of texture effects on a brick texture: the UV, `TilingOffset`, the texture sampled at it, an overlay blend with a color, the luminance, a posterize and a normal made from the two. Its material (`texture_chain.mat.ron`) gives it the texture; the canvas shows **a thumbnail on every node**, each node's own output on the texture's real UVs, and the eye in a title bar closes one:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Nodes \
  cargo run -p bevy_prism --example graph_editor --features inspector
# then double click texture_chain in the Nodes tab
```

![A texture-effect chain with a thumbnail on every node](../img/v0.7.0/shader-graph-preview-chain.png)

Select a node and press **Pin preview** in the inspector to see its value on the main preview with the material's own textures, until you press **Show material** on the picture (the pinned node is saved in the file). The choices you make (the eye, the size and the shape of a node's thumbnail, the light, the default size, and the main preview's mesh, light preset, background and pinned node) are saved in the `.pgraph` on Save (`look:` on a node, `preview:` on the graph) and never reach the compiler, like a node's position. The thumbnails **survive** closing the canvas and switching tabs (the atlas keeps its pixels, so coming back redraws nothing); a node that has no picture says why, and a picture older than the graph is dimmed until the new one is drawn. A thumbnail is a test too: `prism_inspector_core/tests/graph_preview.rs` checks, for this kind of chain, that every tile differs from the previous one by pixels and that each equals a reference render of that sub-expression, bit for bit. The rules and the costs are in [the inspector guide](inspector.md#previews).

### Properties, settings and layout

The blackboard and the inspector edit the graph's properties and settings. A property can be added, removed, renamed (the nodes that read it follow), retyped, given a default and a range; a **Promote to property** turns a constant into a param without changing the look. Every change of the layout (a property added, removed or retyped, a setting that is part of the pipeline) builds a **new definition** of the material and swaps it in atomically: the old one draws until the new one is in, a texture or an override you set on the material survives, and a graph with errors applies nothing. A change of only a default (or a range) is a value edit: it reaches the material at once with 0 pipelines. The materials that came from the graph are the `.pgraph` loaded as a material and every `.mat.ron` with `graph:`; editing a **subgraph** or a shared light graph recompiles every graph that uses it, open in the editor or not. `model: Custom` with `light: Wesl("...")` finds the hand-written light module in the asset folders, so a `Custom` graph compiles in the editor like in the loader.

### Save, Problems, Code and the clipboard

**Save** (Cmd + `S` or the button) writes the canonical text, atomically; its hash is remembered so the watcher's echo is ignored (0 pipelines); a hand-written file with comments is rewritten canonically on its first save, with a one-time notice. The drawer's **Problems** lists the diagnostics of the graph, its subgraphs, its light graph and the node library, **Select node** selects and frames the node, and the stage error of a surface value in a light chain has a **Route through custom** button. **Code** is the generated module with the selected node's lines marked. **Copy** (Cmd + `C`) puts a RON fragment of the selected nodes, their inner wires and constants (and the properties they read) on the system clipboard, **Paste** (Cmd + `V`) validates it with the same reader and remaps the ids, so it also pastes into another graph, another Prism process or a review comment; **Duplicate** is Cmd + `D`. Cmd + `G` groups the selection and a double click on a wire inserts a `Reroute`. The saved `.pgraph` has the groups, notes and reroutes; none of them reach the compiler.

What an edit does: moving a node, selecting, grouping and editing a note change no text, so they recompile nothing and rebuild 0 pipelines; a **value edit** (a default) is live; a wire, a constant, a label, a new node or a property change recompile the graph (a few milliseconds for hundreds of nodes) and, after a 175 ms debounce, rebuild the pipelines that use it, like a `.wesl` edit; **Pause compile** holds those back; a graph that does not compile keeps drawing with the last good shader and the nodes with a problem get a badge.

In code, the same thing is a message:

```rust
use prism_inspector_core::graph::{NodesPanelCommand, Source, Target};

fn wire(mut out: MessageWriter<NodesPanelCommand>) {
    out.write(NodesPanelCommand::Connect {
        from: Source::new("mul", "out"),
        to: Target::new("out", "base_color"),
    });
}
```

## 11. Post effects and particle modules

A graph can also write the hooks of a **typed host**: the `post()` of a `PostProcessMaterial` (`kind: Post`) and the `spawn()` and `update()` of a `ParticleModule` (`kind: Particle`). The Rust type owns the layout (its `#[param]`s, `#[curve]`s, `#[gradient]`s, the particle's attributes); the graph only writes the hooks, so `host: "<name>"` is required and the graph declares what it reads, as a typed surface host's graph does. Neither contract has a dynamic form (decision P5), so these graphs are never materials. Examples: `graph_post` and `graph_particles`.

### Post: a vignette

```rust
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/vignette_graph.pgraph", stage = AfterTonemap)]   // the graph is the shader
struct VignetteGraph { #[param] color: LinearRgba, #[param] intensity: f32, #[param] radius: f32, #[param] smoothness: f32 }

app.add_plugins(PgraphPlugin::default())               // before the effect that names a graph
   .add_post_process_material::<VignetteGraph>();
```

`kind: Post` ends in one `PostOutput` (`color`, a `vec4`; unconnected it is `in.color`, the image unchanged). `Input("uv" | "frag_coord" | "size" | "time" | "color")` read `PostInput`, `bevy_prism::post::sample_source(uv)` (the node **Sample Source**) and `load_source` read the image at other points, the `bevy_prism::scene` nodes read the prepass, and everything else of the basic set works. The vignette of [`post_effects`](../../crates/bevy_prism/examples/post_effects.rs), written as nodes, compiles to:

```wesl
fn post(in: PostInput) -> vec4<f32> {
    let aspect = vec2<f32>(in.size.x / in.size.y, 1.0);
    let d = length((in.uv - 0.5) * aspect) / vignette_graph::params.radius;
    let k = clamp(1.0 - d * d, 0.0, 1.0);
    let factor = pow(k, vignette_graph::params.smoothness);
    return vec4<f32>(mix(in.color.rgb, vignette_graph::params.color.rgb, (1.0 - factor) * vignette_graph::params.intensity), in.color.a);
}
```

It draws **the same pixels** as `assets/post/vignette.wesl` (0 of 3,072,000 differ in `graph_post`, `Tolerance::Exact` in `tests/graph_targets.rs`).

**Requirements.** A scene node says what it needs (`@requires(reads = depth)`). At registration the graph's nodes are checked against `#[post(reads(..))]`: `Scene Depth` in an effect without `reads(depth)` is an error on that node (`graph::contract`, with the attribute to add), the same way the effect would be skipped at runtime with a warning.

### Particles: embers

```rust
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/graph_embers.pgraph", capacity = 8192)]
struct GraphEmbers { #[param] rise: f32, /* .. */ #[curve] size_over_life: ParticleCurve<f32>, #[gradient] color_over_life: ParticleGradient }
```

The layout is declared in the graph's `kind`: `Particle(layout: "prism_generated::ember::Ember", attributes: [(name: "pos", ty: Vec3), ..])` (no `layout:` is the standard particle, `bevy_prism::vfx::Particle`). The editor fills it from the registered module when the graph is opened.

| Node | Is |
|---|---|
| `SpawnOutput`, `UpdateOutput` | one port per attribute; **an unconnected port keeps the particle's value** (`in.particle` in `spawn()`, `p` in `update()`) |
| `Attribute("vel")` | the attribute **as the hook found it** (`in.particle.vel`, `p.vel`); a write never changes what another node reads |
| `Input(..)` | the fields of `SpawnInput` (`index seed time dt origin world_from_local from_event emit_position emit_normal emit_user spawn_t`) or `UpdateInput` (`index seed time dt origin slot`), and `life01`, the particle's age over its life |
| `Property("lift")` | a `#[param]`: `<host>::params.lift` |
| `Curve("size_over_life")`, `Gradient("color_over_life")` | the baked tables, sampled at `t` (`<host>::size_over_life(t)`) |
| `PlayerParam("rise")` | the param as a `Vfx` binds it **per player** (`<host>::rise_for(in.instance)`) |
| the particle blocks | every `bevy_prism::particles::*` function that is a node: shapes, forces, random, orientation, over-life helpers |

`spawn()` and `update()` are compute: no derivatives, no `textureSample` (a `...Level` sample works), no scene reads. The embers of `graph_particles` compile to:

```wesl
fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let shape = disc(in.seed, graph_embers::params.radius);
    let rise = graph_embers::rise_for(in.instance);
    let vel_seed = hash_seed(in.seed, 49u);
    let vel_random = random(vel_seed);
    let life_seed = hash_seed(in.seed, 119u);
    let life_random = random(life_seed);
    p.pos = (in.world_from_local * vec4<f32>(shape.position, 1.0)).xyz;
    p.vel = vec3<f32>(0.0, rise * (0.7 + 0.6 * vel_random), 0.0);
    p.life = graph_embers::params.life * (0.8 + 0.4 * life_random);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let curl = curl_noise((p.pos - in.origin) * 0.5, in.time);
    let glow = graph_embers::color_over_life(life01(p));
    let shrink = graph_embers::size_over_life(life01(p));
    q.vel = drag(p.vel + curl * graph_embers::params.sway * in.dt, 0.4, in.dt);
    q.color = glow * graph_embers::params.tint;
    q.size = graph_embers::params.base_size * shrink;
    return q;
}
```

Run against its hand-written twin (`graph_embers_ref.wesl`) with the same seed and steps, the graph gives **the same particles bit for bit** (`ParticleSim`, `tests/graph_targets.rs`), and in `graph_particles` the same counts (733 born, 524 alive at frame 170) and the same ranges of every attribute read back from the GPU.

**What a graph does not do here.** Colliders belong to the emitter's collision response and the world pass, not to `spawn()` and `update()`, so `collide::contact` is not a node; the curve tables are the `Curve` and `Gradient` nodes (`over_life::curve_sample` takes the raw table); the random functions that take a pointer to a seed need state a graph does not have, so a graph gets its randomness from `Input("seed")` into the pure `hash_seed` and `random` nodes (salt each use, as the embers do).

**Checked at registration.** The host's schema (`GraphHosts`, filled from `PostEffectRegistry` and `ParticleModuleRegistry`) is compared with the graph every time either changes: a property the Rust type lacks or types differently, a layout or an attribute it lacks (an error on the node that writes it), a `PlayerParam` a `Vfx` cannot bind. If a bad attribute still reaches the shader gate, naga's `invalid field accessor `heat`` is mapped to the node and port that write it.

**Fill from host.** Opening a hosted graph declares what its host offers; if the host registers later (or the Rust type gains a `#[param]` while the graph is open) the **Fill from host** button in the Properties section does it again, in one undo step. **Convert to code** writes the `PostProcessMaterial` or `ParticleModule` struct for the host from what the graph declares (section 12).

No thumbnails for either kind (a post node works on a camera pixel, a particle node on a particle's state: they have no picture of their own); the tab says so.

## 12. Export: Convert to code and Publish as node

A graph is a front end, and you can always leave it. **Convert to code** (the button in the Nodes tab and in the canvas header, `NodesPanelCommand::ConvertToCode`, `prism_nodes::export`) writes two files next to the graph and from then on they are yours; the export is **one-way** on purpose, there is no WESL-to-graph import:

- **`<name>.wesl`**: the same text as the live compile with the header `// Exported from materials/rock_graph.pgraph. This file is yours now; it no longer follows the graph.`; subgraphs stay functions of the module (`fn wet_grade(..)`), the names are the graph's labels.
- **`<name>.rs`**: a snippet (Prism does not compile it) with the derive struct, one field per property with its attribute, the derive's own attribute from the settings, a constructor with the graph's defaults and the `add_*` call.

```rust,ignore
// materials/rock_exported.rs (from the 71-node rock; the exported text is materials/rock_exported.wesl)
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/rock_exported.wesl")]
struct RockExported {
    #[param]
    tint: LinearRgba,
    #[param(range = 0.0..=1.0)]
    moss_amount: f32,
    #[texture]
    albedo: Handle<Image>,
    #[texture]
    normal: Option<Handle<Image>>,
    #[variant]
    triplanar: bool,
    /// Per entity (the generated `<Type>Instance` component).
    #[instance]
    wetness: f32,
    // ...
}
// In your app: app.add_surface_material::<RockExported>();
```

Every kind has both files:

| Kind | `<name>.wesl` | `<name>.rs` |
|---|---|---|
| `Surface` | `surface()`, `vertex()`, subgraph functions, `light()`/`ambient()` of `model: Graph` | `#[derive(SurfaceMaterial, Asset, TypePath, Clone)]`, `#[material(shader, model, blend, cull, double_sided, prepass, shadows, oit, reads_scene_color, render_method, sort_bias, features(..), globals(..))]` (only what differs from the derive's defaults), `#[param(range = a..=b)]`, `#[texture]` (`dim = "cube"` and the others), `#[variant]` (an enum variant becomes a `GpuType` enum), `#[instance]`, `add_surface_material` |
| `Light` | `light()` and `ambient()` | the fields they read (a `Light` is not a material: paste the functions into a material with `model = Custom`) |
| `Subgraph` | the function and its struct | the `import package::..::{..};` line to use it |
| `Post` | `post()` | `#[derive(PostProcessMaterial, Component, Clone, Debug)]`, `#[post(shader, stage = AfterTonemap, reads(..))]` (the `reads` the nodes need), `#[param]`s, `add_post_process_material` |
| `Particle` | `spawn()` and `update()` | `#[derive(ParticleModule, Asset, TypePath, Clone)]`, `#[particles(shader, capacity = 8192, layout = ..)]`, `#[param]`, `#[curve]` (`ParticleCurve<f32 \| Vec2 \| Vec3>`), `#[gradient]`, `add_particle_module` |

What the graph does not know, the snippet says: a texture's loading settings (`normal_map`, `srgb`), the post stage and the particle capacity are the host's choices. A graph with an error exports nothing (the Save line says why). The exported module name is the graph's (or its host's); **`name`** exports under another one (`ConvertToCode { name: Some("rock_exported") }`), which is what lets the exported material live in the same app as its graph (two materials of one name draw from one instance buffer). The files go through the same `MatSaveStore` as Save.

A **warning about names**: a `.pgraph` and a `.wesl` with the same stem in one folder collide, because Bevy builds the import path of a shader without its extension (`materials/rock.wesl` and `materials/rock.pgraph` are both `package::materials::rock`; the second to load replaces the first and Bevy warns). Name the graph differently from any hand-written module it lives next to; the acceptance demo's graph is `rock_graph.pgraph` for this reason.

**Publish as node** (the button, `NodesPanelCommand::PublishAsNode`, `prism_nodes::publish_node`) is the other direction of the loop between a subgraph and a library function: it writes a **subgraph** as one annotated WESL function under a node library root (`nodes/` by default; `shaders/nodes` and `materials/nodes` are roots too), and rescans the roots, so the palette lists it as **Subgraphs / Wet Grade** at once:

```wesl
// nodes/wet_grade.wesl
struct WetGradeOut { base: vec3<f32>, roughness: f32 }

/// Wet Grade: published from the `wet_grade` subgraph.
/// @node(category = "Subgraphs", name = "Wet Grade")
fn wet_grade(base: vec3<f32>, roughness: f32, wet: f32, moss: f32) -> WetGradeOut {
    var o: WetGradeOut;
    o.base = base * mix(1.0, mix(0.4, 0.75, moss), wet);
    o.roughness = mix(roughness, mix(0.1, 0.45, moss), wet);
    return o;
}
```

The function is the subgraph's own compile, so a material gets the same code either way; `@out(name)` keeps the name of a single output, `@stage(fragment)` is added when the body samples with derivatives or calls a fragment-only function, a texture input is one port. A test scans the published text back and finds the same ports. From then on the function is callable from hand-written code as well as from graphs.

![The Nodes tab after Convert to code](../img/v0.7.0/shader-graph-convert-to-code.png)

## 13. The acceptance demo: the rock

The hand-written `materials/rock.wesl` (70 lines: two variants, three textures, a per-entity wetness, `triplanar_sample`, `triplanar_normal`, `fbm3`) is the reference and is untouched. `materials/rock_graph.pgraph` is the same material as **71 nodes** and the `wet_grade` subgraph, and every construct of the WESL has a node:

| In `rock.wesl` | In the graph |
|---|---|
| `#[variant] triplanar`, `mossy` and their `@if` blocks | `Variant` properties and `StaticSwitch("TRIPLANAR")`, `StaticSwitch("MOSSY")`: the base color, the normal, the moss texture, the roughness and the moss each have one, and the compiler fuses the blocks that share a condition |
| `@if(HAS_NORMAL)` | `StaticSwitch("HAS_NORMAL")` on the optional `normal` texture |
| `triplanar_sample`, `triplanar_normal`, `fbm3` | `Call` nodes |
| the ground's normal-map math | `SampleTexture2d`, `Swizzle`, `Mul`, `Sub`, `Add` and `Normalize` (the `Const((1, 0, 0))` terms are constants on the ports) |
| `in.color.r` (the cavity) | `Input("color")` and `Swizzle("r")` |
| `rock::instance_at(in.tag).wetness` | `Property("wetness")` of an `Instance` property |
| the wetness grading | the `wet_grade` subgraph (one function, two outputs) |
| `s.normal_space = NORMAL_SPACE_WORLD` | `settings: (normal_space: World)` |

It is checked three ways, each a different claim, with one scene (a ground tile that uses the mesh UV and has no normal map, a mossy rock, a bare one and a small one, so every `@if` is on screen) drawn by the same entities with each family in turn under three rain fronts:

| | The graph | Layout from | Test |
|---|---|---|---|
| **(A)** | `rock_host.pgraph` as the `shader` of a typed `RockHost` that has `Rock`'s fields (`host: "rock_host"`) | the Rust type | `tests/graph_rock.rs` |
| **(B)** | `rock_graph.pgraph` loaded as a `DynamicSurfaceMaterial` (with `Instance("wetness")` through `DynamicInstance`) | the graph | same |
| **(C)** | `rock_exported.wesl`, the graph's "Convert to code", as the shader of a typed `RockExported` | the Rust type | same; the file is also a golden of the export |

**Result on Metal (Apple M4 Pro): `Tolerance::Exact` is not reached; the documented fallback holds.** The same hand-written rock drawn twice is bit for bit the same, and the three graph routes are the same picture as each other, but they differ from `rock.wesl` by **one level of 255 on 127 of 307,200 pixels (0.04 %; mean 0.0004)** in the test, and, in the window of `graph_rock` (4x MSAA and a tone mapper, 2 x 2 groups), by one level on 16,169 pixels over three captures per family (at most 0.146 % of a capture). The fallback `MaxDiff { max: 1, mean: 0.01 }` of the proposal (question 7) is what the test asserts. What is behind it, as far as it was taken: the graph's text is the same expression tree (the compiler never reorders, folds or simplifies), but not the same program (`let`s and fused blocks instead of `var`s and `*=`, a subgraph function, a hoisted shared product), and Metal's fast math contracts it a little differently; a hand copy of `rock.wesl` under another module name was exact (0 pixels), inlining the subgraph, moving the noise into the `MOSSY` block and recomputing `pos * scale * 2.3` as the hand-written file does changed nothing. The first run of the demo also found a **z-fight** of the test's ground tile against the preview floor (one pixel off by 131 levels, in every family and also in the hand copy): the tile stands above the floor now.

The compile of the rock graph, graph to text, is **0.35 ms** (release, best of 100; target 2 ms; `tests/perf.rs`).

```sh
cargo test -p bevy_prism --test graph_rock -- --nocapture          # A, B and C, with the numbers
PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example graph_rock   # in a window, prints PASS
```

`graph_rock` puts the four rocks side by side (code, typed host, dynamic graph, exported code), wets them with one rain front that sweeps the scene every 10 s, and prints `PASS` with the number of pixels that differ. The editor opens the 71 nodes with a thumbnail on each:

![The rock graph in the canvas](../img/v0.7.0/shader-graph-rock-canvas.png)

## 14. Water: a vertex chain, a varying and the scene

`materials/graph_water.pgraph` (76 nodes and the `wave` subgraph) is the lake of `water.wesl` in a graph, in the example `graph_water` next to the hand-written one (left half code, right half graph). It uses what a surface graph rarely does:

- **`VertexOutput`**: the three waves of `water.wesl` (the `wave` subgraph is its `wave()` function: `let phase = k * dot(d, p) - t * speed * k;`) lift `world_position` and write the analytic `world_normal`; `Transform(Object, World, Position)` makes the world position from the mesh's.
- **A `Varying`** carries the wave height to the fragment chain (a crest light; the `debug_height` variant shows it as a grey).
- **The `bevy_prism::scene` nodes**: the depth fade is `Scene Depth` minus `Fragment Depth` (both `@requires(reads = depth)`, collected in `Compiled::requirements`), and `Scene Color` reads what is behind the water, distorted by a ripple, through **`settings.reads_scene_color`** (the camera has `ScreenSpaceTransmission`; `prepass: false` keeps the depth read the bottom's).

The check (`PRISM_EXIT_AFTER=600`): with `debug_height` on, the grey of the water at twelve probe points has a **rank correlation of 1.000** with the height `water.wesl`'s `waves()` gives there (a Rust copy of it) at two moments, and it moves between them; the shallow water at the shore is lighter and greener than the deep water in the graph's picture and in the hand-written one (green 0.318 against 0.092 for the graph, 0.542 against 0.240 for `water.wesl`), `fade_distance: 20` turns the deep water shallow, and the submerged part of the buoy shows up red through the graph's water. The two waters are not pixel-identical (the graph has its own foam and refraction), and are not meant to be.

## 15. Keys at a glance

The full table is in [the inspector guide](inspector.md#keys-and-gestures). The ones you use all day, with the canvas open and no text field focused:

| Key | Effect |
|---|---|
| Space (tap), `Tab` | search and add a node |
| right click | the context menu of a node, a port, a wire or the canvas |
| `Cmd`/`Ctrl` + right drag | the cut stroke: delete every wire it crosses |
| `H`, the chevron in a title bar | fold a node: connected ports, title bar, open |
| `Ctrl` + `M` | the minimap: by itself, always, never |
| `+`, `-`, `0`, arrows | zoom, reset zoom, pan |
| drag from a port, drop on empty canvas | connect, or search a node that fits the type |
| middle drag (it glides on release), Space + drag, wheel (eased) | pan, zoom |
| `F`, `A` | frame the selection, frame all |
| `Delete`, Cmd + `D`, Cmd + `G`, Cmd + Shift + `G`, `N` | delete, duplicate, group, ungroup, a note |
| `M` | **mute** the selection (bypass: the node passes its first fitting input through); `M` again brings it back |
| `Shift` + `T`, `Shift` + `S` | **Tidy** (columns, sources at the left, no overlaps; one undo step) and **Straighten** (each selected node's output row level with the row it feeds) |
| double click a title, `F2` | rename in place (a note: edit its text; `Enter` is a new line, Cmd + `Enter` commits; `Esc` cancels) |
| `F1`, `?` | the selected node's documentation, the shortcuts of the key map in use |
| Cmd + `K`, "Key map: ..." or Settings | the **Blender** and **Unity Shader Graph** key maps (they add keys, never remove a default) |
| Cmd + `C`, `X`, `V` | copy, cut, paste (a RON fragment, also across graphs and processes) |
| Cmd + `Z`, Cmd + Shift + `Z` | undo, redo (100 steps, a drag is one) |
| Cmd + `S` | save |
| `\\` (held) | the peek: the workspace out of the way |
| `Shift` + `1`, `Cmd` + `J` | the blackboard, the drawer |
| `Esc` | close the palette, then the workspace |

## 16. Troubleshooting

| You see | It is | What to do |
|---|---|---|
| `graph::node: ... is not a node` on a `Call` | the function has no `/// @node` (or a sidecar hides it) | add the annotation (section 7), or `RescanNodeRoots` if the file is new |
| `graph::type: ... takes f32 ... but is connected to a Texture2d` | a texture wired where a value goes | sample it first (`SampleTexture2d`) |
| `graph::stage: ... is only valid in the fragment chain` | `textureSample`, derivatives or a scene read in `vertex()` or in a light chain | use the `Level` form, or carry the value with a `Varying`; in a light chain "Route through custom" |
| a `graph::contract` warning on `SurfaceOutput.normal` | a world-space normal into a tangent-space port: the picture is wrong and says nothing | the button **Set normal space: World**, or `settings: (normal_space: World)` |
| a feature port (`clearcoat`, `transmission`, ..) is ignored | the feature is off | add it to `settings.features` (a warning says so) |
| the material keeps its old look after an edit | the graph has an error: the last good version keeps drawing | the Problems list; **Pause compile** is off? |
| `Shader module path ... was registered to a different shader` | a `.pgraph` and a `.wesl` with the same stem | rename one of them (section 12) |
| a hosted graph's palette lacks an attribute or a param | the host registered after the graph was opened | **Fill from host** |
| `graph::contract: ... arrives with` | a kind or a feature that is not built | section 17 |
| two materials of one name draw from one buffer | an exported material next to its graph | export under another `name` |
| no thumbnails | a vertex-chain node, a `Varying`, derivatives, a scene read, a matrix; a post, particle, light or subgraph graph; a typed host | the slot says why; **Preview node** works for the rest |
| the first draw after swapping a material and its instance component on a live entity is wrong | the instance component of the new material is stale until it is written again (prism-3xc.26) | write the instance value again (touch the component) |
| `Exact` fails by one level on a few pixels against a hand-written twin | Metal's fast math on a program of another shape | compare with `MaxDiff { max: 1, mean: 0.01 }` (section 13) |

## 17. Not in v0.7.0

- **Compute graphs** (`Kernel`) and `#[storage]` buffer nodes: v0.8.0 candidates (a graph is an expression DAG; loops and atomics are another design).
- **`surface2d()` and `sprite()` targets** and 3D data in a dynamic 2D material (prism-c9z.55).
- **Thumbnails** for matrices, cube, 3D and array textures, shared light graphs, light graphs and subgraphs on their own, derivative users and `Time` animation, post and particle graphs; per-tile redraws (prism-c9z.69 to c9z.73).
- **An `@overload` annotation** that picks the width of a library function by the connected type, and the other widths of the blend and color functions (they are `vec3` only).
- A storage texture as a graph property, `StaticSwitchEnum` inside a subgraph or a shared light graph, the instance array on the `GpuInstances` path, scene reads in light chains, `renamed_from` inside subgraph and light-graph files.
- A row editor for a subgraph's ports and a particle graph's attributes (they are one line of `name: Type` text), editing a node's label and a note on the canvas, an auto-arrange command, and an upstream request to Bevy to skip a `Modified` whose shader source did not change (the no-op guard does it for generated shaders).

A graph that uses something that is not built says so with a `graph::contract` or `graph::stage` error that names the chain or the session. Everything above is a bead labeled `post-v0.7.0`.
