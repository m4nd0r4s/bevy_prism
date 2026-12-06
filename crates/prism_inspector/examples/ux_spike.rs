//! **SPIKE** examples of U0 (prism-az1.2, `docs/spikes/ux.md`): four scenes to feel with a real
//! mouse and trackpad (`docs/ux/hand-check.md`) and to measure in release (`PRISM_UI_BENCH=1`).
//!
//!   cargo run -p prism_inspector --example ux_spike --release -- splitter   # (c) resize the zone
//!   cargo run -p prism_inspector --example ux_spike --release -- popover    # (b) tooltips, menu
//!   cargo run -p prism_inspector --example ux_spike --release -- notes      # (d) multi-line notes
//!   cargo run -p prism_inspector --example ux_spike --release -- wire       # (e) flowing wires
//!   PRISM_UI_BENCH=1 cargo run -p prism_inspector --example ux_spike --release -- splitter
//!
//! `PRISM_UI_BENCH=1` runs a script (synthetic pointer drag through the real picking path), prints
//! `RESULT` lines (frame time and main-world CPU, as the G5 harness does) and exits.
//! `PRISM_UI_ROWS=1200` sets the rows (five entities each) of the splitter's column.

use std::collections::VecDeque;

use bevy::feathers::FeathersPlugins;
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::events::PointerScroll;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui_widgets::TextInput;
use bevy::window::PresentMode;
use bevy::winit::{UpdateMode, WinitSettings};
use prism_inspector::fonts::{UiFonts, UiFontsPlugin};
use prism_inspector::spikes::bench::{Frames, FramesPlugin};
use prism_inspector::spikes::popover::{PopoverSpikePlugin, TooltipText, context_menu_on};
use prism_inspector::spikes::splitter::{Splitter, spawn_heavy_column, spawn_splitter};
use prism_inspector::spikes::wire::{FlowWireMaterial, FlowWirePlugin, spawn_flow_wire};
use prism_inspector::testing::{TestId, input, node_rect};

#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
enum Scene {
    Splitter,
    Popover,
    Notes,
    Wire,
}

#[derive(Resource)]
struct Bench(bool);

fn main() {
    let scene = match std::env::args().nth(1).as_deref() {
        Some("popover") => Scene::Popover,
        Some("notes") => Scene::Notes,
        Some("wire") => Scene::Wire,
        Some("splitter") | None => Scene::Splitter,
        Some(other) => panic!("unknown scene {other}: splitter, popover, notes or wire"),
    };
    let bench = std::env::var("PRISM_UI_BENCH").is_ok_and(|v| v == "1");
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: format!("Prism UX spike: {scene:?}"),
                resolution: (1400, 860).into(),
                present_mode: if bench { PresentMode::AutoNoVsync } else { default() },
                ..default()
            }),
            ..default()
        }),
        FeathersPlugins,
        UiFontsPlugin,
        PopoverSpikePlugin,
        FlowWirePlugin,
        FramesPlugin,
    ))
    .insert_resource(UiTheme(create_dark_theme()))
    .insert_resource(scene)
    .insert_resource(Bench(bench))
    .insert_resource(ClearColor(Color::srgb_u8(0x16, 0x18, 0x1d)))
    .add_systems(Startup, setup);
    if bench {
        app.insert_resource(WinitSettings {
            focused_mode: UpdateMode::Continuous,
            unfocused_mode: UpdateMode::Continuous,
        })
        .insert_resource(Script::default())
        .add_systems(Update, run_script);
    }
    app.run();
}

fn text(fonts: &UiFonts, s: impl Into<String>, px: f32, color: Color) -> impl Bundle {
    (Text::new(s), fonts.sans(px, 400), TextColor(color), Pickable::IGNORE)
}

const DIM: Color = Color::srgb(0.667, 0.694, 0.745);

fn setup(
    mut commands: Commands,
    scene: Res<Scene>,
    fonts: Res<UiFonts>,
    mut materials: ResMut<Assets<FlowWireMaterial>>,
) {
    commands.spawn((Camera2d, IsDefaultUiCamera));
    // A root node's percentages have nothing to resolve against: size it with the viewport units.
    let root = commands.spawn(Node { width: vw(100), height: vh(100), ..default() }).id();
    match *scene {
        Scene::Splitter => splitter_scene(&mut commands, root, &fonts),
        Scene::Popover => popover_scene(&mut commands, root, &fonts),
        Scene::Notes => notes_scene(&mut commands, root, &fonts),
        Scene::Wire => wire_scene(&mut commands, root, &fonts, &mut materials, 24),
    }
}

use bevy::ui::IsDefaultUiCamera;

// ---- (c) splitter -----------------------------------------------------------------------------

fn splitter_scene(commands: &mut Commands, root: Entity, fonts: &UiFonts) {
    let rows: usize =
        std::env::var("PRISM_UI_ROWS").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let scene = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                padding: UiRect::all(px(24)),
                flex_direction: FlexDirection::Column,
                row_gap: px(8),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(0x0f, 0x10, 0x14)),
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        text(
            fonts,
            "The scene. Drag the 4 px handle on the left edge of the column to resize it.",
            14.0,
            DIM,
        ),
        ChildOf(scene),
    ));
    commands.spawn((
        text(fonts, "Cursor: column resize on the handle, kept while dragging. Double click resets to 520. Limits 360 to 640.", 12.0, Color::srgb(0.494, 0.525, 0.588)),
        ChildOf(scene),
    ));
    let zone = commands
        .spawn((
            Node { width: px(520), flex_shrink: 0.0, overflow: Overflow::hidden(), ..default() },
            BackgroundColor(Color::srgb_u8(0x16, 0x18, 0x1d)),
            TestId::new("split.zone"),
        ))
        .id();
    spawn_splitter(
        commands,
        root,
        Splitter { zone, min: 360.0, max: 640.0, default: 520.0, grow: -1.0 },
    );
    commands.entity(root).add_child(zone);
    spawn_heavy_column(commands, zone, rows, fonts);
}

// ---- (b) popover ------------------------------------------------------------------------------

fn popover_scene(commands: &mut Commands, root: Entity, fonts: &UiFonts) {
    let board = commands
        .spawn((Node { width: percent(100), height: percent(100), ..default() }, ChildOf(root)))
        .id();
    commands.spawn((
        Node { position_type: PositionType::Absolute, left: px(24), top: px(12), ..default() },
        text(fonts, "Hover a button for 0.5 s for its tooltip (then 0.15 s for the next one). Right click anywhere on the dark panel for a menu. Alt shows tooltips at once; Esc, a press or the wheel hides them.", 13.0, DIM),
        ChildOf(board),
    ));
    let buttons = [
        ("Materials", "Materials: the rock's base color, roughness and metallic.", (24.0, 70.0)),
        ("Save", "Save the material (Cmd+S)", (160.0, 70.0)),
        ("Undo", "Undo the last edit (Cmd+Z)", (260.0, 70.0)),
        ("Settings", "Settings: density, UI scale and key map.", (1280.0, 70.0)),
        ("Left edge", "A tooltip at the left edge of the window.", (0.0, 400.0)),
        (
            "Right edge",
            "A tooltip at the right edge of the window: it flips and is clamped.",
            (1296.0, 400.0),
        ),
        ("Problems", "Problems: 2 errors, 1 warning. Click to open the drawer.", (600.0, 800.0)),
    ];
    for (i, (label, tip, (x, y))) in buttons.into_iter().enumerate() {
        commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: px(x),
                    top: px(y),
                    width: px(104),
                    height: px(28),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(0x23, 0x27, 0x30)),
                BorderColor::all(Color::srgb_u8(0x34, 0x3a, 0x46)),
                TooltipText(tip.into()),
                TestId::new(format!("btn.{i}")),
                ChildOf(board),
            ))
            .with_children(|b| {
                b.spawn(text(fonts, label, 12.0, Color::srgb_u8(0xe6, 0xe9, 0xef)));
            });
    }
    let mut panel = commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: px(200),
            top: px(200),
            width: px(700),
            height: px(450),
            ..default()
        },
        BackgroundColor(Color::srgb_u8(0x1c, 0x1f, 0x26)),
        TestId::new("panel"),
        ChildOf(board),
    ));
    context_menu_on(
        &mut panel,
        &[
            "Copy value",
            "Paste value",
            "Reset to default",
            "Copy path",
            "Add to favorites",
            "Documentation",
        ],
    );
}

// ---- (d) notes --------------------------------------------------------------------------------

#[derive(Component)]
struct Canvas;

fn notes_scene(commands: &mut Commands, root: Entity, fonts: &UiFonts) {
    commands.spawn((
        Node { position_type: PositionType::Absolute, left: px(24), top: px(12), ..default() },
        text(fonts, "Notes under the canvas scale: the wheel zooms the canvas (0.5 to 3). Click, type, Enter for a new line, Shift+arrows, double click, drag to select.", 13.0, DIM),
        ChildOf(root),
    ));
    let canvas = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(200),
                top: px(150),
                width: px(900),
                height: px(600),
                ..default()
            },
            UiTransform::default(),
            Canvas,
            BackgroundColor(Color::srgb_u8(0x11, 0x13, 0x18)),
            ChildOf(root),
        ))
        .observe(|s: On<PointerScroll>, mut q: Query<&mut UiTransform, With<Canvas>>| {
            if let Ok(mut t) = q.single_mut() {
                let z = (t.scale.x * (1.0 + s.y * 0.1)).clamp(0.5, 3.0);
                t.scale = Vec2::splat(z);
            }
        })
        .id();
    for (i, (x, y, body)) in [
        (
            60.0,
            40.0,
            "Albedo comes from the rock texture.\nTinted by `moss_amount`.\nCheck the seams.",
        ),
        (360.0, 240.0, "TODO\n- normal strength\n- wetness near the water line\n- try triplanar"),
    ]
    .into_iter()
    .enumerate()
    {
        commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: px(x),
                    top: px(y),
                    width: px(240),
                    flex_direction: FlexDirection::Column,
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(0x3b, 0x34, 0x1a)),
                BorderColor::all(Color::srgb_u8(0xfb, 0xbf, 0x24)),
                ChildOf(canvas),
            ))
            .with_children(|n| {
                n.spawn((
                    Text::new("Note"),
                    fonts.sans(11.0, 600),
                    TextColor(Color::srgb_u8(0xfb, 0xbf, 0x24)),
                    Node { padding: UiRect::axes(px(8), px(3)), ..default() },
                    Pickable::IGNORE,
                ));
                n.spawn((
                    Node { padding: UiRect::axes(px(8), px(4)), ..default() },
                    TextInput,
                    TabIndex(0),
                    EditableText {
                        visible_lines: Some(4.0),
                        allow_newlines: true,
                        ..EditableText::new(body)
                    },
                    fonts.sans(13.0, 400),
                    TextColor(Color::srgb_u8(0xe6, 0xe9, 0xef)),
                    TextCursorStyle {
                        color: Color::srgb_u8(0xa7, 0x8b, 0xfa),
                        selection_color: Color::srgba_u8(0xa7, 0x8b, 0xfa, 90),
                        unfocused_selection_color: Color::srgba_u8(0xa7, 0x8b, 0xfa, 40),
                        ..default()
                    },
                    TestId::new(format!("note.{i}")),
                ));
            });
    }
}

// ---- (e) wires --------------------------------------------------------------------------------

#[derive(Component)]
struct BenchWire;

fn wire_scene(
    commands: &mut Commands,
    root: Entity,
    fonts: &UiFonts,
    materials: &mut Assets<FlowWireMaterial>,
    wires: usize,
) {
    commands.spawn((
        Node { position_type: PositionType::Absolute, left: px(24), top: px(12), ..default() },
        text(fonts, "Dashes travel along the wires with the shader's time: no CPU. The solid wire is static.", 13.0, DIM),
        ChildOf(root),
    ));
    spawn_wires(commands, root, materials, wires, true);
    spawn_flow_wire(
        commands,
        materials,
        root,
        Vec2::new(60.0, 800.0),
        Vec2::new(420.0, 800.0),
        Color::srgb_u8(0x22, 0xd3, 0xee),
        false,
    );
}

/// `n` wires of the length of a canvas wire (about 240 px) on a grid over the window.
fn spawn_wires(
    commands: &mut Commands,
    root: Entity,
    materials: &mut Assets<FlowWireMaterial>,
    n: usize,
    animate: bool,
) {
    let colors = [
        Color::srgb_u8(0x22, 0xd3, 0xee),
        Color::srgb_u8(0x4a, 0xde, 0x80),
        Color::srgb_u8(0xfb, 0x71, 0x85),
        Color::srgb_u8(0xfa, 0xcc, 0x15),
    ];
    for i in 0..n {
        let (col, row) = (i % 5, i / 5);
        let from = Vec2::new(40.0 + col as f32 * 270.0, 70.0 + row as f32 * 31.0);
        let to = from + Vec2::new(210.0, if i % 3 == 0 { 24.0 } else { -14.0 });
        let e = spawn_flow_wire(commands, materials, root, from, to, colors[i % 4], animate);
        commands.entity(e).insert(BenchWire);
    }
}

// ---- the bench script -------------------------------------------------------------------------

enum Step {
    Wait(u32),
    Do(Box<dyn Fn(&mut World) + Send + Sync>),
    Measure(String, u32),
    /// Measure while calling the closure every frame (with the frame index).
    Each(String, u32, Box<dyn Fn(&mut World, u32) + Send + Sync>),
    Exit,
}

#[derive(Resource, Default)]
struct Script {
    steps: VecDeque<Step>,
    wait: u32,
    each: Option<(String, u32, u32, Box<dyn Fn(&mut World, u32) + Send + Sync>)>,
    started: bool,
}

fn entities(w: &mut World) -> usize {
    w.query::<Entity>()
        .iter(w)
        .filter(|e| {
            w.get_entity(*e).is_ok_and(|e| !e.contains::<bevy::ecs::resource::IsResource>())
        })
        .count()
}

fn program(scene: Scene) -> VecDeque<Step> {
    use Step::*;
    let mut s = VecDeque::new();
    s.push_back(Wait(90));
    match scene {
        Scene::Splitter => {
            s.push_back(Do(Box::new(|w| {
                let n = entities(w);
                let ui_nodes = w.query::<&ComputedNode>().iter(w).count();
                println!("RESULT splitter column: {n} entities, {ui_nodes} UI nodes");
            })));
            s.push_back(Measure("splitter: idle".into(), 240));
            // Press on the handle, then move the pointer every frame: the width changes every frame.
            s.push_back(Do(Box::new(|w| {
                let h = handle_center(w);
                input::move_pointer(w, Vec2::ZERO, h);
            })));
            s.push_back(Wait(3));
            s.push_back(Do(Box::new(|w| {
                let h = handle_center(w);
                let hovered: Vec<Entity> = w
                    .resource::<bevy::picking::hover::HoverMap>()
                    .get(&bevy::picking::pointer::PointerId::Mouse)
                    .map(|m| m.keys().copied().collect())
                    .unwrap_or_default();
                let cursor = w.query::<&bevy::window::CursorIcon>().iter(w).next().cloned();
                println!(
                    "RESULT splitter: pointer on the handle ({h:?}): {} entity hovered, cursor {cursor:?}",
                    hovered.len()
                );
                input::button(w, h, PointerButton::Primary, true);
            })));
            s.push_back(Wait(2));
            s.push_back(Each(
                "splitter: dragging, the width changes every frame (100 px back and forth)".into(),
                240,
                Box::new(|w, i| {
                    let h0 = w.resource::<Anchor>().0;
                    let x = h0.x - 100.0 * (0.5 - 0.5 * (i as f32 * 0.09).cos());
                    let from = w.resource::<Pointer>().0;
                    let to = Vec2::new(x, h0.y);
                    w.resource_mut::<Pointer>().0 = to;
                    input::move_pointer(w, from, to);
                }),
            ));
            s.push_back(Do(Box::new(|w| {
                let zone = {
                    let mut q = w.query::<(Entity, &TestId)>();
                    q.iter(w).find(|(_, t)| t.0 == "split.zone").map(|(e, _)| e).expect("the zone")
                };
                let width = node_rect(w, zone).width();
                println!(
                    "RESULT splitter: the zone is {width:.1} px wide after the drag (520 at rest)"
                );
                let at = w.resource::<Pointer>().0;
                input::button(w, at, PointerButton::Primary, false);
            })));
            s.push_back(Wait(4));
            s.push_back(Measure("splitter: idle again".into(), 240));
        }
        Scene::Wire => {
            s.push_back(Do(Box::new(|w| {
                // Start from no wires at all.
                let doomed: Vec<Entity> =
                    w.query_filtered::<Entity, With<BenchWire>>().iter(w).collect();
                for e in doomed {
                    w.despawn(e);
                }
            })));
            s.push_back(Wait(30));
            s.push_back(Measure("wire: 0 wires (baseline)".into(), 240));
            s.push_back(Do(Box::new(|w| spawn_bench_wires(w, 120, true))));
            s.push_back(Wait(60));
            s.push_back(Measure("wire: 120 wires, flow on".into(), 240));
            s.push_back(Do(Box::new(|w| {
                let doomed: Vec<Entity> =
                    w.query_filtered::<Entity, With<BenchWire>>().iter(w).collect();
                for e in doomed {
                    w.despawn(e);
                }
                spawn_bench_wires(w, 120, false);
            })));
            s.push_back(Wait(60));
            s.push_back(Measure("wire: 120 wires, flow off (static)".into(), 240));
        }
        _ => {}
    }
    s.push_back(Exit);
    s
}

#[derive(Resource)]
struct Anchor(Vec2);
#[derive(Resource)]
struct Pointer(Vec2);

fn handle_center(w: &mut World) -> Vec2 {
    let h = {
        let mut q = w.query::<(Entity, &TestId)>();
        q.iter(w).find(|(_, t)| t.0 == "split.handle").map(|(e, _)| e).expect("the handle")
    };
    let c = node_rect(w, h).center();
    w.insert_resource(Anchor(c));
    w.insert_resource(Pointer(c));
    c
}

fn spawn_bench_wires(w: &mut World, n: usize, animate: bool) {
    let root =
        w.query_filtered::<Entity, (With<Node>, Without<ChildOf>)>().iter(w).next().expect("root");
    w.resource_scope(|world, mut materials: Mut<Assets<FlowWireMaterial>>| {
        let mut queue = bevy::ecs::world::CommandQueue::default();
        {
            let mut c = Commands::new(&mut queue, world);
            spawn_wires(&mut c, root, &mut materials, n, animate);
        }
        queue.apply(world);
    });
}

fn run_script(world: &mut World) {
    if !world.resource::<Bench>().0 {
        return;
    }
    let scene = *world.resource::<Scene>();
    let mut script = std::mem::take(&mut *world.resource_mut::<Script>());
    if !script.started {
        script.started = true;
        script.steps = program(scene);
    }
    let mut exit = false;
    'f: {
        if script.wait > 0 {
            script.wait -= 1;
            break 'f;
        }
        if let Some((label, i, n, f)) = script.each.take() {
            if i == 0 {
                world.resource_mut::<Frames>().begin(label.clone(), n);
            }
            f(world, i);
            script.each = (i + 1 < n).then_some((label, i + 1, n, f));
            break 'f;
        }
        if world.resource::<Frames>().busy() {
            break 'f;
        }
        match script.steps.pop_front() {
            Some(Step::Wait(n)) => script.wait = n,
            Some(Step::Do(f)) => f(world),
            Some(Step::Measure(l, n)) => world.resource_mut::<Frames>().begin(l, n),
            Some(Step::Each(l, n, f)) => script.each = Some((l, 0, n, f)),
            Some(Step::Exit) => exit = true,
            None => {}
        }
    }
    *world.resource_mut::<Script>() = script;
    if exit {
        world.write_message(AppExit::Success);
    }
}
