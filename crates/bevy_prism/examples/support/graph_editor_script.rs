//! The script of the `graph_editor` example: with `--features inspector` and
//! `PRISM_INSPECTOR_CHECK=1` it drives the shader graph editor through the widgets' real events
//! and checks **by pixels** that the material changes:
//!
//! 1. the Nodes tab lists the `.pgraph`, and opening it shows its properties;
//! 2. the canvas overlay opens on the graph (a grey sphere);
//! 3. `Tab` over empty canvas opens the palette (a right click opens the context menu, whose first
//!    entry is "Add node..."), `color` + `Enter` adds a Color node;
//! 4. its value is set (the node's controls are G6's: a command here);
//! 5. a wire dragged from its output to empty canvas opens the palette filtered by the type;
//!    `mul` + `Enter` adds a Mul node connected to it;
//! 6. a wire dragged from the Mul to `base_color` replaces the one from the property: the
//!    material turns red (the shader was rebuilt from the edited graph);
//! 7. five Cmd+Z bring the grey sphere back, **exactly**; five Cmd+Shift+Z the red one;
//! 8. a texture-effect chain on a real texture, with a thumbnail on every node, the eye of a
//!    node, the size button, "Preview this node" on the material sphere and the global switch;
//! 9. `Esc` closes the overlay.
//!
//! `PRISM_INSPECTOR_SHOTS=<folder>` saves a PNG of the window at the interesting steps.

use std::collections::VecDeque;
use std::time::Duration;

use bevy::camera::NormalizedRenderTarget;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::picking::backend::HitData;
use bevy::picking::events::{
    Pointer, PointerClick, PointerDrag, PointerDragEnd, PointerDragStart, PointerPress,
};
use bevy::picking::pointer::{Location, PointerButton, PointerId};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::text::EditableText;
use bevy::ui_widgets::ValueChange;
use bevy_prism::example::{ExampleCaptureCamera, ExampleCaptures, mean_color, world_to_capture};
use bevy_prism::inspector::panels::nodes::{NodesUi, NodesUiCommand};
use bevy_prism::inspector::widgets::node_canvas::controls::NodeControl;
use bevy_prism::inspector::widgets::node_canvas::geom;
use bevy_prism::inspector::widgets::{NodeCanvas, Palette};
use bevy_prism::inspector::{InspectorUiCommand, Panel};
use bevy_prism::inspector_core::graph::{
    ControlTarget, GraphEditor, GraphPreviews, NodesPanelCommand, PgraphIndex, PreviewCommand,
    ThumbSize, problems,
};
use prism_nodes::{Lit, Wire};

pub const GRAPH: &str = "materials/graph_editor.pgraph";
/// The texture-effect chain of the thumbnails, and the instance that gives it a texture.
pub const CHAIN: &str = "materials/graph_preview/texture_chain.pgraph";
pub const CHAIN_MATERIAL: &str = "materials/graph_preview/texture_chain.mat.ron";
/// The acceptance graph (G9), the instance that gives it textures, and a light graph.
pub const ROCK: &str = "materials/rock_graph.pgraph";
pub const ROCK_MATERIAL: &str = "materials/graph_preview/rock_graph.mat.ron";
pub const LIGHT_GRAPH: &str = "materials/graph_lights/lights/rim_standard.pgraph";

type Step = Box<dyn Fn(&mut World) + Send + Sync>;

/// The script's result and its program.
#[derive(Resource, Default)]
pub struct EditorScript {
    pub enabled: bool,
    pub notes: Vec<String>,
    pub failures: Vec<String>,
    pub done: bool,
    steps: VecDeque<(u32, Step)>,
    wait: u32,
    started: bool,
    frame: u32,
}

impl EditorScript {
    pub fn from_env() -> Self {
        Self {
            enabled: std::env::var("PRISM_INSPECTOR_CHECK").is_ok_and(|v| v == "1")
                || tour().is_some(),
            ..default()
        }
    }

    fn ok(&mut self, cond: bool, what: impl Into<String>) {
        let w = what.into();
        if cond {
            self.notes.push(w);
        } else {
            self.failures.push(w);
        }
    }

    /// `(passed, text)` for the `ExampleCheck`.
    pub fn verdict(&self) -> (bool, String) {
        if !self.done {
            return (false, "inspector script did not finish".into());
        }
        let ok = self.failures.is_empty();
        let mut s = format!("graph editor: {}", self.notes.join("; "));
        if !ok {
            s.push_str(&format!(" | FAILURES: {}", self.failures.join("; ")));
        }
        (ok, s)
    }
}

fn pointer(pos: Vec2) -> Pointer {
    Pointer::new(
        PointerId::Mouse,
        Location { target: NormalizedRenderTarget::None { width: 1, height: 1 }, position: pos },
    )
}

fn viewport(world: &World) -> Option<Entity> {
    world.resource::<NodesUi>().overlay.map(|o| o.canvas.viewport)
}

fn canvas(world: &World) -> &NodeCanvas {
    world.get::<NodeCanvas>(viewport(world).expect("the overlay is built")).expect("a canvas")
}

fn hit(world: &World, pos: Vec2) -> HitData {
    let size = canvas(world).size;
    HitData::new(
        viewport(world).unwrap(),
        0.0,
        Some((pos / size - Vec2::splat(0.5)).extend(0.0)),
        None,
    )
}

fn press(world: &mut World, pos: Vec2, button: PointerButton) {
    let (entity, h) = (viewport(world).unwrap(), hit(world, pos));
    world.trigger(PointerPress { entity, pointer: pointer(pos), button, hit: h, count: 1 });
}

fn click(world: &mut World, pos: Vec2, button: PointerButton, after_drag: bool) {
    let (entity, h) = (viewport(world).unwrap(), hit(world, pos));
    world.trigger(PointerClick {
        entity,
        pointer: pointer(pos),
        button,
        hit: h,
        duration: Duration::from_millis(if after_drag { 300 } else { 60 }),
        count: 1,
    });
}

/// A tap of `Tab` with the pointer at `pos`: opens the palette there.
fn tab_at(world: &mut World, pos: Vec2) {
    let v = viewport(world).unwrap();
    if let Some(mut c) = world.get_mut::<NodeCanvas>(v) {
        c.pointer = pos;
    }
    key(world, KeyCode::Tab, Key::Tab, ButtonState::Pressed);
    key(world, KeyCode::Tab, Key::Tab, ButtonState::Released);
}

/// Press at `from`, drag to `to`, release: what the mouse does.
fn drag(world: &mut World, from: Vec2, to: Vec2) {
    let button = PointerButton::Primary;
    let (entity, h) = (viewport(world).unwrap(), hit(world, from));
    press(world, from, button);
    world.trigger(PointerDragStart { entity, pointer: pointer(from), button, hit: h });
    let total = to - from;
    let mut last = Vec2::ZERO;
    for k in 1..=4 {
        let d = total * (k as f32 / 4.0);
        world.trigger(PointerDrag {
            entity,
            pointer: pointer(from + d),
            button,
            distance: d,
            delta: d - last,
        });
        last = d;
    }
    world.trigger(PointerDragEnd { entity, pointer: pointer(to), button, distance: total });
    click(world, to, button, true);
}

fn key(world: &mut World, code: KeyCode, logical: Key, state: ButtonState) {
    let window = {
        let mut q = world.query_filtered::<Entity, With<Window>>();
        q.iter(world).next().unwrap_or(Entity::PLACEHOLDER)
    };
    world.write_message(KeyboardInput {
        key_code: code,
        logical_key: logical,
        state,
        text: None,
        repeat: false,
        window,
    });
}

/// Cmd + Z (or Cmd + Shift + Z): the modifiers are held across frames, as a keyboard does.
fn undo_keys(world: &mut World, shift: bool) {
    key(world, KeyCode::SuperLeft, Key::Super, ButtonState::Pressed);
    if shift {
        key(world, KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed);
    }
}

fn release_modifiers(world: &mut World) {
    key(world, KeyCode::ShiftLeft, Key::Shift, ButtonState::Released);
    key(world, KeyCode::SuperLeft, Key::Super, ButtonState::Released);
}

fn tap(world: &mut World, code: KeyCode, logical: Key) {
    key(world, code, logical.clone(), ButtonState::Pressed);
    key(world, code, logical, ButtonState::Released);
}

fn type_in_palette(world: &mut World, s: &str) {
    let input = {
        let mut q = world.query::<&Palette>();
        q.iter(world).next().map(|p| p.input)
    };
    if let Some(input) = input
        && let Some(mut t) = world.get_mut::<EditableText>(input)
    {
        t.editor_mut().set_text(s);
    }
}

// ---- the real pointer (session U6) -------------------------------------------------------------

/// The canvas's top left corner in UI px.
fn canvas_origin(world: &World) -> Vec2 {
    let v = viewport(world).expect("the overlay is built");
    let (c, t) = (
        world.get::<bevy::ui::ComputedNode>(v).expect("a computed node"),
        world.get::<bevy::ui::UiGlobalTransform>(v).expect("a transform"),
    );
    t.affine().translation * c.inverse_scale_factor() - c.size() * c.inverse_scale_factor() * 0.5
}

/// A canvas view point (view px) as the real pointer's UI position.
fn on_screen(world: &World, view: Vec2) -> Vec2 {
    canvas_origin(world) + view
}

fn real(world: &mut World, ui: Vec2, action: bevy::picking::pointer::PointerAction) {
    use bevy::camera::RenderTarget;
    use bevy::picking::pointer::PointerInput;
    let window =
        world.query_filtered::<Entity, With<bevy::window::PrimaryWindow>>().single(world).ok();
    let target = {
        let mut q = world.query_filtered::<&RenderTarget, With<bevy::ui::IsDefaultUiCamera>>();
        q.iter(world).next().and_then(|t| t.normalize(window))
    };
    let Some(target) = target else { return };
    let scale = world.get_resource::<UiScale>().map_or(1.0, |s| s.0);
    let location = Location { target, position: ui * scale };
    world.write_message(PointerInput::new(PointerId::Mouse, location, action));
}

/// Where the real pointer is, to give a move its delta.
#[derive(Resource)]
struct RealAt(Vec2);

/// Where the last drag began.
#[derive(Resource)]
struct DragStart(Vec2);

fn real_move(world: &mut World, to: Vec2) {
    let from = world.get_resource::<RealAt>().map_or(to - Vec2::ONE, |p| p.0);
    world.insert_resource(RealAt(to));
    real(world, to, bevy::picking::pointer::PointerAction::Move { delta: to - from });
}

fn real_button(world: &mut World, at: Vec2, button: PointerButton, press: bool) {
    use bevy::picking::pointer::PointerAction;
    real(
        world,
        at,
        if press { PointerAction::Press(button) } else { PointerAction::Release(button) },
    );
}

/// Takes the toasts down (the pictures of the canvas are not about them).
fn clear_toasts(world: &mut World) {
    world.resource_scope(|w, mut t: Mut<bevy_prism::inspector::widgets::kit::Toasts>| {
        let mut c = w.commands();
        t.clear(&mut c);
    });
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

fn capture(world: &mut World, name: &str) {
    world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
        let mut cmd = w.commands();
        caps.request(&mut cmd, name);
    });
}

/// The color at the sphere's center in capture `name`, as sRGB bytes.
fn center(world: &mut World, name: &str) -> Option<[u8; 3]> {
    let (cam, gt) = {
        let mut q =
            world.query_filtered::<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>();
        let (c, g) = q.iter(world).next()?;
        (c.clone(), *g)
    };
    let window = {
        let mut q = world.query::<&Window>();
        q.iter(world).next()?.clone()
    };
    let img = world.resource::<ExampleCaptures>().get(name)?;
    let px = world_to_capture((&cam, &gt), &window, img, Vec3::new(0.0, 1.4, 0.0))?;
    let c = Srgba::from(mean_color(img, px, img.width() as f32 * 0.01));
    Some([c.red, c.green, c.blue].map(|v| (v * 255.0).round() as u8))
}

/// Scrolls the Nodes tab's detail column to `y` (a large number: the bottom).
fn scroll_tab(world: &mut World, y: f32) {
    let area = world.resource::<bevy_prism::inspector::InspectorUi>().scroll_area(Panel::Nodes);
    if let Some(e) = area
        && let Some(mut sp) = world.get_mut::<ScrollPosition>(e)
    {
        sp.y = y;
    }
}

/// The tooltip delay is real time, so a fixed frame count can end before it elapses on a quick
/// run or a loaded machine: the check asks again (after the step's own wait) up to `tries` times.
fn port_tooltip_check(w: &mut World, tries: u32) {
    let shown = w
        .query::<&bevy_prism::inspector::widgets::node_canvas::hover::TooltipProxy>()
        .iter(w)
        .count()
        > 0;
    let tip = w.resource::<bevy_prism::inspector::widgets::kit::TooltipState>().is_visible();
    if !(shown && tip) && tries > 0 {
        with_script(w, |s, _| {
            s.steps.push_front((240, Box::new(move |w| port_tooltip_check(w, tries - 1))));
        });
        return;
    }
    with_script(w, |s, _| s.ok(shown && tip, "resting on a port shows its tooltip (real pointer)"));
}

fn with_script(world: &mut World, f: impl FnOnce(&mut EditorScript, &mut World)) {
    let mut s = world.remove_resource::<EditorScript>().unwrap();
    f(&mut s, world);
    world.insert_resource(s);
}

fn editor_has(world: &World, id: &str) -> bool {
    world.resource::<GraphEditor>().current().is_some_and(|s| s.graph.node(id).is_some())
}

fn edge(world: &World, node: &str, port: &str) -> Option<String> {
    let s = world.resource::<GraphEditor>().current()?;
    match s.graph.node(node)?.inputs.get(port).map(|p| &p.wire) {
        Some(Wire::From(src, _)) => Some(src.clone()),
        _ => None,
    }
}

/// One graph of the tour: the file, the screenshot's name, the nodes of a closer look
/// (`<name>-detail.png`) and the node whose value the Nodes tab's sphere shows (`<name>-preview.png`).
struct Stop {
    path: String,
    name: String,
    detail: Vec<String>,
    preview: Option<String>,
}

/// `PRISM_GRAPH_TOUR="materials/a.pgraph=a-graph=n1+n2=node,materials/b.pgraph=b-graph"` (with
/// `PRISM_INSPECTOR_SHOTS=<folder>`): the script opens each graph in the canvas with its thumbnails
/// on, frames all of it and saves the window as `<folder>/<name>.png`, then (when the third field
/// lists nodes) frames those and saves `<name>-detail.png`, then (fourth field) previews that
/// node on the tab's sphere and saves `<name>-preview.png`, instead of the usual checks.
/// `PRISM_GRAPH_TOUR_CONVERT=1` also presses **Convert to code** on each graph, writing
/// `<graph>.wesl` and `<graph>.rs` into the assets folder next to it (`BEVY_ASSET_ROOT/assets`).
/// `PRISM_GRAPH_TOUR_WAIT=<frames>` (default 200) is how long a graph's thumbnails get.
fn tour() -> Option<Vec<Stop>> {
    let v = std::env::var("PRISM_GRAPH_TOUR").ok()?;
    Some(
        v.split(',')
            .filter(|e| e.contains('='))
            .map(|e| {
                let mut f = e.splitn(4, '=').map(str::trim);
                Stop {
                    path: f.next().unwrap_or_default().to_string(),
                    name: f.next().unwrap_or_default().to_string(),
                    detail: f
                        .next()
                        .map(|d| d.split('+').filter(|n| !n.is_empty()).map(String::from).collect())
                        .unwrap_or_default(),
                    preview: f.next().filter(|n| !n.is_empty()).map(String::from),
                }
            })
            .collect(),
    )
}

fn build_tour(s: &mut EditorScript, graphs: Vec<Stop>) {
    let wait: u32 =
        std::env::var("PRISM_GRAPH_TOUR_WAIT").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
    let convert = std::env::var("PRISM_GRAPH_TOUR_CONVERT").is_ok_and(|v| v == "1");
    let mut add = |wait: u32, f: Step| s.steps.push_back((wait, f));
    add(
        4,
        Box::new(|w| {
            w.write_message(InspectorUiCommand::Show(Panel::Nodes));
        }),
    );
    add(
        10,
        Box::new(|w| {
            w.write_message(NodesUiCommand::OpenCanvas);
            w.write_message(PreviewCommand::SetEnabled(true));
        }),
    );
    for stop in graphs {
        let (path, name) = (stop.path.clone(), stop.name.clone());
        add(
            6,
            Box::new(move |w| {
                w.write_message(NodesPanelCommand::Open { path: path.clone() });
            }),
        );
        add(
            20,
            Box::new(|w| {
                if let Some(v) = viewport(w)
                    && let Some(mut c) = w.get_mut::<NodeCanvas>(v)
                {
                    c.request_frame_all();
                }
            }),
        );
        let n = name.clone();
        add(
            wait,
            Box::new(move |w| {
                let (tiles, nodes) = {
                    let p = w.resource::<GraphPreviews>();
                    let n =
                        w.resource::<GraphEditor>().current().map_or(0, |s| s.graph.nodes.len());
                    (p.tiles().len(), n)
                };
                with_script(w, |s, _| {
                    s.notes.push(format!("{n}: {nodes} nodes, {tiles} thumbnails"));
                });
                shot(w, &n);
            }),
        );
        if !stop.detail.is_empty() {
            let (nodes, n) = (stop.detail.clone(), name.clone());
            add(
                4,
                Box::new(move |w| {
                    if let Some(v) = viewport(w)
                        && let Some(mut c) = w.get_mut::<NodeCanvas>(v)
                    {
                        c.request_frame_nodes(nodes.clone());
                    }
                }),
            );
            add(
                wait / 2,
                Box::new(move |w| {
                    shot(w, &format!("{n}-detail"));
                }),
            );
        }
        if let Some(node) = stop.preview.clone() {
            let n = name.clone();
            add(
                4,
                Box::new(move |w| {
                    w.write_message(PreviewCommand::PreviewNode { node: Some(node.clone()) });
                    scroll_tab(w, 100_000.0);
                }),
            );
            add(
                120,
                Box::new(move |w| {
                    shot(w, &format!("{n}-preview"));
                    w.write_message(PreviewCommand::PreviewNode { node: None });
                    scroll_tab(w, 0.0);
                }),
            );
        }
        if convert {
            add(
                8,
                Box::new(|w| {
                    let root = std::env::var("BEVY_ASSET_ROOT").unwrap_or_else(|_| ".".into());
                    let root = std::path::Path::new(&root).join("assets");
                    w.insert_resource(bevy_prism::asset::MatSaveStore(std::sync::Arc::new(
                        bevy_prism::asset::save::FileStore { root },
                    )));
                    w.write_message(NodesPanelCommand::ConvertToCode { name: None });
                }),
            );
            add(30, Box::new(|_| {}));
        }
    }
    add(
        8,
        Box::new(|w| {
            tap(w, KeyCode::Escape, Key::Escape);
        }),
    );
    add(
        6,
        Box::new(|w| {
            with_script(w, |s, _| s.done = true);
        }),
    );
}

fn build(s: &mut EditorScript) {
    if let Some(graphs) = tour() {
        return build_tour(s, graphs);
    }
    let mut add = |wait: u32, f: Step| s.steps.push_back((wait, f));
    // The thumbnails have their own steps at the end: the earlier ones draw the compact boxes.
    add(
        1,
        Box::new(|w| {
            w.write_message(PreviewCommand::SetEnabled(false));
        }),
    );
    // 1. The tab lists the graph; opening it shows it.
    add(
        4,
        Box::new(|w| {
            w.write_message(InspectorUiCommand::Show(Panel::Nodes));
        }),
    );
    add(
        10,
        Box::new(|w| {
            let rows = w.resource::<NodesUi>().rows.clone();
            let i = rows.iter().position(|p| p == GRAPH);
            with_script(w, |s, _| {
                s.ok(i.is_some(), format!("Nodes tab lists {} graph file(s)", rows.len()));
            });
            if let Some(i) = i {
                w.write_message(NodesPanelCommand::Open { path: rows[i].clone() });
            }
        }),
    );
    add(
        10,
        Box::new(|w| {
            let ok = w.resource::<GraphEditor>().current().is_some_and(|s| s.ok);
            with_script(w, |s, _| s.ok(ok, "the graph opened and compiled"));
            shot(w, "shader-graph-editor-nodes-tab");
            w.write_message(NodesUiCommand::OpenCanvas);
        }),
    );
    // 2. The canvas shows the grey sphere.
    add(
        30,
        Box::new(|w| {
            capture(w, "grey");
            shot(w, "shader-graph-editor-canvas-open");
        }),
    );
    // 3. Tab over empty canvas, `color`, Enter.
    add(
        6,
        Box::new(|w| {
            let c = canvas(w);
            let spot = c.size * Vec2::new(0.12, 0.62);
            tab_at(w, spot);
        }),
    );
    add(
        16,
        Box::new(|w| {
            let open = w.query::<&Palette>().iter(w).any(|p| p.open);
            with_script(w, |s, _| s.ok(open, "Tab opens the palette"));
            type_in_palette(w, "color");
        }),
    );
    add(
        16,
        Box::new(|w| {
            shot(w, "shader-graph-editor-palette");
        }),
    );
    // (The screenshot is taken at the next frame's render: Enter goes a step later.)
    add(
        6,
        Box::new(|w| {
            tap(w, KeyCode::Enter, Key::Enter);
        }),
    );
    add(
        6,
        Box::new(|w| {
            let ok = editor_has(w, "color");
            with_script(w, |s, _| s.ok(ok, "search `color` + Enter added the Color swatch"));
            // 4. The value (the node's controls are G6's).
            w.write_message(NodesPanelCommand::SetConst {
                node: "color".into(),
                port: None,
                value: Lit::Rgba([0.9, 0.05, 0.04, 1.0]),
                is_final: true,
            });
        }),
    );
    // 5. A wire from the Color's output dropped on empty canvas: the palette, filtered by type.
    add(
        6,
        Box::new(|w| {
            let c = canvas(w);
            let from = c.output_view("color", "out").unwrap_or(Vec2::ZERO);
            let to = c.size * Vec2::new(0.42, 0.8);
            drag(w, from, to);
        }),
    );
    add(
        6,
        Box::new(|w| {
            let (open, filtered, all) = {
                let mut q = w.query::<&Palette>();
                let p = q.iter(w).next().unwrap();
                (p.open, p.hits.len(), p.items.len())
            };
            with_script(w, |s, _| {
                s.ok(
                    open && filtered < all,
                    format!(
                        "a dropped wire opens the palette filtered by type ({filtered} of {all})"
                    ),
                );
            });
            type_in_palette(w, "mul");
        }),
    );
    add(
        16,
        Box::new(|w| {
            shot(w, "shader-graph-editor-palette-typed");
        }),
    );
    // (The screenshot is taken at the next frame's render: Enter goes a step later.)
    add(
        16,
        Box::new(|w| {
            tap(w, KeyCode::Enter, Key::Enter);
        }),
    );
    add(
        6,
        Box::new(|w| {
            let ok = editor_has(w, "mul") && edge(w, "mul", "a").as_deref() == Some("color");
            with_script(w, |s, _| s.ok(ok, "`mul` + Enter added a Mul connected to the Color"));
            w.write_message(NodesPanelCommand::SetConst {
                node: "mul".into(),
                port: Some("b".into()),
                value: Lit::F32(0.9),
                is_final: true,
            });
        }),
    );
    // 6. mul.out -> out.base_color replaces the wire from the property. (Structural edits reach the
    // shader after the debounce, 175 ms, and a pipeline compile: the wait is generous.)
    add(
        110,
        Box::new(|w| {
            let c = canvas(w);
            let from = c.output_view("mul", "out").unwrap_or(Vec2::ZERO);
            let to = c.input_view("out", "base_color").unwrap_or(Vec2::ZERO);
            drag(w, from, to);
        }),
    );
    add(
        40,
        Box::new(|w| {
            let ok = edge(w, "out", "base_color").as_deref() == Some("mul");
            with_script(w, |s, _| s.ok(ok, "dragging Mul -> base_color connected it"));
            capture(w, "red");
            shot(w, "shader-graph-editor-built");
        }),
    );
    add(
        4,
        Box::new(|w| {
            let (grey, red) = (center(w, "grey"), center(w, "red"));
            let applies = w.resource::<GraphEditor>().current().map_or(0, |s| s.applies);
            let diff = match (grey, red) {
                (Some(g), Some(r)) => {
                    // Grey (equal channels) to red (red far above the others).
                    (g[0] as i32 - g[1] as i32).abs() < 4
                        && r[0] as i32 > r[1] as i32 + 80
                        && r[0] as i32 > r[2] as i32 + 80
                }
                _ => false,
            };
            with_script(w, |s, _| {
                s.ok(
                    diff && applies >= 1,
                    format!("pixels follow the edit: sphere {grey:?} -> {red:?}, shader applied {applies}x"),
                );
            });
        }),
    );
    // 7. Five Cmd+Z: the grey sphere, exactly. Five Cmd+Shift+Z: the red one.
    add(2, Box::new(|w| undo_keys(w, false)));
    for _ in 0..5 {
        add(
            3,
            Box::new(|w| {
                tap(w, KeyCode::KeyZ, Key::Character("z".into()));
            }),
        );
    }
    add(
        110,
        Box::new(|w| {
            release_modifiers(w);
        }),
    );
    add(
        40,
        Box::new(|w| {
            let gone = !editor_has(w, "color") && !editor_has(w, "mul");
            with_script(w, |s, _| s.ok(gone, "five undos removed both nodes"));
            capture(w, "grey_again");
            shot(w, "shader-graph-editor-undone");
        }),
    );
    add(
        4,
        Box::new(|w| {
            let (grey, again) = (center(w, "grey"), center(w, "grey_again"));
            with_script(w, |s, _| {
                s.ok(
                    grey.is_some() && grey == again,
                    format!("undo restored the grey sphere exactly ({grey:?} vs {again:?})"),
                );
            });
        }),
    );
    add(2, Box::new(|w| undo_keys(w, true)));
    for _ in 0..5 {
        add(
            3,
            Box::new(|w| {
                tap(w, KeyCode::KeyZ, Key::Character("z".into()));
            }),
        );
    }
    add(110, Box::new(release_modifiers));
    add(
        40,
        Box::new(|w| {
            capture(w, "red_again");
        }),
    );
    add(
        4,
        Box::new(|w| {
            let (red, again) = (center(w, "red"), center(w, "red_again"));
            with_script(w, |s, _| {
                s.ok(
                    red.is_some() && red == again,
                    format!("redo restored the red sphere exactly ({red:?} vs {again:?})"),
                );
            });
            // A closer look at the graph in the screenshot, and a collapsed one.
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
        }),
    );
    add(
        12,
        Box::new(|w| {
            shot(w, "shader-graph-editor-redone");
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                let (z, o) = (0.3, c.offset * 0.5);
                c.set_view(z, o);
            }
        }),
    );
    add(
        8,
        Box::new(|w| {
            shot(w, "shader-graph-editor-collapsed");
        }),
    );
    // ---- Session G6: the tools, on the same graph ----
    // 9. A control inside a node box edits the graph (and the sphere follows after the debounce).
    add(
        4,
        Box::new(|w| {
            w.write_message(NodesPanelCommand::Select { nodes: vec!["mul".into()], extend: false });
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
        }),
    );
    add(
        30,
        Box::new(|w| {
            shot(w, "shader-graph-editor-controls");
        }),
    );
    add(
        6,
        Box::new(|w| {
            // The `b` input of the Mul has a number control inside its box: send what the widget
            // sends when it is dragged and released.
            // (The one inside the node's box, not the one in the tab: both edit the same input.)
            let candidates: Vec<Entity> = {
                let mut q = w.query::<(Entity, &NodeControl)>();
                q.iter(w)
                    .filter(|(_, c)| {
                        c.target == ControlTarget::Input { node: "mul".into(), port: "b".into() }
                    })
                    .map(|(e, _)| e)
                    .collect()
            };
            let in_box = |w: &World, mut e: Entity| loop {
                if w.get::<bevy_prism::inspector::widgets::node_canvas::NodeView>(e).is_some() {
                    break true;
                }
                match w.get::<ChildOf>(e) {
                    Some(p) => e = p.parent(),
                    None => break false,
                }
            };
            let widget = candidates.iter().copied().find(|e| in_box(w, *e));
            let found = widget.is_some();
            with_script(w, |s, _| {
                s.ok(found, "the Mul has a number control for `b` inside its box")
            });
            if let Some(e) = widget {
                w.trigger(ValueChange { source: e, value: 0.35f32, is_final: true });
            }
        }),
    );
    add(
        110,
        Box::new(|w| {
            let b = w.resource::<GraphEditor>().current().and_then(|s| {
                match s.graph.node("mul")?.inputs.get("b").map(|p| &p.wire) {
                    Some(Wire::Const(Lit::F32(x))) => Some(*x),
                    _ => None,
                }
            });
            with_script(w, |s, _| {
                s.ok(b == Some(0.35), format!("the control set the constant ({b:?})"))
            });
        }),
    );
    add(6, Box::new(|w| capture(w, "dim")));
    add(
        4,
        Box::new(|w| {
            let (red, dim) = (center(w, "red"), center(w, "dim"));
            let ok = match (red, dim) {
                (Some(r), Some(d)) => (d[0] as i32) < r[0] as i32 - 40,
                _ => false,
            };
            with_script(w, |s, _| {
                s.ok(ok, format!("the sphere follows the control: {red:?} -> {dim:?}"));
            });
            // 10. Promote to property: the layout changes once, the look does not.
            w.write_message(NodesPanelCommand::Promote { node: "color".into(), port: None });
        }),
    );
    add(110, Box::new(|w| capture(w, "promoted")));
    add(
        6,
        Box::new(|w| {
            let n = w.resource::<GraphEditor>().current().map_or(0, |s| s.graph.properties.len());
            let (dim, promoted) = (center(w, "dim"), center(w, "promoted"));
            with_script(w, |s, _| {
                s.ok(n == 3, format!("Promote to property added a param ({n} properties)"));
                s.ok(
                    dim.is_some() && dim == promoted,
                    format!("promoting changes the layout, not the look ({dim:?} vs {promoted:?})"),
                );
            });
            // 11. A problem: removing the property (`color`, the promoted constant) that a node reads. The last good version keeps
            // drawing; the Problems list names the node.
            w.write_message(NodesPanelCommand::RemoveProperty { name: "color".into() });
        }),
    );
    add(
        110,
        Box::new(|w| {
            capture(w, "problem");
            scroll_tab(w, 100_000.0);
        }),
    );
    add(
        8,
        Box::new(|w| {
            let n_errors = {
                let (ed, idx) = (w.resource::<GraphEditor>(), w.resource::<PgraphIndex>());
                problems(ed, idx, None, None).iter().filter(|p| p.is_error()).count()
            };
            let (promoted, problem) = (center(w, "promoted"), center(w, "problem"));
            with_script(w, |s, _| {
                s.ok(n_errors >= 1, format!("the Problems list has the error ({n_errors})"));
                s.ok(
                    promoted.is_some() && promoted == problem,
                    format!("the last good version keeps drawing ({promoted:?} vs {problem:?})"),
                );
            });
            shot(w, "shader-graph-editor-problems");
        }),
    );
    add(
        8,
        Box::new(|w| {
            // The fix is undo; then the Code view of the Mul, with its lines marked.
            w.write_message(NodesPanelCommand::Undo);
            w.write_message(NodesUiCommand::ShowCode { node: Some("mul".into()) });
        }),
    );
    add(
        40,
        Box::new(|w| {
            let n_errors = {
                let (ed, idx) = (w.resource::<GraphEditor>(), w.resource::<PgraphIndex>());
                problems(ed, idx, None, None).iter().filter(|p| p.is_error()).count()
            };
            with_script(w, |s, _| s.ok(n_errors == 0, "undo cleared the problem"));
            scroll_tab(w, 100_000.0);
        }),
    );
    add(
        6,
        Box::new(|w| {
            let marked = {
                let ed = w.resource::<GraphEditor>();
                ed.current().map(|s| {
                    prism_inspector_core::graph::code_view(s, Some(&["mul".to_string()].into()))
                        .lines
                        .iter()
                        .filter(|l| l.highlighted)
                        .count()
                })
            };
            with_script(w, |s, _| {
                s.ok(
                    marked.is_some_and(|n| n > 0),
                    format!("Show code marks the node's lines ({marked:?})"),
                );
            });
            shot(w, "shader-graph-editor-code");
        }),
    );
    // 12. A group (Cmd+G) and a note.
    add(
        8,
        Box::new(|w| {
            scroll_tab(w, 0.0);
            w.write_message(NodesPanelCommand::Select {
                nodes: vec!["color".into(), "mul".into()],
                extend: false,
            });
        }),
    );
    add(4, Box::new(|w| undo_keys(w, false)));
    add(
        3,
        Box::new(|w| {
            tap(w, KeyCode::KeyG, Key::Character("g".into()));
        }),
    );
    add(2, Box::new(release_modifiers));
    add(
        6,
        Box::new(|w| {
            let groups = w.resource::<GraphEditor>().current().map_or(0, |s| s.graph.groups.len());
            with_script(w, |s, _| s.ok(groups == 1, "Cmd+G grouped the selection"));
            w.write_message(NodesPanelCommand::SetGroup {
                index: 0,
                title: Some("Tint".into()),
                color: Some(Some("#e0a43a".into())),
            });
            w.write_message(NodesPanelCommand::AddComment {
                at: (80.0, 320.0),
                size: (240.0, 96.0),
                text: "Darken with the Mul's b: drag it, or type a number.".into(),
            });
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
        }),
    );
    add(
        20,
        Box::new(|w| {
            let (groups, comments) = {
                let c = canvas(w);
                (c.groups.len(), c.comments.len())
            };
            with_script(w, |s, _| {
                s.ok(
                    groups == 1 && comments == 1,
                    format!("the canvas draws the group frame and the note ({groups}, {comments})"),
                );
            });
            shot(w, "shader-graph-editor-groups");
        }),
    );
    // 13. The thumbnails (session G7): a texture-effect chain with a thumbnail on every node.
    add(
        6,
        Box::new(|w| {
            w.write_message(PreviewCommand::SetEnabled(true));
            w.write_message(NodesPanelCommand::Open { path: CHAIN.into() });
        }),
    );
    add(
        20,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
        }),
    );
    add(
        90,
        Box::new(|w| {
            let (tiles, status) = {
                let p = w.resource::<GraphPreviews>();
                (p.tiles().len(), format!("{:?}", p.status()))
            };
            with_script(w, |s, _| {
                s.ok(
                    tiles >= 9,
                    format!(
                        "a texture chain has a thumbnail on every node ({tiles} tiles, {status})"
                    ),
                );
            });
            shot(w, "shader-graph-preview-chain");
        }),
    );
    // The eye of `blend`, clicked: its tile goes, the others stay.
    add(
        6,
        Box::new(|w| {
            let spot = {
                let c = canvas(w);
                c.boxes
                    .iter()
                    .find(|b| b.id == "blend")
                    .and_then(|b| b.eye.map(|e| c.to_view(b.pos + e)))
            };
            with_script(w, |s, _| s.ok(spot.is_some(), "a node has an eye in its title bar"));
            if let Some(p) = spot {
                press(w, p, PointerButton::Primary);
                click(w, p, PointerButton::Primary, false);
            }
        }),
    );
    add(
        24,
        Box::new(|w| {
            let (closed, tiles) = {
                let p = w.resource::<GraphPreviews>();
                (p.opts(CHAIN, "blend").visible == Some(false), p.tiles().len())
            };
            with_script(w, |s, _| {
                s.ok(
                    closed && tiles >= 8,
                    format!("the eye closed `blend`'s thumbnail ({tiles} left)"),
                );
            });
            let spot = {
                let c = canvas(w);
                c.boxes
                    .iter()
                    .find(|b| b.id == "blend")
                    .and_then(|b| b.eye.map(|e| c.to_view(b.pos + e)))
            };
            if let Some(p) = spot {
                press(w, p, PointerButton::Primary);
                click(w, p, PointerButton::Primary, false);
            }
        }),
    );
    // The size button of `sample`: its thumbnail becomes large (a 128 px tile for the atlas).
    add(
        30,
        Box::new(|w| {
            let reopened = w.resource::<GraphPreviews>().opts(CHAIN, "blend").visible == Some(true);
            with_script(w, |s, _| s.ok(reopened, "the eye opens it again"));
            let spot = {
                let c = canvas(w);
                c.boxes.iter().find(|b| b.id == "sample").and_then(|b| {
                    b.thumb.map(|t| c.to_view(b.pos + geom::thumb_buttons(t).0.center()))
                })
            };
            if let Some(p) = spot {
                press(w, p, PointerButton::Primary);
                click(w, p, PointerButton::Primary, false);
            }
        }),
    );
    add(
        40,
        Box::new(|w| {
            let (large, px) = {
                let p = w.resource::<GraphPreviews>();
                (p.opts(CHAIN, "sample").size == Some(ThumbSize::Large), p.tile_px())
            };
            with_script(w, |s, _| {
                s.ok(
                    large && px == 128,
                    format!("the size button made `sample` large ({px} px tiles)"),
                );
            });
            shot(w, "shader-graph-preview-large");
        }),
    );
    // "Preview this node": the Nodes tab's sphere shows the posterized value.
    add(
        6,
        Box::new(|w| {
            w.write_message(PreviewCommand::SetNodeSize {
                path: CHAIN.into(),
                node: "sample".into(),
                size: ThumbSize::Small,
            });
            w.write_message(PreviewCommand::PreviewNode { node: Some("post".into()) });
            scroll_tab(w, 100_000.0);
        }),
    );
    add(
        150,
        Box::new(|w| {
            let (node, own) = {
                let p = w.resource::<GraphPreviews>();
                (p.sphere_target(), p.sphere_error().map(str::to_string))
            };
            // Another material is the one that follows the graph (which entity a query reaches
            // first is not the script's business).
            let live = {
                let mut q = w.query::<(&bevy_prism::prelude::DynamicMaterial3d, &Transform)>();
                let ids: Vec<_> = q.iter(w).map(|(m, _)| m.0.id().untyped()).collect();
                ids.iter().find(|i| Some(**i) != node).copied().or(ids.first().copied())
            };
            with_script(w, |s, _| {
                s.ok(
                    node.is_some() && own.is_none() && node != live,
                    format!("Preview this node puts the node on the sphere (target {node:?}, live {live:?}, error {own:?})"),
                );
            });
            shot(w, "shader-graph-preview-node");
        }),
    );
    // The global switch.
    add(
        4,
        Box::new(|w| {
            w.write_message(PreviewCommand::PreviewNode { node: None });
            w.write_message(PreviewCommand::SetEnabled(false));
        }),
    );
    add(
        20,
        Box::new(|w| {
            let tiles = w.resource::<GraphPreviews>().tiles().len();
            with_script(w, |s, _| s.ok(tiles == 0, "the global switch turns every thumbnail off"));
            w.write_message(PreviewCommand::SetEnabled(true));
        }),
    );
    add(
        30,
        Box::new(|w| {
            let tiles = w.resource::<GraphPreviews>().tiles().len();
            with_script(w, |s, _| s.ok(tiles >= 9, format!("and on again ({tiles} tiles)")));
        }),
    );
    // 14. The acceptance graph (session G9): 71 nodes with a thumbnail on each, a light graph, and
    // Convert to code, written to a temporary folder (the shots are the website's).
    add(
        6,
        Box::new(|w| {
            w.write_message(PreviewCommand::SetEnabled(true));
            w.write_message(NodesPanelCommand::Open { path: ROCK.into() });
        }),
    );
    add(
        20,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
        }),
    );
    // The whole graph (the bodies collapse at this zoom), then the moss growth with a thumbnail on
    // each node.
    add(
        40,
        Box::new(|w| {
            shot(w, "shader-graph-rock-fit");
        }),
    );
    add(
        8,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_nodes(
                    [
                        "gsample", "gxyz", "g2", "gt", "tx", "ty", "tz", "gz", "gx", "gy", "gs1",
                        "gs2", "gn", "n_map", "n0",
                    ]
                    .map(String::from)
                    .to_vec(),
                );
            }
        }),
    );
    add(
        160,
        Box::new(|w| {
            let (tiles, nodes, status) = {
                let p = w.resource::<GraphPreviews>();
                let n = w.resource::<GraphEditor>().current().map_or(0, |s| s.graph.nodes.len());
                (p.tiles().len(), n, format!("{:?}", p.status()))
            };
            with_script(w, |s, _| {
                s.ok(nodes >= 60, format!("the rock graph opens ({nodes} nodes)"));
                s.ok(
                    tiles >= 8,
                    format!("the rock graph has thumbnails ({tiles} tiles, {status})"),
                );
            });
            shot(w, "shader-graph-rock-canvas");
        }),
    );
    add(
        6,
        Box::new(|w| {
            w.write_message(NodesPanelCommand::Open { path: LIGHT_GRAPH.into() });
        }),
    );
    add(
        20,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
        }),
    );
    add(
        60,
        Box::new(|w| {
            let kind = w.resource::<GraphEditor>().current().map(|s| s.graph.kind.name());
            with_script(w, |s, _| {
                s.ok(kind == Some("Light"), format!("a light graph opens in the canvas ({kind:?})"))
            });
            shot(w, "shader-graph-light-graph");
        }),
    );
    // Convert to code of the rock: into a temporary folder.
    add(
        6,
        Box::new(|w| {
            let dir = std::env::temp_dir().join(format!("prism_convert_{}", std::process::id()));
            let _ = std::fs::create_dir_all(dir.join("materials"));
            w.insert_resource(bevy_prism::asset::MatSaveStore(std::sync::Arc::new(
                bevy_prism::asset::save::FileStore { root: dir },
            )));
            w.write_message(NodesPanelCommand::Open { path: ROCK.into() });
            w.write_message(PreviewCommand::SetEnabled(false));
        }),
    );
    add(
        6,
        Box::new(|w| {
            w.write_message(NodesPanelCommand::ConvertToCode {
                name: Some("rock_converted".into()),
            });
        }),
    );
    add(
        60,
        Box::new(|w| {
            let dir = std::env::temp_dir().join(format!("prism_convert_{}", std::process::id()));
            let wesl = std::fs::read_to_string(dir.join("materials/rock_converted.wesl"));
            let rs = std::fs::read_to_string(dir.join("materials/rock_converted.rs"));
            let notice = w
                .resource::<GraphEditor>()
                .current()
                .and_then(|s| s.notice.clone())
                .unwrap_or_default();
            with_script(w, |s, _| {
                s.ok(
                    wesl.as_ref().is_ok_and(|t| {
                        t.starts_with("// Exported from materials/rock_graph.pgraph.")
                            && t.contains("prism_generated::rock_converted")
                    }),
                    format!(
                        "Convert to code wrote the WESL ({:?})",
                        wesl.as_ref().map(|t| t.len())
                    ),
                );
                s.ok(
                    rs.as_ref().is_ok_and(|t| t.contains("struct RockConverted {")),
                    "and the Rust snippet",
                );
                s.ok(
                    notice.contains("Converted to code"),
                    format!("the Save line says so: {notice}"),
                );
            });
            let _ = std::fs::remove_dir_all(&dir);
            // The whole graph on the canvas, and the tab at its top, where the Save line says what
            // was written.
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
            scroll_tab(w, 0.0);
            w.write_message(PreviewCommand::SetEnabled(true));
        }),
    );
    add(
        40,
        Box::new(|w| {
            shot(w, "shader-graph-convert-to-code");
        }),
    );
    // 7b. Session U6: the canvas of the node editor mockup, on the texture chain, with the real
    //     pointer (`PointerInput` through picking, one action a frame as a mouse does): the
    //     tooltip, the menu, the stroke, the minimap, the guides. The pictures are `u6-*`.
    let view_of = |w: &mut World, f: &dyn Fn(&mut NodeCanvas)| {
        let v = viewport(w).unwrap();
        if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
            f(&mut c);
        }
    };
    let _ = view_of;
    add(
        4,
        Box::new(|w| {
            w.write_message(NodesPanelCommand::Open { path: CHAIN.into() });
            w.write_message(PreviewCommand::SetEnabled(true));
            w.write_message(PreviewCommand::SetContinuous(true));
        }),
    );
    add(
        20,
        Box::new(|w| {
            clear_toasts(w);
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
                c.minimap.mode = bevy_prism::inspector::widgets::node_canvas::MinimapMode::Never;
            }
        }),
    );
    add(
        150,
        Box::new(|w| {
            shot(w, "u6-texture-chain");
            w.write_message(NodesPanelCommand::Select {
                nodes: vec!["blend".into()],
                extend: false,
            });
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                let at = c.node_box("blend").map_or(Vec2::ZERO, |b| b.pos);
                let size = c.size;
                c.set_view(0.9, size * 0.5 - (at + Vec2::new(100.0, 90.0)) * 0.9);
            }
        }),
    );
    add(
        60,
        Box::new(|w| {
            shot(w, "u6-node-selected");
            // The pointer rests on the `base` input of `blend`: its type and what arrives.
            let at = canvas(w).input_view("blend", "base").unwrap_or(Vec2::ZERO);
            let ui = on_screen(w, at);
            real_move(w, ui);
        }),
    );
    add(240, Box::new(|w| port_tooltip_check(w, 4)));
    add(
        40,
        Box::new(|w| {
            let still =
                w.resource::<bevy_prism::inspector::widgets::kit::TooltipState>().is_visible();
            with_script(w, |s, _| s.ok(still, "the tooltip stays up while the pointer rests"));
            shot(w, "u6-port-tooltip");
            // Then the title bar of the node: a frame to get there.
            let t = canvas(w).title_view("blend").unwrap_or(Vec2::ZERO);
            let ui = on_screen(w, t);
            real_move(w, ui);
        }),
    );
    // A right click on the title: the node's context menu.
    add(
        3,
        Box::new(|w| {
            let at = w.get_resource::<RealAt>().map_or(Vec2::ZERO, |p| p.0);
            real_button(w, at, PointerButton::Secondary, true);
        }),
    );
    add(
        2,
        Box::new(|w| {
            let at = w.get_resource::<RealAt>().map_or(Vec2::ZERO, |p| p.0);
            real_button(w, at, PointerButton::Secondary, false);
        }),
    );
    add(
        20,
        Box::new(|w| {
            let open = bevy_prism::inspector::widgets::kit::menu_is_open(w);
            with_script(w, |s, _| {
                s.ok(open, "a right click on a node opens its menu (real pointer)")
            });
            shot(w, "u6-context-menu");
            tap(w, KeyCode::Escape, Key::Escape);
        }),
    );
    // The cut stroke across the wires between the middle column and the blend (Ctrl held).
    add(
        10,
        Box::new(|w| {
            let c = canvas(w);
            let (a, b) = (
                c.output_view("sample", "out").unwrap_or(Vec2::ZERO),
                c.input_view("blend", "base").unwrap_or(Vec2::ZERO),
            );
            let mid = (a + b) * 0.5;
            let from = on_screen(w, mid + Vec2::new(0.0, -90.0));
            key(w, KeyCode::ControlLeft, Key::Control, ButtonState::Pressed);
            real_move(w, from);
        }),
    );
    add(
        3,
        Box::new(|w| {
            let at = w.get_resource::<RealAt>().map_or(Vec2::ZERO, |p| p.0);
            real_button(w, at, PointerButton::Secondary, true);
        }),
    );
    for k in 1..=8 {
        add(
            2,
            Box::new(move |w| {
                let from = w.get_resource::<DragStart>().map_or(Vec2::ZERO, |p| p.0);
                let _ = from;
                let at = w.get_resource::<RealAt>().map_or(Vec2::ZERO, |p| p.0);
                if k == 1 {
                    w.insert_resource(DragStart(at));
                }
                let start = w.resource::<DragStart>().0;
                real_move(w, start + Vec2::new(k as f32 * 4.0, k as f32 * 22.0));
            }),
        );
    }
    add(
        6,
        Box::new(|w| {
            shot(w, "u6-cut-stroke");
            let at = w.get_resource::<RealAt>().map_or(Vec2::ZERO, |p| p.0);
            // The release cuts the wires the stroke crossed (one undo step); the script takes it
            // back.
            real_button(w, at, PointerButton::Secondary, false);
            key(w, KeyCode::ControlLeft, Key::Control, ButtonState::Released);
        }),
    );
    add(
        10,
        Box::new(|w| {
            w.write_message(NodesPanelCommand::Undo);
        }),
    );
    // The minimap, always on.
    add(
        20,
        Box::new(|w| {
            clear_toasts(w);
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.minimap.mode = bevy_prism::inspector::widgets::node_canvas::MinimapMode::Always;
                let size = c.size;
                c.set_view(1.0, size * 0.5 - Vec2::new(520.0, 300.0));
            }
        }),
    );
    add(
        30,
        Box::new(|w| {
            let shown = canvas(w).minimap.shown;
            with_script(w, |s, _| s.ok(shown, "the minimap shows (real window)"));
            shot(w, "u6-minimap");
        }),
    );
    // (What changes the canvas goes a frame after the picture: the picture is of the frame it is
    // asked in, drawn after the frame's systems.)
    add(
        4,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.minimap.mode = bevy_prism::inspector::widgets::node_canvas::MinimapMode::Never;
                let size = c.size;
                c.set_view(0.9, size * 0.5 - Vec2::new(480.0, 300.0) * 0.9);
            }
        }),
    );
    // Smart guides: drag `lum` a few pixels up, and look mid-drag.
    add(
        20,
        Box::new(|w| {
            clear_toasts(w);
            let t = canvas(w).title_view("lum").unwrap_or(Vec2::ZERO);
            let from = on_screen(w, t);
            w.insert_resource(DragStart(from));
            real_move(w, from);
        }),
    );
    add(
        3,
        Box::new(|w| {
            let at = w.resource::<DragStart>().0;
            real_button(w, at, PointerButton::Primary, true);
        }),
    );
    for k in 1..=6 {
        add(
            2,
            Box::new(move |w| {
                let start = w.resource::<DragStart>().0;
                real_move(w, start + Vec2::new(0.0, -3.0 * k as f32));
            }),
        );
    }
    add(
        6,
        Box::new(|w| {
            shot(w, "u6-smart-guides");
            let at = w.get_resource::<RealAt>().map_or(Vec2::ZERO, |p| p.0);
            real_button(w, at, PointerButton::Primary, false);
        }),
    );
    // Folded nodes and the zoom below 0.4.
    add(
        12,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                use bevy_prism::inspector::widgets::node_canvas::geom::Fold;
                c.folds.insert("lum".into(), Fold::Connected);
                c.folds.insert("post".into(), Fold::Title);
                c.folds.insert("sample".into(), Fold::Connected);
            }
        }),
    );
    add(
        20,
        Box::new(|w| {
            shot(w, "u6-folded");
        }),
    );
    add(
        4,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.folds.clear();
                let size = c.size;
                c.set_view(0.3, size * 0.5 - Vec2::new(500.0, 250.0) * 0.3);
            }
        }),
    );
    add(
        20,
        Box::new(|w| {
            shot(w, "u6-zoomed-out");
            w.write_message(NodesPanelCommand::Open { path: ROCK.into() });
        }),
    );
    add(
        90,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
        }),
    );
    add(
        60,
        Box::new(|w| {
            shot(w, "u6-rock-fit");
            w.write_message(PreviewCommand::SetContinuous(false));
        }),
    );
    // 7c. The graph workspace (session U7): a graph built with the blackboard, the inspector and
    // the quick-add only.
    u7_workspace(&mut add);
    u7_pictures(&mut add);
    // 7d. The authoring flow (session U8): Tidy, quick-add v2, mute, groups, notes, docs.
    u8_authoring(&mut add);
    // 8. Esc closes the workspace.
    add(
        8,
        Box::new(|w| {
            tap(w, KeyCode::Escape, Key::Escape);
        }),
    );
    add(
        6,
        Box::new(|w| {
            let closed = !w.resource::<NodesUi>().canvas_open;
            with_script(w, |s, _| {
                s.ok(closed, "Esc closed the workspace");
                s.done = true;
            });
        }),
    );
}

/// The script (exclusive system, `Update`).
pub fn run(world: &mut World) {
    if !world.resource::<EditorScript>().enabled || world.resource::<EditorScript>().done {
        return;
    }
    let mut s = world.remove_resource::<EditorScript>().unwrap();
    s.frame += 1;
    // Let the first compile and the first frames draw.
    if s.frame < 90 {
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
    world.insert_resource(s);
    if let Some((wait, f)) = next {
        f(world);
        world.resource_mut::<EditorScript>().wait = wait;
    }
}

// ---- the graph workspace (session U7) ----------------------------------------------------------

/// The center of a UI node, in UI px.
fn ui_center(world: &World, e: Entity) -> Vec2 {
    match (world.get::<bevy::ui::ComputedNode>(e), world.get::<bevy::ui::UiGlobalTransform>(e)) {
        (Some(c), Some(t)) => t.affine().translation * c.inverse_scale_factor(),
        _ => Vec2::ZERO,
    }
}

/// The UI node of the first entity that has component `T` and satisfies `keep`.
fn find<T: Component>(world: &mut World, keep: impl Fn(&T) -> bool) -> Option<Entity> {
    let mut q = world.query::<(Entity, &T)>();
    q.iter(world).find(|(_, t)| keep(t)).map(|(e, _)| e)
}

/// Three steps: the real pointer goes to where `at` says, presses and releases.
fn click_at(
    add: &mut dyn FnMut(u32, Step),
    at: impl Fn(&mut World) -> Vec2 + Clone + Send + Sync + 'static,
    settle: u32,
) {
    let a = at.clone();
    add(
        3,
        Box::new(move |w| {
            let p = a(w);
            real_move(w, p);
        }),
    );
    let a = at.clone();
    add(
        2,
        Box::new(move |w| {
            let p = a(w);
            real_button(w, p, PointerButton::Primary, true);
        }),
    );
    add(
        settle,
        Box::new(move |w| {
            let p = at(w);
            real_button(w, p, PointerButton::Primary, false);
        }),
    );
}

/// A drag with the real pointer from where `from` says to where `to` says, in six moves.
fn drag_real(
    add: &mut dyn FnMut(u32, Step),
    from: impl Fn(&mut World) -> Vec2 + Clone + Send + Sync + 'static,
    to: impl Fn(&mut World) -> Vec2 + Clone + Send + Sync + 'static,
    settle: u32,
) {
    let f = from.clone();
    add(
        3,
        Box::new(move |w| {
            let p = f(w);
            real_move(w, p);
            w.insert_resource(DragStart(p));
        }),
    );
    add(
        2,
        Box::new(move |w| {
            let p = w.resource::<DragStart>().0;
            real_button(w, p, PointerButton::Primary, true);
        }),
    );
    for k in 1..=6 {
        let (f, t) = (from.clone(), to.clone());
        add(
            2,
            Box::new(move |w| {
                let (a, b) = (f(w), t(w));
                real_move(w, a + (b - a) * (k as f32 / 6.0));
            }),
        );
    }
    add(
        settle,
        Box::new(move |w| {
            let p = to(w);
            real_button(w, p, PointerButton::Primary, false);
        }),
    );
}

fn graph_nodes(w: &World) -> usize {
    w.resource::<GraphEditor>().current().map_or(0, |s| s.graph.nodes.len())
}

/// Builds a graph with the blackboard (the `+` and a row dragged onto the canvas), the inspector
/// (the property's default and a node's input) and the quick-add (`Tab`): five nodes, wired, in an
/// empty graph. Then the pictures of the workspace.
fn u7_workspace(add: &mut dyn FnMut(u32, Step)) {
    use bevy_prism::inspector::panels::nodes::blackboard::{BlackboardAdd, BlackboardRow};
    use bevy_prism::inspector::widgets::kit::{MenuChosen, TooltipState};
    use prism_nodes::{Graph, Kind, Node};
    let _ = TooltipState::default;
    // A new graph with an output and nothing else. It is opened under the path of a file that
    // exists (`graph_editor.pgraph`): a path with no file makes the asset server and the shader
    // cache log `unresolved import`, which the gate treats as a failure.
    add(
        4,
        Box::new(|w| {
            let mut g = Graph::new("u7_workspace", Kind::Surface);
            g.nodes.push(Node::new("out", prism_nodes::Op::SurfaceOutput).at(560.0, 120.0));
            w.write_message(NodesPanelCommand::OpenGraph {
                path: "materials/graph_editor.pgraph".into(),
                graph: Box::new(g),
            });
            w.write_message(PreviewCommand::SetEnabled(true));
            w.write_message(NodesUiCommand::OpenCanvas);
        }),
    );
    add(
        40,
        Box::new(|w| {
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.set_view(1.0, Vec2::new(60.0, 40.0));
            }
            let open = w.resource::<NodesUi>().canvas_open;
            let bb = find::<BlackboardAdd>(w, |_| true).is_some();
            with_script(w, |s, _| s.ok(open && bb, "the workspace opens with its blackboard"));
            shot(w, "u7-workspace-empty");
        }),
    );
    // The blackboard's `+` (a real click): a menu of kinds; the entry adds a param.
    click_at(
        add,
        |w| find::<BlackboardAdd>(w, |_| true).map_or(Vec2::ZERO, |e| ui_center(w, e)),
        20,
    );
    add(
        4,
        Box::new(|w| {
            let open = bevy_prism::inspector::widgets::kit::menu_is_open(w);
            with_script(w, |s, _| {
                s.ok(open, "the blackboard's + opens a menu of kinds (real pointer)")
            });
            // The kit's own event for a chosen entry.
            if let Some(e) = find::<BlackboardAdd>(w, |_| true) {
                w.trigger(MenuChosen { entity: e, id: "add.Param".into(), index: 0 });
            }
            // (A click on the entry closes the menu; the event alone does not.)
            bevy_prism::inspector::widgets::kit::close_all(w, false);
        }),
    );
    add(
        12,
        Box::new(|w| {
            let n = w.resource::<GraphEditor>().current().map_or(0, |s| s.graph.properties.len());
            let selected = w.resource::<NodesUi>().property.clone();
            with_script(w, |s, _| {
                s.ok(n == 1 && selected.is_some(), "the entry added a param and selected it");
            });
            // The inspector shows the property: its default is a control.
            let name = selected.unwrap_or_default();
            let ctl = find::<NodeControl>(w, |c| {
                matches!(&c.target, ControlTarget::Prop { name: n, part }
                    if *n == name && *part == bevy_prism::inspector_core::graph::PropertyPart::Default)
            });
            if let Some(e) = ctl {
                w.trigger(ValueChange { source: e, value: 0.6f32, is_final: true });
            }
        }),
    );
    add(
        10,
        Box::new(|w| {
            let v = w
                .resource::<GraphEditor>()
                .current()
                .and_then(|s| s.graph.properties.first().cloned());
            let ok = matches!(
                v,
                Some(prism_nodes::Property::Param { default: Lit::F32(x), .. }) if (x - 0.6).abs() < 1e-4
            );
            with_script(w, |s, _| s.ok(ok, "the inspector's number set the param's default (0.6)"));
        }),
    );
    // The quick-add: `color`, then `mul`.
    for (n, (term, at)) in
        [("color", Vec2::new(0.10, 0.20)), ("mul", Vec2::new(0.42, 0.34))].into_iter().enumerate()
    {
        add(
            6,
            Box::new(move |w| {
                let c = canvas(w);
                let spot = c.size * at;
                tab_at(w, spot);
            }),
        );
        add(14, Box::new(move |w| type_in_palette(w, term)));
        add(
            8,
            Box::new(|w| {
                tap(w, KeyCode::Enter, Key::Enter);
            }),
        );
        add(
            10,
            Box::new(move |w| {
                let want = if n == 0 { "color" } else { "mul" };
                let ok = editor_has(w, want);
                with_script(w, |s, _| s.ok(ok, format!("the quick-add added `{want}`")));
            }),
        );
    }
    // The inspector follows the selection: the new Mul is selected, its `b` is a control.
    add(
        8,
        Box::new(|w| {
            let ctl = find::<NodeControl>(
                w,
                |c| matches!(&c.target, ControlTarget::Input { node, port } if node == "mul" && port == "b"),
            );
            with_script(w, |s, _| {
                s.ok(ctl.is_some(), "the inspector shows the selected Mul's inputs")
            });
            if let Some(e) = ctl {
                w.trigger(ValueChange { source: e, value: 2.0f32, is_final: true });
            }
        }),
    );
    // A row of the blackboard dragged onto the canvas (real pointer): a Property node.
    drag_real(
        add,
        |w| {
            // The name's end of the row: the middle of it is the number field's.
            find::<BlackboardRow>(w, |_| true)
                .map_or(Vec2::ZERO, |e| ui_center(w, e) - Vec2::new(70.0, 0.0))
        },
        |w| canvas_origin(w) + canvas(w).size * Vec2::new(0.10, 0.60),
        10,
    );
    add(
        8,
        Box::new(|w| {
            let ok = w.resource::<GraphEditor>().current().is_some_and(|s| {
                s.graph.nodes.iter().any(|n| matches!(&n.op, prism_nodes::Op::Property(_)))
            });
            with_script(w, |s, _| {
                s.ok(ok, "a blackboard row dropped on the canvas made a Property node")
            });
        }),
    );
    // One more node by the quick-add, then the wires.
    add(
        6,
        Box::new(|w| {
            let c = canvas(w);
            let spot = c.size * Vec2::new(0.70, 0.52);
            tab_at(w, spot);
        }),
    );
    add(14, Box::new(|w| type_in_palette(w, "saturate")));
    add(
        8,
        Box::new(|w| {
            tap(w, KeyCode::Enter, Key::Enter);
        }),
    );
    add(
        12,
        Box::new(|w| {
            let n = graph_nodes(w);
            with_script(w, |s, _| {
                s.ok(
                    n == 5,
                    format!(
                        "five nodes, built by the blackboard, the inspector and the quick-add ({n})"
                    ),
                );
            });
            // Wires: color -> mul.a, property -> mul.b, mul -> saturate, saturate -> out.
            let prop = w
                .resource::<GraphEditor>()
                .current()
                .and_then(|s| {
                    s.graph
                        .nodes
                        .iter()
                        .find(|n| matches!(&n.op, prism_nodes::Op::Property(_)))
                        .map(|n| n.id.clone())
                })
                .unwrap_or_default();
            let sat = w
                .resource::<GraphEditor>()
                .current()
                .and_then(|s| {
                    s.graph
                        .nodes
                        .iter()
                        .find(|n| {
                            n.op.name().eq_ignore_ascii_case("saturate")
                                || n.id.contains("saturate")
                        })
                        .map(|n| n.id.clone())
                })
                .unwrap_or_else(|| "saturate".into());
            w.insert_resource(U7Ids { prop, sat });
        }),
    );
    for (from, to) in [
        (("color", "out"), ("mul", "a")),
        (("@prop", "out"), ("mul", "b")),
        (("mul", "out"), ("@sat", "x")),
        (("@sat", "out"), ("out", "base_color")),
    ] {
        add(
            24,
            Box::new(move |w| {
                let ids = w.resource::<U7Ids>().clone();
                let name = |n: &str| match n {
                    "@prop" => ids.prop.clone(),
                    "@sat" => ids.sat.clone(),
                    other => other.to_string(),
                };
                let c = canvas(w);
                let a = c.output_view(&name(from.0), from.1).unwrap_or(Vec2::ZERO);
                let b = c.input_view(&name(to.0), to.1).unwrap_or(Vec2::ZERO);
                drag(w, a, b);
            }),
        );
    }
    add(
        40,
        Box::new(|w| {
            let (wired, ok) = {
                let s = w.resource::<GraphEditor>().current();
                let wired = s.map_or(0, |s| {
                    s.graph
                        .nodes
                        .iter()
                        .map(|n| {
                            n.inputs.0.iter().filter(|p| matches!(p.wire, Wire::From(..))).count()
                        })
                        .sum::<usize>()
                });
                (wired, s.is_some_and(|s| s.ok))
            };
            with_script(w, |s, _| {
                s.ok(
                    wired >= 4 && ok,
                    format!("the five nodes are wired and the graph compiles ({wired} wires)"),
                );
            });
            shot(w, "u7-workspace-built");
        }),
    );
}

/// The ids the U7 phase wires.
#[derive(Resource, Clone)]
struct U7Ids {
    prop: String,
    sat: String,
}

/// A graph with a type error on `out.roughness` (a Color into an f32), for the drawer's picture.
const U7_BROKEN: &str = r#"Graph(
    version: 1, kind: Surface, contract: "surface@1", name: "u7_broken", host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 2.0))],
    nodes: [
        (id: "k", op: Const(Rgba(1.0, 0.0, 0.0, 1.0)), at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("k")), at: (300, 0)),
    ],
)
"#;

/// The pictures of the workspace (`PRISM_INSPECTOR_SHOTS=<folder>`): the texture chain of the
/// mockup, the inspector on a node, on the graph and on a wire, a blackboard row in the air, the
/// main preview with a pinned node, the drawer with a problem, the peek and a narrow window.
/// Session U8: the authoring flow in a real window, with real keys where a key is the point.
/// Writes the `u8-*` pictures when `PRISM_INSPECTOR_SHOTS` is set.
fn open_from_file(w: &mut World, path: &str) {
    let root = std::env::var("BEVY_ASSET_ROOT").unwrap_or_else(|_| ".".into());
    let file = std::path::Path::new(&root).join("assets").join(path);
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let g = prism_nodes::parse(&text).expect("the graph parses");
    w.write_message(NodesPanelCommand::OpenGraph { path: path.into(), graph: Box::new(g) });
}

fn u8_authoring(add: &mut dyn FnMut(u32, Step)) {
    use bevy_prism::inspector::widgets::node_canvas::palette::PaletteRequest;
    use bevy_prism::inspector_core::graph::Source;
    let view_home = |w: &mut World| {
        let v = viewport(w).unwrap();
        if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
            c.request_frame_all();
        }
    };
    // The rock, as authored, then Tidy.
    add(
        4,
        Box::new(move |w| {
            open_from_file(w, ROCK);
            w.write_message(PreviewCommand::SetEnabled(true));
            w.write_message(PreviewCommand::SetContinuous(true));
        }),
    );
    add(
        150,
        Box::new(move |w| {
            clear_toasts(w);
            view_home(w);
        }),
    );
    // (250: the move takes 220 ms of real time, however fast the frames are.)
    add(
        250,
        Box::new(|w| {
            clear_toasts(w);
            shot(w, "u8-tidy-before-rock");
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.tidy_request = Some(false);
            }
        }),
    );
    // Mid-animation and at the end.
    add(
        100,
        Box::new(move |w| {
            clear_toasts(w);
            let (n, overlaps) = {
                let v = viewport(w).unwrap();
                let c = w.get::<NodeCanvas>(v).unwrap();
                let mut overlaps = 0;
                for (i, a) in c.boxes.iter().enumerate() {
                    for b in &c.boxes[i + 1..] {
                        let o = a.rect(false).intersect(b.rect(false));
                        if !o.is_empty() && o.width() * o.height() > 1.0 {
                            overlaps += 1;
                        }
                    }
                }
                (c.boxes.len(), overlaps)
            };
            with_script(w, |s, _| {
                s.ok(
                    n > 60 && overlaps == 0,
                    format!("Tidy leaves the rock's {n} nodes with no overlap ({overlaps})"),
                );
            });
            view_home(w);
        }),
    );
    add(
        40,
        Box::new(|w| {
            shot(w, "u8-tidy-after-rock");
            // One undo step puts the authored layout back.
            w.write_message(NodesPanelCommand::Undo);
        }),
    );
    // The texture chain: scrambled, then Tidy.
    add(
        4,
        Box::new(move |w| {
            open_from_file(w, CHAIN);
        }),
    );
    add(
        150,
        Box::new(move |w| {
            clear_toasts(w);
            let nodes: Vec<(String, (f32, f32))> = {
                let g = &w.resource::<GraphEditor>().current().unwrap().graph;
                g.nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        (
                            n.id.clone(),
                            (
                                40.0 + (i % 4) as f32 * 120.0,
                                30.0 + (i / 2) as f32 * 120.0 + (i % 2) as f32 * 40.0,
                            ),
                        )
                    })
                    .collect()
            };
            w.write_message(NodesPanelCommand::Move { nodes, is_final: true });
        }),
    );
    add(
        20,
        Box::new(move |w| {
            view_home(w);
        }),
    );
    add(
        60,
        Box::new(|w| {
            clear_toasts(w);
            shot(w, "u8-tidy-before-chain");
            // Shift + T, the key: Shift goes down in this step, T in the next.
            key(w, KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed);
        }),
    );
    add(
        3,
        Box::new(|w| {
            tap(w, KeyCode::KeyT, Key::Character("T".into()));
        }),
    );
    add(
        300,
        Box::new(|w| {
            key(w, KeyCode::ShiftLeft, Key::Shift, ButtonState::Released);
        }),
    );
    add(
        4,
        Box::new(move |w| {
            let last = w
                .resource::<GraphEditor>()
                .current()
                .and_then(|s| s.history_labels().0.last().cloned());
            let tidied = last.as_deref().is_some_and(|l| l.starts_with("Tidy"));
            let (moved, worst) = {
                let v = viewport(w).unwrap();
                let c = w.get::<NodeCanvas>(v).unwrap();
                let g = &w.resource::<GraphEditor>().current().unwrap().graph;
                let worst = c
                    .boxes
                    .iter()
                    .filter_map(|b| {
                        g.node(&b.id).map(|n| (b.pos - Vec2::new(n.at.0, n.at.1)).length())
                    })
                    .fold(0.0_f32, f32::max);
                (worst < 0.5, worst)
            };
            with_script(w, |s, _| {
                s.ok(
                    tidied && moved,
                    format!(
                        "Shift+T tidied the chain (one step) and the boxes are where the model put them (tidied {tidied}, worst {worst}, last step {last:?})"
                    ),
                );
            });
            view_home(w);
        }),
    );
    add(
        40,
        Box::new(|w| {
            shot(w, "u8-tidy-after-chain");
        }),
    );
    // Group, note, mute, then the quick-add with a dropped wire.
    add(
        8,
        Box::new(|w| {
            w.write_message(NodesPanelCommand::Group {
                nodes: vec!["sample".into(), "blend".into()],
                title: "Albedo".into(),
            });
            w.write_message(NodesPanelCommand::SetGroup {
                index: 0,
                title: None,
                color: Some(Some("#e0a43a".into())),
            });
            let at = {
                let g = &w.resource::<GraphEditor>().current().unwrap().graph;
                g.node("blend").map_or((0.0, 0.0), |n| n.at)
            };
            w.write_message(NodesPanelCommand::AddComment {
                at: (at.0 + 232.0, at.1 - 170.0),
                size: (208.0, 96.0),
                text: "Compare\nThe overlay darkens the bricks. Press M on a node to mute it and compare.".into(),
            });
            w.write_message(NodesPanelCommand::SetMute {
                nodes: vec!["normal".into()],
                mute: true,
            });
            w.write_message(NodesPanelCommand::AddOp {
                op: prism_nodes::Op::Time,
                label: None,
                at: (-300.0, 520.0),
            });
        }),
    );
    add(
        30,
        Box::new(move |w| {
            let ok = {
                let g = &w.resource::<GraphEditor>().current().unwrap().graph;
                g.node("normal").is_some_and(|n| n.mute)
                    && g.groups.iter().any(|x| x.title == "Albedo")
                    && g.comments.iter().any(|x| x.text.starts_with("Compare"))
            };
            with_script(w, |s, _| {
                s.ok(ok, "a muted node, a group and a note were authored");
            });
            view_home(w);
            // The group selected shows its color dots.
            let albedo = w
                .resource::<GraphEditor>()
                .current()
                .and_then(|s| s.graph.groups.iter().position(|g| g.title == "Albedo"));
            w.write_message(NodesPanelCommand::SelectGroup { index: albedo });
        }),
    );
    add(
        40,
        Box::new(|w| {
            clear_toasts(w);
            shot(w, "u8-group-note-mute");
            w.write_message(NodesPanelCommand::Select {
                nodes: vec!["normal".into()],
                extend: false,
            });
        }),
    );
    add(
        30,
        Box::new(|w| {
            shot(w, "u8-inspector-header");
            // The quick-add, from the Time node's output, the way a dropped wire opens it.
            let time = {
                let g = &w.resource::<GraphEditor>().current().unwrap().graph;
                g.nodes.iter().find(|n| n.op == prism_nodes::Op::Time).map(|n| n.id.clone())
            };
            let v = viewport(w).unwrap();
            let palette = w.get::<NodeCanvas>(v).unwrap().palette;
            if let (Some(time), Some(mut p)) = (time, w.get_mut::<Palette>(palette)) {
                p.open_at(PaletteRequest {
                    at: Vec2::new(-80.0, 520.0),
                    view: Vec2::new(60.0, 280.0),
                    from: Some(Source::new(&time, "out")),
                    ty: Some(prism_nodes::Ty::F32),
                });
            }
        }),
    );
    add(
        8,
        Box::new(|w| {
            type_in_palette(w, "lerp");
        }),
    );
    add(
        30,
        Box::new(|w| {
            let (ok, why) = {
                let mut q = w.query::<&Palette>();
                let p = q.iter(w).next().unwrap();
                (
                    p.picked().is_some_and(|i| i.key == "op:Mix")
                        && p.picked_hit().is_some_and(|h| h.connects.as_deref() == Some("t")),
                    p.picked().map(|i| i.key.clone()),
                )
            };
            with_script(w, |s, _| {
                s.ok(ok, format!("lerp finds Mix and it connects to t ({why:?})"));
            });
            shot(w, "u8-quick-add");
        }),
    );
    add(
        6,
        Box::new(|w| {
            tap(w, KeyCode::Enter, Key::Enter);
        }),
    );
    add(
        20,
        Box::new(|w| {
            let ok = {
                let g = &w.resource::<GraphEditor>().current().unwrap().graph;
                g.nodes.iter().any(|n| {
                    n.op == prism_nodes::Op::Mix
                        && matches!(n.inputs.get("t").map(|p| &p.wire), Some(Wire::From(..)))
                })
            };
            with_script(w, |s, _| {
                s.ok(ok, "Enter added a Mix with the Time wire on its t");
            });
            // A typed number: `0.5` is a Const.
            let v = viewport(w).unwrap();
            let palette = w.get::<NodeCanvas>(v).unwrap().palette;
            if let Some(mut p) = w.get_mut::<Palette>(palette) {
                p.open_at(PaletteRequest {
                    at: Vec2::new(-80.0, 700.0),
                    view: Vec2::new(60.0, 280.0),
                    from: None,
                    ty: None,
                });
            }
        }),
    );
    add(
        8,
        Box::new(|w| {
            type_in_palette(w, "0.5");
        }),
    );
    add(
        6,
        Box::new(|w| {
            tap(w, KeyCode::Enter, Key::Enter);
        }),
    );
    add(
        20,
        Box::new(|w| {
            let ok = {
                let g = &w.resource::<GraphEditor>().current().unwrap().graph;
                g.nodes.iter().any(|n| n.op == prism_nodes::Op::Const(Lit::F32(0.5)))
            };
            with_script(w, |s, _| {
                s.ok(ok, "typing 0.5 made a Const");
            });
            // F1 on the selected node, then `?`.
            tap(w, KeyCode::F1, Key::F1);
        }),
    );
    add(
        20,
        Box::new(|w| {
            let open = {
                let v = viewport(w).unwrap();
                w.get::<NodeCanvas>(v).is_some_and(|c| c.docs_shown)
            };
            with_script(w, |s, _| {
                s.ok(open, "F1 opened the documentation");
            });
            shot(w, "u8-docs");
            tap(w, KeyCode::Escape, Key::Escape);
        }),
    );
    add(
        10,
        Box::new(|w| {
            key(w, KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed);
        }),
    );
    add(
        3,
        Box::new(|w| {
            tap(w, KeyCode::Slash, Key::Character("?".into()));
        }),
    );
    add(
        3,
        Box::new(|w| {
            key(w, KeyCode::ShiftLeft, Key::Shift, ButtonState::Released);
        }),
    );
    add(
        20,
        Box::new(|w| {
            let open = {
                let v = viewport(w).unwrap();
                w.get::<NodeCanvas>(v).is_some_and(|c| c.shortcuts_open)
            };
            with_script(w, |s, _| {
                s.ok(open, "? opened the shortcuts overlay");
            });
            shot(w, "u8-shortcuts");
            tap(w, KeyCode::Escape, Key::Escape);
        }),
    );
    // A problem with a Fix button: a swizzle mask that mixes the two sets.
    add(
        10,
        Box::new(|w| {
            let g = prism_nodes::parse(U8_SWIZZLE).expect("parses");
            w.write_message(NodesPanelCommand::OpenGraph {
                path: "materials/graph_preview/texture_chain.pgraph".into(),
                graph: Box::new(g),
            });
        }),
    );
    add(
        90,
        Box::new(|w| {
            clear_toasts(w);
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.set_view(1.0, Vec2::new(120.0, 60.0));
            }
            w.write_message(NodesPanelCommand::Select { nodes: vec!["bad".into()], extend: false });
            w.write_message(NodesUiCommand::DrawerTab(
                bevy_prism::inspector::panels::nodes::WsDrawerTab::Problems,
            ));
        }),
    );
    add(
        40,
        Box::new(|w| {
            shot(w, "u8-fix-button");
        }),
    );
    add(
        6,
        Box::new(|w| {
            // The fix button's command is the one the drawer sends.
            w.write_message(NodesPanelCommand::SetOp {
                node: "bad".into(),
                op: prism_nodes::Op::Swizzle("xy".into()),
            });
        }),
    );
    add(
        30,
        Box::new(|w| {
            let fixed = {
                let s = w.resource::<GraphEditor>().current().unwrap();
                s.diagnostics.iter().all(|d| d.node.as_deref() != Some("bad"))
            };
            with_script(w, |s, _| {
                s.ok(fixed, "Fix: use xy clears the swizzle problem");
            });
            w.write_message(PreviewCommand::SetContinuous(false));
        }),
    );
}

const U8_SWIZZLE: &str = r#"Graph(
    version: 1, kind: Surface, contract: "surface@1", name: "u8_swizzle", host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [Param(name: "tint", ty: Color, default: Rgba(0.8, 0.4, 0.2, 1.0))],
    nodes: [
        (id: "tint", op: Property("tint"), at: (0, 40)),
        (id: "rgb", op: Swizzle("rgb"), in: (v: From("tint", "rgba")), at: (264, 40)),
        (id: "bad", op: Swizzle("xg"), in: (v: From("rgb")), at: (528, 40)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("rgb"), roughness: From("bad")), at: (792, 0)),
    ],
)
"#;

fn u7_pictures(add: &mut dyn FnMut(u32, Step)) {
    use bevy_prism::inspector::panels::nodes::blackboard::BlackboardRow;
    use bevy_prism::inspector::panels::nodes::{InspectorTab, WsDrawerTab};
    use bevy_prism::inspector_core::graph::Target;
    add(
        4,
        Box::new(|w| {
            w.write_message(NodesPanelCommand::Open { path: CHAIN.into() });
            w.write_message(PreviewCommand::SetEnabled(true));
            w.write_message(PreviewCommand::SetContinuous(true));
        }),
    );
    // The first open of a graph with no saved view: the canvas fits it (Home), with margins.
    add(
        150,
        Box::new(|w| {
            clear_toasts(w);
            // (The canvas remembers the view this graph had in the earlier phases: Home.)
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.request_frame_all();
            }
            w.write_message(NodesUiCommand::DrawerTab(WsDrawerTab::Problems));
            w.write_message(NodesPanelCommand::Select {
                nodes: vec!["blend".into()],
                extend: false,
            });
        }),
    );
    add(
        60,
        Box::new(|w| {
            clear_toasts(w);
            shot(w, "u7-workspace-texture-chain");
        }),
    );
    add(
        40,
        Box::new(|w| {
            shot(w, "u7-inspector-node");
            w.write_message(NodesUiCommand::InspectorTab(InspectorTab::Graph));
        }),
    );
    add(
        20,
        Box::new(|w| {
            shot(w, "u7-inspector-graph");
            w.write_message(NodesUiCommand::InspectorTab(InspectorTab::Node));
            w.write_message(NodesPanelCommand::SelectWires {
                wires: vec![Target::new("out", "base_color")],
                extend: false,
            });
        }),
    );
    add(
        30,
        Box::new(|w| {
            shot(w, "u7-inspector-wire");
            w.write_message(NodesPanelCommand::Select {
                nodes: vec!["blend".into()],
                extend: false,
            });
            w.write_message(PreviewCommand::PreviewNode { node: Some("blend".into()) });
        }),
    );
    add(
        90,
        Box::new(|w| {
            clear_toasts(w);
            shot(w, "u7-main-preview");
            w.write_message(PreviewCommand::PreviewNode { node: None });
        }),
    );
    // A blackboard row in the air: the ghost follows the pointer over the canvas.
    let row_at = |w: &mut World| {
        find::<BlackboardRow>(w, |r| r.name == "tint")
            .map_or(Vec2::ZERO, |e| ui_center(w, e) - Vec2::new(70.0, 0.0))
    };
    add(
        20,
        Box::new(move |w| {
            let p = row_at(w);
            real_move(w, p);
            w.insert_resource(DragStart(p));
        }),
    );
    add(
        3,
        Box::new(|w| {
            let p = w.resource::<DragStart>().0;
            real_button(w, p, PointerButton::Primary, true);
        }),
    );
    for k in 1..=6 {
        add(
            3,
            Box::new(move |w| {
                let a = w.resource::<DragStart>().0;
                let b = canvas_origin(w) + canvas(w).size * Vec2::new(0.45, 0.62);
                real_move(w, a + (b - a) * (k as f32 / 6.0));
            }),
        );
    }
    add(
        12,
        Box::new(|w| {
            shot(w, "u7-blackboard-drag");
        }),
    );
    add(
        6,
        Box::new(|w| {
            let at = w.get_resource::<RealAt>().map_or(Vec2::ZERO, |p| p.0);
            real_button(w, at, PointerButton::Primary, false);
        }),
    );
    // The drawer with a problem.
    add(
        20,
        Box::new(|w| {
            w.write_message(NodesPanelCommand::Undo);
            let g = prism_nodes::parse(U7_BROKEN).expect("parses");
            w.write_message(NodesPanelCommand::OpenGraph {
                path: "materials/graph_preview/texture_chain.pgraph".into(),
                graph: Box::new(g),
            });
        }),
    );
    add(
        90,
        Box::new(|w| {
            clear_toasts(w);
            let v = viewport(w).unwrap();
            if let Some(mut c) = w.get_mut::<NodeCanvas>(v) {
                c.set_view(1.0, Vec2::new(120.0, 60.0));
            }
            shot(w, "u7-drawer-problem");
        }),
    );
    // The peek: the workspace out of the way.
    add(
        12,
        Box::new(|w| {
            w.write_message(NodesUiCommand::Peek(true));
        }),
    );
    add(
        20,
        Box::new(|w| {
            shot(w, "u7-peek");
            w.write_message(NodesUiCommand::Peek(false));
        }),
    );
    // A narrow window.
    add(
        12,
        Box::new(|w| {
            let mut q = w.query_filtered::<&mut Window, With<bevy::window::PrimaryWindow>>();
            for mut win in q.iter_mut(w) {
                win.resolution.set(1280.0, 800.0);
            }
        }),
    );
    add(
        60,
        Box::new(|w| {
            clear_toasts(w);
            shot(w, "u7-narrow-1280");
            let mut q = w.query_filtered::<&mut Window, With<bevy::window::PrimaryWindow>>();
            for mut win in q.iter_mut(w) {
                win.resolution.set(1400.0, 860.0);
            }
            w.write_message(PreviewCommand::SetContinuous(false));
        }),
    );
    add(30, Box::new(|_| {}));
}
