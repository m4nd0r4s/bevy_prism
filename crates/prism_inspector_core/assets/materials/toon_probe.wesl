// USER module of `ToonProbe` (tests/inspector_custom.rs; model = Custom): zero direct light and
// constant ambient (`params.ambient`, before exposure) — the pixel's lit color is then exactly
// ambient × exposure, and can only have come from the custom lighting loop.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import prism_generated::toon_probe;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = vec3<f32>(0.5);
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return vec3<f32>(0.0);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return toon_probe::params.ambient.rgb;
}
