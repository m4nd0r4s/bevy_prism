// Kernel de teste da bevy_prism::{sdf, uv} (tests/lib_sdf_uv.rs): 36 saídas por entrada.
// As funções do uv que amostram textura são testadas num material (prism_material,
// tests/surface_library.rs).
import prism_generated::lib_sdf_uv::{input, out};
import bevy_prism::sdf::{
    sd_circle, sd_box2, sd_round_box2, sd_segment, sd_sphere, sd_box, sd_round_box, sd_capsule,
    sd_torus, sd_cylinder, sd_plane, op_union, op_subtract, op_intersect, op_smooth_union,
    op_smooth_subtract, op_smooth_intersect, op_round, op_onion, sdf_normal_from_samples,
};
import bevy_prism::uv::{triplanar_weights, parallax_offset, flipbook_uv, polar, rotate_uv, tile_uv};

const K: u32 = 36u;

fn put2(o: u32, v: vec2<f32>) {
    out[o] = v.x;
    out[o + 1u] = v.y;
}

fn put3(o: u32, v: vec3<f32>) {
    out[o] = v.x;
    out[o + 1u] = v.y;
    out[o + 2u] = v.z;
}

fn box_scene(p: vec3<f32>) -> f32 {
    return sd_box(p, vec3<f32>(0.5, 0.8, 0.3));
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&input) {
        return;
    }
    let v = input[i];
    let p = v.xyz;
    let o = i * K;
    out[o] = sd_circle(p.xy, 0.8);
    out[o + 1u] = sd_box2(p.xy, vec2<f32>(0.6, 0.9));
    out[o + 2u] = sd_round_box2(p.xy, vec2<f32>(0.6, 0.9), 0.2);
    out[o + 3u] = sd_segment(p.xy, vec2<f32>(-0.5, 0.2), vec2<f32>(0.7, -0.4));
    let a = sd_sphere(p, 0.9);
    let b = sd_box(p, vec3<f32>(0.5, 0.8, 0.3));
    out[o + 4u] = a;
    out[o + 5u] = b;
    out[o + 6u] = sd_round_box(p, vec3<f32>(0.5, 0.8, 0.3), 0.1);
    out[o + 7u] = sd_capsule(p, vec3<f32>(-0.5, 0.0, 0.0), vec3<f32>(0.5, 0.4, 0.0), 0.3);
    out[o + 8u] = sd_torus(p, vec2<f32>(0.8, 0.25));
    out[o + 9u] = sd_cylinder(p, 0.7, 0.4);
    out[o + 10u] = sd_plane(p, normalize(vec3<f32>(1.0, 2.0, 0.5)), 0.3);
    out[o + 11u] = op_union(a, b);
    out[o + 12u] = op_subtract(a, b);
    out[o + 13u] = op_intersect(a, b);
    out[o + 14u] = op_smooth_union(a, b, 0.3);
    out[o + 15u] = op_smooth_subtract(a, b, 0.3);
    out[o + 16u] = op_smooth_intersect(a, b, 0.3);
    out[o + 17u] = op_round(b, 0.1);
    out[o + 18u] = op_onion(a, 0.05);
    let e = 0.01;
    put3(o + 19u, sdf_normal_from_samples(
        box_scene(p + vec3<f32>(e, 0.0, 0.0)), box_scene(p - vec3<f32>(e, 0.0, 0.0)),
        box_scene(p + vec3<f32>(0.0, e, 0.0)), box_scene(p - vec3<f32>(0.0, e, 0.0)),
        box_scene(p + vec3<f32>(0.0, 0.0, e)), box_scene(p - vec3<f32>(0.0, 0.0, e)), e));
    let uv = v.xy * 0.25 + vec2<f32>(0.5);
    put3(o + 22u, triplanar_weights(normalize(p), 4.0));
    put2(o + 25u, parallax_offset(uv, normalize(vec3<f32>(v.x, v.y, 1.5)), 0.3, 0.1));
    put2(o + 27u, flipbook_uv(uv, v.w * 2.0, 4u, 3u));
    put2(o + 29u, polar(uv, vec2<f32>(0.5)));
    put2(o + 31u, rotate_uv(uv, vec2<f32>(0.5), v.w));
    put2(o + 33u, tile_uv(uv, vec2<f32>(3.0, 2.0)));
    out[o + 35u] = 0.0;
}
