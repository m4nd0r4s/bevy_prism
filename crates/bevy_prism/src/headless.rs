//! Windowless GPGPU (bead E2_HDL, `docs/proposal.md` §7.8): [`PrismHeadlessPlugin`].

use bevy::asset::AssetPlugin;
use bevy::camera::CameraPlugin;
use bevy::core_pipeline::CorePipelinePlugin;
use bevy::image::ImagePlugin;
use bevy::mesh::MeshPlugin;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::window::{ExitCondition, WindowPlugin};

/// Rendering and Prism without a window, on top of `MinimalPlugins`:
///
/// ```no_run
/// use bevy::prelude::*;
/// use bevy_prism::prelude::*;
///
/// App::new().add_plugins((MinimalPlugins, PrismHeadlessPlugin)).run();
/// ```
///
/// Adds (only what is still missing) `WindowPlugin` with no primary window and without exiting
/// when there are no windows, `AssetPlugin`, `ImagePlugin`, `MeshPlugin`, `CameraPlugin`,
/// `RenderPlugin`, `CorePipelinePlugin` and Prism's compute plugins (shader, GPU, compute and
/// `prism_std`). There are no cameras and no `Core3d`: kernels in the global stages
/// (`FrameStart`/`FrameEnd`) run; per-view stages have no view to run in. Readback, recovery and
/// `GpuCapabilities` work as in an app with a window.
///
/// Without a GPU adapter, the `RenderPlugin` does not create the render world; the
/// `ComputeFallback` policy decides (default: warning).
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
        // The `RenderPlugin` expects `Assets<Mesh>` (fallback mesh created in `finish`) and the
        // `CameraPlugin`'s `ClearColor` (view preparation, even without cameras).
        if !app.is_plugin_added::<MeshPlugin>() {
            app.add_plugins(MeshPlugin);
        }
        if !app.is_plugin_added::<CameraPlugin>() {
            app.add_plugins(CameraPlugin);
        }
        if !app.is_plugin_added::<RenderPlugin>() {
            app.add_plugins(RenderPlugin::default());
        }
        // Submits the `RenderGraph`'s command buffers (`submit_pending_command_buffers`); without
        // it, kernel dispatches are recorded but never sent to the GPU.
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
