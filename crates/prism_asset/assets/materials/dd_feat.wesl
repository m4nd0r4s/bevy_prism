// Root keys (tests/dynamic_data.rs): `features(clearcoat)` and `double_sided`.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_feat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = dd_feat::params.tint.rgb;
    s.metallic = 0.3;
    s.roughness = 0.4;
    s.clearcoat = 1.0;
    s.clearcoat_roughness = 0.1;
    return s;
}
