// neon_2d example: the flash of an explosion or a hit. One or two big soft discs at the point, swelling fast
// and burning out (`size_over_life`, `glow`), HDR and additive: the bloom turns them into a burst of light.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import prism_generated::neon_flash::{params, size_over_life, glow};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.origin;
    p.vel = vec3<f32>(0.0);
    p.life = params.life * select(1.0, 0.65, in.index > 0u);
    p.size = params.size * select(1.0, 0.55, in.index > 0u);
    p.color = in.instance.params[0] * glow(0.0).a;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let t = life01(q);
    q.size = p.size * size_over_life(t);
    q.color = mix(in.instance.params[0], in.instance.params[1], 1.0 - t) * glow(t).a * params.intensity;
    return q;
}
