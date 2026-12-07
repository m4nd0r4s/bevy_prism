// dissolve example: the embers that leave a dissolving object. Each one is born ON the object's surface
// (`#[mesh_sampler]`: one mesh per chunk, picked by the instance's `params[0].x`), at the glowing edge:
// of several candidate points of the surface it keeps the one the dissolve field puts closest to the
// threshold, with the very function the material calls (`shaders/nodes/dissolve.wesl`). When an ember
// dies it writes a typed event that carries its chunk (the instance's `user`) to Bevy, and its
// sub-emitter (`dissolve_sparks.wesl`) flicks a few sparks from the spot.
//
// Instance params: `params[0]` = (chunk, threshold, seed, scale), `params[1]` = (extent, activity, tolerance).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, DeathInput, life01};
import bevy_prism::particles::random::{random, random_in_sphere};
import bevy_prism::particles::forces::{drag, curl_noise};
import prism_generated::dissolve_embers::{params, surf_a, surf_b, surf_c};
import prism_generated::dissolve_embers_world::{emit_event, ChunkSpark};
import package::shaders::nodes::dissolve::dissolve_field;
import bevy_prism::particles::shape::ShapeSample;

fn sample(chunk: u32, seed: u32) -> ShapeSample {
    if chunk == 0u {
        return surf_a(seed);
    }
    if chunk == 1u {
        return surf_b(seed);
    }
    return surf_c(seed);
}

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let prm = in.instance.params[0];
    let aux = in.instance.params[1];
    let chunk = u32(prm.x + 0.5);
    let thr = prm.y * 0.86 + 0.02;
    // The glowing band is the visible side of the edge: d a little above 0.
    let want = 0.02;
    var best = sample(chunk, in.seed);
    var best_d = dissolve_field(best.position, prm.w, prm.z, aux.x) - thr;
    for (var k = 1u; k < 32u; k = k + 1u) {
        let s = sample(chunk, in.seed * 31u + k * 7919u);
        let d = dissolve_field(s.position, prm.w, prm.z, aux.x) - thr;
        if abs(d - want) < abs(best_d - want) {
            best_d = d;
            best = s;
        }
    }
    let real = aux.y > 0.5 && abs(best_d - want) < aux.z;
    let n = normalize((in.world_from_local * vec4<f32>(best.direction, 0.0)).xyz);
    p.pos = (in.world_from_local * vec4<f32>(best.position, 1.0)).xyz + n * 0.012;
    p.vel = n * (0.25 + 0.5 * random(in.seed ^ 0x51u)) * params.speed + vec3<f32>(0.0, 0.35 * params.speed, 0.0);
    p.life = select(0.02, 0.6 + 0.8 * random(in.seed ^ 0x52u), real);
    p.size = select(0.0, params.size * (0.5 + 0.9 * random(in.seed ^ 0x53u)), real);
    p.color = vec4<f32>(6.0, 2.2, 0.35, 1.0);
    // custom: the field's distance to the threshold where it was born, the chunk, a flag for a real ember.
    p.custom = vec4<f32>(best_d, f32(chunk), select(0.0, 1.0, real), 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let t = life01(q);
    let sway = curl_noise(q.pos * 1.7, in.time * 0.5);
    q.vel = q.vel + (sway * 0.8 + vec3<f32>(0.0, 0.55, 0.0)) * in.dt;
    q.vel = drag(q.vel, 1.1, in.dt);
    // Hot orange to deep red, shrinking and fading.
    q.color = vec4<f32>(mix(vec3<f32>(6.0, 2.2, 0.35), vec3<f32>(1.2, 0.12, 0.02), t), 1.0 - t * t);
    q.size = params.size * (1.0 - 0.6 * t) * select(0.0, 1.0, q.custom.z > 0.5);
    return q;
}

fn on_death(in: DeathInput, p: Particle) {
    if p.custom.z > 0.5 {
        emit_event(in.instance, p.pos, p.vel, ChunkSpark(u32(p.custom.y + 0.5)));
    }
}
