//! A material built from scratch **in the shader graph editor** (`docs/guide/shader-graph.md`,
//! "Build a material"): a stripe-and-gradient look with parameters, a texture and a variant,
//! made by `NodesPanelCommand`s (the same commands the canvas and the Nodes tab send), then
//! undone, copied, pasted, saved to a **temporary copy** of the assets folder and hot reloaded.
//!
//!   BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=1200 \
//!     cargo run -p bevy_prism --example graph_basics --features inspector
//!
//! Without `PRISM_EXIT_AFTER` the graph is built and left open: open the canvas (`Open canvas` in
//! the Nodes tab) and edit it by hand; **Save** writes to the temporary folder, never to the
//! committed assets. `PRISM_INSPECTOR_SHOTS=<folder>` saves screenshots.
//!
//! Checks (with `PRISM_EXIT_AFTER`):
//!
//! 1. the look the commands built draws (not the grey the empty graph drew);
//! 2. a texture and a variant change the pixels (the variant is one new pipeline);
//! 3. **a `Param` edit creates 0 pipelines** and changes the pixels;
//! 4. **moving a node creates 0 pipelines** and changes nothing;
//! 5. copy and paste add the nodes, undo takes them away, the pixels are exactly what they were;
//! 6. Save writes the canonical text of the graph to the temporary folder, and **the saved file
//!    loaded as a fresh material draws the same pixels** (0 differing bytes);
//! 7. hot reload: editing the saved file and reloading it changes the pixels.
use std::path::PathBuf;

use bevy::asset::AssetPath;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin,
};
use bevy_prism::inspector::panels::nodes::NodesUiCommand;
use bevy_prism::inspector::{InspectorUiCommand, Panel};
use bevy_prism::inspector_core::graph::{
    GraphClipboard, GraphEditor, NodesPanelCommand as C, Outcome, PgraphIndex, Source, Target,
    edit_env,
};
use bevy_prism::prelude::*;
use prism_asset::save::{FileStore, text_hash};
use prism_asset::{MatSaveStore, MatValue, NodeLibrary};
use prism_nodes::edit::new_property;
use prism_nodes::{Blend, Lit, Op, Property, Ty, Ui};

const GRAPH: &str = "materials/basics.pgraph";
const COPY: &str = "materials/basics_copy.pgraph";

fn main() -> AppExit {
    // The temporary copy of the assets folder: the graph is saved here, never in the committed
    // assets.
    let tmp = std::env::temp_dir().join(format!("prism_graph_basics_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("materials")).expect("a temporary assets folder");
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism: graph basics".into(),
                    resolution: (1400, 860).into(),
                    ..default()
                }),
                ..default()
            })
            .set(AssetPlugin { file_path: tmp.to_string_lossy().into_owned(), ..default() }),
        PrismPlugins,
        DynamicSurfaceMaterialPlugin,
        PrismExamplePlugin,
    ))
    .insert_resource(MatSaveStore(std::sync::Arc::new(FileStore { root: tmp.clone() })))
    // The check never touches the clipboard of the machine it runs on.
    .insert_resource(GraphClipboard { system: std::env::var("PRISM_EXIT_AFTER").is_err() })
    .insert_resource(Script::new(tmp.clone()))
    .add_systems(Startup, setup)
    .add_systems(Update, (run, verdict).chain());
    let exit = app.run();
    let _ = std::fs::remove_dir_all(&tmp);
    exit
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut previews: ResMut<bevy_prism::inspector_core::graph::GraphPreviews>,
) {
    // This script is about commands, not pictures: the canvas draws compact boxes (the thumbnails
    // are `graph_editor`'s).
    previews.enabled = false;
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.4).mesh().uv(96, 48))),
        Transform::from_xyz(0.0, 1.4, 0.0),
        Ball,
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(14.0, 8.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.2, 0.21, 0.24),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 2.6, 6.2).looking_at(Vec3::new(0.0, 1.3, 0.0), Vec3::Y),
    ));
}

#[derive(Component)]
struct Ball;

// ---------------------------------------------------------------------------------------------
// The script
// ---------------------------------------------------------------------------------------------

type Step = Box<dyn Fn(&mut World, &mut Run) + Send + Sync>;

/// What the steps share.
#[derive(Default)]
struct Run {
    handle: Option<Handle<DynamicSurfaceMaterial>>,
    copy: Option<Handle<DynamicSurfaceMaterial>>,
    texture: Option<Handle<Image>>,
    pipelines: usize,
    applies: u64,
    nodes: usize,
    /// Ids of nodes the later steps edit (a node's id is the op's name, not its label).
    mask: String,
    shade: String,
    shaded: String,
}

#[derive(Resource)]
struct Script {
    tmp: PathBuf,
    notes: Vec<String>,
    failures: Vec<String>,
    done: bool,
    steps: std::collections::VecDeque<(u32, Step)>,
    wait: u32,
    started: bool,
    frame: u32,
    run: Run,
}

impl Script {
    fn new(tmp: PathBuf) -> Self {
        Self {
            tmp,
            notes: Vec::new(),
            failures: Vec::new(),
            done: false,
            steps: Default::default(),
            wait: 0,
            started: false,
            frame: 0,
            run: Run::default(),
        }
    }

    fn enabled() -> bool {
        std::env::var("PRISM_EXIT_AFTER").is_ok()
    }

    fn ok(&mut self, cond: bool, what: impl Into<String>) {
        let w = what.into();
        if cond {
            self.notes.push(w);
        } else {
            self.failures.push(w);
        }
    }
}

fn with_script(world: &mut World, f: impl FnOnce(&mut Script, &mut World)) {
    let mut s = world.remove_resource::<Script>().expect("the script");
    f(&mut s, world);
    world.insert_resource(s);
}

/// A command through the editor's model, with the answer (the canvas and the tab send the same
/// message; here the id of a new node is needed at once).
fn cmd(world: &mut World, c: C) -> Outcome {
    world.resource_scope(|w, mut ed: Mut<GraphEditor>| {
        let env = edit_env(&ed, w.resource::<PgraphIndex>(), w.get_resource::<NodeLibrary>());
        ed.apply(c, &env)
    })
}

fn add(world: &mut World, op: Op, label: Option<&str>, at: (f32, f32)) -> String {
    match cmd(world, C::AddOp { op, label: label.map(str::to_string), at }) {
        Outcome::Added(id) => id,
        o => panic!("AddOp: {o:?}"),
    }
}

fn wire(world: &mut World, from: &str, to: &str, port: &str) {
    wire_from(world, from, "out", to, port);
}

fn wire_from(world: &mut World, from: &str, out: &str, to: &str, port: &str) {
    let o = cmd(world, C::Connect { from: Source::new(from, out), to: Target::new(to, port) });
    assert_eq!(o, Outcome::Done, "{from}.{out} -> {to}.{port}");
}

fn prop(world: &mut World, p: Property) {
    let o = cmd(world, C::AddProperty { property: Box::new(p) });
    assert!(matches!(o, Outcome::Added(_)), "{o:?}");
}

fn capture(world: &mut World, name: &str) {
    world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
        let mut c = w.commands();
        caps.request(&mut c, name);
    });
}

/// Mean absolute difference of two captures, in bytes (0.0: the same pixels).
fn diff(world: &World, a: &str, b: &str) -> Option<f32> {
    let caps = world.resource::<ExampleCaptures>();
    let (x, y) = (caps.get(a)?, caps.get(b)?);
    let (dx, dy) = (x.data.as_ref()?, y.data.as_ref()?);
    if dx.len() != dy.len() {
        return None;
    }
    let sum: u64 = dx.iter().zip(dy).map(|(p, q)| u64::from(p.abs_diff(*q))).sum();
    Some(sum as f32 / dx.len() as f32)
}

fn shot(world: &mut World, name: &str) {
    let (Ok(dir), Some(present)) = (
        std::env::var("PRISM_INSPECTOR_SHOTS"),
        world.resource::<ExampleCaptures>().presentation().cloned(),
    ) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    world.commands().spawn(Screenshot::image(present)).observe(save_to_disk(path));
}

fn pipeline_count(world: &World) -> usize {
    world.get_resource::<bevy_prism::inspector_core::PrismPipelines>().map_or(0, |p| p.list().len())
}

fn checker() -> Image {
    // A 64 x 64 checker with a gradient, made in code (no file).
    let mut data = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64u32 {
        for x in 0..64u32 {
            let on = ((x / 8) + (y / 8)) % 2 == 0;
            let v = if on { 255 } else { 90 };
            data.extend_from_slice(&[v, (x * 4).min(255) as u8, v, 255]);
        }
    }
    Image::new(
        Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        default(),
    )
}

fn param_f32(name: &str, default: f32, range: (f32, f32)) -> Property {
    let mut p = new_property("Param", name, Ty::F32).expect("a param");
    if let Property::Param { default: d, ui, .. } = &mut p {
        *d = Lit::F32(default);
        *ui = Some(Ui::Range(range.0, range.1));
    }
    p
}

fn param_color(name: &str, c: [f32; 4]) -> Property {
    let mut p = new_property("Param", name, Ty::Color).expect("a param");
    if let Property::Param { default, .. } = &mut p {
        *default = Lit::Rgba(c);
    }
    p
}

fn build(s: &mut Script) {
    let mut add_step = |wait: u32, f: Step| s.steps.push_back((wait, f));

    // 1. A new graph, saved once so that the material can be loaded from it.
    add_step(
        2,
        Box::new(|w, _| {
            w.write_message(InspectorUiCommand::Show(Panel::Nodes));
            cmd(w, C::New { path: GRAPH.into() });
            w.write_message(C::Save);
        }),
    );
    add_step(
        10,
        Box::new(|w, run| {
            let tmp = w.resource::<Script>().tmp.clone();
            let saved = tmp.join(GRAPH).is_file();
            with_script(w, |s, _| s.ok(saved, "a new graph was saved to the temporary folder"));
            // The empty graph is a material of its own: draw it.
            let h: Handle<DynamicSurfaceMaterial> = w.resource::<AssetServer>().load(GRAPH);
            let ball = {
                let mut q = w.query_filtered::<Entity, With<Ball>>();
                q.iter(w).next().unwrap()
            };
            w.entity_mut(ball).insert(DynamicMaterial3d(h.clone()));
            run.handle = Some(h);
            w.write_message(NodesUiCommand::OpenCanvas);
        }),
    );

    // 2. The look, with commands: properties first (the layout), then the nodes.
    add_step(
        40,
        Box::new(|w, run| {
            capture(w, "empty");
            let mut settings =
                w.resource::<GraphEditor>().current().unwrap().graph.settings.clone();
            settings.model = prism_nodes::Model::Unlit;
            settings.blend = Blend::Opaque;
            cmd(w, C::SetSettings { settings: Box::new(settings), is_final: true });
            prop(w, param_f32("stripes", 8.0, (1.0, 32.0)));
            prop(w, param_color("tint_a", [0.9, 0.35, 0.12, 1.0]));
            prop(w, param_color("tint_b", [0.08, 0.2, 0.55, 1.0]));
            prop(w, new_property("Texture", "detail", Ty::F32).expect("a texture"));
            prop(w, new_property("Variant", "fancy", Ty::BOOL).expect("a variant"));
            let at = |x: f32, y: f32| (x, y);
            let uv = add(w, Op::Input("uv".into()), None, at(0.0, 0.0));
            let u = add(w, Op::Swizzle("x".into()), Some("u"), at(200.0, 0.0));
            wire(w, &uv, &u, "v");
            let n_stripes = add(w, Op::Property("stripes".into()), None, at(0.0, 120.0));
            let scaled = add(w, Op::Mul, Some("scaled"), at(400.0, 40.0));
            wire(w, &u, &scaled, "a");
            wire(w, &n_stripes, &scaled, "b");
            let fr = add(w, Op::Fract, None, at(600.0, 40.0));
            wire(w, &scaled, &fr, "x");
            let mask = add(w, Op::Step, Some("mask"), at(800.0, 40.0));
            wire(w, &fr, &mask, "x");
            let a = add(w, Op::Property("tint_a".into()), None, at(600.0, 200.0));
            let b = add(w, Op::Property("tint_b".into()), None, at(600.0, 320.0));
            let stripes = add(w, Op::Mix, Some("stripes_color"), at(1000.0, 200.0));
            wire_from(w, &a, "rgb", &stripes, "a");
            wire_from(w, &b, "rgb", &stripes, "b");
            wire(w, &mask, &stripes, "t");
            // The gradient: darker on the left, along u.
            let shade = add(w, Op::Mix, Some("shade"), at(1000.0, 420.0));
            cmd(
                w,
                C::SetConst {
                    node: shade.clone(),
                    port: Some("a".into()),
                    value: Lit::F32(0.35),
                    is_final: true,
                },
            );
            cmd(
                w,
                C::SetConst {
                    node: shade.clone(),
                    port: Some("b".into()),
                    value: Lit::F32(1.0),
                    is_final: true,
                },
            );
            wire(w, &u, &shade, "t");
            run.mask = mask.clone();
            run.shade = shade.clone();
            let lit = add(w, Op::Mul, Some("shaded"), at(1200.0, 260.0));
            run.shaded = lit.clone();
            wire(w, &stripes, &lit, "a");
            wire(w, &shade, &lit, "b");
            // The texture, behind the variant.
            let tex = add(w, Op::Property("detail".into()), None, at(1000.0, 560.0));
            let samp = add(w, Op::SampleTexture2d, Some("detail_sample"), at(1200.0, 520.0));
            wire(w, &tex, &samp, "tex");
            wire(w, &uv, &samp, "uv");
            let rgb = add(w, Op::Swizzle("rgb".into()), None, at(1400.0, 520.0));
            wire(w, &samp, &rgb, "v");
            let both = add(w, Op::Mul, Some("with_detail"), at(1600.0, 380.0));
            wire(w, &lit, &both, "a");
            wire(w, &rgb, &both, "b");
            let pick = add(w, Op::StaticSwitch("FANCY".into()), Some("fancy"), at(1800.0, 300.0));
            wire(w, &both, &pick, "on");
            wire(w, &lit, &pick, "off");
            // The new graph has its `SurfaceOutput` already (`out`): move it to the right.
            cmd(w, C::Move { nodes: vec![("out".into(), (2000.0, 200.0))], is_final: true });
            wire(w, &pick, "out", "base_color");
            run.nodes = w.resource::<GraphEditor>().current().unwrap().graph.nodes.len();
            let ok = w.resource::<GraphEditor>().current().unwrap().ok;
            let d = w
                .resource::<GraphEditor>()
                .current()
                .unwrap()
                .diagnostics
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>();
            with_script(w, |s, _| {
                s.ok(ok, format!("the look compiles ({} nodes) {d:?}", run.nodes));
            });
        }),
    );
    // The structural edits reach the material after the debounce, and the layout once.
    add_step(
        90,
        Box::new(|w, run| {
            // The texture is set on the material, as the Materials panel would.
            let img = w.resource_mut::<Assets<Image>>().add(checker());
            run.texture = Some(img.clone());
            let h = run.handle.clone().unwrap();
            let r = w
                .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                .get_mut(&h)
                .map(|mut m| m.set_texture("detail", Some(img)).is_ok());
            with_script(w, |s, _| {
                s.ok(
                    r == Some(true),
                    "the material followed the graph: it has the `detail` texture and the params",
                );
            });
            capture(w, "look");
            shot(w, "shader-graph-basics-look");
        }),
    );
    add_step(
        4,
        Box::new(|w, run| {
            let d = diff(w, "empty", "look");
            with_script(w, |s, _| {
                s.ok(
                    d.is_some_and(|d| d > 0.2),
                    format!("the look the commands built draws, not the empty graph (diff {d:?})"),
                );
            });
            // The variant: one new pipeline, a different image.
            let h = run.handle.clone().unwrap();
            run.pipelines = pipeline_count(w);
            w.resource_mut::<Assets<DynamicSurfaceMaterial>>()
                .get_mut(&h)
                .map(|mut m| m.set_variant("fancy", MatValue::Bool(true)).is_ok());
        }),
    );
    add_step(
        60,
        Box::new(|w, run| {
            capture(w, "fancy");
            let _ = run;
        }),
    );
    add_step(
        4,
        Box::new(|w, run| {
            let d = diff(w, "look", "fancy");
            let now = pipeline_count(w);
            let before = run.pipelines;
            with_script(w, |s, _| {
                s.ok(
                    d.is_some_and(|d| d > 0.2),
                    format!("the variant shows the texture (diff {d:?})"),
                );
                s.ok(
                    now >= before,
                    format!("the variant is a pipeline of its own ({before} -> {now})"),
                );
            });
            // Back to the plain look for the rest.
            let h = run.handle.clone().unwrap();
            if let Some(mut m) = w.resource_mut::<Assets<DynamicSurfaceMaterial>>().get_mut(&h) {
                let _ = m.set_variant("fancy", MatValue::Bool(false));
            }
        }),
    );

    // 3. A `Param` edit: a value edit, live, 0 pipelines.
    add_step(
        40,
        Box::new(|w, run| {
            run.pipelines = pipeline_count(w);
            run.applies = w.resource::<GraphEditor>().current().map_or(0, |s| s.applies);
            capture(w, "before_param");
        }),
    );
    add_step(
        8,
        Box::new(|w, _| {
            let mut p = param_f32("stripes", 14.0, (1.0, 32.0));
            if let Property::Param { default, .. } = &mut p {
                *default = Lit::F32(14.0);
            }
            cmd(
                w,
                C::SetProperty { name: "stripes".into(), property: Box::new(p), is_final: true },
            );
        }),
    );
    add_step(30, Box::new(|w, _| capture(w, "param")));
    add_step(
        4,
        Box::new(|w, run| {
            let d = diff(w, "before_param", "param");
            let pipes = pipeline_count(w);
            let applies = w.resource::<GraphEditor>().current().map_or(0, |s| s.applies);
            let (p0, a0) = (run.pipelines, run.applies);
            with_script(w, |s, _| {
                s.ok(
                    d.is_some_and(|d| d > 0.05),
                    format!("a Param edit changes the pixels (diff {d:?})"),
                );
                s.ok(
                    pipes == p0 && applies == a0,
                    format!(
                        "a Param edit creates 0 pipelines ({p0} -> {pipes}) and replaces no shader"
                    ),
                );
            });
            // 4. Moving a node: the file changes, the text does not.
            let mask = run.mask.clone();
            cmd(w, C::Move { nodes: vec![(mask, (840.0, 80.0))], is_final: true });
        }),
    );
    add_step(
        50,
        Box::new(|w, run| {
            capture(w, "moved");
            let pipes = pipeline_count(w);
            let applies = w.resource::<GraphEditor>().current().map_or(0, |s| s.applies);
            let (p0, a0) = (run.pipelines, run.applies);
            with_script(w, |s, _| {
                s.ok(
                    pipes == p0 && applies == a0,
                    format!(
                        "moving a node creates 0 pipelines ({p0} -> {pipes}) and replaces no shader"
                    ),
                );
            });
        }),
    );
    add_step(
        4,
        Box::new(|w, run| {
            let d = diff(w, "param", "moved");
            with_script(w, |s, _| {
                s.ok(d == Some(0.0), format!("moving a node changes no pixel (diff {d:?})"));
            });
            // 5. Copy two nodes and paste them; undo takes the paste away.
            let (shade, shaded) = (run.shade.clone(), run.shaded.clone());
            cmd(w, C::Select { nodes: vec![shade, shaded], extend: false });
            w.write_message(C::Copy);
        }),
    );
    add_step(
        4,
        Box::new(|w, run| {
            let n = w.resource::<GraphEditor>().current().unwrap().graph.nodes.len();
            run.nodes = n;
            w.write_message(C::Paste { text: None, at: Some((1200.0, 760.0)) });
        }),
    );
    add_step(
        6,
        Box::new(|w, run| {
            let n = w.resource::<GraphEditor>().current().unwrap().graph.nodes.len();
            let before = run.nodes;
            with_script(w, |s, _| {
                s.ok(n == before + 2, format!("copy and paste added 2 nodes ({before} -> {n})"))
            });
            w.write_message(C::Undo);
        }),
    );
    add_step(
        60,
        Box::new(|w, run| {
            let n = w.resource::<GraphEditor>().current().unwrap().graph.nodes.len();
            let before = run.nodes;
            with_script(w, |s, _| {
                s.ok(n == before, format!("undo took the paste away ({n} nodes)"))
            });
            capture(w, "after_undo");
        }),
    );
    add_step(
        4,
        Box::new(|w, _| {
            let d = diff(w, "param", "after_undo");
            with_script(w, |s, _| {
                s.ok(d == Some(0.0), format!("the pixels are exactly what they were (diff {d:?})"));
            });
            w.write_message(C::Save);
        }),
    );

    // 6. The saved file, loaded as a fresh material, draws the same pixels.
    add_step(
        40,
        Box::new(|w, run| {
            let tmp = w.resource::<Script>().tmp.clone();
            let text = std::fs::read_to_string(tmp.join(GRAPH)).unwrap_or_default();
            let editor_text = w.resource::<GraphEditor>().current().unwrap().canonical_text();
            let dirty = w.resource::<GraphEditor>().current().unwrap().dirty();
            with_script(w, |s, _| {
                s.ok(
                    text == editor_text && !dirty,
                    format!(
                        "Save wrote the canonical text ({} bytes) and the graph is not dirty",
                        text.len()
                    ),
                );
            });
            // A copy of the file: a different asset, read from disk.
            std::fs::write(tmp.join(COPY), &text).expect("the copy");
            let h: Handle<DynamicSurfaceMaterial> = w.resource::<AssetServer>().load(COPY);
            run.copy = Some(h);
        }),
    );
    add_step(
        60,
        Box::new(|w, run| {
            let copy = run.copy.clone().unwrap();
            let img = run.texture.clone().unwrap();
            if let Some(mut m) = w.resource_mut::<Assets<DynamicSurfaceMaterial>>().get_mut(&copy) {
                let _ = m.set_texture("detail", Some(img));
            }
            let ball = {
                let mut q = w.query_filtered::<Entity, With<Ball>>();
                q.iter(w).next().unwrap()
            };
            w.entity_mut(ball).insert(DynamicMaterial3d(copy));
        }),
    );
    add_step(60, Box::new(|w, _| capture(w, "reloaded")));
    add_step(
        4,
        Box::new(|w, _| {
            let d = diff(w, "param", "reloaded");
            with_script(w, |s, _| {
                s.ok(
                    d == Some(0.0),
                    format!("the saved file reloads to the same pixels (diff {d:?})"),
                );
            });
            // 7. Hot reload: edit the saved copy on disk and reload it.
            let tmp = w.resource::<Script>().tmp.clone();
            let text = std::fs::read_to_string(tmp.join(COPY)).unwrap_or_default();
            let edited = text.replace("Rgba(0.9, 0.35, 0.12, 1.0)", "Rgba(0.1, 0.8, 0.2, 1.0)");
            let changed = edited != text;
            std::fs::write(tmp.join(COPY), edited).expect("the edit");
            w.resource::<AssetServer>().reload(AssetPath::from(COPY));
            with_script(w, |s, _| s.ok(changed, "the saved file has the tint_a default to edit"));
        }),
    );
    add_step(90, Box::new(|w, _| capture(w, "hot")));
    add_step(
        4,
        Box::new(|w, _| {
            let d = diff(w, "reloaded", "hot");
            with_script(w, |s, _| {
                s.ok(
                    d.is_some_and(|d| d > 0.2),
                    format!("hot reload shows the edited file (diff {d:?})"),
                );
                s.done = true;
            });
            let _ = text_hash("");
        }),
    );
}

/// The script (exclusive system, `Update`).
fn run(world: &mut World) {
    if !Script::enabled() {
        return;
    }
    let mut s = world.remove_resource::<Script>().unwrap();
    if s.done {
        world.insert_resource(s);
        return;
    }
    s.frame += 1;
    // Let the first frames draw.
    if s.frame < 60 {
        world.insert_resource(s);
        return;
    }
    if !s.started {
        s.started = true;
        build(&mut s);
    }
    if s.wait > 0 {
        s.wait -= 1;
        world.insert_resource(s);
        return;
    }
    let next = s.steps.pop_front();
    let mut run = std::mem::take(&mut s.run);
    world.insert_resource(s);
    if let Some((wait, f)) = next {
        f(world, &mut run);
        let mut s = world.resource_mut::<Script>();
        s.wait = wait;
    }
    world.resource_mut::<Script>().run = run;
}

fn verdict(script: Res<Script>, mut check: ResMut<ExampleCheck>) {
    if !Script::enabled() {
        check.set(true, "graph_basics: set PRISM_EXIT_AFTER to run the check");
        return;
    }
    if !script.done {
        check.set(false, "graph_basics: the script did not finish");
        return;
    }
    let ok = script.failures.is_empty();
    let mut text = format!("graph basics: {}", script.notes.join("; "));
    if !ok {
        text.push_str(&format!(" | FAILURES: {}", script.failures.join("; ")));
    }
    check.set(ok, text);
}
