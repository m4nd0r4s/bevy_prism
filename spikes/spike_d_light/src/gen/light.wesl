// bevy_prism::light — contrato light@1 (biblioteca estável do Prism, registada como
// "embedded://bevy_prism/light.wesl"). Não depende do bevy_pbr: é o que o light() do
// utilizador recebe, uma vez por luz directa (directional, point, spot).

const LIGHT_KIND_DIRECTIONAL: u32 = 0u;
const LIGHT_KIND_POINT: u32 = 1u;
const LIGHT_KIND_SPOT: u32 = 2u;

struct LightInput {
    kind: u32,
    // Índice opaco da luz nos buffers do Bevy (só para helpers como light_std::standard).
    index: u32,
    // Direcção da superfície para a luz (normalizada).
    L: vec3<f32>,
    // Radiância que chega ao ponto: cor * intensidade * atenuação (distância/cone),
    // ANTES da exposição da câmara (o template aplica-a, como o Bevy).
    radiance: vec3<f32>,
    // Visibilidade [0,1] do shadow map (1 se a luz/mesh não tem sombras).
    shadow: f32,
    // Geometria do fragmento (N já com normal mapping / surface().normal).
    N: vec3<f32>,
    V: vec3<f32>,
    world_position: vec3<f32>,
}
