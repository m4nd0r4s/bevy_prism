// neon_2d example: the ship's thruster. Soft HDR discs thrown backward (-x) from the ship, in a narrow cone,
// slowed by drag and cooling along a gradient; the 3D particles are drawn by an orthographic camera over the
// 2D scene, so sizes and speeds are in the scene's pixels. The player's color is parameter slot 0.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::forces::drag;
import prism_generated::neon_jet::{params, fade};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let prev = in.instance.prev_world_from_local[3].xyz;
    p.pos = mix(prev, in.origin, in.spawn_t) + vec3<f32>(0.0, (random(in.seed) - 0.5) * params.spread * 0.12, 0.0);
    p.vel = vec3<f32>(-params.speed * (0.55 + 0.7 * random(in.seed ^ 0x71u)), (random(in.seed ^ 0x72u) - 0.5) * params.spread, 0.0);
    p.life = params.life * (0.6 + 0.8 * random(in.seed ^ 0x73u));
    p.size = params.size * (0.6 + 0.7 * random(in.seed ^ 0x74u));
    p.color = fade(0.0) * in.instance.params[0];
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = drag(q.vel, 1.1, in.dt);
    let t = life01(q);
    q.color = fade(t) * in.instance.params[0];
    q.size = p.size * (1.0 - 0.75 * t);
    return q;
}
