// Preview of node `post` of materials/texture_chain.pgraph: the editor's thumbnail, not the material.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::color::blend_overlay;
import bevy_prism::math::posterize;
import bevy_prism::uv::{normal_strength, tiling_offset};
import prism_generated::texture_chain;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    // Preview of node `post`.
    let tiling_offset_2 = tiling_offset(in.uv, vec2<f32>(0.8, 0.8), vec2<f32>(0.1, 0.1));
    let sample = textureSample(texture_chain::albedo, texture_chain::albedo_sampler, tiling_offset_2);
    let blend_overlay_2 = blend_overlay(sample.rgb, vec3<f32>(0.85, 0.5, 0.25));
    s.emissive = vec3<f32>(posterize(dot(blend_overlay_2, vec3<f32>(0.299, 0.587, 0.114)), texture_chain::params.steps));
    s.base_color = vec3<f32>(0.0);
    return s;
}
