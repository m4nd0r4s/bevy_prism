// spell_arena example: the flash of an impact. One big soft disc and a few smaller ones at the hit
// point, born at once: they swell fast (`size_over_life`) and burn out (`glow` over life), HDR and
// additive, so the bloom turns them into a flare. The tint is the spell's `color`, whitened at the start.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import prism_generated::spell_flare::{params, size_over_life, glow};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let n = in.instance.params[2].xyz;
    let big = select(0.45, 1.0, in.index == 0u);
    p.pos = in.origin + n * 0.08 + random_direction(in.seed) * 0.12 * (1.0 - big);
    p.vel = n * params.drift * (0.5 + random(in.seed ^ 0x51u)) * (1.0 - big);
    p.life = params.life * (0.55 + 0.45 * big);
    p.size = params.size * big;
    p.rotation = random(in.seed ^ 0x52u) * 6.28318;
    p.color = in.instance.params[1] * glow(0.0).a;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let t = life01(q);
    let g = glow(t).a;
    q.size = p.size * size_over_life(t);
    q.color = mix(in.instance.params[0], in.instance.params[1], 1.0 - t) * g * params.intensity;
    return q;
}
