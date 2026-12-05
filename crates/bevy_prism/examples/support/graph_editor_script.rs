//! The script of the `graph_editor` example: with `--features inspector` and
//! `PRISM_INSPECTOR_CHECK=1` it drives the shader graph editor through the widgets' real events
//! and checks **by pixels** that the material changes:
//!
//! 1. the Nodes tab lists the `.pgraph`, and opening it shows its properties;
//! 2. the canvas overlay opens on the graph (a grey sphere);
//! 3. a right click on empty canvas opens the palette, `color` + `Enter` adds a Color node;
//! 4. its value is set (the node's controls are G6's: a command here);
//! 5. a wire dragged from its output to empty canvas opens the palette filtered by the type;
//!    `mul` + `Enter` adds a Mul node connected to it;
//! 6. a wire dragged from the Mul to `base_color` replaces the one from the property: the
//!    material turns red (the shader was rebuilt from the edited graph);
//! 7. five Cmd+Z bring the grey sphere back, **exactly**; five Cmd+Shift+Z the red one;
//! 8. `Esc` closes the overlay.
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
use bevy_prism::example::{ExampleCaptureCamera, ExampleCaptures, mean_color, world_to_capture};
use bevy_prism::inspector::panels::nodes::{NodesUi, NodesUiCommand};
use bevy_prism::inspector::widgets::{NodeCanvas, Palette};
use bevy_prism::inspector::{InspectorUiCommand, Panel};
use bevy_prism::inspector_core::graph::{GraphEditor, NodesPanelCommand};
use prism_nodes::{Lit, Wire};

pub const GRAPH: &str = "materials/graph_editor.pgraph";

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
            enabled: std::env::var("PRISM_INSPECTOR_CHECK").is_ok_and(|v| v == "1"),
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

/// A right click at `pos`.
fn right_click(world: &mut World, pos: Vec2) {
    press(world, pos, PointerButton::Secondary);
    click(world, pos, PointerButton::Secondary, false);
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

fn build(s: &mut EditorScript) {
    let mut add = |wait: u32, f: Step| s.steps.push_back((wait, f));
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
    // 3. Right click on empty canvas, `color`, Enter.
    add(
        6,
        Box::new(|w| {
            let c = canvas(w);
            let spot = c.size * Vec2::new(0.12, 0.62);
            right_click(w, spot);
        }),
    );
    add(
        16,
        Box::new(|w| {
            let open = w.query::<&Palette>().iter(w).any(|p| p.open);
            with_script(w, |s, _| s.ok(open, "a right click opens the palette"));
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
    // 6. mul.out -> out.base_color replaces the wire from the property.
    add(
        6,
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
        2,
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
    add(2, Box::new(release_modifiers));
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
    // 8. Esc closes the overlay.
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
                s.ok(closed, "Esc closed the overlay");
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
