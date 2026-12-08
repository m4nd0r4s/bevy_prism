//! The pixel inspector card, its history, the eyedropper and the swatch as a drag source (U10,
//! prism-az1.12 and prism-az1.39), and the legend of each view mode (goldens).
//!
//!   cargo test -p prism_inspector --test pixel_card

mod common;

use bevy::prelude::*;
use common::shell::{open_on, shell_rig};
use prism_debug::pixel::{RecordPass, SurfaceInputValues, SurfaceValues};
use prism_debug::{DebugReports, DebugView, PixelRecord, PixelReport};
use prism_inspector::panels::pixel_card::{
    CardData, Eyedropper, PixelCardState, ScenePixelClicked, card_data,
};
use prism_inspector::testing::{Crop, UiDriver, layout};
use prism_inspector::view::{CurrentView, ViewCommand, ViewSelection};
use prism_inspector::widgets::color_picker::{ColorChange, to_hex};
use prism_inspector::widgets::kit::{ColorField, spawn_color_field};
use prism_inspector::{InspectorUi, Panel};

fn record(material: &str, out: Vec4) -> PixelRecord {
    PixelRecord {
        material: 0xDEAD_BEEF,
        material_name: Some(material.to_string()),
        variant: 0x1234,
        pass: RecordPass::Forward,
        complete: true,
        frag_coord: Vec4::new(5.5, 7.5, 0.0123, 1.0),
        input: SurfaceInputValues {
            instance_index: 42,
            tag: 3,
            ..default()
        },
        surface: SurfaceValues {
            base_color: Vec3::new(0.2, 0.4, 0.6),
            alpha: 1.0,
            roughness: 0.5,
            ..default()
        },
        n: Vec3::new(0.0, 1.0, 0.0),
        v: Vec3::Z,
        diffuse_occlusion: Vec3::ONE,
        lit: Some(out),
        out: Some(out),
        watch: Vec::new(),
    }
}

fn report(camera: Entity, pos: UVec2, material: &str, out: Vec4) -> PixelReport {
    PixelReport {
        camera,
        pos,
        frame: 1,
        fragments: 2,
        records: vec![record(material, out)],
        visible: Some(0),
    }
}

/// The report the rig keeps in `DebugReports`, every frame: with the `debug` feature the real
/// readback would overwrite a report that was only set once.
#[derive(Resource, Default)]
struct Injected(Option<PixelReport>);

fn set_report(ui: &mut UiDriver, r: PixelReport) {
    ui.world_mut().resource_mut::<Injected>().0 = Some(r.clone());
    ui.world_mut().resource_mut::<DebugReports>().pixel = Some(r);
}

fn click_scene(ui: &mut UiDriver, camera: Entity, pos: UVec2, at: Vec2) {
    ui.world_mut().write_message(ScenePixelClicked {
        camera,
        pos,
        ui: at,
    });
    ui.wait_frames(4);
}

fn camera(ui: &mut UiDriver) -> Entity {
    let w = ui.world_mut();
    w.query_filtered::<Entity, With<Camera3d>>()
        .iter(w)
        .next()
        .expect("a 3D camera")
}

#[derive(Resource, Default)]
struct Changes(Vec<(Entity, LinearRgba)>);

/// The pixels the UI asked the inspector to select.
#[derive(Resource, Default)]
struct Selected(Vec<UVec2>);

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = shell_rig(name, Vec2::new(1100.0, 760.0), 1.0)?;
    open_on(&mut ui, Panel::Materials);
    ui.world_mut().init_resource::<Changes>();
    ui.world_mut().init_resource::<Selected>();
    ui.world_mut().init_resource::<Injected>();
    ui.gpu().app().add_systems(
        PreUpdate,
        |inj: Res<Injected>, mut r: ResMut<DebugReports>| {
            if let Some(p) = &inj.0 {
                r.pixel = Some(p.clone());
            }
        },
    );
    ui.gpu().app().add_systems(
        Update,
        (|inj: Res<Injected>, mut r: ResMut<DebugReports>| {
            if let Some(p) = &inj.0 {
                r.pixel = Some(p.clone());
            }
        })
        .before(prism_inspector::shell::UiSpan::Systems),
    );
    ui.gpu().app().add_systems(
        Update,
        |mut r: MessageReader<prism_inspector_core::InspectorCommand>, mut s: ResMut<Selected>| {
            for c in r.read() {
                if let prism_inspector_core::InspectorCommand::SelectPixel { pos, .. } = c {
                    s.0.push(*pos);
                }
            }
        },
    );
    ui.world_mut()
        .add_observer(|ev: On<ColorChange>, mut c: ResMut<Changes>| {
            c.0.push((ev.entity, ev.value))
        });
    Some(ui)
}

fn color_fields(ui: &mut UiDriver, ids: &[&'static str]) -> Vec<Entity> {
    let theme = ui
        .world()
        .resource::<prism_inspector::theme::PrismTheme>()
        .clone();
    let ids = ids.to_vec();
    ui.spawn_stage(move |c, stage| {
        let host = c
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(40.0),
                    top: Val::Px(120.0),
                    width: Val::Px(330.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(14.0),
                    ..default()
                },
                ChildOf(stage),
            ))
            .id();
        ids.iter()
            .enumerate()
            .map(|(i, id)| {
                let v = if i == 0 {
                    LinearRgba::new(0.9, 0.1, 0.1, 1.0)
                } else {
                    LinearRgba::new(0.1, 0.1, 0.9, 1.0)
                };
                spawn_color_field(c, &theme, host, *id, v, None)
            })
            .collect()
    })
}

fn value(ui: &mut UiDriver, e: Entity) -> LinearRgba {
    ui.world().get::<ColorField>(e).unwrap().value
}

/// The pipette arms the eyedropper; the next scene click selects a pixel and, once its report
/// arrives, the field takes the fragment's final color and the host hears a `ColorChange`.
#[test]
fn the_eyedropper_answers_with_the_scene_pixel() {
    let Some(mut ui) = rig("pixel_eyedropper") else {
        return;
    };
    let cam = camera(&mut ui);
    let fields = color_fields(&mut ui, &["eye"]);
    ui.wait_frames(6);
    ui.click("eye.eyedropper");
    ui.wait_frames(3);
    assert_eq!(ui.world().resource::<Eyedropper>().target, Some(fields[0]));
    // The scene click: the report of that pixel arrives with the fragment.
    let out = Vec4::new(0.2, 0.4, 0.6, 1.0);
    let pos = UVec2::new(5, 7);
    set_report(&mut ui, report(cam, pos, "grass", out));
    click_scene(&mut ui, cam, pos, Vec2::new(300.0, 300.0));
    let got = value(&mut ui, fields[0]);
    assert!(
        (got.red - 0.2).abs() < 1e-5
            && (got.green - 0.4).abs() < 1e-5
            && (got.blue - 0.6).abs() < 1e-5,
        "the field took the pixel's color: {got:?}"
    );
    let changes = &ui.world().resource::<Changes>().0;
    assert_eq!(changes.last().map(|c| c.0), Some(fields[0]), "{changes:?}");
    assert_eq!(ui.world().resource::<Eyedropper>().target, None, "one pick");
    // Esc cancels an armed eyedropper.
    ui.click("eye.eyedropper");
    ui.wait_frames(3);
    assert!(ui.world().resource::<Eyedropper>().target.is_some());
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert_eq!(ui.world().resource::<Eyedropper>().target, None);
    // A click on the scene after that changes nothing in the field.
    let before = value(&mut ui, fields[0]);
    click_scene(&mut ui, cam, UVec2::new(9, 9), Vec2::new(300.0, 300.0));
    assert_eq!(value(&mut ui, fields[0]), before);
}

/// The swatch is a drag source: dragging it onto another field copies the color, and a click on it
/// still opens the popup (it opens on release now).
#[test]
fn the_swatch_is_a_drag_source_and_still_opens_its_popup() {
    let Some(mut ui) = rig("pixel_swatch_drag") else {
        return;
    };
    let fields = color_fields(&mut ui, &["a", "b"]);
    ui.wait_frames(8);
    assert!(value(&mut ui, fields[1]).blue > 0.8);
    let (from, to) = (ui.rect("a.swatch").center(), ui.rect("b.hex").center());
    ui.drag(from, to);
    ui.wait_frames(4);
    let b = value(&mut ui, fields[1]);
    assert!(b.red > 0.8 && b.blue < 0.2, "b took a's red: {b:?}");
    // A drag does not open the popup.
    let popups = |ui: &mut UiDriver| {
        let w = ui.world_mut();
        w.query_filtered::<(), With<bevy::feathers::controls::FeathersMenuPopup>>()
            .iter(w)
            .count()
    };
    assert_eq!(popups(&mut ui), 0, "a drag opened the popup");
    // A click does.
    ui.click("a.swatch");
    ui.wait_frames(6);
    assert_eq!(popups(&mut ui), 1, "a click opens the popup");
}

/// The card: position, the swatch, linear, sRGB and HSV, depth, normal, material, instance, the
/// NaN warning and the history; the swatch is a drag source onto a color field.
#[test]
fn the_card_shows_the_pixel_and_keeps_a_history() {
    let Some(mut ui) = rig("pixel_card") else {
        return;
    };
    let cam = camera(&mut ui);
    let fields = color_fields(&mut ui, &["target"]);
    let out = Vec4::new(0.25, 0.5, 0.125, 1.0);
    set_report(&mut ui, report(cam, UVec2::new(640, 360), "grass", out));
    click_scene(&mut ui, cam, UVec2::new(640, 360), Vec2::new(200.0, 140.0));
    ui.wait_frames(6);
    let r = report(cam, UVec2::new(640, 360), "grass", out);
    let want: CardData = card_data(&r, None);
    assert_eq!(ui.text("pixel.pos"), "Pixel 640, 360");
    assert_eq!(ui.text("pixel.linear"), "0.250 0.500 0.125");
    assert_eq!(
        ui.text("pixel.srgb"),
        to_hex(LinearRgba::new(0.25, 0.5, 0.125, 1.0))
    );
    assert_eq!(ui.text("pixel.srgb"), want.srgb);
    assert!(
        ui.text("pixel.hsv").contains('°'),
        "{}",
        ui.text("pixel.hsv")
    );
    assert_eq!(ui.text("pixel.depth"), "0.01230");
    assert_eq!(ui.text("pixel.normal"), "0.000 1.000 0.000");
    assert!(ui.text("pixel.material").starts_with("grass · id deadbeef"));
    assert_eq!(ui.text("pixel.instance"), "instance 42 · tag 3");
    assert_eq!(ui.text("pixel.fragments"), "2 · visible 1 of 1");
    // The card is beside the click and inside the window.
    let card = ui.rect("pixel.card");
    assert!(card.min.x >= 8.0 && card.min.y >= 8.0, "{card:?}");
    // NaN: the fields are named.
    let mut bad = report(cam, UVec2::new(640, 360), "grass", out);
    bad.records[0].surface.roughness = f32::NAN;
    set_report(&mut ui, bad);
    ui.wait_frames(4);
    assert!(
        ui.text("pixel.nan").contains("roughness"),
        "{}",
        ui.text("pixel.nan")
    );
    // More pixels: the history keeps them, newest first.
    for i in 0..3u32 {
        let pos = UVec2::new(100 + i, 50);
        set_report(&mut ui, report(cam, pos, "rock", out));
        click_scene(&mut ui, cam, pos, Vec2::new(200.0, 140.0));
    }
    ui.wait_frames(4);
    let h = ui.world().resource::<PixelCardState>().history.clone();
    assert_eq!(h.len(), 4);
    assert_eq!(h[0].pos, UVec2::new(102, 50));
    assert_eq!(h[3].pos, UVec2::new(640, 360));
    // A click on an entry selects that pixel again.
    ui.click("pixel.history.3");
    ui.wait_frames(4);
    assert_eq!(
        ui.world().resource::<Selected>().0.last(),
        Some(&UVec2::new(640, 360))
    );
    // The swatch dragged onto a color field copies the pixel's color.
    set_report(
        &mut ui,
        report(cam, UVec2::new(7, 7), "rock", Vec4::new(0.9, 0.7, 0.1, 1.0)),
    );
    click_scene(&mut ui, cam, UVec2::new(7, 7), Vec2::new(200.0, 140.0));
    // The card has the new pixel's color (the swatch's source) before the drag starts.
    ui.wait_until("the card shows 7, 7", 120, |w| {
        w.resource::<PixelCardState>()
            .data
            .as_ref()
            .is_some_and(|d| d.pos == "7, 7")
    });
    ui.wait_frames(6);
    let (from, to) = (
        ui.rect("pixel.swatch").center(),
        ui.rect("target.hex").center(),
    );
    ui.drag(from, to);
    ui.wait_frames(4);
    let t = value(&mut ui, fields[0]);
    assert!(
        (t.red - 0.9).abs() < 1e-4 && (t.green - 0.7).abs() < 1e-4,
        "{t:?}"
    );
    // The card as it looks: the pixel, the history of the four before it.
    ui.golden(
        "pixel_card_comfortable",
        Crop::Id("pixel.card", 4.0),
        prism_test::Tolerance::MaxDiff { max: 28, mean: 0.6 },
    );
    // The layout walker over the card.
    let card = ui.find("pixel.card");
    let v = layout::check(ui.world_mut(), card, 24.0);
    assert!(v.is_empty(), "{v:?}");
    // Collapse and close.
    ui.click("pixel.collapse");
    ui.wait_frames(4);
    assert!(ui.world().resource::<PixelCardState>().collapsed);
    ui.click("pixel.close");
    ui.wait_frames(4);
    assert!(!ui.world().resource::<PixelCardState>().open);
    let n = {
        let w = ui.world_mut();
        w.query::<&prism_inspector::panels::pixel_card::PixelCard>()
            .iter(w)
            .count()
    };
    assert_eq!(n, 0);
}

/// Every mode but Lit has a legend card; the card's goldens are the modes' pictures.
#[test]
fn the_legend_of_every_mode_is_a_golden() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    let Some(mut ui) = rig("pixel_legends") else {
        return;
    };
    // Lit: no card.
    ui.wait_frames(4);
    assert!(ui.world().get_resource::<CurrentView>().is_some());
    for v in DebugView::ALL.into_iter().skip(1) {
        ui.world_mut()
            .write_message(ViewCommand::Set(ViewSelection::Prism(v)));
        ui.wait_frames(8);
        assert_eq!(ui.text("view.legend.title"), v.title());
        let card = ui.find("view.legend");
        let viol = layout::check(ui.world_mut(), card, 24.0);
        assert!(viol.is_empty(), "{v:?}: {viol:?}");
        ui.golden(
            &format!("legend_{}", v.name()),
            Crop::Id("view.legend", 4.0),
            tol,
        );
    }
    ui.world_mut()
        .write_message(ViewCommand::Set(ViewSelection::Prism(DebugView::Lit)));
    ui.wait_frames(8);
    let cards = {
        let w = ui.world_mut();
        w.query::<&prism_inspector::panels::legend::LegendCard>()
            .iter(w)
            .count()
    };
    assert_eq!(cards, 0, "Lit has no legend");
    assert!(ui.world().resource::<InspectorUi>().open);
}
