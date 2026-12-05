// Preview of node `steps` of materials/toon_chain.pgraph: the editor's thumbnail, not the material.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput};
import bevy_prism::shading::brdf::toon_steps;
import prism_generated::toon_chain;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_chain::params.tint.rgb;
    // Preview of node `steps`: one fixed directional light and the sphere's normal.
    var l: LightInput;
    l.kind = 0u;
    l.index = 0u;
    l.L = normalize(vec3<f32>(0.5, 0.8, 0.4));
    l.radiance = vec3<f32>(1.0);
    l.shadow = 1.0;
    l.N = normalize(in.world_normal);
    l.V = in.view_dir;
    l.world_position = in.world_position;
    s.emissive = vec3<f32>(toon_steps(dot(l.N, l.L), toon_chain::params.bands, 0.08));
    s.base_color = vec3<f32>(0.0);
    return s;
}
