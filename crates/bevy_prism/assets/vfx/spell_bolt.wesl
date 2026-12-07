// spell_arena example: the shards that ride on a projectile. They are the bolt's bright, stretched head
// AND its hit detection: each shard is born on the projectile with its velocity (the projectile's own,
// written into the instance's `dir` parameter every frame), so it stays on it, and the module says
// `collide = Colliders` against the casters' shield spheres. A shard that touches a shield writes a
// typed GPU event (`SpellHit`: which spell, which shield, how fast) from its `on_collide` hook and
// dies; the CPU hears the event about two frames later and answers with the impact.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, CollideInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import prism_generated::spell_bolt::{params, heat};
import prism_generated::spell_bolt_world::{emit_event, SpellHit};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let dir = in.instance.params[2];                       // xyz: unit direction, w: speed (m/s)
    let prev = in.instance.prev_world_from_local[3].xyz;
    p.pos = mix(prev, in.origin, in.spawn_t) + random_direction(in.seed ^ 0x11u) * params.radius;
    // The projectile's velocity plus a little of everything: a few shards run ahead of the head.
    let lead = 1.0 + params.lead * random(in.seed ^ 0x12u);
    p.vel = dir.xyz * dir.w * lead + random_direction(in.seed ^ 0x13u) * params.spread;
    p.life = params.life * (0.6 + 0.8 * random(in.seed ^ 0x14u));
    p.size = params.size * (0.55 + 0.9 * random(in.seed ^ 0x15u));
    p.color = in.instance.params[1] * params.glow;
    p.custom = vec4<f32>(in.instance.params[3].x, 0.0, 0.0, 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let t = life01(q);
    q.color = in.instance.params[1] * params.glow * heat(t).a;
    q.size = p.size * (1.0 - 0.5 * t);
    return q;
}

// A shard touched a shield: tell the CPU which one (`in.tag`), how hard, and for which projectile
// (the instance's `user`). The emitter's response kills the shard.
fn on_collide(in: CollideInput, p: Particle) -> Particle {
    emit_event(in.instance, in.point, p.vel, SpellHit(in.speed, in.tag, in.instance.user));
    return p;
}
