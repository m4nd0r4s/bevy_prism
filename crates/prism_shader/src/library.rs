//! Biblioteca WESL `bevy_prism::*` (`docs/fase-3-design.md` §5.2), registrada pelo
//! [`PrismShaderPlugin`](crate::PrismShaderPlugin): kernels e materiais importam igual, sem
//! nada do Bevy.
//!
//! | Módulo | Conteúdo |
//! |---|---|
//! | `bevy_prism::math` | `PI`, `TAU`, `HALF_PI`, `INV_PI`; `remap`, `remap01`, `saturate3`, `inverse_lerp`, `smootherstep`; `rotate2`, `rotate_x/y/z`, `rotation_y`; `quat_mul`, `quat_rotate`, `quat_from_axis_angle`; `look_at` |
//! | `bevy_prism::random` | `pcg`, `pcg2d`, `pcg3d`, `xxhash32`, `xxhash32_2`; `hash_f32`, `rand_f32` (avança o estado), `hash21`, `hash22`, `hash33`; `rand_unit_sphere`, `rand_unit_disk`, `rand_cosine_hemisphere` |
//! | `bevy_prism::color` | `srgb_to_linear`, `linear_to_srgb`; `linear_to_oklab`, `oklab_to_linear`, `oklab_to_oklch`, `oklch_to_oklab`; `rgb_to_hsv`, `hsv_to_rgb`; `luminance` (Rec. 709); `blackbody` |
//!
//! ```wesl
//! import bevy_prism::math::{TAU, rotate_y};
//! import bevy_prism::random::{pcg, rand_f32};
//! import bevy_prism::color::{hsv_to_rgb, srgb_to_linear};
//! ```
//!
//! As assinaturas são estáveis com a política do contrato `surface@1` (§2.4): acrescentar é
//! compatível; renomear ou mudar uma assinatura só numa versão nova do módulo. Os testes
//! (`tests/lib_*.rs`) comparam cada função na GPU com uma referência na CPU.

use bevy::prelude::*;

use crate::GeneratedModulesAppExt;

/// `(módulo, fonte)` de cada módulo da biblioteca, na ordem de dependência.
pub const LIBRARY: &[(&str, &str)] = &[
    ("bevy_prism::math", include_str!("wesl/lib/math.wesl")),
    ("bevy_prism::random", include_str!("wesl/lib/random.wesl")),
    ("bevy_prism::color", include_str!("wesl/lib/color.wesl")),
];

/// Registra os módulos de [`LIBRARY`] (idempotente). Não faz nada sem `Assets<Shader>`.
pub fn register_library(app: &mut App) {
    if !app.world().contains_resource::<Assets<Shader>>() {
        return;
    }
    for (module, source) in LIBRARY {
        app.register_wesl_module(module, *source);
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
                    "{module}: import fora da biblioteca: {line}"
                );
            }
        }
    }
}
