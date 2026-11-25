// Módulo do USUÁRIO de `DerivedTex` (tests/surface_derive.rs): #[texture], Option<..> (HAS_*),
// #[variant] (TEXTURED) e o hook vertex() detectado (identidade).
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import prism_generated::derived_tex;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = derived_tex::params.base_color.rgb;
    s.alpha = derived_tex::params.base_color.a;
    s.metallic = derived_tex::params.metallic;
    s.roughness = derived_tex::params.roughness;
    s.reflectance = derived_tex::params.reflectance;
    s.emissive = derived_tex::params.emissive.rgb;
@if(TEXTURED) {
    let t = textureSample(derived_tex::albedo, derived_tex::albedo_sampler, in.uv);
    s.base_color *= t.rgb;
    s.alpha *= t.a;
}
@if(HAS_DETAIL) {
    s.base_color *= textureSample(derived_tex::detail, derived_tex::detail_sampler, in.uv).rgb;
}
    return s;
}

fn vertex(in: VertexInput) -> VertexOut {
    return default_vertex(in);
}
