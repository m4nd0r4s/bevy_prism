// USER module of the materials in tests/storage_limit.rs (R5, prism-aov.28): reads the first
// `#[storage(read)]` (the others only enter the layout, which is what the limit counts).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::storage_few;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = vec3<f32>(0.2, 0.5, 0.8) + vec3<f32>(storage_few::s0[0]);
    return s;
}
