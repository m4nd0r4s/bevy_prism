//! Bevy render schedules and system sets used by Prism (see `docs/phase-1-design.md` §1 and
//! the stage table in `docs/phase-0.md` §3.2).
//!
//! - [`RenderGraph`]: root schedule of the render frame; the global stages (`FrameStart`,
//!   `FrameEnd`) are registered here, before or after [`camera_driver`].
//! - [`Core3d`]/[`Core2d`]: per-camera schedules; the per-view stages use
//!   [`Core3dSystems`]/[`Core2dSystems`].
//! - [`tonemapping`]: the tonemapping system (in the `PostProcess` of `Core3d`/`Core2d`); Prism's
//!   `PostProcess` stage runs `.before(tonemapping)`, like `FullscreenMaterial`.
//! - [`RenderStartup`]: runs at startup **and again after a device recover** (rule 1 of
//!   phase-0 §3.4): every Prism GPU resource is created here or recreated per frame.

pub use bevy::core_pipeline::schedule::{
    Core2d, Core2dSystems, Core3d, Core3dSystems, camera_driver,
};
pub use bevy::core_pipeline::tonemapping::tonemapping;
pub use bevy::render::renderer::{RenderGraph, RenderGraphSystems};
pub use bevy::render::{ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

use bevy::ecs::schedule::{IntoScheduleConfigs, ScheduleConfigs};
use bevy::ecs::system::ScheduleSystem;
pub use bevy::pbr::{
    EARLY_SHADOW_PASS, LATE_SHADOW_PASS, per_view_shadow_pass, shared_shadow_pass,
};

/// Orders `systems` (in [`Core3d`]) **before** Bevy 0.20.1's shadow passes
/// (`docs/phase-3-design.md` A9, §3.7): `per_view_shadow_pass` (directional light, in the
/// camera's `Core3d` run) and `shared_shadow_pass` (point and spot lights, each in a `Core3d` run
/// of an auxiliary view, before the cameras), in both the early and late variants. Bevy only
/// orders them against building the indirect parameters (`bevy_pbr/lib.rs:411-430`), not against
/// `Core3dSystems::Prepass`; without these edges, Prism's `BeforePrepass` executor may run after
/// the shadows, and a material that reads a compute buffer in `vertex()` casts the previous
/// frame's shadow.
///
/// Without `PbrPlugin` the systems don't exist and the edges do nothing.
pub fn before_shadow_passes<M>(
    systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
) -> ScheduleConfigs<ScheduleSystem> {
    systems
        .before(per_view_shadow_pass::<EARLY_SHADOW_PASS>)
        .before(per_view_shadow_pass::<LATE_SHADOW_PASS>)
        .before(shared_shadow_pass::<EARLY_SHADOW_PASS>)
        .before(shared_shadow_pass::<LATE_SHADOW_PASS>)
}
