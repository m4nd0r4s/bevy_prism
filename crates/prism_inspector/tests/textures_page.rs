//! The Textures page (U10, prism-az1.12): the viewer zooms and pans with real pointers at a display
//! scale of 2, the pixel context shows the numbers of the CPU read of the same texel, the page's
//! commands, the layout walker at three widths, and the goldens.
//!
//!   cargo test -p prism_inspector --test textures_page

mod common;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use common::shell::{open_on, shell_rig};
use prism_bevy_compat::render::render_resource::{Extent3d, TextureDimension};
use prism_gpu::TextureFormat;
use prism_inspector::panels::textures::{ContextViewer, TexViewer, TexturesPanel, channel_lines};
use prism_inspector::testing::{Crop, UiDriver, layout};
use prism_inspector::widgets::TextureView;
use prism_inspector::{InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::InspectorModel;

const W: u32 = 64;
const H: u32 = 32;

/// A 64 by 32 `Rgba8UnormSrgb` image with a gradient and a half-transparent left half, with a CPU
/// copy (so its texels are read on the CPU).
fn gradient() -> Image {
    let mut data = Vec::new();
    for y in 0..H {
        for x in 0..W {
            data.extend_from_slice(&[
                (x * 4) as u8,
                (y * 8) as u8,
                128,
                if x < W / 2 { 110 } else { 255 },
            ]);
        }
    }
    Image::new(
        Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

/// The rig at a display scale of 2, the Textures page open on the gradient.
fn rig(name: &str, width: f32) -> Option<(UiDriver, AssetId<Image>)> {
    let mut ui = shell_rig(name, Vec2::new(1100.0, 900.0), 2.0)?;
    let h = ui
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(gradient());
    let id = h.id();
    std::mem::forget(h);
    open_on(&mut ui, Panel::Textures);
    ui.world_mut()
        .write_message(InspectorUiCommand::ZoneWidth(width));
    ui.wait_until("the texture in the model", 90, |w| {
        w.resource::<InspectorModel>()
            .textures
            .iter()
            .any(|t| t.id == id)
    });
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectTexture(id));
    ui.wait_until("the viewer", 90, |w| {
        w.query::<&TexViewer>().iter(w).any(|v| v.image == id)
    });
    ui.wait_frames(60);
    Some((ui, id))
}

fn view_of(ui: &UiDriver, id: AssetId<Image>) -> prism_inspector::panels::textures::TexView {
    ui.world().resource::<TexturesPanel>().view(id)
}

fn viewer(ui: &mut UiDriver) -> TextureView {
    let w = ui.world_mut();
    w.query_filtered::<&TextureView, Without<ContextViewer>>()
        .single(w)
        .expect("one viewer")
        .clone()
}

/// The texture's uv under a point of the screen, from what the shader was given.
fn uv_under(ui: &mut UiDriver, at: Vec2) -> Vec2 {
    let r = ui.rect("textures.viewer");
    let rel = (at - r.min) / r.size();
    let v = viewer(ui);
    v.center + (rel - Vec2::splat(0.5)) * v.span
}

#[test]
fn the_viewer_zooms_at_the_cursor_and_pans_with_real_pointers_at_scale_2() {
    let Some((mut ui, id)) = rig("tex_zoom_pan", 520.0) else {
        return;
    };
    let r = ui.rect("textures.viewer");
    assert!(
        r.width() > 150.0 && (r.height() - 280.0).abs() < 1.0,
        "{r:?}"
    );
    // Fit: the whole texture is in the box, centered.
    let v0 = viewer(&mut ui);
    assert_eq!(view_of(&ui, id).scale, None);
    assert!((v0.center - Vec2::splat(0.5)).length() < 1e-4);
    // A wide image: the width limits the fit, the height has room to spare.
    assert!(
        (v0.span.x - 1.0).abs() < 1e-3,
        "fit is limited by the width: {:?}",
        v0.span
    );
    assert!(
        v0.span.y > 1.0,
        "the box is taller than the image: {:?}",
        v0.span
    );
    // A 64 px image fits at more than 2x: its texels are crisp already.
    assert!(v0.nearest);

    // The wheel zooms around the cursor: the texel under it stays under it.
    let at = r.min + r.size() * Vec2::new(0.62, 0.35);
    let under = uv_under(&mut ui, at);
    ui.move_to(at);
    for _ in 0..4 {
        prism_inspector::testing::input::wheel(ui.world_mut(), at, 2.0);
        ui.wait_frames(2);
    }
    ui.wait_frames(4);
    let zoomed = view_of(&ui, id);
    let fit_scale = (r.width() / W as f32).min(r.height() / H as f32);
    assert!(zoomed.scale.unwrap() > 2.5 * fit_scale, "{zoomed:?}");
    let after = uv_under(&mut ui, at);
    assert!(
        (after - under).length() < 2e-3,
        "the texel under the cursor moved: {under} -> {after}"
    );
    // From 2x the texels are crisp (nearest).
    assert!(zoomed.scale.unwrap() >= 2.0);
    assert!(viewer(&mut ui).nearest);

    // A drag pans: the image follows the pointer by the same number of px.
    let v1 = viewer(&mut ui);
    let from = r.min + r.size() * 0.5;
    ui.drag(from, from + Vec2::new(60.0, 30.0));
    ui.wait_frames(4);
    let v2 = viewer(&mut ui);
    let moved_px = (v1.center - v2.center) / v1.span * r.size();
    assert!(
        (moved_px - Vec2::new(60.0, 30.0)).length() < 2.0,
        "the image moved {moved_px} px for a drag of (60, 30)"
    );
    // The drag was not a click: nothing got pinned.
    assert_eq!(view_of(&ui, id).pinned, None);

    // The keys, with the cursor over the viewer: `1` is one texel per px, `0` fits again.
    ui.move_to(from);
    ui.key(KeyCode::Digit1);
    ui.wait_frames(4);
    assert_eq!(view_of(&ui, id).scale, Some(1.0));
    let v = viewer(&mut ui);
    assert!(
        (v.span.x - r.width() / W as f32).abs() < 1e-3,
        "{:?}",
        v.span
    );
    ui.key(KeyCode::Digit0);
    ui.wait_frames(4);
    let v = view_of(&ui, id);
    assert_eq!(v.scale, None);
    assert_eq!(v.center, Vec2::splat(0.5));
}

/// The pixel context shows the numbers of the CPU read of the same texel, in the format's terms.
#[test]
fn the_pixel_context_shows_the_numbers_of_the_cpu_read() {
    let Some((mut ui, id)) = rig("tex_context", 520.0) else {
        return;
    };
    let r = ui.rect("textures.viewer");
    for (x, y) in [(10u32, 5u32), (50, 30), (31, 0)] {
        // The point of the screen over texel (x, y): the middle of it.
        let v = viewer(&mut ui);
        let uv = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / Vec2::new(W as f32, H as f32);
        let rel = Vec2::splat(0.5) + (uv - v.center) / v.span;
        ui.move_to(r.min + rel * r.size());
        ui.wait_frames(8);
        assert_eq!(ui.text("textures.context.coord"), format!("x {x}  y {y}"));
        let cpu = {
            let w = ui.world();
            w.resource::<Assets<Image>>()
                .get(id)
                .unwrap()
                .get_color_at(x, y)
                .unwrap()
                .to_linear()
        };
        let want = format!(
            "R {:.4} · {}\nG {:.4} · {}\nB {:.4} · {}\nA {:.4} · {}",
            cpu.red,
            (Srgba::from(cpu).red * 255.0).round() as u32,
            cpu.green,
            (Srgba::from(cpu).green * 255.0).round() as u32,
            cpu.blue,
            (Srgba::from(cpu).blue * 255.0).round() as u32,
            cpu.alpha,
            (cpu.alpha * 255.0).round() as u32,
        );
        assert_eq!(
            ui.text("textures.context.values"),
            want,
            "texel ({x}, {y}): the card against the CPU read"
        );
        assert_eq!(ui.text("textures.context.source"), "CPU");
    }
    // The same numbers through the function the card uses.
    let value = {
        let w = ui.world();
        w.resource::<prism_inspector_core::InspectorState>()
            .texel()
            .cloned()
            .expect("a texel was read")
    };
    assert!(channel_lines(&value, "Rgba8UnormSrgb").starts_with("R "));
    // A click pins the texel; the cursor can leave and the card keeps it.
    let at = r.min + r.size() * Vec2::new(0.5, 0.5);
    ui.move_to(at);
    ui.click_at(at);
    ui.wait_frames(4);
    let pinned = view_of(&ui, id).pinned.expect("pinned");
    ui.move_to(Vec2::new(5.0, 5.0));
    ui.wait_frames(8);
    assert_eq!(
        ui.text("textures.context.coord"),
        format!("x {}  y {}", pinned.x, pinned.y)
    );
    // The mini viewer magnifies the neighborhood: five texels across.
    let w = ui.world_mut();
    let mini = w
        .query_filtered::<&TextureView, With<ContextViewer>>()
        .single(w)
        .unwrap()
        .clone();
    assert!(
        (mini.span.x - 5.0 / W as f32).abs() < 1e-4,
        "{:?}",
        mini.span
    );
    assert!(mini.nearest);
}

/// Channels, mip, tile and exposure reach the viewer, and the palette's commands are the toolbar's.
#[test]
fn channels_exposure_and_commands_reach_the_viewer() {
    let Some((mut ui, id)) = rig("tex_controls", 520.0) else {
        return;
    };
    // The red chip toggles; a shift-click solos the green one.
    ui.click("textures.channel.r");
    ui.wait_frames(4);
    assert_eq!(viewer(&mut ui).channels, [false, true, true, true]);
    ui.hold(&[KeyCode::ShiftLeft]);
    ui.click("textures.channel.g");
    ui.release_keys(&[KeyCode::ShiftLeft]);
    ui.wait_frames(4);
    assert_eq!(viewer(&mut ui).channels, [false, true, false, false]);
    // Luminance and alpha only, through the palette's commands.
    for (cmd, check) in [
        ("textures.channel.lum", 0),
        ("textures.channel.rgb", 1),
        ("textures.checker", 2),
        ("textures.tile", 3),
    ] {
        assert!(
            prism_inspector::shell::commands::run_by_id(ui.world_mut(), cmd),
            "{cmd} is registered"
        );
        ui.wait_frames(4);
        let v = viewer(&mut ui);
        match check {
            0 => assert!(v.luminance),
            1 => assert_eq!(v.channels, [true, true, true, false]),
            2 => assert!(!v.checker),
            _ => assert!(v.tile),
        }
    }
    // Exposure: the field, and Fit EV (the gradient's brightest linear value is below 1).
    ui.click("textures.fit_exposure");
    ui.wait_frames(4);
    let ev = view_of(&ui, id).exposure;
    assert!(ev > 0.0, "the gradient is dim: fit lifts it, {ev}");
    assert!((viewer(&mut ui).exposure - ev).abs() < 1e-5);
    // Fit and 1:1 as commands and buttons.
    for cmd in ["textures.actual", "textures.zoom_in", "textures.fit"] {
        assert!(prism_inspector::shell::commands::run_by_id(
            ui.world_mut(),
            cmd
        ));
        ui.wait_frames(3);
    }
    assert_eq!(view_of(&ui, id).scale, None);
    ui.click("textures.actual");
    ui.wait_frames(4);
    assert_eq!(view_of(&ui, id).scale, Some(1.0));
    // The page is the Textures one: its commands are not offered elsewhere.
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Buffers));
    ui.wait_frames(8);
    let on = prism_inspector::shell::commands::resolve(ui.world())
        .into_iter()
        .filter(|c| c.id.starts_with("textures."))
        .count();
    assert_eq!(on, 0, "no Textures command while another page is open");
}

#[test]
fn the_layout_holds_at_three_widths() {
    let mut report = Vec::new();
    for width in [360.0_f32, 520.0, 960.0] {
        let Some((mut ui, _)) = rig(&format!("tex_layout_{width}"), width) else {
            return;
        };
        let r = ui.rect("textures.viewer");
        ui.move_to(r.min + r.size() * 0.4);
        ui.wait_frames(8);
        let page = ui
            .world()
            .resource::<InspectorUi>()
            .body(Panel::Textures)
            .unwrap();
        for v in layout::check(ui.world_mut(), page, 24.0) {
            report.push(format!("{width}: {v}"));
        }
    }
    report.sort();
    report.dedup();
    assert!(
        report.is_empty(),
        "{} violations:\n{}",
        report.len(),
        report.join("\n")
    );
}

#[test]
fn the_textures_page_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    let Some((mut ui, id)) = rig("tex_golden", 520.0) else {
        return;
    };
    // Zoomed in on the left half (it is half transparent: the checkerboard shows), a texel read.
    let r = ui.rect("textures.viewer");
    let at = r.min + r.size() * Vec2::new(0.45, 0.4);
    ui.move_to(at);
    for _ in 0..3 {
        prism_inspector::testing::input::wheel(ui.world_mut(), at, 2.0);
        ui.wait_frames(2);
    }
    ui.wait_frames(10);
    ui.world_mut()
        .resource_mut::<TexturesPanel>()
        .view_mut(id)
        .pinned = None;
    // "Font atlases N" counts the atlases of the app, which depend on the features and on what
    // text was drawn: not part of the picture.
    let chip = ui.find("textures.atlases");
    ui.world_mut()
        .entity_mut(chip)
        .get_mut::<Node>()
        .expect("a node")
        .display = Display::None;
    // The asset index in "Image#10" depends on the features too.
    {
        let w = ui.world_mut();
        let mut q = w.query::<&mut Text>();
        for mut t in q.iter_mut(w) {
            if t.0.starts_with("Image#") {
                t.0 = "Image#10".into();
            }
        }
    }
    ui.wait_frames(2);
    ui.golden(
        "textures_comfortable_card",
        Crop::Id("textures.card", 2.0),
        tol,
    );
}

/// A texture selected from outside (a pixel picked in the scene, a link) that is below the fold of
/// the list scrolls into the list's window, and the list reads `Image#2` before `Image#10`.
#[test]
fn a_selected_texture_below_the_fold_is_revealed_and_names_sort_naturally() {
    use prism_inspector::widgets::kit::ItemList;
    let Some((mut ui, _)) = rig("textures_reveal", 440.0) else {
        return;
    };
    let ids: Vec<AssetId<Image>> = (0..14)
        .map(|_| {
            let h = ui
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .add(gradient());
            let id = h.id();
            std::mem::forget(h);
            id
        })
        .collect();
    ui.wait_frames(30);
    let names: Vec<String> = ui
        .world()
        .resource::<InspectorModel>()
        .textures
        .iter()
        .map(|t| t.name.clone())
        .collect();
    let num = |n: &String| n.trim_start_matches("Image#").parse::<u32>().ok();
    let order: Vec<u32> = names.iter().filter_map(num).collect();
    assert!(
        order.windows(2).all(|w| w[0] <= w[1]),
        "Image#N in numeric order: {names:?}"
    );
    let last = ids[13];
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectTexture(last));
    ui.wait_frames(20);
    let list = ui
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Textures)
        .expect("the list");
    let l = ui.world().get::<ItemList>(list).expect("a list").clone();
    let row = l.selected.expect("a selection");
    let pos = l.filtered().iter().position(|&i| i == row).unwrap();
    assert!(
        pos >= l.first && pos < l.first + l.visible,
        "row {pos} in the window {}..{}",
        l.first,
        l.first + l.visible
    );
}
