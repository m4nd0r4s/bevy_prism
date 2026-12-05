// The shared user module of the same-name test (tests/dynamic_data.rs): two dynamic definitions
// named `dd_twin` with different layouts both draw with it.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_twin;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = dd_twin::params.tint.rgb;
    s.roughness = 0.35;
    return s;
}
