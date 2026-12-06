// Exported from materials/material_zoo/lava.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::{curl3, fbm3, value3};
import prism_generated::zoo_lava;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let time = in.time;
    let threshold = fma(sin(time * 0.45), 0.07, zoo_lava::params.crust_amount);
    let add = threshold + 0.1;
    let mul = in.world_position * 1.3;
    let combine = vec3<f32>(0.0, -(time * zoo_lava::params.speed), 0.0);
    let curl3_2 = curl3(mul + combine);
    let fbm3_2 = fbm3(mul + curl3_2 * 0.55 + combine, 5, 2.1, 0.5);
    let fma_2 = fma(fbm3_2, 0.5, 0.5);
    let crust = smoothstep(threshold - 0.05, add, fma_2);
    let one_minus = 1.0 - crust;
    let mix_2 = mix(vec3<f32>(0.45, 0.02, 0.0), zoo_lava::params.hot.rgb, one_minus);
    let mix_3 = mix(mix_2, vec3<f32>(1.0, 0.68, 0.22), one_minus * one_minus * one_minus);
    let value3_2 = value3(in.world_position * 9.0);
    let emission = mix_3 * (one_minus * (zoo_lava::params.glow * fma(sin(time * 3.1), 0.12, 1.0))) + mix_2 * ((1.0 - smoothstep(threshold, add, fma_2)) * crust * 1.4);
    s.base_color = mix(mix_3 * 0.12, zoo_lava::params.crust.rgb * fma(value3_2, 0.35, 1.0), crust);
    s.roughness = mix(0.3, 0.95, crust);
    s.emissive = emission;
    return s;
}
