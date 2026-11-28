// bevy_prism::debug_surface — a parte do debug que conhece o contrato `surface@1`: registro do
// inspetor de pixel, modos de visualização e NaN/Inf por fragmento (docs/phase-4-design.md
// §4.3, §4.5). Usado só pelos templates de fragment do Prism (o usuário importa
// `bevy_prism::debug`). Registrado pelo `prism_material` junto com `bevy_prism::surface`.

import bevy_prism::surface::{SurfaceInput, Surface};
import bevy_prism::debug;

// Modos de visualização (`PRISM_DEBUG_VIEW`; `prism_debug::DebugView`).
const VIEW_LIT: u32 = 0u;
const VIEW_BASE_COLOR: u32 = 1u;
const VIEW_NORMAL: u32 = 2u;
const VIEW_ROUGHNESS: u32 = 3u;
const VIEW_METALLIC: u32 = 4u;
const VIEW_OCCLUSION: u32 = 5u;
const VIEW_EMISSIVE: u32 = 6u;
const VIEW_ALPHA: u32 = 7u;
const VIEW_MATERIAL_ID: u32 = 8u;
const VIEW_VARIANT_ID: u32 = 9u;
const VIEW_OVERDRAW: u32 = 10u;
const VIEW_NAN_INF: u32 = 11u;
const VIEW_COMPLEXITY: u32 = 12u;

// Algum campo do Surface com NaN/Inf?
fn surface_is_bad(s: Surface) -> bool {
    return debug::is_bad_vec3(s.base_color) || debug::is_bad_f32(s.alpha)
        || debug::is_bad_f32(s.metallic) || debug::is_bad_f32(s.roughness)
        || debug::is_bad_f32(s.reflectance) || debug::is_bad_vec3(s.normal)
        || debug::is_bad_vec3(s.emissive) || debug::is_bad_f32(s.occlusion)
        || debug::is_bad_f32(s.clearcoat) || debug::is_bad_f32(s.clearcoat_roughness)
        || debug::is_bad_f32(s.anisotropy) || debug::is_bad_vec2(s.anisotropy_dir)
        || debug::is_bad_f32(s.transmission) || debug::is_bad_f32(s.thickness)
        || debug::is_bad_f32(s.ior) || debug::is_bad_f32(s.subsurface)
        || debug::is_bad_vec4(s.custom);
}

// Cor estável por id (hash inteiro), clara o bastante para se distinguir do fundo.
fn id_color(id: u32) -> vec3<f32> {
    var h = id * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    let c = vec3<f32>(f32(h & 0xffu), f32((h >> 8u) & 0xffu), f32((h >> 16u) & 0xffu)) / 255.0;
    return vec3<f32>(0.15) + 0.85 * c;
}

// Rampa "jet" (azul → ciano → verde → amarelo → vermelho) para t em [0, 1].
fn heat(t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0);
    return clamp(
        vec3<f32>(1.5 - abs(4.0 * x - 3.0), 1.5 - abs(4.0 * x - 2.0), 1.5 - abs(4.0 * x - 1.0)),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
}

// Cor do modo `mode` para o fragmento (`lit` = a cor final do material; `complexity_kb` = o
// tamanho do WGSL composto da variante, 0 = ainda não medido).
fn view_color(mode: u32, lit: vec4<f32>, s: Surface, n: vec3<f32>, material: u32, variant: u32, bad: bool, complexity_kb: u32) -> vec4<f32> {
    switch mode {
        case 1u: { return vec4<f32>(s.base_color, 1.0); }
        case 2u: { return vec4<f32>(n * 0.5 + vec3<f32>(0.5), 1.0); }
        case 3u: { return vec4<f32>(vec3<f32>(s.roughness), 1.0); }
        case 4u: { return vec4<f32>(vec3<f32>(s.metallic), 1.0); }
        case 5u: { return vec4<f32>(vec3<f32>(s.occlusion), 1.0); }
        case 6u: { return vec4<f32>(s.emissive, 1.0); }
        case 7u: { return vec4<f32>(vec3<f32>(s.alpha), 1.0); }
        case 8u: { return vec4<f32>(id_color(material), 1.0); }
        case 9u: { return vec4<f32>(id_color(variant), 1.0); }
        // Aditivo (o specialize troca o blend e a profundidade): 0,1 por fragmento.
        case 10u: { return vec4<f32>(0.1, 0.1, 0.1, 1.0); }
        case 11u: {
            if bad {
                return vec4<f32>(1.0, 0.0, 1.0, 1.0);
            }
            return vec4<f32>(vec3<f32>(0.18), 1.0);
        }
        // log2(KB / 32) / 3: 32 KB → azul, 256 KB → vermelho.
        case 12u: {
            if complexity_kb == 0u {
                return vec4<f32>(vec3<f32>(0.08), 1.0);
            }
            return vec4<f32>(heat(log2(f32(complexity_kb) / 32.0) / 3.0), 1.0);
        }
        default: { return lit; }
    }
}

// Grava SurfaceInput, Surface, N/V/oclusão e as cores no registro do fragmento escolhido.
// `lit_valid = false` no deferred (a luz sai no pass de iluminação do Bevy).
fn record_pixel(
    sin: SurfaceInput,
    s: Surface,
    n: vec3<f32>,
    v: vec3<f32>,
    diffuse_occlusion: vec3<f32>,
    lit: vec4<f32>,
    out: vec4<f32>,
    lit_valid: bool,
) {
    @if(PRISM_DEBUG) {
        if !debug::is_selected() {
            return;
        }
        let b = debug::record_base();
        var flags = 0u;
        if sin.is_front_facing {
            flags |= 1u;
        }
        if lit_valid {
            flags |= 2u;
        }
        debug::put_u32(b + 3u, flags);
        // SurfaceInput (12..43)
        debug::put_vec3(b + 12u, sin.world_position);
        debug::put_vec3(b + 15u, sin.world_normal);
        debug::put_vec4(b + 18u, sin.world_tangent);
        debug::put_vec2(b + 22u, sin.uv);
        debug::put_vec2(b + 24u, sin.uv_b);
        debug::put_vec4(b + 26u, sin.color);
        debug::put_vec3(b + 30u, sin.view_dir);
        debug::put_vec2(b + 33u, sin.screen_uv);
        debug::put_vec4(b + 35u, sin.frag_coord);
        debug::put_u32(b + 39u, select(0u, 1u, sin.is_front_facing));
        debug::put_u32(b + 40u, sin.instance_index);
        debug::put_u32(b + 41u, sin.tag);
        debug::put_f32(b + 42u, sin.time);
        // Surface (44..71)
        debug::put_vec3(b + 44u, s.base_color);
        debug::put_f32(b + 47u, s.alpha);
        debug::put_f32(b + 48u, s.metallic);
        debug::put_f32(b + 49u, s.roughness);
        debug::put_f32(b + 50u, s.reflectance);
        debug::put_vec3(b + 51u, s.normal);
        debug::put_u32(b + 54u, s.normal_space);
        debug::put_vec3(b + 55u, s.emissive);
        debug::put_f32(b + 58u, s.occlusion);
        debug::put_f32(b + 59u, s.clearcoat);
        debug::put_f32(b + 60u, s.clearcoat_roughness);
        debug::put_f32(b + 61u, s.anisotropy);
        debug::put_vec2(b + 62u, s.anisotropy_dir);
        debug::put_f32(b + 64u, s.transmission);
        debug::put_f32(b + 65u, s.thickness);
        debug::put_f32(b + 66u, s.ior);
        debug::put_f32(b + 67u, s.subsurface);
        debug::put_vec4(b + 68u, s.custom);
        // Iluminação (72..88)
        debug::put_vec3(b + 72u, n);
        debug::put_vec3(b + 75u, v);
        debug::put_vec3(b + 78u, diffuse_occlusion);
        debug::put_vec4(b + 81u, lit);
        debug::put_vec4(b + 85u, out);
        // Completo (um fragmento descartado antes daqui fica em 1).
        debug::put_u32(b, 2u);
    }
}
