// bevy_prism::light — light@1 contract (docs/surface-contract.md §7, docs/phase-5-design.md §2.1).
//
// Stable Prism library, registered as `embedded://bevy_prism/light.wesl`.
// It imports NOTHING from Bevy (like surface@1). Used by the user's `light()`/`ambient()` in
// `#[material(model = Custom)]` materials and by the built-in shading models (`bevy_prism::shading::*`).
// Rule for the user: `LightInput`/`AmbientInput` are only created by the template (new fields
// come in a v1.x with a default); the user only reads them (or copies and changes a field, `var l2 = l;`).

const LIGHT_CONTRACT_VERSION: u32 = 1u;

// `LightInput.kind`.
const LIGHT_KIND_DIRECTIONAL: u32 = 0u;
const LIGHT_KIND_POINT: u32 = 1u;
const LIGHT_KIND_SPOT: u32 = 2u;
const LIGHT_KIND_RECT: u32 = 3u;

// One direct light, seen from a fragment. `light()` is called once per light that reaches the
// fragment (directional lights, clustered point and spot lights, rect with the `area_lights` feature).
struct LightInput {
    kind: u32,
    index: u32,                 // opaque: index into Bevy's buffers (only for the light_std helpers)
    L: vec3<f32>,               // (normalized) direction from the fragment to the light (rect: to the center)
    radiance: vec3<f32>,        // color × intensity × attenuation (× cone for spot), before exposure
    shadow: f32,                // shadow map visibility [0,1] (× contact shadows, × directional_shadow_factor)
    N: vec3<f32>,               // shading normal (with the normal map), in world space
    V: vec3<f32>,               // from the fragment to the camera
    world_position: vec3<f32>,
}

// The indirect light, once per fragment (`ambient()`).
struct AmbientInput {
    N: vec3<f32>,
    V: vec3<f32>,
    world_position: vec3<f32>,
    diffuse_occlusion: vec3<f32>,   // Surface occlusion × SSAO (already combined as in Bevy)
    specular_occlusion: f32,
    screen_uv: vec2<f32>,           // [0,1] in the viewport
}

// User functions (in the same module as surface()), with #[material(model = Custom)]:
//   fn light(l: LightInput, s: Surface) -> vec3<f32>;      required: radiance reflected for this light
//   fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>;  optional: without it, light_std::standard_ambient
// The template sums: color = view.exposure × (Σ light + ambient) + emissive, then fog,
// tonemapping and OIT as in StandardMaterial.
