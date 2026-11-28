// bevy_prism::surface2d — contrato surface2d@1 (docs/phase-5-design.md §4.1).
//
// Biblioteca estável do Prism, registrada como `embedded://bevy_prism/surface2d.wesl` (feature
// `2d`). NÃO importa nada do Bevy: é isto que o módulo `surface2d()`/`vertex2d()` do usuário
// importa. Criar `Surface2d`/`Vertex2dOut` sempre por `default_surface2d()`/`default_vertex2d()`.
// Sem luz (o 2D do Bevy não tem luzes): saída = vec4(color + emissive, alpha).

const SURFACE2D_CONTRACT_VERSION: u32 = 1u;

// Entrada de `surface2d()`: o fragmento, no mundo 2D.
struct Surface2dInput {
    world_position: vec2<f32>,
    uv: vec2<f32>,                // (0,0) sem UV_0
    color: vec4<f32>,             // cor de vértice; (1,1,1,1) sem
    screen_uv: vec2<f32>,         // [0,1] no viewport
    frag_coord: vec4<f32>,        // @builtin(position)
    instance_index: u32,          // índice da instância do USUÁRIO (mesh 2D comum → 0)
    tag: u32,                     // MeshTag (ou slot do #[instance])
    time: f32,                    // globals.time do Bevy
}

// Saída de `surface2d()`.
struct Surface2d {
    color: vec3<f32>,
    alpha: f32,                   // usado com blend = Masked/AlphaBlend; o opaco escreve 1
    emissive: vec3<f32>,          // só soma (útil com bloom 2D)
    custom: vec4<f32>,            // livre (reservado para ferramentas)
}

// Branco opaco.
fn default_surface2d() -> Surface2d {
    var s: Surface2d;
    s.color = vec3<f32>(1.0);
    s.alpha = 1.0;
    s.emissive = vec3<f32>(0.0);
    s.custom = vec4<f32>(0.0);
    return s;
}

// Entrada de `vertex2d()` (opcional): o vértice em espaço local + a matriz da mesh.
struct Vertex2dInput {
    local_position: vec3<f32>,
    uv: vec2<f32>,
    color: vec4<f32>,                  // cor de vértice; (1,1,1,1) sem
    world_from_local: mat4x4<f32>,
    instance_index: u32,               // mesmo significado do Surface2dInput
    tag: u32,
    time: f32,
}

// Saída de `vertex2d()`: no MUNDO (z = ordem de desenho, como o Transform 2D).
struct Vertex2dOut {
    world_position: vec3<f32>,
    uv: vec2<f32>,
}

fn local_to_world_2d(in: Vertex2dInput, p: vec3<f32>) -> vec3<f32> {
    return (in.world_from_local * vec4<f32>(p, 1.0)).xyz;
}

// O que o Bevy faria sem hook.
fn default_vertex2d(in: Vertex2dInput) -> Vertex2dOut {
    var o: Vertex2dOut;
    o.world_position = local_to_world_2d(in, in.local_position);
    o.uv = in.uv;
    return o;
}
