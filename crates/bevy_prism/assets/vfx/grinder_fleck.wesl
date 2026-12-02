// vfx example: a fleck of light where a grinder spark hit the floor (a `Spawn::on_collision_of`
// sub-emitter of a type that collides with the scene DEPTH: its events are appended by the
// per-camera kernel and spawn in the next frame). `emit_position` is where it hit.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import prism_generated::grinder_fleck::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.emit_position + in.emit_normal * 0.02;
    p.vel = in.emit_normal * 0.4;
    p.life = 0.16;
    p.size = params.size;
    p.color = vec4<f32>(1.0, 0.7, 0.3, 1.0) * 3.0;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.color.a = 1.0 - life01(q);
    return q;
}
