//! The node canvas as a picture (session U6, prism-az1.8): the look of `docs/ux/mockups/node_editor.html`
//! with a real graph, drawn offscreen through the `UiDriver` rig.
//!
//! * `rock_graph_goldens`: crops of the 71-node `rock_graph.pgraph` (the acceptance graph of G9)
//!   at three views, compared with the goldens in `tests/golden/<adapter>/ui/` (thumbnails off:
//!   their pixels are the previews' own test, and a golden is about the chrome, the grid and the
//!   wires).
//! * `pictures` (ignored; `cargo test -p prism_inspector --test canvas_look -- --ignored
//!   pictures --nocapture`) writes the images of `docs/ux/img/u6/`: the whole canvas with a real
//!   graph, a port's tooltip, a context menu, the cut stroke, the minimap, smart guides during a
//!   drag, folded nodes and a zoom below 0.4.
//!
//!   cargo test -p prism_inspector --test canvas_look

use std::path::PathBuf;
use std::time::Duration;

use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use prism_inspector::testing::{Crop, UiConfig, UiDriver};
use prism_inspector::widgets::node_canvas::{Gesture, MinimapMode};
use prism_inspector::widgets::*;
use prism_inspector_core::InspectorCorePlugin;
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand as C, PreviewCommand};
use prism_nodes::parse;
use prism_test::Tolerance;

const SIZE: Vec2 = Vec2::new(1200.0, 760.0);

fn asset(rel: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../bevy_prism/assets")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

struct Look {
    ui: UiDriver,
    viewport: Entity,
}

fn rig(name: &str, graph: &str, previews: bool) -> Option<Look> {
    let mut ui = UiDriver::new(
        name,
        UiConfig {
            size: SIZE,
            dpr: 1.0,
            frame: Duration::from_millis(16),
        },
        |app| {
            app.add_plugins((
                InspectorWidgetsPlugin,
                InspectorCorePlugin,
                prism_asset::PgraphPlugin::default(),
            ));
        },
    )?;
    let theme = ui.world().resource::<InspectorFonts>().clone();
    let ids = ui.spawn_stage(|c, stage| spawn_node_canvas(c, &theme, stage));
    ui.world_mut()
        .get_mut::<NodeCanvas>(ids.viewport)
        .unwrap()
        .active = true;
    // Motion off: the pictures and goldens must not depend on a glide or an ease in flight.
    ui.world_mut()
        .resource_mut::<prism_inspector::theme::UiPrefs>()
        .reduce_motion = true;
    if !previews {
        ui.world_mut()
            .write_message(PreviewCommand::SetEnabled(false));
    }
    ui.world_mut().write_message(C::OpenGraph {
        path: format!("materials/{name}.pgraph"),
        graph: Box::new(parse(graph).expect("the graph parses")),
    });
    ui.wait_frames(8);
    let mut l = Look {
        ui,
        viewport: ids.viewport,
    };
    l.canvas().cancel_frame_all();
    l.canvas().minimap.mode = MinimapMode::Never;
    Some(l)
}

impl Look {
    fn canvas(&mut self) -> Mut<'_, NodeCanvas> {
        self.ui
            .world_mut()
            .get_mut::<NodeCanvas>(self.viewport)
            .unwrap()
    }

    fn view(&mut self, zoom: f32, offset: Vec2) {
        self.canvas().set_view(zoom, offset);
        self.ui.wait_frames(6);
    }

    fn canvas_rect(&mut self) -> Rect {
        let size = self.canvas().size;
        Rect::from_corners(Vec2::ZERO, size)
    }

    /// The view point of an input port.
    fn input(&mut self, node: &str, port: &str) -> Vec2 {
        self.canvas().input_view(node, port).expect("port")
    }

    fn title(&mut self, node: &str) -> Vec2 {
        self.canvas().title_view(node).expect("node")
    }

    fn select(&mut self, nodes: &[&str]) {
        self.ui.world_mut().write_message(C::Select {
            nodes: nodes.iter().map(|s| s.to_string()).collect(),
            extend: false,
        });
        self.ui.wait_frames(4);
    }

    fn graph(&mut self) -> prism_nodes::Graph {
        self.ui
            .world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .graph
            .clone()
    }
}

/// Crops of the rock graph at three views.
#[test]
fn rock_graph_goldens() {
    let Some(mut l) = rig("rock_graph", &asset("materials/rock_graph.pgraph"), false) else {
        return;
    };
    let tol = Tolerance::MaxDiff { max: 40, mean: 1.0 };
    // The outputs at zoom 1: chrome, ports, wires, the grid.
    let out = l.graph().node("out").map_or((0.0, 0.0), |n| n.at);
    l.view(1.0, Vec2::new(900.0, 80.0) - Vec2::new(out.0, out.1) * 1.0);
    let r = l.canvas_rect();
    l.ui.golden(
        "canvas_rock_graph_detail",
        Crop::Rect(Rect::from_corners(
            r.min + Vec2::new(0.0, 0.0),
            r.min + Vec2::new(900.0, 560.0),
        )),
        tol,
    );
    // The whole graph framed.
    l.canvas().request_frame_all();
    l.ui.wait_frames(6);
    let r = l.canvas_rect();
    l.ui.golden("canvas_rock_graph_fit", Crop::Rect(r), tol);
    // Below 0.4: the title bars, the icons and the port ticks.
    l.view(0.3, Vec2::new(40.0, 30.0));
    let r = l.canvas_rect();
    l.ui.golden("canvas_rock_graph_collapsed", Crop::Rect(r), tol);
}

fn shots() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/ux/img/u6");
    std::fs::create_dir_all(&dir).expect("the pictures folder");
    dir
}

fn save(l: &mut Look, name: &str, crop: Crop) {
    let img = l.ui.crop(crop);
    let path = shots().join(format!("{name}.png"));
    img.save_png(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("SHOT {}", path.display());
}

/// The pictures of `docs/ux/img/u6/`.
#[test]
#[ignore = "writes the pictures of the docs"]
fn pictures() {
    // The graph of the mockup (`node_editor.png`): the texture chain of the G7 pictures.
    let Some(mut l) = rig(
        "texture_chain",
        &asset("materials/graph_preview/texture_chain.pgraph"),
        false,
    ) else {
        return;
    };
    l.canvas().request_frame_all();
    l.ui.wait_frames(6);
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "texture_chain", all);
    l.select(&["blend"]);
    l.view(0.9, Vec2::new(-130.0, 140.0));
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "texture_chain_selected", all);
    // A node close up (zoom 2): the chrome, the ports, the fields, the preview's buttons.
    let at = l.canvas().node_box("blend").unwrap().pos;
    l.view(2.0, Vec2::new(300.0, 120.0) - at * 2.0);
    let all = Crop::Rect(Rect::from_corners(
        Vec2::new(200.0, 60.0),
        Vec2::new(800.0, 700.0),
    ));
    save(&mut l, "node_close_up", all);
    l.canvas().request_frame_all();
    l.ui.wait_frames(6);
    l.ui.world_mut().write_message(C::OpenGraph {
        path: "materials/moss_stone.pgraph".into(),
        graph: Box::new(parse(&asset("materials/moss_stone.pgraph")).unwrap()),
    });
    l.ui.wait_frames(6);
    // The whole canvas with a real graph: framed, a node selected, and wires to read.
    l.canvas().request_frame_all();
    l.ui.wait_frames(6);
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "moss_stone", all);
    // Zoomed on the middle of it.
    l.view(1.0, Vec2::new(-60.0, 10.0));
    l.select(&["moss"]);
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "moss_stone_zoom1_selected", all);
    // The rock: the acceptance graph.
    l.ui.world_mut().write_message(C::OpenGraph {
        path: "materials/rock_graph.pgraph".into(),
        graph: Box::new(parse(&asset("materials/rock_graph.pgraph")).unwrap()),
    });
    l.ui.wait_frames(8);
    l.canvas().request_frame_all();
    l.ui.wait_frames(8);
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "rock_graph_fit", all);
    l.view(0.3, Vec2::new(30.0, 30.0));
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "zoomed_out_below_0_4", all);
    // Collapsed nodes: fold a few.
    l.ui.world_mut().write_message(C::OpenGraph {
        path: "materials/moss_stone.pgraph".into(),
        graph: Box::new(parse(&asset("materials/moss_stone.pgraph")).unwrap()),
    });
    l.ui.wait_frames(6);
    l.view(0.9, Vec2::new(10.0, 10.0));
    let ids: Vec<String> = l
        .graph()
        .nodes
        .iter()
        .take(6)
        .map(|n| n.id.clone())
        .collect();
    for (i, id) in ids.iter().enumerate() {
        let fold = if i % 2 == 0 {
            prism_inspector::widgets::node_canvas::geom::Fold::Connected
        } else {
            prism_inspector::widgets::node_canvas::geom::Fold::Title
        };
        l.canvas().folds.insert(id.clone(), fold);
    }
    l.ui.wait_frames(6);
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "folded_nodes", all);
    l.canvas().folds.clear();
    l.ui.wait_frames(4);
    // A port's tooltip.
    l.view(1.0, Vec2::new(-30.0, 10.0));
    let wire = l.canvas().wire_list.first().cloned().expect("a wire");
    let at = l.input(&wire.to.node, &wire.to.port);
    l.ui.move_to(at);
    l.ui.wait_frames(45);
    {
        use prism_inspector::widgets::kit::TooltipState;
        let st = l.ui.world().resource::<TooltipState>();
        let ents = st.entities();
        eprintln!(
            "DBG tooltip visible {} target {:?} entities {:?} hovered {:?}",
            st.is_visible(),
            st.target(),
            ents,
            l.ui.hovered()
        );
        if let Some((a, b)) = ents {
            let w = l.ui.world();
            eprintln!(
                "DBG anchor {:?} bubble {:?}",
                w.get::<Node>(a).map(|n| (n.left, n.top, n.width, n.height)),
                w.get::<Node>(b).map(|n| n.display)
            );
        }
    }
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "port_tooltip", all);
    // A context menu on a node.
    let t = l.title(&wire.to.node);
    l.ui.click_button_at(t, PointerButton::Secondary);
    l.ui.wait_frames(6);
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "context_menu_node", all);
    prism_inspector::widgets::kit::close_all(l.ui.world_mut(), false);
    l.ui.wait_frames(3);
    // The cut stroke, mid-gesture.
    l.view(0.8, Vec2::new(0.0, 0.0));
    l.ui.hold(&[KeyCode::ControlLeft]);
    let start = Vec2::new(500.0, 100.0);
    l.ui.move_to(start);
    l.ui.press(PointerButton::Secondary);
    for k in 1..=10 {
        let p = start + Vec2::new(k as f32 * 3.0, k as f32 * 30.0);
        l.ui.move_to(p);
        l.ui.wait_frames(1);
    }
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "cut_stroke", all);
    l.ui.release(PointerButton::Secondary);
    l.ui.release_keys(&[KeyCode::ControlLeft]);
    l.ui.wait_frames(4);
    assert!(matches!(l.canvas().gesture, Gesture::Idle));
    // The minimap: zoomed in on the rock.
    l.ui.world_mut().write_message(C::OpenGraph {
        path: "materials/rock_graph.pgraph".into(),
        graph: Box::new(parse(&asset("materials/rock_graph.pgraph")).unwrap()),
    });
    l.ui.wait_frames(6);
    l.canvas().minimap.mode = MinimapMode::Always;
    l.view(0.7, Vec2::new(-200.0, -60.0));
    let all = Crop::Rect(l.canvas_rect());
    save(&mut l, "minimap", all);
    l.canvas().minimap.mode = MinimapMode::Never;
    // Smart guides, mid-drag.
    l.ui.world_mut().write_message(C::OpenGraph {
        path: "materials/moss_stone.pgraph".into(),
        graph: Box::new(parse(&asset("materials/moss_stone.pgraph")).unwrap()),
    });
    l.ui.wait_frames(6);
    l.view(0.9, Vec2::new(10.0, 10.0));
    let boxes = l.canvas().boxes.clone();
    // The first node that has another under it in the same column.
    let pair = boxes.iter().find_map(|a| {
        boxes
            .iter()
            .find(|b| b.id != a.id && (b.pos.x - a.pos.x).abs() < 1.0 && b.pos.y > a.pos.y)
            .map(|b| (a.id.clone(), b.id.clone()))
    });
    if let Some((_, moving)) = pair {
        let from = l.title(&moving);
        l.ui.move_to(from);
        l.ui.press(PointerButton::Primary);
        for k in 1..=6 {
            l.ui.move_to(from + Vec2::new(-3.0, 4.0 * k as f32));
            l.ui.wait_frames(1);
        }
        let all = Crop::Rect(l.canvas_rect());
        save(&mut l, "smart_guides", all);
        l.ui.release(PointerButton::Primary);
    }
}
