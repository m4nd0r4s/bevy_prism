//! Única crate que toca APIs internas/instáveis do Bevy (alvo: **Bevy 0.20.1**).
//!
//! Todas as outras crates do Prism acessam o Bevy de baixo nível só através destes módulos.
//! Ao migrar para uma nova versão do Bevy, esta é a crate a reescrever.
//! Ver `docs/phase-1-design.md` §1.

#[cfg(feature = "dev_tools")]
pub mod debug_overlay;
pub mod dynamic_material;
pub mod error;
pub mod instance_array;
pub mod instanced_material;
pub mod material;
#[cfg(feature = "2d")]
pub mod material2d;
pub mod mesh_render;
pub mod pipelines;
pub mod post;
pub mod prewarm;
pub mod readback;
pub mod render;
pub mod schedule;
pub mod shader;
