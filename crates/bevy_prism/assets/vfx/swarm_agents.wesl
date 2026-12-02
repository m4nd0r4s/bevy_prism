// swarm example: an agent of a flock. Separation, alignment and cohesion over the neighbours the
// module's grid finds (`neighbors(radius = ..)`, built once per frame from the positions of the
// frame before, so every agent sees the same snapshot), plus whatever the world's force fields push
// it toward (`wind()`: here a moving attractor and the repeller around the obstacle). The
// obstacle's collider is the safety net; the repeller is why the flock flows around it.
import prism_generated::agent::{Agent, SpawnInput, UpdateInput};
import prism_generated::swarm::{params, wind, neighbors, next_neighbor};
import bevy_prism::particles::random::{random, random_in_sphere, random_direction};

fn spawn(in: SpawnInput) -> Agent {
    var p = in.particle;
    p.pos = in.origin + random_in_sphere(in.seed) * params.spawn_radius;
    p.vel = random_direction(in.seed ^ 5u) * params.max_speed * 0.5;
    p.life = 1.0;
    p.size = 0.14 + 0.08 * random(in.seed ^ 9u);
    p.color = vec4<f32>(0.4, 0.8, 1.0, 1.0);
    p.axis = normalize(p.vel);
    p.seen = 0.0;
    return p;
}

fn update(in: UpdateInput, p: Agent) -> Agent {
    var q = p;
    var separation = vec3<f32>(0.0);
    var alignment = vec3<f32>(0.0);
    var center = vec3<f32>(0.0);
    var n = 0.0;
    var it = neighbors(p.pos, params.radius, in.slot);
    loop {
        let nb = next_neighbor(&it);
        if !nb.found || n >= 40.0 {
            break;
        }
        n += 1.0;
        separation += (p.pos - nb.pos) / max(nb.dist2, 0.05);
        alignment += nb.vel;
        center += nb.pos;
    }
    var a = wind(p.pos, p.vel, in.time);
    if n > 0.0 {
        a += separation * params.separation;
        a += (alignment / n - p.vel) * params.alignment;
        a += (center / n - p.pos) * params.cohesion;
    }
    q.vel += a * in.dt;
    // A steady cruising speed.
    let speed = length(q.vel);
    q.vel *= clamp(speed, params.min_speed, params.max_speed) / max(speed, 1.0e-4);
    // Face the way it is going (smoothed), and show how crowded it is.
    q.axis = normalize(mix(q.axis, q.vel / max(length(q.vel), 1.0e-4), 0.2));
    q.seen = n;
    let crowd = clamp(n / 14.0, 0.0, 1.0);
    q.color = vec4<f32>(mix(vec3<f32>(0.25, 0.65, 1.0), vec3<f32>(1.0, 0.75, 0.35), crowd), 1.0);
    return q;
}
