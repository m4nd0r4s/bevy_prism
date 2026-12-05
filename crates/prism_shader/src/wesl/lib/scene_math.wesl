// bevy_prism::scene::math — pure camera functions (docs/phase-5-design.md §3.1, §0.4 item 5):
// for kernels (which get the `view` and the depth through the #[view]/#[view(depth)] bindings)
// and for the materials' `bevy_prism::scene`. Bevy conventions: uv (0,0) at the top-left corner;
// NDC y up; reversed Z (1 = near plane, 0 = infinity in the infinite perspective).

// "No surface" distance (sky), the same as in `bevy_prism::scene`.
const DEPTH_NONE: f32 = 1.0e9;

/// @node(category = "Scene", name = "NDC From UV", keywords = "screen, clip, convert")
fn ndc_from_uv(uv: vec2<f32>) -> vec2<f32> {
    return uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
}

/// @node(category = "Scene", name = "UV From NDC", keywords = "screen, clip, convert")
fn uv_from_ndc(ndc: vec2<f32>) -> vec2<f32> {
    return ndc * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
}

/// Near plane of an infinite reversed-Z perspective projection (Bevy's):
/// `clip_from_view[3][2]`.
/// @node(category = "Scene", name = "Perspective Near", keywords = "camera, projection, near plane")
fn perspective_near(clip_from_view: mat4x4<f32>) -> f32 {
    return clip_from_view[3][2];
}

/// Distance (m, along the view) from the NDC depth of an infinite reversed-Z perspective;
/// `DEPTH_NONE` for depth ≤ 0 (sky).
/// @node(category = "Scene", name = "Linear Depth", keywords = "depth, distance, reversed z")
fn linear_depth(ndc_z: f32, near: f32) -> f32 {
    if ndc_z <= 0.0 {
        return DEPTH_NONE;
    }
    return near / ndc_z;
}

/// World position of the point at `uv` with NDC depth `ndc_z`.
/// @node(category = "Scene", name = "World Position From Depth", keywords = "reconstruct, depth, position")
fn world_position(world_from_clip: mat4x4<f32>, uv: vec2<f32>, ndc_z: f32) -> vec3<f32> {
    let p = world_from_clip * vec4<f32>(ndc_from_uv(uv), ndc_z, 1.0);
    return p.xyz / p.w;
}

/// Projects `p` (world): `(uv.x, uv.y, ndc_z)`.
/// @node(category = "Scene", name = "Project To Screen", keywords = "world to screen, uv, depth")
fn project(clip_from_world: mat4x4<f32>, p: vec3<f32>) -> vec3<f32> {
    let c = clip_from_world * vec4<f32>(p, 1.0);
    let ndc = c.xyz / c.w;
    return vec3<f32>(uv_from_ndc(ndc.xy), ndc.z);
}
