// Módulo do usuário do material `Glaze` (exemplo surface_basic): contrato bevy_prism::surface@1.
// Os bindings vêm de prism_generated::glaze, gerado por #[derive(SurfaceMaterial)].
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::math::TAU;
import prism_generated::glaze;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    // #[texture] pattern: escrita por um kernel do Prism (compute → material).
    let tile = textureSample(glaze::pattern, glaze::pattern_sampler, in.uv).rgb;
    s.base_color = tile * glaze::params.tint.rgb;
    s.roughness = glaze::params.roughness;
    // #[variant] banded: um pipeline próprio com faixas emissivas que sobem com o tempo.
@if(BANDED) {
    let band = 0.5 + 0.5 * sin((in.world_position.y * glaze::params.stripes - in.time * 0.5) * TAU);
    let glow = smoothstep(0.8, 1.0, band);
    s.emissive = glaze::params.tint.rgb * glow * 6.0;
    s.metallic = 0.5;
    s.roughness = mix(s.roughness, 0.15, glow);
}
    return s;
}
