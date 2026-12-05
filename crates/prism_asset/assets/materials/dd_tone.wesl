// The user module of the struct-param test (tests/dynamic_data.rs): never drawn, the test reads
// the material by name.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_tone;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = dd_tone::params.tone.cool * dd_tone::params.gain;
    return s;
}
