//! GPGPU sem janela (bead E2_HDL, `docs/proposal.md` §7.8): [`PrismHeadlessPlugin`].

use bevy::asset::AssetPlugin;
use bevy::camera::CameraPlugin;
use bevy::core_pipeline::CorePipelinePlugin;
use bevy::image::ImagePlugin;
use bevy::mesh::MeshPlugin;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::window::{ExitCondition, WindowPlugin};

/// Render e Prism sem janela, por cima dos `MinimalPlugins`:
///
/// ```no_run
/// use bevy::prelude::*;
/// use bevy_prism::prelude::*;
///
/// App::new().add_plugins((MinimalPlugins, PrismHeadlessPlugin)).run();
/// ```
///
/// Adiciona (só o que ainda falta) `WindowPlugin` sem janela primária e sem sair quando não há
/// janelas, `AssetPlugin`, `ImagePlugin`, `MeshPlugin`, `CameraPlugin`, `RenderPlugin`, `CorePipelinePlugin` e os plugins do Prism de compute (shader, GPU, compute e `prism_std`).
/// Não há câmeras nem `Core3d`: os kernels nos estágios globais (`FrameStart`/`FrameEnd`) rodam;
/// os estágios por view não têm view onde rodar. O readback, o recovery e as
/// `GpuCapabilities` funcionam como num app com janela.
///
/// Sem adapter de GPU, o `RenderPlugin` não cria o render world; a política
/// `ComputeFallback` decide (padrão: aviso).
pub struct PrismHeadlessPlugin;

impl Plugin for PrismHeadlessPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<WindowPlugin>() {
            app.add_plugins(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            });
        }
        if !app.is_plugin_added::<AssetPlugin>() {
            app.add_plugins(AssetPlugin::default());
        }
        if !app.is_plugin_added::<ImagePlugin>() {
            app.add_plugins(ImagePlugin::default());
        }
        // O `RenderPlugin` espera `Assets<Mesh>` (malha de fallback criada no `finish`) e o
        // `ClearColor` do `CameraPlugin` (preparo das views, mesmo sem câmeras).
        if !app.is_plugin_added::<MeshPlugin>() {
            app.add_plugins(MeshPlugin);
        }
        if !app.is_plugin_added::<CameraPlugin>() {
            app.add_plugins(CameraPlugin);
        }
        if !app.is_plugin_added::<RenderPlugin>() {
            app.add_plugins(RenderPlugin::default());
        }
        // Submete os command buffers do `RenderGraph` (`submit_pending_command_buffers`); sem
        // ele os dispatches dos kernels são gravados mas nunca enviados à GPU.
        if !app.is_plugin_added::<CorePipelinePlugin>() {
            app.add_plugins(CorePipelinePlugin);
        }
        if !app.is_plugin_added::<prism_shader::PrismShaderPlugin>() {
            app.add_plugins(prism_shader::PrismShaderPlugin);
        }
        if !app.is_plugin_added::<prism_gpu::PrismGpuPlugin>() {
            app.add_plugins(prism_gpu::PrismGpuPlugin);
        }
        if !app.is_plugin_added::<prism_compute::PrismComputePlugin>() {
            app.add_plugins(prism_compute::PrismComputePlugin);
        }
        if !app.is_plugin_added::<prism_std::PrismStdPlugin>() {
            app.add_plugins(prism_std::PrismStdPlugin);
        }
    }
}
