//! Renderer buffer overlay from `bevy_dev_tools` (`RenderDebugOverlayPlugin`, B14): depth,
//! normals, motion vectors and the deferred G-buffer, on top of Prism's view modes
//! (`docs/phase-4-design.md` §4.5, prism-sjr.31). Only with the `dev_tools` feature (pulls in
//! `bevy_ui`/text; enabled by the `inspector` feature of `bevy_prism`).

use bevy::core_pipeline::prepass::{
    DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass,
};
use bevy::dev_tools::render_debug::{
    GlobalRenderDebugOverlay, RenderDebugMode, RenderDebugOverlay, RenderDebugOverlayPlugin,
};
use bevy::prelude::*;

/// An overlay mode (Prism's type; Bevy's stays inside this module).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlayMode {
    /// Depth (prepass or deferred).
    Depth,
    /// View-space normals (normal prepass or deferred).
    Normal,
    /// Motion vectors.
    MotionVectors,
    /// Deferred G-buffer.
    Deferred,
    /// Deferred base color.
    DeferredBaseColor,
    /// Deferred emissive.
    DeferredEmissive,
    /// Deferred metallic/roughness.
    DeferredMetallicRoughness,
}

impl OverlayMode {
    /// All of them, in cycle order.
    pub const ALL: [Self; 7] = [
        Self::Depth,
        Self::Normal,
        Self::MotionVectors,
        Self::Deferred,
        Self::DeferredBaseColor,
        Self::DeferredEmissive,
        Self::DeferredMetallicRoughness,
    ];

    /// Short name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Depth => "depth",
            Self::Normal => "normal (view)",
            Self::MotionVectors => "motion_vectors",
            Self::Deferred => "deferred",
            Self::DeferredBaseColor => "deferred_base_color",
            Self::DeferredEmissive => "deferred_emissive",
            Self::DeferredMetallicRoughness => "deferred_metallic_roughness",
        }
    }

    fn bevy(self) -> RenderDebugMode {
        match self {
            Self::Depth => RenderDebugMode::Depth,
            Self::Normal => RenderDebugMode::Normal,
            Self::MotionVectors => RenderDebugMode::MotionVectors,
            Self::Deferred => RenderDebugMode::Deferred,
            Self::DeferredBaseColor => RenderDebugMode::DeferredBaseColor,
            Self::DeferredEmissive => RenderDebugMode::DeferredEmissive,
            Self::DeferredMetallicRoughness => RenderDebugMode::DeferredMetallicRoughness,
        }
    }

    /// Does the camera have the prepass this mode needs?
    fn supported(self, depth: bool, normal: bool, motion: bool, deferred: bool) -> bool {
        match self {
            Self::Depth => depth || deferred,
            Self::Normal => normal || deferred,
            Self::MotionVectors => motion,
            _ => deferred,
        }
    }
}

/// The overlay currently on (`None` = off). Change it with [`set_overlay`].
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CurrentOverlay(pub Option<OverlayMode>);

/// Registers Bevy's `RenderDebugOverlayPlugin` (without its F1/F2 keys).
pub struct PrismDebugOverlayPlugin;

impl Plugin for PrismDebugOverlayPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<RenderDebugOverlayPlugin>() {
            app.add_plugins(RenderDebugOverlayPlugin);
        }
        app.init_resource::<CurrentOverlay>()
            .add_systems(PostUpdate, apply_overlay);
    }
}

type CameraPrepasses = (
    Entity,
    Option<&'static RenderDebugOverlay>,
    Has<DepthPrepass>,
    Has<NormalPrepass>,
    Has<MotionVectorPrepass>,
    Has<DeferredPrepass>,
);

/// The modes some camera supports (by its prepasses), in cycle order.
pub fn supported_modes(world: &mut World) -> Vec<OverlayMode> {
    let mut q = world.query_filtered::<CameraPrepasses, With<Camera>>();
    let cams: Vec<_> = q.iter(world).map(|c| (c.2, c.3, c.4, c.5)).collect();
    OverlayMode::ALL
        .into_iter()
        .filter(|m| cams.iter().any(|&(d, n, mv, df)| m.supported(d, n, mv, df)))
        .collect()
}

/// Turns the overlay on in `mode` (`None` turns it off). Applies to cameras with the mode's prepass.
pub fn set_overlay(world: &mut World, mode: Option<OverlayMode>) {
    world.insert_resource(CurrentOverlay(mode));
}

/// Puts `RenderDebugOverlay` on the cameras when the mode changes (and on new cameras).
fn apply_overlay(
    current: Res<CurrentOverlay>,
    mut global: ResMut<GlobalRenderDebugOverlay>,
    cameras: Query<CameraPrepasses, With<Camera>>,
    mut commands: Commands,
) {
    let mode = current.0;
    let want_global = GlobalRenderDebugOverlay {
        enabled: false,
        mode: mode.map_or(RenderDebugMode::Depth, OverlayMode::bevy),
        opacity: 1.0,
    };
    if *global != want_global {
        *global = want_global;
    }
    for (e, existing, d, n, mv, df) in &cameras {
        let enabled = mode.is_some_and(|m| m.supported(d, n, mv, df));
        let want = RenderDebugOverlay {
            enabled,
            mode: mode.map_or(RenderDebugMode::Depth, OverlayMode::bevy),
            opacity: 1.0,
        };
        if existing != Some(&want) {
            commands.entity(e).insert(want);
        }
    }
}
