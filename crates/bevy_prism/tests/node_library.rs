//! The coverage test of the shader graph's node library (proposal §3.2, prism-c9z.3: "every std
//! function is available as a node"), over the **real constants** of the crates: every `fn` of
//! `prism_shader::library::LIBRARY`, of the particle block library, of `bevy_prism::scene`,
//! `bevy_prism::light_std` and `bevy_prism::shading::*` is a node (`/// @node` or a sidecar
//! entry), hidden (`hide`), or skipped on purpose (a signature the graph cannot hold). A new
//! function that is none of them fails the build.
//!
//! The same check runs in `prism_nodes/tests/library.rs` over the files themselves; this one
//! fails when a module is added to a `LIBRARY` table without being scanned, and when the
//! sidecar table of a crate misses a module.
//!
//!   cargo test -p bevy_prism --test node_library -- --nocapture

use prism_nodes::{FnStatus, NodeLibrary};

fn sidecar<'a>(table: &'a [(&str, &str)], module: &str) -> Option<&'a str> {
    table.iter().find(|(m, _)| *m == module).map(|(_, s)| *s)
}

#[test]
fn every_function_of_the_real_libraries_is_a_node_hidden_or_skipped_on_purpose() {
    use bevy_prism::{material, particles, shader};
    // `(module, source, sidecar)` of every library module, from the crates' own tables.
    let mut modules: Vec<(String, String, Option<String>)> = Vec::new();
    for (m, s) in shader::library::LIBRARY {
        modules.push((
            m.to_string(),
            s.to_string(),
            sidecar(shader::library::LIBRARY_NODES, m).map(String::from),
        ));
    }
    for (m, s) in particles::library::LIBRARY {
        modules.push((
            m.to_string(),
            s.to_string(),
            sidecar(particles::library::LIBRARY_NODES, m).map(String::from),
        ));
    }
    for (m, s) in material::shading::SHADING_MODULES {
        modules.push((m.to_string(), s.to_string(), None));
    }
    // The compat crate is not re-exported: its constants are reached through `prism_material`.
    modules.push((
        "bevy_prism::scene".into(),
        prism_bevy_compat::material::SCENE_WESL.into(),
        Some(prism_bevy_compat::material::SCENE_NODES.into()),
    ));
    modules.push((
        prism_bevy_compat::post::POST_MODULE.into(),
        prism_bevy_compat::post::POST_WESL.into(),
        None,
    ));
    modules.push((
        "bevy_prism::light_std".into(),
        prism_bevy_compat::material::LIGHT_STD_WESL.into(),
        Some(prism_bevy_compat::material::LIGHT_STD_NODES.into()),
    ));

    let mut lib = NodeLibrary::empty();
    let mut problems = Vec::new();
    let (mut functions, mut nodes, mut hidden, mut skipped) = (0, 0, 0, 0);
    for (module, source, side) in &modules {
        let report = lib
            .scan_module(module, source, side.as_deref())
            .unwrap_or_else(|e| panic!("{e}"));
        for f in &report.functions {
            functions += 1;
            match &f.status {
                FnStatus::Node => nodes += 1,
                FnStatus::Hidden => hidden += 1,
                FnStatus::Skipped(_) => skipped += 1,
                FnStatus::EntryPoint => {}
                FnStatus::Uncovered => problems.push(format!(
                    "{module}::{} (line {}): no `/// @node`, no sidecar entry, not in `hide`",
                    f.name, f.line
                )),
            }
        }
        for n in &report.notes {
            if !n.message.starts_with("skipped:") {
                problems.push(format!("{module}: {n}"));
            }
        }
    }
    println!(
        "{} modules, {functions} functions: {nodes} nodes, {hidden} hidden, {skipped} skipped on purpose",
        modules.len()
    );
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    assert_eq!(lib.len(), nodes);

    // The counts of the proposal: 108 functions in the seven modules of `LIBRARY`, and 68
    // particle blocks (the nine modules of the block library; `draw` is the vertex hooks).
    let count = |prefix: &str, skip: &str| -> usize {
        modules
            .iter()
            .filter(|(m, ..)| m.starts_with(prefix) && !m.ends_with(skip))
            .map(|(m, ..)| lib.report(m).unwrap().functions.len())
            .sum()
    };
    assert!(
        shader::library::LIBRARY
            .iter()
            .map(|(m, _)| lib.report(m).unwrap().functions.len())
            .sum::<usize>()
            >= 108
    );
    assert_eq!(count("bevy_prism::particles::", "::draw"), 68);
}
