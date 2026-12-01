// Test kernel for bevy_prism::noise (tests/lib_noise.rs): 24 outputs per input.
import prism_generated::lib_noise::{input, out};
import bevy_prism::noise::{
    value2, value3, perlin2, perlin3, simplex2, simplex3, worley2, worley3, fbm2, fbm3, ridged2,
    ridged3, curl2, curl3, domain_warp2, perlin4, simplex4,
};

const K: u32 = 24u;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&input) {
        return;
    }
    let v = input[i];
    let o = i * K;
    out[o] = value2(v.xy);
    out[o + 1u] = value3(v.xyz);
    out[o + 2u] = perlin2(v.xy);
    out[o + 3u] = perlin3(v.xyz);
    out[o + 4u] = simplex2(v.xy);
    out[o + 5u] = simplex3(v.xyz);
    let w2 = worley2(v.xy);
    out[o + 6u] = w2.x;
    out[o + 7u] = w2.y;
    let w3 = worley3(v.xyz);
    out[o + 8u] = w3.x;
    out[o + 9u] = w3.y;
    out[o + 10u] = fbm2(v.xy, 5, 2.0, 0.5);
    out[o + 11u] = fbm3(v.xyz, 4, 2.0, 0.5);
    out[o + 12u] = ridged2(v.xy, 5, 2.0, 0.5);
    out[o + 13u] = ridged3(v.xyz, 4, 2.0, 0.5);
    let c2 = curl2(v.xy);
    out[o + 14u] = c2.x;
    out[o + 15u] = c2.y;
    let c3 = curl3(v.xyz);
    out[o + 16u] = c3.x;
    out[o + 17u] = c3.y;
    out[o + 18u] = c3.z;
    let dw = domain_warp2(v.xy, 0.7);
    out[o + 19u] = dw.x;
    out[o + 20u] = dw.y;
    out[o + 21u] = perlin4(v);
    out[o + 22u] = simplex4(v);
    out[o + 23u] = 0.0;
}
