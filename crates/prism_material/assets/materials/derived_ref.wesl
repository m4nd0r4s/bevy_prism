// Módulo do USUÁRIO do material DERIVADO (tests/surface_derive.rs, `DerivedRef`): o mesmo
// surface() do ref_surface.wesl (material escrito à mão), sobre prism_generated::derived_ref,
// gerado por #[derive(SurfaceMaterial)]. Sem vertex(): templates sem hook.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::derived_ref;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = derived_ref::params.base_color.rgb;
    s.alpha = derived_ref::params.base_color.a;
    s.metallic = derived_ref::params.metallic;
    s.roughness = derived_ref::params.roughness;
    s.reflectance = derived_ref::params.reflectance;
    s.emissive = derived_ref::params.emissive.rgb;
    // mode 1: máscara de alpha em xadrez 8×8 no UV (= a textura `checker` nearest do preview).
    if derived_ref::params.mode == 1u {
        let cell = vec2<u32>(floor(in.uv * 8.0));
        if ((cell.x + cell.y) & 1u) == 1u {
            s.alpha = 0.0;
        }
    }
    return s;
}
