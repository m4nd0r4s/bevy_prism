// Generated from materials/graph_lights/lit_ref.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::lit_ref;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = lit_ref::params.tint.rgb;
    s.roughness = lit_ref::params.roughness;
    return s;
}
