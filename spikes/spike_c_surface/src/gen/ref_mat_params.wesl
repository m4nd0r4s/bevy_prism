// prism_generated::ref_mat — o que o derive geraria a partir dos #[param] do material.
// Registado como "embedded://prism_generated/ref_mat.wesl".
// `flags`/`alpha_cutoff` são campos ocultos que o Prism acrescenta (derivados do `blend`).

struct RefMatParams {
    base_color: vec4<f32>,
    emissive: vec4<f32>,
    metallic: f32,
    roughness: f32,
    reflectance: f32,
    alpha_cutoff: f32,
    flags: u32,
    mode: u32,
}

// Backend `Material` próprio: binding 0. Backend `ExtendedMaterial<StandardMaterial, _>`:
// os bindings 0..99 pertencem ao StandardMaterial, por isso o uniform vai para 100.
@if(PRISM_EXT)
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> params: RefMatParams;
@else
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: RefMatParams;
