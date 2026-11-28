//! Apoio aos exemplos e testes de fumaça: [`PrismExamplePlugin`] e [`ExampleCheck`].
//!
//! Fica fora do [`prelude`](crate::prelude) e não é necessário para usar o Prism. Os exemplos do
//! repositório usam-no para sair sozinhos, verificar algo e imprimir `PASS`/`FAIL`, sem gastar
//! linhas do próprio exemplo com isso.
//!
//! Variáveis de ambiente (também aceita `--frames N` na linha de comando):
//!
//! | Variável | Efeito |
//! |---|---|
//! | `PRISM_EXIT_AFTER=N` | sai depois de `N` frames, imprime o tempo de frame e `PASS`/`FAIL`/`SKIP` (código de saída 0, 1 ou [`SKIP_EXIT_CODE`], se o `main` devolver o [`AppExit`]) |
//! | `PRISM_SCREENSHOT=arquivo.png` | no frame `N`, salva um screenshot da janela principal (ou da imagem offscreen, ver abaixo) antes de sair |
//! | `PRISM_CAPTURE=window` | com `PRISM_EXIT_AFTER`, captura da janela em vez da imagem offscreen (ver abaixo) |
//! | `PRISM_NO_VSYNC=1` | `PresentMode::AutoNoVsync` (para medir desempenho) |
//! | `PRISM_SCALE_FACTOR=f` | fixa o fator de escala da janela (ex.: `1` = 1 pixel físico por pixel lógico numa tela Retina; para medir desempenho sem depender da tela) |
//! | `PRISM_GPU_TIMINGS=1` | liga os [`PrismTimings`](prism_compute::PrismTimings) e imprime, na saída, o tempo de GPU médio por frame (soma dos nós do Prism; com os timings ligados, um compute pass por dispatch) |
//!
//! ```no_run
//! use bevy::prelude::*;
//! use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
//! use bevy_prism::prelude::*;
//!
//! fn verify(mirror: Single<&CpuMirror<u32>>, mut check: ResMut<ExampleCheck>) {
//!     if let Some(&[n]) = mirror.latest() {
//!         check.set(n > 0, format!("contador = {n}"));
//!     }
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
//!     .add_systems(Update, verify)
//!     .run();
//! ```
//!
//! Para verificações por pixel, [`ExampleCaptures`] guarda capturas pedidas com
//! [`ExampleCaptures::request`], e [`mean_color`] faz a média de uma região.
//!
//! ## Capturas offscreen
//!
//! Com a tela do Mac bloqueada (ou sem compositor), a captura da janela volta preta. Por isso,
//! sob `PRISM_EXIT_AFTER`, a câmera marcada com [`ExampleCaptureCamera`] renderiza numa imagem
//! (`RenderTarget::Image`, com fator de escala 1: use [`world_to_capture`] para converter
//! posições), e uma câmera de apresentação mostra essa imagem na janela. A imagem tem o tamanho
//! **pedido** pelo exemplo (`WindowPlugin::primary_window.resolution` × o fator de escala da tela),
//! não o tamanho real da janela: o gerenciador de janelas pode abrir a janela com outro tamanho
//! (num ecrã pequeno, 864×957 no lugar de 1200×640) e os roteiros não devem depender disso
//! (prism-0cz.45). Na janela, a imagem aparece inteira, com faixas pretas se a proporção diferir.
//! As capturas e o `PRISM_SCREENSHOT` leem a imagem, que não depende da janela nem da tela.
//! Consequência: há **duas** câmeras; as consultas do exemplo devem filtrar pela marca
//! (`Single<&Camera, With<ExampleCaptureCamera>>`).
//!
//! Se mesmo assim uma captura vier toda preta, ou não chegar, uma verificação que falhou vira
//! `SKIP (captura indisponível: <motivo>)`, com o código de saída [`SKIP_EXIT_CODE`], nunca um
//! `PASS` falso. Um exemplo também pode pular explicitamente com [`ExampleCheck::skip`].
//!
//! ## Assets
//!
//! O plugin confere, ao ser adicionado, se a pasta de assets existe (o Bevy procura em
//! `BEVY_ASSET_ROOT`, senão em `CARGO_MANIFEST_DIR`, senão ao lado do executável). Se não
//! existir, imprime o caminho procurado e como corrigir, e a verificação falha com essa mensagem.

use std::collections::HashSet;
use std::num::NonZeroU8;
use std::path::PathBuf;

use bevy::asset::io::file::FileAssetReader;
#[cfg(not(feature = "inspector"))]
use bevy::camera::ScalingMode;
#[cfg(not(feature = "inspector"))]
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::image::TextureFormatPixelInfo;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};
use bevy::render::view::{DebandDither, Tonemapping};
use bevy::window::{PresentMode, PrimaryWindow, WindowRef};
use prism_gpu::TextureFormat;

/// Código de saída de um `SKIP` (o mesmo do automake/ctest para "teste pulado").
pub const SKIP_EXIT_CODE: u8 = 77;

/// Camada de render da câmera de apresentação da imagem offscreen.
#[cfg(not(feature = "inspector"))]
const PRESENT_LAYER: usize = 31;

/// Resultado da verificação de um exemplo, atualizado pelo próprio exemplo com
/// [`ExampleCheck::set`]. O valor no último frame decide `PASS`/`FAIL`.
#[derive(Resource, Debug, Default, Clone)]
pub struct ExampleCheck {
    verdict: Option<(bool, String)>,
    skipped: Option<String>,
}

impl ExampleCheck {
    /// Registra o estado atual da verificação (`ok`) e uma descrição curta.
    pub fn set(&mut self, ok: bool, detail: impl Into<String>) {
        self.verdict = Some((ok, detail.into()));
    }

    /// Marca a verificação como impossível neste ambiente (`SKIP (<motivo>)` na saída, código
    /// [`SKIP_EXIT_CODE`]). Vale mais que [`set`](Self::set).
    pub fn skip(&mut self, reason: impl Into<String>) {
        self.skipped = Some(reason.into());
    }

    /// O motivo do [`skip`](Self::skip), se houver.
    pub fn skipped(&self) -> Option<&str> {
        self.skipped.as_deref()
    }

    /// O estado atual: `None` se o exemplo ainda não verificou nada.
    pub fn verdict(&self) -> Option<(bool, &str)> {
        self.verdict.as_ref().map(|(ok, d)| (*ok, d.as_str()))
    }
}

/// Capturas por nome, para verificações por pixel nos exemplos: da imagem offscreen da
/// [`ExampleCaptureCamera`] sob `PRISM_EXIT_AFTER` (ver o [módulo](self)), senão da janela
/// principal.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use bevy_prism::example::{ExampleCaptures, mean_color};
/// fn probe(mut commands: Commands, mut caps: ResMut<ExampleCaptures>, mut frame: Local<u32>) {
///     *frame += 1;
///     if *frame == 60 {
///         caps.request(&mut commands, "antes");
///     }
///     if let Some(img) = caps.get("antes") {
///         let c = mean_color(img, Vec2::new(100.0, 80.0), 6.0);
///         # let _ = c;
///     }
/// }
/// ```
#[derive(Resource, Debug, Default)]
pub struct ExampleCaptures {
    images: std::collections::HashMap<String, Image>,
    /// Imagem offscreen da [`ExampleCaptureCamera`], quando ativa.
    offscreen: Option<Handle<Image>>,
    /// Imagem da apresentação (cena + UI), com a feature `inspector`.
    present: Option<Handle<Image>>,
    /// Pedidas e ainda não recebidas.
    pending: HashSet<String>,
    /// Recebidas, mas todas pretas (RGB = 0 em todos os pixels).
    blank: Vec<String>,
}

impl ExampleCaptures {
    /// Pede uma captura neste frame (da imagem offscreen, se ativa, senão da janela principal);
    /// fica disponível em [`get`](Self::get) alguns frames depois. Pedir de novo o mesmo nome
    /// substitui a anterior.
    pub fn request(&mut self, commands: &mut Commands, name: impl Into<String>) {
        let name = name.into();
        self.images.remove(&name);
        self.blank.retain(|n| *n != name);
        self.pending.insert(name.clone());
        let shot = match &self.offscreen {
            Some(h) => Screenshot::image(h.clone()),
            None => Screenshot::primary_window(),
        };
        commands.spawn(shot).observe(
            move |ev: On<ScreenshotCaptured>, mut caps: ResMut<ExampleCaptures>| {
                caps.pending.remove(&name);
                if is_blank(&ev.image) {
                    caps.blank.push(name.clone());
                }
                caps.images.insert(name.clone(), ev.image.clone());
            },
        );
    }

    /// A imagem com a cena **e a UI** da apresentação offscreen (feature `inspector`), para
    /// screenshots dos painéis com a tela bloqueada.
    pub fn presentation(&self) -> Option<&Handle<Image>> {
        self.present.as_ref()
    }

    /// A imagem offscreen da cena (a da [`ExampleCaptureCamera`]), se ativa.
    pub fn offscreen_image(&self) -> Option<&Handle<Image>> {
        self.offscreen.as_ref()
    }

    /// A captura `name`, se já chegou.
    pub fn get(&self, name: &str) -> Option<&Image> {
        self.images.get(name)
    }

    /// `true` se as capturas leem a imagem offscreen (não a janela).
    pub fn is_offscreen(&self) -> bool {
        self.offscreen.is_some()
    }

    /// Por que as capturas não servem para verificar nada: alguma veio toda preta (ex.: tela
    /// bloqueada com captura da janela) ou foi pedida e não chegou. `None` se estão boas (ou se
    /// nenhuma foi pedida).
    pub fn unavailable(&self) -> Option<String> {
        let source = if self.is_offscreen() {
            "imagem offscreen"
        } else {
            "janela; tela bloqueada ou sem compositor?"
        };
        if !self.blank.is_empty() {
            return Some(format!(
                "captura toda preta ({}): {}",
                source,
                self.blank.join(", ")
            ));
        }
        if !self.pending.is_empty() {
            let mut p: Vec<&str> = self.pending.iter().map(String::as_str).collect();
            p.sort_unstable();
            return Some(format!(
                "captura pedida e não recebida ({source}): {}",
                p.join(", ")
            ));
        }
        None
    }
}

/// Todos os pixels com RGB = 0 (a captura de uma janela com a tela bloqueada).
fn is_blank(image: &Image) -> bool {
    let Some(data) = image.data.as_deref() else {
        return true;
    };
    let px = image
        .texture_descriptor
        .format
        .pixel_size()
        .unwrap_or(4)
        .max(1);
    data.chunks_exact(px)
        .all(|p| p.iter().take(3.min(px)).all(|&b| b == 0))
}

/// Marca a câmera principal de um exemplo com verificação por pixel: sob `PRISM_EXIT_AFTER` (e
/// sem `PRISM_CAPTURE=window`) ela renderiza numa imagem offscreen, lida pelas
/// [`ExampleCaptures`] (ver o [módulo](self)).
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ExampleCaptureCamera;

/// Cor média (linear) dos pixels de `image` num disco de raio `radius` em torno de `center`
/// (coordenadas em pixels da imagem; fora da imagem é ignorado). Preto se o disco cair fora.
pub fn mean_color(image: &Image, center: Vec2, radius: f32) -> LinearRgba {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let r = radius.max(0.5);
    let (mut sum, mut n) = (Vec3::ZERO, 0u32);
    for y in (center.y - r).floor() as i32..=(center.y + r).ceil() as i32 {
        for x in (center.x - r).floor() as i32..=(center.x + r).ceil() as i32 {
            if x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            if Vec2::new(x as f32, y as f32).distance(center) > r {
                continue;
            }
            if let Ok(c) = image.get_color_at(x as u32, y as u32) {
                let c = c.to_linear();
                sum += Vec3::new(c.red, c.green, c.blue);
                n += 1;
            }
        }
    }
    let m = if n == 0 { Vec3::ZERO } else { sum / n as f32 };
    LinearRgba::rgb(m.x, m.y, m.z)
}

/// Converte um ponto do mundo para pixels de uma captura (`None` se atrás da câmera). Vale para
/// a captura da janela e para a imagem offscreen: a escala sai do alvo da câmera (`window` só é
/// usado se o alvo ainda não tem tamanho).
pub fn world_to_capture(
    camera: (&Camera, &GlobalTransform),
    window: &Window,
    image: &Image,
    world: Vec3,
) -> Option<Vec2> {
    let p = camera.0.world_to_viewport(camera.1, world).ok()?;
    let logical = camera
        .0
        .logical_target_size()
        .map_or(window.width(), |s| s.x);
    Some(p * image.width() as f32 / logical.max(1.0))
}

/// Plugin dos exemplos: saída após N frames com `PASS`/`FAIL`, screenshot e estatísticas de
/// tempo de frame (ver o [módulo](self)).
pub struct PrismExamplePlugin;

/// Configuração lida do ambiente.
#[derive(Resource, Debug, Clone, Default)]
struct Harness {
    exit_after: Option<u32>,
    /// Capturas da [`ExampleCaptureCamera`] numa imagem offscreen.
    offscreen: bool,
    /// Tamanho lógico pedido para a janela principal (o da imagem offscreen, vezes o fator de
    /// escala), lido do `WindowPlugin` no `finish`.
    requested: Option<Vec2>,
    /// Erro de configuração detectado no `build` (ex.: pasta de assets inexistente).
    setup_error: Option<String>,
    screenshot: Option<PathBuf>,
    frame: u32,
    frame_ms: Vec<f32>,
    screenshot_state: ShotState,
    /// Soma dos nós do `PrismTimings` em cada frame resolvido (com `PRISM_GPU_TIMINGS=1`).
    gpu_ms: Vec<f64>,
    /// Tempo de CPU do main world por frame (do `First` ao fim do `Last`), ms.
    cpu_ms: Vec<f32>,
    cpu_start: Option<std::time::Instant>,
    gpu_frame: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ShotState {
    #[default]
    None,
    Requested,
    Saved,
}

/// `--frames N` na linha de comando, senão `PRISM_EXIT_AFTER`.
fn exit_after_from_env() -> Option<u32> {
    let args: Vec<String> = std::env::args().collect();
    let arg = args
        .windows(2)
        .find(|w| w[0] == "--frames")
        .map(|w| w[1].clone());
    arg.or_else(|| std::env::var("PRISM_EXIT_AFTER").ok())
        .and_then(|v| v.trim().parse().ok())
}

/// Confere se a pasta de assets do [`AssetPlugin`] existe; senão, a mensagem de erro (com o
/// caminho procurado e como corrigir).
pub fn asset_root_error(app: &App) -> Option<String> {
    let file_path = app
        .get_added_plugins::<AssetPlugin>()
        .first()
        .map_or_else(|| "assets".to_string(), |p| p.file_path.clone());
    let base = FileAssetReader::get_base_path();
    let dir = base.join(&file_path);
    if dir.is_dir() {
        return None;
    }
    let origin = if std::env::var_os("BEVY_ASSET_ROOT").is_some() {
        "BEVY_ASSET_ROOT"
    } else if std::env::var_os("CARGO_MANIFEST_DIR").is_some() {
        "CARGO_MANIFEST_DIR"
    } else {
        "pasta do executável"
    };
    Some(format!(
        "pasta de assets não encontrada: {} (base = {origin}). Fora do `cargo run`, aponte \
         BEVY_ASSET_ROOT (ou CARGO_MANIFEST_DIR) para a pasta que contém `{file_path}/`, por \
         exemplo: BEVY_ASSET_ROOT=crates/bevy_prism target/release/examples/<exemplo>",
        dir.display()
    ))
}

impl Plugin for PrismExamplePlugin {
    fn build(&self, app: &mut App) {
        let exit_after = exit_after_from_env();
        let setup_error = asset_root_error(app);
        if let Some(e) = &setup_error {
            // Antes do `LogPlugin` filtrar qualquer coisa: sempre visível.
            eprintln!("ERRO (prism): {e}");
            error!("{e}");
        }
        let offscreen =
            exit_after.is_some() && !std::env::var("PRISM_CAPTURE").is_ok_and(|v| v == "window");
        app.init_resource::<ExampleCheck>()
            .init_resource::<ExampleCaptures>()
            .insert_resource(Harness {
                exit_after,
                offscreen,
                setup_error,
                screenshot: std::env::var_os("PRISM_SCREENSHOT").map(PathBuf::from),
                ..default()
            })
            .add_systems(Startup, (no_vsync, scale_factor))
            .add_systems(
                PreUpdate,
                (redirect_capture_camera, sync_offscreen_size).chain(),
            )
            .add_systems(First, cpu_start)
            .add_systems(Last, (gpu_timings, count_frames, cpu_end).chain());
        if std::env::var("PRISM_GPU_TIMINGS").is_ok_and(|v| v == "1") {
            app.insert_resource(prism_compute::PrismTimingSettings {
                enabled: true,
                diagnostics: false,
            });
        }
    }

    fn finish(&self, app: &mut App) {
        let requested = app
            .get_added_plugins::<bevy::window::WindowPlugin>()
            .first()
            .and_then(|p| p.primary_window.as_ref())
            .map(|w| Vec2::new(w.resolution.width(), w.resolution.height()));
        app.world_mut().resource_mut::<Harness>().requested = requested;
    }
}

/// Tamanho (px) da imagem offscreen: o tamanho lógico pedido pelo exemplo vezes o fator de escala
/// da janela; sem o pedido, o tamanho físico da janela.
fn offscreen_size(harness: &Harness, window: &Window) -> (u32, u32) {
    match harness.requested {
        Some(r) => {
            let p = (r * window.resolution.scale_factor()).round();
            ((p.x as u32).max(1), (p.y as u32).max(1))
        }
        None => (
            window.resolution.physical_width().max(1),
            window.resolution.physical_height().max(1),
        ),
    }
}

/// Acumula o tempo de GPU de cada frame resolvido pelos timings do Prism (se ligados).
fn gpu_timings(timings: Option<Res<prism_compute::PrismTimings>>, mut harness: ResMut<Harness>) {
    let Some(t) = timings else { return };
    if t.frames != harness.gpu_frame && !t.nodes.is_empty() {
        harness.gpu_frame = t.frames;
        harness.gpu_ms.push(t.total_ms());
    }
}

fn cpu_start(mut harness: ResMut<Harness>) {
    harness.cpu_start = Some(std::time::Instant::now());
}

fn cpu_end(mut harness: ResMut<Harness>) {
    if harness.exit_after.is_some()
        && let Some(t) = harness.cpu_start.take()
    {
        harness.cpu_ms.push(t.elapsed().as_secs_f32() * 1000.0);
    }
}

fn scale_factor(mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    let Some(f) = std::env::var("PRISM_SCALE_FACTOR")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|f| *f > 0.0)
    else {
        return;
    };
    for mut w in &mut windows {
        // Mantém o tamanho lógico pedido pelo exemplo: o físico passa a ser lógico × `f`.
        let (lw, lh) = (w.resolution.width(), w.resolution.height());
        w.resolution.set_scale_factor_override(Some(f));
        w.resolution.set(lw, lh);
    }
}

/// O que a apresentação offscreen criou.
#[derive(Resource)]
struct Offscreen {
    /// O material do quad (apresentação 3D, sem a feature `inspector`).
    quad_material: Option<Handle<StandardMaterial>>,
    /// A imagem com a cena **e a UI** (apresentação 2D com a feature `inspector`): o
    /// `PRISM_SCREENSHOT` lê esta.
    present: Option<Handle<Image>>,
}

/// Marca a câmera de apresentação da imagem offscreen (ver [`spawn_presentation_camera`]).
#[derive(Component, Debug, Clone, Copy)]
pub struct PresentationCamera;

/// Spawna a câmera que mostra `image` (a imagem offscreen da cena) no alvo `target`, com
/// `order`, e devolve-a (prism-aov.47).
///
/// - Com a feature `inspector`: uma `Camera2d` com um `ImageNode` de tela cheia (UI). Uma câmera
///   2D não ganha views de sombra no render world (o `prepare_lights` do Bevy só olha `Camera3d`),
///   e é a câmera padrão da UI (`IsDefaultUiCamera`): o inspector desenha nela.
/// - Sem ela (sem `bevy_ui`): uma `Camera3d` ortográfica olhando um quad sem luz numa camada
///   própria ([`PRESENT_LAYER`](self)); a luz direcional fica na camada 0, então o Bevy também
///   não cria cascatas para esta view.
pub fn spawn_presentation_camera(
    world: &mut World,
    image: Handle<Image>,
    order: isize,
    target: RenderTarget,
) -> Entity {
    present_impl(world, image, order, target).0
}

/// A câmera e o material do quad (só na apresentação 3D).
type Presented = (Entity, Option<Handle<StandardMaterial>>);

#[cfg(feature = "inspector")]
fn present_impl(
    world: &mut World,
    image: Handle<Image>,
    order: isize,
    target: RenderTarget,
) -> Presented {
    let cam = world
        .spawn((
            Camera2d,
            Camera {
                order,
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            target,
            Msaa::Off,
            Tonemapping::None,
            DebandDither::Disabled,
            prism_compute::NoPrismViewJobs,
            bevy::ui::IsDefaultUiCamera,
            PresentationCamera,
            Name::new("prism: apresentação da captura offscreen (2D + UI)"),
        ))
        .id();
    world.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        ImageNode::new(image),
        bevy::ui::UiTargetCamera(cam),
        GlobalZIndex(i32::MIN + 1),
        Pickable::IGNORE,
        Name::new("prism: imagem offscreen"),
    ));
    (cam, None)
}

#[cfg(not(feature = "inspector"))]
fn present_impl(
    world: &mut World,
    image: Handle<Image>,
    order: isize,
    target: RenderTarget,
) -> Presented {
    let layer = RenderLayers::layer(PRESENT_LAYER);
    // A imagem inteira na janela, com a proporção dela (faixas pretas se a janela diferir).
    let aspect = world
        .resource::<Assets<Image>>()
        .get(&image)
        .map_or(1.0, |i| i.width() as f32 / i.height().max(1) as f32);
    let quad_material = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color_texture: Some(image),
            unlit: true,
            ..default()
        });
    let quad = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(aspect, 1.0));
    world.spawn((
        Mesh3d(quad),
        MeshMaterial3d(quad_material.clone()),
        layer.clone(),
    ));
    let cam = world
        .spawn((
            Camera3d::default(),
            Camera {
                order,
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            target,
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::AutoMin {
                    min_width: aspect,
                    min_height: 1.0,
                },
                ..OrthographicProjection::default_3d()
            }),
            // Não repete o compute por view da câmera principal (ex.: culling `#[view]`).
            prism_compute::NoPrismViewJobs,
            Tonemapping::None,
            DebandDither::Disabled,
            Msaa::Off,
            Transform::from_xyz(0.0, 0.0, 1.0),
            layer,
            PresentationCamera,
            Name::new("prism: apresentação da captura offscreen"),
        ))
        .id();
    (cam, Some(quad_material))
}

/// Sob o modo offscreen, manda a [`ExampleCaptureCamera`] para uma imagem do tamanho pedido pelo
/// exemplo ([`offscreen_size`]) e mostra essa imagem na janela com uma câmera de
/// apresentação ([`spawn_presentation_camera`]).
#[allow(clippy::too_many_arguments)]
fn redirect_capture_camera(
    mut commands: Commands,
    harness: Res<Harness>,
    mut caps: ResMut<ExampleCaptures>,
    mut cameras: Query<(&mut RenderTarget, &Camera), Added<ExampleCaptureCamera>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
    has_pbr: Option<Res<Assets<StandardMaterial>>>,
    existing: Option<Res<Offscreen>>,
) {
    if !harness.offscreen || existing.is_some() {
        return;
    }
    // Sem o `PbrPlugin` não há como apresentar a imagem: fica a captura da janela.
    if has_pbr.is_none() {
        return;
    }
    let Ok(window) = windows.single() else { return };
    let Some((mut target, camera)) = cameras.iter_mut().next() else {
        return;
    };
    if !matches!(*target, RenderTarget::Window(WindowRef::Primary)) {
        return;
    }
    let (w, h) = offscreen_size(&harness, window);
    let new_target = |images: &mut Assets<Image>| {
        images.add(Image::new_target_texture(
            w,
            h,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ))
    };
    let image = new_target(&mut images);
    // Fator de escala 1: com outro valor o Bevy 0.20.1 entrega a imagem toda preta (verificado
    // com uma câmera mínima). As coordenadas de `world_to_viewport` ficam em pixels da imagem;
    // o `world_to_capture` lê a escala do alvo.
    *target = RenderTarget::Image(ImageRenderTarget {
        handle: image.clone(),
        scale_factor: 1.0,
    });
    caps.offscreen = Some(image.clone());
    let order = camera.order + 1000;
    // Com a UI (feature `inspector`): a apresentação (cena + UI) vai para uma segunda imagem,
    // que o `PRISM_SCREENSHOT` lê (com a tela bloqueada a janela volta preta), e uma câmera 2D
    // mínima a mostra na janela.
    #[cfg(feature = "inspector")]
    let present = Some(new_target(&mut images));
    #[cfg(not(feature = "inspector"))]
    let present: Option<Handle<Image>> = None;
    caps.present.clone_from(&present);
    let present2 = present.clone();
    commands.queue(move |world: &mut World| {
        let target = match &present2 {
            Some(p) => RenderTarget::Image(ImageRenderTarget {
                handle: p.clone(),
                scale_factor: 1.0,
            }),
            None => RenderTarget::Window(WindowRef::Primary),
        };
        let (_, quad_material) = present_impl(world, image, order, target);
        #[cfg(feature = "inspector")]
        if let Some(p) = present2.clone() {
            let cam = world
                .spawn((
                    Camera2d,
                    Camera {
                        order: order + 1,
                        ..default()
                    },
                    Msaa::Off,
                    Tonemapping::None,
                    DebandDither::Disabled,
                    prism_compute::NoPrismViewJobs,
                    Name::new("prism: janela (mostra a apresentação)"),
                ))
                .id();
            world.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                ImageNode::new(p),
                bevy::ui::UiTargetCamera(cam),
                Pickable::IGNORE,
            ));
        }
        world.insert_resource(Offscreen {
            quad_material,
            present: present2,
        });
    });
    let _ = present;
}

/// Mantém as imagens offscreen do tamanho de [`offscreen_size`] (o fator de escala da janela só é
/// conhecido depois de ela abrir).
fn sync_offscreen_size(
    harness: Res<Harness>,
    offscreen: Option<Res<Offscreen>>,
    caps: Res<ExampleCaptures>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    let (Some(offscreen), Some(handle)) = (offscreen, &caps.offscreen) else {
        return;
    };
    let Ok(window) = windows.single() else { return };
    let (w, h) = offscreen_size(&harness, window);
    let mut any = false;
    for h_img in std::iter::once(handle).chain(offscreen.present.as_ref()) {
        let resized = images
            .get(h_img)
            .is_some_and(|img| img.width() != w || img.height() != h);
        if resized && let Some(mut img) = images.get_mut(h_img) {
            let mut size = img.texture_descriptor.size;
            size.width = w;
            size.height = h;
            img.resize(size);
            any = true;
        }
    }
    // Avisa o material do quad (o bind group da textura muda).
    if any && let (Some(q), Some(mut materials)) = (&offscreen.quad_material, materials) {
        let _ = materials.get_mut(q);
    }
}

fn no_vsync(mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    if std::env::var("PRISM_NO_VSYNC").is_ok_and(|v| v == "1") {
        for mut w in &mut windows {
            w.present_mode = PresentMode::AutoNoVsync;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn count_frames(
    mut harness: ResMut<Harness>,
    check: Res<ExampleCheck>,
    captures: Res<ExampleCaptures>,
    offscreen: Option<Res<Offscreen>>,
    time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let h = &mut *harness;
    h.frame += 1;
    // Sem PRISM_EXIT_AFTER não há nada a medir (nem a guardar).
    let Some(n) = h.exit_after else { return };
    if h.frame <= n {
        h.frame_ms.push(time.delta_secs() * 1000.0);
    }
    if h.frame < n {
        return;
    }
    if let Some(path) = h.screenshot.clone()
        && h.screenshot_state == ShotState::None
        && !windows.is_empty()
    {
        h.screenshot_state = ShotState::Requested;
        let shot = match (
            offscreen.as_ref().and_then(|o| o.present.clone()),
            &captures.offscreen,
        ) {
            (Some(present), _) => Screenshot::image(present),
            (None, Some(img)) => Screenshot::image(img.clone()),
            (None, None) => Screenshot::primary_window(),
        };
        commands.spawn(shot).observe(save_to_disk(path)).observe(
            |_: On<ScreenshotCaptured>, mut h: ResMut<Harness>| {
                h.screenshot_state = ShotState::Saved;
            },
        );
    }
    // Espera o screenshot (no máximo 120 frames).
    if h.screenshot_state == ShotState::Requested && h.frame < n + 120 {
        return;
    }
    let stats = FrameStats::from_ms(&h.frame_ms);
    if let Ok(w) = windows.single() {
        println!(
            "janela: {}x{} lógicos, {}x{} px (escala {})",
            w.resolution.width(),
            w.resolution.height(),
            w.resolution.physical_width(),
            w.resolution.physical_height(),
            w.resolution.scale_factor()
        );
    }
    println!(
        "frames: {} | tempo de frame (sem os primeiros 25%): média {:.2} ms ({:.1} fps), p50 {:.2} ms, p95 {:.2} ms",
        h.frame, stats.mean_ms, stats.fps, stats.p50_ms, stats.p95_ms
    );
    if h.cpu_ms.len() > 8 {
        let tail = &h.cpu_ms[h.cpu_ms.len() / 4..];
        let mut v = tail.to_vec();
        v.sort_by(f32::total_cmp);
        println!(
            "CPU do main world (First→Last, sem os primeiros 25%): média {:.2} ms, p50 {:.2} ms",
            tail.iter().sum::<f32>() / tail.len() as f32,
            v[v.len() / 2]
        );
    }
    if !h.gpu_ms.is_empty() {
        let tail = &h.gpu_ms[h.gpu_ms.len() / 4..];
        let mut v = tail.to_vec();
        v.sort_by(f64::total_cmp);
        println!(
            "GPU (PrismTimings, sem os primeiros 25%): média {:.2} ms, p50 {:.2} ms por frame ({} frames)",
            tail.iter().sum::<f64>() / tail.len() as f64,
            v[v.len() / 2],
            tail.len()
        );
    }
    if h.screenshot_state == ShotState::Saved
        && let Some(p) = &h.screenshot
    {
        println!("screenshot: {}", p.display());
    }
    if let Ok(w) = windows.single()
        && captures.is_offscreen()
    {
        let (iw, ih) = offscreen_size(h, w);
        println!("capturas: imagem offscreen {iw}x{ih} px (independe da janela e da tela)");
    }
    let skip = |reason: &str| {
        println!("SKIP ({reason})");
        AppExit::Error(NonZeroU8::new(SKIP_EXIT_CODE).expect("≠ 0"))
    };
    let code = match (check.skipped(), check.verdict()) {
        (_, _) if h.setup_error.is_some() => {
            let e = h.setup_error.as_deref().unwrap_or_default();
            let detail = check.verdict().map_or("", |(_, d)| d);
            println!("FAIL: {e} (verificação: {detail})");
            AppExit::error()
        }
        (Some(reason), _) => skip(reason),
        (None, Some((true, detail))) => {
            println!("PASS: {detail}");
            AppExit::Success
        }
        (None, verdict) => match captures.unavailable() {
            // Uma captura inútil não prova nada: nem PASS nem FAIL.
            Some(reason) => skip(&format!(
                "captura indisponível: {reason}; verificação: {}",
                verdict.map_or("nenhuma", |(_, d)| d)
            )),
            None => {
                match verdict {
                    Some((_, detail)) => println!("FAIL: {detail}"),
                    None => {
                        println!("FAIL: o exemplo não registrou nenhuma verificação (ExampleCheck)")
                    }
                }
                AppExit::error()
            }
        },
    };
    exit.write(code);
    h.exit_after = None;
}

/// Média e p95 do tempo de frame, ignorando os primeiros 25% (aquecimento: compilação de
/// pipelines, carga de assets).
#[derive(Debug, Clone, Copy, PartialEq)]
struct FrameStats {
    mean_ms: f32,
    p50_ms: f32,
    p95_ms: f32,
    fps: f32,
}

impl FrameStats {
    fn from_ms(all: &[f32]) -> Self {
        let mut v: Vec<f32> = all[all.len() / 4..].to_vec();
        if v.is_empty() {
            return Self {
                mean_ms: 0.0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                fps: 0.0,
            };
        }
        let mean_ms = v.iter().sum::<f32>() / v.len() as f32;
        v.sort_by(f32::total_cmp);
        let pct = |p: f32| v[((v.len() as f32 * p) as usize).min(v.len() - 1)];
        Self {
            mean_ms,
            p50_ms: pct(0.5),
            p95_ms: pct(0.95),
            fps: if mean_ms > 0.0 { 1000.0 / mean_ms } else { 0.0 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_stats_skip_warmup() {
        let mut ms = vec![100.0; 25];
        ms.extend((1..=75).map(|i| i as f32 / 5.0));
        let s = FrameStats::from_ms(&ms);
        assert!((s.mean_ms - 7.6).abs() < 1e-3, "{s:?}");
        assert_eq!(s.p95_ms, 14.4);
        assert_eq!(s.p50_ms, 7.6);
        assert!(FrameStats::from_ms(&[]).fps == 0.0);
    }

    #[test]
    fn blank_detection() {
        let mut img = Image::new_target_texture(4, 2, TextureFormat::Rgba8UnormSrgb, None);
        assert!(is_blank(&img));
        // Alfa ≠ 0 não conta.
        if let Some(d) = img.data.as_mut() {
            d[3] = 255;
        }
        assert!(is_blank(&img));
        if let Some(d) = img.data.as_mut() {
            d[5] = 1;
        }
        assert!(!is_blank(&img));
    }

    #[test]
    fn unavailable_reports_blank_and_pending() {
        let mut caps = ExampleCaptures::default();
        assert!(caps.unavailable().is_none());
        caps.pending.insert("a".into());
        assert!(caps.unavailable().unwrap().contains("não recebida"));
        caps.blank.push("b".into());
        assert!(caps.unavailable().unwrap().contains("preta"));
    }

    #[test]
    fn skip_wins() {
        let mut c = ExampleCheck::default();
        c.set(true, "ok");
        c.skip("sem GPU");
        assert_eq!(c.skipped(), Some("sem GPU"));
    }

    #[test]
    fn check_keeps_last_verdict() {
        let mut c = ExampleCheck::default();
        assert!(c.verdict().is_none());
        c.set(false, "a");
        c.set(true, "b");
        assert_eq!(c.verdict(), Some((true, "b")));
    }
}
