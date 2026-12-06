// storm_coast example: the droplets a raindrop throws up where it hit (a `Spawn::on_collision_of`
// sub-emitter). The child reads the drop in `in.parent` and the surface normal in `emit_normal`.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_in_sphere};
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::storm_splash::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let n = normalize(in.emit_normal);
    var dir = normalize(n * 1.3 + random_in_sphere(in.seed));
    dir = dir - n * min(dot(dir, n), 0.0) * 2.0;
    // The harder the drop hit, the higher the droplets go.
    let hit = clamp(length(in.parent.vel) / 13.0, 0.4, 1.2);
    p.pos = in.emit_position + n * 0.03;
    p.vel = dir * params.speed * hit * (0.4 + 0.6 * random(in.seed ^ 0x31u));
    p.life = 0.2 + 0.22 * random(in.seed ^ 0x32u);
    p.size = params.size * (0.6 + 0.7 * random(in.seed ^ 0x33u));
    p.color = vec4<f32>(0.8, 0.9, 1.0, 0.9);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -9.8, 0.0), in.dt);
    q.vel = drag(q.vel, 1.4, in.dt);
    let t = life01(q);
    q.color.a = 0.9 * (1.0 - t * t);
    return q;
}
