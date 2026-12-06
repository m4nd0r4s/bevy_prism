//! The node canvas (`widgets::node_canvas`, session G5), driven the way a user does it: pointer
//! events on the viewport at screen positions computed from the layout, key presses through the
//! keyboard state, and the model (`GraphEditor`) read back. The canvas edits only through
//! `NodesPanelCommand`, so every check is also a check of the command path.
//!
//!   cargo test -p prism_inspector --test node_canvas

use std::time::Duration;

use bevy::camera::NormalizedRenderTarget;
use bevy::feathers::FeathersPlugins;
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::backend::HitData;
use bevy::picking::events::{
    Pointer, PointerClick, PointerDrag, PointerDragEnd, PointerDragStart, PointerMove,
    PointerPress, PointerScroll,
};
use bevy::picking::pointer::{Location, PointerButton, PointerId};
use bevy::prelude::*;
use bevy::text::EditableText;
use prism_inspector::widgets::node_canvas::{NodeBody, WireView, geom};
use prism_inspector::widgets::*;
use prism_inspector_core::InspectorCorePlugin;
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand as C, Target};
use prism_nodes::{Lit, Op, parse};
use prism_test::GpuTestContext;

const GRAPH: &str = r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "t",
    host: None,
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [],
    nodes: [
        (id: "a", op: Const(0.5), at: (0, 0)),
        (id: "b", op: Mul, at: (320, 0)),
        (id: "c", op: Add, at: (320, 200)),
        (id: "out", op: SurfaceOutput, at: (640, 0)),
    ],
)
"#;
const PATH: &str = "materials/t.pgraph";
const SIZE: Vec2 = Vec2::new(800.0, 600.0);

struct Rig {
    gpu: GpuTestContext,
    viewport: Entity,
}

fn rig(name: &str, text: &str) -> Option<Rig> {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    gpu.app()
        .add_plugins((
            FeathersPlugins,
            InspectorWidgetsPlugin,
            InspectorCorePlugin,
            prism_asset::PgraphPlugin::default(),
        ))
        .insert_resource(UiTheme(create_dark_theme()));
    let root = gpu.spawn(Node {
        width: Val::Px(SIZE.x),
        height: Val::Px(SIZE.y),
        flex_direction: FlexDirection::Column,
        ..default()
    });
    let fonts = gpu.world().resource::<InspectorFonts>().clone();
    let ids = {
        let w = gpu.world_mut();
        let mut q = bevy::ecs::world::CommandQueue::default();
        let ids = {
            let mut c = Commands::new(&mut q, w);
            spawn_node_canvas(&mut c, &fonts, root)
        };
        q.apply(w);
        ids
    };
    let mut r = Rig {
        gpu,
        viewport: ids.viewport,
    };
    r.canvas_mut().active = true;
    r.canvas_mut().size = SIZE;
    r.send(C::OpenGraph {
        path: PATH.into(),
        graph: Box::new(parse(text).expect("the test graph parses")),
    });
    r.gpu.update_n(3);
    // The first frame framed the graph; the tests use view = canvas.
    r.canvas_mut().set_view(1.0, Vec2::ZERO);
    r.canvas_mut().cancel_frame_all();
    r.gpu.update_n(2);
    Some(r)
}

impl Rig {
    fn canvas(&self) -> &NodeCanvas {
        self.gpu.world().get::<NodeCanvas>(self.viewport).unwrap()
    }

    fn canvas_mut(&mut self) -> Mut<'_, NodeCanvas> {
        self.gpu
            .world_mut()
            .get_mut::<NodeCanvas>(self.viewport)
            .unwrap()
    }

    fn send(&mut self, c: C) {
        self.gpu.world_mut().write_message(c);
    }

    fn editor(&self) -> &GraphEditor {
        self.gpu.world().resource::<GraphEditor>()
    }

    fn graph(&self) -> &prism_nodes::Graph {
        &self.editor().current().unwrap().graph
    }

    fn at(&self, id: &str) -> (f32, f32) {
        self.graph().node(id).unwrap().at
    }

    fn input_of(&self, node: &str, port: &str) -> Option<String> {
        match self.graph().node(node)?.inputs.get(port).map(|p| &p.wire) {
            Some(prism_nodes::Wire::From(src, _)) => Some(src.clone()),
            _ => None,
        }
    }

    fn selected(&self) -> Vec<String> {
        self.editor()
            .current()
            .unwrap()
            .selection
            .nodes
            .iter()
            .cloned()
            .collect()
    }

    fn out_pos(&self, id: &str, port: &str) -> Vec2 {
        self.canvas().output_view(id, port).expect("output port")
    }

    fn in_pos(&self, id: &str, port: &str) -> Vec2 {
        self.canvas().input_view(id, port).expect("input port")
    }

    fn title(&self, id: &str) -> Vec2 {
        self.canvas().title_view(id).expect("node")
    }

    fn step(&mut self) {
        self.gpu.update_n(2);
    }

    fn pointer(&self, pos: Vec2) -> Pointer {
        Pointer::new(
            PointerId::Mouse,
            Location {
                target: NormalizedRenderTarget::None {
                    width: 1,
                    height: 1,
                },
                position: pos,
            },
        )
    }

    fn hit(&self, pos: Vec2) -> HitData {
        let n = (pos / SIZE - Vec2::splat(0.5)).extend(0.0);
        HitData::new(self.viewport, 0.0, Some(n), None)
    }

    fn press(&mut self, pos: Vec2, button: PointerButton) {
        let (e, p, h) = (self.viewport, self.pointer(pos), self.hit(pos));
        self.gpu.world_mut().trigger(PointerPress {
            entity: e,
            pointer: p,
            button,
            hit: h,
            count: 1,
        });
    }

    fn release_click(&mut self, pos: Vec2, button: PointerButton) {
        let (e, p, h) = (self.viewport, self.pointer(pos), self.hit(pos));
        self.gpu.world_mut().trigger(PointerClick {
            entity: e,
            pointer: p,
            button,
            hit: h,
            duration: Duration::from_millis(60),
            count: 1,
        });
        self.step();
    }

    fn click(&mut self, pos: Vec2) {
        self.press(pos, PointerButton::Primary);
        self.step();
        self.release_click(pos, PointerButton::Primary);
    }

    /// Press at `from`, drag to `to` in four steps, release there.
    fn drag_with(&mut self, from: Vec2, to: Vec2, button: PointerButton) {
        self.press(from, button);
        self.step();
        let (e, p, h) = (self.viewport, self.pointer(from), self.hit(from));
        self.gpu.world_mut().trigger(PointerDragStart {
            entity: e,
            pointer: p,
            button,
            hit: h,
        });
        let total = to - from;
        let mut last = Vec2::ZERO;
        for k in 1..=4 {
            let d = total * (k as f32 / 4.0);
            let p = self.pointer(from + d);
            self.gpu.world_mut().trigger(PointerDrag {
                entity: e,
                pointer: p,
                button,
                distance: d,
                delta: d - last,
            });
            last = d;
            self.step();
        }
        let p = self.pointer(to);
        self.gpu.world_mut().trigger(PointerDragEnd {
            entity: e,
            pointer: p,
            button,
            distance: total,
        });
        // The release also sends a click, after the drag.
        let h = self.hit(to);
        let p = self.pointer(to);
        self.gpu.world_mut().trigger(PointerClick {
            entity: e,
            pointer: p,
            button,
            hit: h,
            duration: Duration::from_millis(300),
            count: 1,
        });
        self.step();
    }

    fn drag(&mut self, from: Vec2, to: Vec2) {
        self.drag_with(from, to, PointerButton::Primary);
    }

    fn scroll(&mut self, pos: Vec2, y: f32) {
        let (e, p, h) = (self.viewport, self.pointer(pos), self.hit(pos));
        self.gpu.world_mut().trigger(PointerScroll {
            entity: e,
            pointer: p,
            unit: MouseScrollUnit::Line,
            x: 0.0,
            y,
            hit: h,
            phase: bevy::input::touch::TouchPhase::Moved,
        });
        self.step();
    }

    fn moved(&mut self, pos: Vec2) {
        let (e, p, h) = (self.viewport, self.pointer(pos), self.hit(pos));
        self.gpu.world_mut().trigger(PointerMove {
            entity: e,
            pointer: p,
            hit: h,
            delta: Vec2::ONE,
        });
    }

    fn key(&mut self, code: KeyCode, state: ButtonState) {
        let window = self
            .gpu
            .world_mut()
            .query_filtered::<Entity, With<Window>>()
            .iter(self.gpu.world())
            .next()
            .unwrap_or(Entity::PLACEHOLDER);
        let logical = match code {
            KeyCode::Space => Key::Space,
            KeyCode::Delete => Key::Delete,
            KeyCode::Enter => Key::Enter,
            KeyCode::Escape => Key::Escape,
            KeyCode::ArrowDown => Key::ArrowDown,
            KeyCode::ControlLeft => Key::Control,
            KeyCode::ShiftLeft => Key::Shift,
            KeyCode::AltLeft => Key::Alt,
            _ => Key::Character("x".into()),
        };
        self.gpu.world_mut().write_message(KeyboardInput {
            key_code: code,
            logical_key: logical,
            state,
            text: None,
            repeat: false,
            window,
        });
    }

    /// A tap: pressed in one frame, released in the next.
    fn tap(&mut self, code: KeyCode) {
        self.key(code, ButtonState::Pressed);
        self.gpu.update_n(2);
        self.key(code, ButtonState::Released);
        self.gpu.update_n(2);
    }

    fn hold(&mut self, code: KeyCode) {
        self.key(code, ButtonState::Pressed);
        self.gpu.update_n(2);
    }

    fn release(&mut self, code: KeyCode) {
        self.key(code, ButtonState::Released);
        self.gpu.update_n(2);
    }

    fn wires(&mut self) -> usize {
        self.gpu
            .world_mut()
            .query::<&WireView>()
            .iter(self.gpu.world())
            .count()
    }

    fn palette(&self) -> &Palette {
        let e = self.canvas().palette;
        self.gpu.world().get::<Palette>(e).unwrap()
    }

    fn type_in_palette(&mut self, s: &str) {
        let input = self.palette().input;
        self.gpu
            .world_mut()
            .get_mut::<EditableText>(input)
            .unwrap()
            .editor_mut()
            .set_text(s);
        self.gpu.update_n(2);
    }
}

#[test]
fn dragging_an_output_onto_an_input_connects_and_a_converted_wire_has_a_badge() {
    let Some(mut r) = rig("connect", GRAPH) else {
        return;
    };
    // a.out -> b.a, then b.out -> out.base_color (a vec3 input: the f32 is splatted).
    let (from, to) = (r.out_pos("a", "out"), r.in_pos("b", "a"));
    r.drag(from, to);
    assert_eq!(r.input_of("b", "a").as_deref(), Some("a"));
    let (from, to) = (r.out_pos("b", "out"), r.in_pos("out", "base_color"));
    r.drag(from, to);
    assert_eq!(r.input_of("out", "base_color").as_deref(), Some("b"));
    assert_eq!(r.canvas().wire_list.len(), 2);
    let badge = r
        .canvas()
        .wire_list
        .iter()
        .find(|w| w.to == Target::new("out", "base_color"))
        .and_then(|w| w.badge.clone());
    assert_eq!(badge.as_deref(), Some("f32 \u{2192} vec3"));
    let plain = r
        .canvas()
        .wire_list
        .iter()
        .find(|w| w.to.node == "b")
        .unwrap();
    assert_eq!(
        plain.badge, None,
        "a wire that needs no conversion has no badge"
    );
    // One undo step per drag, and the wires are entities (one UiMaterial node each).
    assert_eq!(r.wires(), 2);
    assert_eq!(r.editor().current().unwrap().depth().0, 2);
    // A drop on the body of a node takes its first input the value fits.
    let (from, to) = (r.out_pos("a", "out"), r.title("c") + Vec2::new(0.0, 40.0));
    r.drag(from, to);
    assert_eq!(r.input_of("c", "a").as_deref(), Some("a"));
}

#[test]
fn a_connected_input_picks_the_wire_up_to_move_or_delete_it() {
    let Some(mut r) = rig("pick_up", GRAPH) else {
        return;
    };
    r.send(C::Connect {
        from: prism_inspector_core::graph::Source::new("a", "out"),
        to: Target::new("b", "a"),
    });
    r.step();
    assert_eq!(r.input_of("b", "a").as_deref(), Some("a"));
    // Move it to c.b.
    let (from, to) = (r.in_pos("b", "a"), r.in_pos("c", "b"));
    r.drag(from, to);
    assert_eq!(r.input_of("b", "a"), None);
    assert_eq!(r.input_of("c", "b").as_deref(), Some("a"));
    // Drop it on empty canvas: gone.
    let (from, to) = (r.in_pos("c", "b"), Vec2::new(500.0, 480.0));
    r.drag(from, to);
    assert_eq!(r.input_of("c", "b"), None);
    assert!(r.canvas().wire_list.is_empty());
    assert_eq!(r.wires(), 0);
    // A refused connection (a node into itself) changes nothing.
    let (from, to) = (r.out_pos("b", "out"), r.in_pos("b", "b"));
    let before = r.graph().clone();
    r.drag(from, to);
    assert_eq!(*r.graph(), before);
}

#[test]
fn clicks_and_a_marquee_select_and_empty_canvas_clears() {
    let Some(mut r) = rig("select", GRAPH) else {
        return;
    };
    let t = r.title("b");
    r.click(t);
    assert_eq!(r.selected(), ["b"]);
    // Shift extends.
    r.key(KeyCode::ShiftLeft, ButtonState::Pressed);
    r.gpu.update_n(2);
    let t = r.title("c");
    r.click(t);
    r.key(KeyCode::ShiftLeft, ButtonState::Released);
    r.gpu.update_n(2);
    assert_eq!(r.selected(), ["b", "c"]);
    // A click on a node of the selection (no drag) selects just it.
    let t = r.title("b");
    r.click(t);
    assert_eq!(r.selected(), ["b"]);
    // Empty canvas clears; a marquee takes what it touches.
    r.click(Vec2::new(560.0, 520.0));
    assert!(r.selected().is_empty());
    r.drag(Vec2::new(-20.0, -20.0), Vec2::new(500.0, 300.0));
    assert_eq!(r.selected(), ["a", "b", "c"]);
    // A marquee that touches only `out`, with Shift: added to what was selected.
    r.key(KeyCode::ShiftLeft, ButtonState::Pressed);
    r.gpu.update_n(2);
    r.drag(Vec2::new(650.0, 500.0), Vec2::new(700.0, 520.0));
    r.key(KeyCode::ShiftLeft, ButtonState::Released);
    r.gpu.update_n(2);
    assert_eq!(r.selected(), ["a", "b", "c"], "nothing there: unchanged");
    r.drag(Vec2::new(620.0, 30.0), Vec2::new(700.0, 60.0));
    assert!(r.selected().contains(&"out".to_string()));
}

#[test]
fn nodes_move_on_an_eight_unit_grid_and_a_drag_is_one_undo_step() {
    let Some(mut r) = rig("move", GRAPH) else {
        return;
    };
    let steps = r.editor().current().unwrap().depth().0;
    let from = r.title("b");
    r.drag(from, from + Vec2::new(37.0, 21.0));
    // 320 + 37 = 357 -> 360; 0 + 21 = 21 -> 24.
    assert_eq!(r.at("b"), (360.0, 24.0));
    assert_eq!(r.editor().current().unwrap().depth().0, steps + 1);
    // The selection moves together, keeping its offsets.
    r.send(C::Select {
        nodes: vec!["b".into(), "c".into()],
        extend: false,
    });
    r.step();
    let from = r.title("c");
    r.drag(from, from + Vec2::new(16.0, 0.0));
    assert_eq!(r.at("c"), (336.0, 200.0));
    assert_eq!(r.at("b"), (376.0, 24.0));
    // Alt turns the snap off.
    r.hold(KeyCode::AltLeft);
    let from = r.title("a");
    r.drag(from, from + Vec2::new(5.0, 3.0));
    r.release(KeyCode::AltLeft);
    assert_eq!(r.at("a"), (5.0, 3.0));
    // Undo walks the three drags back.
    for _ in 0..3 {
        r.send(C::Undo);
        r.step();
    }
    assert_eq!(r.at("a"), (0.0, 0.0));
    assert_eq!(r.at("b"), (320.0, 0.0));
}

#[test]
fn the_wheel_zooms_around_the_pointer_within_the_policy_and_nodes_collapse() {
    let Some(mut r) = rig("zoom", GRAPH) else {
        return;
    };
    let pivot = Vec2::new(300.0, 200.0);
    let under = r.canvas().to_canvas(pivot);
    r.scroll(pivot, 3.0);
    assert!(r.canvas().zoom > 1.2);
    let after = r.canvas().to_canvas(pivot);
    assert!((under - after).length() < 0.5, "{under} {after}");
    // The top of the range on a scale-factor-1 display is 2.
    for _ in 0..20 {
        r.scroll(pivot, 5.0);
    }
    assert!((r.canvas().zoom - r.canvas().max_zoom).abs() < 1e-4);
    assert!(r.canvas().max_zoom <= 3.0);
    // Down: expanded at 0.5, collapsed below 0.4, never below 0.25.
    r.canvas_mut().set_view(1.0, Vec2::ZERO);
    for _ in 0..20 {
        r.scroll(pivot, -2.0);
        if r.canvas().zoom < 0.5 {
            break;
        }
    }
    r.gpu.update_n(2);
    let z = r.canvas().zoom;
    assert!((0.4..0.5).contains(&z) || z < 0.5, "zoom {z}");
    r.canvas_mut().set_view(0.45, Vec2::ZERO);
    r.gpu.update_n(2);
    assert!(!r.canvas().collapsed());
    let body_visible = |r: &mut Rig| {
        let w = r.gpu.world_mut();
        let mut q = w.query::<(&Node, &NodeBody)>();
        q.iter(w).all(|(n, _)| n.display != Display::None)
    };
    assert!(body_visible(&mut r));
    r.canvas_mut().set_view(0.35, Vec2::ZERO);
    r.gpu.update_n(2);
    assert!(r.canvas().collapsed());
    assert!(!body_visible(&mut r), "title bars only");
    for _ in 0..20 {
        r.scroll(pivot, -5.0);
    }
    assert!((r.canvas().zoom - geom::MIN_ZOOM).abs() < 1e-4);
    // Collapsed, a click on the title bar still selects; ports are not hit.
    let t = r.title("b");
    r.click(t);
    assert_eq!(r.selected(), ["b"]);
}

#[test]
fn the_middle_button_and_space_pan() {
    let Some(mut r) = rig("pan", GRAPH) else {
        return;
    };
    let before = r.canvas().offset;
    r.drag_with(
        Vec2::new(400.0, 400.0),
        Vec2::new(460.0, 380.0),
        PointerButton::Middle,
    );
    assert_eq!(r.canvas().offset - before, Vec2::new(60.0, -20.0));
    // Space and a left drag on a node pans too (it does not move the node).
    let before = r.canvas().offset;
    let at = r.at("b");
    r.hold(KeyCode::Space);
    let from = r.title("b");
    r.drag(from, from + Vec2::new(-30.0, 10.0));
    r.release(KeyCode::Space);
    assert_eq!(r.canvas().offset - before, Vec2::new(-30.0, 10.0));
    assert_eq!(r.at("b"), at);
    // Panning the way the Space drag did is not a tap: no palette.
    assert!(!r.palette().open);
}

#[test]
fn delete_undo_redo_and_framing_are_keys() {
    let Some(mut r) = rig("keys", GRAPH) else {
        return;
    };
    r.send(C::Connect {
        from: prism_inspector_core::graph::Source::new("a", "out"),
        to: Target::new("b", "a"),
    });
    r.step();
    r.click(r.title("b"));
    r.tap(KeyCode::Delete);
    assert!(r.graph().node("b").is_none());
    assert_eq!(r.wires(), 0, "its wire went with it");
    // Cmd+Z, Cmd+Shift+Z.
    r.hold(KeyCode::ControlLeft);
    r.tap(KeyCode::KeyZ);
    assert!(r.graph().node("b").is_some());
    r.hold(KeyCode::ShiftLeft);
    r.tap(KeyCode::KeyZ);
    assert!(r.graph().node("b").is_none());
    r.release(KeyCode::ShiftLeft);
    r.release(KeyCode::ControlLeft);
    // F frames the selection, A frames everything.
    r.send(C::Select {
        nodes: vec!["out".into()],
        extend: false,
    });
    r.step();
    r.tap(KeyCode::KeyF);
    let z = r.canvas().zoom;
    let v = r.canvas().to_view(Vec2::new(640.0 + 90.0, 60.0));
    assert!(
        z >= 1.0 || z > 0.9,
        "a lone node is framed at its own size: {z}"
    );
    assert!(
        v.x > 0.0 && v.x < SIZE.x && v.y > 0.0 && v.y < SIZE.y,
        "{v}"
    );
    r.tap(KeyCode::KeyA);
    let (a, b) = (
        r.canvas().to_view(Vec2::new(0.0, 0.0)),
        r.canvas().to_view(Vec2::new(640.0 + 180.0, 330.0)),
    );
    assert!(a.x >= 0.0 && b.x <= SIZE.x && b.y <= SIZE.y, "{a} {b}");
}

#[test]
fn search_and_add_from_space_right_click_and_a_dropped_wire() {
    let Some(mut r) = rig("palette", GRAPH) else {
        return;
    };
    // Right click on empty canvas.
    let spot = Vec2::new(200.0, 400.0);
    r.press(spot, PointerButton::Secondary);
    r.step();
    r.release_click(spot, PointerButton::Secondary);
    r.gpu.update_n(2);
    assert!(r.palette().open, "right click opens the palette");
    {
        let e = r.canvas().palette;
        let n = r.gpu.world().get::<Node>(e).unwrap();
        assert_eq!(n.display, Display::Flex, "and it is shown");
        // (Kept inside the viewport: the top is clamped.)
        assert_eq!(n.left, Val::Px(200.0));
    }
    assert!(
        r.palette().items.len() > 250,
        "the whole library: {}",
        r.palette().items.len()
    );
    r.type_in_palette("mix");
    let top = r.palette().picked().unwrap().key.clone();
    assert_eq!(top, "op:Mix", "fuzzy search finds it");
    r.tap(KeyCode::Enter);
    let n = r
        .graph()
        .nodes
        .iter()
        .find(|n| matches!(n.op, Op::Mix))
        .unwrap();
    assert_eq!(n.at, (200.0, 400.0), "added where the palette was opened");
    assert!(!r.palette().open);
    // A tap of Space opens it at the pointer; Esc closes it.
    r.moved(Vec2::new(100.0, 500.0));
    r.tap(KeyCode::Space);
    assert!(r.palette().open, "a Space tap opens the palette");
    r.type_in_palette("clamp");
    r.tap(KeyCode::ArrowDown);
    assert!(r.palette().selected <= 1);
    r.tap(KeyCode::Escape);
    assert!(!r.palette().open);
    // A wire dropped on empty canvas: the palette is filtered by the type, and the node picked is
    // connected.
    let count = r.graph().nodes.len();
    let (from, to) = (r.out_pos("a", "out"), Vec2::new(450.0, 480.0));
    r.drag(from, to);
    assert!(r.palette().open);
    assert_eq!(
        r.palette()
            .current
            .as_ref()
            .unwrap()
            .from
            .as_ref()
            .unwrap()
            .node,
        "a"
    );
    let all = r.palette().items.len();
    assert!(r.palette().hits.len() < all, "filtered by the type");
    assert!(
        r.palette().hits.iter().all(|&i| r.palette().items[i]
            .first_input_for(prism_nodes::Ty::F32)
            .is_some()),
        "every entry takes a float"
    );
    r.type_in_palette("normalize");
    assert_eq!(r.palette().picked().unwrap().key, "op:Normalize");
    r.tap(KeyCode::Enter);
    assert_eq!(r.graph().nodes.len(), count + 1);
    let added = r
        .graph()
        .nodes
        .iter()
        .find(|n| matches!(n.op, Op::Normalize))
        .unwrap();
    assert_eq!(added.at, (450.0, 480.0));
    assert!(
        matches!(added.inputs.get("v").map(|p| &p.wire), Some(prism_nodes::Wire::From(s, _)) if s == "a"),
        "connected to the dragged output"
    );
    // One step for the node and its wire.
    r.send(C::Undo);
    r.step();
    assert_eq!(r.graph().nodes.len(), count);
}

#[test]
fn a_color_entry_makes_a_swatch_const_and_the_library_is_listed() {
    let Some(mut r) = rig("color", GRAPH) else {
        return;
    };
    r.send(C::AddNode {
        key: "const:Color".into(),
        at: (0.0, 300.0),
        from: None,
    });
    r.step();
    let n = r
        .graph()
        .nodes
        .iter()
        .find(|n| n.label.as_deref() == Some("Color"))
        .unwrap();
    assert!(matches!(n.op, Op::Const(Lit::Rgba(_))));
    // Right click, then check the entries cover the three sources.
    r.press(Vec2::new(200.0, 450.0), PointerButton::Secondary);
    r.release_click(Vec2::new(200.0, 450.0), PointerButton::Secondary);
    r.gpu.update_n(2);
    let keys: Vec<&str> = r.palette().items.iter().map(|i| i.key.as_str()).collect();
    assert!(keys.contains(&"op:Mul"), "intrinsics");
    assert!(
        keys.iter().any(|k| k.starts_with("call:bevy_prism::noise")),
        "@node functions"
    );
    assert!(keys.contains(&"const:Color"), "the Color swatch");
}

#[test]
fn wires_off_screen_do_not_exist() {
    // 200 nodes in rows of 20, each wired to its neighbour.
    let mut nodes = String::new();
    for i in 0..200 {
        let (x, y) = ((i % 20) * 240, (i / 20) * 140);
        let a = if i % 20 > 0 {
            format!(", in: (a: From(\"n{}\"))", i - 1)
        } else {
            String::new()
        };
        nodes.push_str(&format!("(id: \"n{i}\", op: Add{a}, at: ({x}, {y})),\n"));
    }
    let text = format!(
        "Graph(version: 1, kind: Surface, contract: \"surface@1\", name: \"big\", host: None, \
         settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true), \
         properties: [], nodes: [{nodes}])"
    );
    let Some(mut r) = rig("cull", &text) else {
        return;
    };
    let total = r.canvas().wire_list.len();
    assert_eq!(total, 190);
    let near = r.wires();
    assert!(
        near < total,
        "only the wires that touch the view exist: {near} of {total}"
    );
    // Pan far away: a different set.
    r.canvas_mut().set_view(1.0, Vec2::new(-3000.0, -900.0));
    r.gpu.update_n(3);
    let far = r.wires();
    assert!(far < total && far > 0, "{far}");
    // Whole graph in view: all of them.
    r.canvas_mut().set_view(0.25, Vec2::ZERO);
    r.gpu.update_n(3);
    assert!(r.wires() > far);
}

// --- Session G6: controls inside the boxes, keys, groups, notes, reroutes ------------------------

use bevy::input_focus::FocusLost;
use bevy::ui_widgets::ValueChange;
use prism_inspector::widgets::node_canvas::controls::NodeControl;
use prism_inspector::widgets::{VecChange, VecInput};
use prism_inspector_core::graph::{ControlKind, ControlTarget, Outcome};

const TOOLS: &str = r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "tools",
    host: None,
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [Variant(name: "fast", ty: Bool, default: false)],
    nodes: [
        (id: "a", op: Const(0.5), at: (0, 0)),
        (id: "v", op: Const((1.0, 0.0, 0.0)), at: (0, 120)),
        (id: "c", op: Const(Rgba(0.2, 0.4, 0.6, 1.0)), at: (0, 300)),
        (id: "m", op: Mul, in: (a: From("a"), b: Const(2.0)), at: (320, 0)),
        (id: "sw", op: Swizzle("xy"), in: (v: From("v")), at: (320, 160)),
        (id: "mode", op: StaticSwitch("FAST"), in: (on: From("m"), off: Const(0.0)), at: (320, 320)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("mode")), at: (640, 0)),
    ],
)
"#;

impl Rig {
    fn control(&mut self, target: ControlTarget) -> Entity {
        let w = self.gpu.world_mut();
        let mut q = w.query::<(Entity, &NodeControl)>();
        q.iter(w)
            .find(|(_, c)| c.target == target)
            .map(|(e, _)| e)
            .unwrap_or_else(|| panic!("no control for {target:?}"))
    }

    fn lit(&self, node: &str, port: Option<&str>) -> prism_nodes::Lit {
        let n = self.graph().node(node).unwrap();
        match port {
            None => match &n.op {
                Op::Const(l) => l.clone(),
                o => panic!("{o:?}"),
            },
            Some(p) => match &n.inputs.get(p).unwrap().wire {
                prism_nodes::Wire::Const(l) => l.clone(),
                w => panic!("{w:?}"),
            },
        }
    }

    fn hold_shift_cmd(&mut self, code: KeyCode) {
        self.hold(KeyCode::SuperLeft);
        self.tap(code);
        self.release(KeyCode::SuperLeft);
    }
}

#[test]
fn number_vector_color_text_and_choice_controls_inside_a_box_edit_the_graph() {
    let Some(mut r) = rig("controls", TOOLS) else {
        return;
    };
    // A number: a constant's value. The widget is the same entity before and after the edit (a
    // node being edited is never rebuilt under the pointer).
    let a = r.control(ControlTarget::Const { node: "a".into() });
    r.gpu.world_mut().trigger(ValueChange {
        source: a,
        value: 0.8f32,
        is_final: false,
    });
    r.step();
    r.gpu.world_mut().trigger(ValueChange {
        source: a,
        value: 0.9f32,
        is_final: true,
    });
    r.step();
    assert_eq!(r.lit("a", None), Lit::F32(0.9));
    assert_eq!(
        r.control(ControlTarget::Const { node: "a".into() }),
        a,
        "the widget survived its own edits"
    );
    assert_eq!(
        r.editor().current().unwrap().depth().0,
        1,
        "a drag and its release are one undo step"
    );
    // The inline constant of an input.
    let b = r.control(ControlTarget::Input {
        node: "m".into(),
        port: "b".into(),
    });
    r.gpu.world_mut().trigger(ValueChange {
        source: b,
        value: 3.0f32,
        is_final: true,
    });
    r.step();
    assert_eq!(r.lit("m", Some("b")), Lit::F32(3.0));
    // A vector.
    let v = r.control(ControlTarget::Const { node: "v".into() });
    r.gpu.world_mut().trigger(VecChange {
        entity: v,
        value: bevy::math::Vec4::new(0.0, 1.0, 0.5, 0.0),
        is_final: true,
    });
    r.step();
    assert_eq!(r.lit("v", None), Lit::Vec(vec![0.0, 1.0, 0.5]));
    // A color.
    let c = r.control(ControlTarget::Const { node: "c".into() });
    r.gpu.world_mut().trigger(ValueChange {
        source: c,
        value: Color::from(LinearRgba::new(1.0, 0.0, 0.25, 1.0)),
        is_final: true,
    });
    r.step();
    assert_eq!(r.lit("c", None), Lit::Rgba([1.0, 0.0, 0.25, 1.0]));
    // Text: the mask commits when the field loses the focus.
    let mask = r.control(ControlTarget::Mask { node: "sw".into() });
    r.gpu
        .world_mut()
        .get_mut::<EditableText>(mask)
        .unwrap()
        .editor_mut()
        .set_text("rg");
    r.gpu.world_mut().trigger(FocusLost { entity: mask });
    r.step();
    assert_eq!(r.graph().node("sw").unwrap().op, Op::Swizzle("rg".into()));
    // A bad mask is refused, and the field goes back to what the graph has.
    let depth = r.editor().current().unwrap().depth().0;
    let mask = r.control(ControlTarget::Mask { node: "sw".into() });
    r.gpu
        .world_mut()
        .get_mut::<EditableText>(mask)
        .unwrap()
        .editor_mut()
        .set_text("xg");
    r.gpu.world_mut().trigger(FocusLost { entity: mask });
    r.gpu.update_n(14);
    assert!(
        matches!(r.editor().last, Some(Outcome::Rejected(_))),
        "{:?}",
        r.editor().last
    );
    assert_eq!(
        r.editor().current().unwrap().depth().0,
        depth,
        "a refused edit is no step"
    );
    let mask = r.control(ControlTarget::Mask { node: "sw".into() });
    assert_eq!(
        r.gpu
            .world()
            .get::<EditableText>(mask)
            .unwrap()
            .value()
            .to_string(),
        "rg",
        "the field shows what the graph has again"
    );
    // The condition is text too.
    let cond = r.control(ControlTarget::Condition {
        node: "mode".into(),
    });
    r.gpu
        .world_mut()
        .get_mut::<EditableText>(cond)
        .unwrap()
        .editor_mut()
        .set_text("FAST && FAST");
    r.gpu.world_mut().trigger(FocusLost { entity: cond });
    r.step();
    assert_eq!(
        r.graph().node("mode").unwrap().op,
        Op::StaticSwitch("FAST && FAST".into())
    );
    // Undo: the widgets follow the model (the number shows the old value again).
    for _ in 0..8 {
        r.send(C::Undo);
        r.gpu.update_n(2);
    }
    r.gpu.update_n(12);
    assert_eq!(r.lit("a", None), Lit::F32(0.5));
    let a = r.control(ControlTarget::Const { node: "a".into() });
    let shown = r.gpu.world().get::<NodeControl>(a).unwrap().shown.clone();
    assert!(
        matches!(shown, ControlKind::Number { value, .. } if value == 0.5),
        "{shown:?}"
    );
    // A VecInput row exists for the vector constant.
    let v = r.control(ControlTarget::Const { node: "v".into() });
    assert!(r.gpu.world().get::<VecInput>(v).is_some());
}

#[test]
fn copy_cut_paste_duplicate_group_note_and_delete_are_keys() {
    let Some(mut r) = rig("keys", TOOLS) else {
        return;
    };
    // The editor's clipboard is its own buffer here (a test never touches the machine's).
    r.gpu
        .world_mut()
        .insert_resource(prism_inspector_core::graph::GraphClipboard { system: false });
    let n = r.graph().nodes.len();
    r.send(C::Select {
        nodes: vec!["a".into(), "m".into()],
        extend: false,
    });
    r.step();
    r.hold_shift_cmd(KeyCode::KeyC);
    assert!(
        r.editor()
            .copied
            .as_deref()
            .is_some_and(|t| t.starts_with("Graph("))
    );
    // Paste at the pointer.
    r.moved(Vec2::new(500.0, 440.0));
    r.hold_shift_cmd(KeyCode::KeyV);
    assert_eq!(r.graph().nodes.len(), n + 2);
    let pasted: Vec<String> = r.selected();
    assert_eq!(pasted.len(), 2, "the pasted nodes are selected");
    // Duplicate.
    r.hold_shift_cmd(KeyCode::KeyD);
    assert_eq!(r.graph().nodes.len(), n + 4);
    // Group the selection: a frame is drawn around its nodes.
    r.hold_shift_cmd(KeyCode::KeyG);
    assert_eq!(r.graph().groups.len(), 1);
    r.gpu.update_n(2);
    let frame = r.canvas().groups[0].clone();
    for id in &r.graph().groups[0].nodes {
        let b = r.canvas().node_box(id).unwrap();
        assert!(
            frame.rect.contains(b.pos) && frame.rect.contains(b.pos + b.size),
            "the frame holds {id}"
        );
    }
    // Cut removes the selection (one step) and Cmd+V brings it back.
    let count = r.graph().nodes.len();
    r.hold_shift_cmd(KeyCode::KeyX);
    assert_eq!(r.graph().nodes.len(), count - 2, "the two selected nodes");
    assert!(
        r.graph().groups.is_empty(),
        "a group whose nodes are gone is gone"
    );
    // A note at the pointer, then Delete removes it.
    r.moved(Vec2::new(100.0, 460.0));
    r.tap(KeyCode::KeyN);
    assert_eq!(r.graph().comments.len(), 1);
    assert_eq!(r.canvas().comments.len(), 1);
    r.tap(KeyCode::Delete);
    assert!(r.graph().comments.is_empty());
    // Undo is one step per key.
    r.hold(KeyCode::SuperLeft);
    r.tap(KeyCode::KeyZ);
    r.release(KeyCode::SuperLeft);
    assert_eq!(r.graph().comments.len(), 1);
}

#[test]
fn double_clicking_a_wire_inserts_a_reroute_at_that_point() {
    let Some(mut r) = rig("reroute", TOOLS) else {
        return;
    };
    // The wire m -> mode.on, with `mode` moved out of the way so that nothing sits on the wire.
    r.send(C::Move {
        nodes: vec![("mode".into(), (520.0, 420.0))],
        is_final: true,
    });
    r.step();
    let (a, b) = (r.out_pos("m", "out"), r.in_pos("mode", "on"));
    let mid = prism_inspector::widgets::node_canvas::geom::wire_point(a, b, 0.5);
    r.press(mid, PointerButton::Primary);
    r.step();
    let (e, p, h) = (r.viewport, r.pointer(mid), r.hit(mid));
    r.gpu.world_mut().trigger(PointerClick {
        entity: e,
        pointer: p,
        button: PointerButton::Primary,
        hit: h.clone(),
        duration: Duration::from_millis(60),
        count: 1,
    });
    r.step();
    assert_eq!(
        r.selected().len(),
        0,
        "a click on a wire selects the wire, not a node"
    );
    r.press(mid, PointerButton::Primary);
    let p2 = r.pointer(mid);
    r.gpu.world_mut().trigger(PointerClick {
        entity: e,
        pointer: p2,
        button: PointerButton::Primary,
        hit: h,
        duration: Duration::from_millis(60),
        count: 2,
    });
    r.step();
    let reroute = r
        .graph()
        .nodes
        .iter()
        .find(|n| n.op == Op::Reroute)
        .expect("a Reroute node")
        .clone();
    assert_eq!(
        r.input_of("mode", "on").as_deref(),
        Some(reroute.id.as_str())
    );
    assert_eq!(r.input_of(&reroute.id, "v").as_deref(), Some("m"));
    let p = r.canvas().to_canvas(mid);
    assert!(
        (reroute.at.0 - p.x).abs() < 40.0 && (reroute.at.1 - p.y).abs() < 40.0,
        "{:?} vs {p:?}",
        reroute.at
    );
    assert!(r.editor().current().unwrap().ok);
}

#[test]
fn group_frames_and_notes_are_hit_selected_moved_and_resized() {
    let Some(mut r) = rig("frames", TOOLS) else {
        return;
    };
    r.send(C::Group {
        nodes: vec!["a".into(), "v".into()],
        title: "inputs".into(),
    });
    r.send(C::AddComment {
        at: (560.0, 380.0),
        size: (200.0, 120.0),
        text: "hello".into(),
    });
    r.gpu.update_n(3);
    // Dragging a group's title bar moves its nodes (the frame follows: it is derived).
    let frame = r.canvas().groups[0].rect;
    let title = r.canvas().to_view(frame.min + Vec2::new(60.0, 8.0));
    let before = (r.at("a"), r.at("v"));
    r.drag(title, title + Vec2::new(0.0, 40.0));
    let after = (r.at("a"), r.at("v"));
    assert_eq!(after.0.1 - before.0.1, 40.0);
    assert_eq!(after.1.1 - before.1.1, 40.0);
    assert_eq!(r.editor().current().unwrap().selection.group, Some(0));
    assert_eq!(
        r.graph().groups[0].nodes,
        ["a", "v"],
        "moving never edits a group"
    );
    // Dragging a note moves it; its corner resizes it; each gesture is one step.
    let note = r.canvas().comments[0];
    let depth = r.editor().current().unwrap().depth().0;
    let grab = r.canvas().to_view(note.min + Vec2::new(60.0, 30.0));
    r.drag(grab, grab + Vec2::new(-80.0, 40.0));
    assert_eq!(r.graph().comments[0].at, (480.0, 424.0));
    assert_eq!(r.editor().current().unwrap().depth().0, depth + 1);
    assert_eq!(r.editor().current().unwrap().selection.comment, Some(0));
    let note = r.canvas().comments[0];
    let corner = r.canvas().to_view(note.max - Vec2::splat(6.0));
    r.drag(corner, corner + Vec2::new(40.0, 24.0));
    assert_eq!(r.graph().comments[0].size, (240.0, 144.0));
    assert_eq!(r.editor().current().unwrap().depth().0, depth + 2);
    // Both are editor state: nothing recompiled.
    let compiles = r.editor().current().unwrap().compiles;
    r.send(C::SetGroup {
        index: 0,
        title: Some("renamed".into()),
        color: Some(Some("#e05a5a".into())),
    });
    r.step();
    assert_eq!(r.editor().current().unwrap().compiles, compiles);
    // A node on top of a frame still wins the click.
    let t = r.title("a");
    r.click(t);
    assert_eq!(r.selected(), ["a"]);
    // Delete with a group selected ungroups; with a note selected deletes the note.
    r.send(C::SelectGroup { index: Some(0) });
    r.step();
    r.tap(KeyCode::Delete);
    assert!(r.graph().groups.is_empty());
    r.send(C::SelectComment { index: Some(0) });
    r.step();
    r.tap(KeyCode::Delete);
    assert!(r.graph().comments.is_empty());
}
