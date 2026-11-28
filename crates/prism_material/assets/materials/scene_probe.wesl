// Módulo do USUÁRIO da sonda do `bevy_prism::scene` (tests/scene_material.rs): no centro de cada
// célula `grid`×`grid` da tela, grava o que o `scene` devolve (4 vec4 por célula). Material
// transparente (alpha 0), sem prepass e sem sombra.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::scene;
import prism_generated::scene_probe::{params, probes};

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = vec3<f32>(0.0);
    s.alpha = 0.0;
    let p = vec2<u32>(in.frag_coord.xy);
    let g = params.grid;
    if (p.x % g) == g / 2u && (p.y % g) == g / 2u {
        let k = ((p.y / g) * params.cells + p.x / g) * 4u;
        let f = in.frag_coord;
        var flags = 0.0;
        if scene::has_depth() { flags += 1.0; }
        if scene::has_normal() { flags += 2.0; }
        if scene::has_motion() { flags += 4.0; }
        if scene::has_color() { flags += 8.0; }
        probes[k] = vec4<f32>(scene::depth_linear(f), scene::world_position(f));
        probes[k + 1u] = vec4<f32>(scene::normal(f), flags);
        probes[k + 2u] = vec4<f32>(scene::motion(f), scene::screen_uv(f));
        probes[k + 3u] = vec4<f32>(scene::fragment_depth_linear(f), scene::depth_raw(f), 0.0, 1.0);
    }
    return s;
}
