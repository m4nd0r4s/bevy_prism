// dissolve example: the sparks an ember flicks where it dies (a `Spawn::on_death_of("embers", 3)`
// sub-emitter). The child reads its parent in `in.parent`.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_in_sphere};
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::dissolve_sparks::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let real = in.parent.custom.z > 0.5;
    p.pos = in.parent.pos;
    p.vel = in.parent.vel * 0.3 + random_in_sphere(in.seed) * params.speed;
    p.life = select(0.02, 0.25 + 0.35 * random(in.seed ^ 0x61u), real);
    p.size = select(0.0, params.size * (0.5 + random(in.seed ^ 0x62u)), real);
    p.color = vec4<f32>(8.0, 4.5, 1.2, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -5.0, 0.0), in.dt);
    q.vel = drag(q.vel, 1.5, in.dt);
    q.color.a = 1.0 - life01(q);
    return q;
}
