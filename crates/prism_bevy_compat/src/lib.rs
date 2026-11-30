//! The only crate that touches Bevy's internal/unstable APIs (target: **Bevy 0.20.1**).
//!
//! Every other Prism crate reaches low-level Bevy only through these modules.
//! When migrating to a new Bevy release, this is the crate to rewrite.
//! See `docs/phase-1-design.md` §1.

#[cfg(feature = "dev_tools")]
pub mod debug_overlay;
pub mod dynamic_material;
#[cfg(feature = "2d")]
pub mod dynamic_material2d;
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
