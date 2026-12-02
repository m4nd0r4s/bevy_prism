// Test (tests/world.rs): a child that spawns where its parent's particles hit something: it
// remembers the parent's birth index (`custom.x`), the normal's y (`custom.y`) and the parent's
// forwarded attribute (`custom.z`).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::probe_child::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.emit_position;
    p.life = 2.0;
    p.custom = vec4<f32>(in.parent.custom.x, in.emit_normal.y, in.parent.custom.y, f32(in.from_event));
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
