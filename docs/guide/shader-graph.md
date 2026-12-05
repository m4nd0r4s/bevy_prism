# The shader graph (stub)

> **Status: a stub.** Session G1 built the format, the compiler for `surface()` and `vertex()` and the loaders; the node library, subgraphs, lighting, the editor, preview and export come in G2 to G9 and extend this guide (G9 writes the full one). Design: [`shader-graph-proposal.md`](../shader-graph-proposal.md), what G1 changed: its "Deviations (G1)".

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

## 3. What a graph can do (G1)

The compiler knows the intrinsics `Add Sub Mul Div Mod Neg Abs Sign Floor Ceil Round Fract Min Max Clamp Saturate Mix Step Smoothstep Pow Sqrt Exp Log Sin Cos Tan Atan2 Dot Cross Normalize Length Distance Reflect Refract`, `Swizzle Combine Split Cast ToInt Select Compare`, `SampleTexture2d` and `SampleTexture2dLevel`, `StaticSwitch`, `Varying`, `Reroute` and `Expression("a * 2.0", F32)` (one WESL expression over the inputs `a` to `d`, pasted as written), plus `Call("bevy_prism::noise::fbm3")` for the functions of the library. The full basic set and the `@node` scanner (every function of the libraries and of your own `.wesl`) arrive in G2.

**Types** are WGSL's. Implicit conversions: a scalar splats into a vector, a vector truncates into a narrower vector port (`.xyz`), `i32`/`u32` convert to `f32`; everything else is an error with a `help:` (a narrower vector to a wider one needs `Combine`, a vector to a scalar needs `Swizzle` or `Split`, `f32` to an integer needs `ToInt`).

**The vertex chain**: a `VertexOutput` node has one input per `VertexOut` field and the graph gets a `vertex()`. A value computed there reaches the fragment chain through a `Varying` (at most 6, locations 10 to 15; integers are flat); a fragment value used in the vertex chain, or the other way, is a `graph::stage` error.

**Static switches**: `StaticSwitch("TRIPLANAR && !MOSSY")` has an `on` and an `off` input and becomes a `var` assigned in two `@if` blocks, in the `rock.wesl` style. Nodes used by one branch live in its block; switches with the same condition share their blocks.

## 4. What it compiles to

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

## 5. Errors and hot reload

Every problem is a `GraphDiagnostic` with a **code** (`graph::type`, `graph::stage`, `graph::input`, `graph::node`, `graph::property`, `graph::cycle`, `graph::structure`, `graph::contract`, `graph::syntax`), the node and port, `file:line` of the node in the `.pgraph` and a `help:`:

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

## 6. Not yet

Light models authored as nodes and `model: Custom` (G3), subgraphs (G3), the node library from `/// @node` (G2), the editor (G5, G6), previews (G7), post and particle graphs (G8), "Convert to code" and the rock demo (G9). A graph that uses what is not built yet says so with a `graph::contract` error that names the session.
