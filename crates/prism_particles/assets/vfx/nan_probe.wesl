// Test (tests/debug.rs): a row of particles along x (index * 0.06 m from the origin, 0.2 m wide)
// with bad values injected on purpose, by the spawn index: 0 a NaN position, 1 a NaN in the custom
// attribute, 2 an infinite size, 3 clean. `params.zero` is 0: it keeps the NaN and the Inf from
// being constant-folded (a constant NaN is a shader error).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::nan_probe::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.life = 1000.0;
    p.pos = vec3<f32>((f32(in.index) - 50.0) * 0.06, 0.0, 0.0);
    p.size = 0.2;
    p.color = vec4<f32>(0.2, 0.9, 0.3, 1.0);
    p.custom = vec4<f32>(1.0, 2.0, 3.0, f32(in.index));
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
