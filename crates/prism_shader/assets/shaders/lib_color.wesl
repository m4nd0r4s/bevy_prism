// Kernel de teste da bevy_prism::color (tests/lib_color.rs): 28 saídas por entrada.
import prism_generated::lib_color::{input, out};
import bevy_prism::color::{
    srgb_to_linear, linear_to_srgb, linear_to_oklab, oklab_to_linear, oklab_to_oklch,
    oklch_to_oklab, rgb_to_hsv, hsv_to_rgb, luminance, blackbody,
};

const K: u32 = 28u;

fn put3(o: u32, v: vec3<f32>) {
    out[o] = v.x;
    out[o + 1u] = v.y;
    out[o + 2u] = v.z;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&input) {
        return;
    }
    let v = input[i];
    let c = v.xyz;
    let o = i * K;
    put3(o, srgb_to_linear(c));
    put3(o + 3u, linear_to_srgb(c));
    let lab = linear_to_oklab(c);
    put3(o + 6u, lab);
    put3(o + 9u, oklab_to_linear(lab));
    let lch = oklab_to_oklch(lab);
    put3(o + 12u, lch);
    put3(o + 15u, oklch_to_oklab(lch));
    put3(o + 18u, rgb_to_hsv(c));
    put3(o + 21u, hsv_to_rgb(c));
    out[o + 24u] = luminance(c);
    put3(o + 25u, blackbody(1000.0 + v.w * 39000.0));
}
