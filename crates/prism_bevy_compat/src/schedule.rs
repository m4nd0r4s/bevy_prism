//! Schedules e conjuntos de sistemas do render do Bevy usados pelo Prism (ver
//! `docs/phase-1-design.md` §1 e a tabela de estágios em `docs/phase-0.md` §3.2).
//!
//! - [`RenderGraph`]: schedule raiz do frame de render; os estágios globais (`FrameStart`,
//!   `FrameEnd`) são registrados aqui, antes ou depois de [`camera_driver`].
//! - [`Core3d`]/[`Core2d`]: schedules por câmera; os estágios por view usam
//!   [`Core3dSystems`]/[`Core2dSystems`].
//! - [`tonemapping`]: sistema do tonemapping (no `PostProcess` do `Core3d`/`Core2d`); o estágio
//!   `PostProcess` do Prism roda `.before(tonemapping)`, como o `FullscreenMaterial`.
//! - [`RenderStartup`]: roda na inicialização **e de novo depois de um recover** do device
//!   (regra 1 da phase-0 §3.4): todo recurso de GPU do Prism nasce aqui ou é recriado por frame.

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

/// Ordena `systems` (no [`Core3d`]) **antes** dos shadow passes do Bevy 0.20.1
/// (`docs/phase-3-design.md` A9, §3.7): `per_view_shadow_pass` (luz direcional, na execução do
/// `Core3d` da câmera) e `shared_shadow_pass` (luzes pontuais e spot, cada uma numa execução do
/// `Core3d` de uma view auxiliar, antes das câmeras), nas variantes early e late. O Bevy só os
/// ordena contra a construção dos parâmetros indiretos (`bevy_pbr/lib.rs:411-430`), não contra
/// `Core3dSystems::Prepass`; sem estas arestas, o executor `BeforePrepass` do Prism pode rodar
/// depois das sombras e um material que lê um buffer de compute no `vertex()` projeta a sombra
/// do frame anterior.
///
/// Sem o `PbrPlugin` os sistemas não existem e as arestas não fazem nada.
pub fn before_shadow_passes<M>(
    systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
) -> ScheduleConfigs<ScheduleSystem> {
    systems
        .before(per_view_shadow_pass::<EARLY_SHADOW_PASS>)
        .before(per_view_shadow_pass::<LATE_SHADOW_PASS>)
        .before(shared_shadow_pass::<EARLY_SHADOW_PASS>)
        .before(shared_shadow_pass::<LATE_SHADOW_PASS>)
}
