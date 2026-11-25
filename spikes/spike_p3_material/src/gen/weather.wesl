// bevy_prism::globals::weather — gerado por #[derive(MaterialGlobals)].
// Grupo e slot vêm de shader defs UInt (constants::), postos pelo specialize do material
// (no kernel seriam outros valores: o módulo é o mesmo).
struct Weather {
    tint: vec4<f32>,
}
@group(constants::PRISM_GLOBALS_GROUP) @binding(constants::PRISM_GLOBAL_WEATHER) var<storage, read> weather: Weather;
