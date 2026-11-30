// Copy (for prism_asset/tests/dynamic_model.rs) of the USER module of `ShadingFoliage` (tests/shading_models.rs; model = Foliage): only surface();
// light()/ambient() come from bevy_prism::shading::foliage. `params.custom` goes to `Surface.custom`
// (0 = the model's defaults).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_foliage;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_foliage::params.base_color.rgb;
    s.metallic = shading_foliage::params.metallic;
    s.roughness = shading_foliage::params.roughness;
    s.custom = shading_foliage::params.custom;
    return s;
}
