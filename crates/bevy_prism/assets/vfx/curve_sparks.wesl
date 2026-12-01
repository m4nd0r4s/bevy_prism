// particle_curves example: a spiral of glints that rises from a small disc. The size and the color
// of each glint come from a `#[curve]` and a `#[gradient]` of its life, which the inspector's
// Particles panel edits live (a uniform write: the pipeline is never rebuilt).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::shape::disc;
import bevy_prism::particles::forces::{drag, vortex};
import prism_generated::curve_sparks::{params, size_over_life, color_over_life};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let s = disc(in.seed, params.radius);
    p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
    p.vel = vec3<f32>(0.0, params.rise * (0.7 + 0.6 * random(in.seed ^ 0x31u)), 0.0);
    p.life = params.life * (0.8 + 0.4 * random(in.seed ^ 0x77u));
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    // A swirl around the column's axis, and a little drag so the spiral does not fly apart.
    q.vel += vortex(q.pos, in.origin, vec3<f32>(0.0, 1.0, 0.0), params.swirl, 0.6) * in.dt;
    q.vel = drag(q.vel, 0.35, in.dt);
    let t = life01(q);
    q.size = params.base_size * size_over_life(t);
    q.color = color_over_life(t) * params.tint;
    return q;
}
