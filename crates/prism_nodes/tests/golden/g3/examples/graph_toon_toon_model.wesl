// Generated from materials/graph_toon/toon_model.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::shading::brdf::toon_params;
import prism_generated::toon_model;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_model::params.base_color.rgb;
    s.metallic = toon_model::params.metallic;
    s.roughness = toon_model::params.roughness;
    s.custom = toon_params(3.0, 0.04, 0.5, 0.08);
    return s;
}
