//! The WESL libraries of Prism as text, for the tests of a crate that does not depend on Bevy:
//! `include_str!` of the files that `prism_shader`, `prism_bevy_compat`, `prism_material` and
//! `prism_particles` register as `bevy_prism::*` modules, with their `.nodes.ron` sidecars.
//! `prism_asset` and `bevy_prism` check the same tables against the real `LIBRARY` constants.

use prism_nodes::NodeLibrary;

/// `(module, WESL source, sidecar)`.
pub type Source = (&'static str, &'static str, Option<&'static str>);

macro_rules! wesl {
    ($module:expr, $path:expr) => {
        (
            $module,
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../", $path, ".wesl")),
            None,
        )
    };
    ($module:expr, $path:expr, sidecar) => {
        (
            $module,
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../", $path, ".wesl")),
            Some(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../",
                $path,
                ".nodes.ron"
            ))),
        )
    };
}

/// The seven modules of `prism_shader::LIBRARY`.
pub const SHADER: &[Source] = &[
    wesl!("bevy_prism::math", "prism_shader/src/wesl/lib/math"),
    wesl!(
        "bevy_prism::random",
        "prism_shader/src/wesl/lib/random",
        sidecar
    ),
    wesl!(
        "bevy_prism::color",
        "prism_shader/src/wesl/lib/color",
        sidecar
    ),
    wesl!(
        "bevy_prism::noise",
        "prism_shader/src/wesl/lib/noise",
        sidecar
    ),
    wesl!("bevy_prism::sdf", "prism_shader/src/wesl/lib/sdf"),
    wesl!("bevy_prism::uv", "prism_shader/src/wesl/lib/uv"),
    wesl!(
        "bevy_prism::scene::math",
        "prism_shader/src/wesl/lib/scene_math"
    ),
];

/// `bevy_prism::scene` and `bevy_prism::light_std`.
pub const COMPAT: &[Source] = &[
    wesl!(
        "bevy_prism::scene",
        "prism_bevy_compat/src/wesl/scene",
        sidecar
    ),
    wesl!("bevy_prism::post", "prism_bevy_compat/src/wesl/post"),
    wesl!(
        "bevy_prism::light_std",
        "prism_bevy_compat/src/wesl/light_std",
        sidecar
    ),
];

/// `bevy_prism::shading::*`.
pub const SHADING: &[Source] = &[
    wesl!(
        "bevy_prism::shading::brdf",
        "prism_material/src/wesl/shading/brdf"
    ),
    wesl!(
        "bevy_prism::shading::toon",
        "prism_material/src/wesl/shading/toon"
    ),
    wesl!(
        "bevy_prism::shading::foliage",
        "prism_material/src/wesl/shading/foliage"
    ),
    wesl!(
        "bevy_prism::shading::cloth",
        "prism_material/src/wesl/shading/cloth"
    ),
];

/// The block library `bevy_prism::particles::*` (without `draw`, the vertex hooks).
pub const PARTICLES: &[Source] = &[
    wesl!(
        "bevy_prism::particles::random",
        "prism_particles/src/wesl/lib/random"
    ),
    wesl!(
        "bevy_prism::particles::math",
        "prism_particles/src/wesl/lib/math"
    ),
    wesl!(
        "bevy_prism::particles::shape",
        "prism_particles/src/wesl/lib/shape"
    ),
    wesl!(
        "bevy_prism::particles::forces",
        "prism_particles/src/wesl/lib/forces",
        sidecar
    ),
    wesl!(
        "bevy_prism::particles::collide",
        "prism_particles/src/wesl/lib/collide",
        sidecar
    ),
    wesl!(
        "bevy_prism::particles::grid",
        "prism_particles/src/wesl/lib/grid",
        sidecar
    ),
    wesl!(
        "bevy_prism::particles::over_life",
        "prism_particles/src/wesl/lib/over_life",
        sidecar
    ),
    wesl!(
        "bevy_prism::particles::orient",
        "prism_particles/src/wesl/lib/orient"
    ),
    wesl!(
        "bevy_prism::particles::view",
        "prism_particles/src/wesl/lib/view",
        sidecar
    ),
];

/// Every table, in registration order.
pub fn all() -> Vec<Source> {
    [SHADER, COMPAT, SHADING, PARTICLES].concat()
}

/// A library with every module scanned.
pub fn scan(sources: &[Source]) -> NodeLibrary {
    let mut lib = NodeLibrary::empty();
    for (module, source, sidecar) in sources {
        lib.scan_module(module, source, *sidecar)
            .unwrap_or_else(|e| panic!("{module}: {e}"));
    }
    lib
}
