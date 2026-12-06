// Test kernel for the functions the shader graph's basic set added (tests/lib_basic_set.rs):
// bevy_prism::math (posterize, length_squared, project, inverse3, rotate_axis,
// inverse_transform_*), bevy_prism::color (oklab_mix, blend_*) and bevy_prism::uv
// (tiling_offset, the normal helpers). 87 outputs per input.
import prism_generated::lib_basic_set::{input, out};
import bevy_prism::math::{
    posterize, length_squared, length_squared2, length_squared4, project, project2, project4,
    inverse3, rotate_axis, rotation_y, inverse_transform_point,
    inverse_transform_direction, tangent_basis,
};
import bevy_prism::color::{
    oklab_mix, blend_multiply, blend_screen, blend_overlay, blend_soft_light, blend_add,
    blend_subtract, blend_difference, blend_darken, blend_lighten,
};
import bevy_prism::uv::{
    tiling_offset, unpack_normal, normal_strength, normal_blend_rnm, normal_blend_whiteout,
    normal_from_gradient,
};

const K: u32 = 87u;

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

    out[o] = posterize(v.x * 0.5 + 0.5, 4.0);
    out[o + 1u] = length_squared(v.xyz);
    put3(o + 2u, project(v.xyz, vec3<f32>(0.3, -0.5, 0.8)));
    let m3 = mat3x3<f32>(
        vec3<f32>(1.0 + 0.3 * v.x, 0.2 * v.y, -0.1 * v.z),
        vec3<f32>(0.1 * v.w, 1.0 - 0.3 * v.y, 0.2 * v.z),
        vec3<f32>(-0.2 * v.z, 0.1 * v.x, 1.0 + 0.2 * v.w * 0.3),
    );
    let inv = inverse3(m3);
    put3(o + 5u, inv[0]);
    put3(o + 8u, inv[1]);
    put3(o + 11u, inv[2]);
    put3(o + 14u, rotate_axis(v.xyz, vec3<f32>(0.2, 1.0, -0.4), v.w));
    let r = rotation_y(v.w);
    let m4 = mat4x4<f32>(
        vec4<f32>(r[0] * 1.5, 0.0),
        vec4<f32>(r[1] * 0.5, 0.0),
        vec4<f32>(r[2] * 2.0, 0.0),
        vec4<f32>(0.3, -0.2, 0.7, 1.0),
    );
    put3(o + 17u, inverse_transform_point(m4, v.zxy));
    put3(o + 20u, inverse_transform_direction(m4, v.yzx));

    let c = fract(v.xyz * 0.5 + vec3<f32>(0.37));
    let d = fract(vec3<f32>(v.w, v.y, v.x) * 0.31 + vec3<f32>(0.6));
    put3(o + 23u, blend_multiply(c, d));
    put3(o + 26u, blend_screen(c, d));
    put3(o + 29u, blend_overlay(c, d));
    put3(o + 32u, blend_soft_light(c, d));
    put3(o + 35u, blend_add(c, d));
    put3(o + 38u, blend_subtract(c, d));
    put3(o + 41u, blend_difference(c, d));
    put3(o + 44u, blend_darken(c, d));
    put3(o + 47u, blend_lighten(c, d));
    put3(o + 50u, oklab_mix(c, d, 0.3));

    let t = tiling_offset(v.xy, vec2<f32>(2.0, 3.0), vec2<f32>(0.25, -0.5));
    out[o + 53u] = t.x;
    out[o + 54u] = t.y;
    put3(o + 55u, unpack_normal(c));
    let n0 = normalize(vec3<f32>(v.x * 0.6, v.y * 0.6, 1.0));
    let n1 = normalize(vec3<f32>(v.z * 0.5, v.y * 0.5, 1.0));
    put3(o + 58u, normal_strength(n0, 0.5));
    put3(o + 61u, normal_blend_rnm(n0, n1));
    put3(o + 64u, normal_blend_whiteout(n0, n1));
    put3(o + 67u, normal_from_gradient(
        vec3<f32>(0.01 + 0.002 * v.x, 0.001 * v.y, 0.0),
        vec3<f32>(0.0, 0.01 + 0.002 * v.z, 0.001 * v.x),
        v.y * 0.01,
        v.z * 0.01,
        vec3<f32>(0.0, 0.0, 1.0),
        1.0,
    ));

    // A skewed tangent (not perpendicular to the normal) and a handedness of either sign.
    let tn = normalize(vec3<f32>(v.y, 0.4, v.x * 0.5 + 1.2));
    let tb = tangent_basis(tn, vec4<f32>(v.z + 0.7, v.x, 0.3, select(-1.0, 1.0, v.w > 0.0)));
    put3(o + 70u, tb[0]);
    put3(o + 73u, tb[1]);
    put3(o + 76u, tb[2]);
    // The widths WGSL cannot overload (prism-c9z.42).
    let b2 = vec2<f32>(0.3, -0.5);
    let b4 = vec4<f32>(0.3, -0.5, 0.8, -0.2);
    out[o + 79u] = length_squared2(v.xy);
    out[o + 80u] = length_squared4(v);
    let p2 = project2(v.xy, b2);
    out[o + 81u] = p2.x;
    out[o + 82u] = p2.y;
    let p4 = project4(v, b4);
    out[o + 83u] = p4.x;
    out[o + 84u] = p4.y;
    out[o + 85u] = p4.z;
    out[o + 86u] = p4.w;
}
