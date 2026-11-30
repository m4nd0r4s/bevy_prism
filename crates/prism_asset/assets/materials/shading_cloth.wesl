// Copy (for prism_asset/tests/dynamic_model.rs) of the USER module of `ShadingCloth` (tests/shading_models.rs; model = Cloth): only surface();
// light()/ambient() come from bevy_prism::shading::cloth. `params.custom` goes to `Surface.custom`
// (0 = the model's defaults).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_cloth;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_cloth::params.base_color.rgb;
    s.metallic = shading_cloth::params.metallic;
    s.roughness = shading_cloth::params.roughness;
    s.custom = shading_cloth::params.custom;
    return s;
}
