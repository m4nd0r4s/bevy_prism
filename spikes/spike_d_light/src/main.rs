//! Spike D — `light()` por luz do utilizador, opção (a): o template gerado re-implementa o
//! loop de luzes directas do `apply_pbr_lighting` com funções públicas do bevy_pbr 0.20.
//!
//! Uso (a partir de `spikes/`):
//!   cargo run -p spike_d_light -- <modo>
//! modos:
//!   check (default): light() = BRDF do StandardMaterial via `bevy_prism::light_std::standard`.
//!                    Compara pixel a pixel contra o StandardMaterial (valida loop, clustering,
//!                    sombras, ambiente, exposição). `control` = mesmo light() a ignorar a sombra.
//!   toon:            light() toon (bandas + highlight duro + rim); só gera o screenshot.
//!
//! Reutiliza `bevy_prism::{surface, compat}` e os params do spike C (include_str!).

use bevy::{
    asset::{uuid_handle, RenderAssetUsages},
    camera::RenderTarget,
    pbr::StandardMaterialFlags,
    prelude::*,
    render::{
        render_resource::{AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat},
        view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured},
    },
    shader::ShaderRef,
    window::WindowResolution,
};
use std::collections::BTreeMap;

const FRAGMENT: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f00d001");
const LIB_SURFACE: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f00d002");
const LIB_COMPAT: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f00d003");
const LIB_LIGHT: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f00d004");
const LIB_LIGHT_STD: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f00d005");
const GEN_PARAMS: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f00d006");

fn register_generated_shaders(app: &mut App) {
    let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
    let mut put = |h: &Handle<Shader>, src: &'static str, path: &str| {
        let _ = shaders.insert(h.id(), Shader::from_wesl(src, path));
    };
    put(&LIB_SURFACE, include_str!("../../spike_c_surface/src/gen/surface.wesl"), "embedded://bevy_prism/surface.wesl");
    put(&LIB_COMPAT, include_str!("../../spike_c_surface/src/gen/compat.wesl"), "embedded://bevy_prism/compat.wesl");
    put(&LIB_LIGHT, include_str!("gen/light.wesl"), "embedded://bevy_prism/light.wesl");
    put(&LIB_LIGHT_STD, include_str!("gen/light_std.wesl"), "embedded://bevy_prism/light_std.wesl");
    put(&GEN_PARAMS, include_str!("../../spike_c_surface/src/gen/ref_mat_params.wesl"), "embedded://prism_generated/ref_mat.wesl");
    put(&FRAGMENT, include_str!("gen/toon_fragment.wesl"), "prism_gen/toon_fragment.wesl");
}

#[derive(Resource)]
struct UserModule(#[allow(dead_code)] Handle<Shader>);

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct RefMatParams {
    base_color: Vec4,
    emissive: Vec4,
    metallic: f32,
    roughness: f32,
    reflectance: f32,
    alpha_cutoff: f32,
    flags: u32,
    mode: u32,
}

impl RefMatParams {
    fn from_standard(m: &StandardMaterial, mode: u32) -> Self {
        // Só opaco neste spike.
        let mut flags = StandardMaterialFlags::ALPHA_MODE_OPAQUE;
        if m.fog_enabled {
            flags |= StandardMaterialFlags::FOG_ENABLED;
        }
        let mut emissive = m.emissive.to_vec4();
        emissive.w = m.emissive_exposure_weight;
        Self {
            base_color: LinearRgba::from(m.base_color).to_vec4(),
            emissive,
            metallic: m.metallic,
            roughness: m.perceptual_roughness,
            reflectance: m.reflectance,
            alpha_cutoff: 0.5,
            flags: flags.bits(),
            mode,
        }
    }
}

/// Material com o template gerado. Vertex/prepass/shadow: os defaults do Bevy (opaco).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct LightMat {
    #[uniform(0)]
    params: RefMatParams,
}

impl Material for LightMat {
    fn fragment_shader() -> ShaderRef {
        FRAGMENT.into()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Check,
    Toon,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Variant {
    Std,
    Custom,
    Control,
    Toon,
}

#[derive(Resource)]
struct Run {
    mode: Mode,
    variants: Vec<Variant>,
    phase: usize,
    phase_start: f32,
    shot_requested: bool,
    done_at: Option<f32>,
}

#[derive(Resource, Default)]
struct Shots(BTreeMap<String, Image>);

#[derive(Component)]
struct Subject;

#[derive(Resource)]
struct SceneAssets {
    target: Handle<Image>,
    sphere: Handle<Mesh>,
    torus: Handle<Mesh>,
}

fn img_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/spikes/img")
}

fn main() {
    let mode = match std::env::args().nth(1).as_deref() {
        None | Some("check") => Mode::Check,
        Some("toon") => Mode::Toon,
        Some(other) => panic!("modo desconhecido: {other}"),
    };
    let variants = match mode {
        Mode::Check => vec![Variant::Std, Variant::Custom, Variant::Control],
        Mode::Toon => vec![Variant::Toon],
    };
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: format!("spike_d_light {mode:?}"),
                resolution: WindowResolution::new(320, 200),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(MaterialPlugin::<LightMat>::default())
        .init_resource::<Shots>()
        .insert_resource(Run {
            mode,
            variants,
            phase: 0,
            phase_start: 0.0,
            shot_requested: false,
            done_at: None,
        })
        .add_systems(Startup, setup)
        .add_systems(Update, drive);
    register_generated_shaders(&mut app);
    app.run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut std_mats: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(UserModule(asset_server.load("materials/toon.wesl")));

    let target = images.add(Image::new_target_texture(640, 400, TextureFormat::Rgba8UnormSrgb, None));
    commands.insert_resource(SceneAssets {
        target: target.clone(),
        sphere: meshes.add(Sphere::new(0.6).mesh().uv(64, 40)),
        torus: meshes.add(Torus::new(0.25, 0.55).mesh().major_resolution(64).minor_resolution(32)),
    });

    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(12.0, 12.0))),
        MeshMaterial3d(std_mats.add(StandardMaterial {
            base_color: Color::srgb(0.75, 0.75, 0.72),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(5.0, 1.2, 0.3))),
        MeshMaterial3d(std_mats.add(StandardMaterial {
            base_color: Color::srgb(0.2, 0.5, 0.3),
            ..default()
        })),
        Transform::from_xyz(0.0, 0.6, -1.6),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 6000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(3.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        PointLight {
            intensity: 600_000.0,
            color: Color::srgb(1.0, 0.75, 0.5),
            range: 20.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-2.5, 2.5, 1.5),
    ));
    commands.spawn((
        Camera3d::default(),
        RenderTarget::Image(target.into()),
        Msaa::Off,
        Projection::Perspective(PerspectiveProjection { fov: 0.7, ..default() }),
        Transform::from_xyz(0.0, 2.6, 6.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y),
    ));
}

fn subject_defs() -> Vec<(Vec3, bool, StandardMaterial)> {
    vec![
        (
            Vec3::new(-1.5, 0.6, 0.0),
            false,
            StandardMaterial {
                base_color: Color::srgb(0.8, 0.1, 0.08),
                perceptual_roughness: 0.5,
                ..default()
            },
        ),
        (
            Vec3::new(0.0, 0.6, 0.6),
            false,
            StandardMaterial {
                base_color: Color::srgb(1.0, 0.78, 0.34),
                perceptual_roughness: 0.3,
                metallic: 1.0,
                ..default()
            },
        ),
        (
            Vec3::new(1.5, 0.6, 0.0),
            true,
            StandardMaterial {
                base_color: Color::srgb(0.1, 0.25, 0.85),
                perceptual_roughness: 0.8,
                reflectance: 0.3,
                emissive: LinearRgba::rgb(0.0, 0.05, 0.2),
                ..default()
            },
        ),
    ]
}

fn spawn_variant(
    commands: &mut Commands,
    variant: Variant,
    sa: &SceneAssets,
    std_mats: &mut Assets<StandardMaterial>,
    light_mats: &mut Assets<LightMat>,
) {
    for (pos, is_torus, m) in subject_defs() {
        let mesh = if is_torus { sa.torus.clone() } else { sa.sphere.clone() };
        let tf = Transform::from_translation(pos)
            .with_rotation(Quat::from_rotation_x(if is_torus { 1.1 } else { 0.0 }));
        let mode = match variant {
            Variant::Custom | Variant::Std => 0,
            Variant::Control => 1,
            Variant::Toon => 2,
        };
        if variant == Variant::Std {
            commands.spawn((Subject, Mesh3d(mesh), MeshMaterial3d(std_mats.add(m)), tf));
        } else {
            let params = RefMatParams::from_standard(&m, mode);
            commands.spawn((Subject, Mesh3d(mesh), MeshMaterial3d(light_mats.add(LightMat { params })), tf));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    time: Res<Time>,
    mut run: ResMut<Run>,
    sa: Res<SceneAssets>,
    shots: Res<Shots>,
    subjects: Query<Entity, With<Subject>>,
    mut std_mats: ResMut<Assets<StandardMaterial>>,
    mut light_mats: ResMut<Assets<LightMat>>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    if let Some(t) = run.done_at {
        if now > t + 0.5 {
            exit.write(AppExit::Success);
        }
        return;
    }
    let mode = run.mode;
    let phase = run.phase;
    let Some(&variant) = run.variants.get(phase) else {
        if shots.0.len() == run.variants.len() {
            if mode == Mode::Check {
                report(&shots);
            } else {
                println!("\n=== spike_d_light modo=Toon: docs/spikes/img/spike_d_toon.png ===");
            }
            run.done_at = Some(now);
        } else if now - run.phase_start > 10.0 {
            panic!("screenshots em falta");
        }
        return;
    };
    let label = format!("{variant:?}").to_lowercase();
    if run.phase_start == 0.0 || (run.shot_requested && shots.0.contains_key(&label)) {
        if run.phase_start != 0.0 {
            run.phase += 1;
            run.shot_requested = false;
            if run.phase >= run.variants.len() {
                run.phase_start = now;
                return;
            }
        }
        for e in &subjects {
            commands.entity(e).despawn();
        }
        let v = run.variants[run.phase];
        spawn_variant(&mut commands, v, &sa, &mut std_mats, &mut light_mats);
        run.phase_start = now.max(0.001);
        return;
    }
    let wait = if phase == 0 { 6.0 } else { 4.0 };
    if !run.shot_requested && now - run.phase_start > wait {
        run.shot_requested = true;
        let path = img_dir().join(format!("spike_d_{label}.png"));
        let label2 = label.clone();
        commands
            .spawn(Screenshot::image(sa.target.clone()))
            .observe(save_to_disk(path))
            .observe(move |ev: On<ScreenshotCaptured>, mut shots: ResMut<Shots>| {
                shots.0.insert(label2.clone(), ev.image.clone());
            });
    }
}

fn rgba8(img: &Image) -> (u32, u32, Vec<u8>) {
    let rgba = img.clone().try_into_dynamic().expect("screenshot -> dynamic image").to_rgba8();
    (rgba.width(), rgba.height(), rgba.into_raw())
}

fn report(shots: &Shots) {
    let (w, h, r) = rgba8(&shots.0["std"]);
    println!("\n=== spike_d_light modo=Check ({w}x{h}) ===");
    for label in ["custom", "control"] {
        let (_, _, o) = rgba8(&shots.0[label]);
        let (mut max, mut sum, mut n2, mut n8) = (0u8, 0u64, 0usize, 0usize);
        let mut diff_img = Vec::with_capacity(r.len());
        for (pr, po) in r.chunks_exact(4).zip(o.chunks_exact(4)) {
            let d = (0..3).map(|i| pr[i].abs_diff(po[i])).max().unwrap();
            max = max.max(d);
            sum += d as u64;
            n2 += (d > 2) as usize;
            n8 += (d > 8) as usize;
            let a = d.saturating_mul(16);
            diff_img.extend_from_slice(&[a, a, a, 255]);
        }
        let px = (w * h) as f64;
        let mean = sum as f64 / px;
        let pass = max <= 3 && mean < 0.05;
        let verdict = match (label, pass) {
            ("custom", true) => "PASS",
            ("custom", false) => "FAIL",
            (_, false) => "PASS (controlo difere, como esperado)",
            (_, true) => "FAIL (controlo deveria diferir!)",
        };
        println!(
            "{label:>8} vs std: max_diff={max:3}/255 mean={mean:.4} px>2={n2} ({:.3}%) px>8={n8} ({:.3}%) -> {verdict}",
            100.0 * n2 as f64 / px,
            100.0 * n8 as f64 / px
        );
        if max > 0 {
            let di = Image::new(
                Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                TextureDimension::D2,
                diff_img,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            );
            if let Ok(d) = di.try_into_dynamic() {
                let _ = d.save(img_dir().join(format!("spike_d_{label}_diffx16.png")));
            }
        }
    }
}
