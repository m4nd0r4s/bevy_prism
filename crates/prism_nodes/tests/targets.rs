//! The post and particle targets (proposal §3.4, session G8): text goldens of the example graphs
//! (each also composes and validates with naga in `prism_asset/tests/graph_targets.rs`), the
//! errors of every class the session adds, and the requirements check.

mod common;

use common::*;
use prism_nodes::{CompileOptions, Compiled, Graph, compile, parse};

/// The example graphs by the asset path they are loaded with.
const EXAMPLES: &[(&str, &str)] = &[
    ("post/vignette_graph.pgraph", "post_vignette_graph"),
    ("vfx/graph_embers.pgraph", "vfx_graph_embers"),
];

fn asset(path: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bevy_prism/assets")
        .join(path);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn compile_asset(path: &str) -> (Graph, Compiled) {
    let g = parse(&asset(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    let c = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: path.to_string(),
            ..Default::default()
        },
    );
    (g, c)
}

#[test]
fn the_example_graphs_are_canonical_and_golden() {
    for (path, name) in EXAMPLES {
        let (g, c) = compile_asset(path);
        // `PRISM_UPDATE_GOLDEN=1` also rewrites the example graph in canonical form.
        if update() {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../bevy_prism/assets")
                .join(path);
            std::fs::write(p, prism_nodes::write(&g)).unwrap();
        }
        let text = asset(path);
        assert_eq!(prism_nodes::write(&g), text, "{path} is not canonical");
        assert!(c.ok(), "{path}: {:?}", c.diagnostics);
        assert_golden(&format!("g8/{name}.wesl"), &c.wesl);
    }
}
