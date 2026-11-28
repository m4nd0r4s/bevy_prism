// bevy_prism::vfx — contract of prism_vfx effect modules (docs/phase-5-design.md §5.2).
// Registered by PrismVfxPlugin. An effect module (the `shader` of `#[vfx(..)]`) defines:
//
//   fn spawn(in: SpawnInput) -> Particle            // a new particle (starting from in.particle)
//   fn update(in: UpdateInput, p: Particle) -> Particle  // one step of a live particle
//
// After `update`, prism_vfx integrates the position (`pos += vel * dt`), ages it (`age += dt`)
// and kills the particle when `age >= life` (or `life <= 0`). The `#[param]` parameters are in
// `prism_generated::<effect>::params`.
import bevy_prism::vfx::types;
import bevy_prism::random::{pcg, pcg3d, u32_to_unit};

alias Particle = types::Particle;

struct SpawnInput {
    // Default particle: at the emitter origin, at rest, 1 s lifetime, white, size 0.05.
    particle: Particle,
    // Spawn index in this frame (0..n); for events, event × n + child.
    index: u32,
    // Seed distinct per particle, frame and effect (for `random*`).
    seed: u32,
    time: f32,
    dt: f32,
    // Emitter position (GlobalTransform) and the full transform.
    origin: vec3<f32>,
    world_from_local: mat4x4<f32>,
    // Sub-emitter (`on_death_of`): the parent particle at the moment of death.
    from_event: bool,
    parent: Particle,
}

struct UpdateInput {
    // Particle index (stable while it lives).
    index: u32,
    // Seed distinct per particle and frame.
    seed: u32,
    time: f32,
    dt: f32,
    origin: vec3<f32>,
}

// Mixes two seeds.
fn hash_seed(a: u32, b: u32) -> u32 {
    return pcg(a ^ pcg(b + 0x9e3779b9u));
}

// [0, 1).
fn random(seed: u32) -> f32 {
    return u32_to_unit(pcg(seed));
}

// Each component in [-1, 1].
fn random3(seed: u32) -> vec3<f32> {
    let h = pcg3d(vec3<u32>(seed, seed ^ 0x68e31da4u, seed + 0xb5297a4du));
    return vec3<f32>(f32(h.x >> 8u), f32(h.y >> 8u), f32(h.z >> 8u)) / 8388607.5 - 1.0;
}

// Uniform direction on the unit sphere.
fn random_direction(seed: u32) -> vec3<f32> {
    let z = random(seed) * 2.0 - 1.0;
    let a = random(seed ^ 0x2545f491u) * 6.28318530718;
    let r = sqrt(max(1.0 - z * z, 0.0));
    return vec3<f32>(r * cos(a), r * sin(a), z);
}

// Uniform point inside the unit sphere.
fn random_in_sphere(seed: u32) -> vec3<f32> {
    return random_direction(seed) * pow(random(seed ^ 0x7f4a7c15u), 1.0 / 3.0);
}

// Fraction of the lifetime already lived, in [0, 1].
fn life01(p: Particle) -> f32 {
    return clamp(p.age / max(p.life, 1.0e-6), 0.0, 1.0);
}
