// Módulo do USUÁRIO de `SceneWater` (tests/scene_material.rs, `scene_color_water`): água unlit
// que mostra a cena atrás dela (`bevy_prism::scene::color`) distorcida por ondas; sem a cor da
// cena (câmera sem `ScreenSpaceTransmission`), só o tom de fallback.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::scene;
import prism_generated::scene_water;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let p = in.world_position.xz;
    let offset = vec2<f32>(sin(p.y * 9.0), cos(p.x * 7.0)) * scene_water::params.distortion;
    let uv = scene::screen_uv(in.frag_coord) + offset;
    if scene::has_color() {
        s.base_color = scene::color(uv) * scene_water::params.tint.rgb;
    } else {
        s.base_color = scene_water::params.fallback.rgb;
    }
    return s;
}
