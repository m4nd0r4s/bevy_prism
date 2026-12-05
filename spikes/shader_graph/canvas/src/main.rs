//! Spike G0 (b) of the shader graph (prism-c9z.12): a throwaway node canvas on Feathers and
//! `bevy_ui` 0.20.1. See `docs/spikes/shader-graph.md`.
//!
//! - pan and zoom with `UiTransform` (or, as a comparison, with the global `UiScale`);
//! - N node boxes, each with a title, a number input, a text input and two ports;
//! - Bezier wires, one `UiMaterial` node each;
//! - a script that measures frame time, takes screenshots at several zooms, and drives the real
//!   picking and text-editing path with synthetic `PointerInput` / `KeyboardInput` messages.
//!
//!   cargo run --release -p spike_node_canvas -- --script full --shots ../../docs/img/v0.7.0
//!   cargo run --release -p spike_node_canvas -- --help

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Instant;

use bevy::asset::embedded_asset;
use bevy::feathers::FeathersPlugins;
use bevy::feathers::constants::fonts;
use bevy::feathers::controls::{
    FeathersNumberInput, FeathersTextInput, FeathersTextInputContainer, NumberInputPrecision,
    NumberInputValue,
};
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input::mouse::MouseScrollUnit;
use bevy::input_focus::InputFocus;
use bevy::picking::events::{PointerDrag, PointerScroll};
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::shader::ShaderRef;
use bevy::text::{EditableText, FontSize, FontSource, TextEdit};
use bevy::ui::{ComputedNode, IsDefaultUiCamera, UiGlobalTransform, UiScale, UiTransform};
use bevy::ui_render::prelude::{MaterialNode, UiMaterial, UiMaterialPlugin};
use bevy::ui_widgets::ValueChange;
use bevy::window::{PresentMode, PrimaryWindow, WindowRef, WindowResolution};
use bevy::winit::{UpdateMode, WinitSettings};

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ZoomMode {
    /// `UiTransform` on the canvas node (the proposal's plan).
    Transform,
    /// The global `UiScale` (a comparison: text is laid out at the zoomed size).
    UiScale,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Content {
    /// Boxes with labels, number inputs, text inputs and wires.
    Full,
    /// Boxes and labels only (no Feathers inputs, no wires).
    Labels,
    /// Boxes, labels and Feathers inputs, no wires.
    NoWires,
}

#[derive(Resource, Clone)]
struct Cfg {
    nodes: usize,
    zoom_mode: ZoomMode,
    content: Content,
    script: String,
    shots: Option<PathBuf>,
    scale_factor: Option<f32>,
    /// Render the UI into an image of `1400*dpr x 900*dpr` with `UiScale(dpr)` (the window comes
    /// back black when the screen is locked, so screenshots go through an image).
    offscreen: Option<f32>,
    tag: String,
}

fn parse_args() -> Cfg {
    let mut cfg = Cfg {
        nodes: 200,
        zoom_mode: ZoomMode::Transform,
        content: Content::Full,
        script: "full".into(),
        shots: None,
        scale_factor: None,
        offscreen: None,
        tag: String::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--nodes" => cfg.nodes = args.next().and_then(|v| v.parse().ok()).expect("--nodes N"),
            "--zoom-mode" => {
                cfg.zoom_mode = match args.next().as_deref() {
                    Some("uiscale") => ZoomMode::UiScale,
                    _ => ZoomMode::Transform,
                }
            }
            "--content" => {
                cfg.content = match args.next().as_deref() {
                    Some("labels") => Content::Labels,
                    Some("nowires") => Content::NoWires,
                    _ => Content::Full,
                }
            }
            "--script" => cfg.script = args.next().expect("--script NAME"),
            "--shots" => cfg.shots = args.next().map(PathBuf::from),
            "--scale-factor" => cfg.scale_factor = args.next().and_then(|v| v.parse().ok()),
            "--offscreen" => cfg.offscreen = args.next().and_then(|v| v.parse().ok()),
            "--tag" => cfg.tag = args.next().unwrap_or_default(),
            "--help" | "-h" => {
                println!(
                    "spike_node_canvas [--nodes N] [--zoom-mode transform|uiscale]\n  \
                     [--content full|nowires|labels] [--script full|bench|interact|manual]\n  \
                     [--shots DIR] [--scale-factor F] [--offscreen DPR] [--tag NAME]\n\
                     `manual` leaves the window open: drag to pan, wheel to zoom."
                );
                std::process::exit(0);
            }
            other => panic!("unknown argument {other}"),
        }
    }
    cfg
}

// ---------------------------------------------------------------------------
// Layout of the graph (canvas px, zoom 1)
// ---------------------------------------------------------------------------

const BOX_W: f32 = 190.0;
const BOX_H: f32 = 128.0;
const COL_W: f32 = 250.0;
const ROW_H: f32 = 170.0;
const MARGIN: f32 = 40.0;
const PORT_Y: f32 = 20.0;
const COLS: usize = 20;

fn node_pos(i: usize) -> Vec2 {
    Vec2::new(
        MARGIN + (i % COLS) as f32 * COL_W,
        MARGIN + (i / COLS) as f32 * ROW_H,
    )
}

fn canvas_size(n: usize) -> Vec2 {
    let rows = n.div_ceil(COLS).max(1);
    Vec2::new(
        MARGIN * 2.0 + COLS.min(n.max(1)) as f32 * COL_W,
        MARGIN * 2.0 + rows as f32 * ROW_H,
    )
}

/// `(from, to)` of each wire: every node feeds its right neighbour, every 5th also a node in the
/// next row, every 40th one far away.
fn wires(n: usize) -> Vec<(usize, usize)> {
    let mut w = Vec::new();
    for i in 0..n {
        if i % COLS + 1 < COLS && i + 1 < n {
            w.push((i, i + 1));
        }
        if i % 5 == 0 && i + COLS < n {
            w.push((i, i + COLS));
        }
        if i % 40 == 0 && i + 7 * COLS + 3 < n {
            w.push((i, i + 7 * COLS + 3));
        }
    }
    w
}

// ---------------------------------------------------------------------------
// The wire material
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, ShaderType)]
struct WireUniform {
    pts: Vec4,
    params: Vec4,
    color: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct WireMaterial {
    #[uniform(0)]
    u: WireUniform,
}

impl UiMaterial for WireMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://spike_node_canvas/wire.wesl".into()
    }
}

// ---------------------------------------------------------------------------
// Components and resources
// ---------------------------------------------------------------------------

#[derive(Component)]
struct Viewport;
#[derive(Component)]
struct Canvas;
#[derive(Component)]
struct Hud;
#[derive(Component)]
struct NodeBox(usize);
#[derive(Component)]
struct NumberField(usize);
#[derive(Component)]
struct TextField(usize);
#[derive(Component)]
struct Wire;

/// `screen = zoom * p + offset`, in the window's logical px.
#[derive(Resource, Clone, Copy, Debug, Default)]
struct View {
    zoom: f32,
    offset: Vec2,
}

/// Values the number inputs reported.
#[derive(Resource, Default)]
struct ValueLog(Vec<f32>);

#[derive(Resource, Default)]
struct FrameMetrics {
    dt_ms: f32,
    main_ms: f32,
    first: Option<Instant>,
}

#[derive(Resource)]
struct ShotImage(Handle<Image>);

#[derive(Resource, Default)]
struct Counts {
    done: bool,
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

fn main() {
    let cfg = parse_args();
    let mut window = Window {
        title: "spike_node_canvas".into(),
        resolution: WindowResolution::new(1400, 900),
        present_mode: PresentMode::AutoNoVsync,
        composite_alpha_mode: bevy::window::CompositeAlphaMode::Opaque,
        ..default()
    };
    if let Some(f) = cfg.scale_factor {
        window.resolution = window.resolution.with_scale_factor_override(f);
    }
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(window),
        ..default()
    }))
    .insert_resource(WinitSettings {
        focused_mode: UpdateMode::Continuous,
        unfocused_mode: UpdateMode::Continuous,
    })
    .insert_resource(UiTheme(create_dark_theme()))
    .add_plugins(FeathersPlugins)
    .add_plugins(UiMaterialPlugin::<WireMaterial>::default())
    .insert_resource(cfg.clone())
    .insert_resource(View {
        zoom: 1.0,
        offset: Vec2::new(20.0, 20.0),
    })
    .init_resource::<ValueLog>()
    .init_resource::<FrameMetrics>()
    .init_resource::<Counts>()
    .init_resource::<Script>()
    .add_systems(Startup, setup)
    .add_systems(First, |mut m: ResMut<FrameMetrics>, t: Res<Time<Real>>| {
        m.first = Some(Instant::now());
        m.dt_ms = t.delta_secs() * 1000.0;
    })
    .add_systems(Update, (run_script, apply_view, update_hud).chain())
    .add_systems(Last, |mut m: ResMut<FrameMetrics>| {
        if let Some(f) = m.first {
            m.main_ms = f.elapsed().as_secs_f32() * 1000.0;
        }
    })
    .add_observer(|ev: On<ValueChange<f32>>, mut log: ResMut<ValueLog>| {
        log.0.push(ev.value);
    });
    embedded_asset!(app, "wire.wesl");
    app.run();
}

fn font(server: &AssetServer, bold: bool) -> TextFont {
    TextFont {
        font: FontSource::Handle(server.load(if bold { fonts::BOLD } else { fonts::REGULAR })),
        font_size: FontSize::Px(if bold { 13.0 } else { 11.5 }),
        ..default()
    }
}

fn setup(
    mut commands: Commands,
    cfg: Res<Cfg>,
    server: Res<AssetServer>,
    mut wire_materials: ResMut<Assets<WireMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let cam = commands
        .spawn((Camera3d::default(), IsDefaultUiCamera))
        .id();
    if let Some(dpr) = cfg.offscreen {
        let image = images.add(Image::new_target_texture(
            (1400.0 * dpr) as u32,
            (900.0 * dpr) as u32,
            bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        // Scale factor 1 on the target (any other value gives an all-black image in 0.20.1);
        // the DPR is `UiScale`.
        commands
            .entity(cam)
            .insert(bevy::camera::RenderTarget::Image(
                bevy::camera::ImageRenderTarget {
                    handle: image.clone(),
                    scale_factor: 1.0,
                },
            ));
        commands.insert_resource(ShotImage(image));
        commands.insert_resource(UiScale(dpr));
    }
    let root = commands
        .spawn(Node {
            width: percent(100),
            height: percent(100),
            ..default()
        })
        .id();
    let viewport = commands
        .spawn((
            Viewport,
            Node {
                position_type: PositionType::Absolute,
                left: px(0),
                top: px(0),
                width: percent(100),
                height: percent(100),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgb(0.09, 0.09, 0.105)),
            ChildOf(root),
        ))
        .observe(on_drag)
        .observe(on_scroll)
        .id();
    let size = canvas_size(cfg.nodes);
    let canvas = commands
        .spawn((
            Canvas,
            Node {
                position_type: PositionType::Absolute,
                left: px(0),
                top: px(0),
                width: px(size.x),
                height: px(size.y),
                ..default()
            },
            UiTransform::IDENTITY,
            ChildOf(viewport),
        ))
        .id();

    if cfg.content == Content::Full {
        for (k, (a, b)) in wires(cfg.nodes).into_iter().enumerate() {
            let p0 = node_pos(a) + Vec2::new(BOX_W, PORT_Y);
            let p3 = node_pos(b) + Vec2::new(0.0, PORT_Y);
            let pad = 24.0;
            let lo = p0.min(p3) - Vec2::splat(pad);
            let hi = p0.max(p3) + Vec2::splat(pad);
            let sz = hi - lo;
            let tangent = ((p3.x - p0.x).abs() * 0.5).max(60.0);
            let hue = (k * 37 % 360) as f32;
            let color = Color::hsl(hue, 0.6, 0.62).to_linear();
            let m = wire_materials.add(WireMaterial {
                u: WireUniform {
                    pts: Vec4::new(p0.x - lo.x, p0.y - lo.y, p3.x - lo.x, p3.y - lo.y),
                    params: Vec4::new(2.5, sz.x, sz.y, tangent),
                    color: Vec4::new(color.red, color.green, color.blue, 1.0),
                },
            });
            commands.spawn((
                Wire,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(lo.x),
                    top: px(lo.y),
                    width: px(sz.x),
                    height: px(sz.y),
                    ..default()
                },
                MaterialNode(m),
                // A wire's box covers the gaps between nodes: it must not take the pointer.
                Pickable::IGNORE,
                ChildOf(canvas),
            ));
        }
    }

    for i in 0..cfg.nodes {
        let p = node_pos(i);
        let boxe = commands
            .spawn((
                NodeBox(i),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(p.x),
                    top: px(p.y),
                    width: px(BOX_W),
                    height: px(BOX_H),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(8)),
                    row_gap: px(5),
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(7)),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.16, 0.17, 0.2)),
                BorderColor::all(Color::srgb(0.32, 0.34, 0.4)),
                ChildOf(canvas),
            ))
            .id();
        // Ports.
        for (x, c) in [
            (-5.0, Color::srgb(0.35, 0.7, 1.0)),
            (BOX_W - 5.0, Color::srgb(1.0, 0.7, 0.3)),
        ] {
            commands.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: px(x),
                    top: px(PORT_Y - 5.0),
                    width: px(10),
                    height: px(10),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BackgroundColor(c),
                ChildOf(boxe),
            ));
        }
        commands.spawn((
            Text::new(format!("Node {i}  (mul)")),
            font(&server, true),
            TextColor(Color::srgb(0.92, 0.93, 0.96)),
            ChildOf(boxe),
        ));
        commands.spawn((
            Text::new("value"),
            font(&server, false),
            TextColor(Color::srgb(0.65, 0.68, 0.75)),
            ChildOf(boxe),
        ));
        if cfg.content == Content::Labels {
            commands.spawn((
                Text::new(format!("{}.000", i % 10)),
                font(&server, false),
                TextColor(Color::srgb(0.9, 0.9, 0.9)),
                ChildOf(boxe),
            ));
            commands.spawn((
                Text::new(format!("label {i}")),
                font(&server, false),
                TextColor(Color::srgb(0.9, 0.9, 0.9)),
                ChildOf(boxe),
            ));
            continue;
        }
        // Feathers number input.
        commands
            .spawn_scene(bsn! {
                @FeathersNumberInput
                NumberInputPrecision(3)
                Node { flex_grow: 0.0 }
            })
            .insert((
                ChildOf(boxe),
                NumberField(i),
                NumberInputValue::F32((i % 10) as f32 * 0.5),
            ));
        // Feathers text input.
        let container = commands
            .spawn_scene(bsn! { @FeathersTextInputContainer })
            .insert((ChildOf(boxe), TextField(i)))
            .id();
        let initial = format!("label {i}");
        commands
            .spawn_scene(bsn! { @FeathersTextInput })
            .insert(ChildOf(container))
            .queue(move |mut e: EntityWorldMut| {
                if let Some(mut t) = e.get_mut::<EditableText>() {
                    t.editor_mut().set_text(&initial);
                    t.queue_edit(TextEdit::TextEnd(false));
                }
            });
    }

    commands.spawn((
        Hud,
        Text::new(""),
        font(&server, true),
        TextColor(Color::srgb(0.6, 1.0, 0.6)),
        Node {
            position_type: PositionType::Absolute,
            right: px(10),
            bottom: px(6),
            ..default()
        },
        ChildOf(root),
        // Not part of the canvas, so it must stay put and sharp at every zoom.
    ));
}

// ---------------------------------------------------------------------------
// Pan, zoom
// ---------------------------------------------------------------------------

fn on_drag(
    ev: On<PointerDrag>,
    mut view: ResMut<View>,
    bg: Query<(), Or<(With<Viewport>, With<Canvas>)>>,
) {
    let on_background = bg.contains(ev.original_event_target());
    if ev.button == PointerButton::Middle || (ev.button == PointerButton::Primary && on_background)
    {
        view.offset += ev.delta;
    }
}

fn on_scroll(ev: On<PointerScroll>, mut view: ResMut<View>) {
    let step = match ev.unit {
        MouseScrollUnit::Line => ev.y * 0.1,
        MouseScrollUnit::Pixel => ev.y * 0.002,
    };
    let old = view.zoom;
    let new = (old * (1.0 + step)).clamp(0.1, 4.0);
    let cursor = ev.pointer.position;
    view.offset = cursor - (cursor - view.offset) * (new / old);
    view.zoom = new;
}

fn apply_view(
    view: Res<View>,
    cfg: Res<Cfg>,
    mut canvas: Query<&mut UiTransform, With<Canvas>>,
    mut ui_scale: ResMut<UiScale>,
) {
    if !view.is_changed() {
        return;
    }
    let size = canvas_size(cfg.nodes);
    let Ok(mut t) = canvas.single_mut() else {
        return;
    };
    match cfg.zoom_mode {
        ZoomMode::Transform => {
            // `UiTransform` scales around the node's center.
            let tr = view.offset + size * 0.5 * (view.zoom - 1.0);
            *t = UiTransform {
                translation: Val2::px(tr.x, tr.y),
                scale: Vec2::splat(view.zoom),
                ..UiTransform::IDENTITY
            };
        }
        ZoomMode::UiScale => {
            ui_scale.0 = view.zoom * cfg.offscreen.unwrap_or(1.0);
            let tr = view.offset / view.zoom;
            *t = UiTransform {
                translation: Val2::px(tr.x, tr.y),
                ..UiTransform::IDENTITY
            };
        }
    }
}

fn update_hud(view: Res<View>, mut hud: Query<&mut Text, With<Hud>>) {
    if let Ok(mut t) = hud.single_mut() {
        let s = format!("zoom {:.2}", view.zoom);
        if t.0 != s {
            t.0 = s;
        }
    }
}

/// A view that puts the canvas point `focus` at the center of the 1400x900 window.
fn view_at(zoom: f32, focus: Vec2) -> View {
    View {
        zoom,
        offset: Vec2::new(700.0, 450.0) - focus * zoom,
    }
}

// ---------------------------------------------------------------------------
// The script
// ---------------------------------------------------------------------------

type Call = Box<dyn Fn(&mut World) + Send + Sync>;

enum Step {
    Wait(u32),
    View(View),
    Shot(String),
    Measure(String, u32),
    /// Pan (or zoom) a little every frame, and measure.
    Animate(String, bool, u32),
    Call(String, Call),
    Pace(u64),
    Exit,
}

#[derive(Resource, Default)]
struct Script {
    steps: VecDeque<Step>,
    wait: u32,
    measure: Option<(String, u32, Vec<(f32, f32)>)>,
    anim: Option<(String, bool, u32, u32, Vec<(f32, f32)>)>,
    started: bool,
    /// Sleep this many ms every frame (the interaction script runs at human speed: with
    /// `AutoNoVsync` frames take 1 ms and clicks would count as double and triple clicks).
    pace_ms: u64,
}

fn stats(label: &str, v: &[(f32, f32)], extra: &str) {
    let mut dt: Vec<f32> = v.iter().map(|x| x.0).collect();
    let mut main: Vec<f32> = v.iter().map(|x| x.1).collect();
    dt.sort_by(f32::total_cmp);
    main.sort_by(f32::total_cmp);
    let pick = |s: &[f32], q: f32| s[((s.len() as f32 - 1.0) * q) as usize];
    let avg = |s: &[f32]| s.iter().sum::<f32>() / s.len().max(1) as f32;
    println!(
        "RESULT {label}{extra}: {} frames | frame ms avg {:.2} p50 {:.2} p95 {:.2} p99 {:.2} max {:.2} | main-world ms avg {:.2} p95 {:.2} max {:.2}",
        v.len(),
        avg(&dt),
        pick(&dt, 0.5),
        pick(&dt, 0.95),
        pick(&dt, 0.99),
        dt.last().copied().unwrap_or(0.0),
        avg(&main),
        pick(&main, 0.95),
        main.last().copied().unwrap_or(0.0),
    );
}

fn counts(world: &mut World, label: &str) {
    let total = world.query::<Entity>().iter(world).count();
    let nodes = world.query::<&ComputedNode>().iter(world).count();
    let texts = world.query::<&Text>().iter(world).count();
    let editable = world.query::<&EditableText>().iter(world).count();
    let boxes = world.query::<&NodeBox>().iter(world).count();
    let wires = world.query::<&Wire>().iter(world).count();
    println!(
        "RESULT {label}: entities {total}, ui nodes {nodes}, Text {texts}, EditableText {editable}, node boxes {boxes}, wires {wires}"
    );
    if boxes > 0 {
        let per_box = (nodes - wires - 3) as f32 / boxes as f32;
        println!("RESULT {label}: ui nodes per node box (without wires): {per_box:.1}");
    }
}

fn build_script(cfg: &Cfg) -> VecDeque<Step> {
    let mut s = VecDeque::new();
    let n = cfg.nodes;
    let mid = (n / 2).min(n.saturating_sub(1));
    let focus = node_pos(mid) + Vec2::new(BOX_W, BOX_H) * 0.5;
    let fit = {
        let size = canvas_size(n);
        let z = (1400.0 / size.x).min(900.0 / size.y);
        View {
            zoom: z,
            offset: Vec2::new(700.0, 450.0) - size * 0.5 * z,
        }
    };
    s.push_back(Step::Wait(60));
    s.push_back(Step::Call(
        "entity counts".into(),
        Box::new(|w| counts(w, "build")),
    ));
    s.push_back(Step::Wait(30));
    let bench = |s: &mut VecDeque<Step>| {
        s.push_back(Step::View(fit));
        s.push_back(Step::Wait(30));
        s.push_back(Step::Measure(
            "idle, whole graph in view (fit zoom)".into(),
            240,
        ));
        s.push_back(Step::View(view_at(1.0, focus)));
        s.push_back(Step::Wait(30));
        s.push_back(Step::Measure(
            "idle, zoom 1.0 (about 20 nodes in view)".into(),
            240,
        ));
        s.push_back(Step::View(view_at(2.5, focus)));
        s.push_back(Step::Wait(30));
        s.push_back(Step::Measure(
            "idle, zoom 2.5 (about 3 nodes in view)".into(),
            240,
        ));
        s.push_back(Step::View(fit));
        s.push_back(Step::Wait(10));
        s.push_back(Step::Animate(
            "panning every frame (fit zoom)".into(),
            false,
            240,
        ));
        s.push_back(Step::Animate(
            "zooming every frame (0.3 to 2.5)".into(),
            true,
            240,
        ));
    };
    let shots = |s: &mut VecDeque<Step>| {
        for z in [0.2f32, 0.5, 1.0, 2.0, 3.0] {
            s.push_back(Step::View(view_at(z, focus)));
            s.push_back(Step::Wait(20));
            s.push_back(Step::Shot(format!("zoom_{z:.1}")));
            s.push_back(Step::Wait(20));
        }
        s.push_back(Step::View(fit));
        s.push_back(Step::Wait(20));
        s.push_back(Step::Shot("fit".into()));
        s.push_back(Step::Wait(20));
    };
    match cfg.script.as_str() {
        "bench" => bench(&mut s),
        "interact" => interact(&mut s, mid, focus),
        "shots" => shots(&mut s),
        "full" => {
            shots(&mut s);
            bench(&mut s);
            interact(&mut s, mid, focus);
        }
        _ => {
            s.push_back(Step::View(view_at(1.0, focus)));
            return s; // manual: no Exit
        }
    }
    s.push_back(Step::Exit);
    s
}

fn run_script(world: &mut World) {
    let metrics = {
        let m = world.resource::<FrameMetrics>();
        (m.dt_ms, m.main_ms)
    };
    let mut script = std::mem::take(&mut *world.resource_mut::<Script>());
    if script.pace_ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(script.pace_ms));
    }
    if !script.started {
        script.started = true;
        let cfg = world.resource::<Cfg>().clone();
        script.steps = build_script(&cfg);
        println!(
            "CONFIG nodes={} zoom_mode={:?} content={:?} scale_factor_override={:?} script={}",
            cfg.nodes, cfg.zoom_mode, cfg.content, cfg.scale_factor, cfg.script
        );
    }
    let mut done = false;
    'frame: {
        if script.wait > 0 {
            script.wait -= 1;
            break 'frame;
        }
        if let Some((label, left, v)) = script.measure.as_mut() {
            v.push(metrics);
            *left -= 1;
            if *left == 0 {
                stats(label, v, "");
                script.measure = None;
            }
            break 'frame;
        }
        if let Some((label, zoom, i, total, v)) = script.anim.as_mut() {
            v.push(metrics);
            let t = *i as f32 / *total as f32;
            let mut view = *world.resource::<View>();
            if *zoom {
                // 0.3 -> 2.5 -> 0.3 around the window center.
                let z = 0.3 + 2.2 * (0.5 - 0.5 * (t * std::f32::consts::TAU).cos());
                let c = Vec2::new(700.0, 450.0);
                view.offset = c - (c - view.offset) * (z / view.zoom);
                view.zoom = z;
            } else {
                view.offset += Vec2::new((t * 40.0).sin() * 9.0, (t * 30.0).cos() * 5.0);
            }
            *world.resource_mut::<View>() = view;
            *i += 1;
            if *i == *total {
                stats(label, v, "");
                script.anim = None;
            }
            break 'frame;
        }
        let Some(step) = script.steps.pop_front() else {
            break 'frame;
        };
        match step {
            Step::Wait(n) => script.wait = n,
            Step::View(v) => *world.resource_mut::<View>() = v,
            Step::Shot(name) => {
                let cfg = world.resource::<Cfg>().clone();
                if let Some(dir) = cfg.shots {
                    let _ = std::fs::create_dir_all(&dir);
                    let path = dir.join(format!(
                        "shader-graph-canvas-{}{}{}.png",
                        name,
                        if cfg.zoom_mode == ZoomMode::UiScale {
                            "-uiscale"
                        } else {
                            ""
                        },
                        cfg.offscreen
                            .or(cfg.scale_factor)
                            .map_or(String::new(), |f| format!("-dpr{f}")),
                    ));
                    println!("SHOT {}", path.display());
                    let shot = match world.get_resource::<ShotImage>() {
                        Some(i) => Screenshot::image(i.0.clone()),
                        None => Screenshot::primary_window(),
                    };
                    world.commands().spawn(shot).observe(save_to_disk(path));
                }
            }
            Step::Measure(label, n) => script.measure = Some((label, n, Vec::new())),
            Step::Animate(label, zoom, n) => script.anim = Some((label, zoom, 0, n, Vec::new())),
            Step::Call(_, f) => f(world),
            Step::Pace(ms) => script.pace_ms = ms,
            Step::Exit => done = true,
        }
    }
    *world.resource_mut::<Script>() = script;
    if done {
        world.write_message(AppExit::Success);
    }
}

// ---------------------------------------------------------------------------
// Synthetic input (the real picking path: PointerInput -> hover map -> pointer events)
// ---------------------------------------------------------------------------

fn location(world: &mut World, pos: Vec2) -> Location {
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .expect("primary window");
    Location {
        target: bevy::camera::RenderTarget::Window(WindowRef::Primary)
            .normalize(Some(window))
            .expect("target"),
        position: pos,
    }
}

fn pointer_move(world: &mut World, pos: Vec2, last: Vec2) {
    let loc = location(world, pos);
    world.write_message(PointerInput::new(
        PointerId::Mouse,
        loc,
        PointerAction::Move { delta: pos - last },
    ));
}

fn pointer_button(world: &mut World, pos: Vec2, button: PointerButton, press: bool) {
    let loc = location(world, pos);
    world.write_message(PointerInput::new(
        PointerId::Mouse,
        loc,
        if press {
            PointerAction::Press(button)
        } else {
            PointerAction::Release(button)
        },
    ));
}

fn key(world: &mut World, key: Key, code: KeyCode, text: Option<&str>) {
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .expect("primary window");
    for state in [ButtonState::Pressed, ButtonState::Released] {
        world.write_message(KeyboardInput {
            key_code: code,
            logical_key: key.clone(),
            state,
            text: (state == ButtonState::Pressed)
                .then(|| text.map(Into::into))
                .flatten(),
            repeat: false,
            window,
        });
    }
}

fn type_str(world: &mut World, s: &str) {
    for c in s.chars() {
        let code = match c {
            '0'..='9' => KeyCode::Digit0,
            '.' => KeyCode::Period,
            _ => KeyCode::KeyA,
        };
        key(
            world,
            Key::Character(c.to_string().into()),
            code,
            Some(&c.to_string()),
        );
    }
}

/// Screen position (window logical px) of the point at `frac` (0..1 of width, 0..1 of height) of
/// the node `e`, through the node's global transform, which is what picking inverts.
fn screen_point(world: &mut World, e: Entity, frac: Vec2) -> Vec2 {
    let target_scale = {
        let window = world
            .query_filtered::<&Window, With<PrimaryWindow>>()
            .single(world)
            .expect("window");
        window.scale_factor()
    };
    let ui_scale = world.resource::<UiScale>().0;
    let g = *world.get::<UiGlobalTransform>(e).expect("transform");
    let size = world.get::<ComputedNode>(e).expect("computed").size();
    let local = (frac - Vec2::splat(0.5)) * size;
    g.affine().transform_point2(local) * ui_scale / target_scale
}

fn first_descendant<T: Component>(world: &World, root: Entity) -> Option<Entity> {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if world.get::<T>(e).is_some() {
            return Some(e);
        }
        if let Some(ch) = world.get::<Children>(e) {
            stack.extend(ch.iter());
        }
    }
    None
}

fn find<T: Component>(world: &mut World, which: impl Fn(&T) -> bool) -> Option<Entity> {
    world
        .query::<(Entity, &T)>()
        .iter(world)
        .find(|(_, t)| which(t))
        .map(|(e, _)| e)
}

/// Scripted checks of picking and typing under the current view.
fn interact(s: &mut VecDeque<Step>, node: usize, focus: Vec2) {
    use std::sync::{Arc, Mutex};
    s.push_back(Step::Pace(50));
    for zoom in [0.5f32, 1.0, 2.0] {
        let tag = format!("zoom {zoom:.1}");
        s.push_back(Step::View(view_at(zoom, focus)));
        s.push_back(Step::Wait(10));
        let at: Arc<Mutex<Vec2>> = Arc::default();

        // 1. Click the number input: focus must land on its EditableText.
        s.push_back(Step::Wait(14));
        let (a, t) = (at.clone(), tag.clone());
        s.push_back(Step::Call(
            "move to number".into(),
            Box::new(move |w| {
                let e = find::<NumberField>(w, |f| f.0 == node).expect("number field");
                let p = screen_point(w, e, Vec2::new(0.5, 0.5));
                println!("INFO {t}: number input of node {node} is at {p:?} on screen");
                *a.lock().unwrap() = p;
                pointer_move(w, p, p - Vec2::splat(30.0));
            }),
        ));
        s.push_back(Step::Wait(3));
        let a = at.clone();
        s.push_back(Step::Call(
            "press number".into(),
            Box::new(move |w| pointer_button(w, *a.lock().unwrap(), PointerButton::Primary, true)),
        ));
        s.push_back(Step::Wait(2));
        let a = at.clone();
        s.push_back(Step::Call(
            "release number".into(),
            Box::new(move |w| pointer_button(w, *a.lock().unwrap(), PointerButton::Primary, false)),
        ));
        s.push_back(Step::Wait(4));
        let t = tag.clone();
        s.push_back(Step::Call(
            "check number focus".into(),
            Box::new(move |w| {
                let root = find::<NumberField>(w, |f| f.0 == node).unwrap();
                let input = first_descendant::<EditableText>(w, root).or_else(|| {
                    w.get::<EditableText>(root).map(|_| root)
                });
                let focused = w.resource::<InputFocus>().get();
                let ok = focused.is_some() && focused == input;
                println!(
                    "{} picking, click on the number input of node {node}, {t}: focused {focused:?}, expected {input:?}",
                    if ok { "PASS" } else { "FAIL" }
                );
                // Select all and type 42 + Enter (the keyboard path; the selection is queued).
                if let Some(f) = focused
                    && let Some(mut e) = w.get_mut::<EditableText>(f)
                {
                    e.queue_edit(TextEdit::SelectAll);
                }
                w.resource_mut::<ValueLog>().0.clear();
                type_str(w, "42");
            }),
        ));
        // Enter one frame later: the typed characters are queued edits, applied in `PostUpdate`;
        // an Enter in the same frame commits the old text.
        s.push_back(Step::Wait(3));
        s.push_back(Step::Call(
            "commit number".into(),
            Box::new(|w| key(w, Key::Enter, KeyCode::Enter, None)),
        ));
        s.push_back(Step::Wait(5));
        let t = tag.clone();
        s.push_back(Step::Call(
            "check number value".into(),
            Box::new(move |w| {
                let root = find::<NumberField>(w, |f| f.0 == node).unwrap();
                let v = w.get::<NumberInputValue>(root).cloned();
                let log = w.resource::<ValueLog>().0.clone();
                let text = first_descendant::<EditableText>(w, root)
                    .and_then(|e| w.get::<EditableText>(e).map(|t| t.value().to_string()));
                let ok = log.last() == Some(&42.0);
                println!(
                    "{} typing, number input of node {node}, {t}: ValueChange log {log:?}, component {v:?}, text {text:?}",
                    if ok { "PASS" } else { "FAIL" }
                );
            }),
        ));

        // 2. Text input: click near the left end, type X, click near the right end, type Y.
        for (side, frac, ch) in [("left", 0.08f32, 'X'), ("right", 0.95, 'Y')] {
            s.push_back(Step::Wait(14));
            let a = at.clone();
            let t = tag.clone();
            s.push_back(Step::Call(
                format!("reset text {side}"),
                Box::new(move |w| {
                    let root = find::<TextField>(w, |f| f.0 == node).unwrap();
                    let input = first_descendant::<EditableText>(w, root).expect("text input");
                    if let Some(mut e) = w.get_mut::<EditableText>(input) {
                        e.editor_mut().set_text("hello world");
                    }
                    let p = screen_point(w, input, Vec2::new(frac, 0.5));
                    println!("INFO {t}: click at {p:?} ({side} of the text input)");
                    *a.lock().unwrap() = p;
                    pointer_move(w, p, p - Vec2::splat(30.0));
                }),
            ));
            s.push_back(Step::Wait(3));
            let a = at.clone();
            s.push_back(Step::Call(
                "press text".into(),
                Box::new(move |w| {
                    pointer_button(w, *a.lock().unwrap(), PointerButton::Primary, true)
                }),
            ));
            s.push_back(Step::Wait(2));
            let a = at.clone();
            s.push_back(Step::Call(
                "release text".into(),
                Box::new(move |w| {
                    pointer_button(w, *a.lock().unwrap(), PointerButton::Primary, false)
                }),
            ));
            s.push_back(Step::Wait(4));
            s.push_back(Step::Call(
                "type char".into(),
                Box::new(move |w| {
                    let c = ch.to_string();
                    key(w, Key::Character(c.clone().into()), KeyCode::KeyA, Some(&c));
                }),
            ));
            s.push_back(Step::Wait(5));
            let t = tag.clone();
            s.push_back(Step::Call(
                "check text".into(),
                Box::new(move |w| {
                    let root = find::<TextField>(w, |f| f.0 == node).unwrap();
                    let input = first_descendant::<EditableText>(w, root).unwrap();
                    let v = w.get::<EditableText>(input).unwrap().value().to_string();
                    let idx = v.find(ch);
                    let intact = v.len() == "hello world".len() + 1;
                    let ok = intact
                        && match side {
                            "left" => idx.is_some_and(|i| i <= 3),
                            _ => idx.is_some_and(|i| i + 1 >= v.len() - 1),
                        };
                    println!(
                        "{} caret placement by click, {side} end of the text input, {t}: text {v:?} (typed {ch})",
                        if ok { "PASS" } else { "FAIL" }
                    );
                }),
            ));
        }

        // 3. Gestures: a left drag on the background pans, the wheel zooms.
        let t = tag.clone();
        s.push_back(Step::Call(
            "drag on background".into(),
            Box::new(move |w| {
                let before = *w.resource::<View>();
                // A point in the gap between two columns of boxes, at the window center row.
                let canvas = find::<Canvas>(w, |_| true).unwrap();
                let size = canvas_size(w.resource::<Cfg>().nodes);
                let p = screen_point(w, canvas, Vec2::new(0.5, 0.5));
                let gap = {
                    let g = node_pos(node) + Vec2::new(BOX_W + (COL_W - BOX_W) * 0.5, BOX_H * 0.5);
                    screen_point(w, canvas, g / size)
                };
                let _ = p;
                println!("INFO {t}: background drag from {gap:?}, view before {before:?}");
                pointer_move(w, gap, gap - Vec2::splat(30.0));
            }),
        ));
        s.push_back(Step::Wait(3));
        let t = tag.clone();
        let start: Arc<Mutex<(Vec2, View)>> = Arc::default();
        let st = start.clone();
        s.push_back(Step::Call(
            "press background".into(),
            Box::new(move |w| {
                let canvas = find::<Canvas>(w, |_| true).unwrap();
                let size = canvas_size(w.resource::<Cfg>().nodes);
                let g = node_pos(node) + Vec2::new(BOX_W + (COL_W - BOX_W) * 0.5, BOX_H * 0.5);
                let gap = screen_point(w, canvas, g / size);
                *st.lock().unwrap() = (gap, *w.resource::<View>());
                pointer_button(w, gap, PointerButton::Primary, true);
            }),
        ));
        s.push_back(Step::Wait(2));
        let st = start.clone();
        s.push_back(Step::Call(
            "drag background".into(),
            Box::new(move |w| {
                let (p, _) = *st.lock().unwrap();
                for k in 1..=4 {
                    let q = p + Vec2::new(10.0 * k as f32, 5.0 * k as f32);
                    pointer_move(w, q, q - Vec2::new(10.0, 5.0));
                }
            }),
        ));
        s.push_back(Step::Wait(4));
        let st = start.clone();
        s.push_back(Step::Call(
            "release background and check".into(),
            Box::new(move |w| {
                let (p, before) = *st.lock().unwrap();
                pointer_button(w, p + Vec2::new(40.0, 20.0), PointerButton::Primary, false);
                let now = *w.resource::<View>();
                let d = now.offset - before.offset;
                let ok = (d - Vec2::new(40.0, 20.0)).length() < 6.0;
                println!(
                    "{} pan, left drag of (40, 20) px on the canvas background, {t}: offset moved by {d:?}",
                    if ok { "PASS" } else { "FAIL" }
                );
                // Release for real so the next step starts clean.
                pointer_move(w, p, p + Vec2::new(40.0, 20.0));
            }),
        ));
        s.push_back(Step::Wait(4));
        for (over, frac) in [
            ("background", None),
            ("a node's number input", Some(Vec2::new(0.5, 0.5))),
        ] {
            let t = tag.clone();
            let before: Arc<Mutex<f32>> = Arc::default();
            let (b1, b2) = (before.clone(), before.clone());
            s.push_back(Step::Call(
                format!("wheel over {over}"),
                Box::new(move |w| {
                    let p = match frac {
                        None => {
                            let canvas = find::<Canvas>(w, |_| true).unwrap();
                            let size = canvas_size(w.resource::<Cfg>().nodes);
                            let g = node_pos(node)
                                + Vec2::new(BOX_W + (COL_W - BOX_W) * 0.5, BOX_H * 0.5);
                            screen_point(w, canvas, g / size)
                        }
                        Some(f) => {
                            let e = find::<NumberField>(w, |x| x.0 == node).unwrap();
                            screen_point(w, e, f)
                        }
                    };
                    *b1.lock().unwrap() = w.resource::<View>().zoom;
                    pointer_move(w, p, p + Vec2::splat(20.0));
                    let loc = location(w, p);
                    w.write_message(PointerInput::new(
                        PointerId::Mouse,
                        loc,
                        PointerAction::Scroll {
                            unit: MouseScrollUnit::Line,
                            x: 0.0,
                            y: 3.0,
                            phase: bevy::input::touch::TouchPhase::Moved,
                        },
                    ));
                }),
            ));
            s.push_back(Step::Wait(4));
            s.push_back(Step::Call(
                format!("check wheel over {over}"),
                Box::new(move |w| {
                    let was = *b2.lock().unwrap();
                    let now = w.resource::<View>().zoom;
                    println!(
                        "{} zoom, wheel over {over}, {t}: zoom {was:.2} -> {now:.2}",
                        if now > was * 1.1 { "PASS" } else { "FAIL" }
                    );
                    // Back to the test zoom around the same focus.
                    *w.resource_mut::<View>() = view_at(was, focus);
                }),
            ));
            s.push_back(Step::Wait(6));
        }
    }
}
