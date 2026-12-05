// Generated from materials/graph_toon/toon_hand.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput};
import prism_generated::toon_hand;
import package::materials::graph_toon::toon_light;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_hand::params.tint.rgb;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return toon_light::light(l, s);
}
