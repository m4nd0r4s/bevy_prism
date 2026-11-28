// prism_generated::ref_mat — what the derive would generate from the material's #[param]s.
// Registered as "embedded://prism_generated/ref_mat.wesl".
// `flags`/`alpha_cutoff` are hidden fields Prism adds (derived from `blend`).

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

// Custom `Material` backend: binding 0. `ExtendedMaterial<StandardMaterial, _>` backend:
// bindings 0..99 belong to StandardMaterial, so the uniform goes to 100.
@if(PRISM_EXT)
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> params: RefMatParams;
@else
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: RefMatParams;
