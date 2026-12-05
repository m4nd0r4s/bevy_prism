// An enum variant (tests/dynamic_data.rs): one `@if` per variant of `quality`.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_quality;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = dd_quality::params.tint.rgb;
@if(QUALITY_LOW) {
    s.roughness = 0.9;
}
@if(QUALITY_MEDIUM) {
    s.roughness = 0.5;
    s.metallic = 0.2;
}
@if(QUALITY_HIGH) {
    s.roughness = 0.2;
    s.metallic = 0.6;
    s.base_color = s.base_color * 0.5;
}
    return s;
}
