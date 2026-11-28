# Fase 3 — Desenho e plano (Surface materials)

> Contrato de implementação da Fase 3. A implementação deve seguir estas APIs. Mudanças são permitidas desde que fiquem registradas aqui, numa seção **"Leva N — API e desvios"** por leva (como na Fase 2).
> Base: v0.2.0 (Fase 2) e Bevy **0.20.1**. Visão: `docs/proposal.md` §3, §5.4, §9, §14. Prova de viabilidade: `docs/spikes/spike-c-surface.md`, `docs/spikes/spike-d-light.md` e o spike novo **P3** (§0.2). API real das fases anteriores: `docs/phase-1-design.md` e `docs/phase-2-design.md` (com os "Desvios").
> Convenção: caminhos `bevy_pbr/…`, `bevy_render/…` etc. são relativos a `~/.cargo/registry/src/index.crates.io-*/<crate>-0.20.1/src/`. Tudo o que não foi confirmado no código ou em execução está marcado **não verificado**.

## 0. Resumo e o que muda em relação à proposta

### 0.1 Achados no código do Bevy 0.20.1

| # | Achado | Evidência | Consequência para a proposta |
|---|---|---|---|
| A1 | O trait `Material` mora no **`bevy_pbr`**, não no `bevy_material`. O `bevy_material` só tem a parte apagada (type-erased): `MaterialProperties`, `AlphaMode`, `OpaqueRendererMethod`, `RenderPhaseType`, chaves e `specialize::*`. | `bevy_pbr/material.rs:147`; `bevy_material/lib.rs:20-…` | §9.2 ("impl Material (crate `bevy_material`)") está errado: o derive gera `impl bevy::pbr::Material`. A compat reexporta. |
| A2 | `enable_prepass()`, `enable_shadows()` e `enable_oit()` são **funções sem `&self`** (por tipo, não por instância). `alpha_mode(&self)`, `depth_bias(&self)`, `opaque_render_method(&self)` e `reads_view_transmission_texture(&self)` são por instância. | `bevy_pbr/material.rs:162-212` | O `blend` por instância não pode ligar/desligar prepass/sombras; esses são atributos de **tipo** (`#[material(shadows = false)]`). Por entidade, usa-se `NotShadowCaster`. |
| A3 | O prepass e as sombras usam o **mesmo** `PrepassPipelineSpecializer` e chamam o `specialize` do usuário; o `PrimitiveState` do prepass vem com `..default()` (sem cull). | `bevy_pbr/prepass/mod.rs:378-386`, `:671-676` | Confirma a armadilha do spike C: o `specialize` gerado define `cull_mode` sempre. |
| A4 | Com prepass customizado, o Bevy liga o bind group do material também no prepass só-de-profundidade (`prepass_reads_material`), e perde o atalho de batching desse caso. | `bevy_pbr/material.rs:1833-1844`; `prepass/mod.rs:430-438` | Custo aceito; documentado. |
| A5 | O OIT é aplicado no `MaterialPipelineSpecializer` só para `Blend`/`Premultiplied`/`Add` com `MeshPipelineKey::OIT_ENABLED` e `enable_oit()`; remove o blend do alvo, desliga o depth write e define `MATERIAL_OIT_ENABLED`. `Multiply` não usa OIT. Câmera com MSAA + OIT só gera aviso. | `bevy_pbr/material.rs:541-563`; `bevy_core_pipeline/oit/mod.rs:136` | Template de OIT igual ao `pbr.wesl` (§3.5). |
| A6 | **`GpuComponentArrayBuffer`** (novo na 0.20): componente → `ShaderBuffer` partilhado, indexado pelo `MeshTag`, gerido pelo Bevy. Sobrescreve um `MeshTag` do usuário com aviso; só **um** por entidade. | `bevy_render/gpu_component_array_buffer.rs:36-226`; `bevy_mesh/components.rs:183-205`; exemplo `examples/shader/gpu_component_array_buffer.rs` | §9.5 fica pronto: `#[instance]` = `GpuComponentArrayBuffer` gerado. O "⚠️ verificar conflito com `MeshTag`" está respondido: o conflito existe e é o próprio Bevy que o detecta. |
| A7 | O bindless do `AsBindGroup` **não** suporta buffers comuns (só `uniform(.., binding_array)` e storage com `binding_array`), e só é ligado com `#[bindless]`. Texturas bindless viram índices numa `binding_array` global. | `bevy_render/render_resource/bind_group.rs:364-392`; `material_bind_groups.rs:2198-2205` | §9.2 ("bindless quando cabe") não vale para a Fase 3: materiais com `#[storage]`/globals/`#[instance]` são **não-bindless**. Bindless fica opt-in e para depois (R6). |
| A8 | O material usa `@group(3)`; os grupos 0 (view), 1 (view binding arrays) e 2 (mesh) são do Bevy. O WebGPU limita a 4 grupos. | `bevy_pbr/material.rs:75`, `:581-588` | Globals e dados por instância **têm** de entrar no bind group do material (grupo 3). Não há grupo livre. |
| A9 | Os shadow passes (`per_view_shadow_pass`/`shared_shadow_pass`) rodam **dentro do `Core3d`**, ordenados só contra a construção dos parâmetros indiretos, e **não** contra `Core3dSystems::Prepass`. | `bevy_pbr/lib.rs:411-430`; `bevy_pbr/render/gpu_preprocess.rs:540-576`; `bevy_core_pipeline/core_3d/mod.rs:146-166` | O executor `BeforePrepass` do Prism (`.before(Core3dSystems::Prepass)`, `prism_compute/src/render.rs:158` na árvore de trabalho atual; 153 no HEAD) **não** garante rodar antes das sombras. Corrigir na compat (§3.7, R2). |
| A10 | O `GpuShaderBuffer` registra em `RenderChangedShaderBuffers` quando o buffer do wgpu muda de identidade (resize), e o alocador de bind groups de material invalida os bind groups que o usam. | `bevy_render/storage.rs:280-290`; `material_bind_groups.rs:698-719` | `GpuBuffer::resize` num `#[storage]` de material funciona sem código do Prism. |
| A11 | `forward_io::{Vertex, decompress_vertex}` e `prepass::io::{Vertex, decompress_vertex}` são importáveis e tratam os atributos **comprimidos** da 0.20. `mesh.wesl` mostra o caminho de skinning/morph a copiar. | `bevy_pbr/render/forward_io.wesl:1-90`; `prepass/io.wesl:1-80`; `render/mesh.wesl:34-100` | Resolve a pendência "atributos comprimidos" do spike C (vertex template). |
| A12 | O `deferred_gbuffer_from_pbr_input` empacota base color (sRGB 8 bits), roughness, reflectance, metallic, oclusão, clearcoat (fora do WebGL2), emissivo (rgb9e5) e normal octaédrica. **Não** guarda anisotropia, transmissão nem alpha. O `StandardMaterial` força `Forward` com transmissão difusa. | `bevy_pbr/deferred/functions.wesl:21-86`; `pbr_material.rs:1426-1440` | Materiais com transmissão/anisotropia/subsurface saem do deferred automaticamente (§3.4). |
| A13 | `pbr_input_from_standard_material` lê os bindings do `StandardMaterial`; para um `Material` próprio, o caminho é `pbr_input_from_vertex_output` + preencher `PbrInput.material` (como no spike C). O SSAO só é aplicado dentro do primeiro. | `bevy_pbr/render/pbr_fragment.wesl:34-68`, `:71-78`, `:537-546` | Mantém o `compat` do spike C. |
| A14 | O `pbr.wesl` do Bevy também chama `visibility_range_dither` e `apply_decals` (decals clusterizados), que o template do spike C não chamava. | `bevy_pbr/render/pbr.wesl` (fragment) | O template final chama os dois (§3.2). |
| A15 | O exemplo `compute_mesh` escreve um `Mesh` só-render direto nos slabs do `MeshAllocator` (`MeshAllocatorSettings::extra_buffer_usages = STORAGE`) e o desenha com qualquer material. | `bevy/examples/shader_advanced/compute_mesh.rs`; `bevy_render/mesh/allocator.rs:72` | Caminho recomendado para o `GpuMesh` (prism-qzi.26), com PBR, prepass e sombras de graça (§3.8). |

### 0.2 Spike P3 (`spikes/spike_p3_material`) ✅

Rodado em 2026-11-24 (M4 Pro, Metal), `CARGO_TARGET_DIR=target/spikes3 CARGO_INCREMENTAL=0` (build frio do Bevy: 3 min 05 s):

```
quad 0: pixel [188, 0, 0] esperado [188, 0, 0] -> diff 0
quad 1: pixel [0, 188, 0] esperado [0, 188, 0] -> diff 0
quad 2: pixel [0, 0, 188] esperado [0, 0, 188] -> diff 0
PASS spike_p3_material
```

Prova, num único app, contra o Bevy 0.20.1:

1. **`AsBindGroup` por delegação:** o material implementa `AsBindGroup` delegando todos os métodos a um struct-sombra com `#[derive(AsBindGroup)]`. Assim o derive do Prism não reimplementa o `BindGroupBuilder`.
2. **Globals no grupo do material:** um `ShaderBuffer` partilhado, ligado como `var<storage, read>` com `@group(constants::PRISM_GLOBALS_GROUP) @binding(constants::PRISM_GLOBAL_WEATHER)`. Os dois valores são shader defs `UInt` postos pelo `specialize`. O mesmo módulo WESL serve qualquer pipeline (`bevy_shader/shader_cache.rs:249-286` transforma todo def `UInt`/`Int` em `constants::`).
3. **`#[instance]` via `GpuComponentArrayBuffer`:** três entidades com o **mesmo** material e cores diferentes, lidas com `mesh_functions::get_tag(instance_index)` no fragment. O filtro `Changed<…>` funciona.
4. **Varyings do usuário:** o template declara o próprio IO (campos do Bevy nas mesmas locations + varyings achatados a partir da location 10), o `vertex()` do usuário recebe `ptr<function, Varyings>` atravessando módulos, e o fragment reconstrói o `forward_io::VertexOutput` para chamar `pbr_input_from_vertex_output` + `apply_pbr_lighting`. O vertex template usa `forward_io::{Vertex, decompress_vertex}`.

**Não verificado no spike P3:** que as três entidades saem num único draw (o exemplo do Bevy afirma isso); o mesmo IO próprio no prepass.

## 1. Regras gerais (as mesmas das Fases 1–2, mais estas)

- **Crates da Fase 3:** `prism_material` (núcleo), `prism_macros` (derives novos), `prism_shader` (biblioteca WESL), `prism_bevy_compat` (módulo novo `material` + WESL `compat`), `prism_test` (golden), `prism_instances` (GpuMesh + caminho instanciado), `prism_compute` (globals nos kernels e arestas de sombra), `bevy_prism` (umbrella, exemplos).
- **Fronteira:** só a `prism_bevy_compat` importa `bevy::pbr::{MaterialPipeline, MaterialPipelineKey, MeshPipelineKey, StandardMaterialFlags, …}`, `bevy::render::render_resource::*`, `bevy::render::gpu_component_array_buffer::*` e `bevy::render::storage::*`. Todo WESL que importa `bevy_pbr::*` ou `bevy_core_pipeline::*` fica em `prism_bevy_compat/src/wesl/` (os templates gerados também). `tests/boundary.rs` ganha uma verificação equivalente para `.wesl`: fora da compat, nenhum `import bevy_pbr` / `import bevy_core_pipeline`.
- **Recovery:** sem handles de GPU guardados entre frames (o pipeline de material é do Bevy; o Prism só cria `ShaderBuffer`s e `Shader`s, que são assets).
- **Disco:** `CARGO_INCREMENTAL=0`, nunca `cargo clean`, parar com menos de 3 GB livres, sem commits. Testes de GPU imprimem `SKIP` sem adapter.
- **Idioma:** rustdoc e WESL comentado em português; identificadores em inglês.
- `./scripts/check.sh` verde no fim de cada leva.

## 2. O contrato `bevy_prism::surface@1`

### 2.1 Módulo WESL (estável)

Registrado como `embedded://bevy_prism/surface.wesl` (módulo `bevy_prism::surface`). **Não** importa nada do Bevy. Fonte em `crates/prism_material/src/wesl/surface.wesl`, publicada também em `target/prism/wesl/` para o wgsl-analyzer.

```wesl
// bevy_prism::surface — contrato surface@1
const SURFACE_CONTRACT_VERSION: u32 = 1u;

const NORMAL_SPACE_TANGENT: u32 = 0u;   // padrão: normal map em espaço tangente, (0,0,1) = sem perturbação
const NORMAL_SPACE_WORLD: u32 = 1u;

struct SurfaceInput {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,      // geométrica, normalizada, já corrigida para double-sided/back face
    world_tangent: vec4<f32>,     // (1,0,0,1) sem tangentes
    uv: vec2<f32>,                // (0,0) sem UV_0
    uv_b: vec2<f32>,              // = uv sem UV_1
    color: vec4<f32>,             // (1,1,1,1) sem cor de vértice
    view_dir: vec3<f32>,          // do fragmento para a câmera (V do Bevy)
    screen_uv: vec2<f32>,         // [0,1] no viewport
    frag_coord: vec4<f32>,        // @builtin(position)
    is_front_facing: bool,
    instance_index: u32,          // índice da instância do USUÁRIO: GpuInstances → instância; mesh comum → 0
    tag: u32,                     // MeshTag (ou slot do #[instance])
    time: f32,                    // globals.time do Bevy
}

struct Surface {
    base_color: vec3<f32>,  alpha: f32,
    metallic: f32,          roughness: f32,   reflectance: f32,
    normal: vec3<f32>,      normal_space: u32,
    emissive: vec3<f32>,    occlusion: f32,
    clearcoat: f32,         clearcoat_roughness: f32,          // feature `clearcoat`
    anisotropy: f32,        anisotropy_dir: vec2<f32>,         // feature `anisotropy`
    transmission: f32,      thickness: f32,     ior: f32,      // feature `transmission`
    subsurface: f32,                                           // feature `subsurface` (= diffuse transmission)
    custom: vec4<f32>,      // livre: lido pelo light() (Fase 5) e pelo inspetor; ignorado pelo Lit
}

fn default_surface() -> Surface;   // mesmos defaults do StandardMaterial (pbr_types::standard_material_new)

struct VertexInput {
    local_position: vec3<f32>,
    local_normal: vec3<f32>,      // (0,1,0) se a mesh não tiver normais
    local_tangent: vec4<f32>,
    uv: vec2<f32>, uv_b: vec2<f32>, color: vec4<f32>,
    world_from_local: mat4x4<f32>,     // já com skinning, se houver
    normal_from_local: mat3x3<f32>,    // inversa-transposta (com escala não uniforme)
    instance_index: u32,               // mesmo significado do SurfaceInput
    tag: u32,
    time: f32,                         // no motion-vector prepass: tempo do frame anterior (§3.3)
}

struct VertexOut {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    world_tangent: vec4<f32>,
    uv: vec2<f32>, uv_b: vec2<f32>, color: vec4<f32>,
}

fn default_vertex(in: VertexInput) -> VertexOut;   // transforma local → world com as matrizes do input
fn local_to_world(in: VertexInput, p: vec3<f32>) -> vec3<f32>;
fn local_to_world_normal(in: VertexInput, n: vec3<f32>) -> vec3<f32>;
```

**Funções do usuário** (no módulo apontado por `#[material(shader = "...")]`), detectadas pela reflection:

| Assinatura | Obrigatória | Notas |
|---|---|---|
| `fn surface(in: SurfaceInput) -> Surface` | sim | Chamada no forward, deferred, prepass (alpha/normal) e sombras de materiais masked. |
| `fn vertex(in: VertexInput) -> VertexOut` | não | Uma única função para todos os passes. Sem ela, o template usa `default_vertex`. |
| `struct Varyings { … }` + `fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut` + `fn surface(in: SurfaceInput, v: Varyings) -> Surface` | não | Escalares/vetores `f32`/`i32`/`u32` (inteiros viram `@interpolate(flat)`); no máximo **6** campos (locations 10–15; o WebGPU garante 16). Provado no spike P3. |

**Desvio da proposta (§3/§9.1):** o `VertexOut` é em **espaço do mundo** (como o exemplo da grama usa) e o `VertexInput` traz as matrizes. O spike C usava espaço local; o mundo é necessário para instâncias que posicionam a si mesmas (grama) e para não esconder o skinning.

**Desvio:** `subsurface_color` sai do v1 (o Bevy 0.20 não tem equivalente; a transmissão difusa usa a cor base). Pode entrar num v1.x como campo novo (ver §2.4).

### 2.2 Mapeamento `Surface` → `PbrInput` (no `compat`, não no contrato)

| `Surface` | `PbrInput` (Bevy 0.20.1, `pbr_types.wesl:3-31`, `:96-124`) | Condição |
|---|---|---|
| `base_color`, `alpha` | `material.base_color = vec4(base_color, alpha)` | sempre; `alpha_discard` aplica `Mask`/opaco |
| `metallic` | `material.metallic` | |
| `roughness` | `material.perceptual_roughness` | |
| `reflectance` | `material.reflectance = vec3(reflectance)` | o Bevy usa `vec3` (tint especular); o v1 expõe escalar |
| `normal`, `normal_space` | `N` via `compat::surface_world_normal` (`calculate_tbn_mikktspace` + `apply_normal_mapping` com `s.normal*0.5+0.5`) | com `LOAD_PREPASS_NORMALS`, `N` vem do prepass, escrito pela mesma função (spike C) |
| `emissive` | `material.emissive = vec4(emissive, 0.0)` | `.a` = peso de exposição (0, como o padrão do `StandardMaterial`) |
| `occlusion` | `diffuse_occlusion = vec3(occlusion)`, depois `min` com SSAO + `specular_occlusion` (bloco copiado de `pbr_fragment.wesl:537-546`) | |
| `clearcoat`, `clearcoat_roughness` | `material.clearcoat`, `material.clearcoat_perceptual_roughness`, `clearcoat_N = N` | def `STANDARD_MATERIAL_CLEARCOAT` |
| `anisotropy`, `anisotropy_dir` | `material.anisotropy_strength/rotation` + `anisotropy_T/B` (bloco copiado de `pbr_fragment.wesl:629-680`) | def `STANDARD_MATERIAL_ANISOTROPY` + tangentes |
| `transmission`, `thickness`, `ior` | `material.specular_transmission`, `thickness`, `ior` | defs `STANDARD_MATERIAL_SPECULAR_TRANSMISSION` (só com `MeshPipelineKey::VIEW_TRANSMISSION_TEXTURE`) e `…_DIFFUSE_OR_SPECULAR_TRANSMISSION`; `reads_view_transmission_texture() = true`; remove `LOAD_PREPASS_NORMALS` (como `pbr_material.rs:1587-1597`) |
| `subsurface` | `material.diffuse_transmission` | defs `STANDARD_MATERIAL_DIFFUSE_TRANSMISSION` + `…_OR_…`; força `Forward` |
| `custom` | não mapeado | |
| (Rust) `blend`, `double_sided`, `fog`, modelo `Unlit` | `material.flags` (`StandardMaterialFlags`) + `alpha_cutoff`, num campo oculto do uniform | como no spike C |

`Unlit`: o compat põe `STANDARD_MATERIAL_FLAGS_UNLIT_BIT` e `base_color = base_color + emissive`; o forward pula o `apply_pbr_lighting` (como `pbr.wesl`) e o deferred grava a cor no canal emissivo (`deferred/functions.wesl:54-58`).

### 2.3 Defs de shader estáveis (parte do contrato)

O módulo do usuário pode usar com `@if`: `PRISM_PREPASS` (prepass e sombras), `PRISM_DEFERRED`, `PRISM_FORWARD`, `PRISM_OIT`, `PRISM_GPU_INSTANCES`, os `#[variant]` do material (§4.3) e `HAS_<CAMPO>` dos `Option<Handle<Image>>`. Distinguir **sombra** de **depth prepass** é **não verificado** (o `PrepassPipeline` não põe um def próprio para a sombra; `prepass/mod.rs:400-600`). Fica fora do v1.

### 2.4 Estabilidade e versionamento

- **Estável dentro do `@1`:** nomes, tipos e semântica dos campos acima; assinaturas `surface()`/`vertex()`; `default_surface()`/`default_vertex()`; defs da §2.3; nomes de módulos `bevy_prism::surface` e `prism_generated::<nome>::material` (§4.2).
- **Mudança compatível (v1.x):** acrescentar campos a `Surface`/`SurfaceInput`/`VertexInput` com default, funções e defs novos. **Regra para o usuário:** criar `Surface`/`VertexOut` sempre por `default_surface()`/`default_vertex()`. Construtor literal (`Surface(...)`) não é suportado e quebra entre minors.
- **Incompatível (v2):** remover/renomear/mudar o tipo de um campo, mudar a semântica de espaço (tangent/world, local/world), mudar assinaturas. O v2 vira um módulo novo, `bevy_prism::surface2`, e o material escolhe com `#[material(contract = 2)]` (padrão `1`). Os dois convivem por pelo menos uma versão minor do Prism.
- **Não faz parte do contrato:** o `compat`, os templates, os bindings do Bevy, a ordem dos passes. Mudam com o Bevy; os golden tests (§6) são a rede de segurança.
- **Fonte de verdade:** `docs/surface-contract.md` (entregável do prism-aov.3) com esta seção, a tabela §2.2 e a política acima. A constante `SURFACE_CONTRACT_VERSION` deixa um teste verificar que doc e módulo concordam.

## 3. Codegen por pass

### 3.1 Arquivos

| Módulo / arquivo | Registro | Dono | Conteúdo |
|---|---|---|---|
| `bevy_prism::surface` | `embedded://bevy_prism/surface.wesl` | `prism_material` | contrato (§2.1) |
| `bevy_prism::compat` | `embedded://bevy_prism/compat.wesl` | `prism_bevy_compat/src/wesl/compat.wesl` | `surface_input`, `pbr_input_from_surface`, `surface_world_normal`, `time()`, `prepass_globals` (binding 1 no prepass), SSAO, anisotropia; evolução do `spikes/spike_c_surface/src/gen/compat.wesl` (148 linhas) |
| `prism_generated::<nome>` | `embedded://prism_generated/<nome>.wesl` | gerado pelo derive | structs, bindings, `material::*`, IO do template (§4.2) |
| templates por material | caminho de asset `prism_gen/<nome>_{vertex,fragment,prepass}.wesl` (para poder importar `package::<módulo do usuário>`, spike C Q5) | gerados a partir de `prism_bevy_compat/src/wesl/templates/*.wesl.in` | §3.2–3.6 |

Os templates são texto com marcadores (`{{USER_MODULE}}`, `{{GEN_MODULE}}`, `{{VARYINGS_FIELDS}}`, `{{VARYINGS_PACK}}`/`{{VARYINGS_UNPACK}}`, `{{HAS_VERTEX_HOOK}}`) preenchidos em Rust por `prism_material::codegen` (testável na CPU). Um material sem `vertex()` nem `Varyings` usa os mesmos templates com os marcadores vazios. O módulo do usuário é carregado explicitamente com `asset_server.load` (spike C Q5).

### 3.2 Forward (`*_fragment.wesl`, também usado no deferred)

```wesl
@fragment
fn fragment(pin: PrismVertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let in = gen::to_bevy_vertex_output(pin);                  // reconstrói forward_io::VertexOutput (spike P3)
    @if(VISIBILITY_RANGE_DITHER) pbr_functions::visibility_range_dither(in.position, in.visibility_range_dither);
    gen::set_tag(pin);                                          // material::instance() (§4.4)
    let s = user::surface(compat::surface_input(in, is_front) /*, varyings */);
    var p = compat::pbr_input_from_surface(in, is_front, s, gen::params.flags, gen::params.alpha_cutoff);
    p.material.base_color = pbr_functions::alpha_discard(p.material.flags, p.material.alpha_cutoff, p.material.base_color);
    decal::clustered::apply_decals(&p);
    @if(PREPASS_PIPELINE)  { return deferred::functions::deferred_output(in, p); }
    var out: FragmentOutput;
    out.color = select(pbr_functions::apply_pbr_lighting(p), p.material.base_color, unlit(p));
    out.color = pbr_functions::main_pass_post_lighting_processing(p, out.color);
    @if(MATERIAL_OIT_ENABLED) { /* §3.5 */ }
    return out;
}
```

Funções do Bevy chamadas (caminhos 0.20.1): `bevy_pbr::render::pbr_fragment::pbr_input_from_vertex_output`, `bevy_pbr::render::pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing, visibility_range_dither, prepare_world_normal, winding_corrected_front_facing, calculate_tbn_mikktspace, apply_normal_mapping, calculate_view}`, `bevy_pbr::decal::clustered::apply_decals`, `bevy_pbr::ssao::utils::ssao_multibounce`, `bevy_pbr::render::pbr_lighting::perceptualRoughnessToRoughness`, `bevy_pbr::render::mesh_view_bindings::{view, globals, screen_space_ambient_occlusion_texture}`, `bevy_pbr::render::mesh_bindings::mesh`.

### 3.3 Vertex (`*_vertex.wesl`, um só para main, prepass, deferred e sombra)

- Entrada: `forward_io::Vertex` + `decompress_vertex` no main pass; `prepass::io::Vertex` + `decompress_vertex` no prepass (`@if(PREPASS_PIPELINE)`). Isso cobre os atributos comprimidos da 0.20 (A11).
- Morph e skinning: copiados de `render/mesh.wesl:10-60` (`morph::{morph_position, morph_normal, morph_tangent}`, `skinning::{skin_model, skin_normals}`). O `world_from_local` resultante vai no `VertexInput`.
- Chama `user::vertex(in[, &vary])` ou `default_vertex(in)`. Escreve `world_position`, `position = view_transformations::position_world_to_clip(..)`, normal/tangente/uv/cor conforme os defs do pipeline, `instance_index` e os varyings.
- **Motion vectors** (`MOTION_VECTOR_PREPASS`): chama o hook uma segunda vez com `mesh_functions::get_previous_world_from_local` e `time = globals.time - globals.delta_time` → `previous_world_position`. Resolve a pendência do spike C (vertex animado). Custo: o hook roda 2× só nesse prepass.
- **Normal no prepass só-de-profundidade/sombra:** o `specialize` acrescenta `ATTRIBUTE_NORMAL` na location 3 e o def `PRISM_PREPASS_NORMALS` (spike C), só quando o material tem `vertex()`.
- `cull_mode` em todos os passes no `specialize` (A3).

### 3.4 Prepass, sombra e deferred

| Pass | Shader | `Material::` | O que roda |
|---|---|---|---|
| Depth/normal/motion prepass | `prepass_vertex_shader` = vertex template; `prepass_fragment_shader` = `*_prepass.wesl` | `enable_prepass()` = `#[material(prepass = true)]` (padrão) | Com `PREPASS_FRAGMENT`: `surface()` → `prepass_alpha_discard` (sob `MAY_DISCARD`), normal por `compat::surface_world_normal`, motion vector por `pbr_prepass_functions::calculate_motion_vector`, `frag_depth` sob `UNCLIPPED_DEPTH_ORTHO_EMULATION`. Sem `PREPASS_FRAGMENT` (sombra de material masked): variante sem saída que só faz o discard (spike C). |
| Sombra | mesmos shaders do prepass (o Bevy usa o `PrepassPipeline` nas sombras, `prepass/mod.rs:624-662`) | `enable_shadows()` = `#[material(shadows = true)]` (padrão) | `vertex()` + discard se masked. |
| Deferred | `deferred_vertex_shader` = vertex template; `deferred_fragment_shader` = `*_fragment.wesl` com `PREPASS_PIPELINE` | `opaque_render_method()` | `deferred::functions::deferred_output(in, pbr_input)`. Bit a bit igual ao `StandardMaterial` no spike C. |

`opaque_render_method()`: `Auto` (respeita `DefaultOpaqueRendererMethod`), mas **`Forward`** se o material tem as features `transmission`, `subsurface` ou `anisotropy`, ou `#[material(render_method = Forward)]` (A12).

### 3.5 OIT

Igual ao `bevy_pbr/render/pbr.wesl`: com `MATERIAL_OIT_ENABLED`, `Blend` → `oit_draw(in.position, vec4(rgb * a, a))`; `Premultiplied`/`Add` → `oit_draw(in.position, color)` (o `premultiply_alpha` já premultiplicou); depois `discard`. Import: `bevy_core_pipeline::oit::draw::oit_draw`. `enable_oit()` = `#[material(oit = true)]` (padrão). A câmera precisa de `OrderIndependentTransparencySettings` e `Msaa::Off` (A5). `Multiply` continua no `Transparent3d` ordenado.

### 3.6 `specialize` gerado (Rust, em `prism_material`, via compat)

Na ordem: (1) defs `PRISM_*` do pass (§2.3) e `PRISM_GLOBALS_GROUP = 3` + `PRISM_GLOBAL_<NOME> = slot` (§5); (2) defs `STANDARD_MATERIAL_*` das features declaradas (e só com `VIEW_TRANSMISSION_TEXTURE` para a transmissão especular); (3) defs dos `#[variant]` a partir de `key.bind_group_data`; (4) `cull_mode` (a partir de `cull`, `double_sided` e `MeshPipelineKey::INVERT_CULLING`, como `pbr_material.rs:1600-1613`); (5) `depth_stencil`: `depth_write_enabled`, `depth_compare` (`depth_test = false` → `Always`; o Bevy usa Z invertido, `GreaterEqual`) e `bias.constant`; (6) layout de vértice com `NORMAL` no prepass quando há `vertex()`; (7) o hook `#[material(specialize = minha_fn)]` do usuário, por último.

### 3.7 Materiais que leem compute (`#[storage]`) e o grafo

- Cada **asset** de material com `#[storage]`/`#[storage_texture]` ganha uma entidade oculta (`MaterialConsumer<M>`, uma por `AssetId<M>`, criada/atualizada/removida por um sistema no `PostUpdate` antes de `PrismComputeSystems::Graph`) com `GpuConsumer { stage, reads }`. É uma entidade por material, não por mesh: 1000 rochas com o mesmo material são um nó do grafo.
- `stage = BeforePrepass` se o material tem prepass ou sombras (o `vertex()`/`surface()` rodam neles); senão `AfterPrepass` (só main pass). Pelas regras de inferência da Fase 2, um job **global** que escreve o buffer vai para `FrameStart` (antes de todas as câmeras e sombras).
- **Correção necessária (A9):** o executor `BeforePrepass` ganha `.before(per_view_shadow_pass::<false>)` e `.before(shared_shadow_pass::<false>)` (sistemas públicos, `bevy::pbr::*`), na compat (`prism_bevy_compat::schedule::shadow_passes()`), registrados em `prism_compute/src/render.rs`. Sem isso, um job **por câmera** que alimenta a geometria (grama) pode rodar depois das sombras. Verificado no código; **não verificado** em execução → teste de GPU na leva 3.
- **Desvio da proposta §3:** o culling da grama não pode ficar em `GpuStage::AfterPrepass` se a grama tem prepass ou sombras (o próprio prepass/sombra dela leria o buffer antes do culling). Duas opções documentadas: `BeforePrepass` (padrão do exemplo), ou `AfterPrepass` + `#[material(prepass = false, shadows = false)]` para occlusion culling com a depth.
- As sombras usam o buffer que o culling **da câmera** produziu: lâminas fora do frustum da câmera não projetam sombra. Documentar. **v0.3.2:** resolvido com o culling por cascata (`RunInShadowViews` + `GpuInstances::per_view`; ver "Desvios (v0.3.2)").

### 3.8 `GpuInstances` e `GpuMesh` com surface materials

- **`GpuMesh` (prism-qzi.26), recomendado pelo caminho do exemplo `compute_mesh` (A15):** `GpuMesh::new(capacity_vertices, capacity_indices, layout)` cria um `Mesh` `RENDER_WORLD` com o tamanho máximo; o Prism liga `MeshAllocatorSettings::extra_buffer_usages |= STORAGE`; um nó do grafo resolve, no render world, `MeshAllocator::mesh_vertex_slice/mesh_index_slice` e entrega ao kernel um binding `#[mesh(write)] out: GpuMeshBinding` (slab + `DataRanges`) com acesso de escrita a `GpuResource::Mesh(AssetId<Mesh>)` (variante nova no `prism_graph`). O desenho é um `Mesh3d` comum: qualquer material, PBR, prepass e sombras. Limites: contagem fixa (a cauda não usada recebe triângulos degenerados; **não** há contagem indireta neste caminho); AABB manual (`Aabb`) ou `NoFrustumCulling`; layout sem compressão. **Não verificado:** se o `MeshAllocator` preserva os dados de uma mesh só-render quando o slab é realocado (se não, o job tem de rodar de novo; usar `RerunOnRecovery` + um evento do Prism).
- **`GpuInstances` + `SurfaceMaterial` (grama):** **não** dá para usar o pipeline de mesh do Bevy. O `instance_index` builtin indexa `mesh[]` (`MeshUniform`); um draw com `instance_count = N` leria `mesh[i+1..]` de outras entidades, e o WGSL não tem `first_instance`. Recomendação: o `prism_instances` especializa o `MeshPipeline` com o layout do material no grupo 3, troca o grupo 2 pelo seu (`world_from_local`, flags e o buffer de instâncias) e compila os **mesmos** templates com `PRISM_GPU_INSTANCES` (o `compat` lê transform/flags do grupo do Prism em vez de `mesh[]`, e `SurfaceInput.instance_index` vira o índice da instância). Na v0.3: main pass apenas (item `Transparent3d` sem blend, como na Fase 2, recebendo luz e sombras com PBR completo), **sem** prepass e **sem** projetar sombra. Prepass/sombra (fases binned `Opaque3d`/`Shadow`) ficam num bead novo. **Não verificado**; é o maior risco da fase (R1). **v0.3.2 (prism-aov.22):** feito, com itens `NonMesh` nas fases binned `Shadow`/`Opaque3dPrepass`/`AlphaMask3dPrepass`/`Opaque3dDeferred`/`AlphaMask3dDeferred` (ver "Desvios (v0.3.2)").

## 4. `#[derive(SurfaceMaterial)]`

### 4.1 Atributos

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/rock.wesl",          // módulo do usuário (asset)
    model = Lit,                              // Lit | Unlit   (Custom: Fase 5)
    blend = Opaque,                           // Opaque | Masked(0.5) | AlphaBlend | Premultiplied | Additive | Multiply | AlphaToCoverage
    cull = Back,                              // Back | Front | None
    double_sided = false, fog = true,
    depth_write = true, depth_test = true, depth_bias = 0.0, sort_bias = 0.0,
    prepass = true, shadows = true, oit = true,          // por TIPO (A2)
    render_method = Auto,                     // Auto | Forward | Deferred
    features(clearcoat, anisotropy, transmission, subsurface),   // liga os STANDARD_MATERIAL_* (custo)
    globals(Weather),                         // MaterialGlobals ligados a este material (§5)
    contract = 1,
    name = "rock",                            // padrão: snake_case do tipo → prism_generated::rock
    specialize = my_specialize,               // opcional, roda por último
)]
struct Rock { .. }
```

| Atributo de campo | Tipo do campo | Gera |
|---|---|---|
| `#[param]` / `#[param(range = a..=b, ui = "slider")]` | `GpuLayout` + `UNIFORM_OK` (`f32`, `Vec2..4`, `LinearRgba` → `vec4`, `u32`, `Mat4`, structs `GpuType`) | campo no uniform `<Nome>Params` (binding 0); `range`/`ui` são metadados para o inspector (Fase 4) |
| `#[texture]`, `#[texture(srgb)]`, `#[texture(normal_map)]`, `#[texture(dim = "cube", sampler = "nearest")]` | `Handle<Image>` / `Option<Handle<Image>>` | `var <campo>: texture_2d<f32>` + `<campo>_sampler`; `Option` → def `HAS_<CAMPO>` e `FallbackImage`; `srgb`/`normal_map` só validam o formato (aviso) |
| `#[storage(read)]` | `GpuBuffer<T>` (`T: GpuType`) | `var<storage, read> <campo>: array<T>`; nó consumidor no grafo (§3.7) |
| `#[storage_texture(read)]` | `GpuTexture` | `texture_storage_2d<fmt, read>` (formato do reflection/atributo) |
| `#[variant]` | `bool`, enum `GpuEnum`, `u32` | shader def via `ShaderDefSource` (Fase 1): `@if(NOME)` / `constants::NOME`; entra na chave de specialize |
| `#[instance]` | qualquer `GpuType` | campo de `<Nome>Instance` (componente gerado, §4.4) |
| `#[blend]` | `Blend` | sobrescreve o `blend` do tipo por instância (`alpha_mode(&self)`) |
| sem atributo | qualquer | ignorado pela GPU (dados só da CPU) |

Escrita em storage a partir de um material (`#[storage(read_write)]`) não é suportada na v0.3 (vertex/fragment com escrita exigem features e quebram o batching); erro de compilação com sugestão.

### 4.2 O que o derive gera

Para `Rock` (§4.5):

```rust
// (oculto) struct-sombra; AsBindGroup do Bevy por delegação (spike P3)
#[derive(AsBindGroup)] #[bind_group_data(RockKey)]
struct __RockBindings {
    #[uniform(0)] params: RockParams,                 // GpuType gerado: campos #[param] + flags: u32 + alpha_cutoff: f32
    #[texture(1)] #[sampler(2)] albedo: Handle<Image>,
    #[texture(3)] #[sampler(4)] normal: Option<Handle<Image>>,
    #[texture(5)] #[sampler(6)] moss: Handle<Image>,
    #[storage(100, read_only)] instances: Handle<ShaderBuffer>,   // GpuComponentArray<RockInstance>
    #[storage(110, read_only)] g_weather: Handle<ShaderBuffer>,   // globals, slots 110..
}
#[derive(Clone, PartialEq, Eq, Hash)] struct RockKey { variants: u64 /* + cull, depth etc. */ }
impl AsBindGroup for Rock { /* delega para self.__bindings() */ }
impl bevy::pbr::Material for Rock { /* shaders gerados, alpha_mode, enable_*, opaque_render_method, depth_bias, specialize */ }
impl prism_material::SurfaceMaterial for Rock { const NAME: &str = "rock"; fn generated_module() -> String; fn templates() -> Templates; fn consumer(&self) -> Option<GpuConsumer>; .. }
#[derive(Component, Clone, Copy)] struct RockInstance { wetness: f32 }   // + impl GpuComponentArrayBuffer (QueryFilter = Changed<Self>)
```

Faixas de binding no grupo 3: **0–99** campos do usuário, na ordem de declaração (uniform em 0; textura e sampler consecutivos); **100** instâncias; **110–125** globals (na ordem de `globals(..)`). Registro: `app.add_surface_material::<Rock>()` (adiciona `MaterialPlugin<Rock>`, `GpuComponentArrayBufferPlugin<RockInstance>`, registra os módulos, carrega o módulo do usuário e liga a validação).

O módulo WESL gerado (`prism_generated::rock`):

```wesl
// GERADO — prism_generated::rock (não editar)
import game::rock::Wetness;   // se algum tipo vier de outro módulo GpuType
struct RockParams { tint: vec4<f32>, moss_amount: f32, alpha_cutoff: f32, flags: u32 }
struct RockInstance { wetness: f32 }

@group(constants::MATERIAL_BIND_GROUP) @binding(0)   var<uniform> params: RockParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)   var albedo: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2)   var albedo_sampler: sampler;
@if(HAS_NORMAL) @group(constants::MATERIAL_BIND_GROUP) @binding(3) var normal: texture_2d<f32>;
@if(HAS_NORMAL) @group(constants::MATERIAL_BIND_GROUP) @binding(4) var normal_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5)   var moss: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6)   var moss_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage, read> instances: array<RockInstance>;

var<private> __tag: u32;
fn instance() -> RockInstance { return instances[__tag]; }
fn instance_at(tag: u32) -> RockInstance { return instances[tag]; }

// IO dos templates (só quando há Varyings; campos do Bevy nas mesmas locations, spike P3)
struct PrismVertexOutput { /* ... */ }
```

O usuário faz `import prism_generated::rock as material;` (ou `import prism_generated::rock;` e `rock::params`). **Desvio de nome da proposta:** a proposta usa `import prism_generated::rock::material;`, o que exigiria um submódulo `material`; o WESL do Bevy 0.20 (wesl 0.6) não tem alias de módulo **verificado**, então a forma garantida é `import prism_generated::rock;` + `rock::params` (spike A). O `as` fica **não verificado**; se funcionar, vira a forma documentada.

`material::instance()` usa um `var<private>` que o template preenche antes de chamar `surface()`/`vertex()`. **Não verificado** (atribuir a um `var<private>` importado de outro módulo); fallback garantido: `instance_at(in.tag)` (o `SurfaceInput.tag` já existe).

### 4.3 Variantes e chave

`RockKey` = hash dos `#[variant]` + `HAS_*` + estado de render que muda o pipeline (cull, depth, blend). É o `AsBindGroup::Data` (`bind_group_data`), portanto `MaterialPipelineKey::bind_group_data` (`bevy_pbr/material.rs:488-491`); variante nova → `specialize` novo; variante já vista → pipeline em cache. Os defs entram no vertex **e** no fragment de todos os passes.

### 4.4 `#[instance]`

`RockInstance` é um componente que implementa `GpuComponentArrayBuffer` (A6) com `QueryFilter = Changed<Self>`, e o material liga o `GpuComponentArray<RockInstance>::buffer` no binding 100. O Bevy atribui o `MeshTag`; o template lê `mesh_functions::get_tag(instance_index)` e põe em `SurfaceInput.tag`/`__tag`. O batching não quebra (o mesmo material e o mesmo pipeline; provado o resultado no spike P3; o draw único é **não verificado**). Limitações herdadas do Bevy: um `GpuComponentArrayBuffer` por entidade; um `MeshTag` do usuário é sobrescrito com aviso; o buffer inteiro é reenviado quando qualquer instância muda (`ShaderBuffer` tem granularidade de asset). O Prism documenta isso e expõe `MeshTag` no `SurfaceInput.tag` para quem não usa `#[instance]`.

### 4.5 Exemplos completos

**Rocha com musgo** (prism-aov.18):

```rust
#[derive(GpuEnum, Clone, Copy, Default, PartialEq, Eq, Hash)] #[repr(u32)] #[gpu(module = "game::rock")]
enum Quality { Low, #[default] High }

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/rock.wesl", model = Lit, blend = Opaque)]
struct Rock {
    #[param] tint: LinearRgba,
    #[param(range = 0.0..=1.0, ui = "slider")] moss_amount: f32,
    #[texture(srgb)] albedo: Handle<Image>,
    #[texture(normal_map)] normal: Option<Handle<Image>>,
    #[texture(srgb)] moss: Handle<Image>,
    #[variant] triplanar: bool,
    #[variant] quality: Quality,
    #[instance] wetness: f32,
}

fn setup(mut commands: Commands, mut rocks: ResMut<Assets<Rock>>, assets: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>) {
    let m = rocks.add(Rock { tint: LinearRgba::WHITE, moss_amount: 0.6, albedo: assets.load("rock.ktx2"),
                             normal: Some(assets.load("rock_n.ktx2")), moss: assets.load("moss.ktx2"),
                             triplanar: true, quality: Quality::High, wetness: 0.0 });
    let mesh = meshes.add(Sphere::new(1.0).mesh().ico(4).unwrap());
    for i in 0..1000 {
        commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(m.clone()),
                        RockInstance { wetness: (i as f32 / 999.0) }, Transform::from_xyz(..)));
    }
}
// app.add_surface_material::<Rock>()
```

```wesl
// assets/materials/rock.wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::uv::triplanar_sample;
import prism_generated::rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    @if(TRIPLANAR)
    let base = triplanar_sample(rock::albedo, rock::albedo_sampler, in.world_position, in.world_normal, 4.0).rgb;
    @else
    let base = textureSample(rock::albedo, rock::albedo_sampler, in.uv).rgb;
    let up = saturate(in.world_normal.y);
    let moss = textureSample(rock::moss, rock::moss_sampler, in.uv).rgb;
    s.base_color = mix(base * rock::params.tint.rgb, moss, up * rock::params.moss_amount);
    let wet = rock::instance().wetness;            // fallback: rock::instance_at(in.tag).wetness
    s.roughness = mix(0.8, 0.2, wet);
    s.base_color *= mix(1.0, 0.6, wet);
    @if(HAS_NORMAL)
    s.normal = textureSample(rock::normal, rock::normal_sampler, in.uv).xyz * 2.0 - 1.0;
    return s;
}
```

**Grama 1M** (prism-aov.17):

```rust
#[gpu_type(module = "game::grass", auto_pad)] #[derive(Clone, Copy, Default)]
struct Blade { position: Vec3, height: f32, facing: f32, stiffness: f32 }

#[derive(MaterialGlobals, Resource, Default, Clone)]   // gera bevy_prism::globals::weather
struct Weather { wind_dir: Vec2, wind_strength: f32 }

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass_cull.wesl", entry = "cull", globals(Weather))]
struct CullGrass {
    #[storage(read)] all: GpuBuffer<Blade>,
    #[storage(write)] visible: GpuBuffer<Blade>,
    #[storage(read_write, atomic)] args: GpuBuffer<u32>,
    #[view] view: ViewBinding,                   // por câmera → PerView
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/grass.wesl", model = Lit, cull = None, double_sided = true,
           features(subsurface), globals(Weather))]
struct Grass {
    #[param] base: LinearRgba,
    #[param] tip: LinearRgba,
    #[storage(read)] blades: GpuBuffer<Blade>,
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut mats: ResMut<Assets<Grass>>, mut meshes: ResMut<Assets<Mesh>>) {
    let all = gpu.buffer(generate_blades(1_000_000));
    let visible = gpu.buffer_uninit::<Blade>(1_000_000);
    let args = gpu.indirect_buffer(vec![7u32, 0, 0, 0]);          // DrawIndirectArgs como u32
    commands.spawn((CullGrass { all: all.clone(), visible: visible.clone(), args: args.clone(), view: ViewBinding },
                    Dispatch::per_element(&all), GpuStage::BeforePrepass));   // §3.7: não AfterPrepass
    commands.spawn((Mesh3d(meshes.add(blade_mesh())),
                    MeshMaterial3d(mats.add(Grass { base: DARK_GREEN.into(), tip: LIME.into(), blades: visible.clone() })),
                    GpuInstances::indirect_at(&visible, &args, 4)));
}
```

```wesl
// assets/materials/grass.wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::globals::weather::weather;
import bevy_prism::noise::simplex2;
import bevy_prism::math::rotate_y;
import game::grass::Blade;
import prism_generated::grass;

struct Varyings { height01: f32 }

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    let b = grass::blades[in.instance_index];
    var out = default_vertex(in);
    let bend = simplex2(b.position.xz * 0.1 + weather.wind_dir * in.time) * weather.wind_strength;
    let h = in.local_position.y;
    out.world_position = b.position + rotate_y(in.local_position * vec3(1.0, b.height, 1.0), b.facing)
                       + vec3(weather.wind_dir.x, 0.0, weather.wind_dir.y) * bend * h * h;
    out.world_normal = rotate_y(in.local_normal, b.facing);
    (*v).height01 = h;
    return out;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    s.base_color = mix(grass::params.base.rgb, grass::params.tip.rgb, v.height01);
    s.roughness = 0.7;
    s.subsurface = 0.4;
    return s;
}
```

Com `GpuInstances`, o material roda no caminho instanciado (§3.8: sem prepass e sem sombra na v0.3). Para a grama projetar sombra, seria preciso o bead novo de fases binned.

**Água simples** (prism-aov.19):

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/water.wesl", model = Lit, blend = Opaque, features(transmission),
           prepass = false, shadows = false, render_method = Forward)]   // sem prepass: a depth lida é a do fundo, não a da água
struct Water {
    #[param] shallow: LinearRgba,
    #[param] deep: LinearRgba,
    #[param] wave_amp: f32,
    #[param] fade_distance: f32,
    #[texture] ripples: Handle<Image>,
}
// Câmera: DepthPrepass + Msaa::Off + Camera3d { screen_space_specular_transmission_steps: 1, .. }
```

```wesl
// assets/materials/water.wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::scene::{scene_depth_linear, fragment_depth_linear};   // parte mínima do bevy_prism::scene (prism-aov.19)
import bevy_prism::noise::fbm2;
import prism_generated::water;

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    let p = out.world_position.xz;
    let h = sin(p.x * 0.8 + in.time * 1.3) * cos(p.y * 0.6 + in.time) * water::params.wave_amp;
    out.world_position.y += h;
    // normal analítica das duas ondas (derivadas parciais)
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let depth = scene_depth_linear(in.frag_coord) - fragment_depth_linear(in.frag_coord);
    let fade = saturate(depth / water::params.fade_distance);
    s.base_color = mix(water::params.shallow.rgb, water::params.deep.rgb, fade);
    s.roughness = 0.05;
    s.metallic = 0.0;
    s.transmission = 1.0 - 0.7 * fade;
    s.ior = 1.33;
    s.thickness = 0.5;
    let r = textureSample(water::ripples, water::ripples_sampler, in.world_position.xz * 0.2 + in.time * 0.02).xy;
    s.normal = normalize(vec3(r * 2.0 - 1.0, 4.0));   // espaço tangente (padrão)
    return s;
}
```

`bevy_prism::scene::scene_depth_linear` usa `bevy_pbr::prepass::utils::prepass_depth` (exige `DEPTH_PREPASS` no main pass, `bevy_pbr/render/mesh.rs:3583`, `prepass/utils.wesl:3-9`) + `view_transformations`. Vive no compat (importa `bevy_pbr`). **Não verificado:** a transmissão especular com o `Material` próprio (só o caminho do `StandardMaterial` foi visto no código).

## 5. `MaterialGlobals` e a biblioteca WESL

### 5.1 `MaterialGlobals` (prism-aov.14)

```rust
#[derive(MaterialGlobals, Resource, Default, Clone)]
#[globals(name = "weather", immutable = false)]   // padrão: snake_case do tipo
struct Weather { wind_dir: Vec2, wind_strength: f32, wetness: f32, snow: f32 }

pub trait MaterialGlobals: Resource + Clone {
    const NAME: &'static str;               // "weather" → módulo bevy_prism::globals::weather, def PRISM_GLOBAL_WEATHER
    type Gpu: GpuType;                       // struct gerado com o layout WGSL (auto_pad)
    fn to_gpu(&self) -> Self::Gpu;
}
pub trait MaterialGlobalsAppExt { fn add_material_globals<G: MaterialGlobals>(&mut self) -> &mut Self; }
#[derive(Resource)] pub struct GlobalsBuffer<G> { pub buffer: GpuBuffer<G::Gpu> }   // um ShaderBuffer por tipo
```

- **Módulo gerado:** `bevy_prism::globals::weather` com o struct e `@group(constants::PRISM_GLOBALS_GROUP) @binding(constants::PRISM_GLOBAL_WEATHER) var<storage, read> weather: Weather;` (provado no spike P3).
- **Materiais:** `#[material(globals(Weather))]` liga o buffer no slot `110 + i` do grupo 3 e põe os dois defs no `specialize`. **Kernels:** `#[kernel(globals(Weather))]` usa o **grupo 2** (o 0 é do kernel, o 1 das views) e slots `0 + i`. Requer mudança no `prism_compute` (layout com grupo 2; a validação aceita bindings do grupo 2 que sejam globals declarados).
- **Por que opt-in por material, e não "em todos":** o layout do `AsBindGroup` é estático (`bind_group_layout_entries` sem acesso ao mundo), cada global é um storage buffer, e o WebGPU garante só 8 storage buffers por estágio. A validação por reflection acusa `import bevy_prism::globals::x` sem `globals(X)` no Rust, com a correção sugerida.
- **Upload:** um sistema no `PostUpdate` copia `to_gpu()` para o `ShaderBuffer` quando o recurso muda (`is_changed`, com comparação de bytes para não reenviar à toa). `immutable = true` → o recurso é inserido como imutável (0.19+) e o upload acontece uma vez. **Latência:** o valor posto até o `PostUpdate` do frame F é o que os kernels e materiais do render do frame F leem (nem antes, nem depois), com e sem pipelined rendering (`tests/globals.rs`, `globals_changed_every_frame_arrive_on_their_frame`, v0.3.2).
- **Grafo:** o buffer é escrito pela CPU; não é nó do grafo.
- **Por que storage e não uniform:** um `#[uniform]` do `AsBindGroup` copia os dados para dentro do bind group de cada material, e um global que muda todo frame (vento) forçaria refazer todos os bind groups. O handle de `ShaderBuffer` evita isso. Desvantagem: sem storage no fragment no WebGL2 (o Prism já exige compute; o WebGL2 fica sem `MaterialGlobals`, com erro claro).

### 5.2 Biblioteca `bevy_prism::*` (prism-aov.1, prism-aov.2)

Vive no `prism_shader` (`src/wesl/lib/*.wesl`), registrada pelo `PrismShaderPlugin`, sem dependências do Bevy: kernels e materiais importam igual. Tudo `f32`, sem `bool` em structs. Assinaturas (v1, estáveis com a mesma política da §2.4):

| Módulo | Funções |
|---|---|
| `bevy_prism::math` | `PI`, `TAU`, `HALF_PI`, `INV_PI`; `remap(x, a0, a1, b0, b1)`, `remap01`, `saturate3`; `rotate_x/y/z(p: vec3, a: f32) -> vec3`; `rotate2(p: vec2, a) -> vec2`; `quat_mul`, `quat_rotate(q: vec4, v: vec3)`, `quat_from_axis_angle`; `rotation_y(a) -> mat3x3`; `look_at(dir, up) -> mat3x3`; `inverse_lerp`, `smootherstep` |
| `bevy_prism::random` | `pcg(v: u32) -> u32`, `pcg2d(v: vec2<u32>)`, `pcg3d(v: vec3<u32>)`, `xxhash32(v: u32) -> u32`, `xxhash32_2(v: vec2<u32>)`; `rand_f32(seed: ptr<function, u32>) -> f32` (avança o estado), `hash_f32(v: u32) -> f32`, `hash21(p: vec2<f32>) -> f32`, `hash22`, `hash33`; `rand_unit_sphere(seed: ptr<function, u32>) -> vec3`, `rand_unit_disk`, `rand_cosine_hemisphere(n, seed)` |
| `bevy_prism::color` | `srgb_to_linear(c: vec3)`, `linear_to_srgb`; `linear_to_oklab`, `oklab_to_linear`, `oklch`↔`oklab`; `rgb_to_hsv`, `hsv_to_rgb`; `luminance(c: vec3) -> f32` (Rec. 709); `blackbody(kelvin: f32) -> vec3` (aproximação analítica, linear) |
| `bevy_prism::noise` | `value2/3`, `perlin2/3/4`, `simplex2/3/4` (gradiente em `[-1,1]`), `worley2/3 -> vec2` (F1, F2), `fbm2/3(p, octaves: i32, lacunarity, gain)`, `ridged2/3`, `curl2(p) -> vec2`, `curl3(p) -> vec3`, `domain_warp2(p, amount)`; todas determinísticas (hash do `random`, sem textura) |
| `bevy_prism::sdf` | primitivas `sd_sphere`, `sd_box`, `sd_round_box`, `sd_capsule`, `sd_torus`, `sd_cylinder`, `sd_plane`; ops `op_union`, `op_subtract`, `op_intersect`, `op_smooth_union(a, b, k)`, `op_smooth_subtract`, `op_smooth_intersect`, `op_round`, `op_onion`; `sdf_normal` (por diferenças centrais; como o WGSL não tem ponteiro de função, ela é um **template** de 6 linhas que o usuário copia, documentado; ou `sdf_normal_from_samples(d_px, d_nx, d_py, d_ny, d_pz, d_nz, eps)`) |
| `bevy_prism::uv` | `triplanar_weights(n, sharpness) -> vec3`; `triplanar_sample(t: texture_2d<f32>, s: sampler, p: vec3, n: vec3, sharpness) -> vec4` (textura como parâmetro de função: permitido pelo WGSL para `texture_2d`/`sampler`); `triplanar_normal(..)` (whiteout blend); `parallax_offset(uv, view_ts: vec3, height: f32, scale: f32) -> vec2` (offset simples) e `parallax_occlusion(t, s, uv, view_ts, scale, steps: i32) -> vec2`; `flipbook_uv(uv, frame: f32, cols: u32, rows: u32) -> vec2`, `flipbook_blend(..) -> vec4`; `polar(uv, center) -> vec2`, `rotate_uv(uv, center, angle)`, `tile_uv(uv, tiles)` |

`textureSample` só pode ser chamado em controle uniforme e no fragment: `triplanar_sample`/`parallax_occlusion` documentam isso, e cada um tem uma versão `*_level`/`*_grad` para vertex/compute.

## 6. Golden tests (prism-aov.16)

### 6.1 API (`prism_test`)

```rust
pub enum PreviewScene { Sphere, SpheresRow, MaskedChecker, OitStack, Floor }  // cenas fixas, luzes com sombra
pub struct PreviewSettings { pub size: UVec2 /* 256x256 */, pub msaa: Msaa /* Off */, pub prepass: PrepassSet,
                             pub deferred: bool, pub oit: bool, pub tonemapping: Tonemapping /* None */, pub frames: u32 /* espera */ }
impl GpuTestContext {
    pub fn add_surface_material<M: SurfaceMaterial>(&mut self) -> &mut Self;
    pub fn render_material_preview<M: Material>(&mut self, mat: M, scene: PreviewScene) -> Image;
    pub fn render_preview_with(&mut self, scene: PreviewScene, settings: &PreviewSettings, spawn: impl FnOnce(&mut World, &PreviewAnchors)) -> Image;
    pub fn assert_golden(&self, name: &str, img: &Image, tol: Tolerance);           // compara com o arquivo
    pub fn assert_images_match(&self, a: &Image, b: &Image, tol: Tolerance) -> ImageDiff; // diferencial
}
pub enum Tolerance { Exact, MaxDiff { max: u8, mean: f32 }, Outliers { threshold: u8, max_fraction: f32 }, Perceptual(f32) }
pub struct ImageDiff { pub max: u8, pub mean: f32, pub over_2: u32, pub over_8: u32, pub total: u32 }
```

- **Render headless:** `GpuTestContext` (já sem janela e sem pipelined rendering) + câmera `RenderTarget::Image(Image::new_target_texture(w, h, Rgba8UnormSrgb))` + `Screenshot::image(handle)` com observer `ScreenshotCaptured` (o padrão de `prism_instances/tests/gpu_instances.rs:385`). Espera os pipelines com `update_until(|w| pipelines_ready)` em vez de tempo fixo; mínimo de 3 frames depois de prontos (sombras e SSAO estáveis).
- **PNG:** dev-dependency `image` (`png`) na `prism_test`; o Bevy do workspace não liga a feature `png`.

### 6.2 Dois tipos de teste

1. **Diferencial (oráculo principal, roda em qualquer GPU):** o mesmo frame com `StandardMaterial` e com o `SurfaceMaterial` equivalente; `assert_images_match`. Cada teste tem um **controle** que **tem** de falhar (por exemplo, o mesmo material com `NotShadowCaster`), para provar que a comparação enxerga a diferença (modelo do spike C).
2. **Arquivo (regressão entre versões do Bevy):** `assert_golden` contra `crates/<crate>/tests/golden/<adapter>/<nome>.png`, sendo `<adapter>` o slug do `adapter_name()`. Sem arquivo: grava e imprime `SKIP (golden criado)`; `PRISM_UPDATE_GOLDEN=1` regrava. Com `PRISM_GOLDEN_STRICT=1` (CI), arquivo ausente vira falha. Arquivos ≤ 64 KB (256², PNG).

### 6.3 Tolerâncias

| Caso | Tolerância | Origem |
|---|---|---|
| Prism vs `StandardMaterial`, forward/MSAA/OIT/masked | `MaxDiff { max: 3, mean: 0.05 }` | spike C: 1–2/255 |
| Prism vs `StandardMaterial`, deferred | `MaxDiff { max: 1, mean: 0.01 }` | spike C: 0/255 |
| Prism forward vs Prism deferred (critério do prism-aov.6) | `Outliers { threshold: 8, max_fraction: 0.005 }` | quantização do G-buffer (8 bits sRGB, normal octaédrica); **não verificado** |
| `vertex()` vs deslocamento na CPU | `Outliers { threshold: 8, max_fraction: 0.0 }` + `over_2 ≤ 0,01 %` | spike C: 3 px de 256k com 6/255 |
| Controle (tem de diferir) | `over_8 ≥ 1 %` dos pixels | spike C: 5–6 % |
| Golden de arquivo, mesma máquina | `MaxDiff { max: 2, mean: 0.02 }` | |
| Golden de arquivo, outro adapter | não comparado (diretório por adapter) | drivers diferentes |
| Biblioteca WESL (kernels de teste vs Rust) | hash/`pcg`/`xxhash`: igualdade exata em `u32`; `color`/`math`: erro abs ≤ 1e-5; `noise`/`sdf`: ≤ 1e-4 | CPU de referência em `prism_shader/tests/lib_reference.rs` |

`Perceptual(p)` = `Outliers { threshold: 8, max_fraction: p }` (a proposta §14 usa `perceptual(0.01)`; esta é a definição).

### 6.4 Matriz mínima (critério do bead)

Lit opaco (forward), Lit + SSAO + normal prepass, MSAA 4x, masked (com sombra do xadrez), deferred, OIT (`Blend` e `Premultiplied` sobrepostos), Unlit, `vertex()`, `#[instance]` (3 cores, 1 material), `#[variant]` (as duas variantes ≠ e cada uma = sua referência), clearcoat (feature), `GpuMesh` (pixels), grama instanciada (pixels, não golden).

## 7. Levas de implementação

Princípio: cada leva tem donos por **crate/arquivo**, para agentes paralelos sem conflito; as interfaces entre eles são as desta doc. Arquivos partilhados (`lib.rs`, `plugin.rs`) recebem só uma linha `mod`/`add_plugins` por dono, combinada no fim da leva.

| Leva | Agente | Beads | Arquivos (dono) | Depende de |
|---|---|---|---|---|
| **0** | Contrato | prism-aov.3 | `docs/surface-contract.md`; `prism_material/src/wesl/surface.wesl`; `prism_material/src/contract.rs` (registro do módulo) | — |
| **1** | Templates | prism-aov.4, prism-aov.5, prism-aov.6, prism-aov.7 | `prism_bevy_compat/src/material.rs` (reexports: `Material`, `MaterialPipeline`, `MaterialPipelineKey`, `MeshPipelineKey`, `StandardMaterialFlags`, `MaterialPlugin`, `OpaqueRendererMethod`, `GpuComponentArray*`, `ShaderBuffer`, `AsBindGroup` e amigos); `prism_bevy_compat/src/wesl/{compat.wesl, templates/*.wesl.in}`; `prism_material/src/codegen/` (preenchimento dos templates); um **material de referência escrito à mão** (sem derive) em `prism_material/tests/` | Leva 0 |
| 1 | Biblioteca | prism-aov.1, prism-aov.2 | `prism_shader/src/wesl/lib/*.wesl`, `prism_shader/src/library.rs`, `prism_shader/tests/lib_*.rs` | — |
| 1 | Golden | prism-aov.16 (parte 1: harness) | `prism_test/src/golden.rs`, `prism_test/src/preview.rs` (cenas com `StandardMaterial`) | — |
| 1 | Globals | prism-aov.14 | `prism_material/src/globals.rs`, `prism_macros/src/globals.rs`, `prism_compute` (grupo 2 do kernel: `kernel.rs`/`render.rs`, só o necessário) | — |
| **2** | Derive | prism-aov.8, prism-aov.9, prism-aov.10, prism-aov.12 | `prism_macros/src/surface_material.rs`; `prism_material/src/{material.rs, specialize.rs, plugin.rs}` | Leva 1 (Templates, Globals) |
| 2 | Vertex | prism-aov.11 | `prism_material/src/codegen/{vertex.rs, varyings.rs}` (reflection do `Varyings`/`vertex()`), `templates/vertex.wesl.in` | Leva 1 (Templates) |
| 2 | GpuMesh | prism-qzi.26 | `prism_instances/src/mesh.rs`, `prism_bevy_compat/src/mesh_render.rs` (`MeshAllocatorSettings`, slices), `prism_graph` (`GpuResource::Mesh`) | — (só Fase 2) |
| **3** | Grafo | prism-aov.15 + arestas de sombra (A9) | `prism_material/src/consumer.rs`; `prism_bevy_compat/src/schedule.rs` (`shadow_passes()`); `prism_compute/src/render.rs` (2 linhas) + teste de GPU | Leva 2 (Derive) |
| 3 | Instância | prism-aov.13 | `prism_material/src/instance.rs`; `prism_macros/src/surface_material.rs` (só a parte `#[instance]`, depois do Derive) | Leva 2 (Derive) |
| 3 | Instanciado | bead novo "GpuInstances + SurfaceMaterial" (parte do prism-aov.17) | `prism_instances/src/surface.rs`, `prism_bevy_compat/src/wesl/compat.wesl` (`@if(PRISM_GPU_INSTANCES)`, combinado com o dono dos Templates) | Leva 2 (Derive, Vertex) |
| 3 | Golden | prism-aov.16 (parte 2: matriz §6.4) | `prism_material/tests/golden_*.rs` | Leva 2 |
| **4** | Exemplos | prism-aov.17, prism-aov.18, prism-aov.19 | `bevy_prism/examples/{grass, rock, water}.rs` + `assets/materials/*.wesl`; `bevy_prism::scene` mínimo no compat (água) | Levas 1–3 |
| 4 | Marco | prism-aov.20 | `CHANGELOG`, README, `docs/guide/materials.md`, tag local `v0.3.0` | tudo |

Grafo de beads existente (conferido com `bd show`): aov.3 → aov.4 → {aov.5, aov.6, aov.7, aov.8, aov.11}; aov.8 → {aov.9, aov.10, aov.12, aov.13, aov.15, aov.16}; aov.1 → aov.2 → aov.18; aov.14, aov.15, aov.11, qzi.8, qzi.10 → aov.17; aov.10, aov.11 → aov.19. As levas respeitam essas arestas. **Sugestões de ajuste nos beads** (não feitas):
- separar o prism-aov.16 em "harness" (sem depender do aov.8) e "matriz";
- criar "GpuInstances + SurfaceMaterial (caminho instanciado, main pass)" bloqueando o aov.17;
- criar "GpuInstances surface: prepass e sombras (fases binned)" para depois da v0.3;
- criar "Executor BeforePrepass antes dos shadow passes (A9)" bloqueando o aov.15;
- trocar o critério do aov.6 para "deferred Prism = deferred Standard (≤ 1/255); forward vs deferred dentro de `Outliers(8, 0,5 %)`";
- trocar o critério do aov.17 "1M a 60 fps" para incluir a configuração (M4 Pro, 1280×720, sem sombra da grama).

## 8. Riscos e perguntas em aberto

| # | Risco / pergunta | Impacto | Recomendação |
|---|---|---|---|
| R1 | **`GpuInstances` com surface material não cabe no pipeline de mesh do Bevy** (`instance_index` indexa `mesh[]`; sem `first_instance` no WGSL). | Alto (demo da grama) | Caminho próprio no `prism_instances` reaproveitando o `MeshPipeline::specialize` + layout do material + templates com `PRISM_GPU_INSTANCES`; v0.3 só no main pass. Fazer um spike curto (1 dia) no começo da leva 3. **Não verificado.** |
| R2 | Executor `BeforePrepass` não está ordenado contra os shadow passes (A9). | Alto (bug silencioso de ordem) | Arestas `.before(per_view_shadow_pass::<false>)`/`shared_shadow_pass::<false>` na compat + teste de GPU com shuffle (`prism_test/shuffle`). |
| R3 | O `compat` cresce com as features (SSAO, anisotropia, transmissão, decals, dither, skinning/morph, motion vectors) e precisa ser revisto a cada Bevy. | Médio | Tudo num arquivo (`compat.wesl` + templates), com um golden diferencial por feature. Meta: ≤ 400 linhas WESL. Upstream: RFC do "surface hook" (prism-blr.4). |
| R4 | `var<private>` importado para `material::instance()`; `import … as` no WESL do Bevy. | Baixo | Testar na leva 2; se falhar, documentar `instance_at(in.tag)` e `import prism_generated::rock;`. |
| R5 | Limite de 8 storage buffers por estágio no WebGPU: `#[storage]` + instâncias + globals + os do Bevy no fragment (luzes clusterizadas, OIT). | Médio | Validar no `add_surface_material` contra `GpuCapabilities::max_storage_buffers_per_stage` com erro claro; globals opt-in por material. Contar os do Bevy por câmera: **não verificado**. |
| R6 | Sem bindless: materiais diferentes (assets diferentes) não entram no mesmo multi-draw. | Baixo/Médio | Aceito na v0.3. Mesmo material + `#[instance]` cobre o caso "mil rochas". Bindless opt-in (`#[material(bindless)]`, só texturas + uniform via `binding_array`) para a Fase 4, com acessores gerados que escondam o `@if(BINDLESS)`. |
| R7 | `GpuComponentArrayBuffer` reenvia o buffer inteiro quando uma instância muda e varre as entidades alteradas; o `MeshTag` do usuário é sobrescrito. | Baixo | Documentar; `Changed<Self>` no filtro; aviso do próprio Bevy. Para instâncias que mudam todo frame em massa, recomendar um `#[storage]` escrito por compute. |
| R8 | Motion vectors com `vertex()` dependente do tempo: chamar o hook 2× pode divergir se o hook usar dados que não têm "frame anterior" (buffers de compute). | Baixo | Documentar; buffers de compute com `DoubleBuffer` dão o estado anterior. |
| R9 | `GpuMesh` sobre os slabs do `MeshAllocator`: os dados podem se perder se o slab for realocado; sem contagem indireta. | Médio | Verificar na leva 2 (teste: adicionar meshes depois de gerar); se se perderem, reexecutar o job no evento de realocação. Contagem indireta só pelo caminho `GpuInstances`. |
| R10 | `#[material(shadows/prepass)]` por tipo (A2): um material com `blend` por instância não tem prepass/sombra corretos se misturar opaco e transparente. | Baixo | O Bevy já filtra as fases por `alpha_mode`; documentar `NotShadowCaster`. |
| R11 | Golden de arquivo depende do adapter; CI sem GPU. | Médio | Oráculo diferencial como teste principal; arquivos por adapter; lavapipe/WARP no CI fica para quando houver CI. |
| R12 | Transmissão especular (água) com `Material` próprio e `Transmissive3d`. | Médio | Teste diferencial dedicado na leva 3 contra um `StandardMaterial` com `specular_transmission`. **Não verificado.** |
| P1 | O `Surface.reflectance` deve virar `vec3` (tint especular do Bevy 0.20)? | — | Não no v1; acrescentar `specular_tint: vec3<f32>` num v1.x se for pedido. |
| P2 | Distinguir sombra de depth prepass no `surface()`/`vertex()` (LOD de sombra)? | — | Fora do v1 (não há def no Bevy); talvez via `MeshPipelineKey` no `specialize` (**não verificado**). |
| P3 | O backend `ExtendedMaterial<StandardMaterial, _>` (spike C) continua útil? | — | Não na v0.3: o `Material` próprio é o único backend. Reavaliar se alguém pedir para misturar com campos do `StandardMaterial`. |

## 9. Como reproduzir o spike P3

```bash
df -h ~                                   # ≥ 6 GB livres
cd spikes
export CARGO_TARGET_DIR=../target/spikes3 CARGO_INCREMENTAL=0
cargo run -p spike_p3_material            # PASS spike_p3_material
```

## Desvios (Leva 0–1)

Feito em 2026-11-25: prism-aov.3 (contrato), prism-aov.24 (harness golden), prism-aov.4 (forward), prism-aov.5 (prepass/sombra), prism-aov.6 (deferred), prism-aov.7 (OIT). `./scripts/check.sh` verde; `boids` e `particles` (release, `PRISM_EXIT_AFTER=300`) imprimem PASS.

### Resultados medidos (M4 Pro, Metal, 256×256)

Todos os diferenciais Prism vs `StandardMaterial` deram **0/255** (bit a bit): forward, MSAA 4x, depth+normal+motion prepass + SSAO, masked (sombras e prepass+SSAO), deferred (opaco e masked), OIT (`Blend`, `Premultiplied`, `Add` e misturados), hook `vertex()` identidade. Prism forward vs Prism deferred na mesma câmera: max 4/255, 0,175 % > 2, **0 % > 8** (critério `Outliers(8, 0,5 %)`). Controles: sem sombra 6,4 % > 8; masked vs sólido 12,7 %; OIT vs transparência ordenada 3,6 %; opacidade diferente 11,4 %. Golden de arquivo: 0/255 em 3 execuções seguidas (harness e materiais).

### Contrato (`crates/prism_material/src/wesl/surface.wesl`, `docs/surface-contract.md`)

- Acrescentada `local_to_world_tangent(in, t)` (usada por `default_vertex`).
- `default_surface().clearcoat_roughness = 0.5` (o `StandardMaterial::default()` do Rust); o `standard_material_new()` do WESL usa 0.0. Só importa com a feature `clearcoat`.
- `SurfaceInput.instance_index = 0` e `tag = mesh_functions::get_tag(..)` para meshes comuns (o caminho `GpuInstances` é da leva 3).

### Templates e compat (`crates/prism_bevy_compat/src/{material.rs, wesl/}`)

- Os templates **não importam** o módulo do usuário nem o gerado: usam caminhos qualificados em linha (`package::materials::rock::surface(..)`, `prism_generated::rock::params.flags`). Evita o choque de nomes entre `package::materials::rock` e `prism_generated::rock` (o exemplo da §4.5 teria os dois como `rock`) e entre o `vertex()` do usuário e o entry point.
- Marcadores: `{{MATERIAL_NAME}}`, `{{USER_MODULE}}`, `{{GEN_MODULE}}`, `{{HAS_VERTEX_HOOK}}` e as seções `{{#VERTEX_HOOK}}…{{/VERTEX_HOOK}}` / `{{^VERTEX_HOOK}}…{{/VERTEX_HOOK}}`. **Ainda não:** `{{VARYINGS_*}}` e o `PrismVertexOutput` (prism-aov.11).
- Sem hook, o vertex template repete o `mesh.wesl`/`prepass.wesl` do Bevy (não passa pelo `default_vertex`); por isso dá 0/255. Com hook, monta o `VertexInput` (`normal_from_local` do `MeshUniform` ou `inverse_transpose_3x3m` com skinning), chama o `vertex()` e aplica o sinal do determinante ao `w` da tangente. No motion-vector prepass o hook roda de novo com a matriz anterior e `time - delta_time`.
- **Ainda não:** o atributo `NORMAL` no prepass só-de-profundidade/sombra para o hook (`PRISM_PREPASS_NORMALS`, §3.3). Hoje, nesses passes, o hook recebe `local_normal = (0,1,0)`. Fica para o prism-aov.11.
- `compat::surface_input` recebe também `flags` (double-sided corrige a normal da face de trás).
- O normal prepass grava a normal **sem normalizar** (`compat::surface_prepass_normal`), como o `pbr_prepass.wesl`. Com a normal normalizada, prepass+SSAO dava 4/255 em 16 pixels.
- `Unlit` (cor + emissivo) e as features (`clearcoat`, `anisotropy`, `transmission`, `subsurface`) já estão mapeadas no `compat`. Não há teste diferencial e o `specialize` ainda não põe os defs `STANDARD_MATERIAL_*` (leva 2).

### `prism_material`

- `codegen` (`SurfaceTemplateSpec`, `generate`/`fill`, `insert_templates`, `SurfaceTemplatesAppExt::add_surface_templates`). Os handles dos shaders gerados são UUIDs estáveis, derivados do nome (`template_handle`), para os `Material::*_shader()` (sem `&self`). O módulo do usuário é carregado pelo `AssetServer` e guardado em `SurfaceUserModules`.
- `specialize.rs` antecipado da leva 2, porque o material escrito à mão precisa dele. Faz só os passos (1) defs `PRISM_FORWARD/DEFERRED/PREPASS/OIT`, (4) `cull_mode` em todos os passes e (5) `depth_bias`. Ficam para a leva 2: globals, `STANDARD_MATERIAL_*`, variantes, `depth_write`/`depth_compare`, layout de vértice e o hook do usuário.
- O `PrismMaterialPlugin` registra `bevy_prism::surface` e `bevy_prism::compat` e entrou no `PrismPlugins`. Reexport: `bevy_prism::material`.
- O material de referência à mão está em `crates/prism_material/tests/surface_reference.rs` (`RefMat`, `RefMatHook`), e o módulo do usuário em `assets/materials/ref_surface.wesl`.

### Golden (`crates/prism_test/src/{golden.rs, preview.rs}`)

- Os renders devolvem `Rgba8Image` (RGBA8 sem padding), não `Image`. `assert_golden`/`assert_images_match` recebem um nome. `assert_images_differ` foi acrescentado para os controles. `add_surface_material` fica para a leva 2, porque depende do trait `SurfaceMaterial`.
- PNG pelo crate `png` direto: ligar a feature `png` do `image` recompilaria o Bevy inteiro.
- A espera é a fila do `PipelineCache` vazia por 4 frames seguidos (mínimo de 6), mais `frames` (3), e a captura só vale quando duas capturas seguidas são iguais. Um pipeline em `Err` entra em pânico com a mensagem.
- `PreviewScene::MaskedChecker` tem a mesma geometria do `SpheresRow`; a máscara é a textura `PreviewAnchors::checker`. `row_materials(..)` dá os três `StandardMaterial` do spike C.
- A câmera usa `DebandDither::Disabled`. Falhas gravam a imagem obtida e a diferença ×16 em `target/prism/golden/<adapter>/`.
- Goldens no repo: `crates/prism_test/tests/golden/apple_m4_pro_metal/` (6) e `crates/prism_material/tests/golden/apple_m4_pro_metal/` (8), ≤ 27 KB cada.

### Fronteira (`crates/prism_bevy_compat/tests/boundary.rs`)

- Proibidos fora da compat (§1): `bevy::pbr::{MaterialPipeline, MaterialPipelineKey, MeshPipelineKey, StandardMaterialFlags}` e `bevy::render::gpu_component_array_buffer`. A allowlist continua vazia.
- Teste novo de WESL: fora da compat, nenhum `.wesl`/`.wgsl`/`.wesl.in` em `src/`, `assets/` ou `tests/` cita `bevy_pbr::` ou `bevy_core_pipeline::`.

## Desvios (Leva 1–2)

Feito em 2026-11-25: prism-aov.1 (biblioteca `math`/`random`/`color`), prism-aov.14 (`MaterialGlobals`), prism-aov.8 (`#[derive(SurfaceMaterial)]`), prism-aov.9 (`#[variant]`), prism-aov.10 (blend e estado de render), prism-aov.12 (Unlit) e o exemplo `surface_basic` (`docs/img/phase-3/surface_basic.jpg`). `./scripts/check.sh` verde; `boids`, `particles` e `surface_basic` (release, `PRISM_EXIT_AFTER=300`) imprimem PASS.

### Resultados medidos (M4 Pro, Metal, 256×256)

- **Biblioteca** (`crates/prism_shader/tests/lib_{math,random,color}.rs`, kernel vs CPU): `math` erro máx. 1,2e-6; `color` 2,0e-6; `random`: hashes (`pcg*`, `xxhash32*`, `hash*`, `rand_f32`) iguais bit a bit, amostragem 8,6e-7. Tudo dentro de 1e-5 (§6.3).
- **Derive** (`crates/prism_material/tests/surface_derive.rs`): o `DerivedRef` (equivalente derivado do `RefMat` escrito à mão) dá **0/255** contra o `StandardMaterial` e é **bit a bit igual** (`Tolerance::Exact`) aos goldens do material à mão: `prism_forward`, `prism_prepass_ssao`, `prism_masked_shadows`, `prism_deferred`, `prism_oit_{blend,premultiplied,add}`. Também 0/255 contra o Standard: MSAA 4x; todos os `Blend` com transparência ordenada (`AlphaBlend`, `Premultiplied`, `Additive`, `Multiply`) e `AlphaToCoverage` com MSAA; `cull = Front` com prepass + SSAO; `#[texture]` masked pelo alpha do xadrez (main pass, prepass, sombras) e as duas variantes do `#[variant]`; `model = Unlit`; `globals(Tint)` + `#[storage(read)]`. Controles que têm de diferir: `AlphaBlend` vs `Additive`/`Multiply`, `Front` vs `Back`, variante com vs sem textura, Unlit vs Lit, global alterado em runtime.
- **Globals em kernel** (`crates/prism_material/tests/globals.rs`): o kernel lê `Weather` e vê a mudança do recurso no frame seguinte.

### Biblioteca (`crates/prism_shader/src/{library.rs, wesl/lib/*.wesl}`)

- Registrada pelo `PrismShaderPlugin` (`library::register_library`). Só `math`, `random` e `color` (o `noise`/`sdf`/`uv` é o prism-aov.2).
- Convenções fixadas: quaternions `vec4` xyzw (= glam); `rotate_*` de mão direita (= `Quat::from_rotation_*`); `look_at(dir, up)` devolve as colunas (direita, cima, frente) e leva +Z local para `dir`; `rand_unit_sphere` amostra a **superfície**; `hash*` de `f32` usam os bits (`bitcast`); `[0, 1)` com 24 bits. `blackbody` é a aproximação de Tanner Helland no sRGB, convertida para linear. Acrescentados `cbrt`, `u32_to_unit` e `xxh_finalize` (públicos, fora da tabela da §5.2).
- O teste do Oklch compara o matiz como comprimento de arco `C·Δh` (o matiz é indefinido nos cinzas e mal condicionado com pouco croma).

### `MaterialGlobals` (`crates/prism_gpu/src/globals.rs`, `crates/prism_macros/src/globals.rs`)

- **Mora no `prism_gpu`**, não no `prism_material`: o `prism_compute` (kernels) não pode depender do `prism_material`. `prism_material::globals` e o `prelude` reexportam.
- O trait exige `Default` (`add_material_globals` insere o recurso se faltar). O buffer é um `ShaderBuffer` num **handle estável** derivado do nome (`globals_handle::<G>()`), então o `AsBindGroup` do material e os recursos do kernel o ligam sem acesso ao `World`. `add_material_globals` é idempotente e é chamado sozinho por `add_surface_material` e `add_kernel`.
- `#[globals(immutable)]` só não instala o sistema de upload (não usa o recurso imutável do Bevy).
- O derive declara o struct GPU (mesmo nome no WGSL, `#[gpu_type(auto_pad)]`) num módulo filho com `use super::*`: o tipo tem de estar num módulo, não dentro de uma função.
- **Kernels: `@group(0)`, não o grupo 2.** `#[kernel(globals(G))]` acrescenta um binding de storage só leitura no slot seguinte aos campos, com `KernelBinding::external = true` (entra no layout, não no módulo `prism_generated::<kernel>`), e põe `PRISM_GLOBALS_GROUP = 0`. Evitou mexer no layout/executor do `prism_compute`.

### `#[derive(SurfaceMaterial)]` (`crates/prism_macros/src/surface_material.rs`, `crates/prism_material/src/{material.rs, plugin.rs, specialize.rs}`)

- Gera, num módulo oculto `__prism_surface_<nome>` (`use super::*`): `<Tipo>Params` (`#[gpu_type(auto_pad, uniform)]`: os `#[param]` + `alpha_cutoff` + `flags`), o struct-sombra `Bindings` (`#[derive(AsBindGroup)]` do Bevy, por delegação como no spike P3) e a chave `Key`. Registro: `app.add_surface_material::<M>()` (`SurfaceMaterialAppExt`).
- **A chave guarda os valores, não um hash:** `Key { state: SurfaceRenderState, has: u32 /* bits HAS_* */, <campos #[variant]> }`. O `specialize` (sem `&self`) precisa reconstruir os defs. Os tipos de `#[variant]` precisam de `Clone + Eq + Hash`. O blend por instância não entra na chave (o Bevy já o põe na do mesh).
- `Option<Handle<Image>>`: o binding é **sempre** declarado (o `AsBindGroup` liga a `FallbackImage`); `HAS_<CAMPO>` só informa o shader. O `@if(HAS_X)` na declaração (§4.2) não é usado.
- O hook `vertex()` é detectado por **varredura do texto** do módulo do usuário (`fn vertex(` fora de comentários) quando ele carrega ou muda (`AssetEvent<Shader>`), e os templates são regerados (`SurfaceHooks`). Não há validação por reflection (bindings, `import bevy_prism::globals::x` sem `globals(X)`): fica para a leva 3.
- `SurfaceRenderState` ganhou `depth_write` (só desliga; o Bevy já desliga nos transparentes) e `depth_compare` (`depth_test = false` → `Always`). `sort_bias` = `Material::depth_bias`. As features põem os defs `STANDARD_MATERIAL_*` só no fragment, como o `StandardMaterial`; não há teste de GPU delas ainda.
- Aceitos e ignorados: `#[param(range, ui)]` (inspetor, Fase 4), `#[texture(srgb, normal_map, sampler = ..)]`. `#[texture(dim = "cube" | "3d" | "2d_array")]` funciona.
- `#[storage(read)] GpuBuffer<T>` liga o buffer (`var<storage, read> x: array<T>`), mas **sem** o nó consumidor no grafo (prism-aov.15). `#[instance]` é erro de compilação com a sugestão `MeshTag`/`SurfaceInput.tag` (prism-aov.13).
- **Unlit:** o contrato (§2.2) é `cor = base_color + emissive`; o `StandardMaterial { unlit: true }` ignora o emissivo no forward. O teste dá à referência Standard `base_color = base + emissive` (0/255).
- prism-aov.9 ("trocar variante troca o pipeline, cacheado"): verificado pela chave (mesma variante → chave igual; outra → diferente) e pela imagem (voltar à primeira variante dá a mesma imagem, `Exact`). Não conta pipelines (internals do Bevy).
- `prism_test::GpuTestContext::add_surface_material` não foi criado: o `prism_test` dependeria do `prism_material` e, nos testes do `prism_material`, haveria dois `prism_material`. Os testes chamam `gpu.app().add_surface_material::<M>()`.
- A compat reexporta também `RenderDevice`, `BindGroupLayoutEntry`, `DepthStencilState`, `DepthBiasState`, `StencilState` e `TextureFormat`; o `prism_material::__private` reexporta o que o código gerado usa. `bevy_prism::prelude` inclui `prism_material::prelude`.

### Exemplo `surface_basic`

- A textura do `#[texture]` é pintada uma vez por um kernel do Prism (`GpuTexture` `rgba8unorm`, `bevy_prism::{random, color}`): o Bevy do workspace não tem a feature `png`. O PASS exige os 256² pixels pintados (probe atômico lido por `CpuMirror`) e o módulo do usuário carregado.
- A janela pede 1200×640, mas o gerenciador de janelas pode impor outra proporção; o exemplo fixa o campo de visão **horizontal** (~62°).

### Pendências

prism-aov.2 (`noise`/`sdf`/`uv`), .11 (`Varyings`, `NORMAL` no prepass com hook), .13 (`#[instance]`), .15 (nó consumidor do `#[storage]` e arestas de sombra), .16 parte 2 (features, `vertex()` não identidade, `#[instance]`, `GpuMesh`), validação por reflection do módulo do usuário e o limite de storage buffers por estágio (R5).

## Desvios (Leva 2–3)

Feito em 2026-11-25: prism-aov.11 (`vertex()` + `Varyings`), prism-aov.2 (`noise`/`sdf`/`uv`), prism-aov.23 (A9), prism-aov.15 (materiais no grafo) e prism-aov.13 (`#[instance]`). `./scripts/check.sh` verde; `boids`, `particles` e `surface_basic` (release, `PRISM_EXIT_AFTER=300`) imprimem PASS.

### Resultados medidos (M4 Pro, Metal, 256×256)

- **`vertex()` não identidade** (`crates/prism_material/tests/surface_vertex.rs`): onda ao longo da normal local (`amp·sin(freq·y)`) contra a mesma esfera deslocada na CPU com `StandardMaterial`: **0/255** no forward (main + sombras direcional e pontual), prepass só-de-profundidade, depth+normal+motion+SSAO e deferred. Com `Varyings { tint: vec3<f32>, band: u32 }` contra cor de vértice: **0/255** nos mesmos quatro. Controles: onda vs esfera lisa 12,8 % > 8; sem sombra 8,3 %. Sem o `PRISM_PREPASS_NORMALS` (verificado à parte) o forward dá 3,2 % > 8 (sombra errada).
- **Biblioteca** (`crates/prism_shader/tests/lib_{noise,sdf_uv}.rs`): `noise` erro máx. 4,6e-6 (curl 1,8e-5); `sdf`+`uv` 1,6e-5; golden `noise_quadrants` GPU vs CPU ≤ 1/255. Triplanar (`crates/prism_material/tests/surface_library.rs`): esfera com UV zerado = original (`Exact`); controle UV-mapeado 14 % > 8; goldens `triplanar` e `uv_extras` (`triplanar_normal`, `parallax_occlusion`, `flipbook_blend` no fragment).
- **A9 + ordem de submissão** (`crates/prism_material/tests/surface_graph.rs`): job `BeforePrepass` → sombra direcional e pontual do mesmo frame **0/255**. Sem as arestas a sombra pontual erra (3,7 % > 2); com a ordem forçada ao contrário, a direcional (2,4 % > 8).
- **Materiais no grafo**: escritor sem `GpuStage` inferido `FrameStart`, consumidor `BeforePrepass`, `depends_on` verdadeiro, imagem **0/255** (main, prepass com SSAO, sombras). Escritor `AfterMainPass` → `MaterialGraphReport.lagging` + aviso; imagem difere.
- **`#[instance]`** (`crates/prism_material/tests/surface_instance.rs`): 3 esferas, 1 material, cores por entidade = 3 `StandardMaterial` **0/255**. Lotes da fase `Opaque3d`: cenário 1 batch set multidraw; +1000 entidades com o mesmo material e 1000 valores → **+1**; controle com 3 assets → +3.

### `vertex()` e `Varyings` (prism-aov.11)

- **Detecção pela AST do WESL** (`prism_material::codegen::varyings::reflect_user_module`, parser do crate `wesl`, o mesmo do Bevy), não pela reflection do naga: o módulo do usuário não tem entry point (a composição tiraria tudo) e importa `prism_generated::<nome>`. Valida assinaturas (`surface(in[, v])`, `vertex(in[, v: ptr<function, Varyings>])`), tipos (escalares/vetores f32/i32/u32; inteiros `flat`) e ≤ 6 campos, com erro e correção sugerida. Se o módulo não for analisável, cai na varredura de texto (sem varyings) e o erro de sintaxe fica para o compilador do Bevy.
- **IO próprio** (`prism_bevy_compat/src/wesl/templates/io.wesl.in`): `PrismVertexOutput` com os campos do Bevy nas mesmas locations (forward e prepass) + varyings a partir da 10, e `prism_to_vertex_output`. Só entra com `Varyings`; sem eles os templates são os da leva 1 (bit a bit iguais). Marcadores novos: `{{PRISM_IO}}`, `{{VERTEX_OUTPUT}}`, `{{FRAGMENT_INPUT}}`, `{{VARYINGS_DECL|PTR|PREV_DECL|PREV_PTR|PACK|UNPACK|ARG}}`, `{{VARYINGS_FIELDS}}`. No motion vector o hook roda de novo com um `Varyings` descartado.
- **Normal no prepass só-de-profundidade e nas sombras:** `prism_bevy_compat::material::add_prepass_normal_attribute` (passo 6 do `specialize`) acrescenta `ATTRIBUTE_NORMAL` na location 3 do buffer existente (offset pelo layout de um atributo), com `PRISM_PREPASS_NORMALS` (+ `_COMPRESSED`). **Sempre**, com ou sem hook: o hook é detectado quando o módulo carrega e o Bevy recompila um pipeline existente com o descriptor antigo quando o shader muda. Custo: um atributo a mais nas sombras. A normal não recebe morph targets nesses passes.

### Biblioteca (prism-aov.2)

- Fora do v1: `perlin4`/`simplex4`. Acrescentados `cell_hash2/3`, `cell_grad2/3`, `sd_circle`, `sd_box2`, `sd_round_box2`, `sd_segment`, `triplanar_sample_level`, `triplanar_normal_level`, `flipbook_blend_level`.
- Faixas: value/perlin/simplex ~[-1, 1] (perlin2 ×√2, simplex2 ×99, simplex3 ×32); `fbm`/`ridged` normalizados pela soma das amplitudes (`ridged` em [0, 1], `(1-|perlin|)²`). Gradientes de tabela (8 direções 2D, 12+4 arestas 3D), sem trigonometria (iguais na CPU).
- `curl2/3`: diferenças centrais com `eps = 0.05` (com 0.01 o FMA do Metal passava de 1e-4); potenciais de `curl3` com deslocamentos pequenos (coordenadas menores, mais precisão).
- `parallax_offset(uv, view_ts, depth, scale)`: `depth` (0 = superfície), não altura. `parallax_occlusion` usa `textureSampleLevel` nível 0 (amostra dentro de laço). As funções com textura são testadas num material, porque o `#[derive(Kernel)]` não tem sampler.

### A9 e a ordem de submissão (prism-aov.23)

- `prism_bevy_compat::schedule::before_shadow_passes` ordena o executor `BeforePrepass` antes de `per_view_shadow_pass::<EARLY|LATE>` e `shared_shadow_pass::<EARLY|LATE>`. A sombra LATE já estava depois do prepass (via `early_downsample_depth`); a EARLY (a que desenha sem occlusion culling) e as compartilhadas não.
- **Bug maior encontrado:** o `Core3d`/`Core2d` desligam os sync points (`auto_insert_apply_deferred: false`), então os passes do Bevy só põem os command buffers na fila **no fim do schedule**, enquanto o executor do Prism (exclusivo) os põe **na hora**. Todo estágio por view (`BeforePrepass`…`PostProcess`) ia para a GPU **antes** de todos os passes daquela câmera: um job `AfterMainPass` era visto pelo próprio main pass, e um `PostProcess` lia o quadro anterior. Correção: `prism_bevy_compat::render::submit` (`capture_commands` + `DeferredCommands`) e, em `prism_compute/src/render.rs`, cada `exec_stage::<S>` por view captura os comandos e um `flush_stage::<S>` (`Deferred`) encadeado logo depois os devolve na posição topológica. Sem isso as arestas do A9 não mudavam nada.
- Jobs sem `#[view]` nos estágios por view rodam **uma vez por view raiz**, inclusive em cada view auxiliar de luz pontual/spot (que roda antes das câmeras). Isso alimenta as sombras pontuais, mas multiplica o custo; o teste separa as luzes para não mascarar a direcional. Jobs com `#[view]` não rodam nas views auxiliares: as sombras pontuais veem o que a câmera anterior escreveu.
- A ordem natural do Bevy 0.20.1 já pusera os shadow passes depois do executor neste cenário; a aresta transforma isso em garantia. Não há shuffle de schedule no teste (`prism_test/shuffle` recompila o Bevy com `debug`); a sensibilidade foi conferida tirando a aresta e invertendo-a.

### Materiais no grafo (prism-aov.15)

- `prism_material::consumer`: uma entidade oculta por asset (`MaterialConsumer` + `GpuConsumer` + `GpuLabel("material:<nome>#<n>")`), mantida por `AssetEvent<M>` no `PostUpdate` antes de `PrismComputeSystems::Graph`. Estágio: `BeforePrepass` com prepass ou sombras, senão `AfterPrepass`. `SurfaceMaterial::gpu_reads()` (gerado) lista os `#[storage(read)]` e os `#[texture]` sobre `GpuTexture`.
- **`GpuTexture` por `#[texture]` (amostrada), não `#[storage_texture(read)]`:** é o caso comum (kernel escreve, material amostra) e não exige formato em tempo de compilação. `#[storage_texture]` fica para depois.
- **Correção no `prism_graph`:** um leitor cujo escritor anterior (na ordem de spawn) não pode vir antes dele (estágio) ficava **sem aresta**. Agora cai no caminho "leitor antes de todos os escritores" (RAW de quem pode, WAR para os outros). `cross_frame_read_with_explicit_stages` passa a ter a WAR `r → w`; teste novo `consumer_is_fed_when_last_spawned_writer_comes_later`.
- Atraso de um frame: `check_material_lag` (depois do grafo) avisa uma vez por par quando o consumidor tem WAR para um escritor e nenhum RAW do mesmo recurso, e registra em `MaterialGraphReport`. Um escritor `FrameEnd` intencional ("para o próximo frame") também avisa.
- `prism_material` passa a depender de `prism_compute` e `prism_graph`.

### `#[instance]` (prism-aov.13)

- **Sem o plugin do Bevy:** o `GpuComponentArrayBufferPlugin` do 0.20.1 entra em pânico quando várias entidades com o componente são despachadas no mesmo frame (enfileira `insert(MeshTag)` numa entidade deslocada que também foi despachada). `prism_bevy_compat::instance_array::PrismComponentArrayPlugin` é um porte com o mesmo contrato (trait `GpuComponentArrayBuffer`, `MeshTag` = índice, swap-remove), `try_insert` e handle estável dado por quem registra (`prism_material::instance::instances_handle`).
- O derive gera `<Tipo>Instance` (componente **sem** padding, construível por literal), um gêmeo `GpuType` com `auto_pad` no módulo oculto (o `Out`, mesmo nome no WGSL), `instance_at(tag)` no módulo gerado e `Material::default_instance()` (os campos `#[instance]` do material viram o componente padrão).
- `material::instance()` com `var<private>` (R4) não foi feito: a forma documentada é `<nome>::instance_at(in.tag)`.
- **Batching verificado** por `prism_bevy_compat::material::opaque_3d_batches` (conta batch sets multidraw, bins e entidades fora de lote da fase `Opaque3d` no render world) e `GpuTestContext::render_preview_probe` (novo: inspeciona o render world antes do teardown). Os internos de cada batch set são `pub(crate)` no Bevy: o teste afirma "+1 batch set" e "nenhuma entidade fora de lote", não o número de bins.

### Pendências

prism-aov.16 parte 2 (features `clearcoat`/`anisotropy`/`transmission`/`subsurface` com teste diferencial, `GpuMesh`, grama instanciada), `#[storage_texture]`, `perlin4`/`simplex4`, validação por reflection dos bindings do módulo do usuário (`import bevy_prism::globals::x` sem `globals(X)`) e o limite de storage buffers por estágio (R5). O `prism_test/shuffle` não roda no `check.sh`.

## Desvios (Leva 3)

Feito em 2026-11-25: prism-aov.21 (`GpuInstances` + surface material), prism-qzi.26 (`GpuMesh`) e prism-aov.16 parte 2 (features da matriz §6.4). `./scripts/check.sh` verde depois de cada passo; `boids`, `particles`, `instances` e `surface_basic` (release, `PRISM_EXIT_AFTER=300`) imprimem PASS.

### Resultados medidos (M4 Pro, Metal, 256×256)

- **Caminho instanciado** (`crates/prism_instances/tests/surface_instances.rs`): 5 instâncias de um `GpuInstances` com `InstancedMaterial` = as mesmas 5 esferas como 5 entidades com o **mesmo** asset de material (`MeshTag(i)`, `NotShadowCaster`): **0/255**. Controle (referência projetando sombra): 11,7 % > 8. Contagem indireta escrita por um kernel (`instance_count = 3` num buffer de 5) = 3 entidades **0/255**; ≠ 5 entidades (10,0 % > 8); `instance_count = 5` = 5 entidades **0/255**. Golden `instanced_surface`.
- **`GpuMesh`** (`crates/prism_instances/tests/gpu_mesh.rs`): grade 33×33 gerada por um kernel (`RunOnce`) = a mesma grade montada na CPU: **0/255** com `StandardMaterial` e com surface material (que usa a UV gerada), em forward e com depth + normal prepass + SSAO (sombras incluídas). Controle (sem o kernel): 42 % > 8. Golden `gpu_mesh_grid`.
- **Realocação do alocador (R9):** depois da primeira captura, 60 meshes novas com o mesmo layout fazem o slab crescer (`BufferId` do slab da `GpuMesh` muda: 2702 → 3287 na execução registrada); antes e depois **0/255** contra a CPU.
- **Features** (`crates/prism_material/tests/surface_features.rs`, contra o `StandardMaterial` equivalente): `clearcoat` **0/255** em forward e com prepass + SSAO (controle: 12 % > 2; o efeito fica nos realces); `transmission` (especular, `Transmissive3d`) **0/255** (controle 17,4 % > 8); `subsurface` (transmissão difusa) **1/255** (controle 17,4 % > 8); `anisotropy` **0/255**, mas ver abaixo.
- **Estabilidade:** todos os goldens de arquivo (prism_test, prism_material, prism_instances) passaram em 3 execuções seguidas (o `check.sh` e mais duas execuções dos testes de GPU), sem regravar nenhum.

### `GpuInstances` + surface material (prism-aov.21)

- **API:** `InstancedMaterial::new(handle)` na entidade do `GpuInstances`, **não** `MeshMaterial3d` (com ele, o Bevy desenharia a entidade uma vez pelo caminho comum). Os dados por instância vêm de um `#[storage(read)]` do material ligado ao mesmo `GpuBuffer`, indexado por `in.instance_index` (como na §4.5); `world_from_local` é o da entidade e é o `vertex()` que posiciona cada instância. `tag = 0`.
- **Pipeline** (`prism_bevy_compat::instanced_material`): `MeshPipeline::specialize` + os passos do `MaterialPipelineSpecializer` (def `MATERIAL_BIND_GROUP`, layout do material no grupo 3, OIT, bindless) + o `specialize` do material, com os shaders instanciados e o def `PRISM_GPU_INSTANCES`; tira `LOAD_PREPASS_NORMALS` (as instâncias não estão no prepass). A chave da view vem do `ViewKeyCache` do Bevy (o mesmo layout de view do main pass).
- **Grupo 2:** o **mesmo layout** do Bevy (`mesh_layouts.model_only`), mas o Prism liga um `mesh[]` com **um** `MeshUniform` (transform da entidade, `SHADOW_RECEIVER` salvo `NotShadowReceiver`, metadados do alocador ou o fallback do Bevy). Não foi preciso trocar o grupo 2 nem o `compat`: o template lê `mesh[0]` (`ii = 0`).
- **Templates:** dois shaders a mais por material (`prism_gen/<nome>_instanced_{vertex,fragment}.wesl`), gerados do mesmo `vertex.wesl.in`/`fragment.wesl.in` com marcadores novos (`{{MESH_INDEX}}`, `{{USER_INSTANCE}}`, `{{INSTANCE_PACK}}`, `{{INSTANCE_UNPACK}}`, `{{INSTANCE_FIELD}}`). A instância vai ao fragment num varying `flat` na location 8 (o IO próprio fica sempre ligado na variante instanciada). Os shaders comuns não mudaram (os goldens anteriores continuam bit a bit).
- **Material (grupo 3):** achado pelo id do asset em `ErasedRenderAssets<PreparedMaterial>` + `MaterialBindGroupAllocators`, sem `RenderMaterialInstances`.
- **Fase `Transparent3d`**, ordenada pelo centro da entidade; desenho indireto com o `instance_count` copiado pelo sistema `prism_instances::count` da Fase 2 (que agora também cobre este caminho).
- **Limitações (documentadas em `prism_instances::surface`):** só main pass forward; sem depth/normal/motion prepass, deferred, sombras projetadas, SSAO/TAA das instâncias (prism-aov.22); sem morph targets/skinning; sem frustum culling do Bevy.

### `GpuMesh` (prism-qzi.26)

- **Desvio do A15/§3.8:** o kernel **não** escreve direto no slab do mesh allocator. Escreve em `GpuBuffer<GpuMeshVertex>` + `GpuBuffer<u32>` comuns (kernels normais, sem binding novo `#[mesh(write)]` nem `GpuResource::Mesh`), e o sistema de render `prism_instances::gpu_mesh` (`FrameStart`, depois dos escritores pelo grafo) copia GPU → GPU para a posição **atual** da mesh no alocador, **todo frame**. Assim a realocação de slab (R9) nunca perde nem atrasa a geometria e o `MeshAllocatorSettings` não muda. Custo: memória em dobro e `32·V + 4·I` bytes copiados por frame.
- `GpuMeshVertex` (`bevy_prism::mesh`): `position: array<f32,3>`, `normal: array<f32,3>`, `uv: array<f32,2>` (32 bytes, a ordem intercalada do Bevy). Índices `u32` relativos à mesh, `TriangleList`. Contagem fixa (cauda degenerada); sem contagem indireta.
- Culling: o `GpuMesh` põe `NoFrustumCulling` (hook `on_insert`), ou `Aabb` + `NoAutoAabb` com `with_bounds`.
- Verificado no código do Bevy 0.20.1: o crescimento de slab copia o conteúdo antigo na GPU (`SlabAllocator::reallocate_slab`); com a cópia por frame do Prism isso não é necessário.

### Matriz §6.4 (prism-aov.16 parte 2)

- **Bugs do `compat` achados pelos diferenciais:** (1) a anisotropia só punha `material.anisotropy_*`; faltavam `PbrInput.anisotropy_strength/T/B` (bloco do `pbr_fragment.wesl` copiado); (2) a espessura não escalava com o transform (`thickness * length(transpose(world_from_local) * N)`); (3) com `LOAD_PREPASS_NORMALS` o Bevy deixa o `clearcoat_N` com o padrão do `pbr_input_new()`, e o Prism o igualava ao `N` (prepass + SSAO + clearcoat dava 118/255 em 0,12 % dos pixels); agora igual ao Bevy. (4) No `specialize`, `STANDARD_MATERIAL_DIFFUSE_OR_SPECULAR_TRANSMISSION` passa a valer com `transmission` mesmo sem a textura de transmissão da view, como no `StandardMaterial`.
- **Anisotropia não verificável neste workspace:** o Bevy 0.20.1 só compila a anisotropia com a feature de cargo `pbr_anisotropy_texture` (def `PBR_ANISOTROPY_TEXTURE_SUPPORTED`), desligada aqui (ligá-la recompilaria o Bevy). O teste garante a igualdade com o Standard, mas o controle não pode diferir. Fica para quando a feature for ligada.
- Já cobertos antes: Lit forward, prepass + SSAO, MSAA 4x, masked, deferred, OIT, Unlit, `vertex()`, `#[instance]`, `#[variant]`. Agora também `GpuMesh` e a grama instanciada (pixels). Sem teste: clearcoat no deferred.
- Harness: `GpuTestContext::render_preview_twice` (duas capturas, com mudanças na cena entre elas). Compat: `mesh_render::mesh_vertex_location` (para os testes).

### Pendências

prism-aov.22 (prepass/sombras do caminho instanciado), anisotropia com `pbr_anisotropy_texture`, clearcoat no deferred, contagem indireta e escrita direta no slab para o `GpuMesh`, mais os itens das levas anteriores (`#[storage_texture]`, validação por reflection, R5).

## Desvios (Leva 4)

Feito em 2026-11-25: prism-aov.18 (`rock`), prism-aov.17 (`grass`), prism-aov.19 (`water`) e a documentação do marco prism-aov.20 (guia [`docs/guide/materials.md`](guide/materials.md), CHANGELOG 0.3.0, README e screenshots `docs/img/phase-3/{rock,grass,water}.jpg`). A tag `v0.3.0` e o commit ficam com o autor. A versão do workspace continua `0.0.0`, como nas Fases 1 e 2 (os marcos anteriores não mudaram o `Cargo.toml`).

### Resultados medidos (M4 Pro, Metal, release)

- **`grass`**: janela 1280×720 lógicos (2560×1440 px, escala 2×; `resizable: false` para o AeroSpace não redimensionar), `PRISM_NO_VSYNC=1`, 900 frames, sem sombra da grama (o caminho instanciado não projeta sombra) e com as sombras do terreno. Resultado: **111,6 e 120,7 fps** de média em duas execuções (8,96 e 8,29 ms; p50 8,19 e 5,91 ms; p95 17,0 e 16,8 ms), com 322–346 mil das 1M lâminas visíveis por frame. GPU do Prism (reset + culling + auditoria, `PRISM_GPU_TIMINGS=1`): 0,56 ms/frame. O critério "1M a 60 fps" foi cumprido nesta configuração. Não foi medido com escala 1× (1280×720 px).
- **`rock`**, com a câmera e a luz paradas e só a rocha da frente mudando:
  - musgo (`MOSSY` → material sem musgo): o "verde" do topo cai de +0,051 para +0,037;
  - umidade (`wetness = 1`): luminância ×0,62;
  - outra rocha: Δ 0,0000.
- **`water`**, com a câmera parada:
  - ondas: a água muda 0,011 entre duas capturas e o céu 0,0000;
  - depth fade: o verde da água rasa é 0,56 contra 0,21 na funda;
  - transmissão: a boia vista através da água dá rgb (0,18; 0,10; 0,10), com o vermelho dominante.

### `rock` (prism-aov.18)

- As texturas (albedo, normal map, musgo; 512², ladrilháveis por ruído periódico) são pintadas por um kernel `RunOnce` (o Bevy do workspace não lê PNG/KTX2). O sampler `Repeat` é posto na `Image` logo depois de `storage_texture_2d`, antes da primeira extração.
- As rochas são icosferas cortadas por planos e deformadas por ruído na CPU, com normais suaves somadas por posição (a icosfera duplica vértices na costura do UV). A cavidade vai na cor do vértice e decide o musgo e a oclusão.
- Variantes na tela:
  - `triplanar` (rochas) e UV (chão);
  - `mossy` ligado e desligado;
  - `HAS_NORMAL`: o chão não tem normal map.
- O `Quality` da §4.5 não foi usado.
- `#[instance] wetness`: as rochas usam `material.default_instance()`. Sem isso, o campo do material dá o aviso `field never read` num binário (o método gerado é `pub`, mas morto), e o clippy com `-D warnings` falha. Não foi mudado no derive; está documentado no guia (troubleshooting).
- A verificação só roda com `PRISM_EXIT_AFTER`: ela troca o material da rocha da frente por cerca de 2 s.

### `grass` (prism-aov.17)

- Desvios da §4.5:
  - **Culling.** O kernel testa uma esfera conservadora contra os 5 planos (Z invertido, sem plano distante) extraídos de `view.clip_from_world`. Também rareia as lâminas por distância (14 → 70 m, mantém 12 %, hash estável do índice) e alarga as que ficam (`1/√keep`, até 2,5×).
  - **Ordem.** Um `CullReset` em `FrameStart` zera o `args[1]` (o `instance_count`) e o contador da auditoria. O culling (`#[view]`) roda em `BeforePrepass`.
  - **Vento.** A rajada por lâmina é calculada **no kernel** e gravada no campo `Blade.sway` da cópia visível. O `vertex()` lê `sway` e `weather` (direção e tremulação). `Weather` ganhou `time` (o relógio da cena, que a verificação pausa).
  - **Material.** `prepass = false, shadows = false`: o consumidor do material vai para `AfterPrepass`, depois do culling, sem atraso de um frame (`MaterialGraphReport.lagging` vazio, conferido no PASS).
- `AuditGrass`, também por câmera e depois do culling, conta as lâminas de `visible[0..count]` fora do frustum (com folga) ou com dados inválidos. Mede 0 em todos os frames. Um bug no seed (palavra reservada `patch` no WESL) foi pego por ela: tudo ficou na origem e a auditoria contou ~1M.
- Uma câmera só: o `visible`/`args` é partilhado. Com várias câmeras, cada uma precisa do próprio buffer, porque o desenho de uma câmera veria o culling da última.
- Verificação:
  - 3 capturas com a câmera parada (vento 0 → 1,2 → 0): a diferença do vento é 0,27; 0 → 0 dá 0,00000;
  - o eco do vento no kernel é igual a um dos últimos valores que a CPU pôs, em todos os frames;
  - a contagem visível muda com a câmera.

### `water` (prism-aov.19)

- **`bevy_prism::scene` mínimo** (`prism_bevy_compat/src/wesl/scene.wesl`, registrado pelo `PrismMaterialPlugin`) tem `scene_depth_linear`, `fragment_depth_linear`, `has_scene_depth` e `SCENE_DEPTH_NONE`. Usa `bevy_pbr::prepass::utils::prepass_depth` e `bevy_pbr::render::view_transformations::depth_ndc_to_view_z`, só com `DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED`; sem isso, devolve `SCENE_DEPTH_NONE`. Não há teste de GPU dedicado: o PASS do `water` (depth fade) é a verificação.
- **Achado:** a transmissão especular **com a cena** exige `ScreenSpaceTransmission` na câmera. No Bevy 0.20.1 é um componente opcional, e sem ele só o environment map é refratado (a água saía preta). O teste `transmission_matches_standard` (leva 3) compara Prism e Standard **sem** esse componente, então cobre só o caminho do environment map. Os dois lados são iguais bit a bit, mas a refração da cena não foi testada ali. Fica documentado (CHANGELOG, guia); um diferencial com `ScreenSpaceTransmission` fica como pendência.
- O `thickness` não muda a imagem de forma visível nesta cena. A água rasa fica clara e leitosa sobre a areia porque, sem environment map, o reflexo especular do `GlobalAmbientLight` é branco. O material atenua isso com `occlusion = 0,35` (fora da espuma) e `reflectance = 0,35` (F0 ≈ 0,02).
- Ondas: três senoides direcionais com normal analítica (não Gerstner). As ondulações finas são o gradiente de `fbm2` + `simplex2` no fragment, sem textura.

### Infra

- `bevy_prism::example`: `ExampleCaptures` (capturas nomeadas da janela por `Screenshot`), `mean_color` e `world_to_capture`.
- Nenhum bug de infra foi corrigido nesta leva. A ausência do `ScreenSpaceTransmission` está descrita acima.

### Pendências

- prism-aov.22 (sombras/prepass das instâncias);
- diferencial de transmissão com `ScreenSpaceTransmission`;
- grama com várias câmeras (um buffer por view);
- medição do `grass` com escala 1×;
- `bevy_prism::scene` completo (prism-0cz.3);
- os itens das levas anteriores (`#[storage_texture]` em materiais, validação por reflection, R5, anisotropia com `pbr_anisotropy_texture`, clearcoat no deferred).

## Desvios (v0.3.1)

Feito em 2026-11-25, marco de patch prism-aov.33: prism-aov.25, .27, .28, .29, .30, .31, .32, prism-3xc.8, prism-3xc.9 e prism-r9i.16. `./scripts/check.sh` verde (testes de GPU sem `SKIP`). Exemplos (release, `PRISM_EXIT_AFTER=300`, um por vez): `boids`, `game_of_life`, `fluid`, `particles`, `instances`, `headless_sum` e `surface_basic` imprimem PASS; `rock`, `grass` e `water` deram FAIL **com a tela do Mac bloqueada** (`CGSSessionScreenIsLocked = true`, display desligado desde as 16:34): toda captura da janela volta preta (o `boids`, que passa, também captura preto; forçar os run conditions do prism-3xc.9 não muda nada). As partes que não dependem de captura passam (no `grass`: contagens visíveis, auditoria do frustum e eco do vento). O `grass` passou com captura às 15:58, antes do bloqueio (mas antes do prism-3xc.9). ~~Rodar de novo os três com a tela desbloqueada antes da tag.~~ Resolvido com as capturas offscreen (prism-aov.35, abaixo): os três passam com a tela bloqueada. A tag `v0.3.1` e o commit ficam com o autor.

### Resultados medidos (M4 Pro, Metal)

- **Transmissão com `ScreenSpaceTransmission`** (prism-aov.25, `surface_features.rs::transmission_with_screen_space_matches_standard`): esferas transmissivas na frente de barras coloridas, Prism vs `StandardMaterial` **0/255** (critério ≤ 1/255). Controles: o mesmo Prism sem `ScreenSpaceTransmission` (só o environment map) 16,0 % > 8; `transmission = 0` 17,0 % > 8. `PreviewSettings::transmission` novo no harness. Golden `feature_transmission_screen_space`.
- **Clearcoat no deferred** (prism-aov.30): Prism deferred vs Standard deferred **0/255** (critério ≤ 1/255); controle (clearcoat 0) 12,0 % > 2. O deferred foi mesmo usado: forward vs deferred do mesmo material dá 3/255 (quantização do G-buffer). Golden `feature_clearcoat_deferred`. Nenhuma limitação do Bevy.
- **`#[storage_texture]`** (prism-aov.29, `surface_storage_texture.rs`): kernel escreve `GOOD` (estágio inferido) e um job `FrameEnd` estraga com `BAD`; o material lê com `textureLoad` no mesmo frame e dá **0/255** contra o `StandardMaterial` com a cor `GOOD`; `MaterialGraphReport.lagging` vazio. Controle (escritor `AfterMainPass`): 5,3 % > 8. Golden `storage_texture_same_frame`.
- **Grama a 1×** (prism-aov.32, [`docs/perf/grass.md`](perf/grass.md)): 1280×720 px **160–166 fps** (6,0–6,2 ms); 2560×1440 px 122–123 fps (8,1–8,2 ms); GPU do Prism 0,41 ms. Três execuções intercaladas por escala, load ≈ 6–8.
- **Custo do compute sem jobs** (prism-3xc.9, [`docs/perf/overhead.md`](perf/overhead.md)): `idle − nocompute` de **+0,059 para +0,011 ms** (5 rodadas intercaladas) e +0,015 ms (9 rodadas, só o binário novo). Com jobs, nada muda (`prism − raw` ≈ +0,075 ms).
- **R5** (prism-aov.28): o Metal do M4 Pro dá `max_storage_buffers_per_shader_stage = 29`. No main pass do preview, o próprio Bevy usa **4 storage buffers no fragment** (`mesh_view_layout` 8, 9, 10 e `mesh[]`) e **3 no vertex** (`mesh_view_layout` 14, `mesh_layout` 0 e 9); no prepass, 1 no fragment. No limite do WebGPU (8), sobram **4** para um material no fragment do main pass (`#[storage]` + instâncias + globals).

### Validação do módulo do usuário (prism-aov.27)

- **Pela AST do WESL, não pelo naga** (como o `vertex()`/`Varyings`): o módulo do usuário não tem entry point. `prism_material::codegen::validate::validate_user_module` compara as `var`s com `@group/@binding` escritas à mão com o layout gerado (`SurfaceMaterial::bindings()` + `SurfaceMaterial::globals()`, novo): grupo ≠ 3, binding inexistente, tipo de recurso, tipo WGSL (`array<T>`, `texture_<dim>`, `texture_storage_*`), acesso de escrita e nome. Também acusa `import bevy_prism::globals::x` sem `globals(X)` e `<nome>::item` / `prism_generated::<nome>::item` que o módulo gerado não declara (com "você quis dizer").
- Os diagnósticos (`prism::binding`, `arquivo:linha:coluna` + trecho) saem no log, em `SurfaceDiagnostics` (recurso novo, por material) e como `ShaderError`, quando o módulo carrega ou muda (antes de qualquer pipeline). O pipeline não é bloqueado: o erro do compilador do Bevy continua aparecendo depois.
- **Não coberto:** campos de structs (`rock::params.campo_errado` só falha no compilador do Bevy) e o tipo do `struct` dentro do uniform (só o nome do tipo é comparado).

### R5: limite de storage buffers (prism-aov.28)

- `prism_gpu::capabilities::storage_buffer_limit()` (o `max_storage_buffers_per_shader_stage` do device, publicado no `finish`/quando o device muda) e `set_storage_buffer_limit_override` (para validar no desktop o limite da web, `WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE = 8`). É **global ao processo**: o `specialize` do material não tem acesso ao `World`.
- **Kernels** (tipados e `ComputeJob`): contados na validação da variante; acima do limite, `JobStatus::Error`/`ShaderError` com a lista (`@group @binding `nome`: tipo (arquivo.rs:linha)`), sem chegar ao wgpu. A validação de cada variante é memorizada pela WGSL: mudar o override em runtime não revalida um kernel já validado (o teste usa dois tipos de kernel).
- **Materiais:** o `specialize` gerado chama `prism_material::specialize::check_storage_buffer_limit::<M>` com o descriptor completo (os 4 grupos, já com o layout do material), conta por estágio (vertex/fragment) e lista os do Bevy e os do material pelo nome. Acima do limite, registra a mensagem (log + `storage_limit_reports()`) e troca os shaders por um que não compila (`prism_storage_buffer_limit_exceeded_see_log`) e esvazia o layout: o `PipelineCache` do Bevy marca o pipeline como erro sem chegar ao wgpu. **Desvio:** o `SpecializedMeshPipelineError` do Bevy 0.20.1 só tem a variante `MissingVertexAttribute` (campos privados), então o `specialize` não consegue devolver um erro próprio. O `vertex.buffers` não pode ficar vazio (o `SpecializedMeshPipelines` indexa `buffers[0]`; pânico verificado).
- **Não contado:** o limite de storage **textures** por estágio (4 no WebGPU), que agora também se aplica a `#[storage_texture]`.

### `#[storage_texture]` (prism-aov.29)

- `#[storage_texture(read, format = "rgba8unorm")]` (+ `dim = "3d"`) sobre `GpuTexture` ou `Handle<Image>`: `var <campo>: texture_storage_<dim><formato, read>` no módulo gerado (`MaterialBindingKind::StorageTexture`, variante nova), visível no vertex e no fragment, lida com `textureLoad`. `GpuTexture` vira consumidor no grafo (como o `#[texture]`). Escrita (`write`/`read_write`) é erro de compilação. O formato precisa de suporte a storage só leitura (o wgpu valida `STORAGE_READ_ONLY` no layout).
- **Achado no teste:** o controle com o escritor em `AfterMainPass` só difere sem a sombra da luz pontual: as views auxiliares dela rodam antes da câmera e executam os jobs sem `#[view]` dos estágios por view (já registrado na leva 2–3). O teste desliga essa sombra.

### Palavras reservadas (prism-3xc.8)

- `prism_macros::wgsl_names`: as listas de palavras-chave e reservadas do WGSL (as mesmas do `naga` e do `wgsl-parse`, que inclui as do WESL) mais `__` no começo. Verificados: campos de `GpuType`/`gpu_type`, de `Kernel` (exceto `#[variant]`, que vira def em maiúsculas), de `MaterialGlobals` e de `SurfaceMaterial` (exceto `#[variant]`/`#[blend]`), e os nomes de kernel, globals e material. Mensagem: "o campo `active` vai para o shader, mas é uma palavra reservada do WGSL/WESL; renomeie (por exemplo, `active_` ou `is_active`)". `compile_fail` doctest em `prism_gpu`.
- **Achados ao ligar a verificação:** três usos que só quebrariam em runtime, nenhum num caminho testado na GPU: o campo `target` em `prism_compute/tests/kernel_cpu.rs` (teste só de CPU) e nos exemplos `no_run` da doc do `Kernel`, e o kernel `Pass` (módulo `prism_generated::pass`) no exemplo do `GpuAlgorithm`. Renomeados.

### `#[instance]` sem aviso (prism-aov.31)

- O `__prism_bindings` gerado (sempre alcançável pelo `AsBindGroup`) lê os campos `#[instance]` (`let _ = &self.campo;`). O `rock` cria o componente por literal (`RockInstance { wetness: 0.0 }`), sem `default_instance()`, e compila sem avisos (release e clippy `-D warnings`). Linha do troubleshooting do guia removida.

### Sistemas-base só com trabalho (prism-3xc.9)

- `prism_compute::activity` (`ComputeActivity`, `compute_active`, `render_compute_active`, `GRACE_FRAMES = 8`). A contagem de jobs reaproveita os observers `Add`/`Remove` do registro de kernels; o estado é um `Arc` partilhado com o render world, e a janela de graça usa o `FrameCount` do Bevy (sem ele, tudo roda sempre).
- **Critério no limite:** ver os números acima e a "leitura honesta" em `docs/perf/overhead.md`. O resto é a contabilidade do executor para os sistemas pulados (que continuam no schedule) e os sistemas de asset do `KernelAsset` (≈ 0,002 ms).
- O exemplo `bench_raw_vs_prism` ganhou o modo `nocompute` e `PRISM_BENCH_ROUNDS`.

### wgsl-analyzer (prism-r9i.16)

- Verificado com o servidor `wgsl-analyzer 0.11.538-standalone` (binário da release `2026-11-02`), por um cliente LSP em script, contra o espelho real em `target/prism/wesl` (`docs/guide/editor-wgsl-analyzer.md`): go to definition (material → `prism_generated/rock.wesl`, biblioteca → `bevy_prism/uv.wesl`, kernel → `prism_generated/boids.wesl` e `boids/types.wesl`), autocomplete de membro (`rock::params.` → os 6 campos), diagnóstico de item inexistente, nenhum diagnóstico falso (o `constants::` dos módulos gerados não precisa de stub).
- **Não verificado:** a extensão do VS Code (só o servidor), outros editores. **Limitações do analyzer:** o autocomplete depois de `rock::` não lista os itens do módulo; hover vazio.

### Infra

- `PrismExamplePlugin`: `PRISM_SCALE_FACTOR=f` fixa a escala da janela, e a saída imprime o tamanho lógico/físico da janela.
- **Armadilha de medição:** rodar `target/release/examples/<x>` direto (fora do `cargo run`) não acha os assets sem `BEVY_ASSET_ROOT=crates/bevy_prism`. O `grass` dá FAIL e o modo `prism` do benchmark não despacha nada (sem erro visível no `RESULT`).

### Fechamento: prism-aov.35, .36 e .37

Feito em 2026-11-25, **com a tela do Mac bloqueada** (`CGSSessionScreenIsLocked = true`). Os 10 exemplos (release, `PRISM_EXIT_AFTER=300`, um por vez) imprimem PASS, inclusive `rock`, `grass` e `water` com capturas offscreen:

- `rock`: texturas 262144 pixels; musgo: verde do topo +0,037 → +0,051; umidade ×0,62; outra rocha Δ 0,0000 (os mesmos números do v0.3.0).
- `grass`: visíveis 333973..345008 de 1M; fora do frustum 0; eco do vento 293 ok; capturas: vento 0→1,2 muda 0,2720, 0→0 muda 0,00000, verde +0,117.
- `water`: ondas 0,022 (céu 0,0000); depth fade 0,554 vs 0,208; boia submersa rgb (0,17; 0,08; 0,09).

**prism-aov.35 (capturas):**
- `ExampleCaptureCamera` (marca da câmera principal): sob `PRISM_EXIT_AFTER` (sem `PRISM_CAPTURE=window`) o `PrismExamplePlugin` troca o `RenderTarget` dela por uma `Image` do tamanho físico da janela, e uma câmera 3D de apresentação (ortográfica, quad sem luz na camada 31, `Tonemapping::None`, `NoPrismViewJobs`) mostra a imagem na janela. `ExampleCaptures::request` e `PRISM_SCREENSHOT` usam `Screenshot::image`. Uma segunda câmera, e não uma cópia da principal: copiar componentes de câmera arbitrários (fog, transmissão, prepasses) é frágil, e trocar o alvo da própria câmera mantém tudo.
- **Achado (Bevy 0.20.1):** `ImageRenderTarget { scale_factor: 2.0 }` sai **toda preta** (câmera mínima com clear vermelho: escala 1 → vermelho; escala 2 → preto). A imagem usa escala 1, e `world_to_capture` passou a ler a escala do alvo da câmera (`logical_target_size`), não da janela.
- **Achado:** a câmera de apresentação repetia os jobs `#[view]` (o culling do `grass` rodava de novo com o frustum dela: "fora do frustum: 324869"). Daí o `prism_compute::NoPrismViewJobs` (extraído por um sistema próprio; nos estágios por view o executor não roda nada nessa câmera). As consultas de câmera de `rock`, `grass` e `water` filtram por `ExampleCaptureCamera`.
- Captura toda preta (RGB = 0 em todos os pixels) ou pedida e não recebida, com a verificação falhando: `SKIP (captura indisponível: <motivo>; verificação: ...)`, código de saída 77 (`SKIP_EXIT_CODE`). `ExampleCheck::skip` para pular explicitamente. Antes de achar o problema da escala, o `rock` offscreen imprimia exatamente esse `SKIP` (e não `FAIL`).
- **Achado:** os exemplos ignoravam o `AppExit` do `App::run()`: `FAIL` saía com código 0. Agora o `main` devolve `AppExit` (10 exemplos + `readback_bench`).
- **`water` e a taxa de quadros:** com a tela bloqueada o loop roda a 60 Hz (desbloqueada, 120 Hz), então a fase das ondas no frame da captura muda; a amostra da boia (0,12 m abaixo da linha d'água, amplitude 0,07 m) caía na espuma: rgb (0,24; 0,18; 0,17), FAIL legítimo de uma verificação frágil. Sob `PRISM_EXIT_AFTER`, `TimeUpdateStrategy::ManualDuration(1/120 s)`: o resultado não depende mais da tela.
- **Não verificado:** a apresentação na janela (a tela estava bloqueada; só a imagem offscreen foi vista, pelo `PRISM_SCREENSHOT`).

**prism-aov.36 (assets):** `bevy_prism::example::asset_root_error(&App)` confere `FileAssetReader::get_base_path()` + `AssetPlugin::file_path`. O `PrismExamplePlugin` imprime `ERRO (prism): pasta de assets não encontrada: <caminho> (base = BEVY_ASSET_ROOT | CARGO_MANIFEST_DIR | pasta do executável). Fora do cargo run, aponte BEVY_ASSET_ROOT ...` no `build` e o resultado final vira `FAIL` com a mesma mensagem (código 1); o `bench_raw_vs_prism` sai com código 1. Verificado rodando `target/release/examples/surface_basic` direto (FAIL com a mensagem) e com `BEVY_ASSET_ROOT=crates/bevy_prism` (PASS).

**prism-aov.37 (jobs globais em views auxiliares):**
- `exec_stage` (`prism_compute/src/render.rs`): nos estágios por view, os nós sem `#[view]` rodam **uma vez por frame** (`PreparedJobs::global_done`, zerado no `begin_frame`): no `BeforePrepass`, na primeira view raiz (que pode ser uma view auxiliar de sombra; assim o escritor continua alimentando as sombras pontuais no mesmo frame, e o `before_prepass_job_feeds_shadow_passes_same_frame` segue verde); nos outros estágios, na primeira câmera (uma view auxiliar não tem main pass). `RootNonCameraView` reexportado em `prism_bevy_compat::render`.
- **Mudança de contrato:** com várias câmeras, um job sem `#[view]` num estágio por câmera roda 1× por frame (era 1× por câmera desde a Fase 1). O cenário 3 do `gpu_kernels` passa a esperar 2 câmeras → 1. Trabalho por câmera é `#[view]`.
- **Achado:** o texto da leva 2–3 acima ("Jobs com `#[view]` não rodam nas views auxiliares") estava errado: o `prepare_view_groups` cria bind groups para toda `ExtractedView`, inclusive as faces de sombra, e o job `#[view]` rodava nelas. Agora os nós `#[view]` e os sistemas de render só rodam em câmeras.
- Teste `prism_compute/tests/shadow_views.rs`: 3 luzes pontuais com sombra (18 views auxiliares), 2 câmeras + 1 com `NoPrismViewJobs`, um job `RunEvery::Frame` e um `RunOnce` por estágio contando com `atomicAdd`. Com a correção: `[28, 28, 28, 28, 28, 28]` em 28 frames, `RunOnce` = 1 por estágio, `#[view]` = 56 (2 por frame). Sem a correção (código do commit 7a57bca): `[24, 480, 480, 480, 480, 24]` (20 views por frame).

### Pendências novas (para beads)

1. Custo residual do compute sem jobs (≈ 0,01–0,015 ms): tirar os sistemas-base do schedule quando não há jobs (schedule próprio rodado por um sistema), sem quebrar os conjuntos públicos.
2. R5 para storage **textures** (4 por estágio no WebGPU) e para uniform buffers, no mesmo `check_storage_buffer_limit`.
3. R5 com mais views/variantes: OIT e outras features do Bevy acrescentam storage buffers no fragment; contar no `specialize` já cobre, mas não há teste com OIT.
4. Validação do módulo do usuário: campos de structs (`rock::params.campo`) e tipos dos structs dos uniforms.
5. Jobs sem `#[view]` em estágios por view (`AfterMainPass`, ...) também rodam nas views auxiliares das luzes pontuais/spot, antes da câmera (leva 2–3; reencontrado no teste do `#[storage_texture]`). **Feito:** prism-aov.37.
6. `bench_raw_vs_prism`/`grass` rodados como binário: falhar com mensagem clara quando o shader não carrega (hoje o `prism` do benchmark mede um frame sem dispatch). **Feito:** prism-aov.36 (pasta de assets ausente; um shader que existe mas não compila continua sem mensagem própria no benchmark).
7. Exemplos com captura da janela (`rock`, `grass`, `water`): com a tela bloqueada as capturas voltam pretas e o exemplo dá FAIL com números zerados; detectar captura toda preta e dizer "captura indisponível" em vez de FAIL silencioso. **Feito:** prism-aov.35 (capturas offscreen + `SKIP`).
8. wgsl-analyzer: checar a extensão do VS Code e acompanhar o autocomplete de caminho (`rock::`) e o hover nas próximas versões.
9. Ver a câmera de apresentação offscreen na janela com a tela desbloqueada (orientação do quad, cores) e rodar `rock`/`grass`/`water` também com `PRISM_CAPTURE=window`.
10. `ImageRenderTarget` com `scale_factor ≠ 1` sai preta no Bevy 0.20.1: isolar a causa e reportar upstream (ou registrar como limitação do Bevy).
11. Jobs `#[view]` não alimentam mais as sombras pontuais/spot (não rodam nas views auxiliares): se um caso de uso precisar de culling por face de sombra, oferecer isso explicitamente (opt-in por job).

## Desvios (v0.3.2)

Feito em 2026-11-25, marco de patch prism-aov.34: prism-aov.22, .41, .26, .38 e .39 (o prism-aov.40 fica com o autor: precisa da tela desbloqueada). `./scripts/check.sh` verde. Os 10 exemplos (release, `PRISM_EXIT_AFTER=300`, um por vez, **tela bloqueada**) imprimem PASS. A tag `v0.3.2` e o commit ficam com o autor.

### Resultados medidos (M4 Pro, Metal)

- **Caminho instanciado no prepass e nas sombras** (`crates/prism_instances/tests/surface_instances.rs`, contra 5 entidades comuns com o mesmo material, todas projetando sombra; luz direcional com cascatas + luz pontual com sombra): forward **0/255**; depth + normal prepass + SSAO **0/255**; deferred **0/255**; contagem indireta escrita por kernel (3 de 5) **0/255**. Controles: `NotShadowCaster` nas instâncias 11,7 % > 8; o SSAO muda 5,2 % dos pixels > 2 nesta cena. Sem sombra dos dois lados, continua 0/255 (o main pass da v0.3 não mudou). Goldens `instanced_surface` (regravado: agora com sombras), `instanced_surface_ssao`, `instanced_surface_deferred`.
- **Lista por view** (mesmo arquivo): `GpuInstances::per_view` + um kernel `#[view(info)]` com `RunInShadowViews` = 5 entidades com sombras, **0/255** (cascatas **e** faces da luz pontual); o mesmo job sem `RunInShadowViews` = instâncias sem sombra, 0/255 (controle contra a referência: 11,7 % > 8).
- **Jobs nas views de sombra** (`crates/prism_compute/tests/shadow_views.rs`): 3 luzes pontuais + 1 direcional, 2 câmeras com jobs + 1 com `NoPrismViewJobs`. Com `RunInShadowViews`, execuções `[câmera, cascata, face pontual, spot] = [36, 144, 324, 0]` (exatamente 2 : 8 : 18 por frame); sem, `[36, 0, 0, 0]`. Slots: câmeras, depois as cascatas, depois as faces (verificado por `seen[slot] = kind`).
- **R5** (`crates/prism_material/tests/storage_limit.rs`): fragment do main pass do preview = 4 storage buffers do Bevy sem OIT e **7 com OIT** (`mesh_view_layout:oit_enabled` 8, 9, 10, 28, 29, 30 + `mesh[]`): um material transparente com 4 `#[storage]` cabe em 8 sem OIT e não cabe com. Uniform buffers do Bevy no fragment do main pass: 4 (+ o `params` do material = 5; no vertex, 3). 5 `#[storage_texture]` passam do limite do WebGPU (4) no vertex e no fragment, no main pass e no prepass.
- **`grass`** (release, `PRISM_EXIT_AFTER=300`): PASS com a câmera vendo 334–345 mil lâminas, 0 fora do frustum, listas das 4 cascatas de 127–440 mil lâminas, 0 fora do frustum delas, 0 lâminas sem lugar na lista; a captura sem a sombra da grama (`NotShadowCaster`) é ×1,27 mais clara na metade de baixo. Tela dividida (`PRISM_GRASS_CAMERAS=2`): câmera 0 vê 198–207 mil, câmera 1 222–226 mil, **0 fora do frustum de cada uma**, cascatas das duas câmeras 76–424 mil, 0 fora.
- **GPU do Prism no `grass`** (`PRISM_GPU_TIMINGS=1`, um compute pass por dispatch, 1× e 2×): sem culling de sombra (`PRISM_GRASS_SHADOWS=camera` ou `off`) **0,27 ms**/frame; com culling por cascata (padrão) **1,16–1,20 ms** (≈ +0,9 ms: 4 culls de 1M lâminas e 4 auditorias); duas câmeras com as cascatas das duas **3,65–3,72 ms** (10 views).
- **fps** (tela desbloqueada, 120 Hz, `PRISM_NO_VSYNC=1`, 1280×720 lógicos; prism-aov.42): no modo de checagem padrão (offscreen), `cascades` 88–99 fps a 1× e 83–85 a 2×, `camera` 84–99 e 86–87, `off` 134–136 e 87–92; com `PRISM_CAPTURE=window`, `cascades` 108–112 e 85–89, `camera` 116–121 e 89–94, `off` 158–162 e 120–122 (= v0.3.1). O frame é limitado pela GPU (desenho de ≈ 1M instâncias de lâmina nas 4 cascatas: GPU ≈ 4,5 → 11,5 ms a 1× na janela) e quantizado pelo intervalo de 8,33 ms da janela composta; a CPU fica esperando a swapchain. Detalhes em [`docs/perf/grass.md`](perf/grass.md) e em "Tela desbloqueada" abaixo.

### Culling das sombras: a escolha (prism-aov.41)

Três opções, todas sobre o mesmo kernel de culling da grama:

1. **Job `#[view]` por view de sombra, opt-in (`RunInShadowViews`)**, com uma lista por cascata/face. **Escolhida.** Cada cascata desenha só as lâminas dentro dos planos laterais dela (as entre a luz e o plano próximo também, porque o Bevy prende a profundidade das sombras direcionais), inclusive as fora da tela que projetam sombra para dentro dela. O LOD da sombra usa a distância à câmera dona (`PrismViewInfo.camera_position`), não à cascata, e as lâminas que ficam são um subconjunto das que a câmera desenha (o mesmo hash). Custo medido: ≈ +0,9 ms de GPU por frame para 4 cascatas e 1M lâminas (≈ 0,22 ms por cascata), e 16,6 MB de lista por slot (`CAP` = 520 mil × 32 bytes). Generaliza sem código novo para as faces das luzes pontuais/spot.
2. **A lista da câmera nas cascatas (`ShadowSlots::Camera`)**: custo de compute zero (0,27 ms, igual a sem sombra), mas só o que a câmera vê projeta sombra: com o sol baixo, lâminas logo abaixo e ao lado do quadro (fora da tela) projetariam sombra para dentro dele e não projetam, e as sombras aparecem/somem nas bordas quando a câmera gira. Cada cascata desenha a lista inteira da câmera (≈ 340 mil lâminas × 4). Fica como opção do `GpuInstances` (e `PRISM_GRASS_SHADOWS=camera` no exemplo). Nas capturas da verificação a diferença não aparece (a sombra da grama escurece a cena ×1,279 contra ×1,275), porque a câmera parada da verificação tem o sol atrás.
3. **Frustum combinado (o da câmera estendido na direção da luz)**: uma lista só para todas as cascatas, com um culling a mais em vez de quatro. Descartada: cada cascata desenharia a união (o mesmo problema de vértices da opção 2), a geometria do volume estendido é específica de luz direcional (as pontuais precisariam de outro caminho) e o ganho de compute (≈ 0,7 ms) não compensa o custo de desenho que não pôde ser medido com a tela bloqueada.

A sobra do (1) é o compute por view: com duas câmeras, 10 views × 1M lâminas dá 3,65 ms. Um culling hierárquico (células do campo testadas antes das lâminas) reduziria isso para todas as views; fica como pendência.

### `GpuInstances` no prepass e nas sombras (prism-aov.22)

- **Fases binned, itens `NonMesh`** (`prism_instances::surface::queue_surface_instances_depth`): as fases binned do Bevy 0.20.1 são retidas entre frames; o Prism tira (`BinnedRenderPhase::remove`) e repõe os seus itens a cada frame. Chaves: `ShadowBatchSetKey`/`OpaqueNoLightmap3dBatchSetKey` com o pipeline, o draw function, o índice do bind group do material e os slabs reais da mesh; bin = id da mesh.
- **Pipeline** (`prism_bevy_compat::instanced_material::InstancedPrepassSpecializer`): o `PrepassPipelineSpecializer` do Bevy com uma cópia das `MaterialProperties` em que `Prepass{Vertex,Fragment}Shader` e `Deferred{Vertex,Fragment}Shader` são os instanciados. **Achado:** `MaterialProperties` não é `Clone` no Bevy 0.20.1; a compat copia campo a campo (quebra se o Bevy acrescentar um campo). A chave de view vem do `LightKeyCache` (sombras) e do `ViewKeyPrepassCache` (prepass), com `PREPASS_READS_MATERIAL` sempre (o `vertex()` lê o material) e `MAY_DISCARD` para materiais não opacos, como o `specialize_shadows`/`specialize_prepass_material_meshes` do Bevy.
- **Desenho:** `SetPrepassViewBindGroup<0>` + `SetPrepassViewEmptyBindGroup<1>` do Bevy, e o mesmo comando do main pass para os grupos 2 (o `mesh[]` de um elemento) e 3 (material).
- **Template:** shader novo `prism_gen/<nome>_instanced_prepass.wesl`. No IO do prepass, a location 7 (o `instance_index` do Bevy, sempre 0 no caminho instanciado) leva a instância do desenho (`prism_instance`), porque as locations 0–9 do prepass/deferred estão ocupadas e os varyings vão de 10 a 15. O `prism_to_vertex_output` devolve `instance_index = 0`. O prepass também passa a chamar `surface()` com o `SurfaceInput.instance_index` da instância.
- **Ordem:** a contagem indireta de um desenho com material que entra no prepass ou nas sombras é copiada no `BeforePrepass` (`prism_instances::count_depth`), que também roda nas views auxiliares das sombras pontuais/spot (`PrismRenderSystem::in_shadow_views`, novo): elas rodam **antes** das câmeras. A cópia é idempotente; cada execução copia todos os slots.
- O main pass mantém o `LOAD_PREPASS_NORMALS` quando o material tem prepass. Um material deferred numa câmera deferred não entra no main pass (como no Bevy).
- **Não feito:** motion vectors do movimento da entidade (`previous_world_from_local` = o atual).

### Slots de view, `#[view(info)]` e `RunInShadowViews` (prism-aov.41, prism-aov.26)

- `PrismViewSlots` (render world, `RenderSystems::PrepareViews`, depois de o `prepare_lights` criar as views de sombra): câmeras sem `NoPrismViewJobs` por `(Camera::order, entidade)`, depois as cascatas de cada câmera (na ordem do `ViewLightEntities`), depois as faces pontuais/spot (por luz e face). Um buffer uniform com um `PrismViewInfo` (32 bytes) por slot, no alinhamento de offset do device; cada view tem o próprio bind group do `@group(1)`.
- `RunInShadowViews` (componente do job) é extraído com o job; no executor do `BeforePrepass`, numa câmera o dispatch se repete para cada cascata dela (o `@group(1)` de cada uma), e numa view auxiliar (face pontual/spot) só os nós com `RunInShadowViews` rodam, com a própria view. Os outros estágios nunca rodam nas sombras.
- `GpuInstances::per_view`: o desenho indireto tem uma entrada por slot com `first_instance = slot × capacity` (exige `INDIRECT_FIRST_INSTANCE`; sem ela, aviso e nada é desenhado). O `@builtin(instance_index)` inclui o `first_instance`, então o `vertex()` lê o buffer direto. **Achado:** o texto da §3.8 ("o WGSL não tem `first_instance`") vale para o `mesh[]` do Bevy; para um buffer do usuário, o `first_instance` resolve.
- Câmeras com `NoPrismViewJobs` (a de apresentação dos exemplos) não têm slot: o desenho por view as pula. **Achado:** o Bevy cria e desenha as cascatas da sombra direcional **por câmera**, inclusive para a câmera de apresentação offscreen (o terreno e as árvores entram nelas); custo de GPU extra que só existe com `PRISM_EXIT_AFTER`.

### `grass` (prism-aov.26 e a parte visual do marco)

- Uma lista por slot (`CAP` = 520 mil; 5 slots com uma câmera = 83 MB, 10 com duas = 166 MB). O culling numa cascata usa só os 4 planos laterais, descarta além de 40 m da câmera (`maximum_distance` das cascatas) e rareia mais com a distância (`keep × (1 − 0,8 · smoothstep(6, 40, d))`, alargando até 4×). Sem esse LOD, a maior cascata passava de 770 mil lâminas.
- A auditoria roda em cada view com lista (câmeras e cascatas), em `CAP` threads com saída antecipada; conta as lâminas fora do frustum e as que não couberam na lista.
- Sete árvores (`StandardMaterial`) projetam sombra na grama; luz a ≈ 18° acima do horizonte, de trás da câmera inicial. Verificação: além das três capturas do vento, uma quarta com `NotShadowCaster` na grama (vento 0, câmera parada) precisa ser > 3 % mais clara na metade de baixo; mede ×1,27.
- `PRISM_GRASS_CAMERAS=2` divide a tela (viewports) com duas câmeras em órbitas opostas; as capturas de pixels ficam desligadas nesse modo (a segunda câmera não vai para a imagem offscreen) e a verificação é a auditoria de cada câmera. `PRISM_GRASS_SHADOWS=cascades|camera|off`.
- Screenshot novo `docs/img/phase-3/grass.jpg` (1280×720 offscreen, reduzido a 900 px): sombra de uma árvore fora do quadro cobrindo o primeiro plano, sombras das árvores ao fundo, a grama escurecendo entre as lâminas.

### R5 com storage textures e uniforms (prism-aov.38)

- `prism_gpu::capabilities::StageResource` (`StorageBuffers`, `StorageTextures`, `UniformBuffers`), `stage_limit`/`set_stage_limit_override` por recurso (as funções antigas de storage buffer continuam, por cima destas). `GpuCapabilities` ganhou os dois limites novos.
- Material: `check_stage_limits::<M>` (o `specialize` gerado chama esta; `check_storage_buffer_limit` virou um nome antigo dela) conta os três no layout completo e nomeia `#[storage]`, `#[storage_texture]` e o uniform `params`. Kernel: `check_stage_limits` conta `#[storage]`, `#[storage_texture]`, `#[uniform]` e os `#[view]`/`#[view(info)]` uniformes.
- **Achado:** um pipeline recusado fica no cache de especialização do Bevy daquele `App`; voltar o limite não o refaz (o teste de uniforms usa MSAA 4x para ter outra chave). Já valia para storage buffers.

### Validação de campos (prism-aov.39)

- `validate_user_module` lê os campos do struct gerado (`StructDef::source`, sem os atributos `@align`/`@size`) de um uniform ou do elemento de um storage, e confere `material::binding.campo` e `material::binding[..].campo` (colchetes balanceados). O diagnóstico aponta a coluna do campo, sugere o nome mais próximo e lista os campos. Não segue variáveis locais (`let b = material::buf[i]; b.campo`) nem campos aninhados.

### Infra

- **Achado (medição):** com a tela bloqueada, o loop do exemplo fica em 60 Hz mesmo com `PRISM_NO_VSYNC=1` e sem a câmera de apresentação (testado e revertido), e a "Device Utilization %" do `ioreg` marca ≈ 100 % até no `surface_basic`: não serve como medida. O `RenderDiagnosticsPlugin` do Bevy só dá tempos de CPU neste Metal (os spans de GPU usam timestamps dentro do encoder). O fps da v0.3.2 fica para uma sessão com a tela desbloqueada.

### Tela desbloqueada (prism-aov.40, prism-aov.42; 2026-11-25)

- **O `grass` falhava no "eco do vento" (6 de 291 frames) com a tela desbloqueada: a verificação estava errada, não o `MaterialGlobals`.** A verificação comparava o vento ecoado pelo kernel (`stats[0]`, do `CpuMirror`) com os **8 últimos** ventos postos pela CPU, em todo frame. Duas falhas: (1) a janela fixa de 8 frames supõe que a leitura nunca tem mais de 7 frames de idade, mas a idade do readback varia: 3–4 frames em regime e 6–10 frames nos primeiros ≈ 15 frames, quando a CPU (sem o limite de 60 Hz da tela bloqueada) corre à frente da GPU que ainda compila pipelines e semeia 1M lâminas; (2) o espelho repete a última leitura enquanto a próxima não chega, e cada repetição era conferida de novo contra uma janela que já andou, então uma leitura certa de 8 frames de idade reprovava em vários frames seguidos. Instrumentado: em todos os 292 frames de uma execução que falhou, o valor ecoado era **exatamente** o vento que a CPU pôs no frame etiquetado pela leitura (`CpuMirror::frame()`); as 4–6 reprovações eram leituras de idade 8–10, todas nos frames 12–14. Com 60 Hz a CPU não abria essa distância e passava sempre.
- **Correção (a verificação ficou mais estrita, não mais frouxa):** o exemplo guarda o vento de cada frame (`FrameCount`) e confere cada leitura **nova** (`CpuMirror::updates`) uma vez, contra o vento do frame que ela etiqueta, bit a bit; qualquer frame atrasado ou adiantado reprova. A saída mostra a maior idade conferida ("leituras com até N frames": 6–10). PASS 5/5 sem `PRISM_NO_VSYNC`, 2/2 com, e também com `PRISM_GRASS_CAMERAS=2`, `PRISM_GRASS_SHADOWS=camera` e `off`.
- **Regressão do lado da biblioteca:** `crates/prism_material/tests/globals.rs::globals_changed_every_frame_arrive_on_their_frame` muda o `Weather` todo frame (headless, sem vsync) para um valor que codifica o `FrameCount` e exige que cada leitura do `CpuMirror` traga o valor do próprio frame etiquetado (230 leituras sem pipelined, 202 com). Mutação conferida: com o upload no `First` (um frame atrasado) o teste reprova ("o kernel viu o Weather do frame 1 na leitura do frame 2").
- **prism-aov.40 (conferência visual):** com `PRISM_EXIT_AFTER` (câmera offscreen + quad de apresentação) a janela do `rock`, do `grass` e do `water` mostra a cena na orientação certa (céu em cima) e com as cores da execução normal: no `rock`, o céu e o chão medem exatamente a mesma média sRGB nos dois modos (céu `(139, 159, 172)`, chão `(136, 137, 84)`), sem gama aplicada duas vezes. O `surface_basic` e o `grass` rodando normalmente (sem `PRISM_EXIT_AFTER`) estão certos (esferas com os materiais, sombras; grama com sombra das árvores e da própria grama). `rock`, `grass` e `water` com `PRISM_CAPTURE=window PRISM_EXIT_AFTER=300`: PASS.
- **Achado (fps):** mesmo com `PresentMode::AutoNoVsync`, a janela composta do macOS só libera uma drawable no intervalo da tela (8,33 ms a 120 Hz): o tempo de frame fica quantizado em 1, 2 ou 3 intervalos assim que a GPU passa de ≈ 8,3 ms, e o fps médio deixa de ser proporcional ao custo (1× ≈ 2× e `camera` ≈ `cascades` no modo de checagem). Para comparar custos, usar o tempo de GPU (HUD do Metal) e não o fps.
- **Achado (custo):** a sombra da grama custa ≈ 4–7 ms de GPU por frame (desenho de ≈ 1M instâncias de lâmina nas 4 cascatas; ≈ 1,35M com `ShadowSlots::Camera`), muito mais que o culling por cascata (0,9 ms). `camera` e `cascades` empatam no tempo de GPU (11,4 e 11,6 ms a 1× na janela). A CPU não limita: main world 1,2 ms, render world 2,8 ms de trabalho + 5 ms esperando a drawable (`prepare_windows`); os sistemas do Prism < 0,2 ms.
- **Achado (modo de checagem):** o modo offscreen padrão de `PRISM_EXIT_AFTER` custa ≈ 17 % a 1× sem sombra da grama (162 → 135 fps; a câmera de apresentação desenha as próprias cascatas, prism-aov.47). As medições de desempenho devem usar `PRISM_CAPTURE=window`.
- **Fechamento desta sessão:** `./scripts/check.sh` verde; os 10 exemplos (release, `PRISM_EXIT_AFTER=300`) imprimem PASS. A tela voltou a bloquear antes dessa última rodada (o `ioreg` passou a dar 1): os PASS valem, mas nenhum número de fps foi tirado com ela bloqueada; todas as medições acima são de antes, com a tela desbloqueada.

### Pendências novas (beads criados)

1. **prism-aov.42** (marco v0.3.2): medir o fps do `grass` v0.3.2 a 1× e 2× com a tela desbloqueada (a sombra da grama ligada, `camera` e `off`), e o custo de desenho das cascatas.
2. **prism-aov.43** (v0.4.0): culling hierárquico (células do campo antes das lâminas) para o custo por view não crescer com o número de views (2 câmeras = 3,7 ms de compute).
3. **prism-aov.44** (v0.4.0): `RunInShadowViews` para `ComputeJob` (reflection).
4. **prism-aov.45** (v0.4.0): motion vectors do movimento da entidade no caminho instanciado (`previous_world_from_local`).
5. **prism-aov.46** (v0.4.0): `MaterialProperties` copiada campo a campo na compat (quebra numa atualização do Bevy que acrescente um campo): um teste que compare os campos ou um pedido upstream de `Clone`.
6. **prism-aov.47** (v0.4.0): a câmera de apresentação offscreen dos exemplos renderiza as próprias cascatas de sombra (custo só sob `PRISM_EXIT_AFTER`): desligar as sombras nela (ou usar uma câmera 2D).
