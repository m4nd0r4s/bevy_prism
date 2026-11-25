// Módulo do USUÁRIO de `StorageTexMany` (tests/storage_limit.rs, prism-aov.38): cinco
// `#[storage_texture(read)]` (o WebGPU garante 4 por estágio).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::storage_tex_many;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let p = vec2<u32>(0u);
    s.base_color = textureLoad(storage_tex_many::t0, p).rgb + textureLoad(storage_tex_many::t1, p).rgb
        + textureLoad(storage_tex_many::t2, p).rgb + textureLoad(storage_tex_many::t3, p).rgb
        + textureLoad(storage_tex_many::t4, p).rgb;
    return s;
}
