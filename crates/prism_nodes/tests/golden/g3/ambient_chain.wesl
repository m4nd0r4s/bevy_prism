// Generated from materials/ambient_chain.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import prism_generated::ambient_chain;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = ambient_chain::params.tint.rgb;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return vec3<f32>(0.0);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    let hemisphere = mix(ambient_chain::params.ground.rgb, ambient_chain::params.sky.rgb, saturate(fma(a.N.y, 0.5, 0.5)));
    return hemisphere * s.base_color * a.diffuse_occlusion;
}
