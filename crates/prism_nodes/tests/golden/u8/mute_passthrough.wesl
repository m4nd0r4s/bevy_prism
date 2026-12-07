// Generated from materials/muted.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::muted;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = muted::params.tint.rgb;
    return s;
}
