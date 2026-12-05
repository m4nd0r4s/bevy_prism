// The hand-written twin of `stone.pgraph` (module `stone_ref`): the expression tree is the same.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::stone_ref;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let col = stone_ref::params.tint.rgb * stone_ref::params.gain;
    s.base_color = col;
    s.roughness = 0.6;
    return s;
}
