// Módulo do USUÁRIO de `BrokenTarget` (tests/material_quarantine.rs): uma cor fixa. O erro não está
// aqui: o `specialize` do material declara um alvo de cor a mais (com `#[variant] broken`), que o
// fragment não escreve — o naga aceita, o wgpu recusa na criação do pipeline.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::broken_target;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = broken_target::params.color.rgb;
    return s;
}
