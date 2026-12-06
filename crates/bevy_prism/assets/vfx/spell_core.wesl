// spell_arena example: the glow of a projectile. Many short-lived soft discs on the projectile's path
// (additive, HDR), so the head is a bright core inside a wider halo: two emitters of this module, one
// small and white-hot, one big and faint. `size` and the tint come from the module and the Vfx.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import prism_generated::spell_core::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let prev = in.instance.prev_world_from_local[3].xyz;
    p.pos = mix(prev, in.origin, in.spawn_t);
    p.vel = vec3<f32>(0.0);
    p.life = params.life;
    p.size = params.size * (0.85 + 0.3 * random(in.seed));
    p.color = mix(in.instance.params[0], in.instance.params[1], params.white) * params.glow;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let k = 1.0 - life01(q);
    q.color = mix(in.instance.params[0], in.instance.params[1], params.white) * params.glow * k;
    q.size = p.size * (0.7 + 0.3 * k);
    return q;
}
