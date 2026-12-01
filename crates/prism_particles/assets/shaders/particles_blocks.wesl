// Test kernel for the block library `bevy_prism::particles::*` (tests/blocks.rs): 128 f32 per
// input, in the order the test's CPU reference writes them. The seed is derived from the index.
import prism_generated::particles_blocks::{input, out};
import bevy_prism::particles::random::{
    hash_seed, random, random_range, random2, random3, random4, random_direction, random_in_sphere,
    random_in_disc,
};
import bevy_prism::particles::math::{
    remap, remap_clamped, smooth_damp, smooth_damp3, hsv_to_rgb, rotate_around_axis,
};
import bevy_prism::particles::shape::{
    point, sphere, hemisphere, cone, box_volume, box_surface, circle, disc, torus, line,
    ShapeSample,
};
import bevy_prism::particles::forces::{
    gravity, drag, linear_drag, vortex, attractor, turbulence, curl_noise,
};
import bevy_prism::particles::over_life::{
    fade_in_out, scale_in_out, flipbook_frame, flipbook_frame_over_life,
};
import bevy_prism::particles::orient::{spin, face_velocity, align_to_axis, face_velocity_quat};

const K: u32 = 128u;

fn put1(o: u32, v: f32) {
    out[o] = v;
}

fn put3(o: u32, v: vec3<f32>) {
    out[o] = v.x;
    out[o + 1u] = v.y;
    out[o + 2u] = v.z;
}

fn put4(o: u32, v: vec4<f32>) {
    put3(o, v.xyz);
    out[o + 3u] = v.w;
}

fn put_shape(o: u32, s: ShapeSample) {
    put3(o, s.position);
    put3(o + 3u, s.direction);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&input) {
        return;
    }
    let p = input[i];
    let o = i * K;
    let s = i * 2654435761u + 12345u;
    put1(o, random(s));
    put1(o + 1u, random_range(s, -2.0, 6.0));
    let r2 = random2(s);
    out[o + 2u] = r2.x;
    out[o + 3u] = r2.y;
    put3(o + 4u, random3(s));
    put4(o + 7u, random4(s));
    put3(o + 11u, random_direction(s));
    put3(o + 14u, random_in_sphere(s));
    put3(o + 17u, random_in_disc(s));
    put1(o + 20u, f32(hash_seed(s, 7u) >> 8u));
    put1(o + 21u, remap(p.x, -8.0, 8.0, 0.0, 1.0));
    put1(o + 22u, remap_clamped(p.x * 2.0, -8.0, 8.0, 0.0, 1.0));
    put1(o + 23u, smooth_damp(p.x, p.y, 3.0, 0.05));
    put3(o + 24u, smooth_damp3(p.xyz, p.zxy, 3.0, 0.05));
    put3(o + 27u, hsv_to_rgb(vec3<f32>(fract(p.x * 0.1), 0.7, 0.9)));
    put3(o + 30u, rotate_around_axis(p.xyz, normalize(vec3<f32>(1.0, 2.0, 3.0)), 0.7));
    put3(o + 33u, point(s).direction);
    put_shape(o + 36u, sphere(s, 2.0, 0.5));
    put_shape(o + 42u, hemisphere(s, 2.0, 1.0));
    put_shape(o + 48u, cone(s, 25.0, 0.5));
    put_shape(o + 54u, box_volume(s, vec3<f32>(1.0, 2.0, 3.0)));
    put_shape(o + 60u, box_surface(s, vec3<f32>(1.0, 2.0, 3.0)));
    put_shape(o + 66u, circle(s, 1.5));
    put_shape(o + 72u, disc(s, 1.5));
    put_shape(o + 78u, torus(s, 2.0, 0.5));
    put_shape(o + 84u, line(s, vec3<f32>(0.0), vec3<f32>(1.0, 2.0, 3.0)));
    put3(o + 90u, gravity(p.xyz, vec3<f32>(0.0, -9.8, 0.0), 0.016));
    put3(o + 93u, drag(p.xyz, 0.8, 0.016));
    put3(o + 96u, linear_drag(p.xyz, 0.8, 0.016));
    put3(o + 99u, vortex(p.xyz, vec3<f32>(0.5, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), 3.0, 2.0));
    put3(o + 102u, attractor(p.xyz, vec3<f32>(1.0, 2.0, 3.0), 5.0, 0.3));
    put3(o + 105u, turbulence(p.xyz, p.w, 0.7, 2.0));
    put3(o + 108u, curl_noise(p.xyz * 0.5, p.w));
    let t = fract(p.x * 0.37);
    put1(o + 111u, fade_in_out(t, 0.2, 0.3));
    put1(o + 112u, scale_in_out(t, 0.2, 0.3));
    put1(o + 113u, f32(flipbook_frame(abs(p.y), 12.0, 16u)));
    put1(o + 114u, f32(flipbook_frame_over_life(fract(p.z * 0.31), 16u)));
    put1(o + 115u, spin(p.x, 2.0, 0.1));
    put1(o + 116u, face_velocity(p.xyz, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0)));
    put4(o + 117u, align_to_axis(p.xyz));
    put4(o + 121u, face_velocity_quat(p.xyz, 0.9));
    put3(o + 125u, vec3<f32>(0.0));
}
