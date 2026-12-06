//! Renderers (VFX session V3): ribbon trails, stretched sparks, mesh debris, lit smoke and a second
//! camera, with original procedural art.
//!
//! - **Ribbons** (`assets/vfx/trail_wisp.wesl`): two comets fly Lissajous paths and each leaves a
//!   swirling ribbon behind (`ParticleRender::ribbon`, a layout with the `ribbon_id` and
//!   `ribbon_order` roles). The points are laid along the comet's path with `Spawn::per_meter`, so
//!   the strip is continuous at any speed; the width follows a curve and the color a gradient over
//!   the point's life. Both comets are instances of one type (one arena, one set of dispatches).
//! - **Stretched sparks** (`assets/vfx/trail_sparks.wesl` and a custom material,
//!   `assets/materials/vfx_streak.wesl`): a blast every 1.7 s throws sparks, each a streak along
//!   its velocity (`ParticleRender::stretched`). The material is an ordinary `SurfaceMaterial`
//!   whose `vertex()` calls the particle hook `stretched` and reads the particle's attributes.
//! - **Mesh debris** (`assets/vfx/trail_debris.wesl`): the same blast throws tumbling cubes, one
//!   mesh per particle (`ParticleRender::mesh`), turned by the layout's `axis` and `rotation`.
//! - **Lit smoke** (`assets/vfx/trail_plume.wesl`): a plume with `StdParticleMaterial`'s cheap
//!   lighting (an ambient term and the scene's one directional light, spherical normals), which is
//!   sorted back to front per camera. The light orbits the scene, so the shading follows it.
//! - **A second camera**: the monitor on the left shows what a second camera, rendering into a
//!   texture, sees from the side. Every particle type is drawn, sorted and culled per view.
//!
//! Look (prism-cdw.16): a violet night with stars and a moon, a dark glossy paved floor (`support/look.rs`), fog. The
//! ribbon check measures "lit" against the background around each point, not against black.
//!
//! Check (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step), by pixels and counters:
//! 1. **ribbons are continuous**: along each comet's recorded path (the ribbon's polyline) the
//!    capture is lit at every segment's midpoint, and not away from it;
//! 2. **stretched particles are elongated along their velocity**: around the blast, the bright
//!    pixels extend several times farther along the radial direction (the sparks' velocity) than
//!    across it;
//! 3. **lit particles respond to the light**: with the light on the right and then on the left of
//!    the plume, the plume's right-left brightness difference changes sign;
//! 4. **both cameras show particles**: the main view and the monitor's texture;
//! 5. the dispatches per frame of the unsorted types (sparks, debris) are at or near the target.
//!
//!   cargo run -p bevy_prism --example vfx_trails --release
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx_trails   # exits and prints PASS
use std::time::Duration;

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordPreset,
    fixed_step_under_check, world_to_capture,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::{Bounds, Spawn};
use bevy_prism::prelude::*;

#[path = "support/look.rs"]
mod look;

#[path = "support/vfx_support.rs"]
mod vfx_support;
use vfx_support::Streak;

static WISPS: EmitterType = EmitterType::new("wisps");
static SPARKS: EmitterType = EmitterType::new("sparks");
static DEBRIS: EmitterType = EmitterType::new("debris");
static PLUME: EmitterType = EmitterType::new("plume");

/// The ribbon's point: a standard particle with the two ribbon roles.
#[derive(ParticleLayout, Clone, Copy)]
struct WispPoint {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
    #[particle(color)]
    color: Vec4,
    /// The ribbon the point belongs to: unset, the simulation gives it the instance's row.
    #[particle(ribbon_id)]
    trail: u32,
    /// The point's place in its ribbon: the simulation counts the instance's spawns.
    #[particle(ribbon_order)]
    seq: u32,
}

/// A debris piece: the mesh renderer turns it to `axis` and spins it by `rotation`.
#[derive(ParticleLayout, Clone, Copy)]
struct DebrisPiece {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
    #[particle(color)]
    color: Vec4,
    #[particle(rotation)]
    rotation: f32,
    #[particle(axis)]
    axis: Vec3,
    /// Spin rate (rad/s): a custom attribute.
    spin: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = WispPoint, shader = "vfx/trail_wisp.wesl", capacity = 768)]
struct Wisp {
    #[param]
    life: f32,
    #[param]
    width: f32,
    #[param]
    swirl: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    fade: ParticleGradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/trail_sparks.wesl", capacity = 512)]
struct TrailSparks {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[gradient]
    heat: ParticleGradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = DebrisPiece, shader = "vfx/trail_debris.wesl", capacity = 64)]
struct Debris {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[gradient]
    tone: ParticleGradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/trail_plume.wesl", capacity = 1024)]
struct Plume {
    #[param]
    rise: f32,
    #[param]
    swirl: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    tone: ParticleGradient,
}

#[derive(Resource)]
struct Sets {
    blast: Handle<EmitterSet>,
}

/// A comet: its entity is moved along a path, its `VfxPlayer` (a child) leaves the ribbon.
#[derive(Component)]
struct Comet(usize);

#[derive(Component)]
struct Sun;

/// The texture the second camera renders into, and its capture (for the check).
#[derive(Resource)]
struct SideView {
    image: Handle<Image>,
    shot: Option<Image>,
}

const FRAME: f32 = 1.0 / 60.0;
const BLAST_AT: Vec3 = Vec3::new(-2.6, 3.4, 2.0);
const PLUME_AT: Vec3 = Vec3::new(5.2, 2.5, -0.6);

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/60 s per frame: the script runs the same at any fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — vfx_trails (ribbons, stretched, mesh, lit)".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(ClearColor(Color::srgb(0.015, 0.02, 0.04)))
    .init_resource::<Script>()
    .add_vfx_module::<Wisp>()
    .add_vfx_module::<TrailSparks>()
    .add_vfx_module::<Debris>()
    .add_vfx_module::<Plume>()
    .add_surface_material::<Streak>()
    .add_systems(Startup, (setup, scene))
    .add_surface_material::<look::SkyDome>()
    .add_surface_material::<look::Ground>()
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.5, 0.55, 0.95),
        brightness: 110.0,
        ..default()
    })
    .add_systems(Update, (drive, verify).chain())
    .add_systems(Update, look::sky_follow)
    .insert_resource(record_preset())
    .run()
}

/// Where comet `i` is at time `t`: Lissajous paths in the upper part of the view, away from the
/// ground so the ribbons are seen against the dark sky.
fn comet_at(i: usize, t: f32) -> Vec3 {
    let ph = if i == 0 { 0.0 } else { 2.1 };
    let (fx, fy) = if i == 0 { (0.55, 0.8) } else { (0.45, 0.7) };
    Vec3::new(
        7.5 * (fx * t + ph).sin(),
        5.6 + 1.7 * (fy * t + ph * 0.7).cos(),
        -1.5 + 2.5 * (0.3 * t + ph).sin(),
    )
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut wisps: ResMut<Assets<Wisp>>,
    mut sparks: ResMut<Assets<TrailSparks>>,
    mut debris: ResMut<Assets<Debris>>,
    mut plumes: ResMut<Assets<Plume>>,
    mut streaks: ResMut<Assets<Streak>>,
    mut std_mat: ResMut<Assets<StdParticleMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let mut define = |ty: &EmitterType, e: Emitter| {
        types.define(ty, e).expect("the modules are registered");
    };
    // The comets' ribbons: one type, one instance per comet (their tint is an instance parameter).
    // Additive, so a ribbon needs no depth order of its own.
    let ribbon_material = std_mat
        .add(StdParticleMaterial::default().with_blend(Blend::Additive).with_emissive_scale(1.5));
    let wisp = Wisp {
        life: 1.6,
        width: 0.34,
        swirl: 2.6,
        size_over_life: ParticleCurve::keys([(0.0, 0.25), (0.08, 1.0), (0.6, 0.55), (1.0, 0.0)])
            .smooth(),
        fade: ParticleGradient::keys([
            (0.0, LinearRgba::new(1.0, 1.0, 1.0, 0.0)),
            (0.06, LinearRgba::new(1.0, 1.0, 1.0, 1.0)),
            (0.55, LinearRgba::new(0.65, 0.65, 0.65, 0.55)),
            (1.0, LinearRgba::new(0.25, 0.25, 0.25, 0.0)),
        ]),
    };
    define(
        &WISPS,
        Emitter::new(wisps.add(wisp))
            .capacity(768)
            .budget(768 * 4)
            .spawn(Spawn::per_meter(28.0))
            .max_lifetime(1.6)
            .bounds(Bounds::radius(3.5))
            .render(ParticleRender::ribbon(ribbon_material))
            .with_stats(),
    );
    // The blast: sparks drawn as streaks, debris as meshes. Unsorted (additive, opaque).
    let streak = streaks.add(Streak {
        intensity: 2.6,
        stretch: Vec4::new(0.045, 0.0, 2.2, 0.0),
        instances: gpu.buffer_uninit(1),
        extras: gpu.buffer_uninit(1),
    });
    let heat = ParticleGradient::keys([
        (0.0, LinearRgba::new(2.2, 1.9, 1.3, 1.0)),
        (0.35, LinearRgba::new(1.6, 0.75, 0.22, 1.0)),
        (1.0, LinearRgba::new(0.5, 0.08, 0.02, 0.0)),
    ]);
    define(
        &SPARKS,
        Emitter::new(sparks.add(TrailSparks { speed: 12.0, gravity: 9.0, heat }))
            .capacity(256)
            .budget(256 * 6)
            .spawn(Spawn::burst(170))
            .max_lifetime(1.1)
            .render(ParticleRender::stretched(streak, Stretch::default()))
            .with_stats(),
    );
    let debris_material =
        std_mat.add(StdParticleMaterial::default().with_lighting(ParticleLighting::Lit {
            ambient: LinearRgba::gray(0.2),
            light: 1.2,
            wrap: 0.15,
            normal: ParticleNormal::Quad,
        }));
    let cube = meshes.add(Cuboid::new(1.0, 0.6, 0.4));
    define(
        &DEBRIS,
        Emitter::new(debris.add(Debris {
            speed: 7.0,
            gravity: 12.0,
            tone: ParticleGradient::keys([
                (0.0, LinearRgba::new(0.8, 0.45, 0.2, 1.0)),
                (0.5, LinearRgba::new(0.55, 0.55, 0.6, 1.0)),
                (1.0, LinearRgba::new(0.9, 0.8, 0.5, 1.0)),
            ]),
        }))
        .capacity(64)
        .budget(64 * 4)
        .spawn(Spawn::burst(16))
        .max_lifetime(3.3)
        .render(ParticleRender::mesh(cube, debris_material))
        .with_stats(),
    );
    // The plume: lit, alpha blended, so sorted back to front (in each camera).
    let smoke_material = std_mat.add(
        StdParticleMaterial::default().with_soft_fade(0.6).with_lighting(ParticleLighting::Lit {
            ambient: LinearRgba::gray(0.16),
            light: 1.25,
            wrap: 0.3,
            normal: ParticleNormal::Spherical,
        }),
    );
    let plume = Plume {
        rise: 1.5,
        swirl: 1.6,
        size_over_life: ParticleCurve::keys([(0.0, 0.7), (0.3, 1.4), (1.0, 2.6)]).smooth(),
        tone: ParticleGradient::keys([
            (0.0, LinearRgba::new(0.9, 0.88, 0.85, 0.0)),
            (0.12, LinearRgba::new(0.8, 0.8, 0.82, 0.75)),
            (1.0, LinearRgba::new(0.6, 0.62, 0.68, 0.0)),
        ]),
    };
    define(
        &PLUME,
        Emitter::new(plumes.add(plume))
            .capacity(1024)
            .budget(1024)
            .spawn(Spawn::rate(26.0))
            .max_lifetime(4.8)
            .bounds(Bounds::radius(4.0))
            .render(ParticleRender::billboard(smoke_material))
            .sort(ParticleSort::BackToFront)
            .with_stats(),
    );
    commands.insert_resource(Sets {
        blast: sets
            .add(EmitterSet::new().emitter_of("sparks", SPARKS).emitter_of("debris", DEBRIS)),
    });
    commands.spawn((
        VfxPlayer::new(sets.add(EmitterSet::single_of(PLUME))),
        Transform::from_translation(PLUME_AT),
    ));
}

/// Ground, a pillar, the monitor with its camera, the sun and the main camera.
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut grounds: ResMut<Assets<look::Ground>>,
    mut skies: ResMut<Assets<look::SkyDome>>,
) {
    let matte =
        |c: Color| StandardMaterial { base_color: c, perceptual_roughness: 0.8, ..default() };
    // The look: a violet night with stars and a moon, and a dark glossy floor the comets shine in.
    look::spawn_sky(
        &mut commands,
        &mut meshes,
        &mut skies,
        look::SkyDome::backdrop(
            LinearRgba::rgb(0.045, 0.03, 0.09),
            LinearRgba::rgb(0.002, 0.003, 0.016),
            LinearRgba::rgb(0.35, 0.3, 0.8),
            Vec3::new(-0.45, 0.35, -0.82),
            1.0,
            0.3,
        ),
    );
    look::spawn_ground(
        &mut commands,
        &mut meshes,
        &mut grounds,
        look::Ground::paving(
            LinearRgba::rgb(0.016, 0.018, 0.03),
            LinearRgba::rgb(0.03, 0.03, 0.05),
            0.3,
            0.7,
        ),
        200.0,
    );
    // The chimney the plume rises from, and two blocks the blast sits between.
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(0.4, 2.5))),
        MeshMaterial3d(mats.add(matte(Color::srgb(0.2, 0.18, 0.18)))),
        Transform::from_xyz(PLUME_AT.x, 1.25, PLUME_AT.z),
    ));
    let block = meshes.add(Cuboid::new(1.3, 2.2, 1.3));
    for (x, z) in [(-5.2, 0.6), (-0.2, 1.4)] {
        commands.spawn((
            Mesh3d(block.clone()),
            MeshMaterial3d(mats.add(matte(Color::srgb(0.16, 0.19, 0.24)))),
            Transform::from_xyz(x, 1.1, z),
        ));
    }
    // The comets' heads: small glowing spheres that each carry a ribbon.
    let head = meshes.add(Sphere::new(0.16));
    for (i, tint) in [LinearRgba::new(0.35, 0.85, 1.4, 1.0), LinearRgba::new(1.4, 0.55, 0.9, 1.0)]
        .into_iter()
        .enumerate()
    {
        let material = mats.add(StandardMaterial {
            base_color: Color::BLACK,
            emissive: tint * 6.0,
            ..default()
        });
        commands
            .spawn((
                Mesh3d(head.clone()),
                MeshMaterial3d(material),
                Transform::from_translation(comet_at(i, 0.0)),
                Comet(i),
            ))
            .with_children(|c| {
                c.spawn((
                    VfxPlayer::new(sets.add(EmitterSet::single_of(WISPS))).looping().with_params([
                        tint.to_vec4(),
                        Vec4::ZERO,
                        Vec4::ZERO,
                        Vec4::ZERO,
                    ]),
                    Transform::default(),
                ));
            });
    }
    commands.spawn((
        DirectionalLight { illuminance: 2500.0, color: Color::srgb(0.75, 0.8, 1.0), ..default() },
        Transform::from_xyz(4.0, 6.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
        Sun,
    ));
    // The second camera renders into a texture; a monitor on the left shows it.
    let (w, h) = (640u32, 360u32);
    let side = images.add(Image::new_target_texture(
        w,
        h,
        bevy_prism::gpu::TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.insert_resource(SideView { image: side.clone(), shot: None });
    commands.spawn((
        Camera3d::default(),
        Camera {
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.02, 0.025, 0.05)),
            ..default()
        },
        RenderTarget::Image(side.clone().into()),
        Transform::from_xyz(-9.0, 2.2, 11.0).looking_at(Vec3::new(1.0, 4.2, 0.0), Vec3::Y),
        Msaa::Off,
        Name::new("side camera"),
    ));
    let screen = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        base_color_texture: Some(side.clone()),
        unlit: true,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(Rectangle::new(4.8, 2.7))),
        MeshMaterial3d(screen),
        Transform::from_xyz(-8.3, 7.4, -3.0),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 4.6, 17.0).looking_at(Vec3::new(0.0, 4.4, 0.0), Vec3::Y),
        Msaa::Off,
        DistanceFog {
            color: Color::srgb(0.1, 0.09, 0.2),
            falloff: FogFalloff::Exponential { density: 0.012 },
            ..default()
        },
    ));
}

/// The script's state: which frame it is, the comets' recorded paths, the captures taken.
#[derive(Resource, Default)]
struct Script {
    frame: u32,
    /// The comets' positions at each frame (the ribbon's polyline).
    path: [Vec<Vec3>; 2],
    /// Frames at which each capture was requested.
    asked: Vec<(&'static str, u32)>,
    /// The blast's frame (its sparks' age is known from it).
    blast: Option<u32>,
    /// Measured numbers, for the verdict.
    /// Path midpoints lit, checked, and points beside the path that are lit.
    ribbon: Option<(u32, u32, u32)>,
    stretch: Option<(f32, f32, usize)>,
    light: Option<(f32, f32)>,
    main_lit: Option<u32>,
    side_lit: Option<u32>,
    dispatches: Option<(u32, u32, u32, u32)>,
}

/// Where the sun is at frame `f`: it orbits the scene once every 3 s, from the right of the
/// plume (frame 70) to the left (frame 160).
fn sun_angle(f: u32) -> f32 {
    2.094 * (f as f32 * FRAME - 70.0 * FRAME)
}

const BLAST_FRAME: u32 = 40;
const BLAST_PERIOD: f32 = 1.7;

#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    time: Res<Time>,
    sets: Res<Sets>,
    mut script: ResMut<Script>,
    mut comets: Query<(&mut Transform, &Comet), Without<Sun>>,
    mut sun: Single<&mut Transform, With<Sun>>,
    mut caps: ResMut<ExampleCaptures>,
    side: Res<SideView>,
) {
    script.frame += 1;
    let f = script.frame;
    let t = time.elapsed_secs();
    for (mut tr, c) in &mut comets {
        tr.translation = comet_at(c.0, t);
        let p = tr.translation;
        script.path[c.0].push(p);
    }
    // The sun orbits: from the right of the scene at frame 70 to the left at frame 160.
    let a = sun_angle(f);
    **sun = Transform::from_translation(Vec3::new(a.cos() * 9.0, 4.5, a.sin() * 9.0 + 2.0))
        .looking_at(PLUME_AT, Vec3::Y);
    // A blast at frame 40 and every 1.7 s after it (the check reads the first one).
    let period = (BLAST_PERIOD / FRAME).round() as u32;
    if f >= BLAST_FRAME && (f - BLAST_FRAME).is_multiple_of(period) {
        commands.play_vfx(sets.blast.clone(), Transform::from_translation(BLAST_AT));
        if script.blast.is_none() {
            script.blast = Some(f);
        }
    }
    // Captures for the check: the ribbons and the light at frame 70, the sparks 9 frames into the
    // blast, the light again at frame 160.
    for (name, at) in [("light_right", 70), ("sparks", BLAST_FRAME + 9), ("light_left", 160)] {
        if f == at {
            caps.request(&mut commands, name);
            script.asked.push((name, f));
        }
    }
    if f == 75 {
        let handle = side.image.clone();
        commands.spawn(Screenshot::image(handle)).observe(
            |ev: On<ScreenshotCaptured>, mut side: ResMut<SideView>| {
                side.shot = Some(ev.image.clone());
            },
        );
    }
}

fn luma(image: &Image, x: i32, y: i32) -> f32 {
    if x < 0 || y < 0 || x >= image.width() as i32 || y >= image.height() as i32 {
        return 0.0;
    }
    let c = image.get_color_at(x as u32, y as u32).map(|c| c.to_linear()).unwrap_or_default();
    0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue
}

/// The brightness of the background around `p`: the median of 16 samples on a ring of 30 px (a strip a
/// few pixels wide falls on few of them). The scene has a sky and a floor of its own now, so "lit"
/// means "brighter than what is around it", not "brighter than black".
fn background(image: &Image, p: Vec2) -> f32 {
    let mut v: Vec<f32> = (0..16)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 16.0;
            luma(image, p.x as i32 + (30.0 * a.cos()) as i32, p.y as i32 + (30.0 * a.sin()) as i32)
        })
        .collect();
    v.sort_by(f32::total_cmp);
    v[8]
}

/// The brightest pixel within `r` pixels of `p`.
fn peak(image: &Image, p: Vec2, r: i32) -> f32 {
    let mut m = 0.0f32;
    for dy in -r..=r {
        for dx in -r..=r {
            m = m.max(luma(image, p.x as i32 + dx, p.y as i32 + dy));
        }
    }
    m
}

#[allow(clippy::too_many_arguments)]
fn verify(
    diag: Res<ParticleDiagnostics>,
    graph: Res<PrismGraph>,
    caps: Res<ExampleCaptures>,
    side: Res<SideView>,
    mut script: ResMut<Script>,
    cam: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    mut check: ResMut<ExampleCheck>,
) {
    let project = |image: &Image, p: Vec3| world_to_capture((cam.0, cam.1), &window, image, p);
    // 1. Ribbons: along each comet's recorded path the strip is lit; away from it, it is not.
    if script.ribbon.is_none()
        && let Some(img) = caps.get("light_right")
    {
        let at = script.asked.iter().find(|a| a.0 == "light_right").map_or(70, |a| a.1) as usize;
        let (mut lit, mut checked, mut off) = (0u32, 0u32, 0u32);
        for path in &script.path {
            // Segments of the polyline 6 to 34 frames old: the strip there is wide and bright.
            for age in 6..34usize {
                let (Some(a), Some(b)) = (path.get(at - age - 1), path.get(at - age)) else {
                    continue;
                };
                let mid = (*a + *b) * 0.5;
                let Some(px) = project(img, mid) else { continue };
                checked += 1;
                lit += u32::from(peak(img, px, 2) > background(img, px) + 0.03);
                // Control: a point 1.7 m above or below the path is not on the strip.
                for dy in [-1.7, 1.7] {
                    if let Some(away) = project(img, mid + Vec3::new(0.0, dy, 0.0)) {
                        off += u32::from(peak(img, away, 1) > background(img, away) + 0.03);
                    }
                }
            }
        }
        script.ribbon = Some((lit, checked, off));
    }
    // 2. Stretched sparks: the bright pixels around the blast reach farther along the radial
    // direction (their velocity) than across it.
    if script.stretch.is_none()
        && let Some(img) = caps.get("sparks")
        && let Some(center) = project(img, BLAST_AT)
    {
        script.stretch = Some(radial_anisotropy(img, center));
    }
    // 3. Lit smoke: the plume's right-left brightness difference changes sign with the light.
    if script.light.is_none()
        && let (Some(a), Some(b)) = (caps.get("light_right"), caps.get("light_left"))
        && let Some(c) = project(a, PLUME_AT + Vec3::new(0.0, 2.2, 0.0))
    {
        let asym = |img: &Image| {
            let (mut l, mut r) = (0.0, 0.0);
            for y in -60..=60 {
                for x in 4..=44 {
                    l += luma(img, c.x as i32 - x, c.y as i32 + y);
                    r += luma(img, c.x as i32 + x, c.y as i32 + y);
                }
            }
            (r - l) / (r + l).max(1e-3)
        };
        script.light = Some((asym(a), asym(b)));
    }
    // 4. Both cameras show particles.
    if script.main_lit.is_none()
        && let Some(img) = caps.get("sparks")
    {
        script.main_lit = Some(count_bright(img, 0.35));
    }
    if script.side_lit.is_none()
        && let Some(img) = &side.shot
    {
        script.side_lit = Some(count_bright(img, 0.12));
    }
    // 5. Dispatches per frame, of the unsorted types, the sorted plume and the ribbons.
    if script.frame == 150 {
        let d = |n: &str| diag.get(n).map_or(0, |t| t.dispatches);
        script.dispatches = Some((d("sparks"), d("debris"), d("plume"), d("wisps")));
    }
    if script.frame < 165 {
        return;
    }
    let ribbon_ok = script
        .ribbon
        .is_some_and(|(lit, n, off)| n >= 40 && lit * 100 >= n * 96 && off * 100 < n * 2 * 30);
    let stretch_ok =
        script.stretch.is_some_and(|(radial, across, n)| n >= 40 && radial > 3.0 * across);
    // The difference between the two captures: the background's own gradient (the sky's glow is on one
    // side) is the same in both and cancels, what is left is the light's effect, which must flip sign.
    let light_ok = script.light.is_some_and(|(a, b)| a - b > 0.1 && a > b);
    let cameras_ok =
        script.main_lit.is_some_and(|n| n > 200) && script.side_lit.is_some_and(|n| n > 200);
    let dispatch_ok =
        script.dispatches.is_some_and(|(s, d, p, w)| s <= 6 && d <= 6 && p > 0 && w > 0);
    check.set(
        ribbon_ok && stretch_ok && light_ok && cameras_ok && dispatch_ok && !graph.has_errors(),
        format!(
            "ribbon midpoints lit / checked, control points beside the strip that are lit (of twice as many): {:?}; sparks' reach along their \
             velocity vs across it (px, px, bright pixels): {:?}; plume right-left asymmetry with the \
             light on the right, then on the left: {:?}; bright pixels: main {:?}, side camera {:?}; \
             dispatches per frame sparks/debris (unsorted) plume (sorted) wisps (ribbons): {:?}",
            script.ribbon, script.stretch, script.light, script.main_lit, script.side_lit,
            script.dispatches
        ),
    );
}

fn count_bright(img: &Image, threshold: f32) -> u32 {
    let mut n = 0;
    for y in (0..img.height() as i32).step_by(2) {
        for x in (0..img.width() as i32).step_by(2) {
            n += u32::from(luma(img, x, y) > threshold);
        }
    }
    n
}

/// For the bright pixels of an annulus around `center`: the mean run length of bright pixels along
/// the radial direction, and across it, and how many were measured. A billboard disc is about
/// as long as it is wide; a stretched spark is several times longer along its velocity, which is
/// radial for a blast.
fn radial_anisotropy(img: &Image, center: Vec2) -> (f32, f32, usize) {
    let threshold = 0.25;
    let run = |from: Vec2, dir: Vec2| {
        let mut n = 0.0;
        for sign in [1.0f32, -1.0] {
            let mut k = 0.0;
            while k < 40.0 {
                let p = from + dir * sign * (k + 1.0);
                if luma(img, p.x as i32, p.y as i32) <= threshold {
                    break;
                }
                k += 1.0;
            }
            n += k;
        }
        n + 1.0
    };
    let (mut radial, mut across, mut n) = (0.0f32, 0.0f32, 0usize);
    for y in (-80..=80).step_by(2) {
        for x in (-80..=80).step_by(2) {
            let d = Vec2::new(x as f32, y as f32);
            let r = d.length();
            if !(14.0..80.0).contains(&r) {
                continue;
            }
            let p = center + d;
            if luma(img, p.x as i32, p.y as i32) <= threshold {
                continue;
            }
            let dir = d / r;
            radial += run(p, dir);
            across += run(p, Vec2::new(-dir.y, dir.x));
            n += 1;
        }
    }
    if n == 0 {
        return (0.0, 0.0, 0);
    }
    (radial / n as f32, across / n as f32, n)
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: the loop, the warm-up and the
/// camera path. It does nothing outside recording.
fn record_preset() -> RecordPreset {
    RecordPreset::new(8.0).warmup(3.0).xfade(1.5).bloom(0.22).orbit(
        Vec3::new(0.0, 4.4, 0.0),
        17.0,
        0.2,
        0.0,
        12.0,
    )
}
