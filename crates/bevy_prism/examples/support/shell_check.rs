//! The shell phase of the `grass` inspector script (U3, `docs/ux-overhaul-proposal.md` §8.1): with
//! `--features inspector` and `PRISM_INSPECTOR_CHECK=1` it
//!
//! 1. opens each of the six groups **by key** (`Ctrl+1` to `Ctrl+6`),
//! 2. opens each of them **by the palette** (`Ctrl+K`, a query, `Enter`),
//! 3. **resizes the zone with a real pointer** (press on the splitter, drag, release),
//! 4. runs **ten commands** through the palette and checks what each did,
//! 5. takes the pictures of the report (`PRISM_INSPECTOR_SHOTS=<folder>`): the six panels, the
//!    palette over the scene, a narrow zone, the drawer, the settings.
//!
//! The keys and the pointer are the real input messages (`KeyboardInput`, `PointerInput`), not
//! commands; the text of the palette's input is set on its `EditableText` (typing it a character
//! a frame would take as long as the rest of the script).

use bevy::camera::RenderTarget;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput, NativeKey};
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::text::EditableText;
use bevy::window::PrimaryWindow;
use bevy_prism::debug::DebugSettings;
use bevy_prism::example::ExampleCaptures;
use bevy_prism::inspector::shell::palette::PaletteState;
use bevy_prism::inspector::shell::{DrawerTab, PageRegistry, ShellLayout, ShellMetrics};
use bevy_prism::inspector::{CurrentView, InspectorUi, InspectorUiCommand, Panel, ViewSelection};

/// Frames the phase takes (the script that includes it skips this many frames of its own).
/// The frames the phase takes: 500, and 740 more when `PRISM_INSPECTOR_SHOTS` asks for the pictures
/// of the Compute pages (they wait for the page to settle, so they take their time).
pub fn len() -> u32 {
    if std::env::var("PRISM_INSPECTOR_SHOTS").is_ok() { 740 } else { 500 }
}

/// What the phase found.
#[derive(Resource, Default)]
pub struct ShellOut {
    pub notes: Vec<String>,
    pub failures: Vec<String>,
}

impl ShellOut {
    fn ok(&mut self, cond: bool, what: impl Into<String>) {
        if cond {
            self.notes.push(what.into());
        } else {
            self.failures.push(what.into());
        }
    }
}

type Act = Box<dyn Fn(&mut World, &mut ShellOut) + Send + Sync>;

/// The steps, as `(frame, what)`.
fn program() -> Vec<(u32, Act)> {
    let mut p: Vec<(u32, Act)> = Vec::new();
    let mut t = 0;
    let mut at = |gap: u32, f: Act| {
        t += gap;
        p.push((t, f));
    };

    // ---- 0. the shell as the script finds it ------------------------------------------------
    at(
        0,
        Box::new(|w, _| {
            w.write_message(InspectorUiCommand::Open(true));
            w.write_message(InspectorUiCommand::ZoneWidth(520.0));
            w.write_message(InspectorUiCommand::Show(Panel::Materials));
        }),
    );

    // ---- 1. each group by key, with its picture ----------------------------------------------
    let groups: [(KeyCode, Panel, &str); 6] = [
        (KeyCode::Digit2, Panel::Textures, "shell_2_textures"),
        (KeyCode::Digit3, Panel::Compute, "shell_3_compute"),
        (KeyCode::Digit4, Panel::Nodes, "shell_4_nodes"),
        (KeyCode::Digit5, Panel::Vfx, "shell_5_vfx"),
        (KeyCode::Digit6, Panel::Errors, "shell_6_problems"),
        (KeyCode::Digit1, Panel::Materials, "shell_1_materials"),
    ];
    for (key, panel, shot_name) in groups {
        at(8, Box::new(move |w, _| chord(w, &[KeyCode::ControlLeft], key, true)));
        at(1, Box::new(move |w, _| chord(w, &[KeyCode::ControlLeft], key, false)));
        at(
            9,
            Box::new(move |w, o| {
                // A group opens on the page it was left on (Compute: Dependencies, here).
                let ui = w.resource::<InspectorUi>();
                let (now, ready) = (ui.panel, ui.details(ui.panel).is_some());
                let pages = w.resource::<PageRegistry>();
                o.ok(
                    pages.group_of(now) == pages.group_of(panel) && ready,
                    format!(
                        "Ctrl+{} opens {panel:?} ({now:?} shows, page ready: {ready})",
                        key_name(key)
                    ),
                );
                shot(w, shot_name);
            }),
        );
    }

    // ---- 2. each group by the palette ---------------------------------------------------------
    let by_palette: [(&str, &str, Panel); 6] = [
        ("Open panel: Textures", "panel.textures", Panel::Textures),
        ("Compute: Buffers", "panel.compute.buffers", Panel::Buffers),
        ("Open panel: Nodes", "panel.nodes", Panel::Nodes),
        ("Open panel: VFX", "panel.vfx", Panel::Vfx),
        ("Show problems", "problems.open", Panel::Errors),
        ("Open panel: Materials", "panel.materials", Panel::Materials),
    ];
    for (query, id, panel) in by_palette {
        palette_run(&mut at, query, id, move |w, o| {
            let ui = w.resource::<InspectorUi>();
            o.ok(ui.panel == panel, format!("the palette runs `{query}` ({:?} shows)", ui.panel));
        });
    }

    // ---- 3. the zone, resized with a real pointer --------------------------------------------
    at(
        8,
        Box::new(|w, _| {
            let from = handle_center(w);
            move_pointer(w, from);
        }),
    );
    at(
        3,
        Box::new(|w, _| {
            let from = handle_center(w);
            button(w, from, true);
            w.insert_resource(DragFrom(from));
        }),
    );
    for k in 1..=4 {
        at(
            2,
            Box::new(move |w, _| {
                let from = w.resource::<DragFrom>().0;
                move_pointer(w, from + Vec2::new(-25.0 * k as f32, 0.0));
            }),
        );
    }
    at(
        2,
        Box::new(|w, o| {
            let to = w.resource::<DragFrom>().0 + Vec2::new(-100.0, 0.0);
            button(w, to, false);
            o.notes.push("pointer: press, four moves, release on the splitter".into());
        }),
    );
    at(
        6,
        Box::new(|w, o| {
            let width = w.resource::<ShellLayout>().width;
            let zone = w.resource::<ShellMetrics>().zone_width;
            o.ok(
                (width - 620.0).abs() < 2.0 && (zone - 620.0).abs() < 2.0,
                format!("a real drag of the splitter: zone {zone:.0} px (layout {width:.0}), 100 px wider"),
            );
        }),
    );

    // ---- 4. ten commands through the palette --------------------------------------------------
    type Check = fn(&World) -> bool;
    let commands: [(&str, &str, Check, &str); 10] = [
        (
            "Zone width: 720",
            "layout.zone.720",
            |w| (w.resource::<ShellLayout>().width - 720.0).abs() < 1.0,
            "the zone is 720 px",
        ),
        (
            "Drawer: Problems",
            "layout.drawer.problems",
            |w| {
                let l = w.resource::<ShellLayout>();
                l.drawer_open && l.drawer_tab == DrawerTab::Problems
            },
            "the drawer shows Problems",
        ),
        (
            "Drawer: Code",
            "layout.drawer.code",
            |w| w.resource::<ShellLayout>().drawer_tab == DrawerTab::Code,
            "the drawer shows Code",
        ),
        (
            "Toggle drawer",
            "layout.drawer",
            |w| !w.resource::<ShellLayout>().drawer_open,
            "the drawer is hidden",
        ),
        (
            "View mode: Normal",
            "view.mode.normal",
            |w| {
                w.resource::<CurrentView>().0
                    == ViewSelection::Prism(bevy_prism::debug::DebugView::Normal)
            },
            "the view mode is Normal",
        ),
        (
            "View mode: Lit",
            "view.mode.lit",
            |w| {
                w.resource::<CurrentView>().0
                    == ViewSelection::Prism(bevy_prism::debug::DebugView::Lit)
            },
            "the view mode is Lit again",
        ),
        (
            "Toggle NaN detector",
            "nan.toggle",
            |w| w.resource::<DebugSettings>().nan_detector,
            "the NaN detector is on",
        ),
        (
            "Toggle NaN detector",
            "nan.toggle",
            |w| !w.resource::<DebugSettings>().nan_detector,
            "the NaN detector is off",
        ),
        (
            "Zone width: 520",
            "layout.zone.520",
            |w| (w.resource::<ShellLayout>().width - 520.0).abs() < 1.0,
            "the zone is 520 px again",
        ),
        (
            "Compute: Dependencies",
            "panel.compute.dependencies",
            |w| w.resource::<InspectorUi>().panel == Panel::Graph,
            "the Dependencies sub-tab shows",
        ),
    ];
    for (query, id, check, what) in commands {
        palette_run(&mut at, query, id, move |w, o| {
            o.ok(check(w), format!("command `{query}`: {what}"));
        });
    }

    // ---- 5. the pictures: the palette over the scene, a narrow zone, the settings -------------
    at(
        4,
        Box::new(|w, _| {
            w.write_message(InspectorUiCommand::Show(Panel::Materials));
        }),
    );
    at(12, Box::new(|w, _| chord(w, &[KeyCode::ControlLeft], KeyCode::KeyK, true)));
    at(1, Box::new(|w, _| chord(w, &[KeyCode::ControlLeft], KeyCode::KeyK, false)));
    at(3, Box::new(|w, _| set_palette_text(w, "mat")));
    at(
        4,
        Box::new(|w, o| {
            shot(w, "shell_palette");
            let st = w.resource::<PaletteState>();
            o.ok(
                st.is_open() && st.results() > 0,
                format!("palette over the scene: {} results for `mat`", st.results()),
            );
        }),
    );
    at(3, Box::new(|w, _| press_key(w, KeyCode::Escape, true)));
    at(1, Box::new(|w, _| press_key(w, KeyCode::Escape, false)));
    at(
        3,
        Box::new(|w, _| {
            w.write_message(InspectorUiCommand::ZoneWidth(380.0));
        }),
    );
    at(
        8,
        Box::new(|w, _| {
            shot(w, "shell_narrow_380");
            w.write_message(InspectorUiCommand::ZoneWidth(460.0));
        }),
    );
    at(
        8,
        Box::new(|w, _| {
            shot(w, "shell_narrow_460");
            w.write_message(InspectorUiCommand::ZoneWidth(520.0));
            w.write_message(InspectorUiCommand::Show(Panel::Compute));
            w.write_message(InspectorUiCommand::Drawer(Some(DrawerTab::Problems)));
        }),
    );
    at(
        10,
        Box::new(|w, _| {
            shot(w, "shell_drawer");
            w.write_message(InspectorUiCommand::Drawer(None));
            w.write_message(InspectorUiCommand::Settings(true));
        }),
    );
    at(
        8,
        Box::new(|w, _| {
            shot(w, "shell_settings");
            w.write_message(InspectorUiCommand::Settings(false));
            w.write_message(InspectorUiCommand::Show(Panel::Materials));
        }),
    );
    // ---- 6. the pictures of the Compute pages (U9), taken once the page has settled: the status
    // bar's UI cost is a mean over the last frames, so it only means something after the build.
    for (panel, name) in std::env::var("PRISM_INSPECTOR_SHOTS").map_or(vec![], |_| {
        vec![
            (Panel::Compute, "u9_compute"),
            (Panel::Buffers, "u9_buffers"),
            (Panel::Graph, "u9_dependencies"),
            (Panel::Errors, "u9_problems"),
        ]
    }) {
        at(
            2,
            Box::new(move |w, _| {
                w.write_message(InspectorUiCommand::Show(panel));
            }),
        );
        at(
            60,
            Box::new(move |w, _| {
                shot(w, name);
            }),
        );
    }
    at(
        8,
        Box::new(|w, o| {
            o.ok(
                w.resource::<InspectorUi>().open && !w.resource::<PaletteState>().is_open(),
                "the shell is open and quiet at the end of the phase",
            );
        }),
    );
    assert!(t < len(), "the phase takes {t} frames, len() is {}", len());
    p
}

/// Runs the step of frame `f` of the phase (frames since it began), if there is one.
pub fn run(world: &mut World, f: u32) {
    if !world.contains_resource::<ShellOut>() {
        world.insert_resource(ShellOut::default());
    }
    let program = program_cached();
    for (frame, act) in program.iter() {
        if *frame == f {
            let mut out = std::mem::take(&mut *world.resource_mut::<ShellOut>());
            act(world, &mut out);
            *world.resource_mut::<ShellOut>() = out;
        }
    }
}

fn program_cached() -> &'static Vec<(u32, Act)> {
    static P: std::sync::OnceLock<Vec<(u32, Act)>> = std::sync::OnceLock::new();
    P.get_or_init(program)
}

/// What the phase found: `(notes, failures)`.
pub fn result(world: &World) -> (Vec<String>, Vec<String>) {
    world
        .get_resource::<ShellOut>()
        .map(|o| (o.notes.clone(), o.failures.clone()))
        .unwrap_or_default()
}

// ---- the palette ------------------------------------------------------------------------------

/// `Ctrl+K`, the query, a check that the right command is highlighted, `Enter`, then `check`.
fn palette_run(
    at: &mut impl FnMut(u32, Act),
    query: &'static str,
    id: &'static str,
    check: impl Fn(&mut World, &mut ShellOut) + Send + Sync + 'static,
) {
    at(6, Box::new(|w, _| chord(w, &[KeyCode::ControlLeft], KeyCode::KeyK, true)));
    at(1, Box::new(|w, _| chord(w, &[KeyCode::ControlLeft], KeyCode::KeyK, false)));
    at(2, Box::new(move |w, _| set_palette_text(w, query)));
    at(
        3,
        Box::new(move |w, o| {
            let st = w.resource::<PaletteState>();
            let selected = st.selected_id();
            o.ok(
                st.is_open() && selected.as_deref() == Some(id),
                format!("palette `{query}` highlights {selected:?}, wanted `{id}`"),
            );
            press_key(w, KeyCode::Enter, true);
        }),
    );
    at(1, Box::new(|w, _| press_key(w, KeyCode::Enter, false)));
    at(4, Box::new(check));
}

fn set_palette_text(world: &mut World, text: &str) {
    let Some(input) = world.resource::<PaletteState>().input() else {
        return;
    };
    if let Some(mut e) = world.get_mut::<EditableText>(input) {
        e.editor_mut().set_text(text);
        e.queue_edit(bevy::text::TextEdit::TextEnd(false));
    }
}

// ---- the keys ----------------------------------------------------------------------------------

fn key_name(k: KeyCode) -> String {
    format!("{k:?}").replace("Digit", "")
}

fn logical(code: KeyCode) -> (Key, Option<String>) {
    match code {
        KeyCode::ControlLeft => (Key::Control, None),
        KeyCode::Escape => (Key::Escape, None),
        KeyCode::Enter => (Key::Enter, None),
        KeyCode::KeyK => (Key::Character("k".into()), Some("k".into())),
        KeyCode::Digit1 => (Key::Character("1".into()), Some("1".into())),
        KeyCode::Digit2 => (Key::Character("2".into()), Some("2".into())),
        KeyCode::Digit3 => (Key::Character("3".into()), Some("3".into())),
        KeyCode::Digit4 => (Key::Character("4".into()), Some("4".into())),
        KeyCode::Digit5 => (Key::Character("5".into()), Some("5".into())),
        KeyCode::Digit6 => (Key::Character("6".into()), Some("6".into())),
        _ => (Key::Unidentified(NativeKey::Unidentified), None),
    }
}

fn key_event(world: &mut World, code: KeyCode, state: ButtonState) {
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap_or(Entity::PLACEHOLDER);
    let (key, text) = logical(code);
    world.write_message(KeyboardInput {
        key_code: code,
        logical_key: key,
        state,
        text: if state == ButtonState::Pressed { text.map(Into::into) } else { None },
        repeat: false,
        window,
    });
}

/// Presses (or releases) a modifier and a key together.
fn chord(world: &mut World, mods: &[KeyCode], key: KeyCode, press: bool) {
    let state = if press { ButtonState::Pressed } else { ButtonState::Released };
    if press {
        for m in mods {
            key_event(world, *m, state);
        }
        key_event(world, key, state);
    } else {
        key_event(world, key, state);
        for m in mods {
            key_event(world, *m, state);
        }
    }
}

fn press_key(world: &mut World, key: KeyCode, press: bool) {
    chord(world, &[], key, press);
}

// ---- the pointer -------------------------------------------------------------------------------

#[derive(Resource)]
struct DragFrom(Vec2);

fn location(world: &mut World, ui: Vec2) -> Option<Location> {
    let window = world.query_filtered::<Entity, With<PrimaryWindow>>().single(world).ok();
    let target = {
        let mut q = world.query_filtered::<&RenderTarget, With<bevy::ui::IsDefaultUiCamera>>();
        q.iter(world).next()?.normalize(window)?
    };
    let scale = world.get_resource::<UiScale>().map_or(1.0, |s| s.0);
    Some(Location { target, position: ui * scale })
}

fn pointer(world: &mut World, ui: Vec2, action: PointerAction) {
    if let Some(location) = location(world, ui) {
        world.write_message(PointerInput::new(PointerId::Mouse, location, action));
    }
}

/// Moves the pointer. A move carries its delta: picking ignores a move that is zero (no drag).
fn move_pointer(world: &mut World, to: Vec2) {
    let from = world.get_resource::<PointerAt>().map_or(to, |p| p.0);
    world.insert_resource(PointerAt(to));
    pointer(world, to, PointerAction::Move { delta: to - from });
}

/// Where the script's pointer is.
#[derive(Resource)]
struct PointerAt(Vec2);

fn button(world: &mut World, at: Vec2, press: bool) {
    let b = PointerButton::Primary;
    pointer(world, at, if press { PointerAction::Press(b) } else { PointerAction::Release(b) });
}

/// The center of the zone's splitter handle, in UI px.
fn handle_center(world: &mut World) -> Vec2 {
    let handle =
        world.resource::<InspectorUi>().shell().map(|s| s.handle).expect("the shell is open");
    let (c, t) = (
        world.get::<ComputedNode>(handle).expect("a computed node"),
        world.get::<UiGlobalTransform>(handle).expect("a transform"),
    );
    // Physical px through the node's inverse scale factor: UI px.
    t.affine().translation * c.inverse_scale_factor()
}

// ---- the pictures ------------------------------------------------------------------------------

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
    world.flush();
}
