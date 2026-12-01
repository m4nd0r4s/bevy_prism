// Test kernel for bevy_prism::random (tests/lib_random.rs): 32 u32 per input (floats
// as bits).
import prism_generated::lib_random::{input, out};
import bevy_prism::random::{
    pcg, pcg2d, pcg3d, pcg4d, xxhash32, xxhash32_2, hash_f32, rand_f32, hash21, hash22, hash33,
    rand_unit_sphere, rand_unit_disk, rand_cosine_hemisphere,
};

const K: u32 = 32u;

fn putf(o: u32, v: f32) {
    out[o] = bitcast<u32>(v);
}

fn put3f(o: u32, v: vec3<f32>) {
    putf(o, v.x);
    putf(o + 1u, v.y);
    putf(o + 2u, v.z);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&input) {
        return;
    }
    let p = input[i];
    let o = i * K;
    out[o] = pcg(i);
    let h2 = pcg2d(vec2<u32>(i, i * 7u + 3u));
    out[o + 1u] = h2.x;
    out[o + 2u] = h2.y;
    let h3 = pcg3d(vec3<u32>(i, i ^ 0x5bd1e995u, i * 31u));
    out[o + 3u] = h3.x;
    out[o + 4u] = h3.y;
    out[o + 5u] = h3.z;
    out[o + 6u] = xxhash32(i);
    out[o + 7u] = xxhash32_2(vec2<u32>(i, 0xdeadbeefu));
    putf(o + 8u, hash_f32(i));
    var seed = i;
    putf(o + 9u, rand_f32(&seed));
    putf(o + 10u, rand_f32(&seed));
    out[o + 11u] = seed;
    putf(o + 12u, hash21(p.xy));
    let f2 = hash22(p.zw);
    putf(o + 13u, f2.x);
    putf(o + 14u, f2.y);
    put3f(o + 15u, hash33(p.xyz));
    // Sampling (trigonometry: compared with a tolerance).
    var s = i * 9781u + 1u;
    put3f(o + 18u, rand_unit_sphere(&s));
    let d = rand_unit_disk(&s);
    putf(o + 21u, d.x);
    putf(o + 22u, d.y);
    put3f(o + 23u, rand_cosine_hemisphere(normalize(p.xyz + vec3<f32>(0.0, 0.0, 0.5)), &s));
    out[o + 26u] = s;
    let h4 = pcg4d(vec4<u32>(i, i ^ 0x9e3779b9u, i * 17u + 5u, i * 131u));
    out[o + 27u] = h4.x;
    out[o + 28u] = h4.y;
    out[o + 29u] = h4.z;
    out[o + 30u] = h4.w;
    out[o + 31u] = 0u;
}
