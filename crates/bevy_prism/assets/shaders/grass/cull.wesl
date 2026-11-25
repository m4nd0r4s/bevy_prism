// Exemplo grass, POR VIEW (#[view], BeforePrepass; com RunInShadowViews também nas cascatas de
// sombra): frustum culling + rarefação por distância à câmera e a rajada de vento de cada
// lâmina (do global `Weather`). As visíveis vão para a lista do slot desta view
// (`visible[slot * CAP ..]`) e são contadas em `counts[slot]` (o instance_count do desenho
// indireto por view, GpuInstances::per_view).
import prism_generated::cull_grass::{all, visible, counts, stats, cap, view, info};
import bevy_prism::globals::weather::weather;
import bevy_prism::noise::simplex2;
import bevy_prism::random::{xxhash32, u32_to_unit};
import grass::types::Blade;

const FAR: f32 = 70.0;
const THIN_FROM: f32 = 14.0;
// Até onde a grama projeta sombra (o `maximum_distance` das cascatas no Rust).
const SHADOW_FAR: f32 = 40.0;
const SHADOW_THIN_FROM: f32 = 6.0;

fn row(m: mat4x4<f32>, i: u32) -> vec4<f32> {
    return vec4<f32>(m[0][i], m[1][i], m[2][i], m[3][i]);
}

// Esfera (c, r) dentro do frustum (Z invertido, sem plano distante). Cascata direcional
// (kind 1, ortográfica): só os 4 planos laterais; o que está entre a luz e o plano próximo
// também projeta sombra (o Bevy prende a profundidade).
fn in_frustum(c: vec3<f32>, r: f32, kind: u32) -> bool {
    let m = view.clip_from_world;
    let r0 = row(m, 0u);
    let r1 = row(m, 1u);
    let r3 = row(m, 3u);
    let planes = array<vec4<f32>, 5>(r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - row(m, 2u));
    let n = select(5, 4, kind == 1u);
    for (var k = 0; k < n; k++) {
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
    if i >= arrayLength(&all) || info.slot >= arrayLength(&counts) { return; }
    if i == 0u && info.kind == 0u {
        // Eco do global para a verificação na CPU.
        atomicStore(&stats[0], bitcast<u32>(weather.wind_strength));
    }
    var b = all[i];
    // Distância à câmera (nas sombras, à câmera dona da cascata): a mesma rarefação nas duas.
    let d = distance(b.position, info.camera_position.xyz);
    let shadow = info.kind != 0u;
    if d > select(FAR, SHADOW_FAR, shadow) { return; }
    // Longe, mantém uma fração das lâminas (estável: hash do índice) e alarga as que ficam.
    var keep = 1.0 - 0.88 * smoothstep(THIN_FROM, FAR, d);
    // LOD da sombra: além de alguns metros, menos lâminas projetam sombra (as que ficam são um
    // subconjunto das que a câmera desenha: o mesmo hash), mais largas.
    if shadow {
        keep *= 1.0 - 0.8 * smoothstep(SHADOW_THIN_FROM, SHADOW_FAR, d);
    }
    if u32_to_unit(xxhash32(i)) > keep { return; }
    let reach = b.height * (1.0 + weather.wind_strength) + 0.1;
    if !in_frustum(b.position + vec3<f32>(0.0, b.height * 0.5, 0.0), reach, info.kind) { return; }
    let gust = simplex2(b.position.xz * 0.07 - weather.wind_dir * weather.time * 1.1) * 0.5 + 0.5;
    b.sway = weather.wind_strength * (0.2 + 0.8 * gust * gust);
    b.width = b.width * min(inverseSqrt(keep), select(2.5, 4.0, shadow));
    let k = atomicAdd(&counts[info.slot], 1u);
    if k >= cap {
        // Lista cheia: conta o excesso (a verificação espera 0) e não escreve.
        atomicAdd(&stats[1u + 2u * arrayLength(&counts)], 1u);
        return;
    }
    visible[info.slot * cap + k] = b;
}
