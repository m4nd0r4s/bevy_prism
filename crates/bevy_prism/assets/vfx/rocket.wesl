// Exemplo vfx: foguetes. Sobem do emissor com um pouco de deriva e explodem ao morrer (o efeito
// `Burst` é um sub-emissor deles: `on_death_of(foguetes, n)`).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, random3};
import prism_generated::rocket;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let r = random3(in.seed);
    p.pos = in.origin + vec3<f32>(r.x * 2.5, 0.0, r.z * 1.5);
    p.vel = vec3<f32>(r.x * 1.2, rocket::params.speed * (0.85 + 0.3 * random(in.seed ^ 0x11u)), r.z * 1.2);
    p.life = 1.1 + 0.5 * random(in.seed ^ 0x22u);
    p.size = 0.09;
    // Matiz da explosão: os filhos leem `parent.custom.x`.
    p.custom = vec4<f32>(random(in.seed ^ 0x33u), 0.0, 0.0, 0.0);
    p.color = vec4<f32>(1.0, 0.8, 0.5, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= rocket::params.gravity * in.dt;
    return q;
}
