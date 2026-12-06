// storm_coast example: rain. Drops are born in a box that follows the camera and fall at a steady
// speed; the world's force fields (`wind()`: the shared `Wind` global's gust and the gust fields that
// run through the scene) push them sideways, the analytic colliders (the sea, the land, the lighthouse,
// a slab of rock) stop them, and every collision is reported twice: to the splash sub-emitter (where
// the drop hit) and, for one drop in eight, as a typed event to the CPU (`StormHit`).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, CollideInput};
import bevy_prism::particles::random::random;
import prism_generated::storm_rain::{params, wind};
import prism_generated::storm_rain_world::{emit_event, StormHit};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let r1 = random(in.seed);
    let r2 = random(in.seed ^ 0x9e37u);
    let r3 = random(in.seed ^ 0x51a1u);
    p.pos = in.origin + vec3<f32>(params.half_x * (2.0 * r1 - 1.0), params.top + 4.0 * r3, params.half_z * (2.0 * r2 - 1.0));
    p.vel = vec3<f32>(0.0, -params.fall * (0.9 + 0.2 * r3), 0.0);
    p.life = 8.0;
    p.size = params.width * (0.7 + 0.6 * random(in.seed ^ 0x77u));
    p.color = vec4<f32>(0.62, 0.74, 1.0, 0.3 + 0.35 * r3);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    // Only the horizontal part of the wind: the drops fall at their own speed.
    let a = wind(q.pos, vec3<f32>(q.vel.x, 0.0, q.vel.z), in.time);
    q.vel.x += a.x * in.dt;
    q.vel.z += a.z * in.dt;
    return q;
}

// A drop hit a collider: tell the CPU what it hit (`in.tag`) and how hard, for one drop in eight.
fn on_collide(in: CollideInput, p: Particle) -> Particle {
    if random(in.seed ^ 0xa11eu) < 0.125 {
        emit_event(in.instance, in.point, p.vel, StormHit(in.speed, in.tag));
    }
    return p;
}
