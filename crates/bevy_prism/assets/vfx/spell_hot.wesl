// spell_arena example: the emitter of the hot-reload check, a steady stream of soft discs. Nothing but the
// check's copy of an effect (`vfx/spells/hot_copy.vfx.ron`, written and rewritten at run time) uses this
// module, so its counters belong to the copy alone.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import prism_generated::spell_hot::{params, fade};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.origin;
    p.vel = random_direction(in.seed) * params.speed + vec3<f32>(0.0, params.rise, 0.0);
    p.life = params.life * (0.6 + 0.8 * random(in.seed ^ 0x61u));
    p.size = params.size;
    p.color = fade(0.0) * in.instance.params[0];
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.color = fade(life01(q)) * in.instance.params[0];
    return q;
}
