// Módulo do USUÁRIO dos materiais de tests/storage_limit.rs (R5, prism-aov.28): lê o primeiro
// `#[storage(read)]` (os outros só entram no layout, que é o que o limite conta).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::storage_few;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = vec3<f32>(0.2, 0.5, 0.8) + vec3<f32>(storage_few::s0[0]);
    return s;
}
