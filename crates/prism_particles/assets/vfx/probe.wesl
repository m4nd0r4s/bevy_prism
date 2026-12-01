// Test (tests/arena.rs): records what the instance table and the emit records hand to `spawn`.
//   pos    = emit position (an emitted one) or the spawn point along the instance's motion
//   color  = emit normal (xyz)
//   custom = (instance.params[0].x, emit_user, spawn_t, instance.user)
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::probe::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.life = params.life;
    let prev = in.instance.prev_world_from_local[3].xyz;
    if in.emit_user != 0u {
        p.pos = in.emit_position;
    } else {
        p.pos = mix(prev, in.origin, in.spawn_t);
    }
    p.color = vec4<f32>(in.emit_normal, 1.0);
    p.custom = vec4<f32>(in.instance.params[0].x, f32(in.emit_user), in.spawn_t, f32(in.instance.user));
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    return q;
}
