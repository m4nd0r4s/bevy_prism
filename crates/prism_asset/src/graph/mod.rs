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

mod hosts;
mod layout;
mod library;
mod loader;
mod registry;
mod reseed;
mod store;
mod systems;

pub use hosts::{GraphHosts, host_from_schema, host_ty};
pub use library::{
    LibraryProblem, NodeLibrary, NodeLibrarySettings, NodesSidecar, NodesSidecarLoader,
    RescanNodeRoots, library_problems, user_module, user_module_file,
};
pub use loader::{GraphLoadError, PgraphShaderLoader};
pub use registry::{GraphDiagnostics, GraphRegistry, Seen};
pub use reseed::{reseed_material, swap_materials};

pub(crate) use loader::path_key;
pub(crate) use store::gather;

use bevy::prelude::*;
use prism_shader::{GeneratedModules, GeneratedShaders, NodeSidecars, ShaderError};

/// Registers the `.pgraph` loader for `Shader`, flags `.pgraph` shaders for the no-op guard, adds
/// the diagnostics systems and the [`NodeLibrary`] (the built-in libraries, the folders of
/// [`NodeLibrarySettings`] and the modules the graphs import, hot reloaded).
/// [`DynamicSurfaceMaterialPlugin`](crate::DynamicSurfaceMaterialPlugin) and
/// `add_surface_material_asset` add it when it is missing; add it yourself **before** registering
/// a typed material whose `shader` is a graph with `add_surface_material` (the registration loads
/// the shader at once).
#[derive(Default)]
pub struct PgraphPlugin {
    library: Option<prism_nodes::NodeLibrary>,
}

impl PgraphPlugin {
    /// With the nodes of `library` added to the [`NodeLibrary`] at startup: signatures that no
    /// WESL text describes (a test, or a host that builds nodes in code). The built-in libraries
    /// and the roots are scanned as always.
    pub fn with_library(library: prism_nodes::NodeLibrary) -> Self {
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
        let library = app
            .world_mut()
            .get_resource_or_insert_with(NodeLibrary::with_builtin)
            .clone();
        if let Some(extra) = &self.library {
            library.insert_all(extra);
        }
        // What the other plugins registered before this one (the particle block library): a typed
        // host that names a graph loads it when it is registered, before `finish` runs.
        if let Some(modules) = app.world().get_resource::<GeneratedModules>() {
            library::scan_registered(
                &library,
                modules,
                app.world().get_resource::<NodeSidecars>(),
            );
        }
        app.world_mut()
            .get_resource_or_init::<GeneratedShaders>()
            .flag_extension("pgraph");
        crate::reload::ensure_plugin(app);
        app.init_resource::<GraphDiagnostics>()
            .init_resource::<GraphHosts>()
            .init_resource::<NodeLibrarySettings>()
            .init_resource::<library::RootFiles>()
            .init_resource::<library::RootHandles>()
            .add_message::<ShaderError>()
            .init_asset::<NodesSidecar>()
            .register_asset_loader(NodesSidecarLoader)
            .register_asset_loader(PgraphShaderLoader { registry, library })
            .add_message::<RescanNodeRoots>()
            .add_systems(Startup, library::list_roots)
            .add_systems(
                Update,
                (
                    library::list_roots.run_if(library::rescan_wanted),
                    library::load_root_files,
                )
                    .chain(),
            )
            .add_systems(
                PostUpdate,
                (
                    library::scan_registered_modules.run_if(library::registered_modules_changed),
                    library::scan_user_files,
                    library::reload_dependents,
                )
                    .chain()
                    .after(bevy::asset::AssetEventSystems),
            )
            .add_systems(
                PostUpdate,
                (
                    systems::raise_graph_diagnostics,
                    systems::raise_library_problems,
                    hosts::sync_post_hosts,
                    hosts::check_graph_hosts,
                )
                    .chain()
                    .after(bevy::asset::AssetEventSystems),
            )
            .add_systems(Last, systems::map_shader_errors);
    }

    fn finish(&self, app: &mut App) {
        // Everything the other plugins registered while they were built (the particle blocks, a
        // game's modules): scanned before the first frame.
        let library = app.world().resource::<NodeLibrary>().clone();
        if let Some(modules) = app.world().get_resource::<GeneratedModules>() {
            library::scan_registered(
                &library,
                modules,
                app.world().get_resource::<NodeSidecars>(),
            );
        }
    }
}

pub(crate) use systems::chain_graph;
