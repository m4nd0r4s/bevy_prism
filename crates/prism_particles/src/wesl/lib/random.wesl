// bevy_prism::particles::random — deterministic randomness for spawn() and update(): everything
// is a pure function of a `seed` (SpawnInput.seed / UpdateInput.seed differ per particle, frame
// and pool), so the same seed and the same dt sequence give the same particles. Derive more
// numbers from one seed by xor-ing a constant: `random(in.seed ^ 0x51u)`.
import bevy_prism::random::{pcg, pcg2d, pcg3d, pcg4d, u32_to_unit};

// Mixes two seeds.
fn hash_seed(a: u32, b: u32) -> u32 {
    return pcg(a ^ pcg(b + 0x9e3779b9u));
}

// [0, 1).
fn random(seed: u32) -> f32 {
    return u32_to_unit(pcg(seed));
}

// [lo, hi).
fn random_range(seed: u32, lo: f32, hi: f32) -> f32 {
    return mix(lo, hi, random(seed));
}

// u32 → [-1, 1] (24 bits).
fn signed_unit(v: u32) -> f32 {
    return f32(v >> 8u) / 8388607.5 - 1.0;
}

// Each component in [-1, 1].
fn random2(seed: u32) -> vec2<f32> {
    let h = pcg2d(vec2<u32>(seed, seed ^ 0x68e31da4u));
    return vec2<f32>(signed_unit(h.x), signed_unit(h.y));
}

// Each component in [-1, 1].
fn random3(seed: u32) -> vec3<f32> {
    let h = pcg3d(vec3<u32>(seed, seed ^ 0x68e31da4u, seed + 0xb5297a4du));
    return vec3<f32>(signed_unit(h.x), signed_unit(h.y), signed_unit(h.z));
}

// Each component in [-1, 1].
fn random4(seed: u32) -> vec4<f32> {
    let h = pcg4d(vec4<u32>(seed, seed ^ 0x68e31da4u, seed + 0xb5297a4du, seed ^ 0x1b873593u));
    return vec4<f32>(signed_unit(h.x), signed_unit(h.y), signed_unit(h.z), signed_unit(h.w));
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

// Uniform point inside the unit disc, in the XZ plane (y = 0).
fn random_in_disc(seed: u32) -> vec3<f32> {
    let r = sqrt(random(seed));
    let a = random(seed ^ 0x2545f491u) * 6.28318530718;
    return vec3<f32>(r * cos(a), 0.0, r * sin(a));
}
