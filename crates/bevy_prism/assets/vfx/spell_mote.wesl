// spell_arena example: motes shed by a projectile (and the hot-reload copy of the check). Small soft
// discs that drift away from the path, rise a little and go out.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::particles::forces::drag;
import prism_generated::spell_mote::{params, fade};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let prev = in.instance.prev_world_from_local[3].xyz;
    p.pos = mix(prev, in.origin, in.spawn_t) + random_direction(in.seed ^ 0x21u) * 0.06;
    p.vel = random_direction(in.seed ^ 0x22u) * params.speed + vec3<f32>(0.0, params.rise, 0.0);
    p.life = params.life * (0.6 + 0.8 * random(in.seed ^ 0x23u));
    p.size = params.size * (0.5 + random(in.seed ^ 0x24u));
    p.color = fade(0.0) * in.instance.params[0];
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = drag(q.vel, 1.4, in.dt);
    let t = life01(q);
    q.color = fade(t) * in.instance.params[0];
    q.size = p.size * (1.0 - 0.6 * t);
    return q;
}
