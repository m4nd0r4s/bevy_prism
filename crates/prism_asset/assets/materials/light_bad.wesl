// Copy (for prism_asset/tests/dynamic_model.rs) of the USER module of `LightBad` (tests/surface_validation.rs; model = Custom): light() with the
// wrong signature (no Surface and returning vec4) — `prism::light` error with file:line.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::LightInput;

fn surface(in: SurfaceInput) -> Surface {
    return default_surface();
}

fn light(l: LightInput) -> vec4<f32> {
    return vec4<f32>(l.radiance, 1.0);
}
