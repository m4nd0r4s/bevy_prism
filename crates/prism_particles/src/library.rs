//! The WESL block library `bevy_prism::particles::*`, registered by
//! [`PrismParticlesPlugin`](crate::PrismParticlesPlugin): particle modules import it like any
//! other Prism WESL module, with nothing from Bevy.
//!
//! | Module | Contents |
//! |---|---|
//! | `bevy_prism::particles::random` | `hash_seed`; `random` ([0, 1)), `random_range`; `random2/3/4` (components in [-1, 1]); `random_direction`, `random_in_sphere`, `random_in_disc` |
//! | `bevy_prism::particles::math` | `remap`, `remap_clamped`, `saturate`; `smooth_damp`, `smooth_damp3` (exponential, frame-rate independent); `hsv_to_rgb`; `rotate_around_axis` |
//! | `bevy_prism::particles::shape` | `ShapeSample { position, direction }`; `point`, `sphere`, `hemisphere`, `cone`, `box_volume`, `box_surface`, `circle`, `disc`, `torus`, `line`; `triangle_point`, `triangle_normal` (the pure parts of the mesh-surface sampler, which is generated per module: see [`crate::mesh_surface`]) |
//! | `bevy_prism::particles::forces` | `gravity`, `drag` (exponential), `linear_drag`; accelerations `vortex`, `attractor`, `turbulence`, `curl_noise` (uses `bevy_prism::noise::perlin4`); `field_weight` and `field_acceleration` (one world force field; the module's generated `wind(pos, vel, time)` sums them) |
//! | `bevy_prism::particles::collide` | `Contact { hit, point, normal }` and `contact(collider, p0, p1, radius)`: a particle's path against one analytic collider (sphere, box, capsule, plane), continuous |
//! | `bevy_prism::particles::grid` | `cell_coord`, `cell_index`: the cell mapping of the neighbours grid |
//! | `bevy_prism::particles::over_life` | `lut_coord`, `curve_sample`, `gradient_sample` (the tables of `#[curve]`/`#[gradient]`); `fade_in_out`, `scale_in_out`; `flipbook_frame`, `flipbook_frame_over_life` |
//! | `bevy_prism::particles::orient` | `spin`, `face_velocity` (billboard angle), `align_to_axis`, `face_velocity_quat` (quaternions, xyzw) |
//! | `bevy_prism::particles::view` | `sphere_in_view`: a bounding sphere against a view's frustum (the per-view culling of the draw kernels) |
//! | `bevy_prism::particles::draw` | the particle vertex hooks: `billboard`, `billboard_rotated`, `stretched`, `oriented`, `mesh`, `ribbon`, and `particle_extras` / `particle_attrs` |
//! | `bevy_prism::particles::types` | the GPU types (`Particle`, `ParticleCore`, `ParticleLook`, `KeyId`) |
//!
//! Blocks are plain pure functions, not a framework: they compose with normal WESL, take vectors
//! and scalars (never a layout's struct, which WESL cannot abstract over), and are checked on the
//! GPU against CPU references (`tests/blocks.rs`). The signatures follow the same policy as the
//! rest of the Prism library: adding is compatible, renaming or changing one needs a new module
//! version. The world force-field `wind` is generated per module (a WESL library cannot see a
//! module's uniforms), like the mesh-surface sampler (a `#[mesh_sampler]` field,
//! [`crate::mesh_surface`]).

use bevy::prelude::*;
use prism_shader::GeneratedModulesAppExt;

/// `(module, source)` of each library module.
pub const LIBRARY: &[(&str, &str)] = &[
    (
        "bevy_prism::particles::random",
        include_str!("wesl/lib/random.wesl"),
    ),
    (
        "bevy_prism::particles::math",
        include_str!("wesl/lib/math.wesl"),
    ),
    (
        "bevy_prism::particles::shape",
        include_str!("wesl/lib/shape.wesl"),
    ),
    (
        "bevy_prism::particles::forces",
        include_str!("wesl/lib/forces.wesl"),
    ),
    (
        "bevy_prism::particles::collide",
        include_str!("wesl/lib/collide.wesl"),
    ),
    (
        "bevy_prism::particles::grid",
        include_str!("wesl/lib/grid.wesl"),
    ),
    (
        "bevy_prism::particles::over_life",
        include_str!("wesl/lib/over_life.wesl"),
    ),
    (
        "bevy_prism::particles::orient",
        include_str!("wesl/lib/orient.wesl"),
    ),
    (
        "bevy_prism::particles::view",
        include_str!("wesl/lib/view.wesl"),
    ),
    (
        "bevy_prism::particles::draw",
        include_str!("wesl/draw.wesl"),
    ),
];

/// `(module, sidecar)`: the `.nodes.ron` of the [`LIBRARY`] modules that have one (the helpers
/// that are not nodes of the shader graph, docs/shader-graph-proposal.md §3.2).
pub const LIBRARY_NODES: &[(&str, &str)] = &[
    (
        "bevy_prism::particles::forces",
        include_str!("wesl/lib/forces.nodes.ron"),
    ),
    (
        "bevy_prism::particles::collide",
        include_str!("wesl/lib/collide.nodes.ron"),
    ),
    (
        "bevy_prism::particles::grid",
        include_str!("wesl/lib/grid.nodes.ron"),
    ),
    (
        "bevy_prism::particles::over_life",
        include_str!("wesl/lib/over_life.nodes.ron"),
    ),
    (
        "bevy_prism::particles::view",
        include_str!("wesl/lib/view.nodes.ron"),
    ),
    (
        "bevy_prism::particles::draw",
        include_str!("wesl/draw.nodes.ron"),
    ),
];

/// Registers the [`LIBRARY`] modules (idempotent) and their [`LIBRARY_NODES`] sidecars.
pub(crate) fn register(app: &mut App) {
    for (module, source) in LIBRARY {
        app.register_wesl_module(module, *source);
    }
    for (module, ron) in LIBRARY_NODES {
        app.register_wesl_sidecar(module, *ron);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_modules_only_import_the_prism_library() {
        for (module, source) in LIBRARY {
            assert!(module.starts_with("bevy_prism::"));
            for line in source
                .lines()
                .filter(|l| l.trim_start().starts_with("import"))
            {
                assert!(
                    line.contains("bevy_prism::"),
                    "{module}: import outside the library: {line}"
                );
            }
        }
    }
}
