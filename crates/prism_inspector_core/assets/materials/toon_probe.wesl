// Módulo do USUÁRIO de `ToonProbe` (tests/inspector_custom.rs; model = Custom): luz direta nula e
// ambiente constante (`params.ambient`, antes da exposição) — a cor iluminada do pixel é então
// exatamente ambiente × exposição, e só pode ter vindo do loop de luz próprio.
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
