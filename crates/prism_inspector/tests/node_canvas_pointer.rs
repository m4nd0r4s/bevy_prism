//! The node canvas driven by **real `PointerInput` messages** (prism-c9z.60): the path a mouse
//! takes, through `bevy_picking`'s pointer map, the UI picking backend, the hover map and the
//! pointer events, instead of events triggered on the viewport at positions computed from the
//! layout. It covers what those shortcuts cannot: the mapping of `hit.position` and of a drag's
//! distance to the view on a target at **scale factor 2** with a `UiScale` of 1.5, and that the
//! viewport (and not a node, a wire or the palette) is what the pointer hits.
//!
//!   cargo test -p prism_inspector --test node_canvas_pointer

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::feathers::FeathersPlugins;
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use prism_gpu::TextureFormat;
use prism_inspector::widgets::node_canvas::{Gesture, MinimapMode};
use prism_inspector::widgets::*;
use prism_inspector_core::InspectorCorePlugin;
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand as C, Target};
use prism_nodes::parse;
use prism_test::GpuTestContext;

const GRAPH: &str = r#"Graph(
    version: 1, kind: Surface, contract: "surface@1", name: "t", host: None,
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [],
    nodes: [
        (id: "a", op: Const(0.5), at: (40, 40)),
        (id: "b", op: Mul, at: (320, 40)),
        (id: "c", op: Add, at: (320, 240)),
    ],
)
"#;
const PATH: &str = "materials/t.pgraph";
/// The UI's logical size of the root, and the factors of the target.
const VIEW: Vec2 = Vec2::new(800.0, 600.0);
const SCALE_FACTOR: f32 = 2.0;
const UI_SCALE: f32 = 1.5;

struct Rig {
    gpu: GpuTestContext,
    viewport: Entity,
}

fn rig(name: &str) -> Option<Rig> {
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
        .insert_resource(UiTheme(create_dark_theme()))
        .insert_resource(UiScale(UI_SCALE))
        // 16 ms per frame whatever the machine does: the glide of a pan and the ease of the wheel
        // count time.
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_millis(16),
        ));
    // A render target at scale factor 2: 2 * 1.5 = 3 physical px per logical UI px.
    let (w, h) = (
        (VIEW.x * SCALE_FACTOR * UI_SCALE) as u32,
        (VIEW.y * SCALE_FACTOR * UI_SCALE) as u32,
    );
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            w,
            h,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    gpu.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(ImageRenderTarget {
            handle: target,
            scale_factor: SCALE_FACTOR,
        }),
    ));
    let root = gpu.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(0.0),
        top: Val::Px(0.0),
        width: Val::Px(VIEW.x),
        height: Val::Px(VIEW.y),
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
    r.gpu.world_mut().write_message(C::OpenGraph {
        path: PATH.into(),
        graph: Box::new(parse(GRAPH).expect("parses")),
    });
    r.gpu.update_n(6);
    r.canvas_mut().set_view(1.0, Vec2::ZERO);
    r.canvas_mut().cancel_frame_all();
    r.gpu.update_n(4);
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

    fn graph(&self) -> prism_nodes::Graph {
        self.gpu
            .world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .graph
            .clone()
    }

    /// Where the pointer is for the view point `v` (UI logical px): the target's logical px, which
    /// the picking backend multiplies by the scale factor to get physical px.
    fn location(&mut self, v: Vec2) -> Location {
        let target = {
            let w = self.gpu.world_mut();
            let mut q = w.query_filtered::<&RenderTarget, With<IsDefaultUiCamera>>();
            let t = q.iter(w).next().expect("the UI camera");
            t.normalize(None).expect("a normalized target")
        };
        Location {
            target,
            position: v * UI_SCALE,
        }
    }

    fn input(&mut self, v: Vec2, action: PointerAction) {
        let location = self.location(v);
        self.gpu
            .world_mut()
            .write_message(PointerInput::new(PointerId::Mouse, location, action));
    }

    fn frames(&mut self) {
        self.gpu.update_n(2);
    }

    fn moved(&mut self, v: Vec2) {
        self.input(
            v,
            PointerAction::Move {
                delta: Vec2::new(1.0, 1.0),
            },
        );
        self.frames();
    }

    fn press(&mut self, v: Vec2) {
        self.moved(v);
        self.input(v, PointerAction::Press(PointerButton::Primary));
        self.frames();
    }

    fn release(&mut self, v: Vec2) {
        self.input(v, PointerAction::Release(PointerButton::Primary));
        self.frames();
    }

    fn click(&mut self, v: Vec2) {
        self.press(v);
        self.release(v);
    }

    fn drag(&mut self, from: Vec2, to: Vec2) {
        self.press(from);
        for k in 1..=6 {
            self.moved(from + (to - from) * (k as f32 / 6.0));
        }
        self.release(to);
    }

    fn hovered(&self) -> Vec<Entity> {
        self.gpu
            .world()
            .resource::<HoverMap>()
            .get(&PointerId::Mouse)
            .map(|m| m.keys().copied().collect())
            .unwrap_or_default()
    }
}

#[test]
fn the_viewport_measures_the_logical_ui_size_at_scale_factor_two_with_a_ui_scale() {
    let Some(r) = rig("pointer_size") else {
        return;
    };
    let c = r.canvas();
    assert!(
        (c.size - VIEW).abs().max_element() < 1.0,
        "800x600 logical UI px, not physical px: {:?}",
        c.size
    );
}

#[test]
fn the_pointer_hits_the_viewport_and_a_click_selects_a_node_and_empty_canvas_clears() {
    let Some(mut r) = rig("pointer_click") else {
        return;
    };
    let on_empty = Vec2::new(700.0, 500.0);
    r.moved(on_empty);
    assert!(
        r.hovered().contains(&r.viewport),
        "the viewport is under the pointer on empty canvas: {:?}",
        r.hovered()
    );
    // The title bar of node `a`.
    let title = r.canvas().title_view("a").unwrap();
    r.click(title);
    let sel: Vec<String> = r
        .gpu
        .world()
        .resource::<GraphEditor>()
        .current()
        .unwrap()
        .selection
        .nodes
        .iter()
        .cloned()
        .collect();
    assert_eq!(
        sel,
        ["a"],
        "a click on the title selected the node under it"
    );
    // The pointer is still over the viewport (node boxes do not take the pointer).
    assert!(r.hovered().contains(&r.viewport), "{:?}", r.hovered());
    r.click(on_empty);
    assert!(
        r.gpu
            .world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .selection
            .is_empty(),
        "a click on empty canvas clears the selection"
    );
}

#[test]
fn a_real_drag_moves_a_node_by_the_distance_in_canvas_units_and_wires_connect() {
    let Some(mut r) = rig("pointer_drag") else {
        return;
    };
    // Drag `c` by (64, 32) UI px at zoom 1: 64 x 32 canvas units on the 8-unit grid, whatever
    // the scale factor and the UI scale. (`Alt` suspends the grid and the smart guides: this
    // checks the distance, not where the node lands.)
    r.gpu
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::AltLeft);
    let before = r.graph().node("c").unwrap().at;
    let from = r.canvas().title_view("c").unwrap();
    r.drag(from, from + Vec2::new(64.0, 32.0));
    let after = r.graph().node("c").unwrap().at;
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        (64.0, 32.0),
        "the drag's distance, divided by the UI scale"
    );
    // At zoom 2 the same pointer distance is half the canvas distance.
    r.canvas_mut().set_view(2.0, Vec2::ZERO);
    r.gpu.update_n(3);
    let from = r.canvas().title_view("a").unwrap();
    let before = r.graph().node("a").unwrap().at;
    r.drag(from, from + Vec2::new(64.0, 32.0));
    let after = r.graph().node("a").unwrap().at;
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        (32.0, 16.0),
        "zoom 2: half the canvas units"
    );
    r.canvas_mut().set_view(1.0, Vec2::ZERO);
    r.gpu.update_n(3);
    // A wire from an output to an input.
    let (out, inp) = (
        r.canvas().output_view("a", "out").unwrap(),
        r.canvas().input_view("b", "a").unwrap(),
    );
    r.drag(out, inp);
    let g = r.graph();
    assert!(
        matches!(&g.node("b").unwrap().inputs.get("a").map(|p| &p.wire),
            Some(prism_nodes::Wire::From(s, _)) if s == "a"),
        "the wire was connected through real pointer input"
    );
    let _ = Target::new("b", "a");
}

#[test]
fn a_real_wheel_zooms_around_the_pointer() {
    let Some(mut r) = rig("pointer_wheel") else {
        return;
    };
    // (On empty canvas: over a live control the wheel belongs to the control.)
    let pivot = Vec2::new(620.0, 120.0);
    let canvas_point = r.canvas().to_canvas(pivot);
    r.moved(pivot);
    r.input(
        pivot,
        PointerAction::Scroll {
            unit: bevy::input::mouse::MouseScrollUnit::Line,
            x: 0.0,
            y: 3.0,
            phase: bevy::input::touch::TouchPhase::Moved,
        },
    );
    r.frames();
    let z = r.canvas().zoom;
    assert!(z > 1.0, "zoomed in: {z}");
    let still = r.canvas().to_view(canvas_point);
    assert!(
        (still - pivot).length() < 1.0,
        "the canvas point under the pointer stays under it: {still:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Session U6: the cut stroke, the minimap and the pan's glide, through real `PointerInput` at
// scale factor 2 with a `UiScale` of 1.5 (prism-az1.8)
// ---------------------------------------------------------------------------------------------

impl Rig {
    fn button(&mut self, v: Vec2, button: PointerButton, press: bool) {
        self.input(
            v,
            if press {
                PointerAction::Press(button)
            } else {
                PointerAction::Release(button)
            },
        );
        self.frames();
    }

    /// A drag with `button` from `from` to `to`, in six moves; `release` ends it.
    fn drag_with(&mut self, from: Vec2, to: Vec2, button: PointerButton, release: bool) {
        self.moved(from);
        self.button(from, button, true);
        for k in 1..=6 {
            self.moved(from + (to - from) * (k as f32 / 6.0));
        }
        if release {
            self.button(to, button, false);
        }
    }

    fn hold(&mut self, code: KeyCode) {
        self.gpu
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(code);
    }

    fn let_go(&mut self, code: KeyCode) {
        self.gpu
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(code);
    }

    fn connect(&mut self, from: (&str, &str), to: (&str, &str)) {
        self.gpu.world_mut().write_message(C::Connect {
            from: prism_inspector_core::graph::Source::new(from.0, from.1),
            to: Target::new(to.0, to.1),
        });
        self.gpu.update_n(3);
    }
}

#[test]
fn a_real_cut_stroke_deletes_the_wires_it_crosses_at_scale_factor_two() {
    let Some(mut r) = rig("pointer_cut") else {
        return;
    };
    r.connect(("a", "out"), ("b", "a"));
    r.connect(("a", "out"), ("c", "a"));
    assert_eq!(r.canvas().wire_list.len(), 2);
    // A right drag with no modifier is not a cut.
    r.drag_with(
        Vec2::new(280.0, 20.0),
        Vec2::new(280.0, 340.0),
        PointerButton::Secondary,
        true,
    );
    assert_eq!(r.canvas().wire_list.len(), 2, "no modifier, no cut");
    // With Ctrl: the stroke is on screen while the button is down, the wires are marked, and
    // they go at the release.
    r.hold(KeyCode::ControlLeft);
    r.drag_with(
        Vec2::new(280.0, 20.0),
        Vec2::new(280.0, 340.0),
        PointerButton::Secondary,
        false,
    );
    assert!(
        matches!(r.canvas().gesture, Gesture::Cut),
        "{:?}",
        r.canvas().gesture
    );
    assert_eq!(r.canvas().cut_hits.len(), 2);
    let bars = {
        let w = r.gpu.world_mut();
        w.query::<&Name>()
            .iter(w)
            .filter(|n| n.as_str() == "cut stroke")
            .count()
    };
    assert!(bars >= 6, "a segment for every move of the pointer: {bars}");
    r.button(Vec2::new(280.0, 340.0), PointerButton::Secondary, false);
    r.let_go(KeyCode::ControlLeft);
    assert!(r.canvas().wire_list.is_empty(), "both wires are cut");
    assert_eq!(
        r.gpu
            .world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .history_labels()
            .0
            .iter()
            .filter(|l| l.starts_with("Delete"))
            .count(),
        1,
        "one undo step"
    );
}

#[test]
fn a_real_pointer_clicks_and_drags_the_minimap_at_scale_factor_two() {
    let Some(mut r) = rig("pointer_minimap") else {
        return;
    };
    r.canvas_mut().minimap.mode = MinimapMode::Always;
    r.frames();
    r.frames();
    let rect = r.canvas().minimap_rect().expect("the minimap shows");
    // Its panel is 200 by 128 UI px at the corner, at any scale.
    assert!(
        (rect.size() - Vec2::new(200.0, 128.0)).length() < 0.5,
        "{rect:?}"
    );
    assert!(
        (rect.max - (VIEW - Vec2::splat(14.0))).length() < 1.5,
        "{rect:?} in {VIEW}"
    );
    // A click recenters the view on the point it stands for.
    let click = rect.min + Vec2::new(150.0, 40.0);
    let want = r.canvas().minimap_to_canvas(click).unwrap();
    r.click(click);
    let center = r.canvas().to_canvas(r.canvas().size * 0.5);
    assert!((center - want).length() < 1.5, "{center} vs {want}");
    // Dragging the viewport rectangle carries the view with the pointer: the rectangle is under
    // the pointer, the pointer moves 30 px right in the panel, the view moves right by the same
    // distance in canvas units.
    let before = r.canvas().to_canvas(r.canvas().size * 0.5);
    let start = rect.min + Vec2::new(100.0, 64.0);
    r.drag(start, start + Vec2::new(30.0, 0.0));
    let after = r.canvas().to_canvas(r.canvas().size * 0.5);
    let scale = r.canvas().minimap.map.unwrap().scale;
    assert!(
        ((after.x - before.x) - 30.0 / scale).abs() < 4.0 / scale,
        "{before} -> {after} at {scale}"
    );
    // The press on the minimap did not select or clear anything on the canvas under it.
    assert!(
        r.gpu
            .world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .selection
            .is_empty()
    );
}

#[test]
fn a_real_middle_drag_released_while_moving_glides_and_a_slow_release_does_not() {
    let Some(mut r) = rig("pointer_glide") else {
        return;
    };
    let before = r.canvas().offset;
    // Six moves of 20 px, two 16 ms frames each: about 600 px/s, released while moving.
    r.drag_with(
        Vec2::new(300.0, 500.0),
        Vec2::new(420.0, 500.0),
        PointerButton::Middle,
        true,
    );
    let dragged = r.canvas().offset - before;
    assert!(
        (dragged.x - 120.0).abs() < 60.0 && dragged.x >= 119.0,
        "{dragged}"
    );
    let v = r.canvas().motion.velocity;
    assert!(v.x > 200.0 && v.y.abs() < 1.0, "velocity {v}");
    let at_release = r.canvas().offset;
    for _ in 0..60 {
        r.gpu.update_n(1);
    }
    let glided = r.canvas().offset.x - at_release.x;
    assert!(
        glided > 30.0 && glided < 400.0,
        "it glided {glided} px and stopped"
    );
    assert!(!r.canvas().motion.active());
    // Held still for a while before the release: no glide.
    let before = r.canvas().offset;
    r.drag_with(
        Vec2::new(300.0, 500.0),
        Vec2::new(420.0, 500.0),
        PointerButton::Middle,
        false,
    );
    for _ in 0..12 {
        r.gpu.update_n(1);
    }
    r.button(Vec2::new(420.0, 500.0), PointerButton::Middle, false);
    assert_eq!(
        r.canvas().motion.velocity,
        Vec2::ZERO,
        "stopped before the release"
    );
    let _ = before;
}

// ---------------------------------------------------------------------------------------------
// Session U7: the quick-add scrolls with the wheel and with a trackpad (prism-az1.80)
// ---------------------------------------------------------------------------------------------

impl Rig {
    fn palette_state(&mut self) -> (u64, u64, usize, Entity) {
        let w = self.gpu.world_mut();
        let mut q = w.query::<&Palette>();
        let p = q.iter(w).next().expect("the palette");
        let table = p.table;
        let t = w.get::<VirtualTable>(table).expect("its table");
        (t.first, t.rows, t.visible, table)
    }

    fn scroll(&mut self, v: Vec2, unit: bevy::input::mouse::MouseScrollUnit, y: f32) {
        self.moved(v);
        self.input(
            v,
            PointerAction::Scroll {
                unit,
                x: 0.0,
                y,
                phase: bevy::input::touch::TouchPhase::Moved,
            },
        );
        self.frames();
    }
}

#[test]
fn the_quick_add_scrolls_with_the_wheel_and_the_trackpad_and_its_scrollbar_follows() {
    use bevy::input::mouse::MouseScrollUnit::{Line, Pixel};
    let Some(mut r) = rig("pointer_palette_scroll") else {
        return;
    };
    // Tab opens the quick-add at the pointer.
    r.moved(Vec2::new(300.0, 200.0));
    r.canvas_mut().pointer = Vec2::new(300.0, 200.0);
    let window = {
        let w = r.gpu.world_mut();
        w.query_filtered::<Entity, With<Window>>()
            .iter(w)
            .next()
            .unwrap_or(Entity::PLACEHOLDER)
    };
    for state in [
        bevy::input::ButtonState::Pressed,
        bevy::input::ButtonState::Released,
    ] {
        r.gpu
            .world_mut()
            .write_message(bevy::input::keyboard::KeyboardInput {
                key_code: KeyCode::Tab,
                logical_key: bevy::input::keyboard::Key::Tab,
                state,
                text: None,
                repeat: false,
                window,
            });
        r.gpu.update_n(2);
    }
    r.gpu.update_n(3);
    let (first, rows, visible, table) = r.palette_state();
    assert!(
        rows > visible as u64 * 3,
        "the library has many more entries than rows: {rows} rows, {visible} visible"
    );
    assert_eq!(first, 0);
    let rect = prism_inspector::testing::node_rect(r.gpu.world(), table);
    let over = rect.center();
    // A wheel notch scrolls three rows, and a few frames later it is still there (the window of
    // the list used to snap back to the highlighted row).
    r.scroll(over, Line, -2.0);
    let (a, ..) = r.palette_state();
    assert_eq!(a, 6, "two notches down: six rows");
    r.gpu.update_n(6);
    assert_eq!(r.palette_state().0, a, "the scroll stays");
    // A trackpad scrolls by pixels, one row per row height.
    let before = r.palette_state().0;
    r.scroll(over, Pixel, -60.0);
    let after = r.palette_state().0;
    assert!(
        after > before,
        "a pixel scroll moves the list: {before} -> {after}"
    );
    r.gpu.update_n(6);
    assert_eq!(r.palette_state().0, after);
    // Up again.
    r.scroll(over, Line, 100.0);
    assert_eq!(r.palette_state().0, 0, "clamped at the top");
    // The scrollbar's thumb is where the window is.
    r.scroll(over, Line, -100.0);
    r.gpu.update_n(3);
    let (first, rows, visible, table) = r.palette_state();
    assert_eq!(first, rows - visible as u64, "clamped at the bottom");
    let (track, thumb) = {
        let w = r.gpu.world_mut();
        let mut q = w.query::<(Entity, &VirtualScrollbar, &Children)>();
        let (t, _, k) = q
            .iter(w)
            .find(|(_, b, _)| b.table == table)
            .expect("the palette has a scrollbar");
        (t, k[0])
    };
    let (tr, th) = (
        prism_inspector::testing::node_rect(r.gpu.world(), track),
        prism_inspector::testing::node_rect(r.gpu.world(), thumb),
    );
    assert!(
        (th.max.y - tr.max.y).abs() < 1.5 && th.height() < tr.height(),
        "at the bottom the thumb is at the bottom of the track: {th:?} in {tr:?}"
    );
    // A press on the middle of the track scrolls to about the middle.
    r.click(Vec2::new(tr.center().x, tr.center().y));
    let (first, rows, visible, _) = r.palette_state();
    let mid = (rows - visible as u64) as f32 / 2.0;
    assert!(
        (first as f32 - mid).abs() <= visible as f32,
        "the track's middle is the list's middle: {first} of {rows}"
    );
}
