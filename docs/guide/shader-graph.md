# The shader graph (in progress)

> **Status: in progress.** Session G1 built the format, the compiler for `surface()` and `vertex()` and the loaders. Session G2 built the **node library**: the `/// @node` scanner, `.nodes.ron` sidecars, the full basic set, every function of the WESL libraries as a node, and nodes from your own `.wesl` (sections 3 to 5; the list of every node is [`shader-graph-nodes.md`](shader-graph-nodes.md)). Subgraphs, lighting, the editor, preview and export come in G3 to G9 and extend this guide (G9 writes the full one). Design: [`shader-graph-proposal.md`](../shader-graph-proposal.md), what G1 and G2 changed: its "Deviations (G1)" and "Deviations (G2)".

A **shader graph** builds a material, a post effect or a particle module **without writing WESL**, and it still ends up as the same WESL, the same pipelines and the same cost. A `.pgraph` file is a graph; the compiler writes the user module of the `surface@1` contract from it. There is no runtime and no interpreter: after compilation everything is what a hand-written `.wesl` goes through (the shader gate, hot reload, the binding validation, the pipelines). If you delete `prism_nodes` from the app, the generated text still works.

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
    name: "moss_stone",          // prism_generated::moss_stone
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
- **Properties**: `Param`, `Texture` and `Variant` work in a dynamic material today; `Instance` and `Global` parse and compile, but a dynamic material cannot hold them yet.

## 3. What a graph can do

**Nodes.** The compiler knows 90 **intrinsics**, written as operators and builtins (no call), and every annotated function of the WESL libraries is a **library node** (`Call("bevy_prism::noise::fbm3")`): 289 nodes in all, listed by category with their ports in [`shader-graph-nodes.md`](shader-graph-nodes.md). The basic set of proposal §2.4.1 is complete:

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
| Everything else | noise, SDF, random, the scene reads (`bevy_prism::scene`), the lighting helpers (for G3) and the particle blocks (for G8) |

**Types** are WGSL's. Implicit conversions: a scalar splats into a vector, a vector truncates into a narrower vector port (`.xyz`), `i32`/`u32` convert to `f32`; everything else is an error with a `help:` (a narrower vector to a wider one needs `Combine` or `Append`, a vector to a scalar needs `Swizzle` or `Split`, `f32` to an integer needs `ToInt`). Matrices go only where they make sense: `Mul`, `Transpose`, `Determinant`, `SplitMatrix` and the ports of library functions that take a matrix; their sizes must agree (a `mat3x3` multiplies a `vec3`).

**`Transform`** goes through world space, in as many steps as needed, and writes only what the contract can: object space is the mesh matrix, which only `vertex()` has (`Transform(Object, World, Position)` is `local_to_world`); view and clip space come from the camera in either chain (`bevy_prism::scene::world_to_view`, `world_to_clip`, ..); tangent space is built from the fragment's normal and tangent, so it is fragment only. Clip space holds positions (a `vec4`), tangent space directions and normals. A conversion the contract cannot write (object to tangent, a direction in clip space) is a `graph::contract` error that says why, and a node in the wrong chain a `graph::stage` error. `ToWorldPosition` and `ToWorldNormal` of G1 are read as `Transform(Object, World, ..)`; `ToWorldTangent` is gone.

**The vertex chain**: a `VertexOutput` node has one input per `VertexOut` field and the graph gets a `vertex()`. A value computed there reaches the fragment chain through a `Varying` (at most 6, locations 10 to 15; integers are flat); a fragment value used in the vertex chain, or the other way, is a `graph::stage` error. `Input("world_from_local")` and `Input("normal_from_local")` are matrices now, so `Mul(Input("world_from_local"), Append(p, 1.0))` works too.

**Static switches**: `StaticSwitch("TRIPLANAR && !MOSSY")` has an `on` and an `off` input and becomes a `var` assigned in two `@if` blocks, in the `rock.wesl` style. Nodes used by one branch live in its block; switches with the same condition share their blocks.

**Escape hatch**: `Expression("a * 2.0", F32)` is one WESL expression over the inputs `a` to `d`, pasted as written.

## 4. The node library

A library node is a plain WESL function. The compiler writes `import bevy_prism::noise::fbm3;` and the call; it needs nothing else, and the function stays callable from hand-written code. The library lives in the **`NodeLibrary` resource** (`prism_asset`, added by `PgraphPlugin`):

| Where | What | When |
|---|---|---|
| the built-in modules | `bevy_prism::{math, random, color, noise, sdf, uv, scene, light_std, shading::*}` | scanned when the plugin is built, so no graph can load before them |
| every `register_wesl_module` | the particle blocks (`bevy_prism::particles::*`), your generated or embedded modules, with `register_wesl_sidecar` for their `.nodes.ron` | when the app is complete, and again whenever the registry changes |
| the **roots** | the `.wesl` files (and their `.nodes.ron`) of `NodeLibrarySettings::roots`, default `nodes`, `shaders/nodes` and `materials/nodes` | at startup; a file saved later is scanned on the next frame |
| the modules a graph imports | `Call("package::materials::shade_lib::shade")` | when the graph loads (it is a loader dependency, so editing the module reloads the graph) |

`NodeLibrary::snapshot()` is what the compiler reads; `get(path)`, `errors()` (a module that did not parse keeps its last good nodes), `notes()` and `generation()` are for tools. A `.wesl` created in a root after startup needs a `RescanNodeRoots` message (the settings changing sends one); an edit of a file that is already loaded needs nothing.

**Hot reload.** An edit of a module scans it again on the next frame. The graphs that call a function whose ports, defaults or stage changed (or that was added or removed) compile again; an edit of a body or of a doc line changes no signature, so no graph recompiles (the module's own shader changes and Bevy rebuilds its pipelines). A graph that called a function that did not exist yet compiles when the function appears.

## 5. Writing a node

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

### The coverage test

Every function of the libraries (the seven `LIBRARY` modules, `scene`, `light_std`, `shading::*` and the particle blocks) must be a node, hidden, or skipped on purpose; a new function that is none of them fails `cargo test -p bevy_prism --test node_library` and `-p prism_nodes --test library`. The same test pins what is skipped, checks that no annotation names a port that does not exist, and regenerates [`shader-graph-nodes.md`](shader-graph-nodes.md) (`PRISM_UPDATE_GOLDEN=1`). `cargo test -p prism_asset --features graph --test graph_compile` compiles **one node per library function with its default inputs** and validates the result with naga.

## 6. What it compiles to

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

## 7. Errors and hot reload

Every problem is a `GraphDiagnostic` with a **code** (`graph::type`, `graph::stage`, `graph::input`, `graph::node`, `graph::property`, `graph::cycle`, `graph::structure`, `graph::contract`, `graph::syntax`); a call to a function that is not a node says how a function becomes one, the node and port, `file:line` of the node in the `.pgraph` and a `help:`:

```
error[graph::type]: `Mul` input `b` takes `f32` or a float vector, but is connected to a `Texture2d`
  --> errors/type_texture.pgraph:14:59 (node `base`, port `b`)
   |
14 |         (id: "base", op: Mul, in: (a: From("rgb", "rgb"), b: From("albedo")), at: (200, 0)),
   |                                                           ^^^^^^^^^^^^^^^^^
   = help: sample the texture first (`SampleTexture2d`)
```

They are raised as `ShaderError` (so the Errors panel, the overlay and "Open ..." work) and kept in the `GraphDiagnostics` resource. A bad edit never reaches the pipeline cache: the loader fails, the last good shader keeps drawing. Errors of the generated text that naga or the binding validation find later are mapped to the node through the source map.

What an edit costs (pipelines rebuilt): **moving a node, a comment or a group: 0**; editing a param default, or a value in a `.mat.ron`: 0; the echo of the editor's own save: 0; editing a constant or a wire: 1, the same as editing a `.wesl` today.

## 8. Not yet

Light models authored as nodes and `model: Custom` (G3: the `Light` kind, the lighting nodes, and the functions the library tags `@stage(light)` and `@stage(ambient)` today), subgraphs (G3), the data a dynamic material cannot hold yet (G4), the editor (G5, G6), previews (G7), post and particle graphs (G8: the particle blocks are `@stage(compute)` nodes already), "Convert to code", "Publish as node" and the rock demo (G9). A graph that uses what is not built yet says so with a `graph::contract` or `graph::stage` error that names the chain or the session.
