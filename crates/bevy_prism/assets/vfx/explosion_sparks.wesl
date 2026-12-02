// vfx_explosion example: sparks, thrown in every direction (a little upward), pulled down by
// gravity and slowed by drag; drawn as streaks along their velocity (`Stretched`). They take the
// player's color (parameter slot 0) and the Vfx's `intensity` bound to the module's `glow`
// (set-level: every explosion's sparks).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::explosion_sparks::{params, heat};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let scale = max(in.instance.params[1].x, 0.05);
    let dir = normalize(random_direction(in.seed) + vec3<f32>(0.0, 0.5, 0.0));
    p.pos = in.origin + vec3<f32>(0.0, 0.4 * scale, 0.0);
    p.vel = dir * params.speed * scale * (0.3 + 0.7 * random(in.seed ^ 0x31u));
    p.life = 0.6 + 0.8 * random(in.seed ^ 0x32u);
    p.size = 0.05;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, params.drag, in.dt);
    // A spark that hits the ground rolls to a stop.
    if q.pos.y < 0.03 && q.vel.y < 0.0 {
        q.pos.y = 0.03;
        q.vel = vec3<f32>(q.vel.x * 0.6, -q.vel.y * 0.25, q.vel.z * 0.6);
    }
    let tint = in.instance.params[0].rgb;
    let hue = tint / max(max(tint.r, max(tint.g, tint.b)), 0.001);
    let g = heat(life01(q));
    let lum = (g.r + g.g + g.b) / 3.0;
    q.color = vec4<f32>(mix(g.rgb, vec3<f32>(lum) * hue * 1.6, 0.8) * params.glow, g.a);
    return q;
}
