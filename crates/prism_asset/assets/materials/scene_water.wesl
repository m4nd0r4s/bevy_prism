// Copy (for prism_asset/tests/dynamic_model.rs) of the USER module of `SceneWater` (tests/scene_material.rs, `scene_color_water`): unlit water
// that shows the scene behind it (`bevy_prism::scene::color`) distorted by waves; without the scene
// color (camera without `ScreenSpaceTransmission`), only the fallback tint.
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
