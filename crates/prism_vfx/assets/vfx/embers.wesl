// Test (tests/layout.rs): a module with a custom layout (`Ember`: rotation, a heat attribute, a
// cold `tag` and a vec2), the block library and a curve and a gradient over life.
import prism_generated::ember::{Ember, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::shape::cone;
import bevy_prism::particles::forces::drag;
import bevy_prism::particles::random::random;
import prism_generated::embers::{params, size_over_life, color_over_life};

fn spawn(in: SpawnInput) -> Ember {
    var p = in.particle;
    let s = cone(in.seed, 20.0, 0.1);
    p.pos = in.origin + s.position;
    p.vel = s.direction * (2.0 + random(in.seed ^ 7u));
    p.life = 1.0 + random(in.seed ^ 9u);
    p.heat = 1.0;
    p.tag = in.index + 1u;
    p.jitter = vec2<f32>(0.25, -0.5);
    p.spin = 0.5;
    return p;
}

fn update(in: UpdateInput, p: Ember) -> Ember {
    var q = p;
    q.vel.y += params.lift * in.dt;
    q.vel = drag(q.vel, 0.5, in.dt);
    let t = life01(q);
    q.heat = 1.0 - t;
    q.size = size_over_life(t);
    q.color = color_over_life(t);
    q.spin += 2.0 * in.dt;
    return q;
}
