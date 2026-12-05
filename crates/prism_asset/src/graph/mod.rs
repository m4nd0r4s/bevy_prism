//! The shader graph in `prism_asset` (proposal §2.9, session G1; `graph` feature).
//!
//! `.pgraph` is a **shader source**. Three ways to use one, sharing one compile:
//!
//! | You write | What loads | Layout from |
//! |---|---|---|
//! | `#[material(shader = "materials/rock.pgraph")]` on a Rust type | the file as a `Shader` ([`PgraphShaderLoader`]) | the Rust type (`host: Some("rock")`) |
//! | `asset_server.load::<DynamicSurfaceMaterial>("materials/rock.pgraph")` | the file as a material ([`DynamicMatLoader`](crate::dynamic::DynamicMatLoader)) | the graph's `properties` |
//! | `( graph: "materials/rock.pgraph", params: (moss_amount: 0.9) )` in a `.mat.ron` | an instance of the graph with overrides | the graph's `properties` |
//!
//! **One loader per asset type.** `Shader` has [`PgraphShaderLoader`] (it claims the extension
//! `pgraph`); `DynamicSurfaceMaterial` has the existing `DynamicMatLoader`, which branches on the
//! path (`.pgraph`, `.mat.ron`) and handles `graph:`. Bevy picks a loader by the requested type
//! first and the extension second, so the order the plugins were added in never decides which
//! loader runs (prism-c9z.23); a hosted graph (`host: Some(..)`) asked for as a material is an
//! error that says to use it as the type's shader.
//!
//! **Hot reload.** Editing a graph is one reload of each asset type that uses it. A change that
//! leaves the generated text alone (a moved node, a comment, a param default, the echo of an own
//! save) is dropped by the [no-op guard](prism_shader::drop_noop_shader_events) before the gate
//! and the render world see it: 0 pipelines are rebuilt (prism-c9z.26).
//!
//! **Errors.** Everything the compiler finds is a [`GraphDiagnostic`](prism_nodes::GraphDiagnostic)
//! (code, node, port, file:line, help): kept in [`GraphDiagnostics`] and raised as a
//! [`ShaderError`] that points at the node's line in the `.pgraph`, so the Errors panel, the
//! overlay and "Open ..." work unchanged. An error of the generated WESL that a later stage finds
//! (the gate, naga, the binding validation) keeps its generated `file:line` in the `ShaderError`
//! and is mapped to a node through the source map into [`GraphDiagnostics`]; naga's validation
//! errors only name the function, so every type error comes from the compiler's own pass.

mod layout;
mod loader;
mod registry;
mod systems;

pub use loader::{GraphLoadError, PgraphShaderLoader};
pub use registry::{GraphDiagnostics, GraphRegistry, Seen};

pub(crate) use loader::path_key;

use std::sync::Arc;

use bevy::prelude::*;
use prism_nodes::NodeLibrary;
use prism_shader::{GeneratedShaders, ShaderError};

/// Registers the `.pgraph` loader for `Shader`, flags `.pgraph` shaders for the no-op guard and
/// adds the diagnostics systems. [`DynamicSurfaceMaterialPlugin`](crate::DynamicSurfaceMaterialPlugin)
/// and `add_surface_material_asset` add it when it is missing; add it yourself **before**
/// registering a typed material whose `shader` is a graph with `add_surface_material` (the
/// registration loads the shader at once).
#[derive(Default)]
pub struct PgraphPlugin {
    library: Option<NodeLibrary>,
}

impl PgraphPlugin {
    /// With `library` as the signatures `Call` nodes may name, instead of
    /// [`NodeLibrary::builtin`] (the seam of the G2 scanner).
    pub fn with_library(library: NodeLibrary) -> Self {
        Self {
            library: Some(library),
        }
    }
}

impl Plugin for PgraphPlugin {
    fn build(&self, app: &mut App) {
        let registry = app
            .world_mut()
            .get_resource_or_init::<GraphRegistry>()
            .clone();
        let library = Arc::new(self.library.clone().unwrap_or_else(NodeLibrary::builtin));
        app.world_mut()
            .get_resource_or_init::<GeneratedShaders>()
            .flag_extension("pgraph");
        app.init_resource::<GraphDiagnostics>()
            .add_message::<ShaderError>()
            .register_asset_loader(PgraphShaderLoader { registry, library })
            .add_systems(
                PostUpdate,
                systems::raise_graph_diagnostics.after(bevy::asset::AssetEventSystems),
            )
            .add_systems(Last, systems::map_shader_errors);
    }
}

pub(crate) use systems::chain_graph;
