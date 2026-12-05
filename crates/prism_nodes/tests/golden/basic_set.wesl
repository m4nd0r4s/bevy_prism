// Generated from materials/basic_set.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, VertexInput, VertexOut, default_vertex, local_to_world, local_to_world_normal};
import bevy_prism::color::{blend_overlay, oklab_mix};
import bevy_prism::math::{inverse3, inverse_transform_direction, inverse_transform_point, length_squared, posterize, project, remap, smootherstep, tangent_basis};
import bevy_prism::uv::{normal_blend_rnm, normal_strength, tiling_offset, unpack_normal};
import prism_generated::basic_set;

struct Varyings {
    varying_2: vec3<f32>,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    var o = default_vertex(in);
    let world_position = local_to_world(in, in.local_position);
    let world_normal = local_to_world_normal(in, in.local_normal);
    o.world_position = world_position;
    o.world_normal = world_normal;
    (*v).varying_2 = inverse_transform_point(in.world_from_local, world_position) + normalize(transpose(mat3x3<f32>(in.world_from_local[0].xyz, in.world_from_local[1].xyz, in.world_from_local[2].xyz)) * world_normal) + inverse_transform_direction(in.world_from_local, (in.world_from_local * vec4<f32>(in.local_normal, 0.0)).xyz) + (in.world_from_local * vec4<f32>(in.local_position, 1.0)).xyz;
    return o;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    let mul = in.uv * basic_set::params.scale;
    let sample = textureSample(basic_set::albedo, basic_set::albedo_sampler, mul);
    let swizzle = sample.rgb;
    let blend_overlay_2 = blend_overlay(basic_set::params.tint.rgb, swizzle);
    let sin_time = sin(in.time);
    let remap_2 = remap(sin_time, -1.0, 1.0, 0.0, 1.0);
    let smootherstep_2 = smootherstep(0.0, 1.0, remap_2);
    let time = in.time;
    let fract_2 = fract(time);
    let posterize_2 = posterize(fract_2, 5.0);
    let one_minus = 1.0 - basic_set::params.amount;
    let fma_2 = fma(basic_set::params.amount, 2.0, one_minus);
    let add = basic_set::params.scale + 1.0;
    let length_squared_2 = length_squared(in.world_normal);
    let view_dir = in.view_dir;
    let tangent_basis_2 = tangent_basis(in.world_normal, in.world_tangent);
    let transpose_2 = transpose(tangent_basis_2);
    let project_2 = project(in.world_normal, view_dir);
    let face_forward = faceForward(in.world_normal, view_dir, in.world_normal);
    let cmp_lt = in.world_normal < vec3<f32>(0.0, 0.0, 0.0);
    let cmp_lt_2 = fract_2 < 0.5;
    let cmp_gt = sin_time > 0.0;
    let trunc_2 = trunc(mul);
    let tiling_offset_2 = tiling_offset(in.uv, vec2<f32>(2.0, 2.0), vec2<f32>(0.0, 0.0));
    let unpack_normal_2 = unpack_normal(swizzle);
    let normal_blend_rnm_2 = normal_blend_rnm(unpack_normal_2, vec3<f32>(0.0, 0.0, 1.0));
    let inverse3_2 = inverse3(tangent_basis_2);
    s.base_color = oklab_mix(blend_overlay_2, basic_set::params.tint.rgb, smootherstep_2);
    s.roughness = posterize_2 + fma_2 + one_minus + 1.0 / add + remap_2 + smootherstep_2 + inverseSqrt(add) + exp2(basic_set::params.amount) + log2(add) + degrees(atan(sin_time)) + tanh(sin_time) + length_squared_2 + pow(1.0 - saturate(dot(in.world_normal, view_dir)), 3.0) + determinant(tangent_basis_2 * transpose_2) + determinant(mat3x3<f32>(project_2, face_forward, in.world_normal)) + f32(bitcast<u32>(fract_2)) + select(0.2, 0.8, (any(cmp_lt) && !(cmp_lt_2 || cmp_gt)) || (cmp_lt_2 && cmp_gt)) + select(0.0, 1.0, all(cmp_lt)) + 3.1415927 + 6.2831855 + 1.618034 + 2.7182817 + fwidth(remap_2) + dot(trunc_2, trunc_2) + dot(tiling_offset_2, tiling_offset_2) + sin_time + time;
    s.normal = normal_strength(normal_blend_rnm_2, basic_set::params.amount);
    s.emissive = project_2 + face_forward + transpose_2 * in.world_normal + vec3<f32>(mul, time).zyx + tangent_basis(in.world_normal, in.world_tangent) * normalize(transpose(tangent_basis(in.world_normal, in.world_tangent)) * project_2) + blend_overlay_2 + unpack_normal_2 + inverse3_2[2] + v.varying_2;
    s.custom = vec4<f32>(sin_time, time, fma_2, 1.0);
    return s;
}
