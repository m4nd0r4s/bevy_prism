// The user module of `toon_ref.mat.ron` (model: Toon): only surface(); light() and ambient() come
// from bevy_prism::shading::toon. `params.custom` goes to `Surface.custom` (0 = the model's defaults).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::toon_ref;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_ref::params.base_color.rgb;
    s.metallic = toon_ref::params.metallic;
    s.roughness = toon_ref::params.roughness;
    s.custom = toon_ref::params.custom;
    return s;
}
