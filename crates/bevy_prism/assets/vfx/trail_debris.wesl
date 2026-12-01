// vfx_trails example: debris, mesh particles thrown by the same blast as the sparks. The layout
// has an `axis` and a `rotation`: the mesh renderer turns the mesh's +Y to `axis` and spins it by
// `rotation` around it, and `update` advances the spin.
import prism_generated::debris_piece::{DebrisPiece, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::debris::{params, tone};

fn spawn(in: SpawnInput) -> DebrisPiece {
    var p = in.particle;
    let up = normalize(random_direction(in.seed) + vec3<f32>(0.0, 1.3, 0.0));
    p.pos = in.origin;
    p.vel = up * params.speed * (0.5 + 0.5 * random(in.seed ^ 0x61u));
    p.life = 2.2 + random(in.seed ^ 0x62u);
    p.size = 0.14 + 0.1 * random(in.seed ^ 0x63u);
    p.axis = random_direction(in.seed ^ 0x64u);
    p.rotation = random(in.seed ^ 0x65u) * 6.2831853;
    p.spin = (random(in.seed ^ 0x66u) - 0.5) * 14.0;
    p.color = tone(random(in.seed ^ 0x67u));
    return p;
}

fn update(in: UpdateInput, p: DebrisPiece) -> DebrisPiece {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, 0.15, in.dt);
    // A soft bounce on the ground: debris rattles along it before it fades.
    if q.pos.y < 0.12 && q.vel.y < 0.0 {
        q.pos.y = 0.12;
        q.vel = vec3<f32>(q.vel.x * 0.7, -q.vel.y * 0.3, q.vel.z * 0.7);
        q.spin = q.spin * 0.6;
    }
    q.rotation += q.spin * in.dt;
    // Shrinks away at the end of its life.
    q.size = q.size * (1.0 - smoothstep(0.85, 1.0, life01(q)) * 0.05);
    return q;
}
