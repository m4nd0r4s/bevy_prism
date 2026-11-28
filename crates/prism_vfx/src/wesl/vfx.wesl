// bevy_prism::vfx — contrato dos módulos de efeito do prism_vfx (docs/phase-5-design.md §5.2).
// Registrado pelo PrismVfxPlugin. Um módulo de efeito (o `shader` do `#[vfx(..)]`) define:
//
//   fn spawn(in: SpawnInput) -> Particle            // uma partícula nova (parte de in.particle)
//   fn update(in: UpdateInput, p: Particle) -> Particle  // um passo de uma partícula viva
//
// Depois do `update`, o prism_vfx integra a posição (`pos += vel * dt`), envelhece (`age += dt`)
// e mata a partícula com `age >= life` (ou `life <= 0`). Os parâmetros `#[param]` estão em
// `prism_generated::<efeito>::params`.
import bevy_prism::vfx::types;
import bevy_prism::random::{pcg, pcg3d, u32_to_unit};

alias Particle = types::Particle;

struct SpawnInput {
    // Partícula padrão: na origem do emissor, parada, vida 1 s, branca, tamanho 0,05.
    particle: Particle,
    // Índice do nascimento neste frame (0..n); nos eventos, evento × n + filho.
    index: u32,
    // Semente distinta por partícula, frame e efeito (para `random*`).
    seed: u32,
    time: f32,
    dt: f32,
    // Posição do emissor (GlobalTransform) e o transform completo.
    origin: vec3<f32>,
    world_from_local: mat4x4<f32>,
    // Sub-emissor (`on_death_of`): a partícula do pai no instante da morte.
    from_event: bool,
    parent: Particle,
}

struct UpdateInput {
    // Índice da partícula (estável enquanto ela vive).
    index: u32,
    // Semente distinta por partícula e frame.
    seed: u32,
    time: f32,
    dt: f32,
    origin: vec3<f32>,
}

// Mistura duas sementes.
fn hash_seed(a: u32, b: u32) -> u32 {
    return pcg(a ^ pcg(b + 0x9e3779b9u));
}

// [0, 1).
fn random(seed: u32) -> f32 {
    return u32_to_unit(pcg(seed));
}

// Cada componente em [-1, 1].
fn random3(seed: u32) -> vec3<f32> {
    let h = pcg3d(vec3<u32>(seed, seed ^ 0x68e31da4u, seed + 0xb5297a4du));
    return vec3<f32>(f32(h.x >> 8u), f32(h.y >> 8u), f32(h.z >> 8u)) / 8388607.5 - 1.0;
}

// Direção uniforme na esfera unitária.
fn random_direction(seed: u32) -> vec3<f32> {
    let z = random(seed) * 2.0 - 1.0;
    let a = random(seed ^ 0x2545f491u) * 6.28318530718;
    let r = sqrt(max(1.0 - z * z, 0.0));
    return vec3<f32>(r * cos(a), r * sin(a), z);
}

// Ponto uniforme dentro da esfera unitária.
fn random_in_sphere(seed: u32) -> vec3<f32> {
    return random_direction(seed) * pow(random(seed ^ 0x7f4a7c15u), 1.0 / 3.0);
}

// Fração da vida já vivida, em [0, 1].
fn life01(p: Particle) -> f32 {
    return clamp(p.age / max(p.life, 1.0e-6), 0.0, 1.0);
}
