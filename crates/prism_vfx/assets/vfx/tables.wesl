// Test (tests/tables.rs): curves of 256, 16 and 8 samples (f32, vec2 and vec3 values), a gradient of
// 32 samples, a bool and a struct parameter, read back from the particles.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import prism_generated::tables::{params, wide, sway, lean, glow};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.origin;
    p.life = 1.0;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let t = life01(q);
    q.size = wide(t);
    q.color = glow(t);
    q.vel = lean(t);
    let s = sway(t);
    // `custom`: the vec2 curve, the bool and the struct's amount.
    q.custom = vec4<f32>(s.x, s.y, select(0.0, 1.0, params.flag != 0u), params.wobble.amount + params.wobble.axis.z);
    return q;
}
