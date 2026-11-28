// User module for the material_lab demo's `lava`: dynamic material (no Rust type; the layout comes
// from lava.mat.ron). Dark crust with glowing cracks (worley).
// - variant `broken` (BROKEN): the demo's planted bug — `sqrt` of a negative in the cracks, NaN
//   in emissive. F6 counts the pixels, F7 takes the pixel inspector to the first one, and the
//   Debug bar shows `emissive` as the field with NaN. Turning the variant off in the inspector
//   zeroes the detector.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::worley3;
import prism_generated::lava;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let cells = worley3(in.world_position * 2.5);
    let crack = 1.0 - smoothstep(0.03, 0.14, cells.y - cells.x);
    var glow = lava::params.hot.rgb * lava::params.glow * crack;
@if(BROKEN) {
    if crack > 0.5 {
        glow *= sqrt(-lava::params.glow);
    }
}
    s.base_color = lava::params.crust.rgb;
    s.emissive = glow;
    s.roughness = 0.9;
    return s;
}
