//! Pós-processamento (Fase 5, `PostProcessMaterial`): um `Outline` que lê a depth e as normais do
//! prepass (`reads(depth, normal)`, `BeforeTonemap`) sobre objetos `model = Toon`, e uma vinheta
//! escrita pelo usuário depois do tonemapping (`AfterTonemap`). Os parâmetros dos dois animam; o
//! `PostWeight` da câmera liga e desliga os efeitos (Espaço).
//!
//!   cargo run -p bevy_prism --example post_effects
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example post_effects   # sai e imprime PASS
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
};
use bevy_prism::material::post::PostPipelineCount;
use bevy_prism::prelude::*;

/// Contorno por descontinuidade de depth e de normal (`assets/post/outline.wesl`).
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/outline.wesl", stage = BeforeTonemap, reads(depth, normal))]
struct Outline {
    #[param]
    color: LinearRgba,
    #[param(range = 0.5..=4.0)]
    thickness: f32,
    #[param]
    depth_threshold: f32,
    #[param]
    normal_threshold: f32,
}

/// Vinheta do usuário (`assets/post/vignette.wesl`), sobre a cor já tonemapeada.
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/vignette.wesl", stage = AfterTonemap)]
struct Vignette {
    #[param]
    color: LinearRgba,
    #[param(range = 0.0..=1.0)]
    intensity: f32,
    #[param]
    radius: f32,
    #[param]
    smoothness: f32,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/post_toon.wesl", model = Toon)]
struct PostToon {
    #[param]
    tint: LinearRgba,
}

/// Frames do roteiro: sem efeitos, com efeitos, início e fim da animação dos parâmetros.
const OFF: u32 = 60;
const ON: u32 = 100;
const ANIMATE: (u32, u32) = (110, 160);

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — post_effects".into(),
                    resolution: (1200, 640).into(),
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            PrismExamplePlugin,
        ))
        .add_surface_material::<PostToon>()
        .add_post_process_material::<Outline>()
        .add_post_process_material::<Vignette>()
        .add_systems(Startup, setup)
        .add_systems(Update, (spin, animate, toggle, verify))
        .run()
}

#[derive(Component)]
struct Spin;

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut toon: ResMut<Assets<PostToon>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let shapes: [(Mesh, LinearRgba); 3] = [
        (Sphere::new(0.8).mesh().uv(64, 32), LinearRgba::rgb(0.75, 0.32, 0.18)),
        (Cuboid::new(1.2, 1.2, 1.2).into(), LinearRgba::rgb(0.2, 0.55, 0.3)),
        (Torus::new(0.45, 0.85).into(), LinearRgba::rgb(0.25, 0.35, 0.8)),
    ];
    for (i, (mesh, tint)) in shapes.into_iter().enumerate() {
        commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(toon.add(PostToon { tint })),
            Transform::from_xyz((i as f32 - 1.0) * 2.6, 0.9, 0.0)
                .with_rotation(Quat::from_rotation_x(0.5)),
            Spin,
        ));
    }
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(14.0, 8.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.75, 0.72, 0.66),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 7000.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(-3.0, 6.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Camera { clear_color: ClearColorConfig::Custom(Color::srgb(0.55, 0.62, 0.7)), ..default() },
        Projection::Perspective(PerspectiveProjection { fov: 0.6, ..default() }),
        Transform::from_xyz(0.0, 3.2, 8.5).looking_at(Vec3::new(0.0, 0.7, 0.0), Vec3::Y),
        // O outline lê depth e normais do prepass; com MSAA o efeito seria pulado (aviso).
        (DepthPrepass, NormalPrepass, Msaa::Off),
        Outline {
            color: LinearRgba::BLACK,
            thickness: 1.5,
            depth_threshold: 0.04,
            normal_threshold: 0.6,
        },
        Vignette {
            color: LinearRgba::rgb(0.05, 0.02, 0.08),
            intensity: 0.85,
            radius: 0.9,
            smoothness: 1.5,
        },
        // Sob o roteiro, começa sem efeitos (a captura "sem" é a referência).
        PostWeight(if scripted() { 0.0 } else { 1.0 }),
    ));
}

fn scripted() -> bool {
    std::env::var_os("PRISM_EXIT_AFTER").is_some()
}

/// Os objetos giram devagar (parados sob o roteiro, para as capturas serem comparáveis).
fn spin(time: Res<Time>, mut q: Query<&mut Transform, With<Spin>>) {
    if scripted() {
        return;
    }
    for mut t in &mut q {
        t.rotate_y(time.delta_secs() * 0.4);
    }
}

/// Anima só parâmetros (espessura do contorno, intensidade e raio da vinheta): nenhum pipeline
/// novo. Sob o roteiro, só entre os frames `ANIMATE`, voltando aos valores iniciais.
fn animate(time: Res<Time>, mut cam: Single<(&mut Outline, &mut Vignette)>, mut frame: Local<u32>) {
    *frame += 1;
    let t = if scripted() {
        if *frame < ANIMATE.0 || *frame > ANIMATE.1 {
            return;
        }
        if *frame == ANIMATE.1 { 0.0 } else { *frame as f32 * 0.15 }
    } else {
        time.elapsed_secs()
    };
    let (outline, vignette) = &mut *cam;
    outline.thickness = 1.5 + 0.75 * t.sin();
    vignette.intensity = 0.85 - 0.25 * (t * 0.7).sin().abs();
    vignette.radius = 0.9 + 0.1 * (t * 0.5).cos() - 0.1;
}

/// Espaço liga e desliga os efeitos (fora do roteiro).
fn toggle(keys: Res<ButtonInput<KeyCode>>, mut weight: Single<&mut PostWeight>) {
    if keys.just_pressed(KeyCode::Space) {
        weight.0 = if weight.0 > 0.0 { 0.0 } else { 1.0 };
    }
}

/// Pixels quase pretos (as bordas do contorno; a cena não tem pretos sem ele).
fn dark_pixels(img: &Image) -> u32 {
    let mut n = 0;
    for y in 0..img.height() {
        for x in 0..img.width() {
            if let Ok(c) = img.get_color_at(x, y) {
                let s = c.to_srgba();
                if s.red.max(s.green).max(s.blue) < 0.03 {
                    n += 1;
                }
            }
        }
    }
    n
}

/// PASS: com os efeitos há contorno (pixels pretos que a cena sem eles não tem) e os cantos
/// escurecem (vinheta) enquanto o centro fica parecido; animar os parâmetros não cria pipeline
/// (`prism_post_*` +0).
#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    mut weight: Single<&mut PostWeight>,
    pipelines: Res<PostPipelineCount>,
    mut frame: Local<u32>,
    mut count_on: Local<Option<usize>>,
    mut count_after: Local<Option<usize>>,
) {
    if !scripted() {
        return;
    }
    *frame += 1;
    match *frame {
        OFF => caps.request(&mut commands, "off"),
        f if f == OFF + 10 => weight.0 = 1.0,
        ON => caps.request(&mut commands, "on"),
        f if f == ANIMATE.0 => *count_on = Some(pipelines.get()),
        f if f == ANIMATE.1 + 10 => *count_after = Some(pipelines.get()),
        _ => {}
    }
    let (Some(off), Some(on)) = (caps.get("off"), caps.get("on")) else {
        check.set(false, "esperando as capturas");
        return;
    };
    let (dark_off, dark_on) = (dark_pixels(off), dark_pixels(on));
    let (w, h) = (on.width() as f32, on.height() as f32);
    let r = w * 0.02;
    let luma = |c: LinearRgba| 0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue;
    let corner = |img: &Image| luma(mean_color(img, Vec2::new(r * 1.5, r * 1.5), r));
    let center = |img: &Image| luma(mean_color(img, Vec2::new(w * 0.5, h * 0.18), r));
    let (corner_ratio, center_ratio) =
        (corner(on) / corner(off).max(1e-6), center(on) / center(off).max(1e-6));
    let pipes = match (*count_on, *count_after) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    };
    let ok = dark_on > dark_off + 500
        && corner_ratio < 0.6
        && center_ratio > 0.85
        && pipes.is_some_and(|(a, b)| a == 2 && a == b);
    check.set(
        ok,
        format!(
            "contorno: {dark_on} pixels pretos com os efeitos, {dark_off} sem; vinheta: canto \
             {corner_ratio:.2}× e centro {center_ratio:.2}× da luminância sem efeitos; \
             pipelines prism_post_*: {pipes:?} (antes, depois de animar os parâmetros)"
        ),
    );
}
