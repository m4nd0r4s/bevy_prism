//! The basic node set of proposal §2.4.1 (prism-c9z.14, c9z.32): the text each new intrinsic
//! compiles to, `Transform` over every space, matrix operands, and the graphs of G1 that used the
//! stop-gaps `ToWorld*`.
//!
//!   cargo test -p prism_nodes --test basic_set

mod common;

use common::*;
use prism_nodes::{
    CompileOptions, Compiled, Graph, Kind, Lit, Node, Op, Space, Ty, Wire, XKind, compile, parse,
};

fn graph(nodes: Vec<Node>) -> Graph {
    let mut g = Graph::new("t", Kind::Surface);
    g.nodes = nodes;
    g
}

fn compile_ok(g: &Graph) -> Compiled {
    let c = compile(g, &lib(), &CompileOptions::default());
    assert!(c.ok(), "{:?}", c.diagnostics);
    c
}

/// `f(value)` in the fragment chain, the value into `roughness`.
fn fragment(op: Op, ins: &[(&str, Wire)]) -> Compiled {
    fragment_into(op, ins, "roughness")
}

/// The same, into another port (a vector goes to `emissive`).
fn fragment_into(op: Op, ins: &[(&str, Wire)], port: &str) -> Compiled {
    let mut n = Node::new("n", op);
    for (p, w) in ins {
        n = n.with(p, w.clone());
    }
    compile_ok(&graph(vec![
        n,
        Node::new("out", Op::SurfaceOutput).with(port, Wire::from("n")),
    ]))
}

fn f(x: f32) -> Wire {
    Wire::Const(Lit::F32(x))
}

fn v3() -> Wire {
    Wire::Const(Lit::Vec(vec![0.2, 0.4, 0.6]))
}

#[test]
fn the_unary_intrinsics_are_builtins() {
    for (op, text) in [
        (Op::Trunc, "trunc(0.5)"),
        (Op::InverseSqrt, "inverseSqrt(0.5)"),
        (Op::Exp2, "exp2(0.5)"),
        (Op::Log2, "log2(0.5)"),
        (Op::Asin, "asin(0.5)"),
        (Op::Acos, "acos(0.5)"),
        (Op::Atan, "atan(0.5)"),
        (Op::Sinh, "sinh(0.5)"),
        (Op::Cosh, "cosh(0.5)"),
        (Op::Tanh, "tanh(0.5)"),
        (Op::Degrees, "degrees(0.5)"),
        (Op::Radians, "radians(0.5)"),
    ] {
        let c = fragment(op.clone(), &[("x", f(0.5))]);
        assert!(
            c.wesl.contains(&format!("s.roughness = {text};")),
            "{op:?}\n{}",
            c.wesl
        );
    }
}

#[test]
fn arithmetic_shortcuts_keep_their_precedence() {
    let c = fragment(Op::OneMinus, &[("x", f(0.25))]);
    assert!(c.wesl.contains("s.roughness = 1.0 - 0.25;"), "{}", c.wesl);
    let c = fragment(Op::Reciprocal, &[("x", f(4.0))]);
    assert!(c.wesl.contains("s.roughness = 1.0 / 4.0;"), "{}", c.wesl);
    // `1 - (a - b)`: the right operand of a subtraction keeps its parentheses.
    let g = graph(vec![
        Node::new("d", Op::Sub)
            .with("a", Wire::Const(Lit::F32(2.0)))
            .with("b", f(0.5)),
        Node::new("o", Op::OneMinus).with("x", Wire::from("d")),
        Node::new("out", Op::SurfaceOutput).with("roughness", Wire::from("o")),
    ]);
    let c = compile_ok(&g);
    assert!(
        c.wesl.contains("s.roughness = 1.0 - (2.0 - 0.5);"),
        "{}",
        c.wesl
    );
    let c = fragment(Op::Fma, &[("a", f(2.0)), ("b", f(3.0)), ("c", f(1.0))]);
    assert!(c.wesl.contains("s.roughness = fma(2.0, 3.0, 1.0);"));
    let c = fragment_into(
        Op::FaceForward,
        &[("n", v3()), ("i", v3()), ("nref", v3())],
        "emissive",
    );
    assert!(c.wesl.contains("faceForward(vec3<f32>("), "{}", c.wesl);
}

#[test]
fn constants_are_literals() {
    for (op, text) in [
        (Op::Pi, "3.1415927"),
        (Op::Tau, "6.2831855"),
        (Op::E, "2.7182817"),
        (Op::Golden, "1.618034"),
    ] {
        let c = fragment(op.clone(), &[]);
        assert!(
            c.wesl.contains(&format!("s.roughness = {text};")),
            "{op:?}\n{}",
            c.wesl
        );
    }
}

#[test]
fn time_and_view_nodes_read_the_contract() {
    let c = fragment(Op::Time, &[]);
    assert!(c.wesl.contains("s.roughness = in.time;"));
    let c = fragment(Op::SinTime, &[]);
    assert!(c.wesl.contains("s.roughness = sin(in.time);"));
    let c = compile_ok(&graph(vec![
        Node::new("v", Op::ViewDirection),
        Node::new("s", Op::ScreenPosition),
        Node::new("d", Op::Dot)
            .with("a", Wire::from("s"))
            .with("b", Wire::from("s")),
        Node::new("out", Op::SurfaceOutput)
            .with("emissive", Wire::from("v"))
            .with("roughness", Wire::from("d")),
    ]));
    assert!(c.wesl.contains("s.emissive = in.view_dir;"));
    assert!(
        c.wesl.contains("let screen_pos = in.screen_uv;")
            && c.wesl
                .contains("s.roughness = dot(screen_pos, screen_pos);"),
        "{}",
        c.wesl
    );
    let c = fragment(Op::Fresnel, &[("n", v3()), ("v", v3()), ("power", f(2.0))]);
    assert!(
        c.wesl.contains(
            "pow(1.0 - saturate(dot(vec3<f32>(0.2, 0.4, 0.6), vec3<f32>(0.2, 0.4, 0.6))), 2.0)"
        ),
        "{}",
        c.wesl
    );
    // The default power is Schlick's 5.
    let c = fragment(Op::Fresnel, &[("n", v3()), ("v", v3())]);
    assert!(c.wesl.contains("), 5.0)"), "{}", c.wesl);
}

#[test]
fn derivatives_are_fragment_only_builtins() {
    for (op, text) in [(Op::Ddx, "dpdx"), (Op::Ddy, "dpdy"), (Op::Fwidth, "fwidth")] {
        let c = fragment(op, &[("x", f(0.5))]);
        assert!(c.wesl.contains(&format!("s.roughness = {text}(0.5);")));
    }
}

#[test]
fn logic_uses_the_operator_of_the_shape() {
    let lt = |id: &str, a: Wire, b: Wire| {
        Node::new(id, Op::Compare(prism_nodes::Cmp::Lt))
            .with("a", a)
            .with("b", b)
    };
    // Scalars: `&&` and `||`, and a logical operator inside another is parenthesized (WGSL does
    // not mix them).
    let g = graph(vec![
        lt("p", f(0.1), f(0.2)),
        lt("q", f(0.3), f(0.4)),
        lt("r", f(0.5), f(0.6)),
        Node::new("and", Op::And)
            .with("a", Wire::from("p"))
            .with("b", Wire::from("q")),
        Node::new("or", Op::Or)
            .with("a", Wire::from("and"))
            .with("b", Wire::from("r")),
        Node::new("not", Op::Not).with("x", Wire::from("or")),
        Node::new("sel", Op::Select)
            .with("f", f(0.0))
            .with("t", f(1.0))
            .with("cond", Wire::from("not")),
        Node::new("out", Op::SurfaceOutput).with("roughness", Wire::from("sel")),
    ]);
    let c = compile_ok(&g);
    assert!(
        c.wesl.contains("!((0.1 < 0.2 && 0.3 < 0.4) || 0.5 < 0.6)"),
        "{}",
        c.wesl
    );
    // Bool vectors: `&` and `|`, `any` and `all` reduce them.
    let v = |id: &str| {
        Node::new(id, Op::Compare(prism_nodes::Cmp::Gt))
            .with("a", v3())
            .with("b", Wire::Const(Lit::Vec(vec![0.3; 3])))
    };
    let g = graph(vec![
        v("va"),
        v("vb"),
        Node::new("vand", Op::And)
            .with("a", Wire::from("va"))
            .with("b", Wire::from("vb")),
        Node::new("any", Op::Any).with("v", Wire::from("vand")),
        Node::new("all", Op::All).with("v", Wire::from("vb")),
        Node::new("both", Op::And)
            .with("a", Wire::from("any"))
            .with("b", Wire::from("all")),
        Node::new("sel", Op::Select)
            .with("f", f(0.0))
            .with("t", f(1.0))
            .with("cond", Wire::from("both")),
        Node::new("out", Op::SurfaceOutput).with("roughness", Wire::from("sel")),
    ]);
    let c = compile_ok(&g);
    // The two comparisons are one node (same op, same inputs); `&` over the vectors, then `any`
    // and `all` reduce them, and the two bools meet in `&&`.
    assert!(
        c.wesl
            .contains("let cmp_gt = vec3<f32>(0.2, 0.4, 0.6) > vec3<f32>(0.3, 0.3, 0.3);"),
        "{}",
        c.wesl
    );
    assert!(
        c.wesl
            .contains("select(0.0, 1.0, any(cmp_gt & cmp_gt) && all(cmp_gt))"),
        "{}",
        c.wesl
    );
}

#[test]
fn matrices_multiply_transpose_and_split() {
    let ident = || {
        Node::new("m", Op::MakeMatrix)
            .with("c0", Wire::Const(Lit::Vec(vec![1.0, 0.0, 0.0])))
            .with("c1", Wire::Const(Lit::Vec(vec![0.0, 1.0, 0.0])))
            .with("c2", Wire::Const(Lit::Vec(vec![0.0, 0.0, 1.0])))
    };
    // matrix * vector, vector * matrix, matrix * matrix, matrix * scalar.
    let g = graph(vec![
        ident(),
        Node::new("t", Op::Transpose).with("m", Wire::from("m")),
        Node::new("mv", Op::Mul)
            .with("a", Wire::from("m"))
            .with("b", v3()),
        Node::new("vm", Op::Mul)
            .with("a", v3())
            .with("b", Wire::from("m")),
        Node::new("mm", Op::Mul)
            .with("a", Wire::from("m"))
            .with("b", Wire::from("t")),
        Node::new("ms", Op::Mul)
            .with("a", Wire::from("mm"))
            .with("b", f(2.0)),
        Node::new("cols", Op::SplitMatrix).with("m", Wire::from("ms")),
        Node::new("det", Op::Determinant).with("m", Wire::from("mm")),
        Node::new("sum", Op::Add)
            .with("a", Wire::from("mv"))
            .with("b", Wire::from("vm")),
        Node::new("sum2", Op::Add)
            .with("a", Wire::from("sum"))
            .with("b", Wire::port("cols", "c1")),
        Node::new("out", Op::SurfaceOutput)
            .with("emissive", Wire::from("sum2"))
            .with("roughness", Wire::from("det")),
    ]);
    let c = compile_ok(&g);
    let text = &c.wesl;
    assert!(text.contains("let matrix = mat3x3<f32>("), "{text}");
    assert!(text.contains("matrix * vec3<f32>(0.2, 0.4, 0.6)"), "{text}");
    assert!(text.contains("vec3<f32>(0.2, 0.4, 0.6) * matrix"), "{text}");
    assert!(
        text.contains("let mul = matrix * transpose(matrix);"),
        "{text}"
    );
    assert!(text.contains("s.roughness = determinant(mul);"), "{text}");
    // A column of a matrix is indexed, not a member, and a product is parenthesized for it.
    assert!(text.contains("(mul * 2.0)[1]"), "{text}");
}

#[test]
fn a_swizzle_of_arithmetic_keeps_its_parentheses() {
    // The G1 text printed `a * b.xyz` for `(a * b).xyz`.
    let g = graph(vec![
        Node::new("wfl", Op::Input("world_from_local".into())),
        Node::new("p", Op::Input("local_position".into())),
        Node::new("p4", Op::Append)
            .with("a", Wire::from("p"))
            .with("b", f(1.0)),
        Node::new("w4", Op::Mul)
            .with("a", Wire::from("wfl"))
            .with("b", Wire::from("p4")),
        Node::new("w", Op::Swizzle("xyz".into())).with("v", Wire::from("w4")),
        Node::new("vout", Op::VertexOutput).with("world_position", Wire::from("w")),
        Node::new("out", Op::SurfaceOutput),
    ]);
    let c = compile_ok(&g);
    assert!(
        c.wesl.contains(
            "o.world_position = (in.world_from_local * vec4<f32>(in.local_position, 1.0)).xyz;"
        ),
        "{}",
        c.wesl
    );
}

#[test]
fn append_bitcast_and_cast_shape_values() {
    let c = fragment_into(
        Op::Append,
        &[("a", Wire::Const(Lit::Vec(vec![0.1, 0.2]))), ("b", f(0.3))],
        "emissive",
    );
    assert!(
        c.wesl.contains("vec3<f32>(vec2<f32>(0.1, 0.2), 0.3)"),
        "{}",
        c.wesl
    );
    let c = compile_ok(&graph(vec![
        Node::new("b", Op::Bitcast(Ty::U32)).with("v", f(1.5)),
        Node::new("c", Op::Cast(Ty::F32)).with("v", Wire::from("b")),
        Node::new("out", Op::SurfaceOutput).with("roughness", Wire::from("c")),
    ]));
    assert!(c.wesl.contains("f32(bitcast<u32>(1.5))"), "{}", c.wesl);
}

/// `Transform(from, to, kind)` over every pair the contract can write, with the text of each step.
#[test]
fn transform_writes_every_conversion_the_contract_allows() {
    use Space::*;
    use XKind::*;
    // (from, to, kind, a piece of the generated expression, an import the module needs)
    let vertex: &[(Space, Space, XKind, &str, Option<&str>)] = &[
        (
            Object,
            World,
            Position,
            "local_to_world(in, in.local_position)",
            None,
        ),
        (
            Object,
            World,
            Normal,
            "local_to_world_normal(in, in.local_position)",
            None,
        ),
        (
            Object,
            World,
            Direction,
            "(in.world_from_local * vec4<f32>(in.local_position, 0.0)).xyz",
            None,
        ),
        (
            World,
            Object,
            Position,
            "inverse_transform_point(in.world_from_local, in.local_position)",
            Some("bevy_prism::math::inverse_transform_point"),
        ),
        (
            World,
            Object,
            Direction,
            "inverse_transform_direction(in.world_from_local, in.local_position)",
            Some("bevy_prism::math::inverse_transform_direction"),
        ),
        (
            World,
            Object,
            Normal,
            "normalize(transpose(mat3x3<f32>(in.world_from_local[0].xyz, in.world_from_local[1].xyz, in.world_from_local[2].xyz)) * in.local_position)",
            None,
        ),
        (
            Object,
            View,
            Position,
            "world_to_view(local_to_world(in, in.local_position))",
            Some("bevy_prism::scene::world_to_view"),
        ),
        (
            View,
            Object,
            Direction,
            "inverse_transform_direction(in.world_from_local, view_to_world_dir(in.local_position))",
            Some("bevy_prism::scene::view_to_world_dir"),
        ),
        (
            World,
            View,
            Position,
            "world_to_view(in.local_position)",
            None,
        ),
        (
            World,
            View,
            Direction,
            "world_to_view_dir(in.local_position)",
            None,
        ),
        (
            View,
            World,
            Normal,
            "view_to_world_dir(in.local_position)",
            None,
        ),
        (
            World,
            World,
            Position,
            "o.world_position = in.local_position;",
            None,
        ),
    ];
    for (from, to, kind, expect, import) in vertex {
        let out_ty_clip = false;
        let _ = out_ty_clip;
        let g = graph(vec![
            Node::new("p", Op::Input("local_position".into())),
            Node::new("x", Op::Transform(*from, *to, *kind)).with("v", Wire::from("p")),
            Node::new("vout", Op::VertexOutput).with("world_position", Wire::from("x")),
            Node::new("out", Op::SurfaceOutput),
        ]);
        let c = compile_ok(&g);
        assert!(
            c.wesl.contains(expect),
            "Transform({from:?}, {to:?}, {kind:?}):\nwanted {expect}\n{}",
            c.wesl
        );
        if let Some(i) = import {
            let (m, name) = i.rsplit_once("::").unwrap();
            assert!(
                c.wesl
                    .lines()
                    .any(|l| l.starts_with(&format!("import {m}::")) && l.contains(name)),
                "{i}\n{}",
                c.wesl
            );
        }
    }

    let fragment: &[(Space, Space, XKind, &str)] = &[
        (World, View, Position, "world_to_view(in.world_position)"),
        (View, World, Position, "view_to_world(in.world_position)"),
        (
            World,
            View,
            Direction,
            "world_to_view_dir(in.world_position)",
        ),
        (World, Clip, Position, "world_to_clip(in.world_position)"),
        (
            View,
            Clip,
            Position,
            "world_to_clip(view_to_world(in.world_position))",
        ),
        (
            World,
            Tangent,
            Direction,
            "transpose(tangent_basis(in.world_normal, in.world_tangent)) * in.world_position",
        ),
        (
            World,
            Tangent,
            Normal,
            "normalize(transpose(tangent_basis(in.world_normal, in.world_tangent)) * in.world_position)",
        ),
        (
            Tangent,
            World,
            Direction,
            "tangent_basis(in.world_normal, in.world_tangent) * in.world_position",
        ),
        (
            Tangent,
            View,
            Normal,
            "world_to_view_dir(normalize(tangent_basis(in.world_normal, in.world_tangent) * in.world_position))",
        ),
    ];
    for (from, to, kind, expect) in fragment {
        // A position into a world position: `Combine`/`Swizzle` shape the clip values.
        let mut nodes = vec![
            Node::new("p", Op::Input("world_position".into())),
            Node::new("x", Op::Transform(*from, *to, *kind)).with("v", Wire::from("p")),
        ];
        let sink = if *to == Clip {
            nodes.push(Node::new("xyz", Op::Swizzle("xyz".into())).with("v", Wire::from("x")));
            "xyz"
        } else {
            "x"
        };
        nodes.push(Node::new("out", Op::SurfaceOutput).with("emissive", Wire::from(sink)));
        let c = compile_ok(&graph(nodes));
        assert!(
            c.wesl.contains(expect),
            "Transform({from:?}, {to:?}, {kind:?}):\nwanted {expect}\n{}",
            c.wesl
        );
    }

    // From clip space the input is a `vec4` and the result a world position.
    let g = graph(vec![
        Node::new("fc", Op::Input("frag_coord".into())),
        Node::new("w", Op::Transform(Clip, World, Position)).with("v", Wire::from("fc")),
        Node::new("out", Op::SurfaceOutput).with("emissive", Wire::from("w")),
    ]);
    let c = compile_ok(&g);
    assert!(
        c.wesl.contains("clip_to_world(in.frag_coord)"),
        "{}",
        c.wesl
    );
}

#[test]
fn the_stop_gaps_of_g1_read_as_transform() {
    // `ToWorldPosition` and `ToWorldNormal` are read as `Transform(Object, World, ..)`; the writer
    // writes the new op.
    let text = common::read("wave.pgraph").replace(
        "op: Transform(Object, World, Position), in: (v:",
        "op: ToWorldPosition, in: (p:",
    );
    assert!(text.contains("ToWorldPosition"));
    let g = parse(&text).expect("the old op still reads");
    assert_eq!(
        g.node("world").unwrap().op,
        Op::Transform(Space::Object, Space::World, XKind::Position)
    );
    // Its input port is `v` now, so the old port name is a clear error, not a silent wrong wire.
    let c = compile(&g, &lib(), &CompileOptions::default());
    assert!(!c.ok());
    assert!(
        c.errors().any(|d| d.code == "graph::input"),
        "{:?}",
        c.diagnostics
    );
    // `ToWorldTangent` has no equivalent: it says what to use.
    let tangent = common::read("wave.pgraph").replace(
        "op: Transform(Object, World, Position)",
        "op: ToWorldTangent",
    );
    let e = parse(&tangent).unwrap_err();
    assert!(e.message.contains("ToWorldTangent"), "{e}");
    assert!(
        e.help
            .as_deref()
            .is_some_and(|h| h.contains("Transform(Object, World, Direction)"))
    );
    // And the canonical file is written with the new op.
    assert!(common::read("wave.pgraph").contains("Transform(Object, World, Position)"));
}
