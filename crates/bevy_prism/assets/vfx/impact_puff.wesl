// vfx_impacts example: puffs of dust, smoke and flame. They start at `emit_position` pushed out
// along `emit_normal` (for a `play_vfx` one-shot: the instance origin and +Y), drift, swell along
// a `#[curve]` and fade along a `#[gradient]`. The second per-instance parameter scales the size;
// `kinds` tints by the surface kind of the hit (`emit_user`: 0 ground, 1 wall).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_in_sphere};
import bevy_prism::particles::forces::drag;
import bevy_prism::particles::orient::spin;
import prism_generated::impact_puff::{params, size_over_life, tone};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.emit_position + in.emit_normal * 0.05 + random_in_sphere(in.seed ^ 0x41u) * 0.15;
    p.vel = in.emit_normal * params.rise * (0.4 + 0.6 * random(in.seed ^ 0x42u))
        + random_in_sphere(in.seed ^ 0x43u) * 0.25;
    p.life = params.life * (0.7 + 0.6 * random(in.seed ^ 0x44u));
    p.rotation = random(in.seed ^ 0x45u) * 6.2831853;
    let scale = in.instance.params[1].x;
    // custom: spin direction, size scale, surface kind.
    p.custom = vec4<f32>(random(in.seed ^ 0x46u) * 2.0 - 1.0, select(1.0, scale, scale > 0.0), f32(in.emit_user), 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = drag(q.vel, 1.2, in.dt);
    q.rotation = spin(q.rotation, 0.4 * q.custom.x, in.dt);
    let t = life01(q);
    q.size = size_over_life(t) * q.custom.y;
    let dust = mix(vec3<f32>(0.85, 0.72, 0.58), vec3<f32>(0.62, 0.64, 0.7), q.custom.z);
    let c = tone(t);
    q.color = vec4<f32>(mix(c.rgb, c.rgb * dust, params.kinds), c.a);
    return q;
}
