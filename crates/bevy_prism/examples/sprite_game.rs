//! 2D demo (Phase 5, feature `2d`): a minimal shoot 'em up on a `Camera2d`. The enemies are
//! sprites with `SpriteSurface` (`assets/sprites/enemy_skin.wesl`): they flash white when hit
//! and dissolve when they die. The sky is a time-animated `SurfaceMaterial2d` and the camera has
//! 2D post-processing (`PostProcessMaterial` with `core = "2d"`, no `reads`: scanlines).
//!
//! Check (`PRISM_EXIT_AFTER`): no shots (the script deals the damage), enemy 0 takes three
//! hits and dissolves in `DISSOLVE_FRAMES` frames: its pixels go to 0 and the neighbor's
//! remain; the hit turns it white; the sky changes between the captures; and the scanlines
//! appear with post-processing and disappear with `PostWeight(0)`.
//!
//!   cargo run -p bevy_prism --features 2d --example sprite_game
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --features 2d --example sprite_game   # PASS
use std::time::Duration;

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

/// Enemy skin: dissolve on death, flash when hit.
#[derive(SpriteSurface, Asset, TypePath, Clone)]
#[sprite(shader = "sprites/enemy_skin.wesl")]
struct EnemySkin {
    #[param(range = 0.0..=1.05)]
    dissolve: f32,
    #[param(range = 0.0..=1.0)]
    flash: f32,
    #[param]
    edge: LinearRgba,
    #[param]
    edge_width: f32,
    #[texture]
    noise: Handle<Image>,
}

/// Background sky (`assets/materials/sky2d.wesl`).
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone)]
#[material2d(shader = "materials/sky2d.wesl")]
struct Sky2d {
    #[param]
    top: LinearRgba,
    #[param]
    bottom: LinearRgba,
    #[param]
    speed: f32,
}

/// 2D post-processing: scanlines (`assets/post/crt.wesl`).
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/crt.wesl", stage = AfterTonemap, core = "2d")]
struct Crt {
    #[param]
    tint: LinearRgba,
    #[param]
    line_px: f32,
    #[param(range = 0.0..=1.0)]
    line_dark: f32,
}

/// World area that is always visible (units).
const VIEW: Vec2 = Vec2::new(1200.0, 640.0);
const ENEMY_SIZE: Vec2 = Vec2::new(120.0, 90.0);
const ENEMY_X: [f32; 5] = [-400.0, -200.0, 0.0, 200.0, 400.0];
const ENEMY_Y: f32 = 150.0;
const ENEMY_TINT: Color = Color::srgb(1.0, 0.25, 0.7);
const HP: u32 = 3;
/// Frames the dissolve takes under the script (`dissolve` from 0 to 1.05).
const DISSOLVE_FRAMES: u32 = 40;
/// Script: capture "a"; three hits on enemy 0 (the last one kills it); capture right after the
/// first hit ("flash"); capture "b" with the dissolve finished; without post-processing, capture
/// "plain".
const CAPTURE_A: u32 = 60;
const HITS: [u32; 3] = [70, 80, 90];
const CAPTURE_FLASH: u32 = 71;
const CAPTURE_B: u32 = HITS[2] + DISSOLVE_FRAMES + 10;
const POST_OFF: u32 = CAPTURE_B + 2;
const CAPTURE_PLAIN: u32 = CAPTURE_B + 12;

fn main() -> AppExit {
    let mut app = App::new();
    // Under the script, time advances 1/60 s per frame: the sky (`in.time`) changes the same amount
    // between the captures at 60 or 240 fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — sprite_game".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_sprite_surface::<EnemySkin>()
    .add_surface_material_2d::<Sky2d>()
    .add_post_process_material::<Crt>()
    .add_systems(Startup, setup)
    .add_systems(Update, (play, bullets, enemies, verify).chain())
    .run()
}

fn scripted() -> bool {
    std::env::var_os("PRISM_EXIT_AFTER").is_some()
}

#[derive(Component)]
struct Enemy {
    index: usize,
    hp: u32,
    /// Seconds (or frames, under the script) since death.
    dead_for: f32,
}

#[derive(Component)]
struct Player;

#[derive(Component)]
struct Bullet;

/// Integer hash → [0, 1).
fn hash(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

/// Periodic 64×64 value noise (2 octaves), tileable, linear.
fn noise_image() -> Image {
    const N: u32 = 64;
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
            let v = value(x as f32 / 8.0, y as f32 / 8.0, 8) * 0.67
                + value(x as f32 / 4.0, y as f32 / 4.0, 16) * 0.33;
            let b = (v * 255.0).clamp(0.0, 254.0) as u8;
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

/// White sprite drawn from an SDF (`sdf(p)` in texels, negative inside, `p` with y pointing
/// down), with the edge smoothed in alpha; `Sprite::color` tints it.
fn sdf_sprite(w: u32, h: u32, sdf: impl Fn(Vec2) -> f32) -> Image {
    let mut texels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let a = (0.5 - sdf(Vec2::new(x as f32 + 0.5, y as f32 + 0.5))).clamp(0.0, 1.0);
            texels.extend_from_slice(&[255, 255, 255, (a * 255.0).round() as u8]);
        }
    }
    let mut img = Image::new(
        Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::linear();
    img
}

fn circle(p: Vec2, c: Vec2, r: f32) -> f32 {
    (p - c).length() - r
}

/// Approximate distance to an ellipse (good near the edge, which is what the alpha uses).
fn ellipse(p: Vec2, c: Vec2, r: Vec2) -> f32 {
    (((p - c) / r).length() - 1.0) * r.min_element()
}

/// Smooth union (radius `k`).
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

/// Enemy (96×72): a one-eyed jellyfish — a domed bell with a lobed hem, a big eye with a pupil
/// in the middle and three wavy, tapering tentacles.
fn jelly(p: Vec2) -> f32 {
    let bell = ellipse(p, Vec2::new(48.0, 32.0), Vec2::new(38.0, 27.0)).max(p.y - 40.0);
    let hem = [18.0, 33.0, 48.0, 63.0, 78.0]
        .into_iter()
        .map(|x| circle(p, Vec2::new(x, 40.0), 7.5))
        .fold(f32::MAX, f32::min);
    let body = smin(bell, hem, 3.0);
    let eye = circle(p, Vec2::new(48.0, 27.0), 10.0);
    let pupil = circle(p, Vec2::new(50.0, 29.0), 4.5);
    let body = body.max(-eye).min(pupil);
    let tentacles = [(30.0, 0.0), (48.0, 2.1), (66.0, 4.2)]
        .into_iter()
        .map(|(x, phase)| {
            let t = ((p.y - 44.0) / 26.0).clamp(0.0, 1.0);
            let cx = x + 4.0 * t * (t * std::f32::consts::TAU * 1.2 + phase).sin();
            let width = 5.0 + (1.5 - 5.0) * t;
            ((p.x - cx).abs() - width).max(44.0 - p.y).max(p.y - 70.0)
        })
        .fold(f32::MAX, f32::min);
    smin(body, tentacles, 2.5)
}

/// Player (88×48): a crescent glider — an arched wing with downturned tips and an elongated pod
/// in the middle, with the cockpit window cut out.
fn glider(p: Vec2) -> f32 {
    let wing = circle(p, Vec2::new(44.0, 52.0), 40.0)
        .max(-circle(p, Vec2::new(44.0, 66.0), 40.0))
        .max(p.y - 46.0);
    let pod = ellipse(p, Vec2::new(44.0, 25.0), Vec2::new(9.0, 21.0));
    let cockpit = ellipse(p, Vec2::new(44.0, 20.0), Vec2::new(3.5, 6.0));
    smin(wing, pod, 4.0).max(-cockpit)
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut skins: ResMut<Assets<EnemySkin>>,
    mut sky: ResMut<Assets<Sky2d>>,
) {
    let noise = images.add(noise_image());
    let jelly_image = images.add(sdf_sprite(96, 72, jelly));
    commands.spawn((
        Camera2d,
        ExampleCaptureCamera,
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::AutoMin { min_width: VIEW.x, min_height: VIEW.y },
            ..OrthographicProjection::default_2d()
        }),
        Msaa::Off,
        Crt { tint: LinearRgba::rgb(1.0, 0.97, 0.92), line_px: 2.0, line_dark: 0.7 },
        PostWeight(1.0),
    ));
    commands.spawn((
        Mesh2d(meshes.add(Rectangle::new(2600.0, 900.0))),
        MeshMaterial2d(sky.add(Sky2d {
            top: LinearRgba::rgb(0.01, 0.03, 0.09),
            bottom: LinearRgba::rgb(0.04, 0.16, 0.2),
            speed: 1.0,
        })),
        Transform::from_xyz(0.0, 0.0, -10.0),
    ));
    // One material asset per enemy: each one's flash and dissolve animate separately (Bevy
    // still creates one material per sprite × material combination, `SpriteExt<M>`).
    for (index, x) in ENEMY_X.into_iter().enumerate() {
        let skin = skins.add(EnemySkin {
            dissolve: 0.0,
            flash: 0.0,
            edge: LinearRgba::rgb(4.0, 1.5, 0.3),
            edge_width: 0.08,
            noise: noise.clone(),
        });
        commands.spawn((
            Sprite {
                image: jelly_image.clone(),
                color: ENEMY_TINT,
                custom_size: Some(ENEMY_SIZE),
                ..default()
            },
            SpriteMaterial(skin),
            Transform::from_xyz(x, ENEMY_Y, 1.0),
            Enemy { index, hp: HP, dead_for: -1.0 },
        ));
    }
    commands.spawn((
        Sprite {
            image: images.add(sdf_sprite(88, 48, glider)),
            color: Color::srgb(0.3, 0.95, 0.5),
            custom_size: Some(Vec2::new(88.0, 48.0)),
            ..default()
        },
        Transform::from_xyz(0.0, -250.0, 2.0),
        Player,
    ));
}

/// The player moves back and forth and shoots (outside the script).
fn play(
    mut commands: Commands,
    time: Res<Time>,
    mut player: Single<&mut Transform, With<Player>>,
    mut cooldown: Local<f32>,
) {
    if scripted() {
        return;
    }
    player.translation.x = 460.0 * (time.elapsed_secs() * 0.7).sin();
    *cooldown -= time.delta_secs();
    if *cooldown <= 0.0 {
        *cooldown = 0.18;
        commands.spawn((
            Sprite::from_color(Color::srgb(1.0, 0.9, 0.3), Vec2::new(6.0, 18.0)),
            Transform::from_translation(player.translation + Vec3::Y * 24.0),
            Bullet,
        ));
    }
}

type Shots<'w, 's> =
    Query<'w, 's, (Entity, &'static mut Transform), (With<Bullet>, Without<Enemy>)>;

/// The shots rise and hit the live enemies (axis-aligned boxes).
fn bullets(
    mut commands: Commands,
    time: Res<Time>,
    mut shots: Shots,
    mut enemies: Query<(&mut Enemy, &Transform, &SpriteMaterial<EnemySkin>)>,
    mut skins: ResMut<Assets<EnemySkin>>,
) {
    for (e, mut t) in &mut shots {
        t.translation.y += 700.0 * time.delta_secs();
        if t.translation.y > VIEW.y {
            commands.entity(e).despawn();
            continue;
        }
        for (mut enemy, et, m) in &mut enemies {
            let d = (t.translation - et.translation).truncate().abs();
            if enemy.hp > 0 && d.x < ENEMY_SIZE.x * 0.5 && d.y < ENEMY_SIZE.y * 0.5 {
                hit(&mut enemy, m, &mut skins);
                commands.entity(e).despawn();
                break;
            }
        }
    }
}

/// A hit: full flash and one less hit point (on the last one, it starts dying).
fn hit(enemy: &mut Enemy, m: &SpriteMaterial<EnemySkin>, skins: &mut Assets<EnemySkin>) {
    enemy.hp = enemy.hp.saturating_sub(1);
    if enemy.hp == 0 {
        enemy.dead_for = 0.0;
    }
    if let Some(mut skin) = skins.get_mut(&m.0) {
        skin.flash = 1.0;
    }
}

/// The flash fades, the dead dissolve and (outside the script) respawn; the living bob.
fn enemies(
    time: Res<Time>,
    mut q: Query<(&mut Enemy, &mut Transform, &SpriteMaterial<EnemySkin>)>,
    mut skins: ResMut<Assets<EnemySkin>>,
    mut frame: Local<u32>,
) {
    *frame += 1;
    // Under the script, time is the frame (the captures don't depend on the fps).
    let (dt, dissolve_time) =
        if scripted() { (1.0, DISSOLVE_FRAMES as f32) } else { (time.delta_secs() * 60.0, 50.0) };
    for (mut enemy, mut t, m) in &mut q {
        if scripted() && enemy.index == 0 && HITS.contains(&*frame) {
            hit(&mut enemy, m, &mut skins);
            continue;
        }
        let Some(skin) = skins.get(&m.0) else { continue };
        let (flash, mut dissolve) = (skin.flash, skin.dissolve);
        let flash = (flash - 0.12 * dt).max(0.0);
        if enemy.dead_for >= 0.0 {
            enemy.dead_for += dt;
            dissolve = (enemy.dead_for / dissolve_time * 1.05).min(1.05);
            if !scripted() && enemy.dead_for > 150.0 {
                *enemy = Enemy { index: enemy.index, hp: HP, dead_for: -1.0 };
                dissolve = 0.0;
            }
        }
        if !scripted() {
            let s = time.elapsed_secs() * 1.3 + enemy.index as f32;
            t.translation.y = ENEMY_Y + 18.0 * s.sin();
        }
        if flash != skin.flash || dissolve != skin.dissolve {
            let mut skin = skins.get_mut(&m.0).expect("enemy material");
            skin.flash = flash;
            skin.dissolve = dissolve;
        }
    }
}

/// Enemy pixels (the magenta hue of `ENEMY_TINT`) in a box around `center`.
fn enemy_pixels(img: &Image, center: Vec2, half: Vec2, white: bool) -> u32 {
    let mut n = 0;
    for y in (center.y - half.y) as i32..(center.y + half.y) as i32 {
        for x in (center.x - half.x) as i32..(center.x + half.x) as i32 {
            let Ok(c) = img.get_color_at(x.max(0) as u32, y.max(0) as u32) else { continue };
            let s = c.to_srgba();
            let hit = if white {
                s.red.min(s.green).min(s.blue) > 0.6
            } else {
                s.red > 0.35 && s.red > 1.8 * s.green && s.blue > 1.3 * s.green
            };
            n += u32::from(hit);
        }
    }
    n
}

/// Mean luminance of the rows darkened by post-processing divided by that of the others (2 px
/// bands).
fn scanline_ratio(img: &Image) -> f32 {
    let (mut sum, mut count) = ([0.0f32; 2], [0u32; 2]);
    for y in 0..img.height() {
        let row = ((y / 2) % 2) as usize;
        for x in (0..img.width()).step_by(7) {
            if let Ok(c) = img.get_color_at(x, y) {
                let s = c.to_srgba();
                sum[row] += 0.2126 * s.red + 0.7152 * s.green + 0.0722 * s.blue;
                count[row] += 1;
            }
        }
    }
    (sum[1] / count[1].max(1) as f32) / (sum[0] / count[0].max(1) as f32).max(1e-6)
}

/// PASS: enemy 0 flashes on the hit, dissolves down to 0 pixels in `DISSOLVE_FRAMES` frames and the
/// neighbor stays whole; the sky changes between the captures; the 2D post-processing scanlines
/// appear with it and disappear without it.
#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    camera: Single<(&Camera, &GlobalTransform, &mut PostWeight), With<ExampleCaptureCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
    skins: Res<Assets<EnemySkin>>,
    mut frame: Local<u32>,
    mut done: Local<Option<(bool, String)>>,
) {
    if !scripted() {
        return;
    }
    *frame += 1;
    let (cam, gt, mut weight) = camera.into_inner();
    match *frame {
        CAPTURE_A => caps.request(&mut commands, "a"),
        CAPTURE_FLASH => caps.request(&mut commands, "flash"),
        CAPTURE_B => caps.request(&mut commands, "b"),
        POST_OFF => weight.0 = 0.0,
        CAPTURE_PLAIN => caps.request(&mut commands, "plain"),
        f if f == CAPTURE_PLAIN + 2 => weight.0 = 1.0,
        _ => {}
    }
    if let Some((ok, detail)) = &*done {
        check.set(*ok, detail.clone());
        return;
    }
    let (Some(a), Some(flash), Some(b), Some(plain)) =
        (caps.get("a"), caps.get("flash"), caps.get("b"), caps.get("plain"))
    else {
        check.set(false, "waiting for the captures");
        return;
    };
    let px = |p: Vec3| world_to_capture((cam, gt), &window, a, p);
    let (Some(e0), Some(e1), Some(bg)) = (
        px(Vec3::new(ENEMY_X[0], ENEMY_Y, 0.0)),
        px(Vec3::new(ENEMY_X[1], ENEMY_Y, 0.0)),
        px(Vec3::new(-450.0, -80.0, 0.0)),
    ) else {
        check.set(false, "camera");
        return;
    };
    let scale = (a.width() as f32 / VIEW.x).min(a.height() as f32 / VIEW.y);
    let half = ENEMY_SIZE * 0.5 * scale;
    let (before, after) = (enemy_pixels(a, e0, half, false), enemy_pixels(b, e0, half, false));
    let (n1a, n1b) = (enemy_pixels(a, e1, half, false), enemy_pixels(b, e1, half, false));
    let white = enemy_pixels(flash, e0, half, true);
    let d = |x: LinearRgba, y: LinearRgba| {
        (x.red - y.red).abs().max((x.green - y.green).abs()).max((x.blue - y.blue).abs())
    };
    let sky_change = d(mean_color(a, bg, 40.0 * scale), mean_color(b, bg, 40.0 * scale));
    let (lines_on, lines_off) = (scanline_ratio(b), scanline_ratio(plain));
    let ok = before > 1000
        && after == 0
        && n1b as f32 > n1a as f32 * 0.95
        && white as f32 > before as f32 * 0.3
        && sky_change > 0.01
        && lines_on < 0.85
        && lines_off > 0.95;
    let detail = format!(
        "enemy 0: {before} pixels → {after} in {DISSOLVE_FRAMES} frames of dissolve (neighbor \
         {n1a} → {n1b}); flash: {white} white pixels on the hit; sky changes {sky_change:.3}; 2D \
         post-processing: dark/bright lines {lines_on:.2} with it, {lines_off:.2} without; {} \
         EnemySkin materials",
        skins.len()
    );
    check.set(ok, detail.clone());
    *done = Some((ok, detail));
}
