// Módulo do usuário da `lava` da demo material_lab: material dinâmico (sem tipo Rust; o layout vem
// do lava.mat.ron). Crosta escura com fendas incandescentes (worley).
// - variante `broken` (BROKEN): o bug plantado da demo — `sqrt` de um negativo nas fendas, NaN no
//   emissivo. F6 conta os pixels, F7 leva o inspetor de pixel ao primeiro, e a barra Debug mostra
//   `emissive` como o campo com NaN. Desligar a variante no inspector zera o detector.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::worley3;
import prism_generated::lava;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let cells = worley3(in.world_position * 2.5);
    let crack = 1.0 - smoothstep(0.03, 0.14, cells.y - cells.x);
    var glow = lava::params.hot.rgb * lava::params.glow * crack;
@if(BROKEN) {
    if crack > 0.5 {
        glow *= sqrt(-lava::params.glow);
    }
}
    s.base_color = lava::params.crust.rgb;
    s.emissive = glow;
    s.roughness = 0.9;
    return s;
}
