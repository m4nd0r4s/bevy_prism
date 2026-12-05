// bevy_prism::scene — what the scene has already drawn, read by a material or by a
// PostProcessMaterial (docs/phase-5-design.md §3.1). Registered by `prism_material`
// (PrismMaterialPlugin). Only compat may import bevy_pbr. The pure functions (for kernels)
// live in `bevy_prism::scene::math` (prism_shader).
//
// Two backends selected by the pipeline def, with the same API:
//
// | Function | Material (main pass) | Post-processing (`PRISM_POST` def) | Without the source |
// |---|---|---|---|
// | has_depth(), depth_raw(frag), depth_linear(frag) | prepass depth (DepthPrepass, Msaa::Off, material with prepass = false) | post-processing depth binding (`reads(depth)`) | false, 0, SCENE_DEPTH_NONE |
// | fragment_depth_linear(frag) | frag.z of the fragment itself | — | 0 (prepass and post-processing) |
// | has_normal(), normal(frag) | prepass normal, world space (NormalPrepass) | normal binding (`reads(normal)`) | false, (0, 0, 0) |
// | has_motion(), motion(frag) | prepass motion vectors, uv/frame (MotionVectorPrepass) | motion binding (`reads(motion)`) | false, (0, 0) |
// | has_color(), color(uv) | view_transmission_texture (ScreenSpaceTransmission on the camera; the material needs #[material(reads_scene_color)] to draw after the opaques) | the effect's source image (always) | false, (0, 0, 0) |
// | world_position(frag) | view.world_from_clip × (ndc, prepass depth) | same, with the post-processing `view` | point on the pixel ray at SCENE_DEPTH_NONE |
// | screen_uv(frag) | (frag.xy − viewport.xy) / viewport.zw | same | — |
// | camera_position(), camera_right(), camera_up(), camera_forward() | the material's `view` | the post-processing `view` | — |
// | has_main_light(), main_light_direction(), main_light_color(), ambient_light_color() | the view's first directional light (direction to the light; color at unit brightness) and the scene's ambient light | — | false, (0, 1, 0), (0, 0, 0), (0, 0, 0) |
// | directional_light_count(), directional_light_direction(i), directional_light_color(i) | the view's first four directional lights; the color is relative to the brightest one | — | 0, (0, 1, 0), (0, 0, 0) |
//
// `frag` is the fragment's @builtin(position) (`SurfaceInput.frag_coord`, `PostInput.frag_coord`).
// In post-processing, a camera without the prepass the effect declares in `reads(..)` doesn't run
// the effect (warning); functions for something the effect didn't declare return the fallback.
// The Phase 3 names (`has_scene_depth`, `scene_depth_linear`) still work.
import bevy_prism::scene::math;
@if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST)
import bevy_pbr::prepass::utils::prepass_depth;
@if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST)
import bevy_pbr::prepass::utils::prepass_normal;
@if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST)
import bevy_pbr::prepass::utils::prepass_motion_vector;
@if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE && !PRISM_POST)
import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};
@if(!PREPASS_PIPELINE && !PRISM_POST)
import bevy_pbr::render::view_transformations::depth_ndc_to_view_z;
@if(!PRISM_POST)
import bevy_pbr::render::mesh_view_bindings::view;
@if(!PREPASS_PIPELINE && !PRISM_POST)
import bevy_pbr::render::mesh_view_bindings::lights;
@if(PRISM_POST)
import bevy_prism::post;
@if(PRISM_POST)
import bevy_prism::post::view;

const SCENE_DEPTH_NONE: f32 = 1.0e9;

fn has_depth() -> bool {
    @if(PRISM_POST_DEPTH) {
        return true;
    }
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return true;
    }
    return false;
}

// Prepass depth in NDC (reversed Z: 1 = near plane, 0 = infinity/sky); 0 without a prepass.
fn depth_raw(frag: vec4<f32>) -> f32 {
    @if(PRISM_POST_DEPTH) {
        return textureLoad(post::depth_texture, vec2<i32>(frag.xy), 0);
    }
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return prepass_depth(frag, 0u);
    }
    return 0.0;
}

// Distance (m, along the view) of the opaque surface behind the fragment.
fn depth_linear(frag: vec4<f32>) -> f32 {
    @if(PRISM_POST_DEPTH) {
        let d = textureLoad(post::depth_texture, vec2<i32>(frag.xy), 0);
        if d <= 0.0 {
            return SCENE_DEPTH_NONE; // sky
        }
        return -post_view_z(d);
    }
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        let d = prepass_depth(frag, 0u);
        if d <= 0.0 {
            return SCENE_DEPTH_NONE; // sky
        }
        return -depth_ndc_to_view_z(d);
    }
    return SCENE_DEPTH_NONE;
}

// The same distance for the fragment itself.
fn fragment_depth_linear(frag: vec4<f32>) -> f32 {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        return -depth_ndc_to_view_z(frag.z);
    }
    return 0.0;
}

fn has_normal() -> bool {
    @if(PRISM_POST_NORMAL) {
        return true;
    }
    @if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return true;
    }
    return false;
}

// Normal (world space, normalized) of the opaque surface behind the fragment.
fn normal(frag: vec4<f32>) -> vec3<f32> {
    @if(PRISM_POST_NORMAL) {
        let n = textureLoad(post::normal_texture, vec2<i32>(frag.xy), 0);
        return normalize(n.xyz * 2.0 - vec3(1.0));
    }
    @if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return prepass_normal(frag, 0u);
    }
    return vec3<f32>(0.0);
}

fn has_motion() -> bool {
    @if(PRISM_POST_MOTION) {
        return true;
    }
    @if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return true;
    }
    return false;
}

// Screen-space motion of the surface behind the fragment: this frame's uv − the previous one's.
fn motion(frag: vec4<f32>) -> vec2<f32> {
    @if(PRISM_POST_MOTION) {
        return textureLoad(post::motion_texture, vec2<i32>(frag.xy), 0).rg;
    }
    @if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return prepass_motion_vector(frag, 0u);
    }
    return vec2<f32>(0.0);
}

fn has_color() -> bool {
    @if(PRISM_POST) {
        return true;
    }
    @if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE && !PRISM_POST) {
        return true;
    }
    return false;
}

// Scene color at `uv` (0..1 in the viewport): in a material, the opaques with exposure already
// applied; in post-processing, the image before this effect.
fn color(uv: vec2<f32>) -> vec3<f32> {
    @if(PRISM_POST) {
        return post::sample_source(uv).rgb;
    }
    @if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE && !PRISM_POST) {
        return textureSampleLevel(view_transmission_texture, view_transmission_sampler, uv, 0.0).rgb;
    }
    return vec3<f32>(0.0);
}

fn screen_uv(frag: vec4<f32>) -> vec2<f32> {
    return (frag.xy - view.viewport.xy) / view.viewport.zw;
}

// World position of the opaque surface behind the fragment (without depth: the point on the
// pixel ray SCENE_DEPTH_NONE meters from the camera, along the view).
fn world_position(frag: vec4<f32>) -> vec3<f32> {
    let uv = screen_uv(frag);
    let d = depth_raw(frag);
    if d > 0.0 {
        return math::world_position(view.world_from_clip, uv, d);
    }
    let near_point = math::world_position(view.world_from_clip, uv, 1.0);
    let dir = normalize(near_point - view.world_position);
    let forward = -normalize(view.world_from_view[2].xyz);
    return view.world_position + dir * (SCENE_DEPTH_NONE / max(dot(dir, forward), 1.0e-6));
}

// View z (negative in front) of an NDC depth, with the post-processing `view`: the same math as
// Bevy's `depth_ndc_to_view_z` (perspective: −near/ndc; orthographic via the matrix).
fn post_view_z(ndc_depth: f32) -> f32 {
    let p = view.clip_from_view;
    if p[3][3] == 1.0 {
        return -(p[3][2] - ndc_depth) / p[2][2];
    }
    return -p[3][2] / ndc_depth;
}

// The view's camera (both backends): world position and axes (`world_from_view`). Usable in a
// material's `vertex()` (prism_vfx billboards, `bevy_prism::particles::draw`).
fn camera_position() -> vec3<f32> {
    return view.world_position;
}

fn camera_right() -> vec3<f32> {
    return normalize(view.world_from_view[0].xyz);
}

fn camera_up() -> vec3<f32> {
    return normalize(view.world_from_view[1].xyz);
}

// Where the camera looks (the view's −z).
fn camera_forward() -> vec3<f32> {
    return -normalize(view.world_from_view[2].xyz);
}

// --- The scene's light, for cheap lighting (`StdParticleMaterial`'s lit mode) ---

// Is there a directional light? (Only in the main pass of a material.)
fn has_main_light() -> bool {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        return lights.n_directional_lights > 0u;
    }
    return false;
}

// The unit vector from the surface toward the view's first directional light.
fn main_light_direction() -> vec3<f32> {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        if lights.n_directional_lights > 0u {
            return normalize(lights.directional_lights[0].direction_to_light);
        }
    }
    return vec3<f32>(0.0, 1.0, 0.0);
}

// The first directional light's color at unit brightness (its largest channel is 1): the tint
// without the illuminance, for a cheap term that does not depend on the scene's exposure.
fn main_light_color() -> vec3<f32> {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        if lights.n_directional_lights > 0u {
            let c = lights.directional_lights[0].color.rgb;
            return c / max(max(c.r, max(c.g, c.b)), 1.0e-6);
        }
    }
    return vec3<f32>(0.0);
}

// How many directional lights the view has (at most `MAX_PARTICLE_LIGHTS` are used by the particles' cheap
// lighting; `0` outside a material's main pass).
const MAX_CHEAP_LIGHTS: u32 = 4u;

fn directional_light_count() -> u32 {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        return min(lights.n_directional_lights, MAX_CHEAP_LIGHTS);
    }
    return 0u;
}

// The unit vector from the surface toward directional light `i`.
fn directional_light_direction(i: u32) -> vec3<f32> {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        if i < lights.n_directional_lights {
            return normalize(lights.directional_lights[i].direction_to_light);
        }
    }
    return vec3<f32>(0.0, 1.0, 0.0);
}

// Directional light `i`'s color relative to the brightest of the view's first four: the brightest has
// its largest channel at 1, a light half as bright 0.5 (the tint and the proportion, without the
// illuminance, so a cheap term does not depend on the scene's exposure). With one light it is
// `main_light_color`.
fn directional_light_color(i: u32) -> vec3<f32> {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        if i < lights.n_directional_lights {
            var peak = 1.0e-6;
            for (var k = 0u; k < directional_light_count(); k++) {
                let c = lights.directional_lights[k].color.rgb;
                peak = max(peak, max(c.r, max(c.g, c.b)));
            }
            return lights.directional_lights[i].color.rgb / peak;
        }
    }
    return vec3<f32>(0.0);
}

// The scene's ambient light (`AmbientLight`: color times brightness).
fn ambient_light_color() -> vec3<f32> {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        return lights.ambient_color.rgb;
    }
    return vec3<f32>(0.0);
}

// --- Phase 3 names (water example) ---

fn has_scene_depth() -> bool {
    return has_depth();
}

fn scene_depth_linear(frag_coord: vec4<f32>) -> f32 {
    return depth_linear(frag_coord);
}
