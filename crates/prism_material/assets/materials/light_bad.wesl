// Módulo do USUÁRIO de `LightBad` (tests/surface_validation.rs; model = Custom): light() com a
// assinatura errada (sem o Surface e devolvendo vec4) — erro `prism::light` com arquivo:linha.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::LightInput;

fn surface(in: SurfaceInput) -> Surface {
    return default_surface();
}

fn light(l: LightInput) -> vec4<f32> {
    return vec4<f32>(l.radiance, 1.0);
}
