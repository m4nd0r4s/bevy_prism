// Copy (for prism_asset/tests/dynamic_model.rs) of the USER module of `ShadingToon` (tests/shading_models.rs; model = Toon): only surface();
// light()/ambient() come from bevy_prism::shading::toon. `params.custom` goes to `Surface.custom`
// (0 = the model's defaults).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_toon;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_toon::params.base_color.rgb;
    s.metallic = shading_toon::params.metallic;
    s.roughness = shading_toon::params.roughness;
    s.custom = shading_toon::params.custom;
    return s;
}
