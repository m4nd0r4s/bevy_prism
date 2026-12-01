// vfx_trails example: the points of a comet's ribbon trail. The player's transform is the comet's, so
// every point is laid along the path the comet took this frame (`Spawn::per_meter` spreads the
// request's points from the previous transform to the current one with `in.spawn_t`): the strip
// is continuous whatever the comet's speed. After they are born the points drift in a curl-noise
// field (the trail swirls like smoke) and the strip's width and color follow the age.
//
// The layout has the ribbon roles; the simulation fills them in: `trail` (the ribbon the point
// belongs to) is the instance's row, so each comet is its own ribbon, and `seq` (the order of the
// points) is the number of points the comet has spawned before this one.
import prism_generated::wisp_point::{WispPoint, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::forces::{drag, curl_noise};
import prism_generated::wisp::{params, size_over_life, fade};

fn spawn(in: SpawnInput) -> WispPoint {
    var p = in.particle;
    let prev = in.instance.prev_world_from_local[3].xyz;
    p.pos = mix(prev, in.origin, in.spawn_t);
    p.vel = vec3<f32>(0.0);
    p.life = params.life;
    p.size = params.width;
    p.color = fade(0.0) * in.instance.params[0];
    return p;
}

fn update(in: UpdateInput, p: WispPoint) -> WispPoint {
    var q = p;
    q.vel += curl_noise(q.pos * 0.6, in.time * 0.4) * params.swirl * in.dt;
    q.vel = drag(q.vel, 1.2, in.dt);
    let t = life01(q);
    q.size = params.width * size_over_life(t);
    q.color = fade(t) * in.instance.params[0];
    return q;
}
