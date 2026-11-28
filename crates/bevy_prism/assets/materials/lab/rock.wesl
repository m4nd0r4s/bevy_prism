// Módulo do usuário do material `Rock` da demo material_lab (contrato bevy_prism::surface@1).
// - albedo (opcional, HAS_ALBEDO): no glTF, a textura base do material original (remapeamento).
// - moss_amount: musgo nas faces de cima, com bordas quebradas por ruído (o slider da demo).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::fbm3;
import prism_generated::rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    var base = rock::params.tint.rgb;
@if(HAS_ALBEDO) {
    base *= textureSample(rock::albedo, rock::albedo_sampler, in.uv * rock::params.scale).rgb;
}
    // Variação da pedra e musgo para cima.
    let grain = fbm3(in.world_position * 4.0, 4, 2.0, 0.5);
    base *= 0.8 + 0.35 * grain;
    let up = in.world_normal.y;
    let grow = up * 0.9 + grain * 0.6 - 0.15;
    let moss = smoothstep(0.25, 0.6, grow) * rock::params.moss_amount;
    s.base_color = mix(base, rock::params.moss_tint.rgb * (0.7 + 0.3 * grain), moss);
    s.roughness = mix(0.8, 0.95, moss);
    return s;
}
