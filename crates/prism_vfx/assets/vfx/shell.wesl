// Teste: pai (sub-emissor) que voa e morre com `life`; os filhos nascem na posição dele.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random3};
import prism_generated::shell;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    if in.from_event {
        p.pos = in.parent.pos;
        p.vel = in.parent.vel + random3(in.seed) * shell::params.speed;
    } else {
        p.vel = random3(in.seed) * shell::params.speed;
    }
    p.life = shell::params.life;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
