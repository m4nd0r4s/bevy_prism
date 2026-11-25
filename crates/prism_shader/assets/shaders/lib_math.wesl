// Kernel de teste da bevy_prism::math (tests/lib_math.rs): 32 saídas por entrada.
import prism_generated::lib_math::{input, out};
import bevy_prism::math::{
    PI, TAU, HALF_PI, INV_PI, remap, remap01, saturate3, inverse_lerp, smootherstep, rotate2,
    rotate_x, rotate_y, rotate_z, rotation_y, quat_mul, quat_rotate, quat_from_axis_angle, look_at,
};

const K: u32 = 32u;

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
    let o = i * K;
    out[o] = remap(v.x, -1.0, 2.0, 3.0, 7.0);
    out[o + 1u] = remap01(v.x, -0.5, 0.5);
    put3(o + 2u, saturate3(v.xyz * 2.0));
    out[o + 5u] = inverse_lerp(-3.0, 4.0, v.y);
    out[o + 6u] = smootherstep(-1.0, 1.0, v.z);
    let r2 = rotate2(v.xy, v.w);
    out[o + 7u] = r2.x;
    out[o + 8u] = r2.y;
    put3(o + 9u, rotate_x(v.xyz, v.w));
    put3(o + 12u, rotate_y(v.xyz, v.w));
    put3(o + 15u, rotate_z(v.xyz, v.w));
    put3(o + 18u, rotation_y(v.w) * v.zyx);
    let q = quat_from_axis_angle(v.xyz + vec3<f32>(0.1, 0.2, 2.0), v.w);
    put3(o + 21u, quat_rotate(q, v.zxy));
    let qm = quat_mul(q, quat_from_axis_angle(vec3<f32>(0.0, 1.0, 0.0), v.x));
    out[o + 24u] = qm.x;
    out[o + 25u] = qm.y;
    out[o + 26u] = qm.z;
    out[o + 27u] = qm.w;
    put3(o + 28u, look_at(v.xyz + vec3<f32>(0.0, 0.0, 2.0), vec3<f32>(0.0, 1.0, 0.0)) * vec3<f32>(0.3, -0.5, 0.8));
    out[o + 31u] = PI + TAU + HALF_PI + INV_PI;
}
