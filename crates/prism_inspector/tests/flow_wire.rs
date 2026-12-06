//! Spike (e) of U0 (`docs/spikes/ux.md`): a wire `UiMaterial` whose dashes travel along the Bezier
//! with the shader's time (`GlobalsUniform`). The test checks that the dashes move between frames
//! while nothing on the CPU changes (no material asset event, no change to the asset collection),
//! that a wire with flow off does not move, and saves a picture. The CPU cost of 120 animated wires
//! is measured in release by the `ux_spike` example (`wire` scene).
//!
//!   cargo test -p prism_inspector --test ux_spike_wire -- --nocapture --test-threads=1

use bevy::prelude::*;
use prism_inspector::testing::{UiConfig, UiDriver};
use prism_inspector::theme::token;
use prism_inspector::widgets::flow_wire::{FlowWireMaterial, FlowWirePlugin, spawn_flow_wire};
use prism_test::Rgba8Image;

/// A theme token's color (the fixtures use no color literal: `tests/theme_rules.rs`).
fn tok(t: bevy::feathers::theme::ThemeToken) -> Color {
    prism_inspector::theme::default_color(t)
}

const WINDOW: Vec2 = Vec2::new(640.0, 300.0);

#[derive(Resource, Default)]
struct Events {
    material_events: u32,
}

fn count_events(mut reader: MessageReader<AssetEvent<FlowWireMaterial>>, mut e: ResMut<Events>) {
    for ev in reader.read() {
        if !matches!(
            ev,
            AssetEvent::Added { .. } | AssetEvent::LoadedWithDependencies { .. }
        ) {
            e.material_events += 1;
        }
    }
}

fn rig() -> Option<UiDriver> {
    let mut ui = UiDriver::new(
        "wire",
        UiConfig {
            size: WINDOW,
            ..default()
        },
        |app| {
            app.add_plugins(FlowWirePlugin)
                .init_resource::<Events>()
                .add_systems(Update, count_events);
        },
    )?;
    let stage = ui.stage();
    let cyan = tok(token::CATEGORY_FLOW);
    let green = tok(token::CATEGORY_INPUT);
    let rose = tok(token::CATEGORY_TEXTURE);
    ui.world_mut()
        .resource_scope(|world, mut materials: Mut<Assets<FlowWireMaterial>>| {
            let mut queue = bevy::ecs::world::CommandQueue::default();
            {
                let mut c = Commands::new(&mut queue, world);
                let v = Vec2::new;
                // A long forward wire, a short one, a backward one (a loop), and a static wire.
                spawn_flow_wire(
                    &mut c,
                    &mut materials,
                    stage,
                    v(30.0, 40.0),
                    v(600.0, 120.0),
                    cyan,
                    true,
                );
                spawn_flow_wire(
                    &mut c,
                    &mut materials,
                    stage,
                    v(30.0, 180.0),
                    v(200.0, 160.0),
                    green,
                    true,
                );
                spawn_flow_wire(
                    &mut c,
                    &mut materials,
                    stage,
                    v(520.0, 200.0),
                    v(330.0, 270.0),
                    rose,
                    true,
                );
                spawn_flow_wire(
                    &mut c,
                    &mut materials,
                    stage,
                    v(30.0, 270.0),
                    v(250.0, 270.0),
                    cyan,
                    false,
                );
            }
            queue.apply(world);
        });
    ui.wait_frames(6);
    Some(ui)
}

/// How many pixels differ between two crops by more than a few levels.
fn changed(a: &Rgba8Image, b: &Rgba8Image) -> usize {
    a.data
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.data.as_chunks::<4>().0.iter())
        .filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > 24))
        .count()
}

fn lit(a: &Rgba8Image) -> usize {
    a.data
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| (0..3).any(|i| p[i].abs_diff([0x16u8, 0x18, 0x1d][i]) > 40))
        .count()
}

#[test]
fn dashes_travel_along_the_wire_with_shader_time_and_the_cpu_does_nothing() {
    let Some(mut ui) = rig() else {
        return;
    };
    // The picture as the user sees it (and the first frame to compare).
    let first = ui.snapshot();
    let top = Rect::new(0.0, 20.0, WINDOW.x, 140.0); // the long wire
    let bottom = Rect::new(20.0, 255.0, 270.0, 285.0); // the static wire

    // 60 frames (3 s of paced time) with no CPU work on the material.
    let events_before = ui.world().resource::<Events>().material_events;
    let materials_before = ui.world().resource::<Assets<FlowWireMaterial>>().len();
    let tick_before = ui
        .world()
        .resource_ref::<Assets<FlowWireMaterial>>()
        .last_changed();
    ui.wait_frames(3);
    let later = ui.snapshot();
    ui.wait_frames(57);
    let events_after = ui.world().resource::<Events>().material_events;
    let materials_after = ui.world().resource::<Assets<FlowWireMaterial>>().len();
    let tick_after = ui
        .world()
        .resource_ref::<Assets<FlowWireMaterial>>()
        .last_changed();
    println!(
        "RESULT wire: over 60 frames, material asset events {} -> {}, assets {} -> {}, collection changed tick {:?} -> {:?}",
        events_before, events_after, materials_before, materials_after, tick_before, tick_after
    );
    assert_eq!(
        events_before, events_after,
        "no AssetEvent for the wire material"
    );
    assert_eq!(materials_before, materials_after);
    assert_eq!(
        tick_before, tick_after,
        "Assets<FlowWireMaterial> was not touched"
    );

    // 150 ms later (3 frames at 60 px/s = 9 px of a 22 px period) the dashes have moved.
    let crop = |img: &Rgba8Image, r: Rect| {
        let (x0, y0) = (r.min.x as u32, r.min.y as u32);
        let (w, h) = (r.width() as u32, r.height() as u32);
        let mut data = Vec::new();
        for y in y0..y0 + h {
            let row = ((y * img.width + x0) * 4) as usize;
            data.extend_from_slice(&img.data[row..row + (w * 4) as usize]);
        }
        Rgba8Image {
            width: w,
            height: h,
            data,
        }
    };
    let (a, b) = (crop(&first, top), crop(&later, top));
    let (moved, wire_px) = (changed(&a, &b), lit(&a));
    println!(
        "RESULT wire: the animated wire changed {moved} of its {wire_px} lit px between frames 3 apart"
    );
    assert!(
        moved * 10 > wire_px,
        "the dashes moved: {moved} / {wire_px}"
    );
    save_png(&later, "ux_wire_dashes");
    let (sa, sb) = (crop(&first, bottom), crop(&later, bottom));
    println!(
        "RESULT wire: the static wire changed {} px",
        changed(&sa, &sb)
    );
    assert_eq!(changed(&sa, &sb), 0, "a wire with flow off does not move");
    assert!(lit(&sa) > 100, "and it is drawn");
}

fn save_png(img: &Rgba8Image, name: &str) {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/prism/ui")
        .join(format!("{name}.png"));
    img.save_png(&path).expect("write the picture");
    println!("SHOT {}", path.display());
}
