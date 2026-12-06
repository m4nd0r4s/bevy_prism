// firefly_meadow example: a firefly. Flying, it flocks (separation, alignment and cohesion over the
// neighbours the module's grid finds: a 2D grid on the ground plane), is pulled by the world's force
// fields (`wind()`: here the attractor that follows the cursor, and a breath of wind), wanders on slow
// sines, keeps to an altitude band and blinks. Now and then it dives; the ground's collider sticks it,
// and the `on_collide` hook starts its rest and writes a typed `Landing` event for the CPU: that is
// what lights the grass around it. Landed, it glows steadily for a few seconds and takes off again.
//
// Its color is the instance's own: `in.instance.params[0]` is the tint of the swarm it belongs to (the
// example starts three instances of this one type, with three tints and one shared neighbours grid).
import prism_generated::fly::{Fly, SpawnInput, UpdateInput, CollideInput};
import prism_generated::fireflies::{params, wind, neighbors, next_neighbor};
import prism_generated::fireflies_world::{emit_event, Landing};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::random::hash21;

fn spawn(in: SpawnInput) -> Fly {
    var p = in.particle;
    let r1 = random(in.seed);
    let r2 = random(in.seed ^ 0x9e37u);
    let r3 = random(in.seed ^ 0x51a1u);
    p.pos = in.origin + vec3<f32>(params.spread * (2.0 * r1 - 1.0), 0.9 + 1.0 * r3, params.spread * (2.0 * r2 - 1.0));
    let dir = random_direction(in.seed ^ 5u);
    p.vel = vec3<f32>(dir.x, 0.0, dir.z) * 0.8;
    p.life = 1.0;
    p.size = 0.045 + 0.03 * random(in.seed ^ 9u);
    p.phase = random(in.seed ^ 0x77u);
    p.rest = 0.0;
    p.seen = 0.0;
    p.color = vec4<f32>(in.instance.params[0].rgb, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Fly) -> Fly {
    var q = p;
    let t = in.time;
    var glow = 0.0;
    if q.rest > 0.0 {
        // Landed: still, glowing steadily, then up again.
        q.rest -= in.dt;
        q.vel = vec3<f32>(0.0);
        glow = 1.5 + 0.25 * sin(t * 2.2 + q.phase * 20.0);
        if q.rest <= 0.0 {
            q.rest = 0.0;
            q.vel = vec3<f32>(0.4 * (random(in.seed) - 0.5), 1.4 + random(in.seed ^ 3u), 0.4 * (random(in.seed ^ 7u) - 0.5));
        }
    } else {
        var separation = vec3<f32>(0.0);
        var alignment = vec3<f32>(0.0);
        var center = vec3<f32>(0.0);
        var n = 0.0;
        var it = neighbors(p.pos, params.radius, in.slot);
        loop {
            let nb = next_neighbor(&it);
            if !nb.found || n >= 24.0 {
                break;
            }
            n += 1.0;
            separation += (p.pos - nb.pos) / max(nb.dist2, 0.04);
            alignment += nb.vel;
            center += nb.pos;
        }
        var a = wind(p.pos, p.vel, t);
        // Separation is for the ground plane and bounded: a crowd must not shove a firefly into the
        // ground (landings are the dives', not the jostling's).
        separation.y *= 0.05;
        let sep_len = length(separation) * params.separation;
        separation = separation / max(length(separation), 1.0e-4) * min(sep_len, 5.0);
        if n > 0.0 {
            a += separation;
            a += (alignment / n - p.vel) * params.alignment;
            a += (center / n - p.pos) * params.cohesion;
        }
        // Slow wandering and an altitude band.
        a += vec3<f32>(sin(t * 1.1 + q.phase * 40.0), 0.3 * sin(t * 1.7 + q.phase * 23.0), cos(t * 0.9 + q.phase * 31.0)) * 1.1;
        let target_y = 0.7 + 1.0 * (0.5 + 0.5 * sin(q.phase * 50.0 + t * 0.3));
        a.y += (target_y - p.pos.y) * 1.6 - max(p.pos.y - 2.4, 0.0) * 5.0;
        // Stay over the meadow.
        let from_center = p.pos.xz - params.center.xz;
        let r = length(from_center);
        a.x -= from_center.x / max(r, 1.0) * smoothstep(params.radius_limit - 8.0, params.radius_limit, r) * 4.0;
        a.z -= from_center.y / max(r, 1.0) * smoothstep(params.radius_limit - 8.0, params.radius_limit, r) * 4.0;
        // A dive, now and then: one window in a few dozen, a per-firefly hash.
        let window = floor(t * 0.25 + q.phase * 13.0);
        if hash21(vec2<f32>(q.phase * 91.7, window)) < params.dive_chance && p.pos.y < 1.6 {
            a.y -= 6.0;
            a += -p.vel * 0.8;
        }
        q.vel += a * in.dt;
        let speed = length(q.vel);
        q.vel *= clamp(speed, params.min_speed, params.max_speed) / max(speed, 1.0e-4);
        q.seen = n;
        // Blinks: a bright beat now and then.
        glow = 0.25 + 1.1 * smoothstep(0.6, 0.97, sin(t * 2.4 + q.phase * 6.2831853));
    }
    let tint = in.instance.params[0].rgb;
    q.color = vec4<f32>(tint * glow, 1.0);
    return q;
}

// The ground (or anything with a collider) stopped a firefly: it rests for a few seconds, and the
// CPU is told where, so the grass around it lights up.
fn on_collide(in: CollideInput, p: Fly) -> Fly {
    var q = p;
    q.vel = vec3<f32>(0.0);
    q.rest = 3.0 + 4.0 * random(in.seed ^ 0xbeefu);
    emit_event(in.instance, in.point, p.vel, Landing(in.instance.params[0].w, in.speed));
    return q;
}
