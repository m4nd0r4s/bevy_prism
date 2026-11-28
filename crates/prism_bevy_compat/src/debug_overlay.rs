//! Overlay de buffers do renderer do `bevy_dev_tools` (`RenderDebugOverlayPlugin`, B14):
//! profundidade, normais, motion vectors e G-buffer do deferred, por cima dos modos de
//! visualização do Prism (`docs/phase-4-design.md` §4.5, prism-sjr.31). Só com a feature
//! `dev_tools` (puxa `bevy_ui`/texto; ligada pela feature `inspector` do `bevy_prism`).

use bevy::core_pipeline::prepass::{
    DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass,
};
use bevy::dev_tools::render_debug::{
    GlobalRenderDebugOverlay, RenderDebugMode, RenderDebugOverlay, RenderDebugOverlayPlugin,
};
use bevy::prelude::*;

/// Um modo do overlay (o tipo do Prism; o do Bevy fica aqui dentro).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlayMode {
    /// Profundidade (prepass ou deferred).
    Depth,
    /// Normais da view (prepass de normais ou deferred).
    Normal,
    /// Motion vectors.
    MotionVectors,
    /// G-buffer do deferred.
    Deferred,
    /// Cor base do deferred.
    DeferredBaseColor,
    /// Emissivo do deferred.
    DeferredEmissive,
    /// Metálico/rugosidade do deferred.
    DeferredMetallicRoughness,
}

impl OverlayMode {
    /// Todos, na ordem do ciclo.
    pub const ALL: [Self; 7] = [
        Self::Depth,
        Self::Normal,
        Self::MotionVectors,
        Self::Deferred,
        Self::DeferredBaseColor,
        Self::DeferredEmissive,
        Self::DeferredMetallicRoughness,
    ];

    /// Nome curto.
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

    /// A câmera tem o prepass que o modo precisa?
    fn supported(self, depth: bool, normal: bool, motion: bool, deferred: bool) -> bool {
        match self {
            Self::Depth => depth || deferred,
            Self::Normal => normal || deferred,
            Self::MotionVectors => motion,
            _ => deferred,
        }
    }
}

/// O overlay ligado agora (`None` = desligado). Mude com [`set_overlay`].
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CurrentOverlay(pub Option<OverlayMode>);

/// Registra o `RenderDebugOverlayPlugin` do Bevy (sem as teclas F1/F2 dele).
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

/// Os modos que alguma câmera suporta (pelos prepasses dela), na ordem do ciclo.
pub fn supported_modes(world: &mut World) -> Vec<OverlayMode> {
    let mut q = world.query_filtered::<CameraPrepasses, With<Camera>>();
    let cams: Vec<_> = q.iter(world).map(|c| (c.2, c.3, c.4, c.5)).collect();
    OverlayMode::ALL
        .into_iter()
        .filter(|m| cams.iter().any(|&(d, n, mv, df)| m.supported(d, n, mv, df)))
        .collect()
}

/// Liga o overlay em `mode` (`None` desliga). Vale para as câmeras com o prepass do modo.
pub fn set_overlay(world: &mut World, mode: Option<OverlayMode>) {
    world.insert_resource(CurrentOverlay(mode));
}

/// Põe o `RenderDebugOverlay` nas câmeras quando o modo muda (e nas câmeras novas).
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
