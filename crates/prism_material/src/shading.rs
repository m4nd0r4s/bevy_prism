//! Modelos de shading prontos (`bevy_prism::shading::*`, `docs/phase-5-design.md` §2.4): `light()`
//! e `ambient()` do contrato `light@1` para `#[material(model = Toon | Foliage | Cloth)]`.
//! WESL sem import do Bevy (só `bevy_prism::light_std` no `ambient()`); os termos de BRDF puros
//! ficam em `bevy_prism::shading::brdf`.

/// `(módulo, fonte)` dos módulos WESL dos modelos prontos, na ordem de registro.
pub const SHADING_MODULES: [(&str, &str); 4] = [
    (
        "bevy_prism::shading::brdf",
        include_str!("wesl/shading/brdf.wesl"),
    ),
    (
        "bevy_prism::shading::toon",
        include_str!("wesl/shading/toon.wesl"),
    ),
    (
        "bevy_prism::shading::foliage",
        include_str!("wesl/shading/foliage.wesl"),
    ),
    (
        "bevy_prism::shading::cloth",
        include_str!("wesl/shading/cloth.wesl"),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::ShadingModel;

    #[test]
    fn every_builtin_model_has_a_module_with_light_and_ambient() {
        for m in ShadingModel::ALL {
            let Some(path) = m.builtin_module() else {
                continue;
            };
            let (_, src) = SHADING_MODULES
                .iter()
                .find(|(p, _)| *p == path)
                .unwrap_or_else(|| panic!("{path} não registrado"));
            assert!(src.contains("fn light(l: LightInput, s: Surface) -> vec3<f32>"));
            assert!(src.contains("fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>"));
        }
        for (_, src) in SHADING_MODULES {
            assert!(!src.contains("bevy_pbr"), "modelo pronto importa o Bevy");
        }
    }
}
