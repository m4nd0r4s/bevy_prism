// One of the typed twins of the same-name test (tests/dynamic_data.rs): the dynamic definitions
// named `dd_twin` share `dd_twin.wesl`; this is the same text under the module `dd_twin_b`.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_twin_b;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = dd_twin_b::params.tint.rgb;
    s.roughness = 0.35;
    return s;
}
