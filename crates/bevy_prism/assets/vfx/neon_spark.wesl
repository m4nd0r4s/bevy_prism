// neon_2d example: sparks and shards, thrown in the plane in every direction (or, with `bias`, mostly along
// the instance's `dir` parameter), slowed by drag and drawn as streaks along their velocity. One module, three
// looks: explosion sparks (fast and short), debris (slower, longer, bigger) and the sparks of a bullet's hit.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::forces::drag;
import prism_generated::neon_spark::{params, heat};

const TAU: f32 = 6.2831853;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let toward = in.instance.params[2];                    // xy: the way the hit came from (zero for an explosion)
    let a = random(in.seed) * TAU;
    var dir = vec2<f32>(cos(a), sin(a));
    dir = normalize(dir + toward.xy * params.bias);
    p.pos = in.origin + vec3<f32>(dir * params.radius, 0.0);
    p.vel = vec3<f32>(dir * params.speed * (0.2 + 0.8 * random(in.seed ^ 0x81u)), 0.0);
    p.life = params.life * (0.55 + 0.9 * random(in.seed ^ 0x82u));
    p.size = params.size * (0.6 + 0.8 * random(in.seed ^ 0x83u));
    p.color = heat(0.0) * in.instance.params[0];
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = drag(q.vel, params.drag, in.dt);
    let t = life01(q);
    // Hot white at birth, the player's color as it cools, gone at the end.
    let g = heat(t);
    let tint = in.instance.params[0].rgb;
    q.color = vec4<f32>(mix(vec3<f32>(g.r), tint * g.r, smoothstep(0.0, 0.35, t)), g.a);
    return q;
}
