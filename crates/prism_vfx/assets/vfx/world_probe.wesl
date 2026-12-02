// Test (tests/world.rs): a particle that falls under gravity, is pushed by the world's force
// fields, collides with the analytic colliders, and reports its collisions and deaths as typed events.
// `custom.x` is its birth index, `custom.y` the collisions it had.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, CollideInput, DeathInput};
import prism_generated::world_probe::{params, wind};
import prism_generated::world_probe_world::{emit_event, HitEvent};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.emit_position + vec3<f32>(f32(in.index) * params.spread, 0.0, 0.0);
    p.vel = in.emit_normal * params.speed;
    p.life = params.life;
    p.size = 0.05;
    p.custom = vec4<f32>(f32(in.index), 0.0, 0.0, 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= params.gravity * in.dt;
    q.vel += wind(q.pos, q.vel, in.time) * in.dt;
    return q;
}

fn on_collide(in: CollideInput, p: Particle) -> Particle {
    var q = p;
    emit_event(in.instance, in.point, p.vel, HitEvent(in.speed, in.collider, 1u, 0u));
    q.custom.y += 1.0;
    q.life = min(q.life, q.age + params.shorten);
    return q;
}

fn on_death(in: DeathInput, p: Particle) {
    emit_event(in.instance, p.pos, p.vel, HitEvent(0.0, 0xffffffffu, 2u, select(0u, 1u, in.killed)));
}
