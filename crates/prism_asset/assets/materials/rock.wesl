// User module for `Rock` (tests/mat_*.rs and tests/dynamic_material.rs): the same file serves
// the typed material and the `DynamicSurfaceMaterial` with the same definition.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let uv = in.uv * rock::params.uv_scale;
    var moss = rock::params.moss_amount;
@if(HAS_MOSS) {
    moss *= textureSample(rock::moss, rock::moss_sampler, uv).a;
}
@if(TRIPLANAR) {
    moss *= clamp(in.world_normal.y * 0.5 + 0.5, 0.0, 1.0);
}
    s.base_color = mix(rock::params.tint.rgb, vec3<f32>(0.2, 0.45, 0.15), moss);
    s.alpha = rock::params.tint.a;
    s.roughness = 0.6;
    return s;
}
