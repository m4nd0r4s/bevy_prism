// Módulo do usuário de `Pebble` (um param só): o layout "pequeno" do spike P4a.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::pebble;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = pebble::params.tint.rgb;
    s.metallic = 0.2;
    s.roughness = 0.35;
    return s;
}
