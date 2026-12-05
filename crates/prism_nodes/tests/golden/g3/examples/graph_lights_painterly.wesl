// Generated from materials/graph_lights/painterly.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::math::posterize;
import prism_generated::painterly;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = painterly::params.tint.rgb;
    s.roughness = painterly::params.roughness;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let fma_2 = fma(dot(l.N, l.L), 0.75, 0.25);
    let posterize_2 = posterize(fma_2, painterly::params.bands);
    let paint = mix(fma_2, posterize_2, painterly::params.strength);
    return mix(painterly::params.cool.rgb, painterly::params.warm.rgb, paint) * s.base_color * l.radiance * smoothstep(0.1, 0.9, l.shadow) / 3.1415927;
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return mix(painterly::params.cool.rgb, painterly::params.warm.rgb, fma(a.N.y, 0.5, 0.5)) * s.base_color * a.diffuse_occlusion * 0.35;
}
