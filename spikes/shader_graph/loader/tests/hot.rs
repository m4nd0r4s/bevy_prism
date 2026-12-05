//! Spike G0 (a), part 2: the shader gate, the mapped errors and the hot reload of a `.pgraph`.
//!
//!   cd spikes/shader_graph
//!   CARGO_INCREMENTAL=0 cargo test -p spike_pgraph_loader --features bevy/dynamic_linking --test hot -- --nocapture --test-threads=1

mod common;

use bevy::prelude::*;
use common::*;
use prism_asset::prelude::*;
use prism_shader::{ShaderError, ShaderGate};
use prism_test::{GpuTestContext, HotAssets, PreviewSession, Rgba8Image, Tolerance};
use spike_pgraph_loader::{GraphDiagnostic, PgraphRegistry};

const PATH: &str = "materials/stone.pgraph";
const DYN_PATH: &str = "materials/stone_dyn.pgraph";
const PREFIX: &str = "prism_material_stone_";
const DYN_PREFIX: &str = "prism_material_stone_dyn_";

#[derive(Resource, Default)]
struct Errors(Vec<prism_shader::ShaderDiagnostic>);

fn collect_errors(mut ev: MessageReader<ShaderError>, mut out: ResMut<Errors>) {
    out.0.extend(ev.read().map(|e| e.0.clone()));
}

fn register(app: &mut App) {
    app.add_surface_material_asset::<Stone>()
        .add_surface_material_asset::<StoneRef>()
        .init_resource::<Errors>()
        .add_systems(Last, collect_errors);
}

fn gate(gpu: &GpuTestContext) -> &ShaderGate {
    gpu.world().resource::<ShaderGate>()
}

fn registry(gpu: &GpuTestContext) -> PgraphRegistry {
    gpu.world().resource::<PgraphRegistry>().clone()
}

fn errors(gpu: &GpuTestContext) -> Vec<prism_shader::ShaderDiagnostic> {
    gpu.world().resource::<Errors>().0.clone()
}

/// The typed host on screen: `(gpu, fs, session, first capture)`.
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

/// The graph with `from` replaced by `to` (panics if `from` is missing).
fn edit(fs: &HotAssets, path: &str, from: &str, to: &str) -> String {
    let src = fs.read(path).unwrap();
    assert!(src.contains(from), "`{from}` not in {path}");
    let new = src.replacen(from, to, 1);
    fs.modify(path, &new);
    new
}

fn show(d: &GraphDiagnostic) -> String {
    format!(
        "[{}] node `{}`{} (graph line {}): {}",
        d.origin,
        d.node,
        d.port
            .as_deref()
            .map(|p| format!(", port `{p}`"))
            .unwrap_or_default(),
        d.graph_line.map(|l| l.to_string()).unwrap_or("?".into()),
        d.message.lines().next().unwrap_or_default()
    )
}

/// Runs the frames of a bad edit: every capture must equal `before`, the gate must reject once.
fn rejected_frames(gpu: &mut GpuTestContext, s: &PreviewSession, before: &Rgba8Image) {
    let frames = gpu.preview_capture_until(s, 300, 8, |w| {
        w.resource::<ShaderGate>().stats().rejected >= 1
    });
    for (i, f) in frames.iter().enumerate() {
        assert_eq!(
            f, before,
            "frame {i} after the bad edit changed (or drew nothing)"
        );
    }
    println!(
        "  {} frames after the bad edit, all equal to the last good one",
        frames.len()
    );
}

// ---------------------------------------------------------------------------
// The gate and the mapped errors
// ---------------------------------------------------------------------------

/// A WESL syntax error inside an opaque `Expression` node: the gate rejects, the last good
/// version keeps drawing, and the error names the node and its line in the `.pgraph`.
#[test]
fn gate_maps_expression_syntax_error() {
    let Some((mut gpu, fs, s, before)) = typed("gate_expression") else {
        return;
    };
    let reg = registry(&gpu);
    let good = fs.read(PATH).unwrap();
    let bad = good
        .replace("roughness: Const(0.6)", "roughness: From(\"bad\")")
        .replace(
            "        (id: \"tint\"",
            "        (id: \"bad\", op: Expression(\"a * ;\"), in: (a: From(\"gain\"))),\n        (id: \"tint\"",
        );
    fs.modify(PATH, &bad);
    rejected_frames(&mut gpu, &s, &before);
    let errs = errors(&gpu);
    println!("  ShaderError: {}", errs[0].message);
    println!(
        "  at {:?}:{:?}:{:?}",
        errs[0].file, errs[0].line, errs[0].column
    );
    let d = reg.diagnostics();
    d.iter().for_each(|d| println!("  {}", show(d)));
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].file.as_deref(), Some(PATH));
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].node, "bad");
    assert_eq!(d[0].graph_line, Some(14), "line of the node in the .pgraph");
    // The fix (the good file again) needs no rebuild and keeps drawing.
    fs.modify(PATH, &good);
    gpu.update_n(20);
    let after = gpu.preview_capture(&s);
    assert_eq!(after, before);
    gpu.preview_end(s);
}

/// A property the Rust host does not have: `validate_user_module` reports it (code
/// `prism::binding`), and the source map turns that into the `Property` node.
#[test]
fn gate_maps_binding_error() {
    let Some((mut gpu, fs, s, before)) = typed("gate_binding") else {
        return;
    };
    let reg = registry(&gpu);
    edit(
        &fs,
        PATH,
        "op: Property(\"gain\")",
        "op: Property(\"boost\")",
    );
    rejected_frames(&mut gpu, &s, &before);
    let errs = errors(&gpu);
    for e in &errs {
        println!(
            "  ShaderError [{:?}] {}:{:?}:{:?}: {}",
            e.code,
            e.file.as_deref().unwrap_or("?"),
            e.line,
            e.column,
            e.message
        );
    }
    let d = reg.diagnostics();
    d.iter().for_each(|d| println!("  {}", show(d)));
    // Two errors: naga's, at the function (`5:1`, nothing to map), and prism's own binding
    // validation, at the exact column (`7:54`), which maps to the node.
    assert_eq!(errs.len(), 2, "{errs:#?}");
    assert_eq!(errs[0].line, Some(5));
    assert_eq!(errs[1].code.as_deref(), Some("prism::binding"));
    assert_eq!(d.len(), 1, "only the binding error maps to a node");
    assert_eq!(d[0].node, "gain");
    assert_eq!(d[0].origin, "prism::binding");
    gpu.preview_end(s);
}

/// A type error that only the WESL compiler sees: `roughness` fed with a `vec4`.
#[test]
fn gate_maps_type_error() {
    let Some((mut gpu, fs, s, before)) = typed("gate_type") else {
        return;
    };
    let reg = registry(&gpu);
    edit(
        &fs,
        PATH,
        "roughness: Const(0.6)",
        "roughness: From(\"tint\")",
    );
    rejected_frames(&mut gpu, &s, &before);
    let errs = errors(&gpu);
    println!("  ShaderError: {}", errs[0].message);
    println!(
        "  at {:?}:{:?}:{:?}",
        errs[0].file, errs[0].line, errs[0].column
    );
    let d = reg.diagnostics();
    d.iter().for_each(|d| println!("  {}", show(d)));
    assert_eq!(errs.len(), 1, "{errs:#?}");
    // naga's validation error points at `fn surface` (line 5, column 1): nothing in the source
    // map covers it, so the graph compiler's own type check has to name the node.
    assert_eq!(errs[0].line, Some(5));
    assert!(d.is_empty(), "a function-level span maps to no node: {d:?}");
    gpu.preview_end(s);
}

/// An error the graph compiler itself finds (a wire from a node that does not exist): the loader
/// fails, Bevy keeps the `Shader` it has, the gate never sees it, and the diagnostic is ours.
#[test]
fn compiler_error_keeps_the_last_good_shader() {
    let Some((mut gpu, fs, s, before)) = typed("compiler_error") else {
        return;
    };
    let reg = registry(&gpu);
    let checked = gate(&gpu).stats().checked;
    edit(
        &fs,
        PATH,
        "roughness: Const(0.6)",
        "roughness: From(\"nope\")",
    );
    let frames = gpu.preview_capture_frames(&s, 30);
    for f in &frames {
        assert_eq!(*f, before);
    }
    let d = reg.diagnostics();
    d.iter().for_each(|d| println!("  {}", show(d)));
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].origin, "graph::input");
    assert_eq!(d[0].node, "out");
    assert_eq!(d[0].port.as_deref(), Some("roughness"));
    assert_eq!(gate(&gpu).stats().checked, checked, "the gate never saw it");
    let shader = gpu
        .world()
        .resource::<AssetServer>()
        .get_handle::<Shader>(PATH)
        .expect("handle");
    let state = gpu.world().resource::<AssetServer>().load_state(&shader);
    println!("  load state of the .pgraph shader after the failed reload: {state:?}");
    gpu.preview_end(s);
}

/// The same syntax error mapping, and then recovery: a corrected edit is applied.
#[test]
fn fix_after_rejection_is_applied() {
    let Some((mut gpu, fs, s, before)) = typed("gate_recovery") else {
        return;
    };
    edit(
        &fs,
        PATH,
        "roughness: Const(0.6)",
        "roughness: From(\"tint\")",
    );
    rejected_frames(&mut gpu, &s, &before);
    let accepted = gate(&gpu).stats().accepted;
    // A valid, different graph.
    fs.modify(
        PATH,
        &fs.read(PATH)
            .unwrap()
            .replace("roughness: From(\"tint\")", "roughness: Const(0.15)"),
    );
    gpu.update_until("the gate to accept the fix", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted > accepted
    });
    let after = gpu.preview_capture(&s);
    assert_ne!(after, before, "the fixed graph draws differently");
    gpu.preview_end(s);
}

// ---------------------------------------------------------------------------
// Hot reload
// ---------------------------------------------------------------------------

/// Editing a `Const` of a graph loaded as a `Shader`: one loader run, one `Modified`, one gate
/// check, the pipelines are rebuilt once under the same cache ids (no new ones), and the pixels
/// are the hand-written twin's with the same edit (no stale pipeline).
#[test]
fn hot_const_edit_applies_once() {
    let Some((mut gpu, fs, s, before)) = typed("hot_const") else {
        return;
    };
    let reg = registry(&gpu);
    let g0 = generations(&mut gpu, PREFIX);
    println!("  pipelines before: {}", g0.len());
    let loads = reg.seen(PATH).unwrap().shader_loads;
    let checked = gate(&gpu).stats().checked;
    edit(&fs, PATH, "roughness: Const(0.6)", "roughness: Const(0.15)");
    gpu.update_until("the gate to accept", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    gpu.update_n(10);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, PREFIX);
    let seen = reg.seen(PATH).unwrap();
    let events = gpu.world().resource::<ShaderEvents>();
    println!(
        "  loader runs: Shader +{}, material {}",
        seen.shader_loads - loads,
        seen.material_loads
    );
    println!(
        "  loader runs +{}, Shader Modified {}, gate checked +{}, pipelines rebuilt {} of {}, new {}",
        seen.shader_loads - loads,
        events.count(PATH, "modified"),
        gate(&gpu).stats().checked - checked,
        rebuilt(&g0, &g1),
        g0.len(),
        added(&g0, &g1)
    );
    assert_eq!(seen.shader_loads - loads, 1);
    assert_eq!(events.count(PATH, "modified"), 1);
    assert_eq!(gate(&gpu).stats().checked - checked, 1);
    assert_eq!(
        added(&g0, &g1),
        0,
        "Bevy recompiles under the same cache id"
    );
    let report = gate(&gpu).reports().last().unwrap().clone();
    println!(
        "  gate report: {} compositions, pipelines {:?}",
        report.compositions, report.pipelines
    );
    assert_eq!(
        rebuilt(&g0, &g1),
        report.pipelines.len(),
        "every pipeline with the shader in its closure, once"
    );
    assert!(errors(&gpu).is_empty());
    assert_ne!(after, before);
    // The twin with the same edit.
    let r = gpu
        .world_mut()
        .resource_mut::<Assets<StoneRef>>()
        .add(StoneRef {
            tint: TINT,
            gain: 1.3,
        });
    gpu.preview_end(s);
    fs.modify(
        "materials/stone_ref.wesl",
        &fs.read("materials/stone_ref.wesl")
            .unwrap()
            .replace("0.6", "0.15"),
    );
    gpu.update_n(10);
    let (s2, twin) = sphere(&mut gpu, &r);
    gpu.assert_images_match("hot_const_vs_twin", &after, &twin, Tolerance::Exact);
    gpu.preview_end(s2);
}

/// Moving a node (only `at:` changes): the text is identical (`key` equal), the gate has nothing
/// to validate, but the `Shader` asset is still replaced and Bevy re-queues its pipelines.
#[test]
fn hot_move_node_rebuilds_without_a_guard() {
    let Some((mut gpu, fs, s, before)) = typed("hot_move") else {
        return;
    };
    let reg = registry(&gpu);
    let g0 = generations(&mut gpu, PREFIX);
    let key = reg.seen(PATH).unwrap().key;
    let checked = gate(&gpu).stats().checked;
    edit(&fs, PATH, "at: (300, 0)", "at: (340, 60)");
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, PREFIX);
    let seen = reg.seen(PATH).unwrap();
    let events = gpu.world().resource::<ShaderEvents>();
    println!(
        "  key equal: {}, Shader Modified {}, gate checked +{}, pipelines rebuilt {} of {}",
        seen.key == key,
        events.count(PATH, "modified"),
        gate(&gpu).stats().checked - checked,
        rebuilt(&g0, &g1),
        g0.len()
    );
    assert_eq!(seen.key, key);
    assert_eq!(gate(&gpu).stats().checked - checked, 0);
    assert_eq!(after, before);
    gpu.preview_end(s);
}

/// The same edit with the no-op guard on: the `Modified` of an unchanged text never reaches
/// the gate or the render world.
#[test]
fn hot_move_node_with_noop_guard_rebuilds_nothing() {
    GUARD.store(true, std::sync::atomic::Ordering::SeqCst);
    let made = typed("hot_move_guard");
    GUARD.store(false, std::sync::atomic::Ordering::SeqCst);
    let Some((mut gpu, fs, s, before)) = made else {
        return;
    };
    let probe = install_extract_probe(&mut gpu);
    gpu.update_n(3);
    let reg = registry(&gpu);
    let g0 = generations(&mut gpu, PREFIX);
    let n = gpu
        .world()
        .resource::<ShaderEvents>()
        .count(PATH, "modified");
    probe.0.store(0, std::sync::atomic::Ordering::SeqCst);
    edit(&fs, PATH, "at: (300, 0)", "at: (340, 60)");
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, PREFIX);
    println!(
        "  extraction saw {} Modified of the .pgraph shader",
        probe.0.load(std::sync::atomic::Ordering::SeqCst)
    );
    println!(
        "  dropped {}, pipelines rebuilt {} of {}, gate checked {}",
        reg.dropped(),
        rebuilt(&g0, &g1),
        g0.len(),
        gate(&gpu).stats().checked
    );
    let _ = n;
    assert_eq!(reg.dropped(), 1);
    assert_eq!(rebuilt(&g0, &g1), 0);
    assert_eq!(after, before);
    // A real edit afterwards still goes through the gate and rebuilds once.
    edit(&fs, PATH, "roughness: Const(0.6)", "roughness: Const(0.15)");
    gpu.update_until("the gate to accept", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    gpu.update_n(5);
    let g2 = generations(&mut gpu, PREFIX);
    println!(
        "  after a real edit: rebuilt {}, dropped {}",
        rebuilt(&g1, &g2),
        reg.dropped()
    );
    assert!(rebuilt(&g1, &g2) >= 1);
    assert_ne!(gpu.preview_capture(&s), before);
    gpu.preview_end(s);
}

/// The echo of the editor's own save, vetoed in the loader (`Err(Echo)`): no reload, no
/// `Modified`, no rebuild.
#[test]
fn echo_of_own_save_is_vetoed() {
    let Some((mut gpu, fs, s, before)) = typed("echo_veto") else {
        return;
    };
    let reg = registry(&gpu);
    let g0 = generations(&mut gpu, PREFIX);
    let moved = fs
        .read(PATH)
        .unwrap()
        .replacen("at: (300, 0)", "at: (340, 60)", 1);
    reg.expect_echo(&moved);
    let logs_before = gpu.logs().len();
    fs.modify(PATH, &moved);
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, PREFIX);
    let events = gpu.world().resource::<ShaderEvents>();
    let new_logs: Vec<_> = gpu.logs().into_iter().skip(logs_before).collect();
    println!(
        "  vetoed {}, Shader Modified {}, pipelines rebuilt {} of {}, error/warn logs: {}",
        reg.vetoed(),
        events.count(PATH, "modified"),
        rebuilt(&g0, &g1),
        g0.len(),
        new_logs.len()
    );
    for l in &new_logs {
        println!(
            "    log: {}",
            format!("{l:?}").chars().take(200).collect::<String>()
        );
    }
    let shader = gpu
        .world()
        .resource::<AssetServer>()
        .get_handle::<Shader>(PATH)
        .unwrap();
    println!(
        "  load state afterwards: {:?}",
        gpu.world().resource::<AssetServer>().load_state(&shader)
    );
    // Two: Bevy retries a failed reload as an untyped load, which picks the loader by extension,
    // that is the *material* loader, on a graph that is a typed host's shader.
    assert_eq!(reg.vetoed(), 2);
    assert_eq!(events.count(PATH, "modified"), 0);
    assert_eq!(rebuilt(&g0, &g1), 0);
    assert_eq!(after, before);
    // A later real edit still works (the failed echo did not break reloading).
    let accepted = gate(&gpu).stats().accepted;
    edit(&fs, PATH, "roughness: Const(0.6)", "roughness: Const(0.15)");
    gpu.update_until("the gate to accept", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted > accepted
    });
    let changed = gpu.preview_capture(&s);
    assert_ne!(changed, before);
    gpu.preview_end(s);
}

// ---------------------------------------------------------------------------
// The graph owns its layout (dynamic material)
// ---------------------------------------------------------------------------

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
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, DYN_PATH);
    let (s, img) = dyn_sphere(&mut gpu, &h);
    gpu.update_n(5);
    Some((gpu, fs, h, s, img))
}

/// A `Const` edit of a graph that is loaded as both asset types: both reload once.
#[test]
fn dynamic_const_edit_reloads_each_asset_once() {
    let Some((mut gpu, fs, _h, s, before)) = dynamic("dyn_const") else {
        return;
    };
    let reg = registry(&gpu);
    let g0 = generations(&mut gpu, DYN_PREFIX);
    println!("  pipelines before: {}", g0.len());
    let seen0 = reg.seen(DYN_PATH).unwrap();
    edit(
        &fs,
        DYN_PATH,
        "roughness: Const(0.6)",
        "roughness: Const(0.15)",
    );
    gpu.update_until("the gate to accept", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    gpu.update_n(10);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, DYN_PREFIX);
    let seen = reg.seen(DYN_PATH).unwrap();
    let events = gpu.world().resource::<ShaderEvents>();
    let dyn_events = gpu.world().resource::<DynEvents>();
    println!(
        "  loader runs: Shader +{}, material +{}; Shader Modified {}, material Modified {}; gate checked {}; pipelines rebuilt {} of {}, new {}",
        seen.shader_loads - seen0.shader_loads,
        seen.material_loads - seen0.material_loads,
        events.count(DYN_PATH, "modified"),
        dyn_events.0.iter().filter(|e| **e == "modified").count(),
        gate(&gpu).stats().checked,
        rebuilt(&g0, &g1),
        g0.len(),
        added(&g0, &g1)
    );
    assert_eq!(seen.shader_loads - seen0.shader_loads, 1);
    assert_eq!(seen.material_loads - seen0.material_loads, 1);
    assert_eq!(events.count(DYN_PATH, "modified"), 1);
    assert_eq!(added(&g0, &g1), 0);
    assert_ne!(after, before);
    assert!(errors(&gpu).is_empty());
    gpu.preview_end(s);
}

/// Adding a property changes the layout: a new definition, a new generated module, and a user
/// module that already reads the new name. Whatever order the two assets arrive in, the end
/// state draws; the test records how many rejections and retries it took.
#[test]
fn dynamic_layout_change_converges() {
    let Some((mut gpu, fs, h, s, before)) = dynamic("dyn_layout") else {
        return;
    };
    let reg = registry(&gpu);
    let src = fs.read(DYN_PATH).unwrap();
    let new = src
        .replace(
            "        Param(name: \"gain\"",
            "        Param(name: \"boost\", ty: F32, default: 0.5),\n        Param(name: \"gain\"",
        )
        .replace(
            "        (id: \"gain\", op: Property(\"gain\"), at: (0, 100)),",
            "        (id: \"gain\", op: Property(\"gain\"), at: (0, 100)),\n        (id: \"boost\", op: Property(\"boost\"), at: (0, 200)),\n        (id: \"mix\", op: Add, in: (a: From(\"gain\"), b: From(\"boost\")), at: (150, 150)),",
        )
        .replace("b: From(\"gain\")), at: (300, 0)", "b: From(\"mix\")), at: (300, 0)");
    assert_ne!(new, src);
    fs.modify(DYN_PATH, &new);
    gpu.update_n(60);
    let stats = gate(&gpu).stats();
    println!(
        "  gate: checked {}, accepted {}, rejected {}, retried {}",
        stats.checked, stats.accepted, stats.rejected, stats.retried
    );
    reg.diagnostics()
        .iter()
        .for_each(|d| println!("  {}", show(d)));
    let after = gpu.preview_capture(&s);
    {
        let a = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        let m = a.get(&h).unwrap();
        println!(
            "  boost = {:?}, def params = {:?}",
            m.get("boost"),
            m.def().params.iter().map(|p| &p.name).collect::<Vec<_>>()
        );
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
    println!("  final: {} errors", errors(&gpu).len());
    gpu.preview_end(s);
}

/// The echo of an own save on the dynamic route, handled like `.mat.ron`'s: the loader records
/// the text in `LoadLog`, the editor's save puts its hash in `SavedHashes`, and
/// `MatHotReloadPlugin` gives the material its pre-reload value back. The Shader side is the
/// no-op guard.
#[test]
fn dynamic_echo_keeps_runtime_values() {
    GUARD.store(true, std::sync::atomic::Ordering::SeqCst);
    let made = dynamic("dyn_echo");
    GUARD.store(false, std::sync::atomic::Ordering::SeqCst);
    let Some((mut gpu, fs, h, s, before)) = made else {
        return;
    };
    gpu.update_n(3);
    let reg = registry(&gpu);
    {
        let mut a = gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        a.get_mut(&h).unwrap().set("gain", 2.5f32).unwrap();
    }
    gpu.update_n(3);
    let tuned = gpu.preview_capture(&s);
    assert_ne!(tuned, before);
    let g0 = generations(&mut gpu, DYN_PREFIX);
    // The editor saves: the file text and its hash.
    let moved = fs
        .read(DYN_PATH)
        .unwrap()
        .replacen("at: (300, 0)", "at: (340, 60)", 1);
    gpu.world_mut()
        .resource_mut::<prism_asset::save::SavedHashes>()
        .0
        .insert(DYN_PATH.into(), prism_asset::save::text_hash(&moved));
    gpu.update_n(1); // `First` snapshots the saved materials
    fs.modify(DYN_PATH, &moved);
    gpu.update_n(30);
    let after = gpu.preview_capture(&s);
    let g1 = generations(&mut gpu, DYN_PREFIX);
    let stats = *gpu.world().resource::<prism_asset::HotReloadStats>();
    println!(
        "  own saves ignored {}, Shader events dropped {}, pipelines rebuilt {} of {}",
        stats.own_saves_ignored,
        reg.dropped(),
        rebuilt(&g0, &g1),
        g0.len()
    );
    assert_eq!(stats.own_saves_ignored, 1);
    assert_eq!(rebuilt(&g0, &g1), 0);
    assert_eq!(after, tuned, "the runtime value survived the echo");
    // An external edit of the same kind resets the material to the file's defaults.
    edit(&fs, DYN_PATH, "at: (340, 60)", "at: (300, 0)");
    gpu.update_n(30);
    let reset = gpu.preview_capture(&s);
    println!(
        "  an unannounced edit resets the runtime value to the file's default: {}",
        reset == before
    );
    assert_eq!(reset, before);
    gpu.preview_end(s);
}
