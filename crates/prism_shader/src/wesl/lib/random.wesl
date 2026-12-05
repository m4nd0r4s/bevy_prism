// bevy_prism::random — library v1 (docs/phase-3-design.md §5.2). Deterministic integer
// hashes (bit-identical on the CPU: prism_shader/tests/lib_random.rs) and sampling.
// References: Jarzynski & Olano, "Hash Functions for GPU Rendering" (JCGT 2020).

import bevy_prism::math::TAU;

/// PCG (RXS-M-XS 32) of a state.
/// @node(category = "Random", name = "PCG Hash", keywords = "hash, integer, random")
fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

/// PCG hash of two integers (Jarzynski and Olano 2020).
/// @node(category = "Random", name = "PCG Hash 2D", keywords = "hash, integer, random")
fn pcg2d(p: vec2<u32>) -> vec2<u32> {
    var v = p * 1664525u + 1013904223u;
    v.x += v.y * 1664525u;
    v.y += v.x * 1664525u;
    v = v ^ (v >> vec2<u32>(16u));
    v.x += v.y * 1664525u;
    v.y += v.x * 1664525u;
    v = v ^ (v >> vec2<u32>(16u));
    return v;
}

/// PCG hash of three integers (Jarzynski and Olano 2020).
/// @node(category = "Random", name = "PCG Hash 3D", keywords = "hash, integer, random")
fn pcg3d(p: vec3<u32>) -> vec3<u32> {
    var v = p * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

/// PCG hash of four integers (Jarzynski and Olano 2020).
/// @node(category = "Random", name = "PCG Hash 4D", keywords = "hash, integer, random")
fn pcg4d(p: vec4<u32>) -> vec4<u32> {
    var v = p * 1664525u + 1013904223u;
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    v = v ^ (v >> vec4<u32>(16u));
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    return v;
}

const XXH_PRIME32_2: u32 = 2246822519u;
const XXH_PRIME32_3: u32 = 3266489917u;
const XXH_PRIME32_4: u32 = 668265263u;
const XXH_PRIME32_5: u32 = 374761393u;

fn xxh_finalize(h: u32) -> u32 {
    var h32 = XXH_PRIME32_4 * ((h << 17u) | (h >> 15u));
    h32 = XXH_PRIME32_2 * (h32 ^ (h32 >> 15u));
    h32 = XXH_PRIME32_3 * (h32 ^ (h32 >> 13u));
    return h32 ^ (h32 >> 16u);
}

/// xxHash32 of one integer.
/// @node(category = "Random", name = "xxHash32", keywords = "hash, integer, random")
fn xxhash32(p: u32) -> u32 {
    return xxh_finalize(p + XXH_PRIME32_5);
}

/// xxHash32 of two integers.
/// @node(category = "Random", name = "xxHash32 2D", keywords = "hash, integer, random")
fn xxhash32_2(p: vec2<u32>) -> u32 {
    return xxh_finalize(p.y + XXH_PRIME32_5 + p.x * XXH_PRIME32_3);
}

/// u32 → [0, 1) with 24 bits.
/// @node(category = "Random", name = "Integer To Unit", keywords = "hash to float, 0-1")
fn u32_to_unit(v: u32) -> f32 {
    return f32(v >> 8u) * (1.0 / 16777216.0);
}

/// Hash of an integer in [0, 1).
/// @node(category = "Random", name = "Hash Integer", keywords = "random, noise")
fn hash_f32(v: u32) -> f32 {
    return u32_to_unit(pcg(v));
}

// Advances the state and returns a number in [0, 1).
fn rand_f32(seed: ptr<function, u32>) -> f32 {
    *seed = pcg(*seed);
    return u32_to_unit(*seed);
}

/// Hashes of f32 coordinates (by their bits): [0, 1).
/// @node(category = "Random", name = "Hash 2D To 1D", keywords = "random, white noise, noise")
fn hash21(p: vec2<f32>) -> f32 {
    return u32_to_unit(xxhash32_2(bitcast<vec2<u32>>(p)));
}

/// Hash of f32 coordinates (by their bits) to two numbers in [0, 1).
/// @node(category = "Random", name = "Hash 2D To 2D", keywords = "random, white noise, noise")
fn hash22(p: vec2<f32>) -> vec2<f32> {
    let h = pcg2d(bitcast<vec2<u32>>(p));
    return vec2<f32>(u32_to_unit(h.x), u32_to_unit(h.y));
}

/// Hash of f32 coordinates (by their bits) to three numbers in [0, 1).
/// @node(category = "Random", name = "Hash 3D To 3D", keywords = "random, white noise, noise")
fn hash33(p: vec3<f32>) -> vec3<f32> {
    let h = pcg3d(bitcast<vec3<u32>>(p));
    return vec3<f32>(u32_to_unit(h.x), u32_to_unit(h.y), u32_to_unit(h.z));
}

// Uniform direction on the unit sphere (surface).
fn rand_unit_sphere(seed: ptr<function, u32>) -> vec3<f32> {
    let z = rand_f32(seed) * 2.0 - 1.0;
    let a = rand_f32(seed) * TAU;
    let r = sqrt(max(0.0, 1.0 - z * z));
    return vec3<f32>(r * cos(a), r * sin(a), z);
}

// Uniform point in the unit disk.
fn rand_unit_disk(seed: ptr<function, u32>) -> vec2<f32> {
    let r = sqrt(rand_f32(seed));
    let a = rand_f32(seed) * TAU;
    return vec2<f32>(r * cos(a), r * sin(a));
}

// Cosine-distributed direction around `n` (normalized).
fn rand_cosine_hemisphere(n: vec3<f32>, seed: ptr<function, u32>) -> vec3<f32> {
    let d = rand_unit_disk(seed);
    let z = sqrt(max(0.0, 1.0 - dot(d, d)));
    // Orthonormal basis from Duff et al. 2017.
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    let t = vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    let bt = vec3<f32>(b, s + n.y * n.y * a, -n.y);
    return t * d.x + bt * d.y + n * z;
}
