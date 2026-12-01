// Test (tests/std_material.rs): four quads in a row, side by side. Quad k has its life fraction at
// 0.1 + 0.25 k when `use_frames` is 1 (so a flipbook that plays once over the life shows frame k),
// and the given size and alpha. They never die.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::std_quads::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let k = f32(in.index % 4u);
    p.pos = in.origin + vec3<f32>((k - 1.5) * params.spacing, 0.0, 0.0);
    p.life = 1000.0;
    p.age = (0.1 + 0.25 * k) * 1000.0 * params.use_frames;
    p.size = params.size;
    p.color = vec4<f32>(1.0, 1.0, 1.0, params.alpha);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
