//! Pure (no GPU) graph tests: edges, stage inference, cycles, tie-breaking, batches, ambiguity
//! and DOT.

use bevy::asset::AssetId;
use bevy::asset::uuid::Uuid;
use prism_graph::*;

fn buf(n: u128) -> GpuResource {
    GpuResource::Buffer(AssetId::Uuid {
        uuid: Uuid::from_u128(n),
    })
}

fn img(n: u128) -> GpuResource {
    GpuResource::Image(AssetId::Uuid {
        uuid: Uuid::from_u128(n),
    })
}

fn d(name: &str, seq: u64) -> GpuNode {
    GpuNode::new(name, NodeKind::Dispatch).seq(seq)
}

fn build(nodes: Vec<GpuNode>) -> PrismGraph {
    PrismGraph::build(nodes, &GraphSettings::default())
}

fn names(g: &PrismGraph, stage: GpuStage) -> Vec<&str> {
    g.stage_order(stage)
        .iter()
        .map(|&i| g.nodes()[i].name.as_str())
        .collect()
}

fn no_errors(g: &PrismGraph) {
    for d in g.diagnostics() {
        assert!(!d.is_error(), "unexpected error:\n{d}");
    }
}

#[test]
fn raw_reorders_spawn_inverted_pair() {
    let g = build(vec![
        d("consume", 0).reads(buf(1)),
        d("produce", 1).writes(buf(1)),
    ]);
    no_errors(&g);
    assert_eq!(names(&g, GpuStage::FrameStart), ["produce", "consume"]);
    assert_eq!(g.edges().len(), 1);
    assert_eq!(g.edges()[0].kind, EdgeKind::ReadAfterWrite(buf(1)));
    let (p, c) = (g.find("produce").unwrap(), g.find("consume").unwrap());
    assert!(g.depends_on(c, p));
    assert!(!g.depends_on(p, c));
    // Dependent nodes do not share the pass.
    assert_ne!(g.plan(p).batch, g.plan(c).batch);
}

#[test]
fn chain_through_three_resources() {
    // c reads B (written by b), b reads A (written by a); inverted spawn.
    let g = build(vec![
        d("c", 0).reads(buf(2)),
        d("b", 1).reads(buf(1)).writes(buf(2)),
        d("a", 2).writes(buf(1)),
    ]);
    no_errors(&g);
    assert_eq!(names(&g, GpuStage::FrameStart), ["a", "b", "c"]);
}

#[test]
fn ping_pong_keeps_spawn_order_without_cycle() {
    // Game of life: seed writes A; step1 reads A, writes B; step2 reads B, writes A.
    let g = build(vec![
        d("seed", 0).writes(img(1)),
        d("step1", 1).reads(img(1)).writes(img(2)),
        d("step2", 2).reads(img(2)).writes(img(1)),
    ]);
    no_errors(&g);
    assert_eq!(names(&g, GpuStage::FrameStart), ["seed", "step1", "step2"]);
    // seed → step2 has another path (via step1): not ambiguous.
    assert!(g.diagnostics().is_empty(), "{:?}", g.diagnostics());
}

#[test]
fn pure_ping_pong_pair_reads_previous_frame() {
    // a reads X and writes Y; b reads Y and writes X. With no preceding writer for X, `a`'s read
    // would close a cycle: it becomes WAR (reads the previous frame's value).
    let g = build(vec![
        d("a", 0).reads(buf(1)).writes(buf(2)),
        d("b", 1).reads(buf(2)).writes(buf(1)),
    ]);
    no_errors(&g);
    assert_eq!(names(&g, GpuStage::FrameStart), ["a", "b"]);
    assert!(
        g.edges()
            .iter()
            .any(|e| e.kind == EdgeKind::WriteAfterRead(buf(1)))
    );
}

#[test]
fn war_reader_between_writers() {
    let g = build(vec![
        d("w1", 0).writes(buf(1)),
        d("r", 1).reads(buf(1)),
        d("w2", 2).read_writes(buf(1)),
    ]);
    no_errors(&g);
    assert_eq!(names(&g, GpuStage::FrameStart), ["w1", "r", "w2"]);
    let kinds: Vec<_> = g.edges().iter().map(|e| e.kind.clone()).collect();
    assert!(kinds.contains(&EdgeKind::ReadAfterWrite(buf(1))));
    assert!(kinds.contains(&EdgeKind::WriteAfterRead(buf(1))));
    assert!(kinds.contains(&EdgeKind::WriteAfterWrite(buf(1))));
}

#[test]
fn reader_before_all_writers_reads_final_value() {
    // Reset and Count (GpuOrder) write args; the indirect reader was created earlier.
    let g = build(vec![
        d("indirect", 0).reads(buf(1)),
        d("count", 1).read_writes(buf(1)).after("reset"),
        d("reset", 2).read_writes(buf(1)),
    ]);
    no_errors(&g);
    assert_eq!(
        names(&g, GpuStage::FrameStart),
        ["reset", "count", "indirect"]
    );
}

#[test]
fn ties_by_job_order_then_spawn() {
    let g = build(vec![
        d("s0", 0),
        d("s1", 1).order(-1),
        d("s2", 2),
        d("s3", 3).order(-1),
    ]);
    assert_eq!(names(&g, GpuStage::FrameStart), ["s1", "s3", "s0", "s2"]);
    // Independent: a single compute pass.
    assert_eq!(g.batches(GpuStage::FrameStart).len(), 1);
}

#[test]
fn job_order_decides_data_direction() {
    // Same resource, spawn consume→produce, JobOrder puts produce first: normal RAW.
    let g = build(vec![
        d("consume", 0).reads(buf(1)).order(1),
        d("produce", 1).writes(buf(1)).order(-1),
    ]);
    assert_eq!(names(&g, GpuStage::FrameStart), ["produce", "consume"]);
}

#[test]
fn input_order_does_not_change_plan() {
    // Input "shuffle": the computed order does not depend on the order of the nodes in the vec.
    let base = vec![
        d("c", 0).reads(buf(2)),
        d("b", 1).reads(buf(1)).writes(buf(2)),
        d("a", 2).writes(buf(1)),
        d("x", 3).writes(buf(9)),
        d("y", 4).reads(buf(9)).order(-5),
    ];
    let expected = names(&build(base.clone()), GpuStage::FrameStart)
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    let perms: [[usize; 5]; 4] = [
        [4, 3, 2, 1, 0],
        [2, 0, 4, 1, 3],
        [1, 4, 0, 3, 2],
        [3, 1, 2, 4, 0],
    ];
    for p in perms {
        let nodes: Vec<GpuNode> = p.iter().map(|&i| base[i].clone()).collect();
        let g = build(nodes);
        assert_eq!(
            names(&g, GpuStage::FrameStart),
            expected,
            "permutation {p:?}"
        );
    }
    // `y` prefers to run early (JobOrder -5), but depends on `x`, which ties with `a` by spawn
    // order.
    assert_eq!(expected, ["a", "b", "c", "x", "y"]);
}

#[test]
fn gpu_order_cycle_reports_full_path() {
    let g = build(vec![
        d("a", 0).label("A").before("B"),
        d("b", 1).label("B").before("C"),
        d("c", 2).label("C").before("A"),
    ]);
    assert!(g.has_errors());
    let e = g
        .diagnostics()
        .iter()
        .find(|d| d.code == GPU_CYCLE)
        .expect("cycle");
    assert_eq!(e.path, ["c", "a", "b", "c"]);
    let text = e.to_string();
    assert!(text.starts_with("error[prism::gpu_cycle]"), "{text}");
    assert!(text.contains("--> path: c → a → b → c"), "{text}");
    assert!(text.contains("GpuOrder \"B\""), "{text}");
    // There is still a plan (the constraint that closes the cycle is ignored).
    assert_eq!(names(&g, GpuStage::FrameStart), ["a", "b", "c"]);
}

#[test]
fn gpu_order_against_explicit_stage_is_cycle() {
    let g = build(vec![
        d("late", 0).stage(GpuStage::FrameEnd).before("early"),
        d("early", 1).stage(GpuStage::FrameStart),
    ]);
    let e = g
        .diagnostics()
        .iter()
        .find(|d| d.code == GPU_CYCLE)
        .expect("cycle");
    let text = e.to_string();
    assert!(text.contains("‹start of BeforePrepass›"), "{text}");
    assert!(text.contains("early"), "{text}");
    assert_eq!(names(&g, GpuStage::FrameStart), ["early"]);
    assert_eq!(names(&g, GpuStage::FrameEnd), ["late"]);
}

#[test]
fn cross_frame_read_with_explicit_stages() {
    // Writer in FrameEnd, reader in FrameStart: reads the previous frame, no error. The only edge
    // is the WAR `r → w` (the reader sees the value before this frame's write), which is what
    // `prism_material` uses to warn about the one-frame delay.
    let g = build(vec![
        d("w", 0).stage(GpuStage::FrameEnd).writes(buf(1)),
        d("r", 1).stage(GpuStage::FrameStart).reads(buf(1)),
    ]);
    no_errors(&g);
    assert_eq!(g.edges().len(), 1, "{:?}", g.edges());
    let e = &g.edges()[0];
    assert_eq!((e.from, e.to), (1, 0));
    assert!(matches!(e.kind, EdgeKind::WriteAfterRead(_)));
}

#[test]
fn stage_inference() {
    // Global without a stage feeding a consumer in FrameEnd → FrameEnd.
    let g = build(vec![
        d("p", 0).writes(buf(1)),
        d("c", 1).stage(GpuStage::FrameEnd).reads(buf(1)),
    ]);
    let p = g.find("p").unwrap();
    assert_eq!(g.plan(p).stage, GpuStage::FrameEnd);
    assert!(g.plan(p).inferred);
    assert_eq!(names(&g, GpuStage::FrameEnd), ["p", "c"]);

    // Global feeding a per-camera consumer → FrameStart (the last global stage before it).
    let g = build(vec![
        d("p", 0).writes(buf(1)),
        GpuNode::new("material", NodeKind::Consumer)
            .stage(GpuStage::BeforePrepass)
            .reads(buf(1)),
    ]);
    assert_eq!(g.plan(g.find("p").unwrap()).stage, GpuStage::FrameStart);
    // Consumers are not executed.
    assert!(g.stage_order(GpuStage::BeforePrepass).is_empty());

    // Per camera feeding a consumer in PostProcess → PostProcess; the chain propagates.
    let g = build(vec![
        d("pre", 0).scope(Scope::PerView).writes(buf(2)),
        d("p", 1).scope(Scope::PerView).reads(buf(2)).writes(buf(1)),
        GpuNode::new("post", NodeKind::Consumer)
            .stage(GpuStage::PostProcess)
            .reads(buf(1)),
    ]);
    assert_eq!(g.plan(g.find("p").unwrap()).stage, GpuStage::PostProcess);
    assert_eq!(g.plan(g.find("pre").unwrap()).stage, GpuStage::PostProcess);
    assert_eq!(names(&g, GpuStage::PostProcess), ["pre", "p"]);

    // No consumer: Global → FrameStart; PerView → the first per-camera stage ≥ min_stage.
    let g = build(vec![
        d("g", 0),
        d("v", 1).scope(Scope::PerView),
        d("depth", 2)
            .scope(Scope::PerView)
            .min_stage(GpuStage::AfterPrepass),
    ]);
    assert_eq!(g.plan(0).stage, GpuStage::FrameStart);
    assert_eq!(g.plan(1).stage, GpuStage::BeforePrepass);
    assert_eq!(g.plan(2).stage, GpuStage::AfterPrepass);

    // Reads what an AfterMainPass node wrote: the next possible global stage is FrameEnd.
    let g = build(vec![
        d("r", 0).reads(buf(1)),
        d("w", 1).stage(GpuStage::AfterMainPass).writes(buf(1)),
    ]);
    assert_eq!(g.plan(0).stage, GpuStage::FrameEnd);
}

#[test]
fn per_view_node_in_global_stage_is_error() {
    let g = build(vec![
        d("v", 0).scope(Scope::PerView).stage(GpuStage::FrameStart),
    ]);
    assert!(
        g.diagnostics()
            .iter()
            .any(|d| d.code == GPU_STAGE && d.is_error())
    );
}

#[test]
fn batching() {
    let g = build(vec![
        d("a", 0).writes(buf(1)),
        d("b", 1).writes(buf(2)),
        d("c", 2).reads(buf(1)),
        GpuNode::new("sys", NodeKind::RenderSystem)
            .seq(3)
            .reads(buf(2)),
        d("e", 4).writes(buf(5)),
        d("f", 5).writes(buf(6)),
    ]);
    no_errors(&g);
    let batches: Vec<Vec<&str>> = g
        .batches(GpuStage::FrameStart)
        .into_iter()
        .map(|b| b.iter().map(|&i| g.nodes()[i].name.as_str()).collect())
        .collect();
    assert_eq!(
        batches,
        vec![vec!["a", "b"], vec!["c"], vec!["sys"], vec!["e", "f"]]
    );

    let g = PrismGraph::build(
        vec![d("a", 0), d("b", 1)],
        &GraphSettings {
            batching: false,
            ..Default::default()
        },
    );
    assert_eq!(g.batches(GpuStage::FrameStart).len(), 2);
}

#[test]
fn ambiguity() {
    let nodes = vec![d("clear", 0).writes(img(1)), d("draw", 1).writes(img(1))];
    let g = build(nodes.clone());
    let w = g
        .diagnostics()
        .iter()
        .find(|d| d.code == GPU_AMBIGUITY)
        .expect("ambiguity");
    assert!(!w.is_error());
    assert!(w.to_string().starts_with("warning[prism::gpu_ambiguity]"));
    assert_eq!(names(&g, GpuStage::FrameStart), ["clear", "draw"]);

    let deny = PrismGraph::build(
        nodes.clone(),
        &GraphSettings {
            ambiguity: AmbiguityPolicy::Deny,
            ..Default::default()
        },
    );
    assert!(deny.has_errors());
    let ignore = PrismGraph::build(
        nodes,
        &GraphSettings {
            ambiguity: AmbiguityPolicy::Ignore,
            ..Default::default()
        },
    );
    assert!(ignore.diagnostics().is_empty());

    // Different JobOrder, GpuOrder or accumulation (read_write) are not ambiguous.
    for g in [
        build(vec![
            d("clear", 0).writes(img(1)).order(-1),
            d("draw", 1).writes(img(1)),
        ]),
        build(vec![
            d("clear", 0).writes(img(1)),
            d("draw", 1).writes(img(1)).after("clear"),
        ]),
        build(vec![
            d("acc1", 0).read_writes(buf(1)),
            d("acc2", 1).read_writes(buf(1)),
        ]),
    ] {
        assert!(g.diagnostics().is_empty(), "{:?}", g.diagnostics());
    }
}

#[test]
fn unknown_label_suggests() {
    let g = build(vec![
        d("reset", 0).label("reset"),
        d("count", 1).after("rest"),
    ]);
    let w = g
        .diagnostics()
        .iter()
        .find(|d| d.code == GPU_UNKNOWN_LABEL)
        .expect("label");
    assert!(w.to_string().contains("did you mean \"reset\""), "{w}");
}

#[test]
fn dot_dump() {
    let g = build(vec![
        d("consume", 0).reads(buf(1)),
        d("produce", 1).writes(buf(1)),
        d("late", 2).stage(GpuStage::FrameEnd),
    ]);
    let dot = g.to_dot();
    assert!(dot.starts_with("digraph prism {"), "{dot}");
    assert!(dot.contains("subgraph cluster_0"), "{dot}");
    assert!(dot.contains("label=\"FrameStart\""), "{dot}");
    assert!(dot.contains("subgraph cluster_5"), "{dot}");
    assert!(dot.contains("n1 -> n0 [label=\"RAW buf:"), "{dot}");
    assert!(dot.contains("produce\\n#0 batch 0 (inferred)"), "{dot}");
    assert!(dot.trim_end().ends_with('}'));
}

#[test]
fn access_union_and_short_names() {
    assert_eq!(Access::Read.union(Access::Write), Access::ReadWrite);
    assert_eq!(Access::Write.union(Access::Write), Access::Write);
    assert_eq!(Access::Read.union(Access::Read), Access::Read);
    let r = GpuResource::Buffer(AssetId::default());
    assert!(r.short_name().starts_with("buf"), "{}", r.short_name());
}

#[test]
fn consumer_is_fed_when_last_spawned_writer_comes_later() {
    // A `BeforePrepass` consumer (high seq, like prism_material's), a writer without a stage and
    // a reset in `FrameEnd` created after it. The "preceding writer" in spawn order is the reset,
    // which cannot come before the consumer: the consumer must be fed by the writer without a
    // stage (inferred before it), and not be left without an edge.
    let g = build(vec![
        d("good", 0).writes(buf(1)),
        d("reset", 1).stage(GpuStage::FrameEnd).writes(buf(1)),
        GpuNode::new("material", NodeKind::Consumer)
            .stage(GpuStage::BeforePrepass)
            .seq(u64::MAX / 2)
            .reads(buf(1)),
    ]);
    no_errors(&g);
    let (good, reset, mat) = (0, 1, 2);
    assert!(g.depends_on(mat, good));
    assert_eq!(g.plan(good).stage, GpuStage::FrameStart);
    assert!(
        g.edges().iter().any(|e| e.from == mat
            && e.to == reset
            && matches!(e.kind, EdgeKind::WriteAfterRead(_)))
    );
}
