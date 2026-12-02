// vfx_inspector example (NaN demo): a row of particles with bad values injected on purpose, by the
// spawn index: 0 a NaN position, 1 a NaN in the custom attribute, 2 an infinite size, 3 clean.
// `params.zero` is 0 and keeps the NaN from being constant-folded (a constant NaN is a shader
// error). With the inspector's NaN check on, the VFX panel names the attribute and the type, and
// "highlight" paints the bad ones magenta.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import prism_generated::glitch::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.life = params.life;
    p.pos = (in.world_from_local * vec4<f32>((f32(in.index % 40u) - 19.5) * 0.18, 0.0, 0.0, 1.0)).xyz;
    p.vel = vec3<f32>(0.0, 0.4, 0.0);
    p.size = 0.16;
    p.color = vec4<f32>(0.3, 1.0, 0.4, 1.0);
    let nan = bitcast<f32>(0x7fc00000u | params.zero);
    let inf = bitcast<f32>(0x7f800000u | params.zero);
    switch in.index % 4u {
        case 0u: { p.pos.y = nan; }
        case 1u: { p.custom.y = nan; }
        case 2u: { p.size = inf; }
        default: {}
    }
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
