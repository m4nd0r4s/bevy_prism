// bevy_prism::vfx — the v1 contract, kept for one release (docs/vfx-particles-proposal.md §5):
// the `Particle` / `SpawnInput` / `UpdateInput` / `life01` above come from the generated module
// of the standard layout; these are the v1 helpers, now wrappers over `bevy_prism::particles`.
// Mixes two seeds.
fn hash_seed(a: u32, b: u32) -> u32 {
    return lib_hash_seed(a, b);
}

// [0, 1).
fn random(seed: u32) -> f32 {
    return lib_random(seed);
}

// Each component in [-1, 1].
fn random3(seed: u32) -> vec3<f32> {
    return lib_random3(seed);
}

// Uniform direction on the unit sphere.
fn random_direction(seed: u32) -> vec3<f32> {
    return lib_random_direction(seed);
}

// Uniform point inside the unit sphere.
fn random_in_sphere(seed: u32) -> vec3<f32> {
    return lib_random_in_sphere(seed);
}
