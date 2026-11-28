// Módulo do USUÁRIO de `DbgMat` (tests/debug_inspector.rs): valores conhecidos no Surface e
// três `debug::watch_*` no pixel escolhido. `mode = 1` planta NaN no quadrante x < 0, y > 0 do
// UV (detector de NaN/Inf).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::debug;
import prism_generated::dbg_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = dbg_mat::params.tint.rgb;
    s.metallic = dbg_mat::params.metallic;
    s.roughness = dbg_mat::params.roughness;
    s.emissive = dbg_mat::params.emissive.rgb;
    s.normal = dbg_mat::params.normal_ts;
    s.custom = vec4<f32>(f32(in.instance_index), 0.0, 0.0, 0.0);
    if dbg_mat::params.mode == 1u && in.uv.x < 0.5 && in.uv.y < 0.5 {
        // sqrt de negativo: NaN só neste quadrante.
        s.roughness = sqrt(dbg_mat::params.roughness - 2.0);
    }
    if debug::is_selected() {
        debug::watch_vec3(0u, in.world_normal);
        debug::watch_f32(1u, s.roughness * 2.0);
        debug::watch_u32(2u, 7u);
        debug::watch_i32(3u, -3);
    }
    return s;
}
