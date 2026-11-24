//! Schedules e conjuntos de sistemas do render do Bevy usados pelo Prism (ver
//! `docs/fase-1-design.md` §1 e a tabela de estágios em `docs/fase-0.md` §3.2).
//!
//! - [`RenderGraph`]: schedule raiz do frame de render; os estágios globais (`FrameStart`,
//!   `FrameEnd`) são registrados aqui, antes ou depois de [`camera_driver`].
//! - [`Core3d`]/[`Core2d`]: schedules por câmera; os estágios por view usam
//!   [`Core3dSystems`]/[`Core2dSystems`].
//! - [`tonemapping`]: sistema do tonemapping (no `PostProcess` do `Core3d`/`Core2d`); o estágio
//!   `PostProcess` do Prism roda `.before(tonemapping)`, como o `FullscreenMaterial`.
//! - [`RenderStartup`]: roda na inicialização **e de novo depois de um recover** do device
//!   (regra 1 da fase-0 §3.4): todo recurso de GPU do Prism nasce aqui ou é recriado por frame.

pub use bevy::core_pipeline::schedule::{
    Core2d, Core2dSystems, Core3d, Core3dSystems, camera_driver,
};
pub use bevy::core_pipeline::tonemapping::tonemapping;
pub use bevy::render::renderer::{RenderGraph, RenderGraphSystems};
pub use bevy::render::{ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};
