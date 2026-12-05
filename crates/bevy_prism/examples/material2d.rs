//! 2D materials (Phase 5, feature `2d`): `SurfaceMaterial2d` on an animated water background
//! (noise texture, `FOAM` variant), tiles with **one** material and each one's color via
//! `#[instance]`, a transparent glass pane that sways via the `vertex2d()` hook, and sprites
//! with `SpriteSurface` (noise dissolve) over Bevy's `SpriteMaterial<M>`, with flip and tint.
//! The glass is loaded from `materials/glass2d.mat.ron` (a typed `.mat.ron`) and the banner at the
//! top is a **dynamic** 2D material (`materials/banner2d.mat.ron`, no Rust type; prism-0cz.43).
//!
//!   cargo run -p bevy_prism --features 2d --example material2d
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --features 2d --example material2d   # PASS
//!
//! With `--features 2d,debug` the script also drives the pixel inspector over the four kinds of 2D
//! drawable (water and tile `SurfaceMaterial2d`, the dynamic banner and a `SpriteSurface` sprite)
//! after the captures, requires each report to name the material, and checks that the NaN detector
//! sees none (prism-0cz.42).
//!
//! With `--features 2d,inspector` and `PRISM_INSPECTOR_CHECK=1` (`PRISM_EXIT_AFTER=360`), a script
//! then opens the Materials panel on the 2D materials, moves a real slider of the banner and checks
//! that its pixels change (`PRISM_INSPECTOR_SHOTS=<folder>` saves the panel screenshots).
use bevy::asset::RenderAssetUsages;
use bevy::camera::ScalingMode;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite_render::SpriteMaterial;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin,
    fixed_step_under_check, mean_color, world_to_capture,
};
use bevy_prism::prelude::*;

// Inspector script (`--features inspector`, `PRISM_INSPECTOR_CHECK=1`).
#[cfg(feature = "inspector")]
#[path = "support/material2d_inspector.rs"]
mod material2d_inspector;

/// Background: noise-based water, animated by the contract's `in.time`.
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone)]
#[material2d(shader = "materials/water2d.wesl")]
struct Water2d {
    #[param]
    shallow: LinearRgba,
    #[param]
    deep: LinearRgba,
    #[param(range = 0.0..=4.0)]
    speed: f32,
    #[texture]
    noise: Handle<Image>,
    #[variant]
    foam: bool,
}

/// Tiles: one material for all of them; the color comes from each one's `Tile2dInstance` component.
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone)]
#[material2d(shader = "materials/tile2d.wesl", blend = Masked(0.5))]
struct Tile2d {
    #[param]
    border: f32,
    #[instance]
    color: Vec4,
}

/// Glass: transparency and the `vertex2d()` hook. Loaded from `materials/glass2d.mat.ron`.
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Default)]
#[material2d(shader = "materials/glass2d.wesl", blend = AlphaBlend, depth_bias = 1.0)]
struct Glass2d {
    #[param]
    tint: LinearRgba,
    #[param]
    bob: f32,
}

/// A sprite that dissolves (`assets/sprites/dissolve.wesl`).
#[derive(SpriteSurface, Asset, TypePath, Clone)]
#[sprite(shader = "sprites/dissolve.wesl")]
struct Dissolve {
    #[param(range = 0.0..=1.0)]
    amount: f32,
    #[param]
    edge: LinearRgba,
    #[param]
    edge_width: f32,
    #[texture]
    noise: Handle<Image>,
}

/// World area that is always visible (units), whatever the window size (a window manager
/// may change the requested size; the offscreen target follows the window).
const VIEW_WIDTH: f32 = 1200.0;
const VIEW_HEIGHT: f32 = 640.0;
const TILE_COLORS: [Vec4; 5] = [
    Vec4::new(0.9, 0.3, 0.2, 1.0),
    Vec4::new(0.95, 0.75, 0.2, 1.0),
    Vec4::new(0.3, 0.8, 0.35, 1.0),
    Vec4::new(0.25, 0.55, 0.95, 1.0),
    Vec4::new(0.7, 0.35, 0.9, 1.0),
];
const SPRITE_X: [f32; 3] = [-330.0, 0.0, 330.0];
/// The banner (a dynamic 2D material): world center, size, and the gradient's end colors
/// (`materials/banner2d.mat.ron`; linear).
const BANNER: Vec3 = Vec3::new(0.0, 275.0, 3.0);
const BANNER_SIZE: Vec2 = Vec2::new(900.0, 60.0);
const BANNER_LEFT: Vec3 = Vec3::new(0.9, 0.2, 0.4);
const BANNER_RIGHT: Vec3 = Vec3::new(0.2, 0.5, 0.95);
/// Frame where the debug script (`--features debug`) starts, after capture "b".
#[cfg(feature = "debug")]
const DEBUG_START: u32 = 140;
/// Script frames: capture "a", start of sprite 0's dissolve, capture "b".
const CAPTURE_A: u32 = 60;
const DISSOLVE_AT: u32 = 70;
const CAPTURE_B: u32 = 130;
/// Where the check's captures end (the inspector script starts after it).
#[cfg(feature = "inspector")]
const SCRIPT_START: u32 = 160;

fn main() -> AppExit {
    let mut app = App::new();
    // Under the script, time advances 1/60 s per frame: the water (`in.time`) moves the same amount
    // between the captures whatever the frame rate (on the first run after a build the shader
    // compilation stretches the early frames; prism-3xc.18).
    fixed_step_under_check(&mut app, std::time::Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — material2d".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_surface_material_2d::<Water2d>()
    .add_surface_material_2d::<Tile2d>()
    .add_surface_material_2d_asset::<Glass2d>()
    .add_sprite_surface::<Dissolve>()
    .add_plugins(DynamicSurfaceMaterial2dPlugin)
    .add_systems(Startup, setup)
    .add_systems(Update, (animate, still_glass, verify).chain());
    #[cfg(feature = "debug")]
    app.init_resource::<DebugScript>().add_systems(Update, debug_script.after(verify));
    // `PRISM_DEBUG_VIEW=<mode name>` starts in a view mode (screenshots; the check's captures then
    // show the mode, so the script's verdict is not meaningful).
    #[cfg(feature = "debug")]
    if let Some(v) = std::env::var("PRISM_DEBUG_VIEW")
        .ok()
        .and_then(|n| bevy_prism::debug::DebugView::ALL.into_iter().find(|v| v.name() == n))
    {
        app.insert_resource(bevy_prism::debug::DebugSettings { view: v, ..default() });
    }
    #[cfg(feature = "inspector")]
    app.insert_resource(material2d_inspector::InspectorScript::from_env())
        .add_systems(Update, inspector_script.after(verify));
    app.run()
}

/// The inspector script's verdict is merged into the check's (`verify` runs earlier, in the same
/// frame).
#[cfg(feature = "inspector")]
fn inspector_script(world: &mut World) {
    let frame = world.resource::<bevy::diagnostic::FrameCount>().0;
    let banner = world.resource::<Banner>().0.clone();
    material2d_inspector::run(world, frame, SCRIPT_START, &banner);
    let script = world.resource::<material2d_inspector::InspectorScript>();
    if script.enabled {
        let (sok, text) = script.verdict();
        let mut check = world.resource_mut::<ExampleCheck>();
        if let Some((ok, detail)) = check.verdict().map(|(o, d)| (o, d.to_string())) {
            check.set(ok && sok, format!("{detail} | {text}"));
        }
    }
}

/// Debug script state: which pixel is selected, and what each report said.
#[cfg(feature = "debug")]
#[derive(Resource, Default)]
struct DebugScript {
    step: usize,
    waited: u32,
    names: Vec<String>,
    nan: Option<u32>,
}

/// `(label, world position, expected material name)` of the pixels the debug script selects.
#[cfg(feature = "debug")]
const DEBUG_PROBES: [(&str, Vec3, &str); 4] = [
    ("water", Vec3::new(-500.0, -60.0, 0.0), "water2d"),
    ("tile", Vec3::new(-280.0, -210.0, 0.0), "tile2d"),
    ("banner", Vec3::new(0.0, 275.0, 3.0), "banner2d"),
    ("sprite", Vec3::new(0.0, 90.0, 1.0), "dissolve"),
];

/// Selects each probe pixel in turn (`DebugSelection::Pixel` on the capture camera), waits for the
/// report and requires the material's name in it; then reads the NaN detector. The verdict is
/// merged into the check's (`verify` runs earlier in the frame).
#[cfg(feature = "debug")]
#[allow(clippy::too_many_arguments)]
fn debug_script(
    mut script: ResMut<DebugScript>,
    mut check: ResMut<ExampleCheck>,
    mut selection: ResMut<bevy_prism::debug::DebugSelection>,
    mut settings: ResMut<bevy_prism::debug::DebugSettings>,
    reports: Res<bevy_prism::debug::DebugReports>,
    camera: Single<(Entity, &Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
    caps: Res<ExampleCaptures>,
    frame: Res<bevy::diagnostic::FrameCount>,
) {
    if !scripted() || frame.0 < DEBUG_START {
        return;
    }
    let Some(img) = caps.get("b") else { return };
    let (entity, cam, gt) = *camera;
    let step = script.step;
    if step < DEBUG_PROBES.len() {
        let (label, at, want) = DEBUG_PROBES[step];
        let Some(pos) = world_to_capture((cam, gt), &window, img, at) else { return };
        let pos = pos.as_uvec2();
        if script.waited == 0 {
            *selection = bevy_prism::debug::DebugSelection::Pixel { camera: entity, pos };
            settings.nan_detector = true;
        }
        script.waited += 1;
        let report = reports.pixel.as_ref().filter(|p| p.pos == pos && !p.records.is_empty());
        if let Some(p) = report.filter(|_| script.waited > 6) {
            let names: Vec<_> = p.records.iter().filter_map(|r| r.material_name.clone()).collect();
            let found = names.iter().any(|n| n == want);
            script.names.push(format!("{label}: {want} {}", if found { "ok" } else { "MISSING" }));
            if !found {
                script.names.push(format!("(saw {names:?})"));
            }
            script.step += 1;
            script.waited = 0;
        } else if script.waited > 60 {
            script.names.push(format!("{label}: no report"));
            script.step += 1;
            script.waited = 0;
        }
    } else if script.nan.is_none() {
        script.nan = reports.nan.as_ref().map(|n| n.count);
        if script.nan.is_some() {
            *selection = bevy_prism::debug::DebugSelection::None;
            settings.nan_detector = false;
        }
    }
    let done = script.step >= DEBUG_PROBES.len() && script.nan.is_some();
    let ok = done && script.names.iter().all(|n| n.ends_with(" ok")) && script.nan == Some(0);
    if let Some((was_ok, detail)) = check.verdict().map(|(o, d)| (o, d.to_string())) {
        let text = format!("debug: {}; NaN count {:?}", script.names.join(", "), script.nan);
        check.set(was_ok && ok, format!("{detail} | {text}"));
    }
}

/// The banner's material (a dynamic 2D asset, loaded from a file).
#[derive(Resource)]
struct Banner(#[allow(dead_code)] Handle<DynamicSurfaceMaterial2d>);

/// The glass is loaded from a file; under the script, no sway (deterministic captures).
fn still_glass(
    mut glass: ResMut<Assets<Glass2d>>,
    mut done: Local<bool>,
    handle: Option<Res<GlassHandle>>,
) {
    if !scripted() || *done {
        return;
    }
    let Some(handle) = handle else { return };
    if let Some(mut g) = glass.get_mut(&handle.0) {
        g.bob = 0.0;
        *done = true;
    }
}

#[derive(Resource)]
struct GlassHandle(Handle<Glass2d>);

fn scripted() -> bool {
    std::env::var_os("PRISM_EXIT_AFTER").is_some()
}

/// Integer hash → [0, 1).
fn hash(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

/// Periodic value noise (128×128, 3 octaves), `R8`→`Rgba8Unorm` linear, tileable.
fn noise_image() -> Image {
    const N: u32 = 128;
    let value = |x: f32, y: f32, period: u32| {
        let (xi, yi) = (x.floor() as u32, y.floor() as u32);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let s = |t: f32| t * t * (3.0 - 2.0 * t);
        let g = |a: u32, b: u32| hash(a % period, b % period);
        let top = g(xi, yi) + (g(xi + 1, yi) - g(xi, yi)) * s(fx);
        let bottom = g(xi, yi + 1) + (g(xi + 1, yi + 1) - g(xi, yi + 1)) * s(fx);
        top + (bottom - top) * s(fy)
    };
    let mut texels = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let mut v = 0.0;
            let mut amp = 0.5;
            for o in 0..3 {
                let period = 8 << o;
                let k = period as f32 / N as f32;
                v += value(x as f32 * k, y as f32 * k, period) * amp;
                amp *= 0.5;
            }
            let b = (v / 0.875 * 255.0).clamp(0.0, 255.0) as u8;
            texels.extend_from_slice(&[b, b, b, 255]);
        }
    }
    let mut img = Image::new(
        Extent3d { width: N, height: N, depth_or_array_layers: 1 },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    img
}

/// A 64×64 "gem": shaded disc, dark outline and transparent background (sRGB).
fn gem_image() -> Image {
    const N: u32 = 64;
    let mut texels = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / N as f32 * 2.0 - Vec2::ONE;
            let r = p.length();
            let c = if r > 0.95 {
                [0, 0, 0, 0]
            } else if r > 0.85 {
                [30, 25, 40, 255]
            } else {
                let light = (1.0 - (p - Vec2::new(-0.35, -0.35)).length() * 0.8).clamp(0.2, 1.0);
                let v = (light * 255.0) as u8;
                [v, v, v, 255]
            };
            texels.extend_from_slice(&c);
        }
    }
    Image::new(
        Extent3d { width: N, height: N, depth_or_array_layers: 1 },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

#[derive(Component)]
struct DissolveSprite(usize);

#[derive(Component)]
struct Tile(usize);

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut water: ResMut<Assets<Water2d>>,
    mut tiles: ResMut<Assets<Tile2d>>,
    assets: Res<AssetServer>,
    mut dissolves: ResMut<Assets<Dissolve>>,
) {
    let noise = images.add(noise_image());
    let gem = images.add(gem_image());
    commands.spawn((
        Camera2d,
        ExampleCaptureCamera,
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::AutoMin { min_width: VIEW_WIDTH, min_height: VIEW_HEIGHT },
            ..OrthographicProjection::default_2d()
        }),
        Msaa::Off,
    ));
    // Background: a rectangle larger than the view.
    commands.spawn((
        Mesh2d(meshes.add(Rectangle::new(2600.0, 700.0))),
        MeshMaterial2d(water.add(Water2d {
            shallow: LinearRgba::rgb(0.1, 0.45, 0.55),
            deep: LinearRgba::rgb(0.02, 0.08, 0.2),
            speed: 1.0,
            noise: noise.clone(),
            foam: true,
        })),
        Transform::from_xyz(0.0, 0.0, -10.0),
    ));
    // Tiles: one material asset, five colors.
    let tile = tiles.add(Tile2d { border: 0.12, color: Vec4::ONE });
    let quad = meshes.add(Rectangle::new(110.0, 110.0));
    for (i, c) in TILE_COLORS.iter().enumerate() {
        commands.spawn((
            Mesh2d(quad.clone()),
            MeshMaterial2d(tile.clone()),
            Tile2dInstance { color: *c },
            Transform::from_xyz((i as f32 - 2.0) * 140.0, -210.0, 0.0),
            Tile(i),
        ));
    }
    // Glass over the middle tiles, from a typed `.mat.ron` (`still_glass` stops its sway under
    // the script).
    let glass: Handle<Glass2d> = assets.load("materials/glass2d.mat.ron");
    commands.insert_resource(GlassHandle(glass.clone()));
    commands.spawn((
        Mesh2d(meshes.add(Rectangle::new(360.0, 150.0))),
        MeshMaterial2d(glass),
        Transform::from_xyz(0.0, -190.0, 5.0),
    ));
    // Banner: a dynamic 2D material (no Rust type), a gradient between two colors.
    let banner: Handle<DynamicSurfaceMaterial2d> = assets.load("materials/banner2d.mat.ron");
    commands.insert_resource(Banner(banner.clone()));
    commands.spawn((
        Mesh2d(meshes.add(Rectangle::new(BANNER_SIZE.x, BANNER_SIZE.y))),
        DynamicMaterial2d(banner),
        Transform::from_translation(BANNER),
    ));
    // Sprites: one material per sprite (each one's dissolve animates separately).
    let tints =
        [Color::srgb(1.0, 0.55, 0.35), Color::srgb(0.55, 1.0, 0.6), Color::srgb(0.55, 0.7, 1.0)];
    for (i, (x, tint)) in SPRITE_X.iter().zip(tints).enumerate() {
        let m = dissolves.add(Dissolve {
            amount: 0.0,
            edge: LinearRgba::rgb(4.0, 1.6, 0.4),
            edge_width: 0.06,
            noise: noise.clone(),
        });
        commands.spawn((
            Sprite {
                image: gem.clone(),
                color: tint,
                custom_size: Some(Vec2::splat(220.0)),
                flip_x: i == 2,
                ..default()
            },
            SpriteMaterial(m),
            Transform::from_xyz(*x, 90.0, 1.0),
            DissolveSprite(i),
        ));
    }
}

/// Outside the script, the sprites dissolve and come back in staggered waves. Under the script,
/// only sprite 0 dissolves (from `DISSOLVE_AT` on), halfway.
fn animate(
    time: Res<Time>,
    sprites: Query<(&DissolveSprite, &SpriteMaterial<Dissolve>)>,
    mut dissolves: ResMut<Assets<Dissolve>>,
    mut frame: Local<u32>,
) {
    *frame += 1;
    for (s, m) in &sprites {
        let amount = if scripted() {
            if s.0 == 0 && *frame >= DISSOLVE_AT { 0.5 } else { 0.0 }
        } else {
            let t = time.elapsed_secs() * 0.6 + s.0 as f32 * 1.1;
            (t.sin() * 0.5 + 0.5).powf(1.5) * 1.05
        };
        if let Some(mut d) = dissolves.get_mut(&m.0)
            && d.amount != amount
        {
            d.amount = amount;
        }
    }
}

/// PASS: the water animates between the captures; the five tiles (one material asset) have the
/// `#[instance]` colors; sprite 0 dissolves (many pixels change in its box) and sprite 2,
/// still, doesn't change at its center.
#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
    tiles: Query<(&Tile, &GlobalTransform)>,
    tile_assets: Res<Assets<Tile2d>>,
    mut frame: Local<u32>,
) {
    if !scripted() {
        return;
    }
    *frame += 1;
    match *frame {
        CAPTURE_A => caps.request(&mut commands, "a"),
        CAPTURE_B => caps.request(&mut commands, "b"),
        _ => {}
    }
    let (Some(a), Some(b)) = (caps.get("a"), caps.get("b")) else {
        check.set(false, "waiting for the captures");
        return;
    };
    let cam = (camera.0, camera.1);
    let px = |img: &Image, p: Vec3| world_to_capture(cam, &window, img, p);
    let scale = (a.width() as f32 / VIEW_WIDTH).min(a.height() as f32 / VIEW_HEIGHT);
    let diff = |x: LinearRgba, y: LinearRgba| {
        (x.red - y.red).abs().max((x.green - y.green).abs()).max((x.blue - y.blue).abs())
    };

    // 1. Water: a background region changes between the captures.
    let Some(bg) = px(a, Vec3::new(-500.0, -60.0, 0.0)) else {
        check.set(false, "camera");
        return;
    };
    let water_change = diff(mean_color(a, bg, 30.0 * scale), mean_color(b, bg, 30.0 * scale));

    // 2. Tiles: each center has the `#[instance]` color (the material's sRGB = the linear color).
    let mut tile_err = 0.0f32;
    for (t, gt) in &tiles {
        if t.0 == 1 || t.0 == 2 || t.0 == 3 {
            continue; // behind the glass
        }
        let Some(p) = px(a, gt.translation()) else {
            continue;
        };
        let got = mean_color(a, p, 20.0 * scale);
        let want = TILE_COLORS[t.0];
        tile_err = tile_err.max(diff(got, LinearRgba::rgb(want.x, want.y, want.z)));
    }
    let one_tile_asset = tile_assets.len() == 1;

    // 3. Sprites: 0 dissolves (pixels change in its box); 2 doesn't change at its center.
    let changed_in_box = |center: Vec3| -> f32 {
        let Some(c) = px(a, center) else { return 0.0 };
        let half = 90.0 * scale;
        let (mut n, mut changed) = (0u32, 0u32);
        let mut y = c.y - half;
        while y < c.y + half {
            let mut x = c.x - half;
            while x < c.x + half {
                if let (Ok(p), Ok(q)) =
                    (a.get_color_at(x as u32, y as u32), b.get_color_at(x as u32, y as u32))
                {
                    n += 1;
                    if diff(p.to_linear(), q.to_linear()) > 0.08 {
                        changed += 1;
                    }
                }
                x += 2.0;
            }
            y += 2.0;
        }
        changed as f32 / n.max(1) as f32
    };
    let dissolved = changed_in_box(Vec3::new(SPRITE_X[0], 90.0, 0.0));
    let still = px(a, Vec3::new(SPRITE_X[2], 90.0, 0.0))
        .map_or(1.0, |p| diff(mean_color(a, p, 25.0 * scale), mean_color(b, p, 25.0 * scale)));

    // 4. Banner (dynamic 2D material from a file): the gradient's ends have the file's colors.
    let banner_err = [0.1f32, 0.9].iter().fold(0.0f32, |worst, t| {
        let at = Vec3::new(BANNER.x + (t - 0.5) * BANNER_SIZE.x, BANNER.y, 0.0);
        let Some(p) = px(a, at) else { return 1.0 };
        let want = BANNER_LEFT.lerp(BANNER_RIGHT, *t);
        worst.max(diff(mean_color(a, p, 6.0 * scale), LinearRgba::rgb(want.x, want.y, want.z)))
    });

    let ok = water_change > 0.004
        && tile_err < 0.03
        && one_tile_asset
        && dissolved > 0.2
        && still < 0.002
        && banner_err < 0.03;
    check.set(
        ok,
        format!(
            "water changes {water_change:.4} between captures; tiles: error {tile_err:.4} against \
             the #[instance] ({} material asset); sprite 0: {:.0}% of the box changed with the \
             dissolve; sprite 2 still: {still:.4}; dynamic banner from a file: error \
             {banner_err:.4} at the gradient's ends",
            tile_assets.len(),
            dissolved * 100.0
        ),
    );
}
