// Exemplo grass, POR VIEW, depois do culling: conta as lâminas da lista do slot desta view que
// estão fora do frustum dela (com folga) ou com dados inválidos. A verificação espera 0.
// stats[1 + slot]: fora do frustum; stats[1 + slots + slot]: contagem auditada.
import prism_generated::audit_grass::{visible, counts, stats, cap, view, info};
import grass::types::Blade;

fn row(m: mat4x4<f32>, i: u32) -> vec4<f32> {
    return vec4<f32>(m[0][i], m[1][i], m[2][i], m[3][i]);
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let slots = arrayLength(&counts);
    if info.slot >= slots { return; }
    let n = min(counts[info.slot], cap);
    if i == 0u {
        atomicStore(&stats[1u + slots + info.slot], n);
    }
    if i >= n { return; }
    let b = visible[info.slot * cap + i];
    let c = b.position + vec3<f32>(0.0, b.height * 0.5, 0.0);
    let r = b.height * 3.0 + 0.2;
    let m = view.clip_from_world;
    let planes = array<vec4<f32>, 5>(row(m, 3u) + row(m, 0u), row(m, 3u) - row(m, 0u),
        row(m, 3u) + row(m, 1u), row(m, 3u) - row(m, 1u), row(m, 3u) - row(m, 2u));
    // Cascata direcional: só os planos laterais (como o culling).
    let np = select(5, 4, info.kind == 1u);
    var bad = !(b.height > 0.05 && b.height < 2.0 && b.width > 0.0 && b.width < 0.2);
    for (var k = 0; k < np; k++) {
        let p = planes[k];
        if dot(p.xyz, c) + p.w < -r * length(p.xyz) {
            bad = true;
        }
    }
    if bad {
        atomicAdd(&stats[1u + info.slot], 1u);
    }
}
