// Kernel do golden de ruído (tests/lib_noise.rs): uma imagem 128×128 em quatro quadrantes
// (fbm3, simplex2, worley2 F1, ridged2), valor em [0, 1] por pixel.
import prism_generated::lib_noise_image::pixels;
import bevy_prism::noise::{fbm3, simplex2, worley2, ridged2};

const SIZE: u32 = 128u;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= SIZE * SIZE {
        return;
    }
    let x = i % SIZE;
    let y = i / SIZE;
    let q = vec2<u32>(x / 64u, y / 64u);
    let p = vec2<f32>(f32(x % 64u), f32(y % 64u)) / 64.0 * 6.0;
    var v = 0.0;
    if q.x == 0u && q.y == 0u {
        v = fbm3(vec3<f32>(p, 0.5), 5, 2.0, 0.5) * 0.5 + 0.5;
    } else if q.x == 1u && q.y == 0u {
        v = simplex2(p) * 0.5 + 0.5;
    } else if q.x == 0u && q.y == 1u {
        v = worley2(p).x;
    } else {
        v = ridged2(p, 5, 2.0, 0.5);
    }
    pixels[i] = saturate(v);
}
