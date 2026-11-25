// Módulo do USUÁRIO de tests/surface_library.rs (`TriMat`): bevy_prism::uv num material.
// Padrão: triplanar_sample (projeção pelo mundo, ignora o UV da mesh).
// UV_MAPPED: o mesmo albedo pelo UV (controle). EXTRAS: triplanar_normal, parallax_occlusion e
// flipbook_blend (compilam e rodam no fragment).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, NORMAL_SPACE_WORLD};
import bevy_prism::uv::{triplanar_sample, triplanar_normal, parallax_occlusion, flipbook_blend};
import prism_generated::tri_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let p = in.world_position * tri_mat::params.scale;
    let tri = triplanar_sample(tri_mat::albedo, tri_mat::albedo_sampler, p, in.world_normal, 4.0).rgb;
    s.base_color = tri;
    @if(UV_MAPPED) {
        s.base_color = textureSample(tri_mat::albedo, tri_mat::albedo_sampler, in.uv * 4.0).rgb;
    }
    @if(EXTRAS) {
        let view_ts = normalize(vec3<f32>(in.view_dir.x, in.view_dir.z, max(abs(in.view_dir.y), 0.2)));
        let uv = parallax_occlusion(tri_mat::albedo, tri_mat::albedo_sampler, in.uv * 4.0, view_ts, 0.05, 8);
        s.base_color = flipbook_blend(tri_mat::albedo, tri_mat::albedo_sampler, uv, 2.5, 2u, 2u).rgb * 0.5 + tri * 0.5;
        s.normal = triplanar_normal(tri_mat::albedo, tri_mat::albedo_sampler, p, in.world_normal, 4.0);
        s.normal_space = NORMAL_SPACE_WORLD;
    }
    return s;
}
