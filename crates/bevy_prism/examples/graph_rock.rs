//! The acceptance demo of the shader graph (Phase 6, `docs/shader-graph-proposal.md` §4.5): the rock
//! of `rock.wesl`, written four ways and drawn side by side under one camera while a rain front
//! wets them all:
//!
//! 1. **code**: `Rock`, a typed material over the hand-written `materials/rock.wesl` (the reference);
//! 2. **graph, typed host (A)**: `RockHost`, the same Rust fields with
//!    `shader = "materials/rock_host.pgraph"` (the graph as WESL);
//! 3. **graph, owns the layout (B)**: `materials/rock_graph.pgraph` loaded as a
//!    `DynamicSurfaceMaterial`, with no Rust type (71 nodes and the `wet_grade` subgraph);
//! 4. **exported code (C)**: `RockExported`, over `materials/rock_exported.wesl`, which is
//!    "Convert to code" of the graph.
//!
//! The four groups are a 2 x 2 block (code and the typed host behind, the dynamic graph and the exported
//! code in front). Each group is a ground tile (the mesh UV, no normal map) and three rocks (moss, bare, small), so
//! every `@if` of `rock.wesl` is on screen, and each rock has its own `wetness` instance value.
//!
//! The check (`PRISM_EXIT_AFTER`) draws the whole scene with each family in turn, under three rain
//! fronts, and compares the captures with the code's pixel for pixel. **On Metal the graph is not
//! bit-identical** (see `tests/graph_rock.rs` and the deviations of the proposal): the documented
//! fallback, a few levels of 255 on a fraction of a percent of the pixels (the window has 4x MSAA
//! and a tone mapper, which turn the test's one level into two), is what it asserts, and the number
//! of pixels that differ is printed (`PASS` carries it). The controls differ (dry against soaked).
//!
//!   cargo run --release -p bevy_prism --example graph_rock
//!   PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example graph_rock   # prints PASS
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::CascadeShadowConfigBuilder;
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordPreset,
};
use bevy_prism::prelude::*;

#[path = "support/graph_rock.rs"]
mod graph_rock;
use graph_rock::*;

const TEX: u32 = 512;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/rock_textures.wesl")]
struct PaintRock {
    #[storage_texture(write, format = "rgba8unorm")]
    albedo: GpuTexture,
    #[storage_texture(write, format = "rgba8unorm")]
    normal: GpuTexture,
    #[storage_texture(write, format = "rgba8unorm")]
    moss: GpuTexture,
    #[storage(read_write, atomic)]
    probe: GpuBuffer<u32>,
}

/// An entity of a group: which one it belongs to and where it stands in it.
#[derive(Component)]
struct Member {
    group: usize,
    look: usize,
    x: f32,
}

#[derive(Resource)]
struct Scene {
    base: Handle<DynamicSurfaceMaterial>,
    textures: Textures,
    dynamic_ready: bool,
}

/// The rain: where the front is (`None` follows the clock, the check pins it).
#[derive(Resource, Default)]
struct Rain(Option<f32>);

const GROUPS: [Family; 4] = [Family::Code, Family::Graph, Family::Dynamic, Family::Exported];
const SPACING: f32 = 4.7;

fn scripted() -> bool {
    std::env::var_os("PRISM_EXIT_AFTER").is_some()
}

fn main() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — graph_rock".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ));
    // `.pgraph` as a shader, before the typed material that names one.
    add_materials(&mut app);
    app.add_kernel::<PaintRock>()
        .init_resource::<Rain>()
        .insert_resource(ClearColor(Color::srgb(0.55, 0.62, 0.68)))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.75, 0.82, 1.0),
            brightness: 500.0,
            ..default()
        })
        .insert_resource(record_preset())
        .add_systems(Startup, setup)
        .add_systems(Update, (finish_dynamic, rain, sync_wet, verify).chain())
        .run()
}

fn repeat_sampler(gpu: &mut GpuAssets, tex: &GpuTexture) {
    if let Some(mut img) = gpu.images().get_mut(&tex.0) {
        img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            ..default()
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut rocks: ResMut<Assets<Rock>>,
    mut graphs: ResMut<Assets<RockHost>>,
    mut exported: ResMut<Assets<RockExported>>,
) {
    // The textures are painted once by the kernel `rock` uses.
    let [albedo, normal, moss] =
        [0; 3].map(|_| gpu.storage_texture_2d((TEX, TEX), TextureFormat::Rgba8Unorm));
    for t in [&albedo, &normal, &moss] {
        repeat_sampler(&mut gpu, t);
    }
    let probe = gpu.buffer(vec![0u32]);
    commands.spawn((
        PaintRock {
            albedo: albedo.clone(),
            normal: normal.clone(),
            moss: moss.clone(),
            probe: probe.clone(),
        },
        Dispatch::per_pixel(&albedo),
        RunOnce,
    ));
    let textures = Textures { albedo: albedo.0, normal: normal.0, moss: moss.0 };
    let looks = make_looks(&mut rocks, &mut graphs, &mut exported, &textures);
    let m = make_meshes(&mut meshes);
    // The third group draws with the dynamic graph once it has loaded; until then, with the code.
    for (g, family) in GROUPS.into_iter().enumerate() {
        // A 2 x 2 block: code and the typed host behind, the dynamic graph and the exported code in
        // front.
        let origin =
            Vec3::new(((g % 2) as f32 - 0.5) * SPACING, 0.0, ((g / 2) as f32 - 0.5) * SPACING);
        let first = if family == Family::Dynamic { Family::Code } else { family };
        for (e, look, x) in spawn_group(&mut commands, origin, first, &m, &looks) {
            commands.entity(e).insert(Member { group: g, look, x });
        }
    }
    commands.insert_resource(looks);
    commands.insert_resource(Scene { base: server.load(DYNAMIC), textures, dynamic_ready: false });

    commands.spawn((
        DirectionalLight {
            illuminance: 20_000.0,
            color: Color::srgb(1.0, 0.88, 0.72),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-8.0, 6.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder {
            maximum_distance: 40.0,
            first_cascade_far_bound: 12.0,
            ..default()
        }
        .build(),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 5.7, 8.0).looking_at(Vec3::new(0.0, 0.0, 0.2), Vec3::Y),
    ));
}

/// Once the dynamic graph has loaded: one copy of it per look, and the third group draws with it.
fn finish_dynamic(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut scene: ResMut<Scene>,
    mut looks: ResMut<Looks>,
    mut mats: ResMut<Assets<DynamicSurfaceMaterial>>,
    members: Query<(Entity, &Member, &Wet)>,
) {
    if scene.dynamic_ready || !server.is_loaded_with_dependencies(&scene.base) {
        return;
    }
    looks.dynamic = derive_dynamic(&scene.base, &mut mats, &scene.textures);
    scene.dynamic_ready = true;
    if !scripted() {
        for (e, m, w) in &members {
            if GROUPS[m.group] == Family::Dynamic {
                assign(&mut commands, e, m.look, w.0, Family::Dynamic, &looks);
            }
        }
    }
}

/// The rain front sweeps through the groups (10 s): each rock gets wet when it passes and dries
/// slowly. The same in every group, so the four rocks of a kind are always as wet as each other.
fn rain(time: Res<Time>, rain: Res<Rain>, mut q: Query<(&Member, &mut Wet)>) {
    let front = rain.0.unwrap_or_else(|| (time.elapsed_secs() / 10.0).fract() * 14.0 - 7.0);
    for (m, mut wet) in &mut q {
        let w = if m.look == 2 { 0.15 } else { wetness_at(m.x, front) };
        if (wet.0 - w).abs() > 1e-4 {
            wet.0 = w;
        }
    }
}

// ---- the check ----

/// Rain fronts of the check (x in the group's frame): dry, half way, soaked.
const FRONTS: [f32; 3] = [-9.0, 0.3, 1.5];
/// Frames each look takes: assign, let the pipelines compile, write the instance values again,
/// capture.
const STEP: u32 = 40;
const START: u32 = 60;

#[derive(Default)]
struct Verify {
    frame: u32,
    result: Option<(bool, String)>,
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    mut rain: ResMut<Rain>,
    scene: Res<Scene>,
    looks: Res<Looks>,
    mut members: Query<(Entity, &Member, &mut Wet)>,
    mut s: Local<Verify>,
) {
    if !scripted() {
        return;
    }
    s.frame += 1;
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, "check in progress".to_string());
    if !scene.dynamic_ready {
        return;
    }
    // Step k: family k / 3 under front k % 3.
    let Some(k) = s.frame.checked_sub(START).map(|f| f / STEP).filter(|k| *k < 12) else {
        if s.frame >= START + 12 * STEP + 10 {
            let name = |f: Family, i: usize| format!("{f:?}{i}");
            let (mut worst, mut worst_frac) = (0u8, 0.0f32);
            let mut lines = Vec::new();
            for family in [Family::Graph, Family::Dynamic, Family::Exported] {
                let (mut bad, mut max) = (0usize, 0u8);
                for i in 0..3 {
                    let (Some(a), Some(b)) =
                        (caps.get(&name(Family::Code, i)), caps.get(&name(family, i)))
                    else {
                        s.result = Some((false, format!("capture {} is missing", name(family, i))));
                        return;
                    };
                    let (n, m, total) = compare(a, b);
                    bad += n;
                    max = max.max(m);
                    worst_frac = worst_frac.max(n as f32 / total.max(1) as f32);
                }
                worst = worst.max(max);
                lines.push(format!("{}: {bad} px differ, max {max}/255", family.name()));
            }
            let (dry, soaked) = (
                caps.get(&name(Family::Code, 0)).map(|i| i.data.clone()),
                caps.get(&name(Family::Code, 2)).map(|i| i.data.clone()),
            );
            let control = dry != soaked;
            let ok = worst <= 2 && worst_frac < 0.005 && control;
            s.result = Some((
                ok,
                format!(
                    "{} (3 captures each, under three rain fronts, 4x MSAA; Exact is not reached on \
                     Metal: at most {:.3} % of a capture differs, by two levels at most); the \
                     rain changes the picture: {control}",
                    lines.join("; "),
                    worst_frac * 100.0,
                ),
            ));
        }
        return;
    };
    let (family, front) = (Family::ALL[(k / 3) as usize], FRONTS[(k % 3) as usize]);
    match (s.frame - START) % STEP {
        0 => {
            rain.0 = Some(front);
            for (e, m, w) in &members {
                assign(&mut commands, e, m.look, w.0, family, &looks);
            }
        }
        // The instance values written again once the pipelines are in (see `tests/graph_rock.rs`).
        20 => {
            for (_, _, mut w) in &mut members {
                w.set_changed();
            }
        }
        30 => caps.request(&mut commands, format!("{family:?}{}", k % 3)),
        _ => {}
    }
}

/// `(pixels that differ, the largest channel difference, pixels)` between two captures.
fn compare(a: &Image, b: &Image) -> (usize, u8, usize) {
    let (Some(da), Some(db)) = (a.data.as_deref(), b.data.as_deref()) else {
        return (usize::MAX, u8::MAX, 0);
    };
    if da.len() != db.len() {
        return (usize::MAX, u8::MAX, 0);
    }
    let (mut bad, mut max) = (0, 0u8);
    for (p, q) in da.as_chunks::<4>().0.iter().zip(db.as_chunks::<4>().0) {
        let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
        if d > 0 {
            bad += 1;
            max = max.max(d);
        }
    }
    (bad, max, da.len() / 4)
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: one rain front, one loop.
fn record_preset() -> RecordPreset {
    RecordPreset::new(10.0).warmup(1.0).xfade(1.5).orbit(
        Vec3::new(0.0, 0.0, 0.2),
        9.8,
        5.7,
        0.0,
        10.0,
    )
}
