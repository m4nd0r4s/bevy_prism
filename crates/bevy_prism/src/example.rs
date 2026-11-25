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
//! | `PRISM_EXIT_AFTER=N` | sai depois de `N` frames, imprime o tempo de frame e `PASS`/`FAIL` (código de saída ≠ 0 em `FAIL`) |
//! | `PRISM_SCREENSHOT=arquivo.png` | no frame `N`, salva um screenshot da janela principal antes de sair |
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
//! Para verificações por pixel, [`ExampleCaptures`] guarda capturas da janela principal pedidas
//! com [`ExampleCaptures::request`], e [`mean_color`] faz a média de uma região.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};
use bevy::window::{PresentMode, PrimaryWindow};

/// Resultado da verificação de um exemplo, atualizado pelo próprio exemplo com
/// [`ExampleCheck::set`]. O valor no último frame decide `PASS`/`FAIL`.
#[derive(Resource, Debug, Default, Clone)]
pub struct ExampleCheck {
    verdict: Option<(bool, String)>,
}

impl ExampleCheck {
    /// Registra o estado atual da verificação (`ok`) e uma descrição curta.
    pub fn set(&mut self, ok: bool, detail: impl Into<String>) {
        self.verdict = Some((ok, detail.into()));
    }

    /// O estado atual: `None` se o exemplo ainda não verificou nada.
    pub fn verdict(&self) -> Option<(bool, &str)> {
        self.verdict.as_ref().map(|(ok, d)| (*ok, d.as_str()))
    }
}

/// Capturas da janela principal, por nome, para verificações por pixel nos exemplos.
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
}

impl ExampleCaptures {
    /// Pede uma captura da janela principal neste frame; fica disponível em
    /// [`get`](Self::get) alguns frames depois. Pedir de novo o mesmo nome substitui a anterior.
    pub fn request(&mut self, commands: &mut Commands, name: impl Into<String>) {
        let name = name.into();
        self.images.remove(&name);
        commands.spawn(Screenshot::primary_window()).observe(
            move |ev: On<ScreenshotCaptured>, mut caps: ResMut<ExampleCaptures>| {
                caps.images.insert(name.clone(), ev.image.clone());
            },
        );
    }

    /// A captura `name`, se já chegou.
    pub fn get(&self, name: &str) -> Option<&Image> {
        self.images.get(name)
    }
}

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

/// Converte um ponto do mundo para pixels de uma captura da janela (`None` se atrás da câmera).
pub fn world_to_capture(
    camera: (&Camera, &GlobalTransform),
    window: &Window,
    image: &Image,
    world: Vec3,
) -> Option<Vec2> {
    let p = camera.0.world_to_viewport(camera.1, world).ok()?;
    Some(p * image.width() as f32 / window.width().max(1.0))
}

/// Plugin dos exemplos: saída após N frames com `PASS`/`FAIL`, screenshot e estatísticas de
/// tempo de frame (ver o [módulo](self)).
pub struct PrismExamplePlugin;

/// Configuração lida do ambiente.
#[derive(Resource, Debug, Clone, Default)]
struct Harness {
    exit_after: Option<u32>,
    screenshot: Option<PathBuf>,
    frame: u32,
    frame_ms: Vec<f32>,
    screenshot_state: ShotState,
    /// Soma dos nós do `PrismTimings` em cada frame resolvido (com `PRISM_GPU_TIMINGS=1`).
    gpu_ms: Vec<f64>,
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

impl Plugin for PrismExamplePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ExampleCheck>()
            .init_resource::<ExampleCaptures>()
            .insert_resource(Harness {
                exit_after: exit_after_from_env(),
                screenshot: std::env::var_os("PRISM_SCREENSHOT").map(PathBuf::from),
                ..default()
            })
            .add_systems(Startup, (no_vsync, scale_factor))
            .add_systems(Last, (gpu_timings, count_frames).chain());
        if std::env::var("PRISM_GPU_TIMINGS").is_ok_and(|v| v == "1") {
            app.insert_resource(prism_compute::PrismTimingSettings {
                enabled: true,
                diagnostics: false,
            });
        }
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

fn no_vsync(mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    if std::env::var("PRISM_NO_VSYNC").is_ok_and(|v| v == "1") {
        for mut w in &mut windows {
            w.present_mode = PresentMode::AutoNoVsync;
        }
    }
}

fn count_frames(
    mut harness: ResMut<Harness>,
    check: Res<ExampleCheck>,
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
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path))
            .observe(|_: On<ScreenshotCaptured>, mut h: ResMut<Harness>| {
                h.screenshot_state = ShotState::Saved;
            });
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
    match check.verdict() {
        Some((true, detail)) => {
            println!("PASS: {detail}");
            exit.write(AppExit::Success);
        }
        Some((false, detail)) => {
            println!("FAIL: {detail}");
            exit.write(AppExit::error());
        }
        None => {
            println!("FAIL: o exemplo não registrou nenhuma verificação (ExampleCheck)");
            exit.write(AppExit::error());
        }
    }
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
    fn check_keeps_last_verdict() {
        let mut c = ExampleCheck::default();
        assert!(c.verdict().is_none());
        c.set(false, "a");
        c.set(true, "b");
        assert_eq!(c.verdict(), Some((true, "b")));
    }
}
