//! The WESL library `bevy_prism::*` (`docs/phase-3-design.md` §5.2), registered by
//! [`PrismShaderPlugin`](crate::PrismShaderPlugin): kernels and materials import it the same
//! way, with nothing from Bevy.
//!
//! | Module | Contents |
//! |---|---|
//! | `bevy_prism::math` | `PI`, `TAU`, `HALF_PI`, `INV_PI`; `remap`, `remap01`, `saturate3`, `inverse_lerp`, `smootherstep`, `posterize`; `rotate2`, `rotate_x/y/z`, `rotate_axis`, `rotation_y`; `quat_mul`, `quat_rotate`, `quat_from_axis_angle`; `look_at`, `tangent_basis`; `length_squared`, `project`, `inverse3`, `inverse_transform_point/direction` |
//! | `bevy_prism::random` | `pcg`, `pcg2d`, `pcg3d`, `pcg4d`, `xxhash32`, `xxhash32_2`; `hash_f32`, `rand_f32` (advances the state), `hash21`, `hash22`, `hash33`; `rand_unit_sphere`, `rand_unit_disk`, `rand_cosine_hemisphere` |
//! | `bevy_prism::color` | `srgb_to_linear`, `linear_to_srgb`; `linear_to_oklab`, `oklab_to_linear`, `oklab_to_oklch`, `oklch_to_oklab`; `rgb_to_hsv`, `hsv_to_rgb`; `luminance` (Rec. 709); `blackbody`; `oklab_mix`, `blend_multiply/screen/overlay/soft_light/add/subtract/difference/darken/lighten` |
//! | `bevy_prism::noise` | `value2/3`, `perlin2/3/4`, `simplex2/3/4` (~[-1, 1]; the 4th axis is usually time); `worley2/3 -> vec2` (F1, F2); `fbm2/3`, `ridged2/3` (`p, octaves: i32, lacunarity, gain`); `curl2`, `curl3`; `domain_warp2`; `cell_hash2/3/4`, `cell_grad2/3/4` |
//! | `bevy_prism::sdf` | 2D: `sd_circle`, `sd_box2`, `sd_round_box2`, `sd_segment`; 3D: `sd_sphere`, `sd_box`, `sd_round_box`, `sd_capsule`, `sd_torus`, `sd_cylinder`, `sd_plane`; `op_union`, `op_subtract`, `op_intersect`, `op_smooth_*`, `op_round`, `op_onion`; `sdf_normal_from_samples` |
//! | `bevy_prism::scene::math` | `DEPTH_NONE`; `ndc_from_uv`, `uv_from_ndc`, `perspective_near`, `linear_depth(ndc_z, near)`, `world_position(world_from_clip, uv, ndc_z)`, `project(clip_from_world, p) -> (uv, ndc_z)` (Phase 5 §3.1; the materials' `bevy_prism::scene` lives in `prism_material`) |
//! | `bevy_prism::uv` | `triplanar_weights`, `triplanar_sample[_level]`, `triplanar_normal[_level]`; `parallax_offset`, `parallax_occlusion`; `flipbook_uv`, `flipbook_blend[_level]`; `polar`, `rotate_uv`, `tile_uv`, `tiling_offset`; `unpack_normal`, `normal_strength`, `normal_blend_rnm/whiteout`, `normal_from_gradient`, `normal_from_height` |
//!
//! ```wesl
//! import bevy_prism::math::{TAU, rotate_y};
//! import bevy_prism::random::{pcg, rand_f32};
//! import bevy_prism::color::{hsv_to_rgb, srgb_to_linear};
//! import bevy_prism::noise::{fbm3, worley2};
//! import bevy_prism::sdf::{sd_box, op_smooth_union};
//! import bevy_prism::uv::triplanar_sample;
//! ```
//!
//! Every function is annotated for the shader graph (`/// @node(..)`, docs/shader-graph-proposal.md
//! §3.2): a function with `@node` is a node of the graph, the helpers are in the module's
//! `.nodes.ron` (`hide`). The annotations are comments, so they change nothing in the compiled
//! shader.
//!
//! The signatures are stable under the `surface@1` contract policy (§2.4): adding is
//! compatible; renaming or changing a signature only in a new module version. The tests
//! (`tests/lib_*.rs`) compare each function on the GPU against a CPU reference.

use bevy::prelude::*;

use crate::GeneratedModulesAppExt;

/// `(module, source)` of each library module, in dependency order.
pub const LIBRARY: &[(&str, &str)] = &[
    ("bevy_prism::math", include_str!("wesl/lib/math.wesl")),
    ("bevy_prism::random", include_str!("wesl/lib/random.wesl")),
    ("bevy_prism::color", include_str!("wesl/lib/color.wesl")),
    ("bevy_prism::noise", include_str!("wesl/lib/noise.wesl")),
    ("bevy_prism::sdf", include_str!("wesl/lib/sdf.wesl")),
    ("bevy_prism::uv", include_str!("wesl/lib/uv.wesl")),
    (
        "bevy_prism::scene::math",
        include_str!("wesl/lib/scene_math.wesl"),
    ),
];

/// `(module, sidecar)`: the `.nodes.ron` of the [`LIBRARY`] modules that have one. The shader
/// graph's node scanner reads the `/// @node` annotations of each module and its sidecar's `hide`
/// list (the helpers that are not nodes); `tests/node_library.rs` of `bevy_prism` fails when a
/// function is neither.
pub const LIBRARY_NODES: &[(&str, &str)] = &[
    (
        "bevy_prism::random",
        include_str!("wesl/lib/random.nodes.ron"),
    ),
    (
        "bevy_prism::color",
        include_str!("wesl/lib/color.nodes.ron"),
    ),
    (
        "bevy_prism::noise",
        include_str!("wesl/lib/noise.nodes.ron"),
    ),
];

/// Registers the [`LIBRARY`] modules (idempotent), and their [`LIBRARY_NODES`] sidecars. Does
/// nothing without `Assets<Shader>`.
pub fn register_library(app: &mut App) {
    if !app.world().contains_resource::<Assets<Shader>>() {
        return;
    }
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
    fn library_modules_do_not_import_bevy() {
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
