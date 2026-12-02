// vfx_weather example: rain. Drops are born in a box high above the instance and fall at a steady
// speed; the world's force fields (`wind()`) push them sideways, the analytic colliders stop them
// (the emitter's response kills a drop that hits something), and every hit is reported twice: as a
// collision event (the splash sub-emitter spawns where the drop hit) and as a typed event to the
// CPU (`RainHit`, which the example turns into "audio": how many drops hit which surface).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, CollideInput};
import bevy_prism::particles::random::random;
import prism_generated::weather_rain::{params, wind};
import prism_generated::weather_rain_world::{emit_event, RainHit};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let r1 = random(in.seed);
    let r2 = random(in.seed ^ 0x9e37u);
    let r3 = random(in.seed ^ 0x51a1u);
    p.pos = in.origin + vec3<f32>(params.half_x * (2.0 * r1 - 1.0), params.top + 3.0 * r3, params.half_z * (2.0 * r2 - 1.0));
    p.vel = vec3<f32>(0.0, -params.fall * (0.92 + 0.16 * r3), 0.0);
    p.life = 6.0;
    p.size = params.width * (0.7 + 0.6 * random(in.seed ^ 0x77u));
    p.color = vec4<f32>(0.66, 0.78, 1.0, 0.5 + 0.35 * r3);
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

// A drop hit a collider: tell the CPU what it hit (`in.tag`) and how hard.
fn on_collide(in: CollideInput, p: Particle) -> Particle {
    emit_event(in.instance, in.point, p.vel, RainHit(in.speed, in.tag));
    return p;
}
