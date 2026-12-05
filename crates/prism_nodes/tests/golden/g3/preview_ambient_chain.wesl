// Preview of node `blend` of materials/ambient_chain.pgraph: the editor's thumbnail, not the material.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{AmbientInput};
import prism_generated::ambient_chain;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = ambient_chain::params.tint.rgb;
    // Preview of node `blend`: one fixed directional light and the sphere's normal.
    var a: AmbientInput;
    a.N = normalize(in.world_normal);
    a.V = in.view_dir;
    a.world_position = in.world_position;
    a.diffuse_occlusion = vec3<f32>(1.0);
    a.specular_occlusion = 1.0;
    a.screen_uv = in.screen_uv;
    let hemisphere = mix(ambient_chain::params.ground.rgb, ambient_chain::params.sky.rgb, saturate(fma(a.N.y, 0.5, 0.5)));
    s.emissive = hemisphere;
    s.base_color = vec3<f32>(0.0);
    return s;
}
