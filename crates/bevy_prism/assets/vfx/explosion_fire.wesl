// vfx_explosion example: the fireball. A burst of puffs thrown out of a small sphere that cool from
// white-hot (a HDR gradient) to the effect's color and then fade. The color (`color`, parameter slot
// 0, a vec4) and the size (`scale`, slot 1) are per player: `in.instance.params` is where the
// `Vfx`'s named parameters are packed, in declaration order (`Vfx::param_slots`).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_in_sphere};
import bevy_prism::particles::forces::{drag, curl_noise};
import prism_generated::explosion_fire::{params, size_over_life, heat};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let scale = max(in.instance.params[1].x, 0.05);
    p.pos = in.origin + vec3<f32>(0.0, 0.55 * scale, 0.0) + random_in_sphere(in.seed ^ 0x11u) * 0.55 * scale;
    p.vel = random_in_sphere(in.seed ^ 0x12u) * params.speed * scale;
    p.life = params.life * (0.7 + 0.6 * random(in.seed ^ 0x13u));
    p.rotation = random(in.seed ^ 0x14u) * 6.2831853;
    // custom.x: this puff's own random phase, custom.y: the player's scale.
    p.custom = vec4<f32>(random(in.seed ^ 0x15u), scale, 0.0, 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = drag(q.vel, params.drag, in.dt);
    // Hot gas rises, and curls as it cools.
    q.vel.y += params.lift * in.dt;
    q.vel += curl_noise(q.pos * 0.7, in.time * 0.8 + q.custom.x * 4.0) * 1.6 * in.dt;
    let t = life01(q);
    q.size = size_over_life(t) * q.custom.y;
    q.rotation += (q.custom.x - 0.5) * 1.5 * in.dt;
    // White-hot at birth, the instance's color as it cools (the color's brightest channel is 1).
    let tint = in.instance.params[0].rgb;
    let hue = tint / max(max(tint.r, max(tint.g, tint.b)), 0.001);
    let g = heat(t);
    q.color = vec4<f32>(mix(g.rgb, g.rgb * hue, smoothstep(0.0, 0.3, t)), g.a);
    return q;
}
