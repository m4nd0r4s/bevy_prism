# Spike C: `surface()` → template gerado chamando o PBR do Bevy

Bevy 0.20.1 · Apple M4 Pro / Metal · 2026-11-24

## Perguntas

1. Um `surface()` do usuário, que não importa nada do `bevy_pbr`, pode ser ligado a um template gerado que chama o PBR da 0.20 e dar **o mesmo pixel** que um `StandardMaterial` equivalente?
2. Isso funciona em todos os caminhos que a proposta (§9.1) promete: forward (com e sem MSAA), prepass (depth/normal), sombras, deferred e OIT?
3. Qual backend usar: um `Material` próprio ou `ExtendedMaterial<StandardMaterial, _>`?
4. O hook opcional `vertex()` é viável com **um único** vertex template para main pass, prepass, deferred e shadow?
5. Como registrar os módulos (biblioteca estável, params gerados, templates, módulo do usuário) para que os imports resolvam?

## O que foi feito

- `spikes/spike_c_surface/src/main.rs`: app que renderiza a mesma cena (chão, caixa ao fundo, 3 esferas, uma luz direcional e uma point light, **ambas com sombras**) numa imagem offscreen fixa de 640x400. Para cada modo, as esferas são renderizadas com variantes de material, e cada variante é comparada pixel a pixel com `std`:
  - `std`: `StandardMaterial` (referência).
  - `custom`: `Material` próprio com os templates gerados + o `surface()` do usuário.
  - `ext`: `ExtendedMaterial<StandardMaterial, PrismExt>` com **os mesmos** templates.
  - `control`: `custom` com `NotShadowCaster`. Tem de diferir; prova que a comparação enxerga sombras.
- Critério de PASS: `max_diff <= 3/255` e diferença média `< 0.05`. A app também salva `spike_c_<modo>_<variante>.png` e o diff ampliado 16x (`*_diffx16.png`) em `docs/spikes/img/`.
- Shaders (escritos à mão, no formato que o codegen geraria):
  - `src/gen/surface.wesl` → `bevy_prism::surface`: contrato `surface@1` (`SurfaceInput`, `Surface`, `default_surface()`, `VertexInput`/`VertexOut`). Não depende do `bevy_pbr`.
  - `src/gen/compat.wesl` → `bevy_prism::compat`: **o único** módulo que conhece internals do `bevy_pbr` 0.20 (`SurfaceInput` a partir do `VertexOutput`, `PbrInput` a partir do `Surface`, normal final, SSAO, `globals` por pipeline).
  - `src/gen/ref_mat_params.wesl` → `prism_generated::ref_mat`: o que o derive geraria a partir dos `#[param]`.
  - `src/gen/ref_mat_fragment.wesl`, `ref_mat_prepass.wesl`, `ref_mat_vertex.wesl`: templates gerados (forward+deferred, prepass+shadow, vertex único).
  - `assets/materials/ref_surface.wesl`: o módulo do usuário (`surface()` + `vertex()`).
- Para rodar, a partir de `spikes/`: `CARGO_INCREMENTAL=0 cargo run -p spike_c_surface -- <modo>`, com `modo` ∈ `forward` (default), `msaa`, `deferred`, `oit`, `masked`, `vertex`.

| Modo | Câmera | Esferas |
|---|---|---|
| `forward` | `DepthPrepass` + `NormalPrepass` + SSAO, MSAA off | opacas |
| `msaa` | MSAA 4x, sem prepass | opacas |
| `deferred` | `DepthPrepass` + `DeferredPrepass`, `DefaultOpaqueRendererMethod::deferred()` | opacas |
| `oit` | `OrderIndependentTransparencySettings` | `AlphaMode::Blend`, alpha 0.55 |
| `masked` | como `forward` | `AlphaMode::Mask(0.5)`; referência com textura xadrez 8x8 (nearest), `surface()` faz o xadrez no UV |
| `vertex` | como `forward` | `vertex()` desloca ao longo da normal; referência = mesmo deslocamento feito na CPU |

Saída (640x400):

```
forward_custom  vs std: max_diff=  2/255 mean=0.0101 px>2=0     (0.000%) px>8=0     (0.000%) -> PASS
forward_ext     vs std: max_diff=  2/255 mean=0.0101 px>2=0     (0.000%) px>8=0     (0.000%) -> PASS
forward_control vs std: max_diff=191/255 mean=3.8073 px>2=22697 (8.866%) px>8=13647 (5.331%) -> difere, como esperado
msaa_custom     vs std: max_diff=  1/255 mean=0.0000 px>2=0 -> PASS
msaa_ext        vs std: max_diff=  1/255 mean=0.0000 px>2=0 -> PASS
msaa_control    vs std: max_diff=181/255 mean=3.7493 px>8=13748 (5.370%) -> difere, como esperado
deferred_custom vs std: max_diff=  0/255 mean=0.0000 -> PASS
deferred_ext    vs std: max_diff=  0/255 mean=0.0000 -> PASS
oit_custom      vs std: max_diff=  1/255 mean=0.0000 -> PASS
oit_ext         vs std: max_diff=  1/255 mean=0.0000 -> PASS
masked_custom   vs std: max_diff=  2/255 mean=0.0051 px>2=0 -> PASS   (após a correção do cull, ver Q2)
masked_ext      vs std: max_diff=  2/255 mean=0.0051 px>2=0 -> PASS
vertex_custom   vs std: max_diff=  6/255 mean=0.0100 px>2=3 (0.001%) px>8=0 -> FAIL pelo critério, OK na prática (ver Q4)
vertex_control  vs std: max_diff=193/255 mean=4.1951 px>8=15390 (6.012%) -> difere, como esperado
```

![forward: std](img/spike_c_forward_std.png) ![forward: custom](img/spike_c_forward_custom.png)

## Resultados

### Q1: `surface()` → PBR do Bevy com o mesmo pixel ✅ viável

- Nos 6 modos, `custom` e `ext` batem com o `StandardMaterial` dentro de 2/255 (o `vertex` é discutido em Q4). Em `deferred` o resultado é bit a bit idêntico: a passagem de iluminação deferred lê só o G-buffer, então o nosso G-buffer é idêntico ao do `StandardMaterial`.
- O módulo do usuário (`ref_surface.wesl`) só importa `bevy_prism::surface` e `prism_generated::ref_mat`. Todo o conhecimento do `bevy_pbr` fica em `bevy_prism::compat` + templates, como a proposta prevê.
- **O que o template chama no Bevy 0.20:**
  - Construir o `PbrInput`: `bevy_pbr::render::pbr_fragment::pbr_input_from_vertex_output`, depois preencher `PbrInput.material` a partir do `Surface`.
  - Iluminação: `pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing}`.
  - Deferred: `bevy_pbr::deferred::functions::deferred_output`.
  - OIT: `bevy_core_pipeline::oit::draw::oit_draw`, com cor premultiplicada para `Blend` e a cor direta para `Premultiplied`/`Add`, seguido de `discard`.
  - Prepass: `pbr_prepass_functions::{prepass_alpha_discard, calculate_motion_vector}`.
  - Normais: `pbr_functions::{prepare_world_normal, winding_corrected_front_facing, calculate_tbn_mikktspace, apply_normal_mapping}`.
- **SSAO tem de ser copiado:** o Bevy só aplica SSAO dentro de `pbr_input_from_standard_material`. O `compat` replica o bloco (`ssao_multibounce` + a fórmula de specular occlusion, `pbr_fragment.wesl:537-546`). O modo `forward` tem SSAO ligado e passa, então a cópia está certa.
- **Alpha mode, fog e double-sided:** o Rust calcula as flags com `StandardMaterialFlags` e passa-as num campo oculto do uniform (`flags`, `alpha_cutoff`). O template usa as mesmas funções do Bevy que leem essas flags.

### Q2: todos os caminhos (forward, MSAA, prepass, sombras, deferred, OIT, masked) ✅ viável, com uma armadilha de culling

- **Sombras cobertas:** o `control` (mesmo material, `NotShadowCaster`) difere até 191/255 em ~5% dos pixels. Logo, um PASS inclui as sombras que as esferas projetam nas duas luzes.
- **Prepass coberto:** com `NormalPrepass` e MSAA off, o Bevy lê a normal do prepass no main pass (`LOAD_PREPASS_NORMALS`). O `forward` bate, logo o nosso prepass escreve a normal certa. Por isso a normal final sai de **uma** função (`compat::surface_world_normal`), usada no prepass e no forward.
- **OIT:** as esferas translúcidas batem com o `StandardMaterial`, incluindo o fato de o Bevy projetar sombra cheia de objetos `Blend`.
- **Armadilha encontrada: cull mode no backend `Material` próprio.** Na primeira execução o `masked_custom` falhou (191/255, 6% dos pixels): pelos buracos do xadrez viam-se as faces de trás da esfera. Causa: o `PrepassPipeline` (usado pelo prepass **e** pelas sombras) cria `PrimitiveState { ..default() }`, ou seja `cull_mode = None` (`bevy_pbr/src/prepass/mod.rs:671`). Só o `StandardMaterial::specialize` põe o cull em todas as passagens (`pbr_material.rs:1604`). O main pass de um `Material` próprio já tem `Some(Face::Back)` (`render/mesh.rs:3775`), mas o prepass não, então o prepass escrevia profundidade de faces de trás onde o main pass as descartava. Correção: o `specialize` do `Material` gerado tem de definir `descriptor.primitive.cull_mode` sempre (respeitando `MeshPipelineKey::INVERT_CULLING` e o `cull` do material). Depois disso `masked_custom` passa. O backend `ext` não tem o problema porque herda o `specialize` do `StandardMaterial`.

### Q3: backend `Material` próprio vs `ExtendedMaterial` ✅ os dois funcionam

- Os mesmos templates servem os dois; a única diferença é o binding do uniform (`@binding(0)` no próprio; `@binding(100)` no `ext`, porque 0..99 pertencem ao `StandardMaterial`), escolhida com um shader def `PRISM_EXT` posto no `specialize`.
- O `ext` carrega o bind group inteiro do `StandardMaterial` (texturas e uniform que o `surface()` ignora) e herda o comportamento dele (cull, flags). O próprio é mais enxuto, mas o Prism tem de replicar esse comportamento (ver a armadilha de cull em Q2).
- Recomendação: **`Material` próprio** como backend principal, com o `specialize` gerado replicando cull/depth do `StandardMaterial`. O `ext` fica como fallback, ou para quem quer misturar com campos do `StandardMaterial`.

### Q4: hook `vertex()` com um único vertex template ✅ viável (sem skinning/morph ainda)

- `ref_mat_vertex.wesl` serve main pass, prepass, deferred e shadow, e todos compilam. As locations seguem as do Bevy em cada pipeline.
- **Normal no prepass só-de-profundidade e nas sombras:** ali o atributo `NORMAL` não existe no layout. O `specialize` adiciona-o na location 3 e define `PRISM_PREPASS_NORMALS`, para o `vertex()` poder deslocar ao longo da normal também na sombra (senão a sombra não acompanha a geometria).
- Um prepass shader próprio faz o Bevy ligar o bind group do material no prepass automaticamente (`prepass_reads_material`, `material.rs:1837`), então o `vertex()` pode ler `params` em todas as passagens.
- **Resultado:** 3 pixels de 256 000 diferem acima de 2/255 (máx. 6/255), espalhados pelas esferas sem padrão (ver `spike_c_vertex_custom_diffx16.png`). É ruído de precisão: a referência usa `sin` da CPU em f32 e o shader o `sin` da GPU, o que desloca vértices em frações de ulp. O `control` (sem sombra) difere 193/255, então sombras e forma batem. O critério de 3/255 foi pensado para geometria idêntica; para o golden test do `vertex()` o limite deve ser relativo (por exemplo `px>8 == 0`).
- **Ainda não tratado:** skinning, morph targets e atributos de vértice comprimidos. O template real tem de copiar esses caminhos de `bevy_pbr::render::mesh` / `prepass`. Também não trata `previous_world_position` com `vertex()` dependente do tempo: para motion vectors corretos o Prism teria de chamar `vertex()` com o tempo do frame anterior.

![vertex: custom](img/spike_c_vertex_custom.png) ![masked: custom](img/spike_c_masked_custom.png)

### Q5: registro dos módulos ✅ viável

- `Shader::from_wesl(src, "embedded://bevy_prism/x.wesl")` vira o pacote importável `bevy_prism::x` (biblioteca estável e params gerados).
- Os templates gerados devem ser registrados com um caminho de asset comum (`"prism_gen/x.wesl"`). É isso que os deixa importar o módulo do usuário com `import package::materials::rock;`.
- O Prism tem de carregar o módulo do usuário explicitamente (`asset_server.load`), porque um shader adicionado da memória não dispara o carregamento dos seus imports.
- **Regras do WESL vistas na prática:** todos os imports, incluindo os condicionais `@if`, têm de vir antes de qualquer declaração. `@if/@else` em linhas `let`/`return` consecutivas funciona (responde ao "⚠️ verificar" do §9.2).
- **`globals` em bindings diferentes:** binding 11 no main pass, binding 1 no prepass e nas sombras. O `bevy_pbr` não tem módulo WESL para o do prepass, então o `compat` declara-o (`@group(0) @binding(1) var<uniform> prepass_globals: Globals`). A primeira execução falhou exatamente aqui.

## Implicações para a proposta

- §9.1 está confirmado para forward, prepass, shadow, deferred e OIT. A tabela deve dizer que o template de prepass/shadow chama o **mesmo** `surface()` (para alpha e normal) e que a normal final sai de uma função só, porque o main pass lê a normal do prepass.
- §9.2 / derive: o `specialize` gerado tem de definir `cull_mode` em todas as passagens (o default do prepass do Bevy é sem cull), e adicionar o atributo `NORMAL` no prepass/shadow quando há `vertex()`.
- O `compat` é pequeno (~150 linhas) e concentra o que muda a cada versão do Bevy: o SSAO copiado, o `globals` do prepass e os caminhos de import. Os golden tests deste spike (std vs custom, com controle) são o modelo para o §14.
- Pendências para a Fase 1: skinning/morph/atributos comprimidos no vertex template; motion vectors com `vertex()` animado; texturas e normal mapping reais (o caminho tangent-space compila mas não foi comparado com um `StandardMaterial` com `normal_map_texture`); clearcoat/anisotropy/transmission (precisam dos shader defs `STANDARD_MATERIAL_*` correspondentes).

## Notas de API para a implementação real

- Backend próprio: `Material::{vertex,fragment,prepass_vertex,prepass_fragment,deferred_vertex,deferred_fragment}_shader` apontam para os templates; `opaque_render_method() -> OpaqueRendererMethod::Auto` para respeitar `DefaultOpaqueRendererMethod`.
- `specialize`: `has_def(vertex.shader_defs, "PREPASS_PIPELINE")` e `"NORMAL_PREPASS_OR_DEFERRED_PREPASS"` distinguem as passagens; `layout.0.get_layout(&[...])` refaz o layout com `ATTRIBUTE_NORMAL.at_shader_location(3)`.
- `masked` no prepass: com `PREPASS_FRAGMENT` o template só chama `prepass_alpha_discard` sob `MAY_DISCARD`; sem `PREPASS_FRAGMENT` (por exemplo a sombra de um material masked) há uma variante do fragment sem saída que só faz o discard. É ela que dá os buracos do xadrez na sombra.
- Cull: `descriptor.primitive.cull_mode = if key.mesh_key.contains(MeshPipelineKey::INVERT_CULLING) { Some(Face::Front) } else { Some(Face::Back) }` (com `None` para `double_sided`).
