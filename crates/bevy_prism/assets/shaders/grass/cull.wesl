// Exemplo grass, POR CÂMERA (#[view], BeforePrepass): frustum culling + rarefação por distância
// e a rajada de vento de cada lâmina (do global `Weather`). As visíveis são compactadas em
// `visible` e contadas em args[1] (instance_count do desenho indireto).
import prism_generated::cull_grass::{all, visible, args, stats, view};
import bevy_prism::globals::weather::weather;
import bevy_prism::noise::simplex2;
import bevy_prism::random::{xxhash32, u32_to_unit};
import grass::types::Blade;

const FAR: f32 = 70.0;
const THIN_FROM: f32 = 14.0;

fn row(m: mat4x4<f32>, i: u32) -> vec4<f32> {
    return vec4<f32>(m[0][i], m[1][i], m[2][i], m[3][i]);
}

// Esfera (c, r) dentro dos 5 planos do frustum (Z invertido, sem plano distante).
fn in_frustum(c: vec3<f32>, r: f32) -> bool {
    let m = view.clip_from_world;
    let r0 = row(m, 0u);
    let r1 = row(m, 1u);
    let r2 = row(m, 2u);
    let r3 = row(m, 3u);
    let planes = array<vec4<f32>, 5>(r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - r2);
    for (var k = 0; k < 5; k++) {
        let p = planes[k];
        if dot(p.xyz, c) + p.w < -r * length(p.xyz) {
            return false;
        }
    }
    return true;
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&all) { return; }
    if i == 0u {
        // Eco do global para a verificação na CPU.
        atomicStore(&stats[1], bitcast<u32>(weather.wind_strength));
    }
    var b = all[i];
    let d = distance(b.position, view.world_position);
    if d > FAR { return; }
    // Longe, mantém uma fração das lâminas (estável: hash do índice) e alarga as que ficam.
    let keep = 1.0 - 0.88 * smoothstep(THIN_FROM, FAR, d);
    if u32_to_unit(xxhash32(i)) > keep { return; }
    let reach = b.height * (1.0 + weather.wind_strength) + 0.1;
    if !in_frustum(b.position + vec3<f32>(0.0, b.height * 0.5, 0.0), reach) { return; }
    let gust = simplex2(b.position.xz * 0.07 - weather.wind_dir * weather.time * 1.1) * 0.5 + 0.5;
    b.sway = weather.wind_strength * (0.2 + 0.8 * gust * gust);
    b.width = b.width * min(inverseSqrt(keep), 2.5);
    let slot = atomicAdd(&args[1], 1u);
    visible[slot] = b;
}
