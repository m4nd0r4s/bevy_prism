// A cube texture (tests/dynamic_data.rs): the base color is the environment along the normal.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_cube;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = textureSample(dd_cube::env, dd_cube::env_sampler, normalize(in.world_normal)).rgb;
    s.roughness = dd_cube::params.roughness;
    return s;
}
