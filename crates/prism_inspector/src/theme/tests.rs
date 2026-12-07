//! The theme's own tests: the RON equals the table, the contrast of the §3.8.2 pairs, the font
//! atlas combination count, `UiPrefs` round trips, the Feathers mapping.

use std::collections::HashMap;

use bevy::feathers::theme::SemanticToken;

use super::colors::{Palette, TABLE, token as t};
use super::contrast::contrast_ratio;
use super::*;

fn palette() -> Palette {
    Palette::default()
}

#[test]
fn the_ron_file_is_the_table() {
    let file = ThemeFile::from_ron(DARK_RON).expect("prism_dark.ron parses");
    assert_eq!(
        file,
        ThemeFile::default_dark(),
        "prism_dark.ron drifted from colors::TABLE"
    );
    // And it round-trips through our own writer.
    assert_eq!(ThemeFile::from_ron(&file.to_ron()).unwrap(), file);
}

#[test]
fn token_names_are_unique_and_namespaced() {
    let mut seen = std::collections::HashSet::new();
    for (name, hex) in TABLE {
        assert!(seen.insert(*name), "duplicate token {name}");
        assert!(colors::parse_hex(hex).is_some(), "{name}: {hex}");
    }
    assert_eq!(t::SURFACE_CANVAS.to_string(), "prism.surface.canvas");
    assert_eq!(t::FOCUS_RING.to_string(), "prism.focus.ring");
}

#[test]
fn overrides_apply_and_unknown_tokens_are_refused() {
    let mut o = HashMap::new();
    o.insert("surface.base".to_string(), "#000000".to_string());
    let p = Palette::new(&o).unwrap();
    assert_eq!(
        p.color(t::SURFACE_BASE),
        colors::parse_hex("#000000").unwrap()
    );
    assert_eq!(
        p.color(t::SURFACE_RAISED),
        palette().color(t::SURFACE_RAISED)
    );
    o.insert("surface.nope".to_string(), "#000000".to_string());
    assert!(Palette::new(&o).unwrap_err().contains("surface.nope"));
    let mut bad = HashMap::new();
    bad.insert("surface.base".to_string(), "red".to_string());
    assert!(Palette::new(&bad).is_err());
    let file =
        ThemeFile::from_ron("(name: \"x\", colors: {\"text.primary\": \"#ffffff\"})").unwrap();
    assert_eq!(
        file.palette().unwrap().color(t::TEXT_PRIMARY),
        colors::parse_hex("#ffffff").unwrap()
    );
}

/// The contrast of every token pair of §3.8.2. The ratios in the proposal were computed, not
/// estimated; this keeps them true.
#[test]
fn contrast_of_the_token_pairs() {
    let p = palette();
    let c = |tok: bevy::feathers::theme::ThemeToken| p.color(tok);
    let (base, raised, high) = (c(t::SURFACE_BASE), c(t::SURFACE_RAISED), c(t::SURFACE_HIGH));
    let ratio = |fg, bg| contrast_ratio(c(fg), bg);
    let near = |got: f32, want: f32, what: &str| {
        assert!(
            (got - want).abs() < 0.06,
            "{what}: {got:.2} but §3.8.2 says {want}"
        );
    };

    // Text: at least 4.5 on every surface it is used on.
    near(ratio(t::TEXT_PRIMARY, base), 14.6, "text.primary on base");
    near(
        ratio(t::TEXT_PRIMARY, raised),
        13.6,
        "text.primary on raised",
    );
    near(ratio(t::TEXT_PRIMARY, high), 12.3, "text.primary on high");
    near(
        ratio(t::TEXT_SECONDARY, base),
        8.2,
        "text.secondary on base",
    );
    near(
        ratio(t::TEXT_SECONDARY, high),
        6.9,
        "text.secondary on high",
    );
    near(ratio(t::TEXT_TERTIARY, base), 4.9, "text.tertiary on base");
    near(
        ratio(t::TEXT_TERTIARY, raised),
        4.5,
        "text.tertiary on raised",
    );
    near(ratio(t::TEXT_TERTIARY, high), 4.1, "text.tertiary on high");
    for bg in [base, raised, high] {
        assert!(ratio(t::TEXT_PRIMARY, bg) >= 4.5);
        assert!(ratio(t::TEXT_SECONDARY, bg) >= 4.5);
    }
    for bg in [base, raised] {
        assert!(
            ratio(t::TEXT_TERTIARY, bg) >= 4.5,
            "tertiary text is for base and raised only"
        );
    }
    // The documented exception: tertiary on a field is under 4.5, so it is never essential text.
    assert!(ratio(t::TEXT_TERTIARY, high) < 4.5);
    // Disabled text is exempt, and stays under the 4.5 line on purpose.
    near(ratio(t::TEXT_DISABLED, base), 2.9, "text.disabled on base");

    // Accents and status colors read as text (and as UI components) on the window.
    for (tok, want) in [
        (t::ACCENT_COMPUTE, 8.3),
        (t::ACCENT_MATERIALS, 10.6),
        (t::ACCENT_VFX, 6.7),
        (t::ACCENT_GRAPH, 6.5),
        (t::ACCENT_TOOLS, 9.2),
        (t::STATUS_ERROR, 6.4),
        (t::STATUS_WARNING, 7.9),
        (t::STATUS_INFO, 7.0),
        (t::STATUS_SUCCESS, 9.2),
        (t::FOCUS_RING, 6.5),
    ] {
        let got = ratio(tok.clone(), base);
        near(got, want, &tok.to_string());
        assert!(got >= 4.5, "{tok}: {got:.2}");
    }
    // Pillar accents on the node canvas and on `surface.raised` stay above the 3:1 of a UI
    // component (the focus ring on the field fill too).
    for pillar in Pillar::ALL {
        for bg in [c(t::SURFACE_CANVAS), raised, high] {
            assert!(contrast_ratio(c(pillar.accent()), bg) >= 3.0, "{pillar:?}");
        }
    }
    assert!(ratio(t::FOCUS_RING, high) >= 3.0);
    // The dark label on a primary button (`text.on_accent` on each accent).
    for pillar in Pillar::ALL {
        assert!(
            contrast_ratio(c(t::TEXT_ON_ACCENT), c(pillar.accent())) >= 4.5,
            "the primary button of {pillar:?}"
        );
    }

    // Borders are decorative (every field also has a fill step, and state is never border-only):
    // the ratios are documented, not required.
    near(ratio(t::BORDER_SUBTLE, base), 1.2, "border.subtle");
    near(ratio(t::BORDER_DEFAULT, base), 1.6, "border.default");
    near(ratio(t::BORDER_STRONG, base), 2.3, "border.strong");
}

/// The surfaces step up in luminance, so a layer is always lighter than the one under it.
#[test]
fn surfaces_step_up() {
    use super::contrast::relative_luminance;
    let p = palette();
    let l = |tok| relative_luminance(bevy::color::Srgba::from(p.color(tok)));
    assert!(l(t::SURFACE_CANVAS) < l(t::SURFACE_BASE));
    assert!(l(t::SURFACE_BASE) < l(t::SURFACE_RAISED));
    assert!(l(t::SURFACE_RAISED) < l(t::SURFACE_HIGH));
    assert!(l(t::SURFACE_HIGH) < l(t::SURFACE_FLOAT));
}

/// The glyph atlas costs a page per (face, scaled size, weight): the type scale is a short fixed
/// list. This is the count the U0 spike said to keep (11 text + 4 icon sizes).
#[test]
fn the_type_scale_is_a_short_fixed_list() {
    assert_eq!(TextRole::ALL.len(), 11);
    for density in Density::ALL {
        let combos = PrismTheme::font_combinations(density);
        assert!(
            combos.len() <= 11,
            "{density:?}: {} combinations",
            combos.len()
        );
        // Every role resolves to one of the weights the variable subsets hold.
        for role in TextRole::ALL {
            let s = role.style(density);
            assert!(matches!(s.weight, 400 | 500 | 600), "{role:?}");
        }
    }
    assert_eq!(
        PrismTheme::font_combinations(Density::Comfortable).len(),
        11
    );
    // Text at the default density plus the icons: the pages of a session at the default scale.
    assert_eq!(ICON_SIZES.len(), 4);
    assert!(PrismTheme::font_combinations(Density::Comfortable).len() + ICON_SIZES.len() <= 15);
    // The scale of §3.8.3: caption 11, small 12, body 13, title 15, heading 18, display 24.
    let px = |r: TextRole| r.style(Density::Comfortable).px;
    assert_eq!(
        [
            TextRole::Caption,
            TextRole::Small,
            TextRole::Body,
            TextRole::Title,
            TextRole::Heading,
            TextRole::Display
        ]
        .map(px),
        [11.0, 12.0, 13.0, 15.0, 18.0, 24.0]
    );
    assert_eq!(TextRole::Body.style(Density::Comfortable).line, 20.0);
}

#[test]
fn the_scales_match_the_proposal() {
    assert_eq!(SPACE, [2.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0]);
    assert_eq!(space(1), 2.0);
    assert_eq!(space(8), 32.0);
    assert_eq!((radius::SM, radius::MD, radius::LG), (3.0, 6.0, 10.0));
    let m = |d: Density| d.metrics();
    assert_eq!(
        (
            m(Density::Compact).row,
            m(Density::Compact).gap,
            m(Density::Compact).body_px
        ),
        (22.0, 4.0, 12.0)
    );
    assert_eq!(
        (
            m(Density::Comfortable).row,
            m(Density::Comfortable).gap,
            m(Density::Comfortable).body_px
        ),
        (26.0, 6.0, 13.0)
    );
    assert_eq!(
        (
            m(Density::Spacious).row,
            m(Density::Spacious).gap,
            m(Density::Spacious).body_px
        ),
        (32.0, 8.0, 14.0)
    );
    // Hit targets: 20 in Compact, 24 in Comfortable, 32 in Spacious; a field is never under it.
    assert_eq!(
        (
            m(Density::Compact).hit,
            m(Density::Comfortable).hit,
            m(Density::Spacious).hit
        ),
        (20.0, 24.0, 32.0)
    );
    for d in Density::ALL {
        assert!(m(d).field >= m(d).hit && m(d).row >= m(d).hit);
    }
    // Elevation: popover and modal have a shadow, flat and raised do not.
    assert_eq!(Elevation::Popover.shadow(), Some((8.0, 24.0)));
    assert_eq!(Elevation::Modal.shadow(), Some((16.0, 48.0)));
    assert!(Elevation::Raised.shadow().is_none() && Elevation::Raised.bordered());
    // Motion: 80, 140, 220 ms, and zero under reduce_motion.
    let ms = |m: Motion, r| m.duration(r).as_millis();
    assert_eq!(
        [
            ms(Motion::Fast, false),
            ms(Motion::Base, false),
            ms(Motion::Slow, false)
        ],
        [80, 140, 220]
    );
    assert_eq!(
        [
            ms(Motion::Fast, true),
            ms(Motion::Base, true),
            ms(Motion::Slow, true)
        ],
        [0, 0, 0]
    );
    assert!((ease_out_cubic(0.0)).abs() < 1e-6 && (ease_out_cubic(1.0) - 1.0).abs() < 1e-6);
}

#[test]
fn ui_prefs_round_trip() {
    let prefs = UiPrefs {
        density: Density::Spacious,
        ui_scale: 1.5,
        theme: ThemeName::Dark,
        reduce_motion: true,
        key_map: "blender".into(),
        details: [(
            "materials.Look".to_string(),
            super::prefs::DetailsPrefs {
                expanded: vec!["surface".into()],
                collapsed: vec![],
                favorites: vec!["roughness".into()],
            },
        )]
        .into_iter()
        .collect(),
        zone_width: 640.0,
        drawer_open: true,
        drawer_height: 300.0,
        drawer_tab: "code".into(),
        inset_viewport: true,
        last_panel: "Buffers".into(),
        sub_tabs: [("Compute".to_string(), "Buffers".to_string())]
            .into_iter()
            .collect(),
        do_not_disturb: true,
        graph_blackboard_w: 300.0,
        graph_blackboard_open: false,
        graph_drawer_h: 220.0,
        graph_drawer_open: false,
        graph_drawer_tab: "code".into(),
        graph_overlay_mode: true,
        recents: vec!["panel.nodes".into()],
        usage: [("panel.nodes".to_string(), 3)].into_iter().collect(),
        quick_recent: vec!["op:Mix".into(), "op:Mul".into()],
        quick_favorites: vec!["op:Dot".into()],
        quick_counts: [("op:Mix".to_string(), 2.5)].into_iter().collect(),
    };
    assert_eq!(UiPrefs::from_ron(&prefs.to_ron()).unwrap(), prefs);
    // Through a file, creating the folder.
    let dir = std::env::temp_dir().join(format!("prism_ui_prefs_{}", std::process::id()));
    let path = dir.join(".prism/ui.ron");
    assert!(UiPrefs::load(&path).is_none(), "no file, no prefs");
    prefs.save(&path).unwrap();
    assert_eq!(UiPrefs::load(&path), Some(prefs));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ui_prefs_tolerate_old_and_odd_files() {
    // A missing field takes its default; an unknown one is ignored; the scale is clamped.
    let p = UiPrefs::from_ron("(density: Compact, ui_scale: 9.0, from_the_future: 1)").unwrap();
    assert_eq!(p.density, Density::Compact);
    assert_eq!(p.ui_scale, UI_SCALE_RANGE.1);
    assert!(!p.reduce_motion);
    assert_eq!(p.key_map, "default");
    assert_eq!(UiPrefs::from_ron("()").unwrap(), UiPrefs::default());
    // The layout is clamped to its limits (§3.1: 360 to 960).
    let p = UiPrefs::from_ron("(zone_width: 5000.0, drawer_height: 1.0)").unwrap();
    assert_eq!(p.zone_width, ZONE_WIDTH.1);
    assert_eq!(p.drawer_height, DRAWER_HEIGHT.0);
    assert!(UiPrefs::from_ron("(density: Huge)").is_err());
    // A broken file loads as the defaults (with a warning), never a panic.
    let dir = std::env::temp_dir().join(format!("prism_ui_prefs_bad_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ui.ron");
    std::fs::write(&path, "not ron {{").unwrap();
    assert_eq!(UiPrefs::load(&path), Some(UiPrefs::default()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every Feathers token resolves to one of our colors: nothing is left magenta, and each of our
/// tokens is assigned.
#[test]
fn the_feathers_theme_resolves_every_token() {
    let p = palette();
    let props = theme_props(&p);
    for (token, semantic) in &props.token_assignments {
        assert!(
            props.semantic_base.contains_key(semantic),
            "{token}: its semantic token {semantic:?} has no color"
        );
    }
    for (name, _) in TABLE {
        let token = bevy::feathers::theme::ThemeToken::new(format!("prism.{name}").into());
        let sem = props.token_assignments.get(&token).expect("assigned");
        assert_eq!(&SemanticToken::new(format!("prism.{name}").into()), sem);
    }
    // Spot checks of the re-pointing: the window is `surface.base`, the focus ring ours.
    assert_eq!(props.color(&tokens::WINDOW_BG), p.color(t::SURFACE_BASE));
    assert_eq!(props.color(&tokens::FOCUS_RING), p.color(t::FOCUS_RING));
    assert_eq!(props.color(&tokens::TEXT_MAIN), p.color(t::TEXT_PRIMARY));
    // A control is one step lighter than the surface it sits on, at every level.
    assert_ne!(
        props.context_color(&tokens::SLIDER_BG, SurfaceLevel::Base),
        props.context_color(&tokens::SLIDER_BG, SurfaceLevel::Highest)
    );
}

/// Every text and fill pair a Feathers **button** draws, resolved through our theme (U2: the
/// primary button drew light text on a light accent): at least 4.5 to 1 in every state, the
/// disabled ones exempt. The accent fills are light (violet, amber): their labels are dark.
#[test]
fn contrast_of_the_button_text_and_fill_pairs() {
    use bevy::feathers::tokens as f;
    let props = theme_props(&palette());
    let c = |tok: &bevy::feathers::theme::ThemeToken| props.color(tok);
    let pairs = [
        // Primary: a dark label on the accent, resting, hovered and pressed.
        (f::BUTTON_PRIMARY_TEXT, f::BUTTON_PRIMARY_BG),
        (f::BUTTON_PRIMARY_TEXT, f::BUTTON_PRIMARY_BG_HOVER),
        (f::BUTTON_PRIMARY_TEXT, f::BUTTON_PRIMARY_BG_PRESSED),
        // Normal: the light label on the field fills.
        (f::BUTTON_TEXT, f::BUTTON_BG),
        (f::BUTTON_TEXT, f::BUTTON_BG_HOVER),
        (f::BUTTON_TEXT, f::BUTTON_BG_PRESSED),
        // Plain: on the window and on a hovered, pressed item.
        (f::BUTTON_TEXT, f::BUTTON_PLAIN_BG_HOVER),
        (f::BUTTON_TEXT, f::BUTTON_PLAIN_BG_PRESSED),
        // Menus and lists, inputs and sliders.
        (f::MENUITEM_TEXT, f::MENUITEM_BG_HOVER),
        (f::MENUITEM_TEXT, f::MENUITEM_BG_PRESSED),
        (f::TEXT_INPUT_TEXT, f::TEXT_INPUT_BG),
        (f::SLIDER_TEXT, f::SLIDER_BG),
    ];
    for (text, fill) in &pairs {
        let (fg, bg) = (c(text), c(fill));
        let ratio = contrast_ratio(fg, bg);
        assert!(ratio >= 4.5, "{text} on {fill}: {ratio:.2} to 1");
    }
    // The label of a primary button is the dark one: the light normal label on the same fill is
    // the contrast failure this test exists for.
    let light_on_accent = contrast_ratio(c(&f::BUTTON_TEXT), c(&f::BUTTON_PRIMARY_BG));
    assert!(light_on_accent < 4.5, "{light_on_accent:.2}");
    for pillar in Pillar::ALL {
        assert!(
            contrast_ratio(c(&f::BUTTON_PRIMARY_TEXT), c(&pillar.accent())) >= 4.5,
            "{pillar:?}"
        );
        assert!(
            contrast_ratio(c(&f::BUTTON_PRIMARY_TEXT), c(&pillar.strong())) >= 4.5,
            "{pillar:?} hovered"
        );
    }
}
