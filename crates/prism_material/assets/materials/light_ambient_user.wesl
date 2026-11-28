// Módulo do USUÁRIO de `AmbientUser` (tests/light_custom.rs; model = Custom): luz direta do
// StandardMaterial e um ambient() constante (`params.ambient`, já em unidades do Bevy, antes da
// exposição).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::standard;
import prism_generated::ambient_user;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = ambient_user::params.base_color.rgb;
    s.roughness = 0.6;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return standard(l, s);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return ambient_user::params.ambient.rgb;
}
