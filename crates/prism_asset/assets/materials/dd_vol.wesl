// A 3D texture (tests/dynamic_data.rs): the base color is a slice of the volume.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_vol;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = textureSample(dd_vol::vol, dd_vol::vol_sampler, vec3<f32>(in.uv, 0.6)).rgb;
    s.roughness = dd_vol::params.roughness;
    return s;
}
