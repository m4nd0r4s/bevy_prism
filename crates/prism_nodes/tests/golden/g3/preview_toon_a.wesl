// Preview of node `ndl` of materials/toon_a.pgraph: the editor's thumbnail, not the material.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput};
import bevy_prism::shading::brdf::toon_steps;
import prism_generated::toon_a;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_a::params.tint.rgb;
    // Preview of node `ndl`: one fixed directional light and the sphere's normal.
    var l: LightInput;
    l.kind = 0u;
    l.index = 0u;
    l.L = normalize(vec3<f32>(0.5, 0.8, 0.4));
    l.radiance = vec3<f32>(1.0);
    l.shadow = 1.0;
    l.N = normalize(in.world_normal);
    l.V = in.view_dir;
    l.world_position = in.world_position;
    s.emissive = vec3<f32>(dot(l.N, l.L));
    s.base_color = vec3<f32>(0.0);
    return s;
}
