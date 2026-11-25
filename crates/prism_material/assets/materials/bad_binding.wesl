// Módulo do USUÁRIO com um binding escrito à mão errado (tests/surface_validation.rs,
// prism-aov.27): o material declara `tint: Vec4` no uniform `params` e `albedo` 2D, mas este
// shader declara `albedo` como textura 3D e lê um campo que o módulo gerado não tem.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::bad_binding;

@group(3) @binding(1) var albedo: texture_3d<f32>;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = bad_binding::params.tint.rgb * bad_binding::roughnes;
    return s;
}
