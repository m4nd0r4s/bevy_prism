// Test (tests/world.rs): a parent with a custom layout whose `heat` and `tag` are forwarded to its
// sub-emitter children.
import prism_generated::fwd::{Fwd, SpawnInput, UpdateInput};
import prism_generated::fwd_parent::params;

fn spawn(in: SpawnInput) -> Fwd {
    var p = in.particle;
    p.pos = in.emit_position;
    p.vel = vec3<f32>(0.0);
    p.life = 100.0;
    p.heat = 2.5 + f32(in.index);
    p.tag = 1000u + in.index;
    p.other = 9.0;
    return p;
}

fn update(in: UpdateInput, p: Fwd) -> Fwd {
    var q = p;
    q.vel.y -= 9.8 * in.dt;
    return q;
}
