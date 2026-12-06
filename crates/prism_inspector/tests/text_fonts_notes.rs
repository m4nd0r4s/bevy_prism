//! Spikes (a) and (d) of U0 (`docs/spikes/ux.md`): the embedded fonts and the icon font in
//! `bevy_text`, and multi-line `EditableText` for notes under the node canvas's scale.
//!
//! (a) Every icon of the Lucide subset is drawn at 12, 14, 16 and 24 px at display scales 1 and 2:
//! none is blank or tofu, the glyph atlas growth is measured, and Inter and JetBrains Mono are
//! drawn at the type scale with their weights; the digits of the mono face (and of Inter with the
//! `tnum` feature) are tabular. (d) A note with three lines is edited at canvas zooms 0.75 to 2:
//! a click lands on the line it points at, Enter splits a line, Shift+arrows and double click
//! select, a drag selects across lines. Pictures go to `target/prism/ui/`.
//!
//!   cargo test -p prism_inspector --test ux_spike_text -- --nocapture --test-threads=1

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::text::{EditableText, FontAtlasSet, FontFeatureTag, FontFeatures};
use bevy::ui_widgets::TextInput;
use prism_inspector::fonts::{Icon, UiFonts, UiFontsPlugin};
use prism_inspector::testing::{Crop, TestId, UiConfig, UiDriver, node_rect};
use prism_inspector::theme::token;
use prism_test::Rgba8Image;

/// A theme token's color (the fixtures use no color literal: `tests/theme_rules.rs`).
fn tok(t: bevy::feathers::theme::ThemeToken) -> Color {
    prism_inspector::theme::default_color(t)
}

const SIZES: [f32; 4] = [12.0, 14.0, 16.0, 24.0];
const BG: [u8; 3] = [0x16, 0x18, 0x1d];

#[derive(Component)]
struct IconCell {
    icon: usize,
    size: f32,
}

#[derive(Debug, Clone, Copy, Default)]
#[allow(dead_code)]
struct Atlas {
    keys: usize,
    atlases: usize,
    glyphs: usize,
    bytes: u64,
}

fn atlas(world: &World) -> Atlas {
    let set = world.resource::<FontAtlasSet>();
    let images = world.resource::<Assets<Image>>();
    Atlas {
        keys: set.len(),
        atlases: set.values().map(|v| v.len()).sum(),
        glyphs: set
            .values()
            .flatten()
            .map(|a| a.glyph_to_atlas_index.len())
            .sum(),
        bytes: set.total_bytes(images),
    }
}

fn rig(name: &str, dpr: f32, size: Vec2) -> Option<UiDriver> {
    UiDriver::new(
        name,
        UiConfig {
            size,
            dpr,
            ..default()
        },
        |app| {
            app.add_plugins(UiFontsPlugin);
        },
    )
}

/// How many pixels of the crop differ from the stage color by more than a few levels.
fn lit(img: &Rgba8Image) -> usize {
    img.data
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| (0..3).any(|c| p[c].abs_diff(BG[c]) > 24))
        .count()
}

fn crop_of(full: &Rgba8Image, r: Rect, dpr: f32, grow: f32) -> Rgba8Image {
    let r = r.inflate(grow);
    let x0 = (r.min.x * dpr).floor().max(0.0) as u32;
    let y0 = (r.min.y * dpr).floor().max(0.0) as u32;
    let x1 = ((r.max.x * dpr).ceil() as u32).min(full.width);
    let y1 = ((r.max.y * dpr).ceil() as u32).min(full.height);
    let (w, h) = (x1 - x0, y1 - y0);
    let mut data = Vec::new();
    for y in y0..y1 {
        let row = ((y * full.width + x0) * 4) as usize;
        data.extend_from_slice(&full.data[row..row + (w * 4) as usize]);
    }
    Rgba8Image {
        width: w,
        height: h,
        data,
    }
}

fn spawn_icon_sheet(ui: &mut UiDriver, sizes: &[f32]) {
    let fonts = ui.world().resource::<UiFonts>().clone();
    ui.spawn_stage(|commands, stage| {
        commands
            .entity(stage)
            .insert(Node {
                padding: UiRect::all(Val::Px(10.0)),
                row_gap: Val::Px(8.0),
                flex_direction: FlexDirection::Column,
                width: Val::Px(760.0),
                height: Val::Px(520.0),
                position_type: PositionType::Absolute,
                ..default()
            })
            .with_children(|p| {
                for size in sizes {
                    p.spawn((
                        Text::new(format!("{size:.0} px")),
                        fonts.mono(11.0, 400),
                        TextColor(tok(token::TEXT_TERTIARY)),
                    ));
                    p.spawn(Node {
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: Val::Px(6.0),
                        row_gap: Val::Px(4.0),
                        width: Val::Percent(100.0),
                        ..default()
                    })
                    .with_children(|row| {
                        for (i, icon) in Icon::ALL.iter().enumerate() {
                            row.spawn((
                                Text::new(icon.glyph().to_string()),
                                fonts.icon(*size),
                                TextColor(tok(token::TEXT_PRIMARY)),
                                IconCell {
                                    icon: i,
                                    size: *size,
                                },
                            ));
                        }
                        // The reference for "missing glyph": a private-use code point the font
                        // does not map.
                        row.spawn((
                            Text::new('\u{E0FF}'.to_string()),
                            fonts.icon(*size),
                            TextColor(tok(token::TEXT_PRIMARY)),
                            IconCell {
                                icon: usize::MAX,
                                size: *size,
                            },
                        ));
                    });
                }
            });
    });
}

#[test]
fn every_icon_renders_at_four_sizes_and_two_display_scales() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = rig(&format!("icons_dpr{dpr}"), dpr, Vec2::new(760.0, 520.0)) else {
            return;
        };
        let base = atlas(ui.world());
        spawn_icon_sheet(&mut ui, &SIZES);
        ui.wait_frames(6);
        let grown = atlas(ui.world());
        println!(
            "RESULT atlas dpr {dpr}: before {base:?}; after {} icons x {} sizes: {grown:?}",
            Icon::ALL.len(),
            SIZES.len()
        );
        let full = ui.screenshot();
        // Collect the cells and judge each one.
        let cells: Vec<(usize, f32, Rect)> = {
            let w = ui.world_mut();
            let mut q = w.query::<(Entity, &IconCell)>();
            let list: Vec<(Entity, usize, f32)> =
                q.iter(w).map(|(e, c)| (e, c.icon, c.size)).collect();
            list.into_iter()
                .map(|(e, icon, size)| (icon, size, node_rect(w, e)))
                .collect()
        };
        for size in SIZES {
            let missing = cells
                .iter()
                .find(|(i, s, _)| *i == usize::MAX && *s == size)
                .map(|(_, _, r)| crop_of(&full, *r, dpr, 0.0))
                .expect("the reference cell");
            let mut min_lit = usize::MAX;
            let mut blank = Vec::new();
            let mut tofu = Vec::new();
            for (i, _, r) in cells
                .iter()
                .filter(|(i, s, _)| *s == size && *i != usize::MAX)
            {
                let crop = crop_of(&full, *r, dpr, 0.0);
                let n = lit(&crop);
                min_lit = min_lit.min(n);
                if n < 6 {
                    blank.push(Icon::ALL[*i].lucide_name());
                }
                if crop == missing {
                    tofu.push(Icon::ALL[*i].lucide_name());
                }
            }
            println!(
                "RESULT icons dpr {dpr} size {size}: cell {:.1}x{:.1} logical px, fewest lit px {min_lit}, blank {blank:?}, tofu {tofu:?}",
                cells
                    .iter()
                    .find(|(i, s, _)| *i == 0 && *s == size)
                    .unwrap()
                    .2
                    .width(),
                cells
                    .iter()
                    .find(|(i, s, _)| *i == 0 && *s == size)
                    .unwrap()
                    .2
                    .height(),
            );
            assert!(
                blank.is_empty(),
                "dpr {dpr} size {size}: blank icons {blank:?}"
            );
            assert!(
                tofu.is_empty(),
                "dpr {dpr} size {size}: missing glyphs {tofu:?}"
            );
        }
        if dpr == 1.0 {
            ui.save("ux_icons_dpr1", Crop::All);
        } else {
            ui.save(
                "ux_icons_dpr2_crop",
                Crop::Rect(Rect::new(0.0, 0.0, 330.0, 190.0)),
            );
        }
        // One atlas page per (face, size): 100 icons never overflow into a second page, so the
        // growth is a flat 1 MiB (512 x 512 RGBA) per size.
        assert_eq!(
            grown.atlases, grown.keys,
            "dpr {dpr}: every (face, size) fits in one atlas page: {grown:?}"
        );
        assert_eq!(
            grown.bytes,
            grown.atlases as u64 * 1024 * 1024,
            "dpr {dpr}: {grown:?}"
        );
    }
}

#[test]
fn inter_and_jetbrains_mono_at_the_type_scale_with_tabular_figures() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = rig(&format!("type_dpr{dpr}"), dpr, Vec2::new(620.0, 430.0)) else {
            return;
        };
        let fonts = ui.world().resource::<UiFonts>().clone();
        let tnum = FontFeatures::builder()
            .enable(FontFeatureTag::TABULAR_FIGURES)
            .build();
        let base = atlas(ui.world());
        ui.spawn_stage(|commands, stage| {
            commands
                .entity(stage)
                .insert(Node {
                    padding: UiRect::all(Val::Px(12.0)),
                    row_gap: Val::Px(2.0),
                    flex_direction: FlexDirection::Column,
                    width: Val::Px(620.0),
                    height: Val::Px(430.0),
                    position_type: PositionType::Absolute,
                    ..default()
                })
                .with_children(|p| {
                    // The type scale of the proposal (§3.8.3): px / weight.
                    let scale = [
                        ("caption 11/400", 11.0, 400),
                        ("small 12/400", 12.0, 400),
                        ("body 13/400", 13.0, 400),
                        ("body 13/500", 13.0, 500),
                        ("body 13/600", 13.0, 600),
                        ("title 15/600", 15.0, 600),
                        ("heading 18/600", 18.0, 600),
                        ("display 24/600", 24.0, 600),
                    ];
                    for (name, px, w) in scale {
                        p.spawn((
                            Text::new(format!(
                                "{name}  Roughness 0.42 Base color #FBBF24 -> 2.50x"
                            )),
                            fonts.sans(px, w),
                            TextColor(tok(token::TEXT_PRIMARY)),
                            Node {
                                align_self: AlignSelf::FlexStart,
                                ..default()
                            },
                            TestId::new(format!("sans.{px}.{w}")),
                        ));
                    }
                    // Numbers in the mono face, in a column.
                    for (px, w) in [(12.0, 400), (13.0, 400), (13.0, 500)] {
                        for n in ["1111.111", "8888.888", "0.050", "-12.500", "1,024"] {
                            p.spawn((
                                Text::new(n),
                                fonts.mono(px, w),
                                TextColor(tok(token::ACCENT_COMPUTE)),
                                Node {
                                    align_self: AlignSelf::FlexStart,
                                    ..default()
                                },
                                TestId::new(format!("mono.{px}.{w}.{n}")),
                            ));
                        }
                    }
                    // Widths of the same two numbers in Inter, with and without `tnum`.
                    for (key, features) in [("plain", FontFeatures::default()), ("tnum", tnum)] {
                        for n in ["1111.11", "8888.88"] {
                            p.spawn((
                                Text::new(n),
                                TextFont {
                                    font_features: features.clone(),
                                    ..fonts.sans(13.0, 400)
                                },
                                TextColor(tok(token::TEXT_SECONDARY)),
                                Node {
                                    align_self: AlignSelf::FlexStart,
                                    ..default()
                                },
                                TestId::new(format!("inter.{key}.{n}")),
                            ));
                        }
                    }
                });
        });
        ui.wait_frames(6);
        let width = |ui: &mut UiDriver, id: &str| ui.rect(id).width();
        // Tabular: JetBrains Mono's digits all have one advance.
        let (a, b) = (
            width(&mut ui, "mono.13.400.1111.111"),
            width(&mut ui, "mono.13.400.8888.888"),
        );
        println!("RESULT tabular dpr {dpr}: mono 13px '1111.111' {a:.3} vs '8888.888' {b:.3}");
        assert!((a - b).abs() < 0.01, "mono digits are tabular: {a} vs {b}");
        // The mono face's weight 500 is wider or equal in the same glyph advance (monospace: equal).
        let (p1, p8) = (
            width(&mut ui, "inter.plain.1111.11"),
            width(&mut ui, "inter.plain.8888.88"),
        );
        let (t1, t8) = (
            width(&mut ui, "inter.tnum.1111.11"),
            width(&mut ui, "inter.tnum.8888.88"),
        );
        println!(
            "RESULT tabular dpr {dpr}: Inter 13px plain '1111.11' {p1:.3} vs '8888.88' {p8:.3}; with tnum {t1:.3} vs {t8:.3}"
        );
        assert!(
            (p1 - p8).abs() > 0.5,
            "Inter's default digits are proportional"
        );
        assert!(
            (t1 - t8).abs() < 0.01,
            "Inter with tnum has tabular digits: {t1} vs {t8}"
        );
        // Variable weight: the weights of the sans differ in width (the axis is applied).
        let w400 = width(&mut ui, "sans.13.400");
        let w600 = width(&mut ui, "sans.13.600");
        println!(
            "RESULT weight dpr {dpr}: Inter 13px line, wght 400 {w400:.2} vs 600 {w600:.2} logical px"
        );
        assert!(
            w600 > w400 + 1.0,
            "weight 600 is wider than 400: {w400} vs {w600}"
        );
        let grown = atlas(ui.world());
        println!("RESULT atlas dpr {dpr}: type specimen before {base:?}; after {grown:?}");
        if dpr == 1.0 {
            ui.save("ux_type_dpr1", Crop::All);
        } else {
            ui.save(
                "ux_type_dpr2_crop",
                Crop::Rect(Rect::new(0.0, 0.0, 400.0, 215.0)),
            );
        }
    }
}

// ---- (d) the multi-line note under the canvas scale ------------------------------------------

const NOTE: &str = "Albedo from the rock\nsecond line, tinted\nthird";

fn note_rig(zoom: f32, dpr: f32) -> Option<UiDriver> {
    let mut ui = rig(&format!("note_{zoom}_{dpr}"), dpr, Vec2::new(520.0, 300.0))?;
    let fonts = ui.world().resource::<UiFonts>().clone();
    ui.spawn_stage(|commands, stage| {
        // The "canvas": scaled around its center, as `node_canvas` scales its content.
        commands.entity(stage).with_children(|p| {
            p.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(130.0),
                    top: Val::Px(60.0),
                    width: Val::Px(260.0),
                    height: Val::Px(160.0),
                    ..default()
                },
                UiTransform::from_scale(Vec2::splat(zoom)),
                TestId::new("canvas"),
            ))
            .with_children(|c| {
                // A sticky note: a header strip and a 4-line text box.
                c.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        flex_direction: FlexDirection::Column,
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..default()
                    },
                    BackgroundColor(tok(token::ACCENT_MATERIALS_DIM)),
                    BorderColor::all(tok(token::ACCENT_MATERIALS)),
                ))
                .with_children(|n| {
                    n.spawn((
                        Text::new("Note"),
                        fonts.sans(11.0, 600),
                        TextColor(tok(token::ACCENT_MATERIALS)),
                        Node {
                            padding: UiRect::axes(Val::Px(8.0), Val::Px(3.0)),
                            ..default()
                        },
                    ));
                    n.spawn((
                        Node {
                            padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                            ..default()
                        },
                        TextInput,
                        TabIndex(0),
                        EditableText {
                            visible_lines: Some(4.0),
                            allow_newlines: true,
                            ..EditableText::new(NOTE)
                        },
                        fonts.sans(13.0, 400),
                        TextColor(tok(token::TEXT_PRIMARY)),
                        // Without it neither the caret nor the selection is drawn.
                        bevy::text::TextCursorStyle {
                            color: tok(token::ACCENT_GRAPH),
                            selection_color: tok(token::ACCENT_GRAPH).with_alpha(0.35),
                            unfocused_selection_color: tok(token::ACCENT_GRAPH).with_alpha(0.16),
                            ..default()
                        },
                        TestId::new("note"),
                    ));
                });
            });
        });
    });
    ui.wait_frames(8);
    Some(ui)
}

fn note_value(ui: &mut UiDriver) -> String {
    ui.text("note")
}

fn selected(ui: &mut UiDriver) -> Option<String> {
    let e = ui.find("note");
    ui.world()
        .get::<EditableText>(e)
        .and_then(|t| t.editor().selected_text().map(str::to_string))
}

/// Where line `n` (0-based) starts, in logical UI px of the screen, for a note at `zoom`.
fn line_start(ui: &mut UiDriver, n: usize) -> Vec2 {
    let r = ui.rect("note");
    // The box is `4 lines + padding` tall in canvas px; the layout scale is the transform's.
    let e = ui.find("note");
    let computed = ui.world().get::<ComputedNode>(e).unwrap();
    let canvas_h = computed.size().y * computed.inverse_scale_factor();
    let k = r.height() / canvas_h; // the canvas zoom
    let line_h = (canvas_h - 8.0) / 4.0;
    Vec2::new(
        r.min.x + (8.0 + 3.0) * k,
        r.min.y + (4.0 + line_h * (n as f32 + 0.5)) * k,
    )
}

#[test]
fn a_multi_line_note_is_edited_under_the_canvas_scale() {
    for (zoom, dpr) in [(0.75, 1.0), (1.0, 1.0), (1.5, 1.0), (2.0, 1.0), (1.5, 2.0)] {
        let Some(mut ui) = note_rig(zoom, dpr) else {
            return;
        };
        let label = format!("zoom {zoom} dpr {dpr}");
        assert_eq!(note_value(&mut ui), NOTE, "{label}: initial text");
        // The widget is 4 lines tall: `visible_lines` drives its height.
        let r = ui.rect("note");
        let computed_h = {
            let e = ui.find("note");
            let c = ui.world().get::<ComputedNode>(e).unwrap();
            c.size().y * c.inverse_scale_factor()
        };
        println!(
            "RESULT note {label}: box {:.1}x{:.1} on screen, {:.1} px tall in canvas px (4 lines + padding)",
            r.width(),
            r.height(),
            computed_h
        );
        // A click on the start of line 2 puts the caret there: typing X lands before "second".
        let at = line_start(&mut ui, 1);
        ui.click_at(at);
        ui.type_text("X");
        assert_eq!(
            note_value(&mut ui),
            "Albedo from the rock\nXsecond line, tinted\nthird",
            "{label}: click on line 2, type X"
        );
        // Enter splits the line at the caret.
        ui.key(KeyCode::Enter);
        assert_eq!(
            note_value(&mut ui),
            "Albedo from the rock\nX\nsecond line, tinted\nthird",
            "{label}: Enter splits"
        );
        ui.type_text("-");
        // Shift+Right extends a selection from the caret.
        ui.key(KeyCode::ArrowRight);
        ui.key_with(KeyCode::ArrowRight, &[KeyCode::ShiftLeft]);
        ui.key_with(KeyCode::ArrowRight, &[KeyCode::ShiftLeft]);
        ui.key_with(KeyCode::ArrowRight, &[KeyCode::ShiftLeft]);
        assert_eq!(
            selected(&mut ui).as_deref(),
            Some("eco"),
            "{label}: shift selection"
        );
        // Typing replaces it.
        ui.type_text("S");
        assert!(
            note_value(&mut ui).contains("\n-sSnd line"),
            "{label}: {}",
            note_value(&mut ui)
        );
        // Double click selects a word.
        let word = line_start(&mut ui, 0) + Vec2::new(26.0 * zoom, 0.0);
        ui.double_click_at(word);
        assert_eq!(
            selected(&mut ui).as_deref(),
            Some("Albedo"),
            "{label}: double click"
        );
        // A drag from line 1 to line 3 selects across lines.
        let from = line_start(&mut ui, 0);
        let to = line_start(&mut ui, 2) + Vec2::new(30.0 * zoom, 0.0);
        ui.drag(from, to);
        let sel = selected(&mut ui).unwrap_or_default();
        assert!(
            sel.starts_with("Albedo") && sel.contains('\n'),
            "{label}: drag selection {sel:?}"
        );
        println!(
            "RESULT note {label}: drag selected {} chars over {} lines",
            sel.len(),
            sel.lines().count()
        );
        if zoom == 1.5 && dpr == 1.0 {
            ui.save("ux_note_zoom1.5", Crop::All);
        }
        if zoom == 1.5 && dpr == 2.0 {
            ui.save(
                "ux_note_zoom1.5_dpr2_crop",
                Crop::Rect(Rect::new(110.0, 40.0, 410.0, 250.0)),
            );
        }
    }
}
