# Changelog

Todas as mudanças relevantes do Prism. O formato segue o [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/), e o projeto usa [versionamento semântico](https://semver.org/lang/pt-BR/). Antes da 1.0, mudanças incompatíveis podem acontecer em versões menores.

## [0.3.0] — Fase 3: Surface materials

Surface materials contra o **Bevy 0.20.1**: você escreve `fn surface(in) -> Surface` (e, se quiser, `fn vertex`) em WESL, e o Prism gera forward, deferred, prepass, sombras e OIT sobre o contrato estável `bevy_prism::surface@1`. Desenho, API e desvios de cada leva em [`docs/fase-3-design.md`](docs/fase-3-design.md). Guia novo em [`docs/guia/materiais.md`](docs/guia/materiais.md). Exemplos de aceitação: `rock`, `water` e `grass` (1M lâminas).

### Adicionado

- **Contrato `bevy_prism::surface@1`** (`SurfaceInput`, `Surface`, `VertexInput`, `VertexOut`, `default_surface`, `default_vertex`), documentado em [`docs/surface-contract.md`](docs/surface-contract.md). Templates por pass na `prism_bevy_compat` (forward, prepass/sombra, deferred, OIT), todos iguais bit a bit ao `StandardMaterial` equivalente nos testes diferenciais.
- **`#[derive(SurfaceMaterial)]`** (`prism_material`):
  - campos `#[param]`, `#[texture]` (`Option` → `HAS_<CAMPO>`), `#[storage(read)]`, `#[variant]` (`bool`/`u32`/enum → def + pipeline próprio), `#[instance]` (componente `<Tipo>Instance`, sem quebrar o batching) e `#[blend]`;
  - atributos `model` (`Lit`/`Unlit`), `blend`, `cull`, `double_sided`, `depth_*`, `prepass`, `shadows`, `oit`, `render_method`, `features(clearcoat, anisotropy, transmission, subsurface)` e `globals(..)`;
  - registro com `app.add_surface_material::<M>()`.
- **Hook `vertex()` e `Varyings`** (até 6 campos), em todos os passes, inclusive sombras e motion vectors.
- **`MaterialGlobals`**: um recurso do Bevy visível em materiais e kernels (`bevy_prism::globals::<nome>`).
- **Biblioteca WESL** `bevy_prism::{math, random, color, noise, sdf, uv}`, testada contra a CPU.
- **Materiais no grafo da GPU:** um material com `#[storage(read)]`/`#[texture]` sobre `GpuTexture` é consumidor. Os kernels que escrevem esses recursos rodam antes, e um escritor atrasado gera um aviso (`MaterialGraphReport`).
- **`prism_instances`:**
  - `InstancedMaterial`: `GpuInstances` desenhadas com um surface material (main pass, PBR completo);
  - `GpuMesh`: geometria escrita por kernels, desenhada como `Mesh3d` comum, com prepass e sombras.
- **`bevy_prism::scene` (parte mínima):** `scene_depth_linear`, `fragment_depth_linear` e `has_scene_depth` (profundidade da cena pela depth do prepass).
- **`prism_test`:** harness de golden tests (`render_preview*`, `assert_golden`, `assert_images_match/differ`, `Tolerance`, goldens por adapter) e a matriz §6.4 de testes diferenciais contra o `StandardMaterial`.
- **`bevy_prism::example`:** `ExampleCaptures`, `mean_color` e `world_to_capture`, para verificações por pixel nos exemplos.
- **Exemplos:**
  - `surface_basic`;
  - `rock`: triplanar, musgo como `#[variant]`, umidade por `#[instance]`, texturas pintadas por um kernel;
  - `water`: ondas no `vertex()`, transmissão, depth fade e espuma;
  - `grass`: 1M lâminas, culling por câmera num kernel, `GpuInstances` indireto + `InstancedMaterial`, vento por `MaterialGlobals` no kernel e no material.
- **Documentação:** guia [materiais](docs/guia/materiais.md) e screenshots em `docs/img/fase-3/`.

### Corrigido

- O executor do Prism mandava os comandos de cada estágio por câmera para a GPU **antes** dos passes do Bevy daquela câmera (os passes do Bevy só entram na fila no fim do schedule). Agora cada estágio volta à sua posição topológica, e o `BeforePrepass` é ordenado antes dos shadow passes (leva 2–3).
- `prism_graph`: um leitor cujo escritor anterior não pode vir antes dele ficava sem aresta (leva 2–3).
- `GpuComponentArrayBufferPlugin` do Bevy 0.20.1 entra em pânico com várias entidades no mesmo frame; o Prism usa um porte próprio (`PrismComponentArrayPlugin`).
- Mapeamento `Surface` → PBR: anisotropia, espessura com escala do transform, `clearcoat_N` com normais do prepass e o def de transmissão (leva 3).

### Desempenho

- `grass` (M4 Pro, Metal, janela 1280×720 lógicos = 2560×1440 px, release, `PRISM_NO_VSYNC=1`, 900 frames, sem sombra da grama): **≈ 110–120 fps** de média em duas execuções (8,96 ms e 8,29 ms; p50 8,2 ms e 5,9 ms; p95 ≈ 17 ms), com ≈ 320–350 mil das 1M lâminas visíveis por frame. O compute do Prism (reset + culling + auditoria) custa **0,56 ms** de GPU por frame (`PRISM_GPU_TIMINGS=1`). O resto do frame é o desenho das lâminas e do terreno.

### Limitações conhecidas

- `GpuInstances` + surface material: só main pass. As instâncias não projetam sombra e não entram no prepass, no deferred, no SSAO nem no TAA (prism-aov.22).
- `ScreenSpaceTransmission` não é ligado sozinho. Sem ele, um material com `features(transmission)` só refrata o environment map. O teste de transmissão da matriz cobre esse caminho, e o caminho com a cena refratada só é exercitado pelo exemplo `water`.
- Anisotropia sem verificação de efeito (o Bevy do workspace não tem `pbr_anisotropy_texture`), clearcoat no deferred sem teste, `#[storage_texture]` em materiais, validação por reflection dos bindings do módulo do usuário e o limite de storage buffers por estágio (R5) ficam para depois.
- `bevy_prism::scene` tem só a profundidade (o módulo completo é o prism-0cz.3).

## [0.2.0] — Fase 2: Compute completo

Compute completo contra o **Bevy 0.20.1**. Desenho, API e desvios de cada leva em [`docs/fase-2-design.md`](docs/fase-2-design.md). Guia novo em [`docs/guia/compute-avancado.md`](docs/guia/compute-avancado.md). Demo de aceitação (proposta §19): `fluid` (fluido 2D) e `particles` (1M partículas com sort e colisão com depth).

### Adicionado

- **`prism_graph`** (crate nova, lógica pura): `PrismGraph` com as arestas por recurso (RAW/WAR/WAW), inferência de `GpuStage`, `GpuLabel`/`GpuOrder`, consumidores (`GpuConsumer`), lotes de compute pass, diagnósticos no estilo do rustc (`prism::gpu_cycle`, `gpu_ambiguity`, `gpu_unknown_label`, `gpu_stage`) e `to_dot()`.
- **`prism_compute`**:
  - executor por estágio que segue o grafo;
  - `add_prism_render_system` (sistemas de render do usuário no grafo, com `PrismResources`);
  - `#[view]`, `#[view(depth)]` e `#[view(normal)]` (kernels por câmera);
  - `Dispatch::indirect` e dobra 1D acima de 65 535 workgroups (`bevy_prism::dispatch::linear_index`);
  - `PrismTimings` (timestamps por nó);
  - `ComputeJob` (nível dinâmico, por nome, `KernelAssets::load("x.wesl#entry")`);
  - `GpuCommands` + `GpuAlgorithm` (comandos imperativos, algoritmos atômicos, adiados até o shader carregar) e `GpuCommands::pending()`;
  - `DoubleBuffer`/`DoubleTexture` com `#[storage(ping_pong)]`/`#[storage_texture(ping_pong)]`;
  - `ComputeSequence`;
  - `RunEvery::{FixedHz, Fixed}`, `RunOnChange`, `RunManual` (+ `GpuCommands::trigger`);
  - `RerunOnRecovery`.
- **`prism_gpu`**: readback próprio, tolerante a recovery e mais barato que o do Bevy (`CpuMirror`/`GpuRead` com `frame` e `frame_age` medidos); recovery (`recover_on_device_lost`, `always_recover`, `GpuStateLost`, `GpuDeviceGeneration`); `GpuCapabilities` e `ComputeFallback`.
- **`prism_instances`** (crate nova): `GpuInstances::{count, indirect, indirect_at}`, `InstanceTransform`, `GpuInstanceMaterial` (Lambert/unlit, shader próprio) e `InstanceBlend::{Opaque, Alpha, Additive}`.
- **`prism_std`** (crate nova): `ExclusiveSum`/`InclusiveSum`, `Sum`/`Min`/`Max`/`MinMax`, `RadixSort` (chave-valor, estável), `Compact`, `ArgsFromCount`, `Histogram`, `GaussianBlur`, `GenerateMips` e `JumpFlood`, com e sem subgroups.
- **`prism_test`** (crate nova): `GpuTestContext`, `#[prism_test]` (SKIP sem adapter) e `#[prism_test(shuffle_seeds = N)]`.
- **`bevy_prism`**: `PrismHeadlessPlugin`; `bevy_prism::std_algos`; `PRISM_GPU_TIMINGS=1` no `PrismExamplePlugin` (tempo de GPU médio por frame na saída).
- **Exemplos**: `instances` (100k cubos), `headless_sum` (100M números), `std_bench`, `fluid` (512², `ComputeSequence` com ≈ 50 dispatches, multigrid com 40 iterações de Jacobi, verificação da divergência e da massa de corante por `Sum<f32>`), `particles` (1M partículas, colisão pela depth/normal do prepass, `Compact` → `RadixSort` → `ArgsFromCount` → desenho indireto com mistura alfa, verificação da ordem e da colisão) e `bench_raw_vs_prism` (custo de CPU contra o mesmo compute escrito à mão).
- **Documentação**: guia [compute avançado](docs/guia/compute-avancado.md), [`docs/perf/prism_std.md`](docs/perf/prism_std.md) e [`docs/perf/overhead.md`](docs/perf/overhead.md).

### Mudado

- `GpuStage` sem componente agora é **inferido** pelo grafo (antes: sempre `FrameStart`). `JobOrder` virou preferência; as restrições duras são as do `GpuOrder`.
- `GpuStage` e `Access` moram no `prism_graph` (reexportados com o mesmo caminho em `prism_compute`).
- `RunEvery` perdeu `Eq` (tem `FixedHz(f32)`).
- `GpuInstanceMaterial` ganhou o campo `blend` (use `..default()` ou os construtores).

### Corrigido

- Um `GpuAlgorithm` gravado antes de o shader (ou uma variante nova) carregar rodava só em parte; agora é adiado inteiro (leva 3).
- O caminho de latência do readback era estimado; agora é medido por frame (leva 1).
- Uma `ComputeSequence`/comando com um kernel não registrado (`add_kernel` faltando) só aparecia no `JobStatus`; agora também é logado (uma vez).

### Desempenho

- Custo fixo de CPU menor: `extract_jobs::<K>` não faz nada para um kernel sem jobs (o `prism_std` registra cerca de 20), e o `PrismGraph` é reaproveitado quando a entrada não muda (−12% no frame do `bench_raw_vs_prism`). O Prism ainda custa **+0,19 ms** de CPU por frame contra o código à mão. É sobretudo custo fixo de sistemas por kernel. Detalhes e próximos passos em [`docs/perf/overhead.md`](docs/perf/overhead.md).

### Limitações conhecidas

- Colisão em espaço de tela: só vale para o que a câmera vê. O `particles` mata as partículas abaixo do chão onde a depth não sabe nada.
- A advecção semi-Lagrangiana do `fluid` não conserva massa (≈ −17% de corante em 450 frames sem forças).
- `GpuMesh` (geometria gerada na GPU), `Opaque3d`/prepass para `GpuInstances` e mips de uma única `Image` ficam para a Fase 3.

## [0.1.0] — Fase 1: Compute MVP

Primeira versão utilizável, contra o **Bevy 0.20.1**. Desenho e desvios em [`docs/fase-1-design.md`](docs/fase-1-design.md). Guia em [`docs/guia/primeiro-kernel.md`](docs/guia/primeiro-kernel.md).

### Adicionado

- **`bevy_prism`** (umbrella): `PrismPlugins` (shader + gpu + compute), `prelude` com a API de uso e o helper de exemplos `bevy_prism::example::PrismExamplePlugin`/`ExampleCheck` (`PRISM_EXIT_AFTER`, `PRISM_SCREENSHOT`, `PRISM_NO_VSYNC`).
- **`prism_macros`**: `#[derive(GpuType)]` e `#[gpu_type(module, auto_pad, uniform)]` (layout Rust idêntico ao WGSL, com erro de compilação que aponta o campo); `GpuType` em enums `#[repr(u32)]`; `#[derive(Kernel)]` com `#[storage]`, `#[uniform]`, `#[storage_texture]`, `#[texture(sampler)]`, `#[variant]` e `#[kernel(shader, entry, constants(..), name)]`.
- **`prism_shader`**: módulos WESL gerados em memória (`GeneratedModules`, `register_wesl_module`) com espelho em disco para o editor (`target/prism/wesl`); reflection com naga sobre a mesma composição do Bevy (`reflect`); `ShaderDiagnostic` no formato do rustc, com arquivo, linha e coluna originais e sugestões "você quis dizer"; `ShaderWatch` (import faltante vira erro depois de um período de carência); validação Rust↔shader (`validate_binding`).
- **`prism_gpu`**: `GpuBuffer<T>` tipado sobre `ShaderBuffer`, `GpuTexture`, o `SystemParam` `GpuAssets` (`buffer`, `buffer_uninit`, `buffer_desc`, `counter`, `read`, `write_range`, `resize`, `storage_texture_2d/3d`), readback tipado (`commands.readback(&buf).once()/.every_frame()` → `GpuRead<T>`, componente `CpuMirror<T>`) e reexport de `TextureFormat`.
- **`prism_compute`**: o trait `Kernel`, `add_kernel`, `Dispatch` (`per_element`, `per_pixel`, `threads`, `workgroups`), `RunEvery`/`RunOnce`/`Paused`, `GpuStage` (seis estágios, quatro deles por câmera), `JobOrder`, `PipelinePolicy` e `JobStatus`. Os pipelines por variante ficam em cache e os bind groups são reaproveitados. Um shader incompatível vira `ShaderError` + `JobStatus::Error` e nunca chega ao wgpu.
- **Exemplos** (`crates/bevy_prism/examples/`): `game_of_life` (1024², duas `GpuTexture` em ping-pong, 47 linhas), `boids` (100k boids, contagem lida via `CpuMirror`, 78 linhas) e `readback_bench` (bead RBPERF).
- **Documentação**: guia [primeiro kernel](docs/guia/primeiro-kernel.md), [setup do wgsl-analyzer](docs/guia/editor-wgsl-analyzer.md), [medição do readback](docs/perf/readback.md) e rustdoc em todos os itens públicos das crates da Fase 1 (`#![warn(missing_docs)]`), com exemplos compiláveis nos pontos de entrada.

### Corrigido durante os exemplos

- Erros de shader dentro de uma alternativa `@if` (várias declarações com o mesmo nome) apontavam para a primeira alternativa; agora apontam para a linha certa.
- Erros do WESL sem span (`cannot find declaration of X`) agora têm arquivo e linha, pela primeira ocorrência do identificador fora de comentários.
- O mesmo erro de shader em várias variantes de um kernel era emitido uma vez por variante; agora sai uma vez.
- `#[variant]` com enum define uma flag `CAMPO_VARIANTE` para **todas** as variantes (só a atual é `true`), então `@if(!CAMPO_X)` não depende de como o compositor trata flags indefinidas.
- `GpuAssets::storage_texture_2d/3d` aceitam `impl Into<UVec2/UVec3>` (por exemplo, `(1024, 1024)`), e `TextureFormat` está no prelude.

### Limitações conhecidas

- Sem `RunEvery::FixedHz/OnChange/Manual`, `ComputeSequence`, bindings por view nem dispatch indireto (Fase 2).
- Sem dobra 1D→2D acima de 65 535 workgroups por eixo.
- O readback (do Bevy) não sobrevive a um recover do device.
- wgsl-analyzer com os módulos gerados não verificado (bead WGSLA).
