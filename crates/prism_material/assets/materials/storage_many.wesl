// Módulo do USUÁRIO de `StorageMany` (tests/storage_limit.rs, R5): nove `#[storage(read)]`.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::storage_many;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = vec3<f32>(storage_many::s0[0] + storage_many::s8[0]);
    return s;
}
