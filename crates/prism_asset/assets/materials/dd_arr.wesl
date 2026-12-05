// A 2D array texture (tests/dynamic_data.rs): the base color is layer 2.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_arr;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = textureSample(dd_arr::layers, dd_arr::layers_sampler, in.uv, 2).rgb;
    s.roughness = dd_arr::params.roughness;
    return s;
}
