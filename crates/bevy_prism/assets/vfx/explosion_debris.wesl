// vfx_explosion example: debris, chunks of rock (a mesh per particle) thrown up and out, tumbling
// around a random axis, bouncing on the ground and cooling from glowing to dark.
import prism_generated::chunk::{Chunk, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::explosion_debris::{params, tone};

fn spawn(in: SpawnInput) -> Chunk {
    var p = in.particle;
    let scale = max(in.instance.params[1].x, 0.05);
    let up = normalize(random_direction(in.seed) + vec3<f32>(0.0, 1.4, 0.0));
    p.pos = in.origin + vec3<f32>(0.0, 0.3 * scale, 0.0);
    p.vel = up * params.speed * scale * (0.45 + 0.55 * random(in.seed ^ 0x41u));
    p.life = 2.4 + random(in.seed ^ 0x42u);
    p.size = (0.16 + 0.14 * random(in.seed ^ 0x43u)) * scale;
    p.axis = random_direction(in.seed ^ 0x44u);
    p.rotation = random(in.seed ^ 0x45u) * 6.2831853;
    p.spin = (random(in.seed ^ 0x46u) - 0.5) * 16.0;
    p.color = tone(0.0);
    return p;
}

fn update(in: UpdateInput, p: Chunk) -> Chunk {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, 0.12, in.dt);
    if q.pos.y < 0.1 && q.vel.y < 0.0 {
        q.pos.y = 0.1;
        q.vel = vec3<f32>(q.vel.x * 0.65, -q.vel.y * 0.3, q.vel.z * 0.65);
        q.spin = q.spin * 0.55;
    }
    q.rotation += q.spin * in.dt;
    q.color = tone(life01(q));
    return q;
}
