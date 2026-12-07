//! The palette: every node a graph can add, the compiler's intrinsics and the library's functions
//! in one list (proposal §2.4.1 and §3.2).
//!
//! The intrinsics are not WESL functions, so the scanner cannot describe them: this table gives
//! each one a category, search words and a one-line description. A test fails when an op of the
//! model has no entry, so the editor (G5) never meets a node it cannot file. The library's nodes
//! come from the scanner's metadata ([`NodeMeta`](crate::NodeMeta)).

use std::collections::BTreeMap;

use crate::library::NodeLibrary;
use crate::lit::Lit;
use crate::model::{Op, Space, XKind};
use crate::ty::Ty;

/// The input a wire dropped on empty canvas connects to when several fit, for an intrinsic
/// (`None`: the first that fits). The library's functions say it with `@node(default_input = ..)`
/// (proposal M2, Godot's `get_default_input_port`): a `Mix` takes a `Time` as its `t`, a
/// `Smoothstep` as its `x`.
pub fn default_input(op_name: &str) -> Option<&'static str> {
    Some(match op_name {
        "Mix" => "t",
        "Smoothstep" | "Clamp" | "Step" => "x",
        "Pow" => "a",
        "Select" => "f",
        _ => return None,
    })
}

/// One compiler intrinsic as the palette shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct IntrinsicInfo {
    /// A node of this op, with the arguments a new node starts with.
    pub op: Op,
    /// The palette group.
    pub category: &'static str,
    /// Search words.
    pub keywords: &'static str,
    /// The tooltip.
    pub description: &'static str,
}

/// Where a palette entry comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A compiler intrinsic: the name of the op (`Mul`).
    Intrinsic(&'static str),
    /// A library function: its WESL path.
    Library(String),
}

/// One entry of the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The title.
    pub title: String,
    /// The group.
    pub category: String,
    /// Where it comes from.
    pub source: Source,
}

/// `(op name, category, keywords, description)`. The arguments of the ops that take them are in
/// [`default_op`].
const TABLE: &[(&str, &str, &str, &str)] = &[
    // Sources.
    (
        "Input",
        "Sources",
        "fragment input, world position, uv, normal",
        "A field of `SurfaceInput` (or `VertexInput` in the vertex chain).",
    ),
    (
        "Property",
        "Sources",
        "parameter, texture, uniform",
        "Reads a property of the material.",
    ),
    (
        "Const",
        "Sources",
        "value, number, color, vector",
        "A constant: a number, a vector, a color, an integer or a bool.",
    ),
    // Arithmetic.
    ("Add", "Arithmetic", "plus, sum, add, +", "`a + b`."),
    (
        "Sub",
        "Arithmetic",
        "minus, difference, subtract, -",
        "`a - b`.",
    ),
    (
        "Mul",
        "Arithmetic",
        "times, multiply, scale, matrix, *",
        "`a * b` over numbers, vectors and matrices (matrix times vector, matrix times matrix).",
    ),
    ("Div", "Arithmetic", "divide, ratio, /", "`a / b`."),
    ("Mod", "Arithmetic", "modulo, remainder, wrap", "`a % b`."),
    ("Neg", "Arithmetic", "negate, minus, flip", "`-x`."),
    ("OneMinus", "Arithmetic", "invert, complement", "`1 - x`."),
    ("Reciprocal", "Arithmetic", "inverse, one over", "`1 / x`."),
    (
        "Fma",
        "Arithmetic",
        "multiply add, mad",
        "`a * b + c` in one rounding.",
    ),
    (
        "Abs",
        "Arithmetic",
        "absolute, magnitude",
        "The absolute value.",
    ),
    ("Sign", "Arithmetic", "sgn", "-1, 0 or 1."),
    ("Min", "Arithmetic", "smaller", "The smaller of two values."),
    ("Max", "Arithmetic", "larger", "The larger of two values."),
    (
        "Clamp",
        "Arithmetic",
        "limit, bound",
        "`x` between `lo` and `hi`.",
    ),
    (
        "Saturate",
        "Arithmetic",
        "clamp01, clamp 0-1, clamp 0 to 1",
        "`x` between 0 and 1.",
    ),
    // Rounding.
    (
        "Floor",
        "Rounding",
        "round down",
        "The largest integer not above `x`.",
    ),
    (
        "Ceil",
        "Rounding",
        "round up",
        "The smallest integer not below `x`.",
    ),
    ("Round", "Rounding", "nearest", "The nearest integer."),
    ("Trunc", "Rounding", "toward zero", "The integer part."),
    ("Fract", "Rounding", "fraction, decimals", "`x - floor(x)`."),
    (
        "Step",
        "Rounding",
        "threshold, edge",
        "0 below `edge`, 1 from it.",
    ),
    // Interpolation.
    (
        "Mix",
        "Interpolation",
        "lerp, blend, interpolate",
        "`a` to `b` by `t`.",
    ),
    (
        "Smoothstep",
        "Interpolation",
        "ease, smooth, hermite",
        "A smooth 0 to 1 between two edges.",
    ),
    // Powers and logs.
    ("Pow", "Powers", "power, exponent", "`a` to the power `b`."),
    ("Sqrt", "Powers", "square root", "The square root."),
    (
        "InverseSqrt",
        "Powers",
        "reciprocal square root",
        "`1 / sqrt(x)`.",
    ),
    ("Exp", "Powers", "e to the", "e to the power `x`."),
    ("Exp2", "Powers", "two to the", "2 to the power `x`."),
    (
        "Log",
        "Powers",
        "natural logarithm, ln",
        "The natural logarithm.",
    ),
    (
        "Log2",
        "Powers",
        "binary logarithm",
        "The base 2 logarithm.",
    ),
    // Trigonometry.
    (
        "Sin",
        "Trigonometry",
        "sine, wave, sin",
        "The sine of an angle in radians.",
    ),
    (
        "Cos",
        "Trigonometry",
        "cosine, wave",
        "The cosine of an angle in radians.",
    ),
    (
        "Tan",
        "Trigonometry",
        "tangent",
        "The tangent of an angle in radians.",
    ),
    (
        "Asin",
        "Trigonometry",
        "arcsine",
        "The arcsine, in radians.",
    ),
    (
        "Acos",
        "Trigonometry",
        "arccosine",
        "The arccosine, in radians.",
    ),
    (
        "Atan",
        "Trigonometry",
        "arctangent",
        "The arctangent, in radians.",
    ),
    (
        "Atan2",
        "Trigonometry",
        "angle, direction",
        "The angle of the vector `(x, y)`.",
    ),
    ("Sinh", "Trigonometry", "hyperbolic", "The hyperbolic sine."),
    (
        "Cosh",
        "Trigonometry",
        "hyperbolic",
        "The hyperbolic cosine.",
    ),
    (
        "Tanh",
        "Trigonometry",
        "hyperbolic, squash",
        "The hyperbolic tangent.",
    ),
    (
        "Degrees",
        "Trigonometry",
        "convert, radians to degrees",
        "Radians to degrees.",
    ),
    (
        "Radians",
        "Trigonometry",
        "convert, degrees to radians",
        "Degrees to radians.",
    ),
    // Vectors.
    ("Dot", "Vector", "scalar product, angle", "The dot product."),
    (
        "Cross",
        "Vector",
        "perpendicular, vector product",
        "The cross product of two `vec3`.",
    ),
    (
        "Length",
        "Vector",
        "magnitude, norm",
        "The length of a vector.",
    ),
    (
        "Distance",
        "Vector",
        "between points",
        "The distance between two points.",
    ),
    (
        "Normalize",
        "Vector",
        "unit vector, direction",
        "A vector of length 1 in the same direction.",
    ),
    (
        "Reflect",
        "Vector",
        "mirror, bounce",
        "`i` reflected about the normal `n`.",
    ),
    (
        "Refract",
        "Vector",
        "bend, glass, water",
        "`i` refracted through the surface of normal `n`.",
    ),
    (
        "FaceForward",
        "Vector",
        "flip, orient",
        "`n` flipped to face against `nref`.",
    ),
    // Matrices.
    ("Transpose", "Matrix", "flip", "The transpose of a matrix."),
    (
        "Determinant",
        "Matrix",
        "det",
        "The determinant of a matrix.",
    ),
    (
        "MakeMatrix",
        "Matrix",
        "columns, build",
        "A matrix from its columns.",
    ),
    (
        "SplitMatrix",
        "Matrix",
        "columns, break",
        "The columns of a matrix.",
    ),
    // Combining and splitting.
    (
        "Combine",
        "Shaping",
        "vector, make, join",
        "A `vec2` to `vec4` from components.",
    ),
    (
        "Split",
        "Shaping",
        "components, break",
        "The components of a vector.",
    ),
    (
        "Append",
        "Shaping",
        "extend, add component",
        "A vector and one more component (`vec2` and `f32` give `vec3`).",
    ),
    (
        "Swizzle",
        "Shaping",
        "mask, xyz, rgb, reorder",
        "Components of a vector in any order (`zyx`, `xxx`).",
    ),
    (
        "Cast",
        "Shaping",
        "convert, integer, float",
        "A value as another scalar kind of the same width.",
    ),
    (
        "ToInt",
        "Shaping",
        "integer, truncate",
        "An `f32` as an `i32`.",
    ),
    (
        "Bitcast",
        "Shaping",
        "reinterpret, bits",
        "Reinterprets the 32 bits of an `f32`, `i32` or `u32`.",
    ),
    // Logic.
    (
        "Compare",
        "Logic",
        "less, greater, equal, condition",
        "Compares two values.",
    ),
    (
        "And",
        "Logic",
        "both",
        "`a && b` (per component for bool vectors).",
    ),
    (
        "Or",
        "Logic",
        "either",
        "`a || b` (per component for bool vectors).",
    ),
    ("Not", "Logic", "invert, negate", "`!x`."),
    ("Any", "Logic", "some", "True if any component is true."),
    ("All", "Logic", "every", "True if every component is true."),
    (
        "Select",
        "Logic",
        "choose, if, branch",
        "`t` where `cond` holds, `f` elsewhere (per component for vectors).",
    ),
    // Constants.
    ("Pi", "Constants", "3.14159", "π."),
    ("Tau", "Constants", "2 pi, circle, turn", "τ, 2π."),
    ("E", "Constants", "euler, 2.718", "e."),
    (
        "Golden",
        "Constants",
        "phi, 1.618, ratio",
        "The golden ratio.",
    ),
    // Space.
    (
        "Transform",
        "Space",
        "object, world, view, clip, tangent, matrix, convert space",
        "A position, a direction or a normal from one space to another.",
    ),
    // Derivatives.
    (
        "Ddx",
        "Derivatives",
        "dpdx, screen derivative",
        "The change of a value to the next pixel in x (fragment only).",
    ),
    (
        "Ddy",
        "Derivatives",
        "dpdy, screen derivative",
        "The change of a value to the next pixel in y (fragment only).",
    ),
    (
        "Fwidth",
        "Derivatives",
        "edge, antialias, derivative",
        "`abs(ddx) + abs(ddy)` (fragment only).",
    ),
    // Time and view.
    (
        "Time",
        "Time and View",
        "seconds, animation, globals",
        "Seconds since startup.",
    ),
    (
        "SinTime",
        "Time and View",
        "oscillate, pulse, animation",
        "`sin(time)`.",
    ),
    (
        "ViewDirection",
        "Time and View",
        "camera, eye vector",
        "The direction from the fragment to the camera (fragment only).",
    ),
    (
        "ScreenPosition",
        "Time and View",
        "viewport, screen uv",
        "The fragment's position in the viewport, 0 to 1 (fragment only).",
    ),
    (
        "Fresnel",
        "Time and View",
        "rim, schlick, edge glow",
        "`pow(1 - dot(n, v), power)`: bright where the surface turns away from the camera.",
    ),
    // Lighting: the inputs of the light and ambient chains (§3.5).
    (
        "LightInput",
        "Lighting",
        "light direction, radiance, shadow, normal, view, l",
        "A field of the light being shaded (`L`, `radiance`, `shadow`, `N`, `V`, `world_position`, `kind`). Light chains only.",
    ),
    (
        "AmbientInput",
        "Lighting",
        "indirect, occlusion, normal, view, a",
        "A field of the indirect light being shaded (`N`, `V`, `world_position`, `diffuse_occlusion`, `specular_occlusion`, `screen_uv`). Light chains only.",
    ),
    (
        "SurfaceValue",
        "Lighting",
        "base color, roughness, metallic, custom, s",
        "A field of the `Surface` that `surface()` returned. Light chains only; `custom` is how a value of the surface chain reaches them.",
    ),
    // Textures.
    (
        "SampleTexture2d",
        "Texture",
        "image, sample, uv",
        "Samples a texture (fragment only).",
    ),
    (
        "SampleTexture2dLevel",
        "Texture",
        "image, sample, uv, lod, mip",
        "Samples a texture at a mip level (any stage).",
    ),
    (
        "SampleTextureCube",
        "Texture",
        "image, sample, cubemap, environment, direction",
        "Samples a cube texture along a direction (fragment only).",
    ),
    (
        "SampleTextureCubeLevel",
        "Texture",
        "image, sample, cubemap, environment, direction, lod, mip",
        "Samples a cube texture at a mip level (any stage).",
    ),
    (
        "SampleTexture3d",
        "Texture",
        "image, sample, volume, 3d, uvw",
        "Samples a 3D texture (fragment only).",
    ),
    (
        "SampleTexture3dLevel",
        "Texture",
        "image, sample, volume, 3d, uvw, lod, mip",
        "Samples a 3D texture at a mip level (any stage).",
    ),
    (
        "SampleTexture2dArray",
        "Texture",
        "image, sample, array, layer, atlas, uv",
        "Samples one layer of a 2D array texture (fragment only).",
    ),
    (
        "SampleTexture2dArrayLevel",
        "Texture",
        "image, sample, array, layer, atlas, uv, lod, mip",
        "Samples one layer of a 2D array texture at a mip level (any stage).",
    ),
    // Static and structure.
    (
        "StaticSwitch",
        "Static",
        "variant, shader def, feature, if",
        "Picks `on` or `off` by a condition on the material's variants, resolved when the shader is built.",
    ),
    (
        "StaticSwitchEnum",
        "Static",
        "variant, enum, shader def, switch, quality",
        "Picks the input named like the current value of an enum variant, resolved when the shader is built.",
    ),
    (
        "Varying",
        "Static",
        "vertex to fragment, interpolate",
        "Carries a value of the vertex chain into the fragment chain.",
    ),
    (
        "Attribute",
        "Particle",
        "layout, particle, field, spawn, update",
        "An attribute of the particle being spawned (`in.particle`) or updated (`p`), as the hook found it. Particle graphs only.",
    ),
    (
        "Curve",
        "Particle",
        "over life, table, size over life, particle",
        "Samples a `#[curve]` of the particle module at `t` (0 to 1). Particle graphs only.",
    ),
    (
        "Gradient",
        "Particle",
        "over life, color over life, ramp, particle",
        "Samples a `#[gradient]` of the particle module at `t` (0 to 1). Particle graphs only.",
    ),
    (
        "PlayerParam",
        "Particle",
        "per instance, vfx, bind, player",
        "A `#[param]` of the particle module as a `Vfx` binds it per instance (`<field>_for(in.instance)`). Particle graphs only.",
    ),
    (
        "Reroute",
        "Structure",
        "dot, wire, tidy",
        "A knot on a wire; emits no code.",
    ),
    (
        "Expression",
        "Structure",
        "code, wesl, escape hatch, custom",
        "One WESL expression over the inputs `a` to `d`, pasted as written.",
    ),
];

/// The op a new node of `name` starts with (the ops with arguments get a sensible default).
fn default_op(name: &str) -> Option<Op> {
    Some(match name {
        "Input" => Op::Input("world_position".into()),
        "Property" => Op::Property(String::new()),
        "Const" => Op::Const(Lit::F32(0.0)),
        "Swizzle" => Op::Swizzle("xyz".into()),
        "Cast" => Op::Cast(Ty::F32),
        "Bitcast" => Op::Bitcast(Ty::U32),
        "Transform" => Op::Transform(Space::Object, Space::World, XKind::Position),
        "StaticSwitch" => Op::StaticSwitch("FEATURE".into()),
        "StaticSwitchEnum" => Op::StaticSwitchEnum(String::new()),
        "Expression" => Op::Expression("a".into(), Ty::F32),
        "LightInput" => Op::LightInput("L".into()),
        "AmbientInput" => Op::AmbientInput("N".into()),
        "SurfaceValue" => Op::SurfaceValue("base_color".into()),
        "Attribute" => Op::Attribute("pos".into()),
        "Curve" => Op::Curve(String::new()),
        "Gradient" => Op::Gradient(String::new()),
        "PlayerParam" => Op::PlayerParam(String::new()),
        "Compare" => Op::Compare(crate::model::Cmp::Lt),
        other => Op::UNIT_OPS
            .iter()
            .find(|(n, _)| *n == other)
            .map(|(_, o)| o.clone())?,
    })
}

/// The compiler's intrinsics, as the palette lists them. The output nodes are not here (the
/// output belongs to the graph's kind), nor are the subgraph nodes (a subgraph is listed with its
/// own ports by whoever holds the graph store).
pub fn intrinsics() -> Vec<IntrinsicInfo> {
    TABLE
        .iter()
        .filter_map(|(name, category, keywords, description)| {
            Some(IntrinsicInfo {
                op: default_op(name)?,
                category,
                keywords,
                description,
            })
        })
        .collect()
}

/// The ops of the model that are nodes of the palette (every op but the outputs, the subgraph
/// nodes and `Call`, which the library supplies).
pub fn palette_op_names() -> Vec<&'static str> {
    Op::all_names()
        .into_iter()
        .filter(|n| {
            !matches!(
                *n,
                "SurfaceOutput"
                    | "VertexOutput"
                    | "LightOutput"
                    | "AmbientOutput"
                    | "PostOutput"
                    | "SpawnOutput"
                    | "UpdateOutput"
                    | "Subgraph"
                    | "SubInput"
                    | "SubOutput"
                    | "Call"
            )
        })
        .collect()
}

/// Every node a graph can add: the intrinsics and the library's nodes, sorted by category and
/// title.
pub fn palette(library: &NodeLibrary) -> Vec<Entry> {
    let mut v: Vec<Entry> = intrinsics()
        .into_iter()
        .map(|i| Entry {
            title: i.op.name().to_string(),
            category: i.category.to_string(),
            source: Source::Intrinsic(i.op.name()),
        })
        .collect();
    v.extend(library.iter().map(|s| Entry {
        title: s.meta.title.clone(),
        category: s.meta.category.clone(),
        source: Source::Library(s.path.clone()),
    }));
    v.sort_by(|a, b| (&a.category, &a.title).cmp(&(&b.category, &b.title)));
    v
}

/// How many entries each category of [`palette`] has.
pub fn count_by_category(palette: &[Entry]) -> BTreeMap<&str, usize> {
    let mut m = BTreeMap::new();
    for e in palette {
        *m.entry(e.category.as_str()).or_insert(0) += 1;
    }
    m
}

/// The names of an intrinsic's input ports, in order (`a, b` for `Add`).
pub fn port_names(op: &Op) -> Vec<String> {
    crate::ops::ports(
        op,
        &NodeLibrary::empty(),
        &crate::store::GraphStore::new(),
        None,
    )
    .map(|p| p.into_iter().map(|d| d.name).collect())
    .unwrap_or_default()
}

fn first_sentence(text: &str) -> String {
    let text = text.trim();
    let end = text
        .char_indices()
        .find(|(i, c)| *c == '.' && text[i + 1..].starts_with([' ', '\n']) || *c == '\n')
        .map_or(text.len(), |(i, c)| if c == '.' { i + 1 } else { i });
    text[..end].replace('|', "\\|")
}

fn short_default(l: &Lit) -> String {
    match l {
        Lit::F32(x) => crate::lit::write_f32(*x),
        Lit::I32(x) => x.to_string(),
        Lit::U32(x) => format!("{x}u"),
        Lit::Bool(b) => b.to_string(),
        Lit::Vec(v) => format!(
            "({})",
            v.iter()
                .map(|x| crate::lit::write_f32(*x))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => other.ron(),
    }
}

/// The node reference as Markdown (`docs/guide/shader-graph-nodes.md`): every node of the palette
/// by category, with its ports. A test keeps the committed file equal to this text.
pub fn reference_markdown(library: &NodeLibrary) -> String {
    use std::fmt::Write;
    let palette = palette(library);
    let counts = count_by_category(&palette);
    let intrinsics = palette
        .iter()
        .filter(|e| matches!(e.source, Source::Intrinsic(_)))
        .count();
    let mut out = String::new();
    let _ = writeln!(out, "# Shader graph: node reference\n");
    let _ = writeln!(
        out,
        "> Generated from the node catalog and the `/// @node` annotations of the WESL libraries by `cargo test -p prism_nodes --test library` (`PRISM_UPDATE_GOLDEN=1` rewrites it). Do not edit it by hand: change the annotation, or the catalog, and run the test. The guide is [`shader-graph.md`](shader-graph.md).\n"
    );
    let _ = writeln!(
        out,
        "{} nodes in {} categories: {} compiler intrinsics (emitted as operators and builtins, no call) and {} library functions (`Call(\"bevy_prism::..\")`, one per annotated WESL function). A graph also has the output nodes (`SurfaceOutput`, `VertexOutput`, `LightOutput`, `AmbientOutput`, `PostOutput`, `SpawnOutput` and `UpdateOutput`, and `SubOutput` in a subgraph), the `Subgraph(\"path\")` and `SubInput` nodes of subgraphs, and the user's own functions with `/// @node` join the list.\n",
        palette.len(),
        counts.len(),
        intrinsics,
        palette.len() - intrinsics
    );
    let _ = writeln!(out, "| Category | Nodes |\n|---|---|");
    for (c, n) in &counts {
        let _ = writeln!(
            out,
            "| [{c}](#{}) | {n} |",
            c.to_ascii_lowercase().replace(' ', "-")
        );
    }
    out.push('\n');
    let infos = intrinsics_by_name();
    let mut current = "";
    for e in &palette {
        if e.category != current {
            current = &e.category;
            let _ = writeln!(out, "\n## {current}\n");
            let _ = writeln!(
                out,
                "| Node | Inputs | Outputs | Stage | What it does |\n|---|---|---|---|---|"
            );
        }
        match &e.source {
            Source::Intrinsic(name) => {
                let info = &infos[name];
                let outs = match info.op {
                    Op::Split => "`x`, `y`, `z`, `w`",
                    Op::SplitMatrix => "`c0`, `c1`, ..",
                    Op::Property(_) => "`out` (a color: `rgba`, `rgb`, `a`)",
                    _ => "`out`",
                };
                let _ = writeln!(
                    out,
                    "| `{name}` | {} | {outs} | {} | {} |",
                    port_names(&info.op)
                        .iter()
                        .map(|p| format!("`{p}`"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    intrinsic_stage(&info.op),
                    first_sentence(info.description)
                );
            }
            Source::Library(path) => {
                let sig = library.get(path).expect("in the palette");
                let ins = sig
                    .inputs
                    .iter()
                    .map(|i| match &i.default {
                        Some(d) => format!("`{}: {} = {}`", i.name, i.ty.wgsl(), short_default(d)),
                        None => format!(
                            "`{}: {}`",
                            i.name,
                            if i.ty.is_texture() {
                                i.ty.name()
                            } else {
                                i.ty.wgsl()
                            }
                        ),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let outs = sig
                    .outputs
                    .iter()
                    .map(|o| format!("`{}: {}`", o.name, o.ty.wgsl()))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(
                    out,
                    "| **{}**<br>`{}` | {ins} | {outs} | {} | {} |",
                    sig.meta.title,
                    sig.path.replace("bevy_prism::", ""),
                    sig.stage.name(),
                    first_sentence(&sig.meta.description)
                );
            }
        }
    }
    out
}

fn intrinsics_by_name() -> BTreeMap<&'static str, IntrinsicInfo> {
    intrinsics().into_iter().map(|i| (i.op.name(), i)).collect()
}

fn intrinsic_stage(op: &Op) -> &'static str {
    match op {
        Op::Ddx
        | Op::Ddy
        | Op::Fwidth
        | Op::ViewDirection
        | Op::ScreenPosition
        | Op::SampleTexture2d
        | Op::SampleTextureCube
        | Op::SampleTexture3d
        | Op::SampleTexture2dArray => "fragment",
        Op::Transform(..) => "by space (object: vertex, tangent: fragment)",
        Op::LightInput(_) => "light",
        Op::AmbientInput(_) => "ambient",
        Op::SurfaceValue(_) => "light, ambient",
        Op::Attribute(_) | Op::Curve(_) | Op::Gradient(_) | Op::PlayerParam(_) => "spawn, update",
        _ => "any",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_op_of_the_model_is_in_the_palette() {
        let have: Vec<&str> = TABLE.iter().map(|(n, ..)| *n).collect();
        for name in palette_op_names() {
            assert!(have.contains(&name), "`{name}` has no catalog entry");
        }
        for n in have {
            assert!(
                default_op(n).is_some_and(|o| o.name() == n),
                "`{n}` is not an op"
            );
        }
    }
}
