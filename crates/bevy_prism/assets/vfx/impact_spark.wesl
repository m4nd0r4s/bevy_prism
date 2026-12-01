// vfx_impacts example: a fan of sparks thrown off a surface. `emit_position` and `emit_normal`
// come from `VfxCommands::emit` (the hit point and the surface normal); a one-shot played by
// `play_vfx` has no hit, so they are the instance's origin and +Y (a fountain of sparks), and the
// instance's first parameter (`instance.params[0].x`) overrides the speed (an explosion's scale).
// `emit_user` is the surface kind (0 ground, 1 wall): it tints the sparks.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_in_sphere};
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::impact_spark::{params, heat};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let dir = normalize(in.emit_normal + random_in_sphere(in.seed) * 0.9);
    let scale = in.instance.params[0].x;
    let speed = select(params.speed, scale, scale > 0.0);
    p.pos = in.emit_position + in.emit_normal * 0.02;
    p.vel = dir * speed * (0.4 + 0.6 * random(in.seed ^ 0x31u));
    p.life = 0.35 + 0.35 * random(in.seed ^ 0x32u);
    p.size = 0.09;
    p.custom = vec4<f32>(f32(in.emit_user), 0.0, 0.0, 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, 0.9, in.dt);
    // The ground: a soft bounce.
    if q.pos.y < 0.0 && q.vel.y < 0.0 {
        q.pos.y = 0.0;
        q.vel.y = -q.vel.y * 0.35;
    }
    let t = life01(q);
    let cool = vec3<f32>(0.55, 0.8, 1.0);
    q.color = heat(t);
    q.color = vec4<f32>(mix(q.color.rgb, q.color.rgb * cool, q.custom.x), q.color.a);
    q.size = 0.09 * (1.0 - 0.6 * t);
    return q;
}
