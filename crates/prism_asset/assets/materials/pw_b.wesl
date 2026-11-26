// Material do teste de pre-warm (tests/prewarm.rs): ruído para o pipeline não ser trivial.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::perlin3;
import prism_generated::pw_b;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    var n = perlin3(in.world_position * 4.0) * 0.5 + 0.5;
@if(ALT) {
    n = n * 0.5 + perlin3(in.world_position * 9.0 + vec3<f32>(1.7)) * 0.25;
}
    s.base_color = pw_b::params.tint.rgb * (0.4 + 0.6 * n);
    s.roughness = 0.3 + 0.5 * n;
    return s;
}
