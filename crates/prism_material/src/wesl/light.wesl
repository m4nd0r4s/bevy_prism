// bevy_prism::light — contrato light@1 (docs/surface-contract.md §7, docs/phase-5-design.md §2.1).
//
// Biblioteca estável do Prism, registrada como `embedded://bevy_prism/light.wesl`.
// NÃO importa nada do Bevy (como o surface@1). Usado pelo `light()`/`ambient()` do usuário em
// materiais `#[material(model = Custom)]` e pelos modelos prontos (`bevy_prism::shading::*`).
// Regra para o usuário: `LightInput`/`AmbientInput` só são criados pelo template (campos novos
// entram num v1.x com default); o usuário só os lê (ou copia e muda um campo, `var l2 = l;`).

const LIGHT_CONTRACT_VERSION: u32 = 1u;

// `LightInput.kind`.
const LIGHT_KIND_DIRECTIONAL: u32 = 0u;
const LIGHT_KIND_POINT: u32 = 1u;
const LIGHT_KIND_SPOT: u32 = 2u;
const LIGHT_KIND_RECT: u32 = 3u;

// Uma luz direta, vista de um fragmento. `light()` é chamada uma vez por luz que alcança o
// fragmento (direcionais, pontuais e spots do cluster, rect com a feature `area_lights`).
struct LightInput {
    kind: u32,
    index: u32,                 // opaco: índice nos buffers do Bevy (só para os helpers do light_std)
    L: vec3<f32>,               // direção (normalizada) do fragmento para a luz (rect: para o centro)
    radiance: vec3<f32>,        // cor × intensidade × atenuação (× cone no spot), antes da exposição
    shadow: f32,                // visibilidade [0,1] do shadow map (× contact shadows, × directional_shadow_factor)
    N: vec3<f32>,               // normal de shading (com o normal map), no mundo
    V: vec3<f32>,               // do fragmento para a câmera
    world_position: vec3<f32>,
}

// O indireto, uma vez por fragmento (`ambient()`).
struct AmbientInput {
    N: vec3<f32>,
    V: vec3<f32>,
    world_position: vec3<f32>,
    diffuse_occlusion: vec3<f32>,   // occlusion do Surface × SSAO (já combinados como no Bevy)
    specular_occlusion: f32,
    screen_uv: vec2<f32>,           // [0,1] no viewport
}

// Funções do usuário (no mesmo módulo do surface()), com #[material(model = Custom)]:
//   fn light(l: LightInput, s: Surface) -> vec3<f32>;      obrigatória: radiância refletida por esta luz
//   fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>;  opcional: sem ela, light_std::standard_ambient
// O template soma: cor = view.exposure × (Σ light + ambient) + emissivo, depois neblina,
// tonemapping e OIT como no StandardMaterial.
