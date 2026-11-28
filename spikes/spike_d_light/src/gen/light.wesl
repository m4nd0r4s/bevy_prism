// bevy_prism::light — light@1 contract (Prism's stable library, registered as
// "embedded://bevy_prism/light.wesl"). Does not depend on bevy_pbr: it is what the user's
// light() receives, once per direct light (directional, point, spot).

const LIGHT_KIND_DIRECTIONAL: u32 = 0u;
const LIGHT_KIND_POINT: u32 = 1u;
const LIGHT_KIND_SPOT: u32 = 2u;

struct LightInput {
    kind: u32,
    // Opaque index of the light in Bevy's buffers (only for helpers like light_std::standard).
    index: u32,
    // Direction from the surface to the light (normalized).
    L: vec3<f32>,
    // Radiance reaching the point: color * intensity * attenuation (distance/cone),
    // BEFORE camera exposure (the template applies it, as Bevy does).
    radiance: vec3<f32>,
    // Shadow map visibility [0,1] (1 if the light/mesh has no shadows).
    shadow: f32,
    // Fragment geometry (N already with normal mapping / surface().normal).
    N: vec3<f32>,
    V: vec3<f32>,
    world_position: vec3<f32>,
}
