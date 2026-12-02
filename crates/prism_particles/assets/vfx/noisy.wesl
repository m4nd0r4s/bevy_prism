// Test (tests/textures.rs): a module with a `#[texture(sampler)]` field. A particle reads its texel
// of the 4x1 `noise` image when it is born (`textureLoad`) and samples it in `update`
// (`textureSampleLevel`); the `on_death` hook, which runs in the world pass, reads a texel of its own
// and sends all three to the CPU in a typed event.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, DeathInput};
import prism_generated::noisy::{noise, noise_sampler};
import prism_generated::noisy_world::{emit_event, TexEvent};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.origin;
    p.life = 0.25;
    let i = in.index % 4u;
    p.custom = vec4<f32>(textureLoad(noise, vec2<i32>(i32(i), 0), 0).r, 0.0, f32(i), 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let u = (q.custom.z + 0.5) / 4.0;
    q.custom.y = textureSampleLevel(noise, noise_sampler, vec2<f32>(u, 0.5), 0.0).r;
    return q;
}

fn on_death(in: DeathInput, p: Particle) {
    let hook = textureLoad(noise, vec2<i32>(3, 0), 0).r;
    emit_event(in.instance, p.pos, p.vel, TexEvent(p.custom.x, p.custom.y, hook, p.custom.z));
}
