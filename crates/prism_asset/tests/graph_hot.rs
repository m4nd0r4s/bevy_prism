//! Hot reload of a shader graph (proposal §3.1 "Hot reload", §4.6; prism-c9z.26): what an edit of
//! a `.pgraph` costs, in pipelines rebuilt, on the in-memory harness. The no-op guard of
//! `prism_shader` is what makes "move a node" cost nothing.
//!
//!   cargo test -p prism_asset --features graph --test graph_hot -- --nocapture --test-threads=1

mod graph_common;

use bevy::prelude::*;
use graph_common::*;
use prism_asset::prelude::*;
use prism_material::prelude::*;
use prism_shader::{ShaderGate, ShaderGateSystems};
use prism_test::{GpuTestContext, HotAssets, PreviewSession, Rgba8Image, Tolerance};

/// A typed host whose shader is a graph.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/stone.pgraph")]
pub struct Stone {
    #[param]
    pub tint: LinearRgba,
    #[param]
    pub gain: f32,
}

/// The hand-written twin of `Stone`.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/stone_ref.wesl")]
pub struct StoneRef {
    #[param]
    pub tint: LinearRgba,
    #[param]
    pub gain: f32,
}

const TINT: LinearRgba = LinearRgba::new(0.62, 0.58, 0.52, 1.0);
const HOST: &str = "materials/stone.pgraph";
const DYN: &str = "materials/stone_dyn.pgraph";
const HOST_PREFIX: &str = "prism_material_stone_";
const DYN_PREFIX: &str = "prism_material_stone_dyn_";

fn register(app: &mut App) {
    app.add_surface_material_asset::<Stone>()
        .add_surface_material_asset::<StoneRef>();
}

fn gate(gpu: &GpuTestContext) -> &ShaderGate {
    gpu.world().resource::<ShaderGate>()
}

/// The typed host on screen.
fn typed(name: &str) -> Option<(GpuTestContext, HotAssets, PreviewSession, Rgba8Image)> {
    let (mut gpu, fs) = hot(name, |_| {}, register)?;
    let h = gpu.world_mut().resource_mut::<Assets<Stone>>().add(Stone {
        tint: TINT,
        gain: 1.3,
    });
    let (s, img) = sphere(&mut gpu, &h);
    // Let the gate see every pipeline (it snapshots the closure when the stages first appear).
    gpu.update_n(5);
    Some((gpu, fs, s, img))
}

/// The graph that owns its layout, on screen.
fn dynamic(
    name: &str,
) -> Option<(
    GpuTestContext,
    HotAssets,
    Handle<DynamicSurfaceMaterial>,
    PreviewSession,
    Rgba8Image,
)> {
    let (mut gpu, fs) = hot(name, |_| {}, register)?;
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, DYN);
    let (s, img) = dyn_sphere(&mut gpu, &h);
    gpu.update_n(5);
    Some((gpu, fs, h, s, img))
}

// ---------------------------------------------------------------------------
// What costs nothing
// ---------------------------------------------------------------------------

/// Moving a node (only `at:` changes) of a typed host's graph: 0 pipelines rebuilt, the render
/// world never hears of it, the gate has nothing to check, the pixels are the same.
#[test]
fn moving_a_node_rebuilds_nothing() {
    let Some((mut gpu, fs, s, before)) = typed("hot_move") else {
        return;
    };
    let probe = install_extract_probe(&mut gpu);
    gpu.update_n(3);
    let g0 = generations(&mut gpu, HOST_PREFIX);
    assert!(!g0.is_empty());
    let checked = gate(&gpu).stats().checked;
    probe.reset();
    let dropped = gpu
        .world()
        .resource::<prism_shader::NoopGuardStats>()
        .dropped;
    edit(&fs, HOST, "at: (300, 0)", "at: (340, 60)");
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, HOST_PREFIX);
    let n = gpu
        .world()
        .resource::<prism_shader::NoopGuardStats>()
        .dropped
        - dropped;
    println!(
        "MOVE typed: extraction saw {} Modified, dropped {n}, pipelines rebuilt {} of {}, new {}, gate checked +{}",
        probe.get(),
        rebuilt(&g0, &g1),
        g0.len(),
        added(&g0, &g1),
        gate(&gpu).stats().checked - checked
    );
    assert_eq!(n, 1, "the guard dropped the Modified of the unchanged text");
    assert_eq!(probe.get(), 0);
    assert_eq!(rebuilt(&g0, &g1), 0);
    assert_eq!(added(&g0, &g1), 0);
    assert_eq!(gate(&gpu).stats().checked, checked);
    assert_eq!(after, before);
    assert!(errors(&gpu).is_empty());
    gpu.preview_end(s);
}

/// The same for a graph that owns its layout, and a comment, a group and a reroute are as free as
/// a move (none reaches the text).
#[test]
fn moving_a_node_of_a_dynamic_graph_rebuilds_nothing() {
    let Some((mut gpu, fs, _h, s, before)) = dynamic("hot_move_dyn") else {
        return;
    };
    let g0 = generations(&mut gpu, DYN_PREFIX);
    assert!(!g0.is_empty());
    edit(&fs, DYN, "at: (300, 0)", "at: (340, 60)");
    gpu.update_n(30);
    // A sticky note and a group: editor state only.
    let text = fs.read(DYN).unwrap().replace(
        "    nodes: [",
        "    groups: [(title: \"All\", nodes: [\"col\"], color: Hex(\"#5b8def\"))],\n    comments: [(text: \"hello\", at: (0, -40), size: (200, 40))],\n    nodes: [",
    );
    fs.modify(DYN, &text);
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, DYN_PREFIX);
    println!(
        "MOVE dynamic: pipelines rebuilt {} of {}, new {}",
        rebuilt(&g0, &g1),
        g0.len(),
        added(&g0, &g1)
    );
    assert_eq!(rebuilt(&g0, &g1), 0);
    assert_eq!(added(&g0, &g1), 0);
    assert_eq!(after, before);
    assert!(errors(&gpu).is_empty());
    gpu.preview_end(s);
}

/// Editing a param default: the file changes, the shader's text does not, so the material is
/// re-prepared (new default) and 0 pipelines are rebuilt.
#[test]
fn editing_a_param_default_rebuilds_nothing() {
    let Some((mut gpu, fs, h, s, before)) = dynamic("hot_default") else {
        return;
    };
    let g0 = generations(&mut gpu, DYN_PREFIX);
    edit(
        &fs,
        DYN,
        "Param(name: \"gain\", ty: F32, default: 1.0)",
        "Param(name: \"gain\", ty: F32, default: 2.5)",
    );
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, DYN_PREFIX);
    let gain = gpu
        .world()
        .resource::<Assets<DynamicSurfaceMaterial>>()
        .get(&h)
        .unwrap()
        .get("gain");
    println!(
        "DEFAULT edit: gain {gain:?}, pipelines rebuilt {} of {}, new {}",
        rebuilt(&g0, &g1),
        g0.len(),
        added(&g0, &g1)
    );
    assert_eq!(gain, Some(MatValue::F32(2.5)));
    assert_ne!(after, before, "the new default draws");
    assert_eq!(rebuilt(&g0, &g1), 0);
    assert_eq!(added(&g0, &g1), 0);
    gpu.preview_end(s);
}

/// A value edited in a `.mat.ron` that instantiates a graph: no pipeline either.
#[test]
fn editing_a_value_of_a_graph_instance_rebuilds_nothing() {
    let Some((mut gpu, fs)) = hot("hot_instance", |_| {}, register) else {
        return;
    };
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/moss_stone_mat.mat.ron");
    let (s, before) = dyn_sphere(&mut gpu, &h);
    gpu.update_n(5);
    let prefix = "prism_material_moss_stone_";
    let g0 = generations(&mut gpu, prefix);
    assert!(!g0.is_empty());
    let text = fs.read("materials/moss_stone_mat.mat.ron").unwrap();
    fs.modify(
        "materials/moss_stone_mat.mat.ron",
        &text.replace("textures:", "params: ( moss_amount: 0.95 ),\n    textures:"),
    );
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, prefix);
    println!(
        "INSTANCE value edit: pipelines rebuilt {} of {}",
        rebuilt(&g0, &g1),
        g0.len()
    );
    assert_ne!(after, before);
    assert_eq!(rebuilt(&g0, &g1), 0);
    assert_eq!(added(&g0, &g1), 0);
    gpu.preview_end(s);
}

/// The editor's own save: the loader records the text, the editor's save puts its hash in
/// `SavedHashes`, and `MatHotReloadPlugin` gives the material its pre-reload value back; the
/// no-op guard keeps the shader side quiet. An edit nobody announced resets to the file.
#[test]
fn the_echo_of_an_own_save_changes_nothing() {
    let Some((mut gpu, fs, h, s, before)) = dynamic("hot_echo") else {
        return;
    };
    gpu.update_n(3);
    gpu.world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
        .get_mut(&h)
        .unwrap()
        .set("gain", 2.5f32)
        .unwrap();
    gpu.update_n(3);
    let tuned = gpu.preview_capture(&s);
    assert_ne!(tuned, before);
    let g0 = generations(&mut gpu, DYN_PREFIX);
    let dropped = gpu
        .world()
        .resource::<prism_shader::NoopGuardStats>()
        .dropped;
    let moved = fs
        .read(DYN)
        .unwrap()
        .replacen("at: (300, 0)", "at: (340, 60)", 1);
    gpu.world_mut()
        .resource_mut::<prism_asset::save::SavedHashes>()
        .0
        .insert(DYN.into(), prism_asset::save::text_hash(&moved));
    gpu.update_n(1); // `First` snapshots the saved materials
    fs.modify(DYN, &moved);
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, DYN_PREFIX);
    let stats = *gpu.world().resource::<prism_asset::HotReloadStats>();
    println!(
        "ECHO: own saves ignored {}, Shader events dropped {}, pipelines rebuilt {} of {}",
        stats.own_saves_ignored,
        gpu.world()
            .resource::<prism_shader::NoopGuardStats>()
            .dropped
            - dropped,
        rebuilt(&g0, &g1),
        g0.len()
    );
    assert_eq!(stats.own_saves_ignored, 1);
    assert_eq!(rebuilt(&g0, &g1), 0);
    assert_eq!(after, tuned, "the runtime value survived the echo");
    // An external edit of the same kind resets the material to the file's defaults.
    edit(&fs, DYN, "at: (340, 60)", "at: (300, 0)");
    gpu.update_n(30);
    assert_eq!(gpu.preview_capture(&s), before);
    gpu.preview_end(s);
}

// ---------------------------------------------------------------------------
// What costs one rebuild
// ---------------------------------------------------------------------------

/// The pipelines a real edit rebuilds are those of the shader's closure, once: the same count as
/// the same edit of the hand-written twin's `.wesl` (what editing a shader costs today).
#[test]
fn editing_a_const_or_a_wire_rebuilds_once_like_a_wesl_edit() {
    let Some((mut gpu, fs, s, before)) = typed("hot_const") else {
        return;
    };
    let g0 = generations(&mut gpu, HOST_PREFIX);
    let loads = registry(&gpu).seen(HOST).unwrap().shader_loads;
    let checked = gate(&gpu).stats().checked;
    // A constant.
    edit(&fs, HOST, "roughness: Const(0.6)", "roughness: Const(0.15)");
    gpu.update_until("the gate to accept", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    gpu.update_n(10);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, HOST_PREFIX);
    let report = gate(&gpu).reports().last().unwrap().clone();
    let events = gpu.world().resource::<ShaderEvents>();
    println!(
        "CONST edit: loader runs +{}, Shader Modified {}, gate checked +{}, pipelines rebuilt {} of {} (gate report: {:?}), new {}",
        registry(&gpu).seen(HOST).unwrap().shader_loads - loads,
        events.count(HOST, "modified"),
        gate(&gpu).stats().checked - checked,
        rebuilt(&g0, &g1),
        g0.len(),
        report.pipelines,
        added(&g0, &g1)
    );
    assert_eq!(registry(&gpu).seen(HOST).unwrap().shader_loads - loads, 1);
    assert_eq!(events.count(HOST, "modified"), 1);
    assert_eq!(gate(&gpu).stats().checked - checked, 1);
    assert_eq!(
        added(&g0, &g1),
        0,
        "Bevy recompiles under the same cache id"
    );
    let n_const = rebuilt(&g0, &g1);
    assert_eq!(
        n_const,
        report.pipelines.len(),
        "every pipeline with the shader in its closure, once"
    );
    assert!(n_const >= 1);
    assert_ne!(after, before);

    // A wire: roughness now comes from `gain`.
    edit(
        &fs,
        HOST,
        "roughness: Const(0.15)",
        "roughness: From(\"gain\")",
    );
    gpu.update_until("the gate to accept the wire", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 2
    });
    gpu.update_n(10);
    let g2 = generations(&mut gpu, HOST_PREFIX);
    println!("WIRE edit: pipelines rebuilt {}", rebuilt(&g1, &g2));
    assert_eq!(rebuilt(&g1, &g2), n_const);
    assert_ne!(gpu.preview_capture(&s), after);
    assert!(errors(&gpu).is_empty());

    // The twin, with the same constant edit, draws the same and rebuilds as many.
    let r = gpu
        .world_mut()
        .resource_mut::<Assets<StoneRef>>()
        .add(StoneRef {
            tint: TINT,
            gain: 1.3,
        });
    gpu.preview_end(s);
    let (s2, _) = sphere(&mut gpu, &r);
    gpu.update_n(5);
    let t0 = generations(&mut gpu, "prism_material_stone_ref_");
    let wesl = fs.read("materials/stone_ref.wesl").unwrap();
    fs.modify("materials/stone_ref.wesl", &wesl.replace("0.6", "0.15"));
    gpu.update_n(15);
    let t1 = generations(&mut gpu, "prism_material_stone_ref_");
    println!(
        "TWIN .wesl edit: pipelines rebuilt {} of {}",
        rebuilt(&t0, &t1),
        t0.len()
    );
    assert_eq!(
        rebuilt(&t0, &t1),
        n_const,
        "an edit of the graph costs what an edit of a .wesl costs"
    );
    gpu.preview_end(s2);
}

// ---------------------------------------------------------------------------
// The gate and the diagnostics
// ---------------------------------------------------------------------------

/// A graph the compiler rejects: the loader fails, the last good shader keeps drawing, the gate
/// never sees it, and the diagnostic names the node and its line in the `.pgraph`, as a
/// `ShaderError` and in `GraphDiagnostics`. The fix is applied and the diagnostics clear.
#[test]
fn a_compile_error_keeps_the_last_good_shader_and_names_the_node() {
    let Some((mut gpu, fs, s, before)) = typed("hot_compile_error") else {
        return;
    };
    let good = fs.read(HOST).unwrap();
    let checked = gate(&gpu).stats().checked;
    let bad = good.replace("roughness: Const(0.6)", "roughness: From(\"tint\")");
    fs.modify(HOST, &bad);
    for f in gpu.preview_capture_frames(&s, 30) {
        assert_eq!(f, before, "the last good version keeps drawing");
    }
    let d = diagnostics(&gpu);
    let list = d.of(HOST);
    println!("{}", list[0]);
    assert_eq!(list.len(), 1, "{list:#?}");
    assert_eq!(list[0].code, "graph::type");
    assert_eq!(list[0].node.as_deref(), Some("out"));
    assert_eq!(list[0].port.as_deref(), Some("roughness"));
    let line = bad
        .lines()
        .position(|l| l.contains("(id: \"out\""))
        .unwrap() as u32
        + 1;
    assert_eq!(list[0].line, line, "the line of the node in the .pgraph");
    assert!(list[0].help.as_deref().unwrap().contains("Swizzle"));
    // The same error as a ShaderError at that line of the graph.
    let errs = errors(&gpu);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].file.as_deref(), Some(HOST));
    assert_eq!(errs[0].line, Some(line));
    assert_eq!(errs[0].code.as_deref(), Some("graph::type"));
    assert_eq!(gate(&gpu).stats().checked, checked, "the gate never saw it");
    // The fix.
    fs.modify(
        HOST,
        &good.replace("roughness: Const(0.6)", "roughness: Const(0.15)"),
    );
    gpu.update_until("the fix to be accepted", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    assert_ne!(gpu.preview_capture(&s), before);
    assert!(
        diagnostics(&gpu).of(HOST).is_empty(),
        "a successful compile clears the file"
    );
    gpu.preview_end(s);
}

/// A property the graph declares and the Rust host does not have: the gate rejects it (the
/// binding validation of `prism_material`), the last good version keeps drawing, and the source
/// map turns the generated line back into the `Property` node.
#[test]
fn the_gate_maps_a_binding_error_to_the_node() {
    let Some((mut gpu, fs, s, before)) = typed("hot_binding") else {
        return;
    };
    let bad = fs
        .read(HOST)
        .unwrap()
        .replace(
            "        Param(name: \"gain\", ty: F32, default: 1.0),",
            "        Param(name: \"gain\", ty: F32, default: 1.0),\n        Param(name: \"boost\", ty: F32, default: 1.0),",
        )
        .replace("op: Property(\"gain\")", "op: Property(\"boost\")");
    fs.modify(HOST, &bad);
    let frames = gpu.preview_capture_until(&s, 300, 8, |w| {
        w.resource::<ShaderGate>().stats().rejected >= 1
    });
    for f in &frames {
        assert_eq!(*f, before, "the last good version keeps drawing");
    }
    // Let the mapping system see the errors.
    gpu.update_n(3);
    let d = diagnostics(&gpu);
    let list = d.of(HOST);
    for x in list {
        println!("{x}");
    }
    let mapped: Vec<_> = list.iter().filter(|x| x.code == "graph::wesl").collect();
    assert!(!mapped.is_empty(), "{list:#?}");
    // naga's own error names the function (`invalid field accessor`): no node. The binding
    // validation names the generated line, which the source map turns into the node.
    assert!(mapped.iter().any(|x| x.node.is_none()), "{mapped:#?}");
    let binding = mapped
        .iter()
        .find(|x| x.node.is_some())
        .unwrap_or_else(|| panic!("{mapped:#?}"));
    assert_eq!(
        binding.node.as_deref(),
        Some("gain"),
        "the Property node: {binding:#?}"
    );
    let node_line = bad
        .lines()
        .position(|l| l.contains("(id: \"gain\""))
        .unwrap() as u32
        + 1;
    assert_eq!(binding.line, node_line);
    gpu.preview_end(s);
}

/// Adding a property and using it in the same edit changes the layout: a new definition, a new
/// generated module and a user module that already reads the new name converge with no stuck
/// rejection, and the new layout is in effect.
#[test]
fn a_layout_change_converges() {
    let Some((mut gpu, fs, h, s, before)) = dynamic("hot_layout") else {
        return;
    };
    let src = fs.read(DYN).unwrap();
    let new = src
        .replace(
            "        Param(name: \"gain\", ty: F32, default: 1.0),",
            "        Param(name: \"boost\", ty: F32, default: 0.5),\n        Param(name: \"gain\", ty: F32, default: 1.0),",
        )
        .replace(
            "        (id: \"gain\", op: Property(\"gain\"), at: (0, 100)),",
            "        (id: \"gain\", op: Property(\"gain\"), at: (0, 100)),\n        (id: \"boost\", op: Property(\"boost\"), at: (0, 200)),\n        (id: \"mix\", op: Add, in: (a: From(\"gain\"), b: From(\"boost\")), at: (150, 150)),",
        )
        .replace("b: From(\"gain\")), at: (300, 0)", "b: From(\"mix\")), at: (300, 0)");
    assert_ne!(new, src);
    fs.modify(DYN, &new);
    gpu.update_n(60);
    let stats = gate(&gpu).stats();
    println!(
        "LAYOUT change: gate checked {}, accepted {}, rejected {}, retried {}",
        stats.checked, stats.accepted, stats.rejected, stats.retried
    );
    let after = gpu.preview_capture(&s);
    {
        let a = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        let m = a.get(&h).unwrap();
        assert!(m.get("boost").is_some(), "the new layout is in effect");
    }
    assert_ne!(after, before, "(gain + boost) differs from gain");
    let pipes = generations(&mut gpu, DYN_PREFIX);
    assert!(
        pipes
            .iter()
            .all(|(_, _, g)| !g.starts_with("ERR") && g != "pending"),
        "{pipes:?}"
    );
    assert!(errors(&gpu).is_empty(), "{:?}", errors(&gpu));
    gpu.preview_end(s);
}

/// A file reload (not the editor) that **shrinks** the uniform (prism-c9z.63): the new material
/// (a smaller buffer) must never be drawn with the old generated module, for one frame or any.
/// The module is registered before the asset events are sent, so the module's and the material's
/// events reach the renderer together; a wgpu validation error ("buffer bound with size 16 where
/// the shader expects 32") would make Bevy request an exit, which the loop below checks every
/// frame.
#[test]
fn a_layout_that_shrinks_on_a_file_reload_never_draws_with_the_old_module() {
    let Some((mut gpu, fs, h, s, before)) = dynamic("hot_shrink") else {
        return;
    };
    let src = fs.read(DYN).unwrap();
    // Both params go but one `f32`: the uniform shrinks from 32 bytes to 4.
    let new = src
        .replace(
            "        Param(name: \"tint\", ty: Color, default: Rgba(0.62, 0.58, 0.52, 1.0)),\n",
            "",
        )
        .replace("a: From(\"tint\", \"rgb\")", "a: Const((0.62, 0.58, 0.52))")
        .replace(
            "        (id: \"tint\", op: Property(\"tint\"), at: (0, 0)),\n",
            "",
        );
    assert_ne!(new, src);
    assert!(!new.contains("tint"), "{new}");
    fs.modify(DYN, &new);
    for frame in 0..90 {
        gpu.update();
        assert!(
            gpu.app().should_exit().is_none(),
            "the app asked to exit on frame {frame} of the reload: {:?}",
            gpu.app().should_exit()
        );
    }
    {
        let a = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        let m = a.get(&h).unwrap();
        assert!(
            m.get("tint").is_none(),
            "the new, smaller layout is in effect"
        );
        assert!(m.get("gain").is_some());
    }
    let after = gpu.preview_capture(&s);
    assert_eq!(after.width, before.width);
    assert!(errors(&gpu).is_empty(), "{:?}", errors(&gpu));
    gpu.preview_end(s);
}

#[allow(dead_code)]
/// The reload signal (prism-az1.127) for a graph: a compile error is one `Err`, the fix is one
/// `Ok`, both for the `.pgraph`; a moved node (no new shader text) reloads nothing and says
/// nothing.
#[test]
fn a_graph_reload_sends_one_message_ok_or_error() {
    use prism_asset::{PrismAssetKind, PrismAssetReloaded};
    #[derive(Resource, Default)]
    struct Signals(Vec<PrismAssetReloaded>);
    let Some((mut gpu, fs, s, _before)) = typed("hot_signal") else {
        return;
    };
    gpu.app().init_resource::<Signals>().add_systems(
        Last,
        |mut r: MessageReader<PrismAssetReloaded>, mut o: ResMut<Signals>| {
            o.0.extend(r.read().cloned());
        },
    );
    let take =
        |gpu: &mut GpuTestContext| std::mem::take(&mut gpu.world_mut().resource_mut::<Signals>().0);
    let good = fs.read(HOST).unwrap();
    let bad = good.replace("roughness: Const(0.6)", "roughness: From(\"tint\")");
    fs.modify(HOST, &bad);
    gpu.update_until("the error message", 300, |w| {
        !w.resource::<Signals>().0.is_empty()
    });
    gpu.update_n(10);
    let got = take(&mut gpu);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(
        (got[0].path.as_str(), got[0].kind),
        (HOST, PrismAssetKind::Graph)
    );
    assert!(got[0].result.is_err(), "{got:#?}");
    fs.modify(
        HOST,
        &good.replace("roughness: Const(0.6)", "roughness: Const(0.15)"),
    );
    gpu.update_until("the ok message", 300, |w| {
        !w.resource::<Signals>().0.is_empty()
    });
    gpu.update_n(10);
    let got = take(&mut gpu);
    assert_eq!(
        got,
        vec![PrismAssetReloaded::ok(HOST, PrismAssetKind::Graph)]
    );
    gpu.preview_end(s);
}

fn _keep(_: ShaderGateSystems, _: Tolerance) {}
