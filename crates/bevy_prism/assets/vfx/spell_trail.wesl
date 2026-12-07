// spell_arena example: the points of a projectile's ribbon trail. The player's transform is the
// projectile's, so each point is laid along the path it took this frame (`Spawn::per_meter`, `spawn_t`);
// after birth the points drift in a curl-noise field (the trail frays like smoke) and the strip's width
// and color follow the age (`size_over_life` is the taper, `fade` the color from the hot head to the
// cold tail, both baked tables).
import prism_generated::spell_point::{SpellPoint, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::forces::{drag, curl_noise};
import prism_generated::spell_trail::{params, size_over_life, fade};

fn spawn(in: SpawnInput) -> SpellPoint {
    var p = in.particle;
    let prev = in.instance.prev_world_from_local[3].xyz;
    p.pos = mix(prev, in.origin, in.spawn_t);
    p.vel = vec3<f32>(0.0);
    p.life = params.life;
    p.size = params.width;
    p.color = fade(0.0) * in.instance.params[0];
    return p;
}

fn update(in: UpdateInput, p: SpellPoint) -> SpellPoint {
    var q = p;
    q.vel += curl_noise(q.pos * 0.9, in.time * 0.5) * params.swirl * in.dt;
    q.vel = drag(q.vel, 1.6, in.dt);
    let t = life01(q);
    q.size = params.width * size_over_life(t);
    q.color = fade(t) * in.instance.params[0];
    return q;
}
