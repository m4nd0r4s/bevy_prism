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
        .insert_resource(UiScale(UI_SCALE));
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
    // the scale factor and the UI scale.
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
    let pivot = Vec2::new(400.0, 300.0);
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
