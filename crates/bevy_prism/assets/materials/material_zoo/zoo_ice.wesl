// Exported from materials/material_zoo/ice.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::{fbm3, worley3};
import prism_generated::zoo_ice;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let fbm3_2 = fbm3(in.world_position * 2.3, 4, 2.0, 0.5);
    let frost = saturate(fma(fbm3_2, 0.8, 0.35));
    let mul = in.world_position * zoo_ice::params.crack_scale;
    let worley3_2 = worley3(mul);
    let worley3_3 = worley3(mul * 2.7);
    let cracks = max(1.0 - smoothstep(0.0, zoo_ice::params.crack_width, worley3_2.y - worley3_2.x), (1.0 - smoothstep(0.0, zoo_ice::params.crack_width, worley3_3.y - worley3_3.x)) * 0.55);
    let base = mix(zoo_ice::params.ice.rgb, vec3<f32>(1.0, 1.0, 1.0), saturate(fma(frost, 0.28, fma(cracks, 0.85, 0.0))));
    let fbm3_3 = fbm3(in.world_position * 1.1, 3, 2.0, 0.5);
    let one_minus = 1.0 - cracks;
    let inner_light = zoo_ice::params.deep.rgb * (fma(fbm3_3, 0.6, 0.55) * (1.0 - pow(1.0 - saturate(dot(in.world_normal, in.view_dir)), 3.0)) * one_minus * zoo_ice::params.inner_glow);
    s.base_color = base;
    s.roughness = fma(cracks, 0.4, frost * 0.3) + 0.06;
    s.emissive = inner_light;
    s.subsurface = one_minus * 0.8;
    return s;
}
