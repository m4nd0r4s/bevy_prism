// spell_arena example: the sparks of an impact. Thrown off the shield in a wide lobe around the hit's
// normal (the instance's `normal` parameter), pulled down by gravity, slowed by drag, and drawn as
// streaks along their velocity. They collide with the arena (`collide = Colliders`: the floor, the
// pillars; the emitter's response bounces them), so they skip across the stone and settle. Each one
// dies into a sub-emitter's embers (`OnDeathOf` in the .vfx.ron).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::spell_sparks::{params, heat};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let n = in.instance.params[2].xyz;
    let scale = max(in.instance.params[3].x, 0.05);
    let dir = normalize(n * 1.1 + random_direction(in.seed) * 0.95 + vec3<f32>(0.0, 0.35, 0.0));
    p.pos = in.origin + n * 0.05;
    p.vel = dir * params.speed * scale * (0.25 + 0.75 * random(in.seed ^ 0x31u));
    p.life = 0.9 + 1.0 * random(in.seed ^ 0x32u);
    p.size = 0.05 * (0.6 + 0.8 * random(in.seed ^ 0x33u));
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, params.drag, in.dt);
    // The element's color, bright at birth and cooling to its hue.
    let g = heat(life01(q));
    let tint = in.instance.params[0].rgb;
    let hue = tint / max(max(tint.r, max(tint.g, tint.b)), 0.001);
    let lum = (g.r + g.g + g.b) / 3.0;
    q.color = vec4<f32>(mix(g.rgb, vec3<f32>(lum) * hue * 1.6, 0.75) * params.glow, g.a);
    return q;
}
