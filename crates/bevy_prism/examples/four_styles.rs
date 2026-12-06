//! **Four styles, one scene** (prism-cdw.5): a still life under a moving sun whose **light model is
//! switched live** between `Lit`, **Toon**, **painterly** and **pencil hatching**. Every style but
//! `Lit` is a light model **authored as nodes**: a `kind: Light` graph in
//! `assets/materials/four_styles/lights/` that the materials share with `model: Graph("..")`. The
//! scene does not change, only `DynamicMaterial3d`'s handle does (the same surface graph, one
//! `Instance` tint per entity), and a wave of the change runs through the scene from left to right.
//!
//! | Style | The light | What it is made of |
//! |---|---|---|
//! | Lit | `model: Lit` | Bevy's PBR |
//! | Toon | `lights/toon.pgraph` | the `Toon Light` and `Toon Ambient` nodes (the built-in model's own functions) |
//! | Painterly | `lights/painterly.pgraph` | a wrapped diffuse with noise-stretched bristles, posterized and blended back, warm light and cool shade, a hemisphere ambient |
//! | Pencil | `lights/hatch.pgraph` | N·L (through a hard shadow, scaled by the paint's lightness) drives three layers of hatching strokes in world space, each starting at a darker tone and thickening, graphite on tinted paper, with a hand's wobble from noise |
//!
//! With `--features inspector` the example is the one the website shows next to the node editor: the
//! graphs' canvases are `docs/img/v0.7.1/four_styles-graph-*.png`. A caption names the style
//! (and the nodes that draw it) in the picture.
//!
//! The check (`PRISM_EXIT_AFTER=400`, fixed 1/60 s step) takes a capture of the whole frame per style
//! under the same sun and camera, and asserts:
//!
//! * **each style changes the image**: every pair of the four captures differs (by more than 3% in
//!   luma) on more than a third of the pixels;
//! * **the styles are what they claim**: a line through the sphere has fewer than half the tones in Toon (its
//!   bands) than in `Lit`, and the pencil's frame has far more edges (the mean luma gradient) than `Lit`;
//! * **the hatching responds to the light direction**: with the sun on the left the sphere's left disc is
//!   lighter (less ink) than its right one, with the sun on the right it is the other way round, and the
//!   ink of the sphere's disc follows the sun;
//! * **the Toon graph is `model: Toon`, at 0/255**: the whole frame drawn with the `toon` graphs and with
//!   the `Toon` built-in model (`toon_ref.pgraph`, the same surface) differs in 0 of its pixels.
//!
//! Under `PRISM_RECORD` (`scripts/record.sh four_styles`) the loop is 12 s: three seconds of each
//! style, the sun sweeping across and back, the camera swinging a little.
//!
//!   cargo run --release -p bevy_prism --features inspector --example four_styles
//!   PRISM_EXIT_AFTER=400 cargo run -p bevy_prism --features inspector --example four_styles   # PASS
//!   scripts/record.sh --features inspector four_styles
//!
//! Arrow keys: left and right move the sun, `1`..`4` pick a style and `Space` goes back to the cycle.
use std::f32::consts::{PI, TAU};
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::camera::Hdr;
use bevy::light::{CascadeShadowConfigBuilder, NotShadowCaster};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordClock,
    RecordPreset, fixed_step_under_check, world_to_capture,
};
use bevy_prism::prelude::*;

#[path = "support/graph_probe.rs"]
mod graph_probe;
use graph_probe::{differing, distinct_tones, left_right, luma};

/// The loop of the recording (s): four styles of `STYLE_SECS` each.
const LOOP: f32 = 12.0;
const STYLE_SECS: f32 = 3.0;
/// Seconds the wave of a style change takes to cross the scene.
const WIPE_SECS: f32 = 0.9;
const FRAME: f32 = 1.0 / 60.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Style {
    Lit,
    Toon,
    Painterly,
    Pencil,
}

const STYLES: [Style; 4] = [Style::Lit, Style::Toon, Style::Painterly, Style::Pencil];

impl Style {
    fn label(self) -> &'static str {
        match self {
            Style::Lit => "LIT",
            Style::Toon => "TOON",
            Style::Painterly => "PAINTERLY",
            Style::Pencil => "PENCIL",
        }
    }

    fn graph(self) -> &'static str {
        match self {
            Style::Lit => "model: Lit",
            Style::Toon => "Toon Light + Toon Ambient",
            Style::Painterly => "wrap, bristles, posterize, warm / cool",
            Style::Pencil => "N·L drives 3 layers of strokes",
        }
    }

    fn file(self) -> &'static str {
        match self {
            Style::Lit => "materials/four_styles/lit.pgraph",
            Style::Toon => "materials/four_styles/toon.pgraph",
            Style::Painterly => "materials/four_styles/painterly.pgraph",
            Style::Pencil => "materials/four_styles/hatch.pgraph",
        }
    }
}

/// How the example runs: free (the cycle follows the scene clock), recording (it follows
/// `RecordClock`) or under the check (a script decides the style and the sun).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Free,
    Record,
    Check,
}

#[derive(Resource)]
struct Looks {
    styles: [Handle<DynamicSurfaceMaterial>; 4],
    toon_ref: Handle<DynamicSurfaceMaterial>,
}

/// What the picture shows right now.
#[derive(Resource)]
struct Show {
    /// The scene clock (s), advanced by `Time`.
    clock: f32,
    /// The style the keys (or the check) forced, and the sun's hand offset.
    forced: Option<Style>,
    /// The check draws the Toon style with the built-in model (`toon_ref`).
    use_ref: bool,
    hand_sun: f32,
    /// The sun's phase (0..1 of the loop) when the check holds it.
    sun_hold: Option<f32>,
}

/// An entity that wears the current style; `delay` is when the wave of a change reaches it.
#[derive(Component)]
struct Styled {
    delay: f32,
    wears: Option<Style>,
    /// `true` while wearing `toon_ref` (the check).
    wears_ref: bool,
}

#[derive(Component)]
struct Sun;

#[derive(Component)]
struct Caption;

#[derive(Component)]
struct StyleChip(Style);

/// The editor's canvas of a style's light graph, a screenshot shown beside the scene.
#[derive(Component)]
struct GraphPanel(Style);

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    let mode = if std::env::var_os("PRISM_RECORD").is_some() {
        Mode::Record
    } else if std::env::var_os("PRISM_EXIT_AFTER").is_some()
        && std::env::var_os("PRISM_FOUR_STYLE").is_none()
    {
        Mode::Check
    } else {
        Mode::Free
    };
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — four_styles".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        DynamicSurfaceMaterialPlugin,
        PrismExamplePlugin,
    ))
    .insert_resource(mode)
    .insert_resource(ClearColor(Color::srgb(0.62, 0.57, 0.52)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.78, 0.84, 1.0),
        brightness: 230.0,
        ..default()
    })
    .insert_resource(held_show())
    .insert_resource(record_preset())
    .add_systems(Startup, setup)
    .add_systems(Update, (keys, clock, wear, sun, caption, verify).chain());
    app.run()
}

// ---------------------------------------------------------------------------------------------
// The loop
// ---------------------------------------------------------------------------------------------

/// Where the loop is, in seconds: the recording's clock, the scene clock, or the check's held one.
fn loop_t(mode: Mode, show: &Show, rec: &RecordClock) -> f32 {
    match mode {
        Mode::Record => rec.t.unwrap_or(0.0),
        _ => show.clock,
    }
}

/// The style at loop time `t`.
fn style_at(t: f32) -> Style {
    STYLES[((t / STYLE_SECS).floor() as i32).rem_euclid(4) as usize]
}

/// The sun's azimuth (rad) at loop phase `phase` (0..1): a slow sweep from the left, across, and back.
fn sun_azimuth(phase: f32) -> f32 {
    (18.0 + 66.0 * (TAU * phase).sin()).to_radians()
}

/// The sun, at azimuth `az` (0 = behind the camera, positive to the right) and 33 degrees up.
fn sun_pose(az: f32) -> Transform {
    let el = 33f32.to_radians();
    let to_sun = Vec3::new(az.sin() * el.cos(), el.sin(), az.cos() * el.cos());
    Transform::from_translation(to_sun * 30.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y)
}

/// The camera at time `t` of a loop of `period`: a slow swing about the still life. Periodic.
fn camera_pose(t: f32, period: f32) -> Transform {
    let ph = TAU * t / period.max(1e-3);
    let a = (9.0 * ph.sin()).to_radians();
    let target = Vec3::new(0.15, 1.05, 0.0);
    let eye = target + Vec3::new(12.8 * a.sin(), 2.55 + 0.3 * ph.cos(), 12.8 * a.cos());
    Transform::from_translation(eye).looking_at(target, Vec3::Y)
}

/// `PRISM_FOUR_STYLE=lit|toon|painterly|pencil` holds one style (and `PRISM_FOUR_SUN=0..1` the sun's
/// phase of the loop), for a screenshot with `PRISM_SCREENSHOT` and `PRISM_EXIT_AFTER`.
fn held_show() -> Show {
    let forced = std::env::var("PRISM_FOUR_STYLE")
        .ok()
        .and_then(|v| STYLES.into_iter().find(|s| s.label().eq_ignore_ascii_case(&v)));
    let sun_hold = std::env::var("PRISM_FOUR_SUN").ok().and_then(|v| v.parse().ok());
    Show { clock: 0.0, forced, use_ref: false, hand_sun: 0.0, sun_hold }
}

fn record_preset() -> RecordPreset {
    RecordPreset::new(LOOP)
        .warmup(2.0)
        .xfade(0.0)
        .poster(0.48)
        .camera(|t, period, tf, _| *tf = camera_pose(t, period))
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

/// The sphere the check measures.
const SPHERE_AT: Vec3 = Vec3::new(-3.2, 1.2, 0.0);
const SPHERE_R: f32 = 1.2;

fn setup(mut commands: Commands, server: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>) {
    let looks = Looks {
        styles: STYLES.map(|s| server.load(s.file())),
        toon_ref: server.load("materials/four_styles/toon_ref.pgraph"),
    };
    let start = looks.styles[0].clone();
    let paint = |tint: Vec4, tiles: f32, rough: f32| {
        DynamicInstance::new().with("tint", tint).with("tiles", tiles).with("rough", rough)
    };
    let put =
        |commands: &mut Commands, mesh: Handle<Mesh>, tf: Transform, tint: Vec4, rough: f32| {
            let delay = ((tf.translation.x + 6.0) / 12.0).clamp(0.0, 1.0) * WIPE_SECS;
            commands.spawn((
                Mesh3d(mesh),
                DynamicMaterial3d(start.clone()),
                paint(tint, 0.0, rough),
                tf,
                Styled { delay, wears: None, wears_ref: false },
            ));
        };
    // The still life.
    put(
        &mut commands,
        meshes.add(Sphere::new(SPHERE_R).mesh().uv(96, 48)),
        Transform::from_translation(SPHERE_AT),
        Vec4::new(0.82, 0.2, 0.14, 1.0),
        0.38,
    );
    put(
        &mut commands,
        meshes.add(Torus::new(0.34, 1.0).mesh().minor_resolution(40).major_resolution(80)),
        Transform::from_xyz(-0.35, 1.34, 0.9)
            .with_rotation(Quat::from_rotation_y(0.5) * Quat::from_rotation_x(PI * 0.5 - 0.35)),
        Vec4::new(0.05, 0.5, 0.5, 1.0),
        0.3,
    );
    put(
        &mut commands,
        meshes.add(Cuboid::new(1.8, 1.8, 1.8)),
        Transform::from_xyz(2.7, 0.9, -0.3).with_rotation(Quat::from_rotation_y(0.5)),
        Vec4::new(0.9, 0.58, 0.07, 1.0),
        0.55,
    );
    put(
        &mut commands,
        meshes.add(Cone::new(0.8, 1.9).mesh().resolution(64)),
        Transform::from_xyz(1.05, 0.95, 2.5),
        Vec4::new(0.38, 0.2, 0.7, 1.0),
        0.45,
    );
    put(
        &mut commands,
        meshes.add(Cylinder::new(0.62, 3.2).mesh().resolution(64)),
        Transform::from_xyz(-1.3, 1.6, -2.5),
        Vec4::new(0.92, 0.85, 0.7, 1.0),
        0.7,
    );
    put(
        &mut commands,
        meshes.add(Capsule3d::new(0.45, 1.3).mesh().rings(24).latitudes(24).longitudes(48)),
        Transform::from_xyz(4.9, 1.1, 1.6).with_rotation(Quat::from_rotation_z(0.28)),
        Vec4::new(0.2, 0.6, 0.3, 1.0),
        0.4,
    );
    // The backdrop: a cyclorama of floor and wall that curves up, in strips so the change of style
    // can sweep across it.
    let strip = meshes.add(cyc_strip(2.0));
    for i in 0..18 {
        let x = -17.0 + 2.0 * i as f32 + 1.0;
        let delay = ((x + 6.0) / 12.0).clamp(0.0, 1.0) * WIPE_SECS;
        commands.spawn((
            Mesh3d(strip.clone()),
            DynamicMaterial3d(start.clone()),
            paint(Vec4::new(0.72, 0.64, 0.56, 1.0), 1.0, 0.85),
            Transform::from_xyz(x, 0.0, 0.0),
            Styled { delay, wears: None, wears_ref: false },
            NotShadowCaster,
        ));
    }
    commands.insert_resource(looks);
    // The sun, with soft cascades, and the camera: HDR, a little bloom for the highlights.
    commands.spawn((
        Sun,
        DirectionalLight {
            illuminance: 12_000.0,
            color: Color::srgb(1.0, 0.96, 0.88),
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            maximum_distance: 40.0,
            first_cascade_far_bound: 14.0,
            ..default()
        }
        .build(),
        sun_pose(sun_azimuth(0.0)),
    ));
    let cam = commands
        .spawn((
            Camera3d::default(),
            ExampleCaptureCamera,
            Projection::Perspective(PerspectiveProjection { fov: 36f32.to_radians(), ..default() }),
            camera_pose(0.0, LOOP),
            Hdr,
            Bloom { intensity: 0.06, ..Bloom::NATURAL },
        ))
        .id();
    caption_ui(&mut commands, cam, &server);
}

/// A slab of the cyclorama, `width` wide in x: a floor from z = 16 back to z = -4 that curves up
/// (radius 5) into a wall 14 m high. The triangles face into the room.
fn cyc_strip(width: f32) -> Mesh {
    // The profile as (z, y, normal z, normal y).
    let mut profile: Vec<(f32, f32, f32, f32)> = vec![(16.0, 0.0, 0.0, 1.0), (-4.0, 0.0, 0.0, 1.0)];
    let (r, steps) = (5.0, 28);
    for k in 1..=steps {
        let th = k as f32 / steps as f32 * PI * 0.5;
        profile.push((-4.0 - r * th.sin(), r * (1.0 - th.cos()), th.sin(), th.cos()));
    }
    profile.push((-4.0 - r, 14.0, 1.0, 0.0));
    let (mut pos, mut nrm, mut uv, mut idx): (
        Vec<[f32; 3]>,
        Vec<[f32; 3]>,
        Vec<[f32; 2]>,
        Vec<u32>,
    ) = (vec![], vec![], vec![], vec![]);
    for (i, &(z, y, nz, ny)) in profile.iter().enumerate() {
        for (j, x) in [-width * 0.5, width * 0.5].into_iter().enumerate() {
            pos.push([x, y, z]);
            nrm.push([0.0, ny, nz]);
            uv.push([j as f32, i as f32 * 0.1]);
        }
    }
    for i in 0..profile.len() - 1 {
        let (a, b, c, d) = (2 * i as u32, 2 * i as u32 + 1, 2 * i as u32 + 2, 2 * i as u32 + 3);
        // Wind each quad so its geometric normal agrees with the vertex normal.
        let (pa, pb, pc) =
            (Vec3::from(pos[a as usize]), Vec3::from(pos[b as usize]), Vec3::from(pos[c as usize]));
        let face = (pb - pa).cross(pc - pa);
        let want = Vec3::from(nrm[a as usize]);
        if face.dot(want) >= 0.0 {
            idx.extend([a, b, c, b, d, c]);
        } else {
            idx.extend([a, c, b, b, c, d]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nrm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

// ---------------------------------------------------------------------------------------------
// The caption
// ---------------------------------------------------------------------------------------------

fn caption_ui(commands: &mut Commands, camera: Entity, server: &AssetServer) {
    // The graph beside the scene: the node editor's canvas with the light graph open.
    for (style, file, aspect) in [
        (Style::Toon, "toon", 2.0),
        (Style::Painterly, "painterly", 1980.0 / 620.0),
        (Style::Pencil, "pencil", 1980.0 / 620.0),
    ] {
        commands.spawn((
            GraphPanel(style),
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(30.0),
                top: Val::Px(30.0),
                width: Val::Px(700.0),
                aspect_ratio: Some(aspect),
                padding: UiRect::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.07, 0.08, 0.1, 0.93)),
            Visibility::Hidden,
            UiTargetCamera(camera),
            children![(
                Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
                ImageNode::new(server.load(format!("textures/four_styles/graph_{file}.png"))),
            )],
        ));
    }
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(34.0),
                bottom: Val::Px(30.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..default()
            },
            UiTargetCamera(camera),
        ))
        .with_children(|p| {
            for s in STYLES {
                p.spawn((
                    StyleChip(s),
                    Text::new(s.label()),
                    TextFont { font_size: FontSize::Px(30.0), ..default() },
                    TextColor(Color::srgba(0.1, 0.1, 0.12, 0.35)),
                ));
            }
            p.spawn((
                Caption,
                Text::new(""),
                TextFont { font_size: FontSize::Px(18.0), ..default() },
                TextColor(Color::srgba(0.1, 0.1, 0.12, 0.8)),
            ));
        });
}

fn caption(
    mode: Res<Mode>,
    show: Res<Show>,
    rec: Res<RecordClock>,
    mut chips: Query<(&StyleChip, &mut TextColor)>,
    mut panels: Query<(&GraphPanel, &mut Visibility)>,
    mut line: Single<&mut Text, With<Caption>>,
) {
    // The caption changes in the middle of the wave that crosses the scene.
    let t = loop_t(*mode, &show, &rec) - WIPE_SECS * 0.5;
    let now = show.forced.unwrap_or_else(|| style_at(t));
    for (chip, mut color) in &mut chips {
        let on = chip.0 == now;
        color.0 = Color::srgba(0.1, 0.1, 0.12, if on { 0.95 } else { 0.28 });
    }
    for (panel, mut vis) in &mut panels {
        *vis = if panel.0 == now { Visibility::Inherited } else { Visibility::Hidden };
    }
    let text = format!("light model: {}", now.graph());
    if line.0 != text {
        line.0 = text;
    }
}

// ---------------------------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------------------------

fn keys(keys: Res<ButtonInput<KeyCode>>, mode: Res<Mode>, mut show: ResMut<Show>, time: Res<Time>) {
    if *mode != Mode::Free {
        return;
    }
    let dt = time.delta_secs();
    show.hand_sun += (f32::from(keys.pressed(KeyCode::ArrowRight))
        - f32::from(keys.pressed(KeyCode::ArrowLeft)))
        * dt;
    for (k, s) in [
        (KeyCode::Digit1, Style::Lit),
        (KeyCode::Digit2, Style::Toon),
        (KeyCode::Digit3, Style::Painterly),
        (KeyCode::Digit4, Style::Pencil),
    ] {
        if keys.just_pressed(k) {
            show.forced = Some(s);
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        show.forced = None;
    }
}

fn clock(mode: Res<Mode>, time: Res<Time>, mut show: ResMut<Show>) {
    if *mode == Mode::Check {
        return;
    }
    show.clock += time.delta_secs();
}

/// Every styled entity wears the style of its own moment: the wave of a change crosses the scene
/// in `WIPE_SECS` (the check turns it off: every entity wears the same one).
fn wear(
    mode: Res<Mode>,
    show: Res<Show>,
    rec: Res<RecordClock>,
    looks: Res<Looks>,
    mut q: Query<(&mut Styled, &mut DynamicMaterial3d)>,
) {
    let t = loop_t(*mode, &show, &rec);
    for (mut s, mut m) in &mut q {
        let (want, want_ref) = match (*mode, show.forced) {
            (Mode::Check, f) => (f.unwrap_or(Style::Lit), show.use_ref),
            (_, Some(f)) => (f, false),
            _ => (style_at(t - s.delay), false),
        };
        if s.wears != Some(want) || s.wears_ref != want_ref {
            m.0 =
                if want_ref { looks.toon_ref.clone() } else { looks.styles[want as usize].clone() };
            s.wears = Some(want);
            s.wears_ref = want_ref;
        }
    }
}

fn sun(
    mode: Res<Mode>,
    show: Res<Show>,
    rec: Res<RecordClock>,
    mut sun: Single<&mut Transform, With<Sun>>,
) {
    let t = loop_t(*mode, &show, &rec);
    let phase = show.sun_hold.unwrap_or((t / LOOP).rem_euclid(1.0));
    **sun = sun_pose(sun_azimuth(phase) + show.hand_sun);
}

// ---------------------------------------------------------------------------------------------
// The check
// ---------------------------------------------------------------------------------------------

/// Frames before the first capture: the materials and their pipelines are ready.
const WARMUP: u32 = 150;
/// Frames between changing the picture and capturing it (the shadow maps and the swap settle).
const SETTLE: u32 = 6;

/// One capture: the style (or the built-in Toon), and the sun's phase.
struct Shot {
    name: &'static str,
    style: Style,
    use_ref: bool,
    /// The sun's loop phase: 0.25 puts it at its far right, 0.75 at its far left.
    phase: f32,
}

const SHOTS: [Shot; 6] = [
    Shot { name: "lit", style: Style::Lit, use_ref: false, phase: 0.25 },
    Shot { name: "toon", style: Style::Toon, use_ref: false, phase: 0.25 },
    Shot { name: "painterly", style: Style::Painterly, use_ref: false, phase: 0.25 },
    Shot { name: "pencil_right", style: Style::Pencil, use_ref: false, phase: 0.25 },
    Shot { name: "pencil_left", style: Style::Pencil, use_ref: false, phase: 0.75 },
    Shot { name: "toon_ref", style: Style::Toon, use_ref: true, phase: 0.25 },
];

#[derive(Default)]
struct Verify {
    frame: u32,
    shot: usize,
    since: u32,
    requested: bool,
    result: Option<(bool, String)>,
}

/// The fraction of the pixels whose luma differs by more than `thr` between two captures of one size.
fn changed(a: &Image, b: &Image, thr: f32) -> f32 {
    let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
    let (mut bad, mut n) = (0u64, 0u64);
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let (Ok(ca), Ok(cb)) = (a.get_color_at(x, y), b.get_color_at(x, y)) else { continue };
            n += 1;
            if (luma(ca.to_linear()) - luma(cb.to_linear())).abs() > thr {
                bad += 1;
            }
        }
    }
    bad as f32 / n.max(1) as f32
}

/// The mean absolute difference of horizontal neighbours' luma over the whole frame: how many edges
/// there are.
fn edge_energy(img: &Image) -> f32 {
    let (w, h) = (img.width(), img.height());
    let (mut sum, mut n) = (0.0f64, 0u64);
    for y in (0..h).step_by(2) {
        let mut prev: Option<f32> = None;
        for x in 0..w {
            let l = img.get_color_at(x, y).map(|c| luma(c.to_linear())).unwrap_or(0.0);
            if let Some(p) = prev {
                sum += f64::from((l - p).abs());
                n += 1;
            }
            prev = Some(l);
        }
    }
    (sum / n.max(1) as f64) as f32
}

/// The fraction of the pixels of a disc around `center` that are "ink": darker than `thresh` in luma.
fn ink_fraction(img: &Image, center: Vec2, radius: f32, thresh: f32) -> f32 {
    let (mut dark, mut n) = (0u32, 0u32);
    let r = radius as i32;
    for dy in -r..=r {
        for dx in -r..=r {
            if (dx * dx + dy * dy) as f32 > radius * radius {
                continue;
            }
            let (x, y) = (center.x as i32 + dx, center.y as i32 + dy);
            if x < 0 || y < 0 {
                continue;
            }
            if let Ok(c) = img.get_color_at(x as u32, y as u32) {
                n += 1;
                if luma(c.to_linear()) < thresh {
                    dark += 1;
                }
            }
        }
    }
    dark as f32 / n.max(1) as f32
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    mode: Res<Mode>,
    mut show: ResMut<Show>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut s: Local<Verify>,
) {
    if *mode != Mode::Check {
        return;
    }
    s.frame += 1;
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, "check in progress");
    if s.frame < WARMUP {
        return;
    }
    if let Some(shot) = SHOTS.get(s.shot) {
        if s.since == 0 {
            show.forced = Some(shot.style);
            show.use_ref = shot.use_ref;
            show.sun_hold = Some(shot.phase);
        }
        s.since += 1;
        if s.since == SETTLE && !s.requested {
            caps.request(&mut commands, shot.name);
            s.requested = true;
        }
        if s.requested && caps.get(shot.name).is_some() {
            s.shot += 1;
            s.since = 0;
            s.requested = false;
        }
        return;
    }
    let get = |n: &str| caps.get(n).expect("every shot was taken");
    let names = ["lit", "toon", "painterly", "pencil_right"];
    let cam = (camera.0, camera.1);
    // 1. Every pair of styles differs on more than a third of the pixels.
    let mut min_diff = 1.0f32;
    let mut pairs = String::new();
    for i in 0..4 {
        for j in i + 1..4 {
            let f = changed(get(names[i]), get(names[j]), 0.03);
            min_diff = min_diff.min(f);
            pairs.push_str(&format!("{}/{} {:.0}%, ", names[i], names[j], f * 100.0));
        }
    }
    // 2. What each style is: the tones along a line through the sphere, and the edges of the frame.
    let tones_lit = distinct_tones(cam, &window, get("lit"), SPHERE_AT, SPHERE_R);
    let tones_toon = distinct_tones(cam, &window, get("toon"), SPHERE_AT, SPHERE_R);
    let edges_lit = edge_energy(get("lit"));
    let edges_pencil = edge_energy(get("pencil_right"));
    // 3. The hatching follows the sun: lighter on the sphere's lit side, and the ink moves.
    let (ll, lr) = left_right(cam, &window, get("pencil_left"), SPHERE_AT, SPHERE_R);
    let (rl, rr) = left_right(cam, &window, get("pencil_right"), SPHERE_AT, SPHERE_R);
    let px = |p: Vec3| world_to_capture(cam, &window, get("pencil_left"), p).unwrap_or(Vec2::NAN);
    let (c, edge) = (px(SPHERE_AT), px(SPHERE_AT + Vec3::X * SPHERE_R));
    let r_px = (edge.x - c.x).abs().max(8.0);
    let disc = |img: &Image, side: f32| {
        ink_fraction(img, c + Vec2::new(side * 0.55 * r_px, 0.0), r_px * 0.2, 0.3)
    };
    let (ink_ll, ink_lr) = (disc(get("pencil_left"), -1.0), disc(get("pencil_left"), 1.0));
    let (ink_rl, ink_rr) = (disc(get("pencil_right"), -1.0), disc(get("pencil_right"), 1.0));
    let follows = ll > lr + 0.01 && rr > rl + 0.01 && ink_ll < ink_lr && ink_rr < ink_rl;
    // 4. The Toon graph is the Toon model, to the last bit.
    let (bad_toon, total) = differing(get("toon"), get("toon_ref"));
    let ok = min_diff > 0.33
        && tones_toon * 2 < tones_lit
        && tones_lit > 120
        && edges_pencil > 2.0 * edges_lit
        && follows
        && bad_toon == 0;
    s.result = Some((
        ok,
        format!(
            "styles differ pairwise (more than 3% in luma, on at least {:.0}% of the pixels: {pairs}); tones across the sphere: Lit {tones_lit}, Toon \
             {tones_toon}; edges per pixel (mean luma step): Lit {edges_lit:.4}, Pencil {edges_pencil:.4} \
             (x{:.1}); the hatching follows the sun: sun right: sphere left {rl:.3} right {rr:.3} (ink {:.0}% | {:.0}%), \
             sun left: left {ll:.3} right {lr:.3} (ink {:.0}% | {:.0}%) = {follows}; the Toon graph vs \
             `model: Toon`: {bad_toon} of {total} pixels differ (exact)",
            min_diff * 100.0,
            edges_pencil / edges_lit.max(1e-6),
            ink_rl * 100.0,
            ink_rr * 100.0,
            ink_ll * 100.0,
            ink_lr * 100.0,
        ),
    ));
}
